//! Polls the process list for configured games. No WMI, no ETW, no admin.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::PathBuf;

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System, UpdateKind};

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
    /// The game's arguments (without argv\[0\]), so a compatibility restart
    /// relaunches it the same way. Empty if Windows would not say.
    pub args: Vec<OsString>,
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

    /// Names (and the start times sysinfo reads for new processes) only:
    /// cheap enough for every poll.
    fn refresh_names(&mut self) {
        self.system
            .refresh_processes_specifics(ProcessesToUpdate::All, ProcessRefreshKind::new());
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
            ProcessRefreshKind::new()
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

    /// Every running process with a file name, deduplicated by name, for the
    /// settings window's "pick a running app" list. Sorted by name.
    pub fn running_exes(&mut self) -> Vec<String> {
        self.refresh_names();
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
