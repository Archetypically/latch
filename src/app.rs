//! Wires Latch together.
//!
//! Threads:
//! - main: gpui. Owns the windows, shows toasts, and is the hub every other
//!   thread reports to through one async channel.
//! - runtime: [`crate::core::runtime::Runtime`], detecting games and engaging.
//! - event detection: an ETW consumer and an exit waiter
//!   ([`crate::win::events`]), when event-driven detection runs.
//! - tray: its own hidden window and message loop ([`crate::win::tray`]).
//! - short-lived workers for update checks.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{App, AsyncApp, QuitMode, SystemNotification};

use crate::core::config;
use crate::core::game_paths::GamePaths;
use crate::core::game_search::{self, Found};
use crate::core::runtime::{Runtime, Sink};
use crate::core::setup;
use crate::core::state::{
    AccessStep, AppStatus, Command, Detection, Fallback, GrantStatus, Notice, Snapshot,
    UpdateStatus,
};
use crate::core::stores;
use crate::core::watcher::Watcher;
use crate::ui::{self, Services};
use crate::win::events::{self, Waker, WinDetector};
use crate::win::hdr::{self, DisplayInfo, Hdr};
use crate::win::setup as win_setup;
use crate::win::sonar::{self, Sonar};
use crate::win::stores as win_stores;
use crate::win::tray::{Tray, TrayAction};
use crate::win::{autostart, event_access, instance, paths, process::WinProcessControl, update};

/// The app identity toasts are posted under.
const APP_ID: &str = "Archetypically.Latch";
/// Toasts replace each other: one quiet notification at a time.
const NOTICE_TAG: &str = "latch-transition";
/// Daily update check; the first one runs a minute after start.
const UPDATE_EVERY: Duration = Duration::from_hours(24);
const UPDATE_FIRST: Duration = Duration::from_secs(60);
/// While a game is engaged, a found update is retried this often.
const UPDATE_RETRY: Duration = Duration::from_mins(10);
/// How long the tray thread holds a Quit (at sign-out, Windows ends the
/// process once it returns) waiting for the release to finish.
const RELEASE_WAIT: Duration = Duration::from_secs(4);
/// How long the copy setup starts waits for setup's window to close.
const AFTER_SETUP_WAIT: Duration = Duration::from_secs(30);

/// Everything other threads tell the main thread.
#[derive(Debug)]
enum AppEvent {
    Snapshot(Snapshot),
    Notice(Notice),
    /// A game (by its key) runs from this exe.
    GameSeen(String, PathBuf),
    Tray(TrayAction),
    Update(UpdateStatus),
    /// An event access step ended.
    Access(AccessStep, GrantStatus),
    /// The settings window asked for an event access step.
    AccessStep(AccessStep),
    /// An update is installed and the new binary is starting: exit now.
    RestartForUpdate,
}

type EventTx = async_channel::Sender<AppEvent>;

struct ChannelSink(EventTx);

impl Sink for ChannelSink {
    fn snapshot(&self, snapshot: &Snapshot) {
        let _ = self.0.send_blocking(AppEvent::Snapshot(snapshot.clone()));
    }

    fn notice(&self, notice: Notice) {
        let _ = self.0.send_blocking(AppEvent::Notice(notice));
    }

    fn game_seen(&self, key: &str, path: &Path) {
        let _ = self
            .0
            .send_blocking(AppEvent::GameSeen(key.to_owned(), path.to_owned()));
    }
}

/// The [`Services`] the windows use.
struct AppServices {
    commands: mpsc::Sender<Command>,
    events: EventTx,
    config_path: PathBuf,
    watcher: Mutex<Watcher>,
}

impl Services for AppServices {
    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    fn config_path(&self) -> PathBuf {
        self.config_path.clone()
    }

    fn displays(&self) -> Result<Vec<DisplayInfo>, String> {
        hdr::list_displays().map_err(|e| e.message)
    }

    fn sonar_presets(&self) -> Result<Vec<String>, String> {
        sonar::list_game_presets().map_err(|e| e.message)
    }

    fn games_to_add(&self) -> Vec<Found> {
        let mut running = self
            .watcher
            .lock()
            .map_or_else(|_| Vec::new(), |mut w| w.running_apps(events::image_path));
        // Windows' own programs are no one's games.
        if let Some(windows) = std::env::var_os("SystemRoot").map(PathBuf::from) {
            running.retain(|app| {
                !app.path
                    .as_deref()
                    .is_some_and(|path| stores::starts_with(path, &windows))
            });
        }
        game_search::combine(win_stores::installed_games(), running)
    }

    fn set_autostart(&self, enabled: bool) {
        let _ = self
            .events
            .send_blocking(AppEvent::Tray(TrayAction::SetAutostart(enabled)));
    }

    fn check_for_updates(&self) {
        let _ = self
            .events
            .send_blocking(AppEvent::Tray(TrayAction::CheckForUpdates));
    }

    fn open_path(&self, path: &Path) {
        open_path(path);
    }

    fn open_link(&self, url: &'static str) {
        open_path(Path::new(url));
    }

    fn quit(&self) {
        let _ = self.events.send_blocking(AppEvent::Tray(TrayAction::Quit));
    }

    fn event_access(&self, step: AccessStep) {
        let _ = self.events.send_blocking(AppEvent::AccessStep(step));
    }
}

/// Releases everything exactly once, from whichever path gets there first:
/// the hub's quit, gpui's quit (say, at sign-out), or neither (the tray's
/// sign-out handler waits on [`Releaser::wait`]).
struct Releaser {
    commands: mpsc::Sender<Command>,
    runtime: Mutex<Option<thread::JoinHandle<()>>>,
    tray: Mutex<Option<Tray>>,
    done: (Mutex<bool>, Condvar),
}

impl Releaser {
    /// Stop the runtime (which releases every dimension), mark the release
    /// done, then remove the tray icon. Later calls do nothing.
    fn release(&self) {
        // Held through the join, so a second caller waits for the first.
        let mut runtime = self.runtime.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(handle) = runtime.take() {
            let _ = self.commands.send(Command::Shutdown);
            // The runtime releases every dimension before it returns. Wait
            // for it, so quitting never leaves a game's HDR on.
            let _ = handle.join();
        }
        drop(runtime);
        // Signal before the tray shutdown: the tray thread may be blocked in
        // `wait`, and the tray shutdown waits for that thread.
        *self.done.0.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.done.1.notify_all();
        let tray = self
            .tray
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(tray) = tray {
            tray.shutdown();
        }
    }

    /// Block until [`Releaser::release`] has released, or `timeout` passes.
    fn wait(&self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        let mut done = self.done.0.lock().unwrap_or_else(PoisonError::into_inner);
        while !*done {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                log::warn!("release did not finish in time");
                return;
            }
            done = self
                .done
                .1
                .wait_timeout(done, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

/// State the main thread keeps between events.
struct Hub {
    commands: mpsc::Sender<Command>,
    events: EventTx,
    tray: Option<Tray>,
    snapshot: Snapshot,
    status: AppStatus,
    releaser: Arc<Releaser>,
    /// A game is engaged; updates wait while this is true.
    engaged: Arc<AtomicBool>,
    updating: bool,
}

/// Start Latch. Returns when the user quits.
#[allow(clippy::too_many_lines)] // the startup sequence, in order
pub fn run(args: &[String]) -> ExitCode {
    // Setup and uninstall run without the log: the log would create the data
    // folder (which marks Latch as used before, so a cancelled setup would
    // never be offered again), and uninstall may be deleting that folder.
    if args.iter().any(|a| a == setup::UNINSTALL_FLAG) {
        return ui::run_setup(ui::SetupMode::Uninstall, false);
    }
    let start = win_setup::first_start(args);
    if setup::offer_setup(start) {
        return ui::run_setup(ui::SetupMode::Install, start.asked);
    }

    crate::core::logger::init(&paths::log_path(), log::LevelFilter::Info);
    log::info!("latch {} starting", env!("CARGO_PKG_VERSION"));

    if !update::on_startup(args) {
        return ExitCode::SUCCESS;
    }
    let after_setup = args.iter().any(|a| a == setup::AFTER_SETUP_FLAG);
    let restarted = args.iter().any(|a| a == update::RESTARTED_FLAG);
    let open_settings = args.iter().any(|a| a == setup::OPEN_SETTINGS_FLAG);
    let wait = if restarted {
        update::RESTARTED_WAIT
    } else if after_setup {
        // Setup holds the mutex until its window has closed.
        AFTER_SETUP_WAIT
    } else {
        Duration::ZERO
    };
    let Some(_instance) = instance::acquire(wait) else {
        if restarted || after_setup {
            log::info!("another Latch still runs; exiting");
        } else {
            // Started again from Start or a shortcut: bring up the running one.
            log::info!("another Latch already runs; asking it to open settings");
            instance::show_running();
        }
        return ExitCode::SUCCESS;
    };

    win_setup::refresh_uninstall_entry();

    let config_path = paths::config_path();
    let first = config::load_or_create(&config_path);
    if let Err(e) = &first {
        log::warn!("config: {e:#}");
    }
    let first = first.map_err(|e| e.to_string());
    autostart::register_on_first_launch();

    let (commands, command_rx) = mpsc::channel::<Command>();
    let (events, event_rx) = async_channel::unbounded::<AppEvent>();

    let runtime = spawn_runtime(
        config_path.clone(),
        first,
        commands.clone(),
        command_rx,
        events.clone(),
    );

    let releaser = Arc::new(Releaser {
        commands: commands.clone(),
        runtime: Mutex::new(Some(runtime)),
        tray: Mutex::new(None),
        done: (Mutex::new(false), Condvar::new()),
    });

    let tray = spawn_tray(events.clone(), Arc::clone(&releaser));
    // Setup and uninstall ask a running Latch to quit, so it can release
    // its game settings before its file is replaced or removed.
    let quit_events = events.clone();
    instance::listen_for_quit(move || {
        let _ = quit_events.send_blocking(AppEvent::Tray(TrayAction::Quit));
    });
    let show_events = events.clone();
    instance::listen_for_show(move || {
        let _ = show_events.send_blocking(AppEvent::Tray(TrayAction::OpenSettings));
    });

    if let Some(tray) = &tray {
        *releaser.tray.lock().unwrap_or_else(PoisonError::into_inner) = Some(tray.clone());
    }
    let engaged = Arc::new(AtomicBool::new(false));
    // Always scheduled: each run re-reads `check_updates` from the config.
    schedule_update_checks(events.clone());

    let services: Arc<dyn Services> = Arc::new(AppServices {
        commands: commands.clone(),
        events: events.clone(),
        config_path,
        watcher: Mutex::new(Watcher::new()),
    });

    let hub = Hub {
        commands,
        events,
        tray,
        snapshot: Snapshot::default(),
        status: AppStatus {
            autostart: autostart::is_enabled(),
            event_access: event_access::granted(),
            ..AppStatus::default()
        },
        releaser: Arc::clone(&releaser),
        engaged,
        updating: false,
    };

    // Latch lives in the tray: closing the flyout or settings must not quit.
    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            cx.set_app_identity(APP_ID, "Latch");
            // Whatever ends gpui (say, sign-out), release first. A no-op after
            // the hub's own shutdown.
            cx.on_app_quit(move |_| {
                releaser.release();
                async {}
            })
            .detach();
            ui::init(cx, services, GamePaths::load(paths::game_paths_path()));
            ui::update_state(cx, Some(hub.snapshot.clone()), Some(hub.status.clone()));
            if let Some(tray) = &hub.tray {
                tray.update(&hub.snapshot, &hub.status);
            }
            update::mark_started();
            if open_settings {
                ui::open_settings(cx);
            }
            cx.spawn(async move |cx: &mut AsyncApp| {
                let mut hub = hub;
                while let Ok(event) = event_rx.recv().await {
                    let quit = cx.update(|cx| hub.handle(event, cx));
                    if quit {
                        break;
                    }
                }
            })
            .detach();
        });
    log::info!("latch stopped");
    ExitCode::SUCCESS
}

impl Hub {
    /// Returns true once Latch is shutting down.
    fn handle(&mut self, event: AppEvent, cx: &mut App) -> bool {
        match event {
            AppEvent::Snapshot(snapshot) => {
                self.engaged
                    .store(snapshot.active.is_some(), Ordering::Relaxed);
                let ask = matches!(
                    snapshot.detection,
                    Detection::Fallback(Fallback::NeedsAccess { .. })
                ) && self.snapshot.detection != snapshot.detection;
                self.snapshot = snapshot;
                self.refresh(cx, true, false);
                // The one-time ask: open settings at the note, once ever.
                if ask && !event_access::asked() {
                    event_access::mark_asked();
                    log::info!("event access: asking once, in settings");
                    ui::show_detection(cx);
                }
            }
            AppEvent::Access(step, status) => {
                let done = matches!(status, GrantStatus::Idle | GrantStatus::Removed);
                if done && step == AccessStep::Remove {
                    // Without access, events cannot run: say so in the config.
                    set_polling(&paths::config_path(), &self.commands);
                }
                if done {
                    // The step ran: the runtime checks access again.
                    let _ = self.commands.send(Command::RecheckDetection);
                }
                self.status.grant = status;
                self.status.event_access = event_access::granted();
                self.refresh(cx, false, true);
            }
            AppEvent::AccessStep(step) => self.run_access_step(step, cx),
            AppEvent::Notice(notice) => {
                cx.show_system_notification(SystemNotification {
                    tag: NOTICE_TAG.into(),
                    title: notice.title.into(),
                    body: notice.body.into(),
                    actions: Vec::new(),
                });
            }
            AppEvent::GameSeen(key, path) => ui::game_seen(cx, &key, &path),
            AppEvent::Update(status) => {
                // A deferred update keeps its worker, which retries later.
                if !matches!(
                    status,
                    UpdateStatus::Checking
                        | UpdateStatus::Installing { .. }
                        | UpdateStatus::Deferred { .. }
                ) {
                    self.updating = false;
                }
                self.status.update = status;
                self.refresh(cx, false, true);
            }
            AppEvent::RestartForUpdate => {
                log::info!("restarting into the new version");
                self.shutdown(cx);
                return true;
            }
            AppEvent::Tray(action) => return self.tray_action(action, cx),
        }
        false
    }

    fn tray_action(&mut self, action: TrayAction, cx: &mut App) -> bool {
        match action {
            TrayAction::Command(command) => {
                let _ = self.commands.send(command);
            }
            TrayAction::ToggleFlyout { anchor } => ui::toggle_flyout(cx, anchor),
            TrayAction::OpenSettings => ui::open_settings(cx),
            TrayAction::OpenConfigFile => open_path(&paths::config_path()),
            TrayAction::OpenLog => open_path(&paths::log_path()),
            TrayAction::CheckForUpdates => self.check_updates_now(),
            TrayAction::SetAutostart(enabled) => {
                if let Err(e) = autostart::set_enabled(enabled) {
                    log::warn!("autostart: {e}");
                }
                self.status.autostart = autostart::is_enabled();
                self.refresh(cx, false, true);
            }
            TrayAction::Quit => {
                self.shutdown(cx);
                return true;
            }
        }
        false
    }

    fn refresh(&self, cx: &mut App, snapshot: bool, status: bool) {
        if let Some(tray) = &self.tray {
            tray.update(&self.snapshot, &self.status);
        }
        ui::update_state(
            cx,
            snapshot.then(|| self.snapshot.clone()),
            status.then(|| self.status.clone()),
        );
    }

    /// Run an event access step on a worker: it blocks on the admin prompt.
    fn run_access_step(&mut self, step: AccessStep, cx: &mut App) {
        if self.status.grant == GrantStatus::Waiting {
            return;
        }
        self.status.grant = GrantStatus::Waiting;
        self.refresh(cx, false, true);
        let events = self.events.clone();
        let spawned = thread::Builder::new()
            .name("latch-access".into())
            .spawn(move || {
                let status = match event_access::run_step(step) {
                    event_access::Outcome::Done if step == AccessStep::Remove => {
                        GrantStatus::Removed
                    }
                    event_access::Outcome::Done => GrantStatus::Idle,
                    event_access::Outcome::Cancelled => GrantStatus::Cancelled,
                    event_access::Outcome::Failed(message) => {
                        log::warn!("event access: {message}");
                        GrantStatus::Failed(message)
                    }
                };
                let _ = events.send_blocking(AppEvent::Access(step, status));
            });
        if let Err(e) = spawned {
            self.status.grant = GrantStatus::Failed(format!("Could not start the admin step: {e}"));
            self.refresh(cx, false, true);
        }
    }

    fn check_updates_now(&mut self) {
        if self.updating {
            return;
        }
        self.updating = spawn_update_check(self.events.clone(), Arc::clone(&self.engaged));
    }

    /// Release everything, remove the icon, and stop gpui.
    fn shutdown(&mut self, cx: &mut App) {
        self.releaser.release();
        cx.quit();
    }
}

/// Switch the config to polling, keeping the file's comments.
fn set_polling(path: &Path, commands: &mpsc::Sender<Command>) {
    let Ok(mut config) = config::load_or_create(path) else {
        log::warn!("removed event access, but the config does not parse; leaving it alone");
        return;
    };
    config.general.detection = config::DetectionMode::Polling;
    match config::save(path, &config) {
        Ok(()) => {
            let _ = commands.send(Command::ReloadConfig);
        }
        Err(e) => log::warn!("could not switch the config to polling: {e}"),
    }
}

/// Start the runtime on its own thread.
fn spawn_runtime(
    config_path: PathBuf,
    first: Result<config::Config, String>,
    commands: mpsc::Sender<Command>,
    command_rx: mpsc::Receiver<Command>,
    events: EventTx,
) -> thread::JoinHandle<()> {
    let sink = Box::new(ChannelSink(events));
    // The event detector wakes the runtime the moment a game starts or ends.
    let waker: Waker = Arc::new(move || {
        let _ = commands.send(Command::Wake);
    });
    thread::Builder::new()
        .name("latch-runtime".into())
        .spawn(move || {
            let dimensions: Vec<Box<dyn crate::core::dimension::Dimension>> =
                vec![Box::new(Hdr::new()), Box::new(Sonar::new())];
            Runtime::new(
                config_path,
                first,
                dimensions,
                Box::new(WinProcessControl),
                Box::new(WinDetector::new(waker)),
                sink,
            )
            .run(&command_rx);
        })
        .expect("spawn the runtime thread")
}

/// Start the tray. Its Quit waits for the release; see [`RELEASE_WAIT`].
fn spawn_tray(events: EventTx, releaser: Arc<Releaser>) -> Option<Tray> {
    let tray = Tray::spawn(Box::new(move |action| {
        let quit = action == TrayAction::Quit;
        let _ = events.send_blocking(AppEvent::Tray(action));
        if quit {
            // At sign-out Windows ends the process once the tray's handler
            // returns: hold it until the release is done. The release
            // signals before it shuts the tray down, so this never
            // deadlocks with that join.
            releaser.wait(RELEASE_WAIT);
        }
    }));
    match tray {
        Ok(tray) => Some(tray),
        Err(e) => {
            log::error!("could not create the tray icon: {e}");
            None
        }
    }
}

fn schedule_update_checks(events: EventTx) {
    let _ = thread::Builder::new()
        .name("latch-update-timer".into())
        .spawn(move || {
            thread::sleep(UPDATE_FIRST);
            loop {
                let enabled = config::load_or_create(&paths::config_path())
                    .map_or(true, |c| c.general.check_updates);
                if enabled
                    && events
                        .send_blocking(AppEvent::Tray(TrayAction::CheckForUpdates))
                        .is_err()
                {
                    return;
                }
                thread::sleep(UPDATE_EVERY);
            }
        });
}

/// Check and install on a worker thread. An install never runs while a game
/// is engaged (it would toggle HDR mid-game): it waits, retrying every
/// [`UPDATE_RETRY`] until no game is engaged. Returns false if the thread
/// could not start.
fn spawn_update_check(events: EventTx, engaged: Arc<AtomicBool>) -> bool {
    thread::Builder::new()
        .name("latch-update".into())
        .spawn(move || {
            let report = |status: UpdateStatus| {
                let _ = events.send_blocking(AppEvent::Update(status));
            };
            let may_install = || !engaged.load(Ordering::Relaxed);
            loop {
                match update::check_and_install(&report, &may_install) {
                    update::Outcome::Restart => {
                        let _ = events.send_blocking(AppEvent::RestartForUpdate);
                        return;
                    }
                    update::Outcome::Done => return,
                    update::Outcome::Deferred => {
                        thread::sleep(UPDATE_RETRY);
                        while engaged.load(Ordering::Relaxed) {
                            if events.is_closed() {
                                return;
                            }
                            thread::sleep(UPDATE_RETRY);
                        }
                    }
                }
            }
        })
        .map_err(|e| log::warn!("could not start the update check: {e}"))
        .is_ok()
}

/// Open a file, a folder or a web address with its default app.
fn open_path(path: &Path) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, w};

    let target = HSTRING::from(path.as_os_str());
    // SAFETY: every pointer is a valid null-terminated wide string that
    // outlives the call.
    let result = unsafe { ShellExecuteW(None, w!("open"), &target, None, None, SW_SHOWNORMAL) };
    // ShellExecuteW returns a value greater than 32 on success.
    if result.0 as usize <= 32 {
        log::warn!("could not open {}", path.display());
    }
}
