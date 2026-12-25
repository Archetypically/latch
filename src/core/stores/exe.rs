//! Which exe in a game's folder is the game.
//!
//! Stores name the program they start, which is often not the one that keeps
//! running: a launcher, an anti-cheat's starter, or the small exe Unreal puts
//! at the top of the folder. In order of trust:
//!
//! 1. The anti-cheat's own settings name the game it starts.
//! 2. Unreal's `Binaries\Win64\...-Shipping.exe` is the game.
//! 3. The exe the store starts, unless its name says launcher.
//! 4. Otherwise every exe in the folder that could be it, best guess first.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// How deep under the install folder a game's exe may sit, and how many
/// folder entries a search reads before it stops, so one huge folder cannot
/// hold up the rest.
const DEPTH: usize = 5;
const ENTRIES: usize = 20_000;
/// The most exes offered when a person has to choose.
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
const OTHER: [&str; 24] = [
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
const LAUNCHER: [&str; 3] = ["launcher", "bootstrapper", "startprotectedgame"];
/// `PlayGTAV.exe`, `start_game.exe`.
const LAUNCHER_WORDS: [&str; 4] = ["play", "start", "launch", "boot"];

fn kind(exe: &Path) -> Kind {
    let Some(stem) = exe.file_stem().and_then(|s| s.to_str()) else {
        return Kind::Other;
    };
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
    // "Baldur's" is one word.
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

/// Whether Latch would engage for this exe's name: not a launcher, a crash
/// handler and so on.
pub fn watched(exe: &Path) -> bool {
    kind(exe) == Kind::Game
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
/// whether the first one is more than a guess; see the module's notes.
/// `named` are the ones its store starts.
pub fn resolve(folder: &Path, name: &str, named: &[PathBuf]) -> (Vec<PathBuf>, bool) {
    let mut named: Vec<PathBuf> = named
        .iter()
        .filter(|exe| is_exe(exe) && kind(exe) != Kind::Other && exe.is_file())
        .cloned()
        .collect();
    dedup(&mut named);

    // More than one here when the store asks which to start, like a DirectX
    // 11 and a DirectX 12 build.
    let mut runs: Vec<PathBuf> = match named_by_anti_cheat(folder, &named) {
        Some(exe) => starts(&exe),
        None => named.iter().flat_map(|exe| starts(exe)).collect(),
    };
    dedup(&mut runs);
    if !runs.is_empty() {
        let sure = runs.len() == 1;
        return (runs, sure);
    }

    let (mut found, complete) = search(folder);
    found.sort_by_cached_key(|exe| {
        (
            kind(&exe.path),
            !is_shipping(&exe.path),
            Reverse(likeness(&exe.path, name)),
            is_32_bit(&exe.path),
            Reverse(exe.bytes),
        )
    });
    let mut exes: Vec<PathBuf> = found.into_iter().map(|exe| exe.path).collect();
    dedup(&mut exes);
    // Unreal's name for the game itself, or the only exe that could be it,
    // leaves nothing to choose.
    let count = |test: fn(&Path) -> bool| exes.iter().filter(|exe| test(exe)).count();
    if count(is_shipping) == 1 || (count(watched) == 1 && complete) {
        exes.truncate(1);
        return (exes, true);
    }
    // A launcher the store names stays on offer, last: some do keep running.
    exes.extend(named);
    dedup(&mut exes);
    exes.truncate(CHOICES);
    (exes, false)
}

/// What starting `exe` leaves running: itself, nothing Latch can name if it
/// is a launcher, or for the small exe at the top of an Unreal game,
/// `Name\Binaries\Win64\Name-Win64-Shipping.exe`.
fn starts(exe: &Path) -> Vec<PathBuf> {
    if is_shipping(exe) {
        return vec![exe.to_owned()];
    }
    let mut shipping: Vec<PathBuf> = exe
        .parent()
        .and_then(|top| fs::read_dir(top).ok())
        .into_iter()
        .flat_map(|top| top.flatten().take(ENTRIES))
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|entry| !entry.file_name().eq_ignore_ascii_case("Engine"))
        .flat_map(|entry| {
            let binaries = entry.path().join("Binaries");
            ["Win64", "WinGDK"].map(|platform| binaries.join(platform))
        })
        .filter_map(|dir| fs::read_dir(dir).ok())
        .flat_map(|dir| dir.flatten().map(|entry| entry.path()))
        .filter(|path| is_shipping(path))
        .collect();
    if shipping.is_empty() && watched(exe) {
        shipping.push(exe.to_owned());
    }
    shipping
}

fn is_shipping(exe: &Path) -> bool {
    is_exe(exe)
        && kind(exe) == Kind::Game
        && exe
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.to_ascii_lowercase().ends_with("-shipping"))
}

/// The game an anti-cheat starts, from the settings it keeps beside it: Easy
/// Anti-Cheat's `EasyAntiCheat\Settings.json`, `BattlEye`'s
/// `BattlEye\BELauncher.ini`.
fn named_by_anti_cheat(folder: &Path, named: &[PathBuf]) -> Option<PathBuf> {
    // They sit beside the exe the store starts, which may be further down.
    let beside = named.iter().filter_map(|exe| exe.parent());
    let mut tops: Vec<&Path> = beside.chain([folder]).collect();
    tops.dedup();
    tops.into_iter().find_map(|top| {
        let easy = fs::read_to_string(top.join("EasyAntiCheat").join("Settings.json"))
            .ok()
            .and_then(|text| easy_anti_cheat(&text));
        let exe = easy.or_else(|| {
            let ini = fs::read(top.join("BattlEye").join("BELauncher.ini")).ok()?;
            battl_eye(&String::from_utf8_lossy(&ini))
        })?;
        let exe = super::inside(top, &exe)?;
        (is_exe(&exe) && kind(&exe) == Kind::Game && exe.is_file()).then_some(exe)
    })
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

/// `64BitExe=Game.exe`, or `32BitExe=` where that is all there is.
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

/// Every exe under `folder` that is not plainly something else, and whether
/// the search saw the whole folder.
fn search(folder: &Path) -> (Vec<Candidate>, bool) {
    let mut found = Vec::new();
    let mut left = ENTRIES;
    // Breadth first, so the top folders are read before the count runs out.
    let mut level = vec![folder.to_owned()];
    for _ in 0..DEPTH {
        let mut below = Vec::new();
        for dir in level {
            let Ok(entries) = fs::read_dir(&dir) else {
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
                } else if file_type.is_file() && is_exe(&path) && kind(&path) != Kind::Other {
                    let bytes = entry.metadata().map_or(0, |m| m.len());
                    found.push(Candidate { path, bytes });
                }
            }
        }
        level = below;
    }
    (found, true)
}

/// Folders of installers and tools that come with a game.
fn skipped_folder(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
        let name = n.to_ascii_lowercase();
        ["redist", "easyanticheat", "battleye", "directx", "prereq"]
            .iter()
            .any(|bad| name.contains(bad))
            || ["engine", "support", "tools", "installers"].contains(&name.as_str())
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

/// Find an exe by its file name under `folder`, the newest one if it is there
/// more than once (Heroes of the Storm keeps its last version around).
pub fn find_named(folder: &Path, name: &str) -> Option<PathBuf> {
    search(folder)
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
