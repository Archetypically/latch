//! The loop at Latch's center. It owns the dimensions, asks the [`Detector`]
//! which games run, reloads the config, and engages or releases profiles. It runs on its own
//! thread and talks to the rest of the app through a command channel in and
//! a [`Sink`] out. Platform-neutral: the Windows pieces come in as trait
//! objects.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime};

use crate::core::config::{Config, ConfigError};
use crate::core::dimension::{Dimension, DimensionKind, DimensionState, Profile};
use crate::core::state::{ActiveGame, Command, DimensionStatus, Finished, Notice, Snapshot};
use crate::core::watcher::{Detector, RunningGame, winner};

/// At most one compatibility restart per game in this window.
/// How often a failed engage or release is tried again.
const RETRY_EVERY: Duration = Duration::from_mins(2);
const RESTART_GUARD: Duration = Duration::from_mins(10);
/// How long a relaunched game has to show up before Latch releases.
const RELAUNCH_GRACE: Duration = Duration::from_secs(45);
/// Re-read dimension state this often, so the tray notices outside changes.
const REFRESH_EVERY: Duration = Duration::from_secs(30);

/// Where the runtime's output goes.
pub trait Sink: Send {
    /// Called whenever the snapshot changes.
    fn snapshot(&self, snapshot: &Snapshot);
    /// Called once per engage or release, when toasts are on.
    fn notice(&self, notice: Notice);
    /// Called when a configured game starts, with its exe's full path.
    fn game_seen(&self, key: &str, path: &Path);
}

/// Process control for the compatibility restart.
pub trait ProcessControl: Send {
    fn kill(&mut self, pid: u32) -> Result<(), String>;
    /// Start `path` with `args` (the original arguments, without argv\[0\]).
    fn launch(&mut self, path: &Path, args: &[OsString]) -> Result<(), String>;
}

/// A manual action holding dimensions away from the active profile, until
/// Reapply or the next transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hold {
    None,
    /// "Force HDR" set HDR outside any profile.
    Forced,
    /// "Release all" released the active game's profile. The snapshot shows
    /// no game while this holds.
    Released,
}

/// The config file and its last good contents.
struct ConfigStore {
    path: PathBuf,
    good: Config,
    error: Option<String>,
    modified: Option<SystemTime>,
}

impl ConfigStore {
    fn modified(path: &Path) -> Option<SystemTime> {
        std::fs::metadata(path).and_then(|m| m.modified()).ok()
    }

    /// Re-read the file if its timestamp moved (or `force`). Returns true
    /// when the good config changed.
    fn reload(&mut self, force: bool) -> bool {
        let modified = Self::modified(&self.path);
        if !force && modified == self.modified {
            return false;
        }
        self.modified = modified;
        let parsed = std::fs::read_to_string(&self.path)
            .map_err(|e| ConfigError::Parse(format!("could not read the config: {e}")))
            .and_then(|text| Config::parse(&text));
        match parsed {
            Ok(config) => {
                if self.error.take().is_some() {
                    log::info!("config parses again");
                }
                if config == self.good {
                    return false;
                }
                log::info!("reloaded the config: {} games", config.games.len());
                self.good = config;
                true
            }
            Err(e) => {
                let message = e.to_string();
                if self.error.as_deref() != Some(message.as_str()) {
                    log::warn!("config has an error, keeping the last good one: {e:#}");
                }
                self.error = Some(message);
                false
            }
        }
    }
}

/// The runtime. Build with [`Runtime::new`], then call [`Runtime::run`].
pub struct Runtime {
    config: ConfigStore,
    dimensions: Vec<Box<dyn Dimension>>,
    statuses: HashMap<DimensionKind, DimensionStatus>,
    processes: Box<dyn ProcessControl>,
    sink: Box<dyn Sink>,
    detector: Box<dyn Detector>,
    /// The game whose profile is engaged, and that profile.
    active: Option<(String, Profile)>,
    paused: bool,
    hold: Hold,
    finished: Finished,
    /// A forced reload changed the config; the next tick treats it as changed.
    config_dirty: bool,
    /// Pids seen before, so a compatibility restart only fires on first sight.
    seen: HashSet<u32>,
    /// The running games' exes already reported to the sink.
    seen_at: HashMap<String, PathBuf>,
    first_poll: bool,
    restarted_at: HashMap<String, Instant>,
    relaunching: Option<(String, Instant)>,
    last_refresh: Instant,
    last_retry: Instant,
    published: Option<Snapshot>,
}

impl Runtime {
    /// `config` is the result of the first load; on error Latch starts with
    /// an empty config and shows the error.
    pub fn new(
        config_path: PathBuf,
        config: Result<Config, String>,
        mut dimensions: Vec<Box<dyn Dimension>>,
        processes: Box<dyn ProcessControl>,
        detector: Box<dyn Detector>,
        sink: Box<dyn Sink>,
    ) -> Self {
        dimensions.sort_by_key(|d| d.kind());
        let statuses = dimensions
            .iter()
            .map(|d| {
                let kind = d.kind();
                (
                    kind,
                    DimensionStatus {
                        kind,
                        state: None,
                        error: None,
                    },
                )
            })
            .collect();
        let (good, error) = match config {
            Ok(config) => (config, None),
            Err(error) => (Config::default(), Some(error)),
        };
        Self {
            config: ConfigStore {
                modified: ConfigStore::modified(&config_path),
                path: config_path,
                good,
                error,
            },
            dimensions,
            statuses,
            processes,
            sink,
            detector,
            active: None,
            paused: false,
            hold: Hold::None,
            finished: Finished::default(),
            config_dirty: false,
            seen: HashSet::new(),
            seen_at: HashMap::new(),
            first_poll: true,
            restarted_at: HashMap::new(),
            relaunching: None,
            last_refresh: Instant::now(),
            last_retry: Instant::now(),
            published: None,
        }
    }

    /// Run until [`Command::Shutdown`] or the channel closes. Releases every
    /// dimension on the way out, so quitting never strands a game's settings.
    pub fn run(mut self, commands: &Receiver<Command>) {
        log::info!("watching for {} games", self.config.good.games.len());
        self.detector.set_mode(self.config.good.general.detection);
        self.refresh_states();
        self.tick();
        loop {
            let interval = self.config.good.general.poll_interval();
            match commands.recv_timeout(interval) {
                Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(command) => self.handle(&command),
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.tick();
        }
        // Always release: a dimension's release is a no-op for anything it
        // did not engage, and a manual override may be holding HDR on even
        // with no game active.
        log::info!("shutting down: releasing to the desktop");
        self.release_all();
        // Dropping the runtime drops the detector, which stops its event
        // session: ETW sessions outlive the process that started them.
    }

    fn handle(&mut self, command: &Command) {
        if *command != Command::Wake {
            log::info!("command: {command:?}");
        }
        match command {
            &Command::ForceHdr(on) => {
                let profile = Profile {
                    name: "Manual".to_owned(),
                    hdr: Some(on),
                    sonar_preset: None,
                    monitor: self.active.as_ref().and_then(|(_, p)| p.monitor.clone()),
                };
                if let Some(index) = self.index_of(DimensionKind::Hdr) {
                    let result = self.dimensions[index].engage(&profile);
                    self.record(DimensionKind::Hdr, "force", result);
                    if self.hold == Hold::None {
                        self.hold = Hold::Forced;
                    }
                }
            }
            Command::Reapply => {
                self.hold = Hold::None;
                match self.active.take() {
                    Some((key, _)) => self.transition(Some(&key), false),
                    // No game: undo any manual override by releasing to the desktop.
                    None => self.release_all(),
                }
                self.finished.reapply = self.finished.reapply.wrapping_add(1);
            }
            Command::ReleaseAll => {
                self.release_all();
                // With no game there is nothing left to hold off.
                self.hold = if self.active.is_some() {
                    Hold::Released
                } else {
                    Hold::None
                };
                self.finished.release = self.finished.release.wrapping_add(1);
            }
            &Command::SetPaused(paused) => {
                self.paused = paused;
                log::info!("watching {}", if paused { "paused" } else { "resumed" });
            }
            Command::ReloadConfig => {
                // The tick right after this sees the file as unchanged, so
                // carry the result over for it to apply a profile edit.
                self.config_dirty |= self.config.reload(true);
            }
            Command::RecheckDetection => self.detector.recheck(),
            // The tick that follows every command does the looking.
            Command::Wake | Command::Shutdown => {}
        }
    }

    fn index_of(&self, kind: DimensionKind) -> Option<usize> {
        self.dimensions.iter().position(|d| d.kind() == kind)
    }

    fn tick(&mut self) {
        let config_changed = self.config.reload(false) | std::mem::take(&mut self.config_dirty);
        if config_changed {
            self.detector.set_mode(self.config.good.general.detection);
        }
        let keys: HashSet<String> = self
            .config
            .good
            .games
            .iter()
            .map(crate::core::config::Game::key)
            .collect();
        let running = self.detector.running(&keys);
        self.report_paths(&running);
        self.compatibility_restart(&running);

        let mut desired = if self.paused {
            None
        } else {
            winner(&running).map(|g| g.key.clone())
        };
        if let Some((key, since)) = &self.relaunching {
            if running.iter().any(|g| &g.key == key) || since.elapsed() > RELAUNCH_GRACE {
                self.relaunching = None;
            } else if desired.is_none() && !self.paused {
                desired = Some(key.clone());
            }
        }

        let current = self.active.as_ref().map(|(key, _)| key.as_str());
        let profile_changed = config_changed
            && self.active.as_ref().is_some_and(|(key, profile)| {
                self.config.good.game(key).map(Profile::for_game).as_ref() != Some(profile)
            });
        if desired.as_deref() != current || profile_changed {
            self.hold = Hold::None;
            self.transition(desired.as_deref(), true);
        } else if self.last_refresh.elapsed() > REFRESH_EVERY {
            self.refresh_states();
        }
        self.publish();
    }

    /// Engage `desired`'s profile, or release to the desktop when `None`.
    fn transition(&mut self, desired: Option<&str>, toast: bool) {
        let desktop = Profile::desktop(&self.config.good.desktop);
        let game = desired.and_then(|key| self.config.good.game(key)).cloned();
        let mut changes = Vec::new();
        let title;
        if let Some(game) = game {
            let profile = Profile::for_game(&game);
            log::info!("engage {} ({})", profile.name, game.key());
            title = format!("{} engaged", profile.name);
            for index in 0..self.dimensions.len() {
                let kind = self.dimensions[index].kind();
                if profile.sets(kind) {
                    let result = self.dimensions[index].engage(&profile);
                    changes.push(describe(kind, &result));
                    self.record(kind, "engage", result);
                } else {
                    let _ = self.release(index, &desktop, "release");
                }
            }
            self.active = Some((game.key(), profile));
        } else {
            let Some((_, previous)) = self.active.take() else {
                return;
            };
            log::info!("release {}", previous.name);
            title = format!("{} released", previous.name);
            for index in 0..self.dimensions.len() {
                let kind = self.dimensions[index].kind();
                let result = self.release(index, &desktop, "release");
                if previous.sets(kind) {
                    changes.push(describe(kind, &result));
                }
            }
        }
        self.last_refresh = Instant::now();
        if toast && self.config.good.general.toasts && !changes.is_empty() {
            self.sink.notice(Notice {
                title,
                body: format!("{}.", changes.join(", ")),
            });
        }
    }

    fn release_all(&mut self) {
        let desktop = Profile::desktop(&self.config.good.desktop);
        for index in 0..self.dimensions.len() {
            let _ = self.release(index, &desktop, "release");
        }
    }

    /// Release dimension `index` and record the outcome. With nothing
    /// engaged, a release only reads the state back (see
    /// [`crate::core::dimension::Dimension::release`]), so a failure there
    /// means the setting can't be read right now, not that Latch failed to
    /// undo anything. That is logged as a refresh logs it, and raises no
    /// attention: without SteelSeries GG, Sonar's read fails, and the tray
    /// turned red after any game, though none sets a Sonar preset.
    fn release(
        &mut self,
        index: usize,
        desktop: &Profile,
        verb: &str,
    ) -> Result<DimensionState, crate::core::dimension::DimensionError> {
        let kind = self.dimensions[index].kind();
        let held = self.dimensions[index].holds_engage();
        let result = self.dimensions[index].release(desktop);
        match &result {
            Err(e) if !held => log::debug!("{}: could not read state: {e}", kind.label()),
            _ => self.record(kind, verb, result.clone()),
        }
        result
    }

    fn refresh_states(&mut self) {
        self.last_refresh = Instant::now();
        let desktop = Profile::desktop(&self.config.good.desktop);
        let profile = match (&self.active, self.hold) {
            (Some((_, profile)), Hold::None) => Some(profile.clone()),
            _ => None,
        };
        // A Sonar retry fetches GG's large preset list, so retry at most
        // every RETRY_EVERY rather than on every refresh.
        let retry = self.last_retry.elapsed() >= RETRY_EVERY;
        if retry {
            self.last_retry = Instant::now();
        }
        for index in 0..self.dimensions.len() {
            let kind = self.dimensions[index].kind();
            let failed = self.statuses.get(&kind).is_some_and(|s| s.error.is_some());
            if failed && !retry {
                continue;
            }
            if failed {
                // The last engage or release failed (say, GG was not running):
                // try again, so the profile applies once the cause is gone. The
                // attention icon stays until it succeeds.
                match &profile {
                    Some(p) if p.sets(kind) => {
                        let result = self.dimensions[index].engage(p);
                        self.record(kind, "retry", result);
                    }
                    _ => {
                        let _ = self.release(index, &desktop, "retry");
                    }
                }
                continue;
            }
            match self.dimensions[index].current_state() {
                Ok(state) => {
                    if let Some(status) = self.statuses.get_mut(&kind) {
                        status.state = Some(state);
                    }
                }
                Err(e) => log::debug!("{}: could not read state: {e}", kind.label()),
            }
        }
    }

    fn record(
        &mut self,
        kind: DimensionKind,
        verb: &str,
        result: Result<DimensionState, crate::core::dimension::DimensionError>,
    ) {
        let Some(status) = self.statuses.get_mut(&kind) else {
            return;
        };
        match result {
            Ok(state) => {
                log::info!(
                    "{} {verb}: {}{}",
                    kind.label(),
                    state.value,
                    state
                        .detail
                        .as_deref()
                        .map_or_else(String::new, |d| format!(" ({d})"))
                );
                status.state = Some(state);
                status.error = None;
            }
            Err(e) => {
                log::warn!("{} {verb} failed: {e}", kind.label());
                status.error = Some(e.message);
            }
        }
    }

    /// Tell the sink where the running games' exes are.
    fn report_paths(&mut self, running: &[RunningGame]) {
        // A game that ended is reported again at its next start: settings may
        // have forgotten its path since.
        self.seen_at
            .retain(|key, _| running.iter().any(|game| game.key == *key));
        // Oldest first, so of two copies running at once the newest counts.
        let newest: HashMap<&String, &PathBuf> = running
            .iter()
            .filter_map(|game| Some((&game.key, game.path.as_ref()?)))
            .collect();
        for (key, path) in newest {
            if self.seen_at.get(key) != Some(path) {
                self.seen_at.insert(key.clone(), path.clone());
                self.sink.game_seen(key, path);
            }
        }
    }

    /// Kill a just-started game, turn HDR on, and launch it again, when its
    /// config opts in and HDR was off. At most once per game per 10 minutes.
    fn compatibility_restart(&mut self, running: &[RunningGame]) {
        let first_poll = std::mem::take(&mut self.first_poll);
        // A game seen by event shows up within a fraction of a second; by
        // polling, up to an interval late. The detector says how late.
        let fresh_secs = self
            .detector
            .fresh_window(self.config.good.general.poll_interval())
            .as_secs();
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        for game in running {
            if !self.seen.insert(game.pid) || first_poll || self.paused {
                continue;
            }
            // Only a game that just started; one seen late (added to the
            // config while running) may have been played for hours.
            if now.saturating_sub(game.started) > fresh_secs {
                continue;
            }
            let Some(entry) = self.config.good.game(&game.key) else {
                continue;
            };
            if !entry.compatibility_restart {
                continue;
            }
            if self
                .restarted_at
                .get(&game.key)
                .is_some_and(|at| at.elapsed() < RESTART_GUARD)
            {
                log::info!(
                    "{}: skipping the compatibility restart, one ran recently",
                    game.key
                );
                continue;
            }
            let profile = Profile::for_game(entry);
            let needs = self
                .dimensions
                .iter_mut()
                .any(|d| d.needs_relaunch(&profile));
            if !needs {
                continue;
            }
            let Some(path) = game.path.clone() else {
                log::warn!(
                    "{}: skipping the compatibility restart, no exe path",
                    game.key
                );
                continue;
            };
            log::info!("{}: compatibility restart (pid {})", game.key, game.pid);
            self.restarted_at.insert(game.key.clone(), Instant::now());
            if let Err(e) = self.processes.kill(game.pid) {
                log::warn!("{}: could not stop the game: {e}", game.key);
                continue;
            }
            self.transition(Some(&game.key), true);
            if let Err(e) = self.processes.launch(&path, &game.args) {
                log::warn!("{}: could not relaunch {}: {e}", game.key, path.display());
            }
            self.relaunching = Some((game.key.clone(), Instant::now()));
        }
        self.seen
            .retain(|pid| running.iter().any(|g| g.pid == *pid));
    }

    fn snapshot(&self) -> Snapshot {
        let mut dimensions: Vec<DimensionStatus> = self.statuses.values().cloned().collect();
        dimensions.sort_by_key(|d| d.kind);
        Snapshot {
            active: self
                .active
                .as_ref()
                .filter(|_| self.hold != Hold::Released)
                .map(|(key, profile)| ActiveGame {
                    key: key.clone(),
                    name: profile.name.clone(),
                }),
            paused: self.paused,
            dimensions,
            config_error: self.config.error.clone(),
            overridden: self.hold != Hold::None,
            detection: self.detector.status(),
            finished: self.finished,
        }
    }

    fn publish(&mut self) {
        let snapshot = self.snapshot();
        if self.published.as_ref() != Some(&snapshot) {
            self.sink.snapshot(&snapshot);
            self.published = Some(snapshot);
        }
    }
}

/// "HDR on", "No HDR display", "Sonar: Overwatch", "Sonar failed".
fn describe(
    kind: DimensionKind,
    result: &Result<DimensionState, crate::core::dimension::DimensionError>,
) -> String {
    match (kind, result) {
        (DimensionKind::Hdr, Ok(state)) if !state.value.contains(kind.label()) => {
            format!("HDR {}", state.value.to_lowercase())
        }
        (_, Ok(state)) => kind.labeled_value(": ", &state.value),
        (_, Err(_)) => format!("{} failed", kind.label()),
    }
}
