//! The last known path of each game's exe:
//! `%LOCALAPPDATA%\Latch\game-paths.toml`.
//!
//! The config names a game by file name only, and Latch needs the file itself
//! to show the game's icon. It learns the path when the game runs, or from
//! settings, when someone drops the exe there, picks it or types it with its
//! folder. The file caches facts about this PC, so it stays out of the config;
//! deleting it costs nothing but the icons, until each game runs again.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Full paths by game key (the lowercased exe name).
#[derive(Debug, Default)]
pub struct GamePaths {
    file: PathBuf,
    paths: BTreeMap<String, PathBuf>,
}

impl GamePaths {
    /// Read `file`. A missing or broken one counts as empty.
    pub fn load(file: PathBuf) -> Self {
        let paths = fs::read_to_string(&file)
            .ok()
            .and_then(|text| {
                toml::from_str(&text)
                    .map_err(|e| log::warn!("could not read {}: {e}", file.display()))
                    .ok()
            })
            .unwrap_or_default();
        Self { file, paths }
    }

    pub fn get(&self, key: &str) -> Option<&Path> {
        self.paths.get(key).map(PathBuf::as_path)
    }

    /// Remember that `key` lives at `path`.
    pub fn learn(&mut self, key: &str, path: &Path) {
        if self.get(key) != Some(path) {
            self.paths.insert(key.to_owned(), path.to_owned());
            self.save();
        }
    }

    /// Forget a game that left the list.
    pub fn forget(&mut self, key: &str) {
        if self.paths.remove(key).is_some() {
            self.save();
        }
    }

    /// Best effort: without the file, Latch learns each path again.
    fn save(&self) {
        let saved = toml::to_string(&self.paths)
            .map_err(|e| e.to_string())
            .and_then(|text| fs::write(&self.file, text).map_err(|e| e.to_string()));
        if let Err(e) = saved {
            log::warn!("could not save {}: {e}", self.file.display());
        }
    }
}
