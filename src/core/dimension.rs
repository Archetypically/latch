//! A dimension is one setting Latch engages for a game and releases after.
//!
//! Adding a dimension means one module that implements [`Dimension`] and one
//! optional field on [`crate::core::config::Game`] and
//! [`crate::core::config::Desktop`], read through [`Profile`].

use std::fmt;

/// Which dimension. Order here is the order rows appear in the tray and UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DimensionKind {
    Hdr,
    Sonar,
}

impl DimensionKind {
    /// Short label for menus and toasts.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Hdr => "HDR",
            Self::Sonar => "Sonar",
        }
    }

    /// A value behind its label ("HDR: On"), or alone if it names HDR itself
    /// ("No HDR display"). A Sonar value holds a preset's name, which can say
    /// anything, so it always keeps its label.
    pub fn labeled_value(self, separator: &str, value: &str) -> String {
        if self == Self::Hdr && value.contains(self.label()) {
            value.to_owned()
        } else {
            format!("{}{separator}{value}", self.label())
        }
    }

    /// An error behind its label, or alone if it names the dimension itself.
    pub fn labeled_error(self, error: &str) -> String {
        if error.contains(self.label()) {
            error.to_owned()
        } else {
            format!("{}: {error}", self.label())
        }
    }
}

/// The settings one dimension should hold right now: either a game's
/// (on engage) or the desktop's (on release).
///
/// `None` in a field means "this profile does not touch it". For the desktop
/// profile that means "restore what was there before the game started".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Profile {
    /// "Overwatch", or "Desktop".
    pub name: String,
    pub hdr: Option<bool>,
    pub sonar_preset: Option<String>,
    /// Monitor friendly name; `None` is every HDR-capable display.
    pub monitor: Option<String>,
}

impl Profile {
    /// The profile for a configured game.
    pub fn for_game(game: &crate::core::config::Game) -> Self {
        Self {
            name: game.display_name().to_owned(),
            hdr: game.hdr,
            sonar_preset: game.sonar_preset.clone(),
            monitor: game.monitor.clone(),
        }
    }

    /// Whether this profile sets `kind`. A game profile that does not set a
    /// dimension releases it to the desktop instead of engaging it.
    pub fn sets(&self, kind: DimensionKind) -> bool {
        match kind {
            DimensionKind::Hdr => self.hdr.is_some(),
            DimensionKind::Sonar => self.sonar_preset.is_some(),
        }
    }

    /// The desktop defaults to release to.
    pub fn desktop(desktop: &crate::core::config::Desktop) -> Self {
        Self {
            name: "Desktop".to_owned(),
            hdr: desktop.hdr,
            sonar_preset: desktop.sonar_preset.clone(),
            monitor: None,
        }
    }
}

/// What a dimension reads back after setting or on request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DimensionState {
    /// The value, short: "On", "Off", "Overwatch".
    pub value: String,
    /// Where it applies, if that matters: "AW3225QF", "2 displays".
    pub detail: Option<String>,
    /// True when the dimension holds a game's setting rather than the desktop's.
    pub engaged: bool,
}

impl DimensionState {
    pub fn new(value: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            detail: None,
            engaged: false,
        }
    }

    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    #[must_use]
    pub fn engaged(mut self, engaged: bool) -> Self {
        self.engaged = engaged;
        self
    }
}

/// A dimension could not do its job. Never fatal: the others keep working.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DimensionError {
    /// One plain sentence for the tray: "SteelSeries GG is not running."
    pub message: String,
}

impl DimensionError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for DimensionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for DimensionError {}

/// One setting Latch can engage and release.
///
/// Every call is idempotent and verified: implementations set the value,
/// read it back, and return what they read. They log their own detail at
/// `debug`; the runtime logs the outcome at `info`/`warn`.
pub trait Dimension: Send {
    fn kind(&self) -> DimensionKind;

    /// Apply the profile's setting for this dimension. The runtime only calls
    /// this when [`Profile::sets`] is true for this dimension.
    ///
    /// The first engage after a release remembers the prior state, so that
    /// [`Dimension::release`] can restore it. Engaging one game after another
    /// keeps the state remembered from before the first.
    fn engage(&mut self, profile: &Profile) -> Result<DimensionState, DimensionError>;

    /// Undo what Latch engaged: set the engaged setting back to the desktop
    /// profile's explicit value, or to the remembered prior state where it
    /// sets none (SPEC: "Game exits → set the one back to the desktop
    /// defaults"). Forgets the prior state only once that succeeds, so a
    /// failed release can be retried.
    ///
    /// When nothing is engaged (no prior state remembered), release changes
    /// nothing, whatever the desktop profile says, and only reads and returns
    /// the current state. The runtime calls release for every dimension a
    /// game does not set, and on shutdown and Release all, so this keeps a
    /// setting the user picked by hand.
    fn release(&mut self, desktop: &Profile) -> Result<DimensionState, DimensionError>;

    /// Read the state without changing anything.
    fn current_state(&mut self) -> Result<DimensionState, DimensionError>;

    /// True while a prior state is remembered: an engage is in effect (or
    /// half in effect), so [`Dimension::release`] has something to undo.
    /// When false, release only reads the state.
    fn holds_engage(&self) -> bool;

    /// True when the game must be relaunched for `profile` to take effect,
    /// because the game only reads this setting at startup. Only HDR says
    /// yes, and only when the profile wants HDR on and it is off now.
    fn needs_relaunch(&mut self, _profile: &Profile) -> bool {
        false
    }
}
