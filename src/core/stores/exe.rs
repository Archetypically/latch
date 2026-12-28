//! Which exe in a game's folder runs the game.
//!
//! Stores name the program they start, which often does not keep running: a
//! launcher, an anti-cheat's starter, or the small exe Unreal puts at the top
//! of the folder. In order of trust:
//!
//! 1. The anti-cheat's own settings name the game it starts.
//! 2. Unreal's `Binaries\Win64\...-Shipping.exe` runs the game.
//! 3. The exe the store starts, unless its name says launcher, or another
//!    exe in the folder fits the game better.
//! 4. Otherwise every exe in the folder that could run it, best guess first.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// How deep under the install folder a game's exe may sit, and how many
/// folder entries a search reads before it stops, so one huge folder cannot
/// hold up the rest.
const DEPTH: usize = 5;
const ENTRIES: usize = 10_000;
/// The most exes to offer when a person has to choose.
const CHOICES: usize = 8;

/// What an exe's name says about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    /// Nothing against it.
    Game,
    /// Starts the game, then waits or exits.
    Launcher,
    /// Crash handlers, installers, anti-cheat, tools. Never the game.
    Other,
}

/// Anywhere in a name, these settle it.
const OTHER: [&str; 25] = [
    "crashhandler",
    "crashreport",
    "crashpad",
    "crashsender",
    "crashdump",
    "bugreport",
    "bugsplat",
    "sndrpt",
    "redist",
    "dxsetup",
    "dxwebsetup",
    "dotnet",
    "prereq",
    "easyanticheat",
    "battleye",
    "beservice",
    "anticheat",
    "webhelper",
    "webengine",
    "cefprocess",
    "subprocess",
    "unins",
    "touchup",
    "quicksfv",
    "ffmpeg",
];
/// These only as a whole word, since games have such letters inside theirs:
/// "Observer" holds "server" and "Reconfigure" holds "config".
const OTHER_WORDS: [&str; 21] = [
    "setup",
    "install",
    "installer",
    "uninstall",
    "uninstaller",
    "cleanup",
    "update",
    "updater",
    "patcher",
    "helper",
    "service",
    "server",
    "editor",
    "config",
    "configuration",
    "settings",
    "benchmark",
    "tool",
    "tools",
    "reporter",
    "eac",
];
const LAUNCHER: [&str; 5] = [
    "launcher",
    "bootstrapper",
    "startprotectedgame",
    // Paradox, and Final Fantasy XIV.
    "dowser",
    "ffxivboot",
];
/// `PlayGTAV.exe`, `start_game.exe`.
const LAUNCHER_WORDS: [&str; 5] = ["play", "start", "starter", "launch", "boot"];

/// `game` holds the title: Tools Up! runs as `Tools Up!.exe`, yet counts as a
/// game, not a tool.
fn kind(exe: &Path, game: &str) -> Kind {
    let Some(stem) = exe.file_stem().and_then(|s| s.to_str()) else {
        return Kind::Other;
    };
    if likeness(exe, game) == 3 {
        return Kind::Game;
    }
    let words = words(stem);
    let run_on = words.concat();
    if OTHER.iter().any(|bad| run_on.contains(bad))
        || words
            .iter()
            .any(|word| OTHER_WORDS.contains(&word.as_str()))
    {
        Kind::Other
    } else if LAUNCHER.iter().any(|bad| run_on.contains(bad))
        || words
            .iter()
            .any(|word| LAUNCHER_WORDS.contains(&word.as_str()))
    {
        Kind::Launcher
    } else {
        Kind::Game
    }
}

/// `UnityCrashHandler64` gives `unity`, `crash`, `handler`, `64`.
fn words(name: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut last = ' ';
    // "Baldur's" counts as one word.
    for c in name.chars().filter(|c| !matches!(c, '\'' | '’')) {
        if c.is_alphanumeric() {
            let starts = !last.is_alphanumeric()
                || (c.is_uppercase() && last.is_lowercase())
                || c.is_numeric() != last.is_numeric();
            if starts {
                words.push(String::new());
            }
            if let Some(word) = words.last_mut() {
                word.extend(c.to_lowercase());
            }
        }
        last = c;
    }
    words
}

/// Whether this exe could run the game with this title, unlike a launcher, a
/// crash handler and so on.
pub fn watched(exe: &Path, game: &str) -> bool {
    kind(exe, game) == Kind::Game
}

/// Whether this exe's name says installer, editor, anti-cheat and the like.
pub(super) fn is_tool(exe: &Path, game: &str) -> bool {
    kind(exe, game) == Kind::Other
}

fn is_exe(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
}

/// Same file name, whatever the folder: all Latch can tell apart.
pub(super) fn same_name(a: &Path, b: &Path) -> bool {
    match (a.file_name(), b.file_name()) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => false,
    }
}

fn dedup(exes: &mut Vec<PathBuf>) {
    let mut seen = HashSet::new();
    exes.retain(|exe| {
        exe.file_name()
            .is_some_and(|name| seen.insert(name.to_ascii_lowercase()))
    });
}

/// The exes the game `name` in `folder` may run as, best guess first, and
/// whether the first one beats a guess; see the module's notes. `named` holds
/// the ones its store starts.
pub fn resolve(folder: &Path, name: &str, named: &[PathBuf]) -> (Vec<PathBuf>, bool) {
    let mut named: Vec<PathBuf> = named
        .iter()
        .filter(|exe| is_exe(exe) && kind(exe, name) != Kind::Other && exe.is_file())
        .cloned()
        .collect();
    dedup(&mut named);

    let mut runs = named_by_anti_cheat(folder, name, &named);
    let mut proof = !runs.is_empty();
    if runs.is_empty() {
        runs.clone_from(&named);
    }
    runs = runs.iter().flat_map(|exe| starts(exe, name)).collect();
    dedup(&mut runs);
    proof |= runs.iter().any(|exe| is_shipping(exe));
    if runs.len() > 1 {
        // The store asks which to start, like a DirectX 11 and a DirectX 12
        // build.
        return (runs, false);
    }
    if proof {
        return (runs, true);
    }

    let (mut found, complete) = search(folder, name);
    if let [only] = runs.as_slice() {
        // Its name says nothing against it, but `dowser.exe` starts Stellaris
        // and `ffxivboot.exe` Final Fantasy XIV: does another exe fit better?
        let fit = likeness(only, name);
        let bytes = fs::metadata(only).map_or(0, |m| m.len());
        let rival = found.iter().any(|exe| {
            let its = likeness(&exe.path, name);
            kind(&exe.path, name) == Kind::Game
                && !same_name(&exe.path, only)
                && (its > fit || exe.bytes > bytes && (its == fit || fit < 2))
        });
        if !rival {
            return (runs, true);
        }
    }
    found.sort_by_cached_key(|exe| {
        (
            kind(&exe.path, name),
            !is_shipping(&exe.path),
            Reverse(likeness(&exe.path, name)),
            is_32_bit(&exe.path),
            Reverse(exe.bytes),
        )
    });
    let mut exes: Vec<PathBuf> = found.into_iter().map(|exe| exe.path).collect();
    dedup(&mut exes);
    // Unreal's name for the game itself, or the only exe that could run it,
    // leaves nothing to choose.
    let shipping = exes.iter().filter(|exe| is_shipping(exe)).count();
    let games = exes.iter().filter(|exe| watched(exe, name)).count();
    if shipping == 1 || (games == 1 && complete) {
        exes.truncate(1);
        return (exes, true);
    }
    // What the store names stays on offer, even a launcher: some keep running.
    exes.truncate(CHOICES - 1);
    exes.extend(named);
    dedup(&mut exes);
    exes.truncate(CHOICES);
    (exes, false)
}

/// What starting `exe` leaves running: itself, nothing Latch can name for a
/// launcher, or for the small exe at the top of an Unreal game,
/// `Name\Binaries\Win64\Name-Win64-Shipping.exe`. A few games keep that one
/// in `Engine`, and some stores have a platform folder of their own. Fortnite's
/// launcher sits right beside the game.
fn starts(exe: &Path, name: &str) -> Vec<PathBuf> {
    if is_shipping(exe) {
        return vec![exe.to_owned()];
    }
    let launcher = !watched(exe, name);
    let folders = |dir: PathBuf| {
        fs::read_dir(dir)
            .into_iter()
            .flat_map(|entries| entries.flatten().take(ENTRIES))
            .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
            .map(|entry| entry.path())
    };
    let mut shipping: Vec<PathBuf> = exe
        .parent()
        .into_iter()
        .flat_map(|top| folders(top.to_owned()))
        .flat_map(|project| folders(project.join("Binaries")))
        .chain(exe.parent().filter(|_| launcher).map(Path::to_owned))
        .filter_map(|platform| fs::read_dir(platform).ok())
        .flat_map(|dir| dir.flatten().map(|entry| entry.path()))
        .filter(|path| is_shipping(path))
        .collect();
    if shipping.is_empty() && !launcher {
        shipping.push(exe.to_owned());
    }
    shipping
}

fn is_shipping(exe: &Path) -> bool {
    is_exe(exe)
        && kind(exe, "") == Kind::Game
        && exe
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.to_ascii_lowercase().ends_with("-shipping"))
}

/// The games an anti-cheat starts, from the settings it keeps beside them:
/// Easy Anti-Cheat's `EasyAntiCheat\Settings.json`, with a file more for each
/// other build, and `BattlEye`'s `BattlEye\BELauncher.ini`.
fn named_by_anti_cheat(folder: &Path, name: &str, named: &[PathBuf]) -> Vec<PathBuf> {
    // They sit beside the exe the store starts, which may sit further down.
    let beside = named.iter().filter_map(|exe| exe.parent());
    let mut tops: Vec<&Path> = beside.chain([folder]).collect();
    tops.dedup();
    for top in tops {
        let easy = fs::read_dir(top.join("EasyAntiCheat"))
            .into_iter()
            .flat_map(Iterator::flatten)
            .map(|entry| entry.path())
            .filter(|path| {
                let file = path.file_name().unwrap_or_default().to_string_lossy();
                let file = file.to_ascii_lowercase();
                file.starts_with("settings") && file.ends_with("json")
            })
            .filter_map(|path| easy_anti_cheat(&fs::read_to_string(path).ok()?));
        let battl_eye = fs::read(top.join("BattlEye").join("BELauncher.ini"))
            .ok()
            .and_then(|ini| battl_eye(&String::from_utf8_lossy(&ini)));
        let mut exes: Vec<PathBuf> = easy
            .chain(battl_eye)
            .filter_map(|exe| super::inside(top, &exe))
            .filter(|exe| is_exe(exe) && watched(exe, name) && exe.is_file())
            .collect();
        if !exes.is_empty() {
            exes.sort();
            dedup(&mut exes);
            return exes;
        }
    }
    Vec::new()
}

/// `"executable": "Discovery/Binaries/Win64/Discovery.exe"`.
fn easy_anti_cheat(json: &str) -> Option<String> {
    let json: serde_json::Value = serde_json::from_str(json.trim_start_matches('\u{feff}')).ok()?;
    json.as_object()?
        .iter()
        .find(|(key, _)| key.to_ascii_lowercase().starts_with("executable"))
        .and_then(|(_, value)| value.as_str())
        .map(str::to_owned)
}

/// `64BitExe=Game.exe`, or `32BitExe=` where the file names no 64-bit one.
fn battl_eye(ini: &str) -> Option<String> {
    let value = |want: &str| {
        ini.lines()
            .filter_map(|line| line.split_once('='))
            .find(|(key, value)| key.trim().eq_ignore_ascii_case(want) && !value.trim().is_empty())
            .map(|(_, value)| value.trim().trim_matches('"').to_owned())
    };
    value("64BitExe").or_else(|| value("32BitExe"))
}

struct Candidate {
    path: PathBuf,
    bytes: u64,
}

/// Every exe under the folder of the game `name` except the `Kind::Other`
/// ones, and whether the search saw the whole folder.
fn search(folder: &Path, name: &str) -> (Vec<Candidate>, bool) {
    let mut found = Vec::new();
    let mut complete = true;
    let mut left = ENTRIES;
    // Breadth first, to read the top folders before the count runs out.
    let mut level = vec![folder.to_owned()];
    for _ in 0..DEPTH {
        let mut below = Vec::new();
        for dir in level {
            let Ok(entries) = fs::read_dir(&dir) else {
                complete = false;
                continue;
            };
            for entry in entries.flatten() {
                if left == 0 {
                    return (found, false);
                }
                left -= 1;
                let Ok(file_type) = entry.file_type() else {
                    continue;
                };
                let path = entry.path();
                // Not into links, which could lead round in a circle.
                if file_type.is_dir() {
                    if !skipped_folder(&path) {
                        below.push(path);
                    }
                } else if file_type.is_file() && is_exe(&path) && kind(&path, name) != Kind::Other {
                    let bytes = entry.metadata().map_or(0, |m| m.len());
                    found.push(Candidate { path, bytes });
                }
            }
        }
        level = below;
    }
    (found, complete && level.is_empty())
}

/// Folders of installers and tools that come with a game.
fn skipped_folder(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
        let name = n.to_ascii_lowercase();
        ["redist", "easyanticheat", "battleye", "directx", "prereq"]
            .iter()
            .any(|bad| name.contains(bad))
            || ["support", "tools", "installers"].contains(&name.as_str())
    })
}

/// How well an exe's name fits the game's: 3 the same, 2 one holds the other,
/// 1 the first letters (`gta` for Grand Theft Auto), 0 not at all.
fn likeness(exe: &Path, game: &str) -> u8 {
    let Some(stem) = exe.file_stem().and_then(|s| s.to_str()) else {
        return 0;
    };
    // `Game64`, `Game_x64` and `Game-Win64-Shipping` name the game too.
    let stem: String = words(stem)
        .into_iter()
        .filter(|w| !["win", "x", "64", "32", "86", "shipping", "gdk"].contains(&w.as_str()))
        .collect();
    let game = words(game);
    let whole = game.concat();
    let initials: String = game.iter().filter_map(|w| w.chars().next()).collect();
    if stem.is_empty() || whole.is_empty() {
        0
    } else if stem == whole {
        3
    } else if stem.len() > 3 && (whole.contains(&stem) || stem.contains(&whole)) {
        2
    } else {
        u8::from(initials.len() > 1 && stem.starts_with(&initials))
    }
}

/// Of a 32-bit and a 64-bit build, today's PCs run the second.
fn is_32_bit(exe: &Path) -> bool {
    exe.components()
        .filter_map(|part| part.as_os_str().to_str())
        .any(|part| {
            let part = part.to_ascii_lowercase();
            ["win32", "x86", "bin32"].contains(&part.as_str()) || part.ends_with("_x86.exe")
        })
}

/// Find an exe by its file name under `folder`. Of several, prefer 64-bit,
/// then the newest (Heroes of the Storm keeps its last version around).
pub fn find_named(folder: &Path, name: &str) -> Option<PathBuf> {
    search(folder, "")
        .0
        .into_iter()
        .map(|exe| exe.path)
        .filter(|path| same_name(path, Path::new(name)))
        .max_by_key(|path| {
            (
                Reverse(is_32_bit(path)),
                fs::metadata(path).and_then(|m| m.modified()).ok(),
            )
        })
}
