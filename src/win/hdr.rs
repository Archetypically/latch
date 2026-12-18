//! Windows HDR through `DisplayConfigSetDeviceInfo`. See SPEC.md, HDR implementation.
//! STUB: replaced by the HDR worker.

use crate::core::dimension::{Dimension, DimensionError, DimensionKind, DimensionState, Profile};

/// A display as the settings window lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayInfo {
    /// Monitor friendly name, the value `monitor = "..."` matches.
    pub name: String,
    pub hdr_supported: bool,
    pub hdr_enabled: bool,
}

/// Every active display.
pub fn list_displays() -> Result<Vec<DisplayInfo>, DimensionError> {
    Err(DimensionError::new("HDR is not implemented yet."))
}

/// The HDR dimension.
#[derive(Debug, Default)]
pub struct Hdr;

impl Hdr {
    pub fn new() -> Self {
        Self
    }
}

impl Dimension for Hdr {
    fn kind(&self) -> DimensionKind {
        DimensionKind::Hdr
    }

    fn engage(&mut self, _profile: &Profile) -> Result<DimensionState, DimensionError> {
        Err(DimensionError::new("HDR is not implemented yet."))
    }

    fn release(&mut self, _desktop: &Profile) -> Result<DimensionState, DimensionError> {
        Err(DimensionError::new("HDR is not implemented yet."))
    }

    fn current_state(&mut self) -> Result<DimensionState, DimensionError> {
        Err(DimensionError::new("HDR is not implemented yet."))
    }
}
