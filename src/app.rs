//! Wires Latch together.
//!
//! Threads:
//! - main: gpui. Owns the windows, shows toasts, and is the hub every other
//!   thread reports to through one async channel.
//! - runtime: [`crate::core::runtime::Runtime`], polling and engaging.
//! - tray: its own hidden window and message loop ([`crate::win::tray`]).
//! - short-lived workers for update checks.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use gpui::{App, AsyncApp, SystemNotification};

use crate::core::config;
use crate::core::runtime::{Runtime, Sink};
use crate::core::state::{AppStatus, Command, Notice, Snapshot, UpdateStatus};
use crate::ui::{self, Services};
use crate::win::hdr::{self, DisplayInfo, Hdr};
use crate::win::sonar::{self, Sonar};
use crate::win::tray::{Tray, TrayAction};
use crate::win::{autostart, instance, paths, process::WinProcessControl, update};

/// The app identity toasts are posted under.
const APP_ID: &str = "Archetypically.Latch";
/// Toasts replace each other: one quiet notification at a time.
const NOTICE_TAG: &str = "latch-transition";
/// Daily update check; the first one runs a minute after start.
const UPDATE_EVERY: Duration = Duration::from_hours(24);
const UPDATE_FIRST: Duration = Duration::from_secs(60);

/// Everything other threads tell the main thread.
#[derive(Debug)]
enum AppEvent {
    Snapshot(Snapshot),
    Notice(Notice),
    Tray(TrayAction),
    Update(UpdateStatus),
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
}

/// The [`Services`] the windows use.
struct AppServices {
    commands: mpsc::Sender<Command>,
    events: EventTx,
    config_path: PathBuf,
    watcher: Mutex<crate::core::watcher::Watcher>,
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

    fn running_exes(&self) -> Vec<String> {
        self.watcher
            .lock()
            .map_or_else(|_| Vec::new(), |mut w| w.running_exes())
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

    fn quit(&self) {
        let _ = self.events.send_blocking(AppEvent::Tray(TrayAction::Quit));
    }
}

/// State the main thread keeps between events.
struct Hub {
    commands: mpsc::Sender<Command>,
    events: EventTx,
    tray: Option<Tray>,
    snapshot: Snapshot,
    status: AppStatus,
    runtime: Option<thread::JoinHandle<()>>,
    updating: bool,
}

/// Start Latch. Returns when the user quits.
pub fn run(args: &[String]) -> ExitCode {
    crate::core::logger::init(&paths::log_path(), log::LevelFilter::Info);
    log::info!("latch {} starting", env!("CARGO_PKG_VERSION"));

    if !update::on_startup(args) {
        return ExitCode::SUCCESS;
    }
    let wait = if args.iter().any(|a| a == update::RESTARTED_FLAG) {
        Duration::from_secs(30)
    } else {
        Duration::ZERO
    };
    let Some(_instance) = instance::acquire(wait) else {
        log::info!("another Latch is running; exiting");
        return ExitCode::SUCCESS;
    };

    let config_path = paths::config_path();
    let first = config::load_or_create(&config_path).map_err(|e| e.to_string());
    if let Err(e) = &first {
        log::warn!("config: {e}");
    }
    let check_updates = first.as_ref().map_or(true, |c| c.general.check_updates);
    autostart::register_on_first_launch();

    let (commands, command_rx) = mpsc::channel::<Command>();
    let (events, event_rx) = async_channel::unbounded::<AppEvent>();

    let runtime = {
        let sink = Box::new(ChannelSink(events.clone()));
        let path = config_path.clone();
        thread::Builder::new()
            .name("latch-runtime".into())
            .spawn(move || {
                let dimensions: Vec<Box<dyn crate::core::dimension::Dimension>> =
                    vec![Box::new(Hdr::new()), Box::new(Sonar::new())];
                Runtime::new(path, first, dimensions, Box::new(WinProcessControl), sink)
                    .run(&command_rx);
            })
            .expect("spawn the runtime thread")
    };

    let tray = {
        let events = events.clone();
        match Tray::spawn(Box::new(move |action| {
            let _ = events.send_blocking(AppEvent::Tray(action));
        })) {
            Ok(tray) => Some(tray),
            Err(e) => {
                log::error!("could not create the tray icon: {e}");
                None
            }
        }
    };

    if check_updates {
        schedule_update_checks(events.clone());
    }

    let services: Arc<dyn Services> = Arc::new(AppServices {
        commands: commands.clone(),
        events: events.clone(),
        config_path,
        watcher: Mutex::new(crate::core::watcher::Watcher::new()),
    });

    let hub = Hub {
        commands,
        events,
        tray,
        snapshot: Snapshot::default(),
        status: AppStatus {
            autostart: autostart::is_enabled(),
            ..AppStatus::default()
        },
        runtime: Some(runtime),
        updating: false,
    };

    gpui_platform::application().run(move |cx: &mut App| {
        cx.set_app_identity(APP_ID, "Latch");
        ui::init(cx, services);
        ui::update_state(cx, Some(hub.snapshot.clone()), Some(hub.status.clone()));
        if let Some(tray) = &hub.tray {
            tray.update(&hub.snapshot, &hub.status);
        }
        update::mark_started();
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
                self.snapshot = snapshot;
                self.refresh(cx, true, false);
            }
            AppEvent::Notice(notice) => {
                cx.show_system_notification(SystemNotification {
                    tag: NOTICE_TAG.into(),
                    title: notice.title.into(),
                    body: notice.body.into(),
                    actions: Vec::new(),
                });
            }
            AppEvent::Update(status) => {
                if !matches!(
                    status,
                    UpdateStatus::Checking | UpdateStatus::Installing { .. }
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

    fn check_updates_now(&mut self) {
        if self.updating {
            return;
        }
        self.updating = true;
        spawn_update_check(self.events.clone());
    }

    /// Release everything, remove the icon, and stop gpui.
    fn shutdown(&mut self, cx: &mut App) {
        let _ = self.commands.send(Command::Shutdown);
        if let Some(runtime) = self.runtime.take() {
            // The runtime releases every dimension before it returns. Wait for
            // it, so quitting never leaves a game's HDR on.
            let _ = runtime.join();
        }
        if let Some(tray) = self.tray.take() {
            tray.shutdown();
        }
        cx.quit();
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

fn spawn_update_check(events: EventTx) {
    let _ = thread::Builder::new()
        .name("latch-update".into())
        .spawn(move || {
            let report = |status: UpdateStatus| {
                let _ = events.send_blocking(AppEvent::Update(status));
            };
            if update::check_and_install(&report) {
                let _ = events.send_blocking(AppEvent::RestartForUpdate);
            }
        });
}

/// Open a file or folder with its default app.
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
