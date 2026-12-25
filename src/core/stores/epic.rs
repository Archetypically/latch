//! Epic: one JSON `.item` file per install in the launcher's `Manifests`
//! folder, with the folder and the exe it starts.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::{FoundGame, Store, inside};

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[derive(Default)]
struct Manifest {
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

/// The games in the launcher's `Manifests` folder.
pub fn games(manifests: &Path) -> Vec<FoundGame> {
    let Ok(entries) = fs::read_dir(manifests) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("item"))
        })
        .filter_map(|path| {
            let text = fs::read_to_string(&path).ok()?;
            serde_json::from_str::<Manifest>(&text)
                .map_err(|e| log::info!("epic: could not read {}: {e}", path.display()))
                .ok()
        })
        .filter_map(|item| game(&item))
        .collect()
}

fn game(item: &Manifest) -> Option<FoundGame> {
    let add_on = !item.main_game_app_name.is_empty() && item.main_game_app_name != item.app_name;
    // Unreal Engine and its parts install the same way.
    let not_a_game = !item.app_categories.is_empty()
        && !item
            .app_categories
            .iter()
            .any(|c| c.eq_ignore_ascii_case("games"));
    let folder = PathBuf::from(&item.install_location);
    if item.incomplete || add_on || not_a_game || !folder.is_absolute() {
        return None;
    }
    let named: Vec<PathBuf> = inside(&folder, &item.launch_executable)
        .into_iter()
        .collect();
    FoundGame::new(Store::Epic, &item.display_name, &folder, &named)
}
