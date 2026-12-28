//! What the runtime publishes (a [`Snapshot`]) and what it accepts (a [`Command`]).

use crate::core::dimension::{DimensionKind, DimensionState};

/// Everything the tray and the windows show. Cheap to clone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// The engaged game, if any.
    pub active: Option<ActiveGame>,
    /// The user paused watching: nothing engages until they resume.
    pub paused: bool,
    /// One row per dimension, in [`DimensionKind`] order.
    pub dimensions: Vec<DimensionStatus>,
    /// What broke the config on disk; the last good one still applies.
    pub config_error: Option<String>,
    /// A manual override holds a dimension away from its profile.
    pub overridden: bool,
    /// How Latch detects games right now.
    pub detection: Detection,
    pub finished: Finished,
}

/// How many times each command that may change nothing on screen has run to
/// its end. A window that sent one watches the count, so it can say the
/// command took.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Finished {
    pub reapply: u32,
    pub release: u32,
}

/// How the runtime detects games right now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Detection {
    /// Event-driven: ETW start events and exit waits.
    Events,
    /// Polling, as the config asks.
    #[default]
    Polling,
    /// The config asks for events, but Latch polls because of this.
    Fallback(Fallback),
}

/// Why event-driven detection does not run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fallback {
    /// Windows denied the session; the one-time admin step grants it.
    /// `granted`: that step ran before, yet Windows still says no.
    NeedsAccess { granted: bool },
    /// Event detection failed for another reason; Latch retries. One sentence.
    Unavailable(String),
}

/// The engaged game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveGame {
    pub key: String,
    pub name: String,
}

/// One dimension's row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DimensionStatus {
    pub kind: DimensionKind,
    /// Last state read back; a failure leaves it alone. `None` before the
    /// first read.
    pub state: Option<DimensionState>,
    /// Last failure; the next success clears it.
    pub error: Option<String>,
}

/// What the tray icon shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconState {
    Idle,
    Engaged,
    Attention,
}

impl Snapshot {
    /// Attention beats engaged beats idle.
    pub fn icon_state(&self) -> IconState {
        if self.config_error.is_some() || self.dimensions.iter().any(|d| d.error.is_some()) {
            IconState::Attention
        } else if self.active.is_some() {
            IconState::Engaged
        } else {
            IconState::Idle
        }
    }

    /// One line for the tray tooltip: "Latch: Overwatch engaged".
    pub fn tooltip(&self) -> String {
        let head = match (&self.active, self.paused) {
            (_, true) => "Latch: paused".to_owned(),
            (Some(game), false) => format!("Latch: {} engaged", game.name),
            (None, false) => "Latch: no game running".to_owned(),
        };
        if self.icon_state() == IconState::Attention {
            format!("{head}. Click for details.")
        } else {
            head
        }
    }

    pub fn dimension(&self, kind: DimensionKind) -> Option<&DimensionStatus> {
        self.dimensions.iter().find(|d| d.kind == kind)
    }
}

/// Requests from the tray menu, the flyout and the settings window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Turn HDR on or off now, outside any profile. Holds until the next
    /// game starts or ends.
    ForceHdr(bool),
    /// Apply the active profile (or the desktop) again, from scratch.
    Reapply,
    /// Release every dimension to the desktop defaults now.
    ReleaseAll,
    SetPaused(bool),
    /// The config file changed; read it now instead of at the next poll.
    ReloadConfig,
    /// Event access may have changed (the grant ran): check it again.
    RecheckDetection,
    /// The event detector saw a game start or end: look now. Internal.
    Wake,
    Shutdown,
}

/// Something the user should hear about once, as a toast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// "Overwatch engaged" or "Overwatch released"
    pub title: String,
    /// "HDR on. Sonar: Overwatch."
    pub body: String,
}

/// App-level status that lives outside the runtime: autostart and updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppStatus {
    /// Latch's own version, "0.1.0".
    pub version: String,
    /// Latch starts with Windows.
    pub autostart: bool,
    pub update: UpdateStatus,
    /// The one-time event access grant.
    pub grant: GrantStatus,
    /// Latch's admin step has given this account event access, so Settings
    /// offers to remove it.
    pub event_access: bool,
}

impl Default for AppStatus {
    fn default() -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            autostart: false,
            update: UpdateStatus::Idle,
            grant: GrantStatus::Idle,
            event_access: false,
        }
    }
}

/// An admin step for event access. Each takes one UAC prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessStep {
    /// Rights on Latch's session and the Kernel-Process provider only.
    Grant,
    /// Take those rights back.
    Remove,
}

/// Where the last event access step stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum GrantStatus {
    #[default]
    Idle,
    /// Windows asks for admin approval.
    Waiting,
    /// The user cancelled the admin prompt.
    Cancelled,
    /// The step removed event access.
    Removed,
    /// The step failed; the message says why.
    Failed(String),
}

/// Where the self-updater stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum UpdateStatus {
    /// No check yet this session.
    #[default]
    Idle,
    Checking,
    UpToDate,
    /// A newer release exists; the updater downloads and verifies it now.
    Installing {
        version: String,
    },
    /// A newer release exists, but a game stays engaged; the release installs
    /// once the game closes.
    Deferred {
        version: String,
    },
    /// The last check or install failed; the message says why.
    Failed(String),
}
