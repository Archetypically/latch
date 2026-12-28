//! gpui windows: the settings window and the tray flyout.
//!
//! The latest [`Snapshot`] and [`AppStatus`] live in the [`Live`] global.
//! [`update_state`] replaces them, and every open view observes the global
//! and re-renders. `app.rs` calls the public functions below; keep their
//! signatures.

mod app_icon;
mod controls;
mod flyout;
mod mark;
mod motion;
mod platform;
mod settings;
mod setup;
mod text_input;
mod theme;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{App, Global, KeyBinding, Window, actions};

use crate::core::game_paths::GamePaths;
use crate::core::game_search::Found;
use crate::core::state::{AppStatus, Command, Snapshot};
use crate::win::hdr::DisplayInfo;

use self::app_icon::AppIcons;
use self::theme::{Fonts, Theme};

pub use self::setup::{Mode as SetupMode, run as run_setup};

/// What the windows need from the rest of the app. Every method may block
/// briefly (HTTP to GG, display queries): call the slow ones from
/// `cx.background_spawn`, never on the UI thread.
pub trait Services: Send + Sync + 'static {
    /// Send a command to the runtime.
    fn send(&self, command: Command);
    /// The config file the settings window reads and writes.
    fn config_path(&self) -> PathBuf;
    /// Active displays, for the monitor picker. Slow-ish.
    fn displays(&self) -> Result<Vec<DisplayInfo>, String>;
    /// Sonar Game presets by name, for the preset picker. Slow: HTTP.
    fn sonar_presets(&self) -> Result<Vec<String>, String>;
    /// Installed games and running apps, for Add a game. Slow: reads the
    /// stores' files and the process list.
    fn games_to_add(&self) -> Vec<Found>;
    fn set_autostart(&self, enabled: bool);
    fn check_for_updates(&self);
    /// Open a file or folder with its default app.
    fn open_path(&self, path: &Path);
    /// Open a web page in the browser.
    fn open_link(&self, url: &'static str);
    /// Quit Latch.
    fn quit(&self);
    /// Run an event access step (one UAC prompt).
    fn event_access(&self, step: crate::core::state::AccessStep);
}

actions!(latch_ui, [FocusNext, FocusPrevious]);

/// The state every window shows. Views observe this global.
pub(crate) struct Live {
    pub services: Arc<dyn Services>,
    pub snapshot: Snapshot,
    pub status: AppStatus,
    /// Mica can sit behind our windows on this build of Windows.
    pub mica: bool,
    pub throw: Throw,
}

impl Global for Live {}

impl Live {
    pub fn get(cx: &App) -> &Self {
        cx.global::<Self>()
    }
}

/// The last change between idle and engaged, so the mark can animate it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Throw {
    /// Where the block heads.
    pub engaged: bool,
    /// Goes up on every change and forms part of the animation's element id, so
    /// each change plays once. A window records it when it opens and animates
    /// only later changes.
    pub generation: u64,
    pub at: Option<Instant>,
    /// Where the block sat when this change began: 0 idle, 1 engaged. A change
    /// that interrupts a drop starts from the block's spot, not from the far
    /// end.
    pub from: f32,
}

impl Throw {
    const fn target(&self) -> f32 {
        if self.engaged { 1. } else { 0. }
    }

    /// The full drop's duration (DESIGN.md), shorter in proportion when an
    /// interrupted drop has less distance left to cover.
    pub fn duration(&self) -> Duration {
        let full = if self.engaged {
            theme::motion::THROW
        } else {
            theme::motion::RELEASE
        };
        full.mul_f32((self.target() - self.from).abs().clamp(0., 1.))
    }

    /// The block's position at `now`: 0 idle, 1 engaged.
    pub fn position(&self, now: Instant) -> f32 {
        let Some(at) = self.at else {
            return self.target();
        };
        let duration = self.duration();
        if duration.is_zero() {
            return self.target();
        }
        let t = now.saturating_duration_since(at).as_secs_f32() / duration.as_secs_f32();
        let eased = theme::standard_curve()(t.min(1.));
        self.from + (self.target() - self.from) * eased
    }

    /// True while the block still moves at `now`.
    pub fn moving(&self, now: Instant) -> bool {
        self.at
            .is_some_and(|at| now.saturating_duration_since(at) < self.duration())
    }
}

/// Open windows. They stay apart from [`Live`] so that storing a handle
/// re-renders nothing.
#[derive(Default)]
struct Windows {
    settings: Option<gpui::WindowHandle<settings::SettingsView>>,
    flyout: Option<gpui::WindowHandle<flyout::FlyoutView>>,
    /// `open_window` builds the window a tick later; a second request in
    /// that gap must not open a second window.
    settings_opening: bool,
    flyout_opening: bool,
    /// When the flyout last closed itself. A tray click right after closed it,
    /// and does not ask to reopen it.
    flyout_closed: Option<Instant>,
    /// A press on the tray icon closed the flyout (the cursor sat on the icon).
    /// Its release sends a toggle that must not reopen the flyout, so
    /// [`toggle_flyout`] swallows it, up to [`flyout::SWALLOW_FOR`] after the
    /// press.
    swallow_toggle: Option<Instant>,
}

impl Global for Windows {}

/// The palette for `window`, following the system light or dark mode.
pub(crate) fn theme(window: &Window, cx: &App) -> Theme {
    Theme::new(window.appearance(), Live::get(cx).mica)
}

/// Install the UI's globals. Call once, inside `Application::run`.
pub fn init(cx: &mut App, services: Arc<dyn Services>, paths: GamePaths) {
    cx.set_global(Fonts::resolve(cx));
    cx.set_global(AppIcons::new(paths));
    cx.set_reduce_motion(platform::reduced_motion());
    cx.set_global(Live {
        services,
        snapshot: Snapshot::default(),
        status: AppStatus::default(),
        mica: platform::mica_supported(),
        throw: Throw {
            engaged: false,
            generation: 0,
            at: None,
            from: 0.,
        },
    });
    cx.set_global(Windows::default());
    text_input::bind_keys(cx);
    cx.bind_keys([
        KeyBinding::new("tab", FocusNext, None),
        KeyBinding::new("shift-tab", FocusPrevious, None),
    ]);
}

/// New runtime snapshot and/or app status; open windows re-render.
pub fn update_state(cx: &mut App, snapshot: Option<Snapshot>, status: Option<AppStatus>) {
    let live = cx.global_mut::<Live>();
    if let Some(snapshot) = snapshot {
        let engaged = snapshot.active.is_some();
        if engaged != live.throw.engaged {
            let now = Instant::now();
            live.throw = Throw {
                engaged,
                generation: live.throw.generation.wrapping_add(1),
                at: Some(now),
                from: live.throw.position(now),
            };
        }
        live.snapshot = snapshot;
    }
    if let Some(status) = status {
        live.status = status;
    }
}

/// A configured game runs from `path`: remember it, for the game's icon.
pub fn game_seen(cx: &mut App, key: &str, path: &Path) {
    AppIcons::learn(cx, key, path);
}

/// Open the settings window, or bring the open one forward.
pub fn open_settings(cx: &mut App) {
    if cx.global::<Windows>().settings_opening {
        return;
    }
    if let Some(handle) = cx.global::<Windows>().settings
        && handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        return;
    }
    // Pick up a change to "Animation effects" since the last window.
    cx.set_reduce_motion(platform::reduced_motion());
    settings::open(cx);
}

/// Open settings at General, which holds game detection and the one-time event
/// access note.
pub fn show_detection(cx: &mut App) {
    if let Some(handle) = cx.global::<Windows>().settings
        && handle
            .update(cx, |view, window, cx| {
                view.show_general(window, cx);
                window.activate_window();
            })
            .is_ok()
    {
        return;
    }
    if cx.global::<Windows>().settings_opening {
        return;
    }
    cx.set_reduce_motion(platform::reduced_motion());
    settings::open_at_general(cx);
}

/// Show the flyout by the tray icon, or close an open one. `anchor` holds the
/// tray icon's rectangle in physical screen pixels (left, top, right, bottom).
pub fn toggle_flyout(cx: &mut App, anchor: Option<(i32, i32, i32, i32)>) {
    let windows = cx.global_mut::<Windows>();
    if windows.flyout_opening {
        return;
    }
    if windows.flyout.is_some() {
        windows.swallow_toggle = None;
        flyout::close(cx);
        return;
    }
    let swallow = windows
        .swallow_toggle
        .take()
        .is_some_and(|at| at.elapsed() < flyout::SWALLOW_FOR);
    let closed_just_now = windows
        .flyout_closed
        .take()
        .is_some_and(|at| at.elapsed() < flyout::REOPEN_GUARD);
    if swallow || closed_just_now {
        return;
    }
    cx.set_reduce_motion(platform::reduced_motion());
    flyout::open(cx, anchor);
}
