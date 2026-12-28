//! Epic: what its launcher installed, with the folder and the exe it starts.
//!
//! Epic rewrote the launcher in the fall of 2026. The new one keeps a journal,
//! `installations.jsonl`: a line for every change to an install, of which the
//! last one counts. It has no titles; those come from the launcher's copy of
//! the store's catalog. The old launcher keeps one JSON `.item` file per
//! install in `Manifests`, a folder the new one deletes when it takes over.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use super::{FoundGame, Store, exe, inside, note, skip};

/// An install, as either launcher records it.
struct Install {
    name: String,
    folder: PathBuf,
    /// Relative to the folder. Add-ons have none.
    exe: String,
    /// It names another install as the one it belongs to. Fortnite does so
    /// too, once someone installs its editor, so this alone makes no add-on.
    belongs: bool,
    /// Epic still downloads it for the first time.
    unfinished: bool,
    /// The store's own labels for its kind, empty if unknown.
    categories: Vec<String>,
}

/// The games in the new launcher's data folder and in the old one's
/// `Manifests`.
pub fn games(data: Option<&Path>, manifests: Option<&Path>) -> Vec<FoundGame> {
    let mut installs: Vec<Install> = data
        .map(journal)
        .into_iter()
        .chain(manifests.map(items))
        .flatten()
        .filter(|install| match reason_to_skip(install) {
            Some(why) => {
                skip(Store::Epic, &install.name, why);
                false
            }
            None => true,
        })
        .collect();
    // Fortnite and its editor share a folder, and either one's record leads
    // to Fortnite's exe. Keep the one that starts a game.
    let key = |install: &Install| {
        super::tidy(&install.folder)
            .to_string_lossy()
            .to_lowercase()
    };
    installs.sort_by_cached_key(|install| {
        let tool = exe::is_tool(Path::new(&install.exe), &install.name);
        (key(install), tool, install.belongs)
    });
    installs.dedup_by(|other, kept| {
        let same = key(other) == key(kept);
        if same && other.name != kept.name {
            let why = format!("{} has the same folder", kept.name);
            skip(Store::Epic, &other.name, &why);
        }
        same
    });
    installs
        .into_iter()
        .filter_map(|install| {
            let named: Vec<PathBuf> = inside(&install.folder, &install.exe).into_iter().collect();
            FoundGame::new(Store::Epic, &install.name, &install.folder, &named)
        })
        .collect()
}

fn reason_to_skip(install: &Install) -> Option<&'static str> {
    // `games`, or `games/edition/base`. Unreal Engine and its parts install
    // the same way.
    let game = |category: &String| {
        category
            .split('/')
            .next()
            .is_some_and(|top| top.eq_ignore_ascii_case("games"))
    };
    if install.belongs && install.exe.trim().is_empty() {
        Some("an add-on")
    } else if install.unfinished {
        Some("Epic still installs it")
    } else if !install.categories.is_empty() && !install.categories.iter().any(game) {
        Some("Epic does not call it a game")
    } else if !install.folder.is_absolute() {
        Some("its record has no full folder path")
    } else {
        None
    }
}

/// The new launcher's installs. Each line of `installations.jsonl` holds one
/// JSON object. Read it loosely: a field of another kind counts as missing.
fn journal(data: &Path) -> Vec<Install> {
    fn text<'a>(line: &'a Value, key: &str) -> &'a str {
        line.get(key).and_then(Value::as_str).unwrap_or_default()
    }
    let is = |line: &Value, key: &str| line.get(key).and_then(Value::as_bool) == Some(true);

    let path = data.join("installations.jsonl");
    let unreadable = |line: usize, why: &dyn Display| {
        note(format!(
            "Epic: could not read line {line} of {}: {why}",
            path.display()
        ));
    };
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) => {
            note(format!("Epic: could not read {}: {e}", path.display()));
            return Vec::new();
        }
    };
    let mut last: BTreeMap<String, Value> = BTreeMap::new();
    for (number, line) in (1..).zip(String::from_utf8_lossy(&bytes).lines()) {
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(line) {
            Ok(line) => match text(&line, "installationId") {
                // The first line describes the file.
                "" if number == 1 => {}
                "" => unreadable(number, &"it has no installationId"),
                id => {
                    last.insert(id.to_owned(), line);
                }
            },
            Err(e) => unreadable(number, &e),
        }
    }
    // Epic uninstalled these. Such a line has little else in it.
    last.retain(|_, line| !is(line, "deleted"));
    if last.is_empty() {
        return Vec::new();
    }
    let catalog = catalog(&data.join("cache"));
    last.values()
        .map(|line| {
            let folder = PathBuf::from(text(line, "dir"));
            let listing = catalog
                .iter()
                .find_map(|catalog| catalog.get("items")?.get(text(line, "itemId"))?.get("item"));
            let belongs = !text(line, "parentInstallationId").is_empty();
            let name = match listing.map_or("", |item| text(item, "title").trim()) {
                // An add-on has its game's folder.
                "" if belongs => text(line, "artifactId").to_owned(),
                "" => super::tidy(&folder)
                    .file_name()
                    .map_or_default(|name| name.to_string_lossy().into_owned()),
                title => title.to_owned(),
            };
            Install {
                name,
                folder,
                exe: text(line, "launchExecutable").to_owned(),
                belongs,
                // `complete` turns false during an update too, but then the
                // game has a version.
                unfinished: !is(line, "complete") && text(line, "version").is_empty(),
                categories: listing.map_or_default(categories),
            }
        })
        .collect()
}

/// The store's data on what the account owns: `catalog-cache.json`, in a
/// folder named after the server it came from.
fn catalog(cache: &Path) -> Vec<Value> {
    let found: Vec<Value> = fs::read_dir(cache)
        .into_iter()
        .flat_map(Iterator::flatten)
        .filter_map(|server| fs::read(server.path().join("catalog-cache.json")).ok())
        .filter_map(|json| serde_json::from_slice(&json).ok())
        .collect();
    if found.is_empty() {
        note("Epic: could not read catalog-cache.json, so titles come from the folders".to_owned());
    }
    found
}

/// `"categories": [{ "path": "games" }]`.
fn categories(listing: &Value) -> Vec<String> {
    listing
        .get("categories")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|category| category.get("path").unwrap_or(category).as_str())
        .map(str::to_owned)
        .collect()
}

/// An `.item` file.
#[derive(Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
struct Item {
    #[serde(rename = "bIsIncompleteInstall")]
    incomplete: bool,
    display_name: String,
    install_location: String,
    launch_executable: String,
    app_name: String,
    /// The game this belongs to; for a game, its own `AppName`.
    main_game_app_name: String,
    app_categories: Vec<String>,
}

/// The old launcher's installs.
fn items(manifests: &Path) -> Vec<Install> {
    fs::read_dir(manifests)
        .into_iter()
        .flat_map(Iterator::flatten)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("item"))
        })
        .filter_map(|path| {
            let unreadable =
                |e: &dyn Display| note(format!("Epic: could not read {}: {e}", path.display()));
            let text = fs::read_to_string(&path).map_err(|e| unreadable(&e)).ok()?;
            serde_json::from_str::<Item>(&text)
                .map_err(|e| unreadable(&e))
                .ok()
        })
        .map(|item| Install {
            belongs: !item.main_game_app_name.is_empty()
                && item.main_game_app_name != item.app_name,
            name: item.display_name,
            folder: PathBuf::from(item.install_location),
            exe: item.launch_executable,
            unfinished: item.incomplete,
            categories: item.app_categories,
        })
        .collect()
}
