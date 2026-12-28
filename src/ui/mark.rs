//! Latch's mark, drawn on its 16-unit pixel grid: an L (the frame) and a
//! square (the block) that seats in its crook when a game is engaged. The
//! geometry matches the tray icon in `src/win/icon.rs`, which is the source
//! of truth. The throw drops the block into the crook from up and to the
//! right (DESIGN.md: 180 ms in, 150 ms back out, one curve); see
//! [`super::Throw`] for how an interrupted drop turns around.

use std::time::Instant;

use gpui::{Animation, AnimationExt as _, AnyElement, App, ElementId, div, prelude::*, px};

use super::theme::Theme;
use super::{Live, Throw};

/// The block's place in the crook, its side, and how far up and right it
/// starts when it drops in, all in grid units.
const BLOCK_LEFT: f32 = 7.;
const BLOCK_TOP: f32 = 2.;
const BLOCK_SIDE: f32 = 7.;
const DROP: f32 = 2.;
/// The attention notch cut from the block's top-right corner (`src/win/icon.rs`).
const NOTCH: f32 = 3.;
/// Corner radius of the frame and the block, in grid units.
const RADIUS: f32 = 0.75;

/// What the mark shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkState {
    pub engaged: bool,
    pub attention: bool,
}

/// The mark at `size` logical pixels square. `key` keeps the animation
/// state of two marks in one window apart. `opened` is the throw generation
/// when the window opened: the block drops only for a change the window saw
/// happen, so a window opened mid-drop draws where the block is going.
pub fn mark(
    key: &'static str,
    state: MarkState,
    opened: u64,
    size: f32,
    theme: &Theme,
    cx: &App,
) -> AnyElement {
    mark_with(key, state, Live::get(cx).throw, opened, size, theme, cx)
}

/// The mark, moving for `throw` instead of the app's idle/engaged change:
/// setup drops the block in when the install finishes.
pub fn mark_with(
    key: &'static str,
    state: MarkState,
    throw: Throw,
    opened: u64,
    size: f32,
    theme: &Theme,
    cx: &App,
) -> AnyElement {
    let unit = size / 16.;
    let u = |units: f32| px(units * unit);
    let ink = theme.text;

    // Animate only a real idle/engaged change that happened while this
    // window was open, and only while the mark agrees with it. With
    // "Animation effects" off the block is simply where it belongs.
    // Attention shows the block in place, notched, in the mark's red.
    let animating = !state.attention
        && throw.generation != opened
        && throw.engaged == state.engaged
        && !cx.reduce_motion()
        && throw.moving(Instant::now());
    let bar = |left: f32, top: f32, width: f32, height: f32| {
        div()
            .absolute()
            .left(u(left))
            .top(u(top))
            .w(u(width))
            .h(u(height))
            .rounded_tr(u(RADIUS))
            .rounded_br(u(RADIUS))
            .bg(ink)
    };
    let block = if state.attention {
        // Notched: two overlapping bars leave the top-right corner open,
        // with square edges at the step. The notch carries attention
        // without relying on the red.
        let fill = theme.mark_attention;
        div()
            .absolute()
            .size(u(BLOCK_SIDE))
            .child(
                div()
                    .absolute()
                    .w(u(BLOCK_SIDE - NOTCH))
                    .h(u(BLOCK_SIDE))
                    .rounded_tl(u(RADIUS))
                    .rounded_bl(u(RADIUS))
                    .bg(fill),
            )
            .child(
                div()
                    .absolute()
                    .top(u(NOTCH))
                    .w(u(BLOCK_SIDE))
                    .h(u(BLOCK_SIDE - NOTCH))
                    .rounded_bl(u(RADIUS))
                    .rounded_br(u(RADIUS))
                    .bg(fill),
            )
    } else {
        div()
            .absolute()
            .size(u(BLOCK_SIDE))
            .rounded(u(RADIUS))
            .bg(theme.brass)
    };
    // `at` runs from 0 (lifted out, unseen) to 1 (seated).
    let place = move |block: gpui::Div, at: f32| {
        let lift = DROP * (1. - at);
        block
            .left(px((BLOCK_LEFT + lift) * unit))
            .top(px((BLOCK_TOP - lift) * unit))
            .opacity(at)
    };
    let block: Option<AnyElement> = if animating {
        // The block's place comes from the clock of the change itself, not
        // from when this element first drew: both windows agree, and a
        // change that interrupts a drop carries on from the block's spot.
        // Frames keep coming while `throw.moving()`: gpui's own clock for
        // this id starts at the first draw, which is never before the
        // throw's `at`, and runs the same duration, so it ends no earlier.
        Some(
            block
                .with_animation(
                    ElementId::NamedInteger(key.into(), throw.generation),
                    Animation::new(throw.duration()),
                    move |block, _| place(block, throw.position(Instant::now())),
                )
                .into_any_element(),
        )
    } else if state.engaged || state.attention {
        Some(place(block, 1.).into_any_element())
    } else {
        None
    };

    div()
        .relative()
        .flex_shrink_0()
        .size(px(size))
        // Frame: the foot starts where the stem ends, so the L reads as one
        // shape, also half faded in. Its inner corner stays square.
        .child(
            bar(2., 2., 4., 12.)
                .rounded_tl(u(RADIUS))
                .rounded_bl(u(RADIUS))
                .rounded_br(px(0.)),
        )
        .child(bar(6., 10., 8., 4.))
        .children(block)
        .into_any_element()
}
