//! Games the stores installed on this PC, and the exe each one runs as.
//!
//! Latch watches for an exe's file name, so a wrong one means it never
//! engages and never says why. Each result therefore has a
//! [`FoundGame::sure`]: true when the store, or the game's own files, settle
//! the exe. When nothing does, [`FoundGame::exes`] holds the candidates, for a
//! person to choose.
//!
//! Reading only: nothing here writes, runs a game or goes online. Every file
//! can go missing, stop halfway or come from a newer store client, so a
//! reader skips what it cannot make sense of. The Windows side, `win::stores`,
//! finds the folders and registry values and calls these.

pub mod battle_net;
pub mod epic;
mod exe;
pub mod gog;
pub mod steam;
pub mod xbox;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use exe::watched;

/// Where a game came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Store {
    Steam,
    BattleNet,
    Epic,
    Gog,
    Xbox,
}

impl Store {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Steam => "Steam",
            Self::BattleNet => "Battle.net",
            Self::Epic => "Epic",
            Self::Gog => "GOG",
            Self::Xbox => "Xbox",
        }
    }
}

/// Log `line`, once until Latch quits: a scan runs every time Add a game
/// opens, and mostly finds the same.
pub fn note(line: String) {
    static SAID: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    let mut said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
    let said = said.get_or_insert_default();
    if !said.contains(&line) {
        log::info!("{line}");
        said.insert(line);
    }
}

/// Log why something a store installed does not show up in the search.
fn skip(store: Store, name: &str, why: &str) {
    let name = if name.is_empty() { "an entry" } else { name };
    note(format!("{}: skipped {name}: {why}", store.label()));
}

/// An installed game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundGame {
    pub name: String,
    pub store: Store,
    /// The install folder.
    pub folder: PathBuf,
    /// The exes it may run as, best guess first. Never empty.
    pub exes: Vec<PathBuf>,
    /// The first of them beats a guess.
    pub sure: bool,
}

impl FoundGame {
    /// `None` without a name, or when the folder has gone or holds no exe a
    /// game could run as. `named` holds the exes the store says it starts.
    fn new(store: Store, name: &str, folder: &Path, named: &[PathBuf]) -> Option<Self> {
        let name = clean_name(name);
        let folder = tidy(folder);
        let (exes, sure) = exe::resolve(&folder, &name, named);
        let why = if name.is_empty() {
            Some("its record has no name")
        } else if !exes.is_empty() {
            None
        } else if folder.is_dir() {
            Some("found no exe a game could run as")
        } else {
            Some("could not find its folder")
        };
        if let Some(why) = why {
            skip(store, &name, &format!("{why} ({})", folder.display()));
            return None;
        }
        Some(Self {
            name,
            store,
            folder,
            exes,
            sure,
        })
    }

    /// Latch's pick.
    pub fn exe(&self) -> &Path {
        &self.exes[0]
    }

    /// `exe` runs now. True if it belongs to this game and needs no result of
    /// its own. Where Latch has to guess, a running exe makes the best guess,
    /// though not a sure one: a mod manager runs from there too.
    pub fn saw_running(&mut self, exe: &Path) -> bool {
        if !starts_with(exe, &self.folder) {
            return false;
        }
        if !self.sure && watched(exe, &self.name) {
            self.exes.retain(|other| !exe::same_name(other, exe));
            self.exes.insert(0, exe.to_owned());
        }
        !watched(exe, &self.name) || exe::same_name(exe, self.exe())
    }
}

/// `Path::starts_with`, but blind to case, like Windows.
pub fn starts_with(path: &Path, folder: &Path) -> bool {
    let mut parts = path.components();
    folder.components().all(|want| {
        parts
            .next()
            .is_some_and(|part| part.as_os_str().eq_ignore_ascii_case(want.as_os_str()))
    })
}

/// A store's title without trademark signs and stray spaces.
fn clean_name(name: &str) -> String {
    let plain: String = name
        .chars()
        .filter(|c| !matches!(c, '™' | '®' | '©'))
        .collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Windows' own slashes throughout; stores mix both.
fn tidy(path: &Path) -> PathBuf {
    path.components().collect()
}

/// `relative`, as a store wrote it with either slash, inside `folder`.
/// `None` if empty, or if it would leave the folder.
fn inside(folder: &Path, relative: &str) -> Option<PathBuf> {
    let mut path = tidy(folder);
    let mut any = false;
    for part in relative.trim().split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return None,
            // A drive or a URL, like `link2ea://`.
            part if part.contains(':') => return None,
            part => {
                path.push(part);
                any = true;
            }
        }
    }
    any.then_some(path)
}

/// The number at `at` in a store's binary file.
fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let end = at.checked_add(4)?;
    Some(u32::from_le_bytes(bytes.get(at..end)?.try_into().ok()?))
}
