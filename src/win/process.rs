//! Stop and launch processes for the compatibility restart.
//! STUB: replaced by the system worker.

use std::path::Path;

use crate::core::runtime::ProcessControl;

#[derive(Debug, Default)]
pub struct WinProcessControl;

impl ProcessControl for WinProcessControl {
    fn kill(&mut self, _pid: u32) -> Result<(), String> {
        Err("not implemented".to_owned())
    }

    fn launch(&mut self, _path: &Path) -> Result<(), String> {
        Err("not implemented".to_owned())
    }
}
