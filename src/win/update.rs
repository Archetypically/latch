//! Self-update from GitHub Releases. See SPEC.md, Self-update and releases.
//! STUB: replaced by the system worker.

use crate::core::state::UpdateStatus;

/// Run on startup with the process args. Finishes or rolls back an update
/// in progress. Returns false when this process should exit right away.
pub fn on_startup(_args: &[String]) -> bool {
    true
}

/// Call once the tray is up: tells a waiting previous version that this one started.
pub fn mark_started() {}

/// Check for a newer release and, if one exists, download, verify, swap and
/// restart. Blocking; call from a background thread. `report` receives each
/// status change. Returns true when the caller should exit for the restart.
pub fn check_and_install(_report: &dyn Fn(UpdateStatus)) -> bool {
    false
}

/// Passed to the new binary after a swap, so it waits for the old one to exit.
pub const RESTARTED_FLAG: &str = "--restarted-after-update";
