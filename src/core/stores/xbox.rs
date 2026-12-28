//! Xbox and Game Pass: each drive with games has a `.GamingRoot` file that
//! names their folder, and every game there carries `MicrosoftGame.config`
//! with its exe and title.

use std::fs;
use std::path::{Path, PathBuf};

use super::{FoundGame, Store, inside, note, u32_at};

/// The games on the drive at `root`, such as `D:\`.
pub fn games(root: &Path) -> Vec<FoundGame> {
    let Ok(bytes) = fs::read(root.join(".GamingRoot")) else {
        return Vec::new();
    };
    game_folders(root, &bytes)
        .into_iter()
        .filter_map(|folder| fs::read_dir(folder).ok())
        .flat_map(|entries| entries.flatten().map(|entry| entry.path()))
        .filter_map(|game| self::game(&game))
        .collect()
}

/// `RGBX`, a count, then that many null-ended UTF-16 paths on this drive.
fn game_folders(root: &Path, bytes: &[u8]) -> Vec<PathBuf> {
    if !bytes.starts_with(b"RGBX") {
        return Vec::new();
    }
    let count = u32_at(bytes, 4).unwrap_or(0).min(255) as usize;
    let units: Vec<u16> = bytes[8.min(bytes.len())..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .collect();
    units
        .split(|&unit| unit == 0)
        .take(count)
        .filter_map(|path| inside(root, &String::from_utf16_lossy(path)))
        .collect()
}

fn game(folder: &Path) -> Option<FoundGame> {
    let content = folder.join("Content");
    let config = content.join("MicrosoftGame.config");
    let unreadable = |e: &dyn std::fmt::Display| {
        note(format!("Xbox: could not read {}: {e}", config.display()));
    };
    // Other folders sit among the games.
    if !config.is_file() {
        return None;
    }
    let text = fs::read_to_string(&config)
        .map_err(|e| unreadable(&e))
        .ok()?;
    let xml = roxmltree::Document::parse(text.trim_start_matches('\u{feff}'))
        .map_err(|e| unreadable(&e))
        .ok()?;
    let named: Vec<PathBuf> = xml
        .descendants()
        .filter(|node| node.has_tag_name("Executable"))
        .filter(|exe| exe.attribute("IsDevOnly") != Some("true"))
        .filter(|exe| {
            exe.attribute("TargetDeviceFamily")
                .is_none_or(|family| family.eq_ignore_ascii_case("PC"))
        })
        .filter(|exe| exe.attribute("Architecture") != Some("ARM64"))
        .filter_map(|exe| inside(&content, exe.attribute("Name")?))
        .collect();
    // The title may point into the package's resources, which only Windows
    // can look up; the folder has the title too.
    let title = xml
        .descendants()
        .find(|node| node.has_tag_name("ShellVisuals"))
        .and_then(|visuals| visuals.attribute("DefaultDisplayName"))
        .filter(|title| !title.starts_with("ms-resource:"))
        .map_or_else(
            || folder.file_name().map(|n| n.to_string_lossy().into_owned()),
            |title| Some(title.to_owned()),
        )?;
    FoundGame::new(Store::Xbox, &title, &content, &named)
}
