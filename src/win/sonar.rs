//! SteelSeries Sonar's Game channel preset, through GG's local HTTP API.
//! See SPEC.md, Sonar implementation. STUB: replaced by the Sonar worker.

use crate::core::dimension::{Dimension, DimensionError, DimensionKind, DimensionState, Profile};

/// The Game channel's preset names, for the settings window's picker.
pub fn list_game_presets() -> Result<Vec<String>, DimensionError> {
    Err(DimensionError::new("Sonar is not implemented yet."))
}

/// The Sonar dimension.
#[derive(Debug, Default)]
pub struct Sonar;

impl Sonar {
    pub fn new() -> Self {
        Self
    }
}

impl Dimension for Sonar {
    fn kind(&self) -> DimensionKind {
        DimensionKind::Sonar
    }

    fn engage(&mut self, _profile: &Profile) -> Result<DimensionState, DimensionError> {
        Err(DimensionError::new("Sonar is not implemented yet."))
    }

    fn release(&mut self, _desktop: &Profile) -> Result<DimensionState, DimensionError> {
        Err(DimensionError::new("Sonar is not implemented yet."))
    }

    fn current_state(&mut self) -> Result<DimensionState, DimensionError> {
        Err(DimensionError::new("Sonar is not implemented yet."))
    }
}
