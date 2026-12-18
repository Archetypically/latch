//! Polls the process list for configured games. No WMI, no ETW, no admin.

use std::collections::HashSet;
use std::path::PathBuf;

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System, UpdateKind};

/// A configured game seen in the process list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningGame {
    /// Lowercased exe name, the config key.
    pub key: String,
    pub pid: u32,
    /// Seconds since the Unix epoch.
    pub started: u64,
    /// Full path, for a compatibility restart. `None` if Windows would not say.
    pub path: Option<PathBuf>,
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
            system: System::new_with_specifics(RefreshKind::new()),
        }
    }

    fn refresh_kind() -> ProcessRefreshKind {
        ProcessRefreshKind::new().with_exe(UpdateKind::OnlyIfNotSet)
    }

    /// Every running process whose exe name is in `keys` (lowercased).
    pub fn poll(&mut self, keys: &HashSet<String>) -> Vec<RunningGame> {
        self.system
            .refresh_processes_specifics(ProcessesToUpdate::All, Self::refresh_kind());
        let mut found: Vec<RunningGame> = self
            .system
            .processes()
            .values()
            .filter_map(|process| {
                let key = process.name().to_string_lossy().to_lowercase();
                keys.contains(&key).then(|| RunningGame {
                    key,
                    pid: process.pid().as_u32(),
                    started: process.start_time(),
                    path: process.exe().map(PathBuf::from),
                })
            })
            .collect();
        found.sort_by_key(|g| (g.started, g.pid));
        found
    }

    /// Every running process with a file name, deduplicated by name, for the
    /// settings window's "pick a running app" list. Sorted by name.
    pub fn running_exes(&mut self) -> Vec<String> {
        self.system
            .refresh_processes_specifics(ProcessesToUpdate::All, Self::refresh_kind());
        let mut names: Vec<String> = self
            .system
            .processes()
            .values()
            .map(|p| p.name().to_string_lossy().into_owned())
            .filter(|n| n.to_lowercase().ends_with(".exe"))
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        names
    }
}

/// The game that wins: the most recently started of those running.
pub fn winner(running: &[RunningGame]) -> Option<&RunningGame> {
    running.iter().max_by_key(|g| (g.started, g.pid))
}
