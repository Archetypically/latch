//! The search on Add a game: installed games and running apps in one list,
//! and which of them fit what someone typed.

use std::path::Path;

use crate::core::config::exe_stem;
use crate::core::search::{self, Fit, Query};
use crate::core::stores::FoundGame;
use crate::core::watcher::RunningApp;

/// One thing to add.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Game(FoundGame),
    App(RunningApp),
}

impl Found {
    /// The title: a game's name, an app's file name.
    pub fn name(&self) -> &str {
        match self {
            Self::Game(game) => &game.name,
            Self::App(app) => &app.exe,
        }
    }

    /// The file name Latch would watch for.
    pub fn exe(&self) -> &str {
        match self {
            Self::Game(game) => file_name(game.exe()),
            Self::App(app) => &app.exe,
        }
    }

    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::Game(game) => Some(game.exe()),
            Self::App(app) => app.path.as_deref(),
        }
    }
}

/// An exe's file name. Every exe a store reader finds has one Latch can
/// spell: the config could not name it otherwise.
pub fn file_name(exe: &Path) -> &str {
    exe.file_name().and_then(|n| n.to_str()).unwrap_or_default()
}

/// Installed games by name, then running apps by file name. An app that
/// belongs to one of those games drops out.
pub fn combine(mut games: Vec<FoundGame>, running: Vec<RunningApp>) -> Vec<Found> {
    let apps: Vec<RunningApp> = running
        .into_iter()
        .filter(|app| {
            !app.path
                .as_deref()
                .is_some_and(|path| games.iter_mut().any(|game| game.saw_running(path)))
        })
        .collect();
    games.sort_by_cached_key(|game| (game.name.to_lowercase(), game.store));
    // One game from two stores, with one exe name, counts as one to Latch.
    games.dedup_by(|a, b| {
        a.name.eq_ignore_ascii_case(&b.name)
            && file_name(a.exe()).eq_ignore_ascii_case(file_name(b.exe()))
    });
    games
        .into_iter()
        .map(Found::Game)
        .chain(apps.into_iter().map(Found::App))
        .collect()
}

/// What fits `typed`, best first, by index; everything for a blank one.
pub fn matches(found: &[Found], typed: &str) -> Vec<(Fit, usize)> {
    search::matches(&Query::new(typed_stem(typed)), found, |query, item| {
        // A loose match on a file name says little: people know the title.
        let exe = query
            .fit(exe_stem(item.exe()))
            .filter(|fit| !fit.is_loose());
        [query.fit(exe_stem(item.name())), exe]
            .into_iter()
            .flatten()
            .min()
    })
}

/// What someone typed or pasted, without its folder and `.exe`, also while
/// they still type that ending.
pub fn typed_stem(typed: &str) -> &str {
    let typed = typed.trim().trim_matches('"');
    let name = if is_path(typed) {
        typed.rsplit(['/', '\\']).next().unwrap_or(typed)
    } else {
        typed
    };
    [".ex", ".e", "."]
        .iter()
        .find_map(|end| name.strip_suffix(end))
        .unwrap_or_else(|| exe_stem(name))
}

/// `C:\Games` or `C:/Games`, but not `Fate/Samurai Remnant`.
pub fn is_path(typed: &str) -> bool {
    typed.contains('\\') || typed.chars().nth(1) == Some(':')
}
