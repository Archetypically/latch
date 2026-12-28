//! GOG: the registry has each game's folder, and `goggame-<id>.info` in it
//! lists what Galaxy can start. The game's own entry there says which exe is
//! the game and which is a launcher.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::{FoundGame, Store, inside, skip};

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Info {
    play_tasks: Vec<PlayTask>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct PlayTask {
    is_primary: bool,
    /// `game`, `launcher`, `tool`, `document`.
    category: String,
    path: String,
}

/// The game GOG installed as `id` in `folder`. `exe` is the one its registry
/// key names.
pub fn game(id: &str, name: &str, folder: &Path, exe: Option<&Path>) -> Option<FoundGame> {
    if !folder.is_absolute() {
        skip(Store::Gog, name, "its record has no full folder path");
        return None;
    }
    let info: Info = fs::read_to_string(folder.join(format!("goggame-{id}.info")))
        .ok()
        .and_then(|text| serde_json::from_str(text.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_default();
    let in_folder = |task: &PlayTask| inside(folder, &task.path);
    let is_game = |task: &&PlayTask| task.category.eq_ignore_ascii_case("game");
    // What Galaxy's Play button starts, or the games behind its launcher.
    let primary = info.play_tasks.iter().find(|task| task.is_primary);
    let mut named: Vec<PathBuf> = match primary.filter(is_game) {
        Some(task) => in_folder(task).into_iter().collect(),
        None => info
            .play_tasks
            .iter()
            .filter(is_game)
            .chain(primary)
            .filter_map(in_folder)
            .collect(),
    };
    if named.is_empty() {
        named.extend(exe.map(Path::to_owned));
    }
    FoundGame::new(Store::Gog, name, folder, &named)
}
