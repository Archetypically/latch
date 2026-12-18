//! Latch's mark, drawn on its 16-unit pixel grid: a keeper open to the
//! left and a bolt whose position is the state. The geometry matches the
//! tray icon in `src/win/icon.rs`, which is the source of truth. The throw animates the bolt
//! into the keeper (DESIGN.md: 180 ms in, 220 ms back, one curve).

use gpui::{Animation, AnimationExt as _, AnyElement, App, ElementId, Hsla, div, prelude::*, px};

use super::Live;
use super::theme::{Theme, motion, standard_curve};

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
/// state of two marks in one window apart.
pub fn mark(key: &'static str, state: MarkState, size: f32, theme: &Theme, cx: &App) -> AnyElement {
    let unit = size / 16.;
    let u = |units: f32| px(units * unit);
    let keeper = theme.text;
    let idle_bolt = theme.text_secondary;
    let engaged_bolt = theme.brass;

    let throw = Live::get(cx).throw;
    let duration = if throw.engaged {
        motion::THROW
    } else {
        motion::RELEASE
    };
    // Animate only the change that just happened, and only for the mark that
    // shows it; a window opened later draws the settled state.
    let animating =
        throw.engaged == state.engaged && throw.at.is_some_and(|at| at.elapsed() < duration);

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
    let bolt: AnyElement = if animating {
        let (from, to, ink_from, ink_to) = if state.engaged {
            (BOLT_IDLE, BOLT_ENGAGED, idle_bolt, engaged_bolt)
        } else {
            (BOLT_ENGAGED, BOLT_IDLE, engaged_bolt, idle_bolt)
        };
        bolt.with_animation(
            ElementId::NamedInteger(key.into(), throw.generation),
            Animation::new(duration).with_easing(standard_curve()),
            move |bolt, t| {
                bolt.left(px((from + (to - from) * t) * unit))
                    .bg(mix(ink_from, ink_to, t))
            },
        )
        .into_any_element()
    } else if state.engaged {
        bolt.left(u(BOLT_ENGAGED))
            .bg(engaged_bolt)
            .into_any_element()
    } else {
        bolt.left(u(BOLT_IDLE)).bg(idle_bolt).into_any_element()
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
