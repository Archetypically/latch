//! Games the stores installed on this PC, and the exe each one runs as.
//!
//! Latch watches for an exe's file name, so a wrong one means it never
//! engages and never says why. Each result therefore says whether Latch is
//! sure: the store, or the game's own files, named the exe. When nothing does,
//! [`FoundGame::exes`] holds the ones it could be, for a person to choose.
//!
//! Reading only: nothing here writes, runs a game or goes online. Every file
//! can be missing, half-written or from a newer store client, so a reader
//! skips what it cannot make sense of. The Windows side, `win::stores`, finds
//! the folders and registry values and calls these.

pub mod battle_net;
pub mod epic;
mod exe;
pub mod gog;
pub mod steam;
pub mod xbox;

use std::path::{Path, PathBuf};

pub use exe::watched;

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

/// An installed game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundGame {
    pub name: String,
    pub store: Store,
    /// The install folder.
    pub folder: PathBuf,
    /// The exes it may run as, best guess first. Never empty.
    pub exes: Vec<PathBuf>,
    /// The first of them is more than a guess.
    pub sure: bool,
}

impl FoundGame {
    /// `None` when the folder is gone or holds no exe a game could run as.
    /// `named` are the exes the store says it starts.
    fn new(store: Store, name: &str, folder: &Path, named: &[PathBuf]) -> Option<Self> {
        let name = clean_name(name);
        let folder = tidy(folder);
        let (exes, sure) = exe::resolve(&folder, &name, named);
        (!name.is_empty() && !exes.is_empty()).then_some(Self {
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
    /// its own; seeing it run also settles which exe the game is.
    pub fn saw_running(&mut self, exe: &Path) -> bool {
        if !starts_with(exe, &self.folder) {
            return false;
        }
        if !watched(exe) {
            return true;
        }
        if !self.sure {
            self.exes = vec![exe.to_owned()];
            self.sure = true;
        }
        exe::same_name(exe, self.exe())
    }
}

/// `Path::starts_with`, but blind to case, as Windows paths are.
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
/// `None` if it is empty or would leave the folder.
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
