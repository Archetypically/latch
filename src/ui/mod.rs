//! gpui windows: the settings window and the tray flyout.
//! STUB: replaced by the UI worker. The public functions below are the
//! contract `app.rs` calls; keep their signatures.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::App;

use crate::core::state::{AppStatus, Command, Snapshot};
use crate::win::hdr::DisplayInfo;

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
    /// Running exe names, for "pick a running app". Slow-ish.
    fn running_exes(&self) -> Vec<String>;
    fn set_autostart(&self, enabled: bool);
    fn check_for_updates(&self);
    /// Open a file or folder with its default app.
    fn open_path(&self, path: &Path);
    /// Quit Latch.
    fn quit(&self);
}

/// Install the UI's globals. Call once, inside `Application::run`.
pub fn init(_cx: &mut App, _services: Arc<dyn Services>) {}

/// New runtime snapshot and/or app status; open windows re-render.
pub fn update_state(_cx: &mut App, _snapshot: Option<Snapshot>, _status: Option<AppStatus>) {}

/// Open the settings window, or bring it forward if open.
pub fn open_settings(_cx: &mut App) {}

/// Show the flyout by the tray icon, or close it if open. `anchor` is the
/// tray icon's rectangle in physical screen pixels (left, top, right, bottom).
pub fn toggle_flyout(_cx: &mut App, _anchor: Option<(i32, i32, i32, i32)>) {}
