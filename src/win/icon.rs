//! Latch's mark, drawn from SVG at the exact pixel size needed.
//! STUB: replaced by the tray worker.

use crate::core::state::IconState;

/// The app icon, used for the window and the website.
pub const APP_ICON_SVG: &str = "";

/// RGBA pixels, `size` by `size`, for the tray in `state`.
/// `light_taskbar` picks dark ink for a light taskbar.
pub fn render(_state: IconState, size: u32, _light_taskbar: bool) -> Vec<u8> {
    vec![0; (size * size * 4) as usize]
}
