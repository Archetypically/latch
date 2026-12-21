//! Latch's mark, drawn on its 16-unit pixel grid: a keeper open to the
//! left and a bolt whose position is the state. The geometry matches the
//! tray icon in `src/win/icon.rs`, which is the source of truth. The throw
//! animates the bolt into the keeper (DESIGN.md: 180 ms in, 150 ms back, one
//! curve); see [`super::Throw`] for how an interrupted slide turns around.

use std::time::Instant;

use gpui::{Animation, AnimationExt as _, AnyElement, App, ElementId, Hsla, div, prelude::*, px};

use super::theme::Theme;
use super::{Live, Throw};

/// Bolt left edge, in grid units, when idle and when engaged.
const BOLT_IDLE: f32 = 1.;
const BOLT_ENGAGED: f32 = 5.;
/// Corner radius of the bolt and the attention notch, in grid units.
const RADIUS: f32 = 0.75;

/// What the mark shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkState {
    pub engaged: bool,
    pub attention: bool,
}

/// The mark at `size` logical pixels square. `key` keeps the animation
/// state of two marks in one window apart. `opened` is the throw generation
/// when the window opened: the bolt slides only for a change the window saw
/// happen, so a window opened mid-slide draws where the bolt is going.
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

/// The mark, sliding for `throw` instead of the app's idle/engaged change:
/// setup throws the bolt when the install finishes.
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
    let keeper = theme.text;
    let (idle_bolt, engaged_bolt) = (theme.text_secondary, theme.brass);

    // Animate only a real idle/engaged change that happened while this
    // window was open, and only while the mark agrees with it. With
    // "Animation effects" off the bolt is simply where it belongs.
    let animating = throw.generation != opened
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
            .bg(keeper)
    };
    let bolt = div()
        .absolute()
        .top(u(6.))
        .w(u(7.))
        .h(u(4.))
        .rounded(u(RADIUS));
    let place = move |bolt: gpui::Div, at: f32| {
        bolt.left(px((BOLT_IDLE + (BOLT_ENGAGED - BOLT_IDLE) * at) * unit))
            .bg(mix(idle_bolt, engaged_bolt, at))
    };
    let bolt: AnyElement = if animating {
        // The bolt's place comes from the clock of the change itself, not
        // from when this element first drew: both windows agree, and a
        // change that interrupts a slide carries on from the bolt's spot.
        // Frames keep coming while `throw.moving()`: gpui's own clock for
        // this id starts at the first draw, which is never before the
        // throw's `at`, and runs the same duration, so it ends no earlier.
        bolt.with_animation(
            ElementId::NamedInteger(key.into(), throw.generation),
            Animation::new(throw.duration()),
            move |bolt, _| place(bolt, throw.position(Instant::now())),
        )
        .into_any_element()
    } else {
        place(bolt, if state.engaged { 1. } else { 0. }).into_any_element()
    };

    div()
        .relative()
        .flex_shrink_0()
        .size(px(size))
        // Keeper: back plate and two arms, open toward the bolt.
        .child(bar(13., 3., 2., 10.))
        .child(bar(10., 3., 5., 2.))
        .child(bar(10., 11., 5., 2.))
        .child(bolt)
        .when(state.attention, |d| {
            d.child(
                div()
                    .absolute()
                    .left(u(1.))
                    .top(u(11.))
                    .size(u(4.))
                    .rounded(u(RADIUS))
                    .bg(theme.attention),
            )
        })
        .into_any_element()
}

/// Linear blend of two colors in HSLA (both are near-neutral, so hue
/// interpolation does not matter).
fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let t = t.clamp(0., 1.);
    let lerp = |x: f32, y: f32| x + (y - x) * t;
    Hsla {
        h: if a.s < 0.01 { b.h } else { a.h },
        s: lerp(a.s, b.s),
        l: lerp(a.l, b.l),
        a: lerp(a.a, b.a),
    }
}
