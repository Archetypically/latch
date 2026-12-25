//! The config file: `%APPDATA%\Latch\config.toml`.
//!
//! Parsing and validation live here, platform-neutral. The file is the source
//! of truth: the settings window writes it with [`save`], which edits the
//! existing document in place so a user's comments survive.

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, value};

/// The whole config file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub general: General,
    #[serde(default)]
    pub desktop: Desktop,
    #[serde(default, rename = "game", skip_serializing_if = "Vec::is_empty")]
    pub games: Vec<Game>,
}

/// App-wide behavior.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct General {
    /// Show one quiet toast per engage and release.
    pub toasts: bool,
    /// Check GitHub Releases once a day.
    pub check_updates: bool,
    /// How often to poll the process list, in milliseconds. Clamped to 1000..=2000.
    pub poll_ms: u64,
    /// How Latch notices games starting and ending.
    pub detection: DetectionMode,
}

/// How Latch notices games starting and ending. See SPEC.md, "Game detection".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DetectionMode {
    /// ETW process-start events and an exit wait on each game. Needs the
    /// one-time event access grant; Latch polls until it has it.
    #[default]
    Events,
    /// Read the process list every `poll_ms`.
    Polling,
}

impl DetectionMode {
    /// The value written to the config file.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Events => "events",
            Self::Polling => "polling",
        }
    }
}

impl Default for General {
    fn default() -> Self {
        Self {
            toasts: true,
            check_updates: true,
            poll_ms: 1500,
            detection: DetectionMode::Events,
        }
    }
}

impl General {
    /// The poll interval, clamped to the range the spec allows.
    pub fn poll_interval(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.poll_ms.clamp(1000, 2000))
    }
}

/// What to restore when no configured game is running.
///
/// A field left out means "put back whatever was there before the game
/// started": each display's prior HDR state, the Sonar preset that was
/// selected before engage.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Desktop {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hdr: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sonar_preset: Option<String>,
}

/// One game and the settings it engages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Game {
    /// Executable file name, matched case-insensitively (`Overwatch.exe`).
    pub exe: String,
    /// Display name for the tray and toasts. Defaults to the exe stem.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hdr: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sonar_preset: Option<String>,
    /// Monitor friendly name. Default: every HDR-capable display.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monitor: Option<String>,
    /// Kill and relaunch the game once if HDR was off at launch.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compatibility_restart: bool,
}

impl Game {
    /// A new game entry with nothing set but the executable.
    pub fn new(exe: impl Into<String>) -> Self {
        Self {
            exe: exe.into(),
            name: None,
            hdr: None,
            sonar_preset: None,
            monitor: None,
            compatibility_restart: false,
        }
    }

    /// The name shown to the user: `name`, else the exe without `.exe`.
    pub fn display_name(&self) -> &str {
        if let Some(name) = self.name.as_deref().filter(|n| !n.trim().is_empty()) {
            return name;
        }
        exe_stem(&self.exe)
    }

    /// The exe name lowercased, the key processes are matched on.
    pub fn key(&self) -> String {
        self.exe.trim().to_lowercase()
    }
}

/// `Overwatch.exe` becomes `Overwatch`.
pub fn exe_stem(exe: &str) -> &str {
    let exe = exe.trim();
    match exe.len().checked_sub(4) {
        Some(cut) if exe.is_char_boundary(cut) && exe[cut..].eq_ignore_ascii_case(".exe") => {
            &exe[..cut]
        }
        _ => exe,
    }
}

/// A problem that makes a config unusable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// The config could not be read.
    Parse(String),
    /// The TOML did not parse or did not match the schema.
    Syntax {
        /// One line for the UI, like `line 3: expected a boolean`.
        summary: String,
        /// The parser's full report, with the offending line quoted.
        detail: String,
    },
    /// It parsed, but a value is wrong.
    Invalid(Vec<String>),
}

/// Displays one line; the alternate form (`{:#}`) gives a syntax error's
/// full report, for the log.
impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(message) => f.write_str(message.trim()),
            Self::Syntax { detail, .. } if f.alternate() => f.write_str(detail.trim()),
            Self::Syntax { summary, .. } => f.write_str(summary),
            Self::Invalid(problems) => f.write_str(&problems.join("; ")),
        }
    }
}

impl std::error::Error for ConfigError {}

impl ConfigError {
    /// Wrap a TOML error, keeping its message and line for the summary
    /// (its own one-line display starts with the position, not the reason).
    fn syntax(error: &toml::de::Error, text: &str) -> Self {
        // Some messages run to two lines ("invalid table header" over
        // "expected ..."); join them so the summary stays on one.
        let message = error
            .message()
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join(": ");
        let summary = match error.span() {
            Some(span) => {
                let line = text
                    .get(..span.start)
                    .map_or(1, |before| before.matches('\n').count() + 1);
                format!("line {line}: {message}")
            }
            None => message,
        };
        Self::Syntax {
            summary,
            detail: error.to_string(),
        }
    }
}

impl Config {
    /// Parse and validate a config document.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(text).map_err(|e| ConfigError::syntax(&e, text))?;
        config.validate()?;
        Ok(config)
    }

    /// Check values that serde cannot.
    pub fn validate(&self) -> Result<(), ConfigError> {
        let mut problems = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for (index, game) in self.games.iter().enumerate() {
            let exe = game.exe.trim();
            if exe.is_empty() {
                problems.push(format!("game {} has an empty exe", index + 1));
                continue;
            }
            if exe.contains(['/', '\\']) {
                problems.push(format!(
                    "{exe}: exe takes a file name, not a path (use \"{}\")",
                    exe.rsplit(['/', '\\']).next().unwrap_or(exe)
                ));
            }
            if !seen.insert(game.key()) {
                problems.push(format!("{exe} appears twice in the list"));
            }
            if game
                .sonar_preset
                .as_deref()
                .is_some_and(|p| p.trim().is_empty())
            {
                problems.push(format!("{exe}: sonar_preset has no value"));
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(ConfigError::Invalid(problems))
        }
    }

    /// Find the game configured for a lowercased exe name.
    pub fn game(&self, key: &str) -> Option<&Game> {
        self.games.iter().find(|g| g.key() == key)
    }
}

/// The file written on first run.
pub const DEFAULT_CONFIG: &str = r#"# Latch config. Latch reloads this file when it changes.
# A latch engages when a game starts and releases when it ends.

[general]
toasts = true          # one quiet toast per engage and release
check_updates = true   # look for a new release once a day
# detection = "events" # "events": react the moment a game starts or quits
#                      # (needs a one-time admin step; Latch asks).
#                      # "polling": look every poll_ms, so changes can lag.
# poll_ms = 1500       # how often polling looks at the process list (1000 to 2000)

# What to put back when no game runs. Leave a line out to restore whatever
# each setting had before the game started.
[desktop]
# hdr = false
# sonar_preset = "Flat"

[[game]]
exe = "Overwatch.exe"
hdr = true
# sonar_preset = "Overwatch"   # a Sonar Game preset, by its name in GG
# monitor = "AW3225QF"         # default: every HDR-capable display
# compatibility_restart = false
"#;

/// Read the config at `path`, creating it from [`DEFAULT_CONFIG`] if missing.
pub fn load_or_create(path: &Path) -> Result<Config, LoadError> {
    match fs::read_to_string(path) {
        Ok(text) => Config::parse(&text).map_err(LoadError::Config),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir).map_err(LoadError::Io)?;
            }
            fs::write(path, DEFAULT_CONFIG).map_err(LoadError::Io)?;
            Config::parse(DEFAULT_CONFIG).map_err(LoadError::Config)
        }
        Err(e) => Err(LoadError::Io(e)),
    }
}

/// Why the config could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("could not read the config: {0}")]
    Io(#[source] io::Error),
    /// Transparent, so `{:#}` reaches the syntax error's full report.
    #[error(transparent)]
    Config(ConfigError),
}

/// Write `config` to `path`, keeping the comments and layout of the file
/// already there. Games are matched to existing `[[game]]` tables by exe.
pub fn save(path: &Path, config: &Config) -> Result<(), SaveError> {
    config.validate().map_err(SaveError::Invalid)?;
    let existing = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(SaveError::Io(e)),
    };
    let text = render(&existing, config)?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(SaveError::Io)?;
    }
    // Write next to the file and rename, so a crash never leaves half a config.
    let temp = path.with_extension("toml.tmp");
    fs::write(&temp, text).map_err(SaveError::Io)?;
    fs::rename(&temp, path).map_err(SaveError::Io)
}

/// Why a save failed.
#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("could not write the config: {0}")]
    Io(#[source] io::Error),
    #[error("the existing config does not parse, so Latch left it alone: {0}")]
    Unparsable(String),
    #[error("{0}")]
    Invalid(#[source] ConfigError),
}

/// Apply `config` onto the TOML document `existing`.
pub fn render(existing: &str, config: &Config) -> Result<String, SaveError> {
    let mut doc: DocumentMut = existing
        .parse()
        .map_err(|e: toml_edit::TomlError| SaveError::Unparsable(e.to_string()))?;

    let general = table(&mut doc, "general");
    set_bool(general, "toasts", Some(config.general.toasts), true);
    set_bool(
        general,
        "check_updates",
        Some(config.general.check_updates),
        true,
    );
    let poll_ms = i64::try_from(config.general.poll_ms).unwrap_or(1500);
    if poll_ms == 1500 {
        general.remove("poll_ms");
    } else {
        general["poll_ms"] = value(poll_ms);
    }
    // Written once chosen, so the file shows the choice; left out until then.
    if config.general.detection != DetectionMode::default() || general.contains_key("detection") {
        general["detection"] = value(config.general.detection.as_str());
    }

    let desktop = table(&mut doc, "desktop");
    set_opt_bool(desktop, "hdr", config.desktop.hdr);
    set_opt_str(
        desktop,
        "sonar_preset",
        config.desktop.sonar_preset.as_deref(),
    );

    let mut old = match doc.remove("game") {
        Some(Item::ArrayOfTables(array)) => array.into_iter().collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    // Tables are written by position, not by their order in the array: hand
    // the places games had to the games in their new order. More games than
    // places share the last one, where they keep their order.
    let mut places: Vec<usize> = old.iter().filter_map(Table::position).collect();
    places.sort_unstable();
    let last = places.last().copied();
    let mut places = places.into_iter();
    let mut games = ArrayOfTables::new();
    for game in &config.games {
        let key = game.key();
        let position = old.iter().position(|t| {
            t.get("exe")
                .and_then(Item::as_str)
                .is_some_and(|exe| exe.trim().to_lowercase() == key)
        });
        let mut entry = position.map_or_else(Table::new, |i| old.remove(i));
        write_game(&mut entry, game);
        if let Some(place) = places.next().or(last) {
            entry.set_position(place);
        }
        games.push(entry);
    }
    if !games.is_empty() {
        doc.insert("game", Item::ArrayOfTables(games));
    }
    Ok(doc.to_string())
}

fn table<'a>(doc: &'a mut DocumentMut, key: &str) -> &'a mut Table {
    if !doc.contains_table(key) {
        doc.insert(key, Item::Table(Table::new()));
    }
    doc[key].as_table_mut().expect("just inserted a table")
}

fn write_game(entry: &mut Table, game: &Game) {
    entry["exe"] = value(game.exe.trim());
    set_opt_str(entry, "name", game.name.as_deref());
    set_opt_bool(entry, "hdr", game.hdr);
    set_opt_str(entry, "sonar_preset", game.sonar_preset.as_deref());
    set_opt_str(entry, "monitor", game.monitor.as_deref());
    set_bool(
        entry,
        "compatibility_restart",
        Some(game.compatibility_restart),
        false,
    );
}

/// Set `key`, or remove it when it equals the default and is not already written.
fn set_bool(table: &mut Table, key: &str, new: Option<bool>, default: bool) {
    match new {
        Some(v) if v != default || table.contains_key(key) => table[key] = value(v),
        _ => {
            table.remove(key);
        }
    }
}

fn set_opt_bool(table: &mut Table, key: &str, new: Option<bool>) {
    match new {
        Some(v) => table[key] = value(v),
        None => {
            table.remove(key);
        }
    }
}

fn set_opt_str(table: &mut Table, key: &str, new: Option<&str>) {
    match new.map(str::trim).filter(|s| !s.is_empty()) {
        Some(v) => table[key] = value(v),
        None => {
            table.remove(key);
        }
    }
}
