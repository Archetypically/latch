//! Latch's mark, drawn from SVG at the exact pixel size needed.
//!
//! The mark is a keeper (a bracket open to the left) and a bolt (a short
//! rounded bar). The bolt's position is the state: back and clear of
//! the keeper when idle, thrown into it when engaged. Attention adds a dot in
//! the bottom-left corner and leaves the bolt where it is.
//!
//! The tray variants are laid out on a 16-unit grid and every edge is snapped
//! to a whole pixel at the size being drawn, so the mark stays crisp at 16,
//! 20, 24 and 32 px instead of being scaled from one master.

use std::fmt::Write as _;

use resvg::{tiny_skia, usvg};

use crate::core::state::IconState;

/// The app icon: the engaged mark on a graphite squircle. Used for the
/// window, the `.ico` and the website. Also saved as `assets/latch.svg`.
pub const APP_ICON_SVG: &str = include_str!("../../assets/latch.svg");

/// Colors for one taskbar theme, from `docs/DESIGN.md`.
#[derive(Debug, Clone, Copy)]
struct Palette {
    ink: &'static str,
    brass: &'static str,
    attention: &'static str,
}

const DARK_TASKBAR: Palette = Palette {
    ink: "#ECECEA",
    brass: "#D4AD62",
    attention: "#F07060",
};

const LIGHT_TASKBAR: Palette = Palette {
    ink: "#1A1A19",
    brass: "#8C6A2C",
    attention: "#C2410C",
};

/// The design grid the tray mark is drawn on.
const GRID: f32 = 16.0;
/// How far the bolt travels when thrown, in grid units.
const THROW: f32 = 4.0;

/// RGBA pixels, `size` by `size`, straight alpha, for the tray in `state`.
/// `light_taskbar` picks dark ink for a light taskbar.
pub fn render(state: IconState, size: u32, light_taskbar: bool) -> Vec<u8> {
    let palette = if light_taskbar {
        LIGHT_TASKBAR
    } else {
        DARK_TASKBAR
    };
    rasterize(&tray_svg(state, size, palette), size)
}

/// RGBA pixels, `size` by `size`, straight alpha, of the full-color app icon.
pub fn render_app_icon(size: u32) -> Vec<u8> {
    if size <= 32 {
        rasterize(&small_app_svg(size), size)
    } else {
        rasterize(APP_ICON_SVG, size)
    }
}

/// The dark-taskbar tray variant on the 16 px grid, as saved in
/// `assets/tray-*.svg` for the website.
pub fn tray_svg_for_assets(state: IconState) -> String {
    tray_svg(state, 16, DARK_TASKBAR)
}

/// Snaps grid units to whole pixels at a given size.
#[derive(Debug, Clone, Copy)]
struct Snap {
    /// Pixels per grid unit.
    scale: f32,
}

impl Snap {
    fn new(px: u32) -> Self {
        #[allow(clippy::cast_precision_loss)] // icon sizes are far below 2^24
        let px = px as f32;
        Self { scale: px / GRID }
    }

    /// A position on the grid, rounded to a pixel edge.
    fn at(self, units: f32) -> f32 {
        (units * self.scale).round()
    }

    /// The corner radius of the bolt and the attention notch.
    fn radius(self) -> f32 {
        (0.75 * self.scale).round().max(1.0)
    }

    /// A length that never collapses below one pixel.
    fn len(self, units: f32) -> f32 {
        (units * self.scale).round().max(1.0)
    }
}

/// The tray mark for `state` as an SVG document `px` pixels square.
fn tray_svg(state: IconState, px: u32, palette: Palette) -> String {
    let s = Snap::new(px);
    let mut svg = svg_open(px);
    let engaged = state == IconState::Engaged;
    push_mark(&mut svg, s, 0.0, engaged, palette);
    if state == IconState::Attention {
        let (left, top, side) = (s.at(1.0), s.at(11.0), s.len(4.0));
        let _ = write!(
            svg,
            r#"<rect x="{left}" y="{top}" width="{side}" height="{side}" rx="{r}" fill="{c}"/>"#,
            r = s.radius(),
            c = palette.attention,
        );
    }
    svg.push_str("</svg>");
    svg
}

/// The app icon redrawn for 32 px and below: no rim, the tile filling the
/// square, and the mark centered on whole pixels, so it stays sharp where
/// scaling [`APP_ICON_SVG`] down would blur it.
fn small_app_svg(px: u32) -> String {
    let s = Snap::new(px);
    let mut svg = svg_open(px);
    let _ = write!(
        svg,
        r##"<defs><linearGradient id="t" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#2A2A29"/><stop offset="1" stop-color="#161616"/></linearGradient></defs><rect width="{px}" height="{px}" rx="{r}" fill="url(#t)"/>"##,
        r = s.at(4.0),
    );
    // The engaged mark spans grid columns 5 to 15; shift it to center.
    push_mark(&mut svg, s, -2.0, true, DARK_TASKBAR);
    svg.push_str("</svg>");
    svg
}

fn svg_open(px: u32) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{px}" height="{px}" viewBox="0 0 {px} {px}">"#
    )
}

/// Draws the keeper and the bolt, shifted `dx` grid units to the right.
fn push_mark(svg: &mut String, s: Snap, dx: f32, engaged: bool, palette: Palette) {
    // Keeper: one closed path so the corners join cleanly.
    let (kl, kr, kt, kb) = (s.at(10.0 + dx), s.at(15.0 + dx), s.at(3.0), s.at(13.0));
    let arm = s.len(2.0);
    let _ = write!(
        svg,
        r#"<path d="M{kl} {kt}H{kr}V{kb}H{kl}V{inner_b}H{back}V{inner_t}H{kl}Z" fill="{ink}"/>"#,
        inner_b = kb - arm,
        inner_t = kt + arm,
        back = kr - s.len(2.0),
        ink = palette.ink,
    );

    // Bolt: a rounded bar, brass once thrown.
    let x = dx + if engaged { THROW } else { 0.0 };
    let fill = if engaged { palette.brass } else { palette.ink };
    let (left, right, top, bottom) = (s.at(1.0 + x), s.at(8.0 + x), s.at(6.0), s.at(10.0));
    let _ = write!(
        svg,
        r#"<rect x="{left}" y="{top}" width="{w}" height="{h}" rx="{r}" fill="{fill}"/>"#,
        w = right - left,
        h = bottom - top,
        r = s.radius(),
    );
}

/// Draws `svg` scaled to `size` by `size` and returns straight-alpha RGBA.
/// Falls back to a transparent image if the SVG cannot be drawn, which only
/// a bug in this file could cause.
fn rasterize(svg: &str, size: u32) -> Vec<u8> {
    let blank = || vec![0; (size as usize).pow(2) * 4];
    let tree = match usvg::Tree::from_str(svg, &usvg::Options::default()) {
        Ok(tree) => tree,
        Err(e) => {
            log::warn!("icon SVG did not parse: {e}");
            return blank();
        }
    };
    let Some(mut pixmap) = tiny_skia::Pixmap::new(size, size) else {
        return blank();
    };
    #[allow(clippy::cast_precision_loss)] // icon sizes are far below 2^24
    let target = size as f32;
    let view = tree.size();
    let transform = tiny_skia::Transform::from_scale(target / view.width(), target / view.height());
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect()
}
