//! Steam: `libraryfolders.vdf` lists the library folders, an
//! `appmanifest_<id>.acf` in each names every installed app and its folder,
//! and Steam's own copy of the store's data, `appcache`, gives each app's
//! kind and the exe Steam starts.
//!
//! The last one holds binary data and changes with the client.
//! `SteamDatabase`'s `SteamAppInfo` documents it; Latch reads versions 40 and
//! 41 (one `appinfo.vdf`) and 42 (256 files in `appinfo\`, since November
//! 2026). From any other version Latch still has the folder, and guesses there.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::{FoundGame, Store, inside, note, skip, u32_at};

/// The games in every library of the Steam at `root`.
pub fn games(root: &Path) -> Vec<FoundGame> {
    let mut apps: Vec<App> = libraries(root)
        .iter()
        .flat_map(|library| installed(library))
        .collect();
    apps.sort_by_key(|app| app.id);
    apps.dedup_by_key(|app| app.id);
    let ids: Vec<u32> = apps.iter().map(|app| app.id).collect();
    let mut known = app_info(&root.join("appcache"), &ids);
    if known.is_empty() && !apps.is_empty() {
        log::info!("steam: could not read appcache, so exe names come from the folders");
    }
    apps.into_iter()
        .filter_map(|app| {
            let info = known.remove(&app.id);
            let game = match info.as_ref().and_then(|info| info.kind.as_deref()) {
                Some(kind) => ["game", "demo", "beta"]
                    .iter()
                    .any(|want| kind.eq_ignore_ascii_case(want)),
                None => !tool_by_name(&app.name),
            };
            if !game {
                let why = match info {
                    Some(_) => "Steam does not call it a game",
                    None => "its name says tool",
                };
                skip(Store::Steam, &app.name, why);
                return None;
            }
            let named: Vec<PathBuf> = info
                .into_iter()
                .flat_map(|info| info.starts)
                .filter_map(|exe| inside(&app.folder, &exe))
                .collect();
            FoundGame::new(Store::Steam, &app.name, &app.folder, &named)
        })
        .collect()
}

/// Steam's own tools install beside the games.
fn tool_by_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "steamworks",
        "redistributable",
        "proton",
        "steam linux",
        "dedicated server",
        "soundtrack",
    ]
    .iter()
    .any(|tool| name.contains(tool))
}

/// An installed app.
struct App {
    id: u32,
    name: String,
    folder: PathBuf,
}

/// Every library folder: Steam's own and those on other drives.
fn libraries(root: &Path) -> Vec<PathBuf> {
    let mut found = vec![root.to_owned()];
    let listed = fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf"))
        .ok()
        .and_then(|text| parse_text(&text));
    if let Some(folders) = listed.as_ref().and_then(|v| v.get("libraryfolders")) {
        for (_, library) in folders.entries() {
            // `"1" { "path" "D:\\SteamLibrary" }`, or before 2021 only the path.
            let path = library.get("path").unwrap_or(library).text();
            found.extend(path.map(PathBuf::from).filter(|path| path.is_absolute()));
        }
    }
    let mut seen = Vec::new();
    found.retain(|path| {
        // The file lists Steam's own folder too, in another case or slash.
        let key = path
            .to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase();
        let new = !seen.contains(&key);
        seen.push(key);
        new
    });
    found
}

/// The apps installed in one library.
fn installed(library: &Path) -> Vec<App> {
    let apps = library.join("steamapps");
    let Ok(entries) = fs::read_dir(&apps) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with("appmanifest_") && name.ends_with(".acf")
        })
        .filter_map(|entry| {
            let manifest = fs::read_to_string(entry.path())
                .ok()
                .and_then(|text| parse_text(&text));
            let Some(state) = manifest.as_ref().and_then(|m| m.get("AppState")) else {
                note(format!("Steam: could not read {}", entry.path().display()));
                return None;
            };
            let text = |key| state.get(key).and_then(Value::text);
            // Bit 4 says installed; an update sets others beside it. Without
            // it Steam still fetches the game for the first time.
            let flags: u32 = text("StateFlags").and_then(|f| f.parse().ok()).unwrap_or(4);
            if flags & 4 == 0 {
                let name = text("name").unwrap_or_default();
                skip(Store::Steam, name, "Steam still installs it");
                return None;
            }
            let folder = inside(&apps.join("common"), text("installdir")?)?;
            Some(App {
                id: text("appid")?.parse().ok()?,
                name: text("name")?.to_owned(),
                folder,
            })
        })
        .collect()
}

/// Keys and values in order. Entries share their keys, because a file repeats
/// the same few thousands of times.
type Entries = Vec<(Rc<str>, Value)>;

/// A value in Valve's `KeyValues` format.
#[derive(Debug, Default)]
enum Value {
    Text(String),
    Table(Entries),
    /// A kind Latch has no use for.
    #[default]
    Other,
}

impl Value {
    /// The entry with this key; Steam compares them blind to case.
    fn get(&self, key: &str) -> Option<&Self> {
        self.entries()
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, value)| value)
    }

    fn entries(&self) -> &[(Rc<str>, Self)] {
        match self {
            Self::Table(entries) => entries,
            _ => &[],
        }
    }

    fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) if !text.is_empty() => Some(text),
            _ => None,
        }
    }
}

/// How deep tables may nest: far past real files, and short of the stack.
const NESTING: usize = 32;

/// `"key" "value"` and `"key" { ... }`, with `\\` and `\"` escaped. `None` if
/// the braces do not match, as in a file cut short.
fn parse_text(text: &str) -> Option<Value> {
    let mut open: Vec<(Rc<str>, Entries)> = vec![("".into(), Vec::new())];
    let mut key: Option<Rc<str>> = None;
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' => {
                if open.len() > NESTING {
                    return None;
                }
                open.push((key.take()?, Vec::new()));
            }
            '}' => {
                let (name, table) = open.pop()?;
                open.last_mut()?.1.push((name, Value::Table(table)));
            }
            '"' => {
                let mut word = String::new();
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => word.push(chars.next()?),
                        c => word.push(c),
                    }
                }
                match key.take() {
                    Some(key) => open.last_mut()?.1.push((key, Value::Text(word))),
                    None => key = Some(word.into()),
                }
            }
            '/' if chars.peek() == Some(&'/') => {
                chars.by_ref().find(|&c| c == '\n');
            }
            _ => {}
        }
    }
    match (open.pop(), open.is_empty()) {
        (Some((_, table)), true) => Some(Value::Table(table)),
        _ => None,
    }
}

/// What Steam's own data says about an app.
#[derive(Debug, Default)]
struct Info {
    /// `Game`, `Tool`, `Demo` and so on.
    kind: Option<String>,
    /// What Steam starts on Windows, relative to the app's folder.
    starts: Vec<String>,
}

impl Info {
    fn from(app: &Value) -> Self {
        let app = app.get("appinfo").unwrap_or(app);
        let kind = app
            .get("common")
            .and_then(|common| common.get("type")?.text())
            .map(str::to_owned);
        let launch = app
            .get("config")
            .and_then(|config| config.get("launch"))
            .map_or(&[][..], Value::entries);
        let mut launch: Vec<&Value> = launch
            .iter()
            .map(|(_, option)| option)
            .filter(|option| starts_the_game(option))
            .collect();
        // Steam starts the 64-bit build by itself on a 64-bit Windows.
        let bits = |option: &Value| {
            option
                .get("config")?
                .get("osarch")?
                .text()
                .map(str::to_owned)
        };
        if launch.iter().any(|o| bits(o).as_deref() == Some("64")) {
            launch.retain(|o| bits(o).as_deref() != Some("32"));
        }
        let starts = launch
            .into_iter()
            .filter_map(|option| option.get("executable")?.text().map(str::to_owned))
            .collect();
        Self { kind, starts }
    }
}

/// Whether a launch option starts the game as most people play it, on
/// Windows: not a server, an editor, a VR mode or a beta branch.
fn starts_the_game(option: &Value) -> bool {
    let kind = option.get("type").and_then(Value::text).unwrap_or_default();
    let kind = kind.to_ascii_lowercase();
    let plain =
        kind.is_empty() || kind == "default" || kind == "none" || kind.starts_with("option");
    let config = option.get("config");
    let says = |key| config.and_then(|c| c.get(key)?.text()).unwrap_or_default();
    let os = says("oslist").to_ascii_lowercase();
    plain && (os.is_empty() || os.contains("windows")) && says("betakey").is_empty()
}

/// The size of an entry's fields between its size and its data.
const V40_HEADER: usize = 4 + 4 + 8 + 20 + 4 + 20;
/// No app comes near this; a larger number means Latch misread the file.
const ENTRY_LIMIT: u32 = 64 << 20;

/// Steam's data for the apps in `ids`, as far as Latch can read it.
fn app_info(appcache: &Path, ids: &[u32]) -> HashMap<u32, Info> {
    let one = appcache.join("appinfo.vdf");
    if one.is_file() {
        return read_one(&one, ids).unwrap_or_default();
    }
    let shards = appcache.join("appinfo");
    let mut found = HashMap::new();
    for shard in 0..=u8::MAX {
        let ids: Vec<u32> = ids
            .iter()
            .copied()
            .filter(|&id| shard_of(id) == shard)
            .collect();
        if !ids.is_empty()
            && let Ok(bytes) = fs::read(shards.join(format!("appinfo_{shard:02x}.vdf")))
        {
            read_shard(&bytes, &ids, &mut found);
        }
    }
    found
}

/// Versions 40 and 41: every app the account can see, one after another.
/// Skips from entry to entry, since the file runs to tens of megabytes.
fn read_one(path: &Path, ids: &[u32]) -> Option<HashMap<u32, Info>> {
    let mut file = BufReader::new(File::open(path).ok()?);
    let four = |file: &mut BufReader<File>| {
        let mut bytes = [0; 4];
        file.read_exact(&mut bytes).ok()?;
        Some(u32::from_le_bytes(bytes))
    };
    let magic = four(&mut file)?;
    let _universe = four(&mut file)?;
    let keys = match magic {
        0x0756_4428 => None,
        0x0756_4429 => {
            let low = four(&mut file)?;
            let high = four(&mut file)?;
            let first = file.stream_position().ok()?;
            let table = u64::from(low) | u64::from(high) << 32;
            file.seek(SeekFrom::Start(table)).ok()?;
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).ok()?;
            file.seek(SeekFrom::Start(first)).ok()?;
            Some(strings(bytes.get(4..)?))
        }
        _ => {
            log::info!("steam: appinfo.vdf has version {magic:#010x}, which Latch cannot read");
            return None;
        }
    };
    let mut found = HashMap::new();
    // An entry cut short leaves the ones before it good.
    while found.len() < ids.len() {
        let Some(id) = four(&mut file).filter(|&id| id != 0) else {
            break;
        };
        let Some(size) = four(&mut file).filter(|&size| size <= ENTRY_LIMIT) else {
            break;
        };
        if ids.contains(&id) {
            let mut entry = vec![0; size as usize];
            if file.read_exact(&mut entry).is_err() {
                break;
            }
            if let Some(app) = entry
                .get(V40_HEADER..)
                .and_then(|data| parse_binary(data, keys.as_deref()))
            {
                found.insert(id, Info::from(&app));
            }
        } else if file.seek_relative(i64::from(size)).is_err() {
            break;
        }
    }
    Some(found)
}

/// Version 42 spreads the apps over 256 files by a hash of their id.
const fn shard_of(id: u32) -> u8 {
    let mut h = id;
    h ^= h >> 16;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 16;
    (h & 0xFF) as u8
}

/// One of version 42's files: a header, an index, the keys, the data.
fn read_shard(bytes: &[u8], ids: &[u32], found: &mut HashMap<u32, Info>) {
    let mut read = || -> Option<()> {
        if u32_at(bytes, 0)? != 0x0756_442A {
            return None;
        }
        let count = u32_at(bytes, 16)?;
        let index = 44;
        let keys = index + u32_at(bytes, 20)? as usize;
        let data = keys + u32_at(bytes, 28)? as usize;
        let names = strings(bytes.get(keys..data)?);
        let mut at = index;
        for _ in 0..count {
            let id = u32_at(bytes, at)?;
            if ids.contains(&id) {
                // The data opens with its own 20-byte hash.
                let from = data.checked_add(u32_at(bytes, at + 4)? as usize)?;
                let to = from.checked_add(u32_at(bytes, at + 8)? as usize)?;
                let app = parse_binary(bytes.get(from.checked_add(20)?..to)?, Some(&names));
                if let Some(app) = app {
                    found.insert(id, Info::from(&app));
                }
            }
            // The entry's fixed start, then as much as it says follows.
            at = at.checked_add(16 + u32_at(bytes, at + 12)? as usize)?;
        }
        Some(())
    };
    if read().is_none() {
        log::info!("steam: could not read all of one appinfo file");
    }
}

/// Null-terminated strings, back to back.
fn strings(bytes: &[u8]) -> Vec<Rc<str>> {
    bytes
        .split(|&b| b == 0)
        .map(|s| String::from_utf8_lossy(s).into())
        .collect()
}

/// Binary `KeyValues`. With `keys`, each key gives a number into that list.
fn parse_binary(bytes: &[u8], keys: Option<&[Rc<str>]>) -> Option<Value> {
    fn text(bytes: &[u8], at: &mut usize) -> Option<String> {
        let rest = bytes.get(*at..)?;
        let end = rest.iter().position(|&b| b == 0)?;
        *at += end + 1;
        Some(String::from_utf8_lossy(&rest[..end]).into_owned())
    }
    fn table(
        bytes: &[u8],
        at: &mut usize,
        keys: Option<&[Rc<str>]>,
        depth: usize,
    ) -> Option<Value> {
        let mut entries = Vec::new();
        loop {
            let Some(&kind) = bytes.get(*at) else {
                // The outermost table may end with the data.
                return (depth == 0).then_some(Value::Table(entries));
            };
            *at += 1;
            if kind == 0x08 || kind == 0x0B {
                return Some(Value::Table(entries));
            }
            let key = match keys {
                Some(keys) => {
                    let index = u32_at(bytes, *at)? as usize;
                    *at += 4;
                    keys.get(index)?.clone()
                }
                None => text(bytes, at)?.into(),
            };
            let value = match kind {
                0x00 if depth < NESTING => table(bytes, at, keys, depth + 1)?,
                0x01 => Value::Text(text(bytes, at)?),
                // A number, a decimal, a pointer, a color.
                0x02 | 0x03 | 0x04 | 0x06 => {
                    let number = u32_at(bytes, *at)?;
                    *at += 4;
                    if kind == 0x02 {
                        Value::Text(number.to_string())
                    } else {
                        Value::Other
                    }
                }
                // 64-bit numbers.
                0x07 | 0x0A => {
                    *at += 8;
                    Value::Other
                }
                _ => return None,
            };
            entries.push((key, value));
        }
    }
    table(bytes, &mut 0, keys, 0)
}
