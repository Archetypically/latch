//! Finding configured games. [`Detector`] is what the runtime asks; the
//! [`Watcher`] here reads the process list (polling mode, and the one-off
//! resync scans of event mode). The event-driven detector is Windows-only and
//! lives in `win::events`. See SPEC.md, "Game detection".

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use crate::core::config::DetectionMode;
use crate::core::state::Detection;

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System, UpdateKind};

/// A configured game seen in the process list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningGame {
    /// Lowercased exe name, the config key.
    pub key: String,
    pub pid: u32,
    /// Seconds since the Unix epoch.
    pub started: u64,
    /// Full path, for the game's icon and a compatibility restart. `None` if
    /// Windows would not say.
    pub path: Option<PathBuf>,
    /// The game's arguments (without argv\[0\]), so a compatibility restart
    /// relaunches it the same way. Empty if Windows would not say.
    pub args: Vec<OsString>,
}

/// A running program, for the search on Add a game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningApp {
    /// Its file name, `Overwatch.exe`.
    pub exe: String,
    /// Full path. `None` if Windows would not say.
    pub path: Option<PathBuf>,
}

/// How the runtime finds running games, whichever way it is done.
pub trait Detector: Send {
    /// Every running process whose exe name is in `keys` (lowercased),
    /// oldest first.
    fn running(&mut self, keys: &HashSet<String>) -> Vec<RunningGame>;
    /// Follow the config's choice. Called with every good config, so it must
    /// do nothing when the mode is unchanged.
    fn set_mode(&mut self, mode: DetectionMode);
    /// Check event access again (after the grant ran).
    fn recheck(&mut self) {}
    /// How detection is running right now.
    fn status(&self) -> Detection;
    /// The oldest a game can be when first seen and still count as just
    /// started, for the compatibility restart. `poll` is the poll interval.
    fn fresh_window(&self, poll: Duration) -> Duration;
}

/// Polling only: reads the process list every time it is asked.
#[derive(Default)]
pub struct PollingDetector(pub Watcher);

impl Detector for PollingDetector {
    fn running(&mut self, keys: &HashSet<String>) -> Vec<RunningGame> {
        self.0.poll(keys)
    }

    fn set_mode(&mut self, _: DetectionMode) {}

    fn status(&self) -> Detection {
        Detection::Polling
    }

    fn fresh_window(&self, poll: Duration) -> Duration {
        polling_fresh_window(poll)
    }
}

/// A poll sees a new game at most one interval late; allow two, plus slack
/// for whole-second start times and a tick running late behind a slow engage.
pub fn polling_fresh_window(poll: Duration) -> Duration {
    poll * 2 + Duration::from_secs(2)
}

/// A process's launch details, for a compatibility restart.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Details {
    pub path: Option<PathBuf>,
    pub args: Vec<OsString>,
    /// Seconds since the Unix epoch; 0 if unknown.
    pub started: u64,
}

/// Reads the process list.
pub struct Watcher {
    system: System,
}

impl Default for Watcher {
    fn default() -> Self {
        Self::new()
    }
}

impl Watcher {
    pub fn new() -> Self {
        Self {
            system: System::new_with_specifics(RefreshKind::nothing())
                .expect("sysinfo System initialization failed"),
        }
    }

    /// Names (and the start times sysinfo reads for new processes) only:
    /// cheap enough for every poll.
    fn refresh_names(&mut self) {
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing(),
        );
    }

    /// Every running process whose exe name is in `keys` (lowercased).
    pub fn poll(&mut self, keys: &HashSet<String>) -> Vec<RunningGame> {
        self.refresh_names();
        // Match names first; only matched processes get the costlier exe
        // path and command-line lookups.
        let matched: Vec<(Pid, String)> = self
            .system
            .processes()
            .values()
            .filter_map(|process| {
                let name = process.name().to_str()?;
                keys.iter()
                    .find(|key| key.eq_ignore_ascii_case(name))
                    .map(|key| (process.pid(), key.clone()))
            })
            .collect();
        if matched.is_empty() {
            return Vec::new();
        }
        let pids: Vec<Pid> = matched.iter().map(|(pid, _)| *pid).collect();
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&pids),
            true,
            ProcessRefreshKind::nothing()
                .with_exe(UpdateKind::OnlyIfNotSet)
                .with_cmd(UpdateKind::OnlyIfNotSet),
        );
        let mut found: Vec<RunningGame> = matched
            .into_iter()
            .filter_map(|(pid, key)| {
                let process = self.system.process(pid)?;
                Some(RunningGame {
                    key,
                    pid: pid.as_u32(),
                    started: process.start_time(),
                    path: process.exe().map(PathBuf::from),
                    args: process.cmd().iter().skip(1).cloned().collect(),
                })
            })
            .collect();
        found.sort_by_key(|g| (g.started, g.pid));
        found
    }

    /// Path, arguments and start time of one process, or `None` if it is gone
    /// or Windows would not say.
    pub fn details(&mut self, pid: u32) -> Option<Details> {
        let pid = Pid::from_u32(pid);
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing()
                // sysinfo 0.40 dropped its PID-reuse start-time check, so
                // re-read exe/cmd instead of risking stale data from a prior resync.
                .with_exe(UpdateKind::Always)
                .with_cmd(UpdateKind::Always),
        );
        let process = self.system.process(pid)?;
        Some(Details {
            path: process.exe().map(PathBuf::from),
            args: process.cmd().iter().skip(1).cloned().collect(),
            started: process.start_time(),
        })
    }

    /// Every running process with a file name, deduplicated by name and
    /// sorted by it. `path_of` finds a pid's exe.
    pub fn running_apps(&mut self, path_of: impl Fn(u32) -> Option<PathBuf>) -> Vec<RunningApp> {
        self.refresh_names();
        let mut apps: Vec<RunningApp> = self
            .system
            .processes()
            .values()
            .map(|p| (p.pid().as_u32(), p.name().to_string_lossy()))
            .filter(|(_, name)| name.to_lowercase().ends_with(".exe"))
            .map(|(pid, name)| RunningApp {
                exe: name.into_owned(),
                path: path_of(pid),
            })
            .collect();
        // Of two with one name, keep one whose path is known.
        apps.sort_by_cached_key(|app| (app.exe.to_lowercase(), app.path.is_none()));
        apps.dedup_by(|a, b| a.exe.eq_ignore_ascii_case(&b.exe));
        apps
    }
}

/// The game that wins: the most recently started of those running.
pub fn winner(running: &[RunningGame]) -> Option<&RunningGame> {
    running.iter().max_by_key(|g| (g.started, g.pid))
}
