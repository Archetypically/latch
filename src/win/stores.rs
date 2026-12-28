//! Where the game stores keep their records on this PC, handed to the
//! readers in [`crate::core::stores`]. A store that is not installed has none
//! of these, and gives no games.

use std::path::{Path, PathBuf};
use std::time::Instant;

use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::core::HSTRING;
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};

use crate::core::stores::{FoundGame, battle_net, epic, gog, note, steam, xbox};

/// A store's name, for the log, and what reads it.
type Reader = (&'static str, fn() -> Vec<FoundGame>);

/// Every game the stores installed. Reads a few files per game, so call it
/// off the UI thread.
pub fn installed_games() -> Vec<FoundGame> {
    let began = Instant::now();
    // Each store waits on the disk, not on the processor.
    let games: Vec<(&str, Vec<FoundGame>)> = std::thread::scope(|scope| {
        let stores: [Reader; 5] = [
            ("Steam", steam_games),
            ("Battle.net", battle_net_games),
            ("Epic", epic_games),
            ("GOG", gog_games),
            ("Xbox", xbox_games),
        ];
        stores
            .map(|(name, read)| (name, scope.spawn(read)))
            .into_iter()
            .map(|(name, games)| (name, games.join().unwrap_or_default()))
            .collect()
    });
    let counts: Vec<String> = games
        .iter()
        .map(|(name, games)| format!("{name} {}", games.len()))
        .collect();
    log::info!(
        "found installed games in {} ms: {}",
        began.elapsed().as_millis(),
        counts.join(", ")
    );
    games.into_iter().flat_map(|(_, games)| games).collect()
}

fn text(key: &Key, name: &str) -> Option<String> {
    key.get_string(name).ok().filter(|text| !text.is_empty())
}

fn steam_games() -> Vec<FoundGame> {
    let root = CURRENT_USER
        .open(r"Software\Valve\Steam")
        .ok()
        .and_then(|key| text(&key, "SteamPath"))
        .or_else(|| {
            let key = LOCAL_MACHINE
                .open(r"SOFTWARE\WOW6432Node\Valve\Steam")
                .ok()?;
            text(&key, "InstallPath")
        });
    let Some(root) = root else {
        note("Steam: found no folder in the registry".to_owned());
        return Vec::new();
    };
    steam::games(Path::new(&root))
}

/// `C:\ProgramData`, shared by every account.
fn program_data() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(PathBuf::from)
}

fn battle_net_games() -> Vec<FoundGame> {
    let db =
        program_data().and_then(|dir| std::fs::read(dir.join(r"Battle.net\Agent\product.db")).ok());
    let Some(db) = db else {
        note("Battle.net: found no product.db".to_owned());
        return Vec::new();
    };
    battle_net::games(&db)
}

fn epic_games() -> Vec<FoundGame> {
    // The new launcher keeps its data in the account, the old one on the PC.
    // Each notes the folder in the registry, in case it moved.
    let said = |root: &Key, key: &str| {
        let key = root.open(key).ok()?;
        text(&key, "AppDataPath").map(PathBuf::from)
    };
    let usual =
        std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("com.epicgames.eglv2"));
    let new = usual
        .into_iter()
        .chain(said(CURRENT_USER, r"Software\Epic Games\EpicGamesLauncher"))
        .find(|dir| dir.join("installations.jsonl").is_file());
    let usual = program_data().map(|dir| dir.join(r"Epic\EpicGamesLauncher\Data"));
    let old = usual
        .into_iter()
        .chain(said(
            LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Epic Games\EpicGamesLauncher",
        ))
        .map(|dir| dir.join("Manifests"))
        .find(|dir| dir.is_dir());
    if new.is_none() && old.is_none() {
        note("Epic: found no installations.jsonl and no Manifests folder".to_owned());
    }
    epic::games(new.as_deref(), old.as_deref())
}

fn gog_games() -> Vec<FoundGame> {
    let Ok(games) = LOCAL_MACHINE.open(r"SOFTWARE\WOW6432Node\GOG.com\Games") else {
        note("GOG: found no games in the registry".to_owned());
        return Vec::new();
    };
    let Ok(ids) = games.keys() else {
        return Vec::new();
    };
    ids.filter_map(|id| {
        let key = games.open(&id).ok()?;
        let (Some(name), Some(path)) = (text(&key, "gameName"), text(&key, "path")) else {
            note(format!(
                "GOG: skipped {id}: its record has no name or no folder"
            ));
            return None;
        };
        // An add-on names the game it needs.
        if text(&key, "dependsOn").is_some() {
            note(format!("GOG: skipped {name}: an add-on"));
            return None;
        }
        gog::game(
            &id,
            &name,
            Path::new(&path),
            text(&key, "exe").as_deref().map(Path::new),
        )
    })
    .collect()
}

fn xbox_games() -> Vec<FoundGame> {
    let mut drives = fixed_drives();
    drives.retain(|drive| drive.join(".GamingRoot").is_file());
    if drives.is_empty() {
        note("Xbox: found no .GamingRoot file on a drive".to_owned());
    }
    drives.iter().flat_map(|drive| xbox::games(drive)).collect()
}

/// `C:\` and the other drives inside this PC. A network drive could take
/// long to answer, and the Xbox app installs on none.
fn fixed_drives() -> Vec<PathBuf> {
    // `DRIVE_FIXED`, which the windows crate keeps in a module of its own.
    const FIXED: u32 = 3;
    // SAFETY: a plain call with no preconditions.
    let present = unsafe { GetLogicalDrives() };
    ('A'..='Z')
        .enumerate()
        .filter(|(bit, _)| present & (1 << bit) != 0)
        .map(|(_, letter)| format!(r"{letter}:\"))
        // SAFETY: the string is null-terminated and outlives the call.
        .filter(|root| unsafe { GetDriveTypeW(&HSTRING::from(root.as_str())) } == FIXED)
        .map(PathBuf::from)
        .collect()
}
