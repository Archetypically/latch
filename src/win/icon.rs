//! Latch's mark, drawn from SVG at the exact pixel size needed.
//!
//! The mark is an L (the frame) and a square (the block) that seats in the
//! L's crook. The block is the state: absent when idle, brass and seated when
//! engaged, and in the attention color with its top-right corner notched out
//! when something needs a look. The notch carries attention without color.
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

// The attention reds here are the mark's own (DESIGN.md "Color"): set apart
// from brass in lightness, so a red-green color-blind eye can still tell the
// two blocks apart at 16 px.
const DARK_TASKBAR: Palette = Palette {
    ink: "#ECECEA",
    brass: "#D4AD62",
    attention: "#D93A2B",
};

const LIGHT_TASKBAR: Palette = Palette {
    ink: "#1A1A19",
    brass: "#8C6A2C",
    attention: "#7A1A10",
};

/// The design grid the tray mark is drawn on.
const GRID: f32 = 16.0;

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

    /// The corner radius of the frame and the block.
    fn radius(self) -> f32 {
        (0.75 * self.scale).round().max(1.0)
    }
}

/// The tray mark for `state` as an SVG document `px` pixels square.
fn tray_svg(state: IconState, px: u32, palette: Palette) -> String {
    let mut svg = svg_open(px);
    let block = match state {
        IconState::Idle => None,
        IconState::Engaged => Some(Block::Seated(palette.brass)),
        IconState::Attention => Some(Block::Notched(palette.attention)),
    };
    push_mark(&mut svg, Snap::new(px), block, palette.ink);
    svg.push_str("</svg>");
    svg
}

/// The app icon redrawn for 32 px and below: no squircle, the tile filling
/// the square with a faint rim so it holds on a dark taskbar, and the mark on
/// whole pixels, so it stays sharp where scaling [`APP_ICON_SVG`] down would
/// blur it. The mark is drawn smaller than the tray's so the tile shows
/// around it.
fn small_app_svg(px: u32) -> String {
    let mut svg = svg_open(px);
    #[allow(clippy::cast_precision_loss)] // icon sizes are far below 2^24
    let size = px as f32;
    let r = (size / 4.0).round();
    let _ = write!(
        svg,
        r##"<defs><linearGradient id="t" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#363634"/><stop offset="1" stop-color="#1B1B1A"/></linearGradient></defs><rect width="{px}" height="{px}" rx="{r}" fill="url(#t)"/><rect x="0.5" y="0.5" width="{w}" height="{w}" rx="{ri}" fill="none" stroke="#FFFFFF" stroke-opacity="0.12"/>"##,
        w = size - 1.0,
        ri = r - 0.5,
    );
    // Above 16 px the mark is drawn on a smaller grid inset by whole pixels,
    // so the tile shows around it. At 16 px there is no room for that: the
    // mark keeps its own 2 px margin.
    let inset = if px <= 16 { 0 } else { (px + 4) / 8 };
    let _ = write!(svg, r#"<g transform="translate({inset} {inset})">"#);
    push_mark(
        &mut svg,
        Snap::new(px - 2 * inset),
        Some(Block::Seated(DARK_TASKBAR.brass)),
        DARK_TASKBAR.ink,
    );
    svg.push_str("</g></svg>");
    svg
}

fn svg_open(px: u32) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{px}" height="{px}" viewBox="0 0 {px} {px}">"#
    )
}

/// The block in the crook: plain when engaged, notched for attention.
#[derive(Debug, Clone, Copy)]
enum Block {
    Seated(&'static str),
    Notched(&'static str),
}

/// The attention notch's side, in grid units: 3 of the block's 7, so it is
/// a clean 3 px step at 16 px rather than something rounding could hide.
const NOTCH: f32 = 3.0;

/// Draws the frame and, when there is one, the block in its crook.
fn push_mark(svg: &mut String, s: Snap, block: Option<Block>, ink: &str) {
    // Frame: one path, so the stem and the foot join cleanly. The outer
    // corners are rounded; the inner corner, where the block seats, is not.
    let (left, stem, right) = (s.at(2.0), s.at(6.0), s.at(14.0));
    let (top, foot, bottom) = (s.at(2.0), s.at(10.0), s.at(14.0));
    let r = s.radius();
    let _ = write!(
        svg,
        "<path d=\"M{a} {top}H{b}A{r} {r} 0 0 1 {stem} {c}V{foot}H{d}A{r} {r} 0 0 1 {right} {e}\
         V{f}A{r} {r} 0 0 1 {d} {bottom}H{a}A{r} {r} 0 0 1 {left} {f}V{c}A{r} {r} 0 0 1 {a} {top}Z\" \
         fill=\"{ink}\"/>",
        a = left + r,
        b = stem - r,
        c = top + r,
        d = right - r,
        e = foot + r,
        f = bottom - r,
    );

    // Block: a square seated in the crook, one unit clear of the frame and
    // never closer than a pixel, whatever the rounding.
    let Some(block) = block else { return };
    let (x, y) = (s.at(7.0).max(stem + 1.0), top);
    let side = (right - x).min(foot - 1.0 - y);
    match block {
        Block::Seated(fill) => {
            let _ = write!(
                svg,
                r#"<rect x="{x}" y="{y}" width="{side}" height="{side}" rx="{r}" fill="{fill}"/>"#,
            );
        }
        // The notch's edges are square, so the step stays crisp.
        Block::Notched(fill) => {
            let notch = s.at(NOTCH).max(1.0);
            let _ = write!(
                svg,
                "<path d=\"M{a} {y}H{b}V{c}H{x1}V{d}A{r} {r} 0 0 1 {e} {y1}H{a}A{r} {r} 0 0 1 {x} {d}\
                 V{f}A{r} {r} 0 0 1 {a} {y}Z\" fill=\"{fill}\"/>",
                a = x + r,
                b = x + side - notch,
                c = y + notch,
                d = y + side - r,
                e = x + side - r,
                f = y + r,
                x1 = x + side,
                y1 = y + side,
            );
        }
    }
}

/// Draws `svg` scaled to `size` by `size` and returns straight-alpha RGBA.
/// Falls back to a transparent image if the SVG cannot be drawn, which only
/// a bug in this file could cause.
fn rasterize(svg: &str, size: u32) -> Vec<u8> {
    let blank = || vec![0; (size as usize).pow(2) * 4];
    let tree =
        match usvg::Tree::from_str(svg, &usvg::Options::default(), &usvg::Resolvers::default()) {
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
