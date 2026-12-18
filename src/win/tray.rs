//! The notification-area icon and its right-click menu. Runs on its own
//! thread with its own hidden window and message loop, so it never shares
//! gpui's event loop. STUB: replaced by the tray worker.

use crate::core::state::{AppStatus, Command, Snapshot};

/// What the tray asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayAction {
    /// Pass straight to the runtime.
    Command(Command),
    /// Left click: show or hide the flyout. `anchor` is the icon's rectangle
    /// in physical screen pixels (left, top, right, bottom), when Windows says.
    ToggleFlyout {
        anchor: Option<(i32, i32, i32, i32)>,
    },
    OpenSettings,
    OpenConfigFile,
    OpenLog,
    CheckForUpdates,
    SetAutostart(bool),
    Quit,
}

/// Handle to the tray thread. Cheap to clone; dropping does not remove the icon.
#[derive(Debug, Clone)]
pub struct Tray;

impl Tray {
    /// Start the tray thread and show the icon.
    pub fn spawn(_on_action: Box<dyn Fn(TrayAction) + Send + 'static>) -> Result<Self, String> {
        Ok(Self)
    }

    /// Redraw the icon, tooltip and menu for new state.
    pub fn update(&self, _snapshot: &Snapshot, _status: &AppStatus) {}

    /// Remove the icon and end the thread.
    pub fn shutdown(&self) {}
}
