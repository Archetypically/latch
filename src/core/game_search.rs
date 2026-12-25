//! The search on Add a game: installed games and running apps in one list,
//! and which of them fit what someone typed.

use std::path::Path;

use crate::core::config::exe_stem;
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

/// Installed games by name, then running apps by file name. An app that is
/// one of those games drops out.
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
    // One game bought in two stores, with one exe name, is one to Latch.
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

/// The indices of what fits `typed`, best first; everything when it is blank.
pub fn matches(found: &[Found], typed: &str) -> Vec<usize> {
    let query = Query::new(typed);
    let mut fits: Vec<(u8, usize)> = found
        .iter()
        .enumerate()
        .filter_map(|(index, item)| Some((query.rank(item)?, index)))
        .collect();
    fits.sort_unstable();
    fits.into_iter().map(|(_, index)| index).collect()
}

/// What someone typed, taken apart once.
struct Query {
    words: Vec<String>,
    run_on: String,
}

impl Query {
    fn new(typed: &str) -> Self {
        let words = words(typed_stem(typed));
        Self {
            run_on: words.concat(),
            words,
        }
    }

    /// How well `item` fits, 0 best; `None` if it does not.
    fn rank(&self, item: &Found) -> Option<u8> {
        if self.words.is_empty() {
            return Some(0);
        }
        let name = words(exe_stem(item.name()));
        let run_on = name.concat();
        let exe = words(exe_stem(item.exe())).concat();
        let initials: String = name.iter().filter_map(|w| w.chars().next()).collect();
        // "diablo 4" finds Diablo IV, "witch 3" The Witcher 3.
        let fits = |typed: &String| {
            name.iter().any(|word| {
                word.starts_with(typed.as_str())
                    || number(word).is_some_and(|n| Some(n) == number(typed))
            })
        };
        if run_on == self.run_on || exe == self.run_on {
            Some(0)
        } else if run_on.starts_with(&self.run_on) {
            Some(1)
        } else if self.words.iter().all(fits) {
            Some(2)
        } else if self.run_on.len() > 1 && initials.starts_with(&self.run_on) {
            Some(3)
        } else if run_on.contains(&self.run_on) || exe.contains(&self.run_on) {
            Some(4)
        } else {
            None
        }
    }
}

/// What someone typed or pasted, without its folder and `.exe`, also while
/// they are still typing that ending.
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

/// Lowercase words, accents and punctuation dropped: `Ragnarök` can be typed
/// `ragnarok`, and `Baldur's` `baldurs`.
fn words(text: &str) -> Vec<String> {
    let plain: String = text
        .chars()
        .filter(|c| !matches!(c, '\'' | '’'))
        .flat_map(char::to_lowercase)
        .map(plain)
        .collect();
    plain
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

const fn plain(c: char) -> char {
    match c {
        'à'..='å' | 'ā' => 'a',
        'ç' | 'č' => 'c',
        'è'..='ë' | 'ē' | 'ę' => 'e',
        'ì'..='ï' | 'ī' => 'i',
        'ñ' | 'ń' => 'n',
        'ò'..='ö' | 'ø' | 'ō' => 'o',
        'š' | 'ś' => 's',
        'ù'..='ü' | 'ū' => 'u',
        'ý' | 'ÿ' => 'y',
        'ž' | 'ż' | 'ź' => 'z',
        c => c,
    }
}

/// `4` and `iv` are both 4.
fn number(word: &str) -> Option<u32> {
    const ROMAN: [&str; 16] = [
        "i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii", "xiii", "xiv",
        "xv", "xvi",
    ];
    word.parse().ok().or_else(|| {
        let at = ROMAN.iter().position(|&roman| roman == word)?;
        u32::try_from(at + 1).ok()
    })
}
