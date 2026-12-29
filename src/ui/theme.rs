//! Design tokens from `docs/DESIGN.md`, for light and dark.
//!
//! Every color and size the windows use comes from here. A view builds a
//! [`Theme`] from `window.appearance()` at the top of `render`, so a system
//! theme change re-renders in the new palette.

use gpui::{App, Global, Hsla, Pixels, SharedString, WindowAppearance, hsla, px, rgb};

/// The palette for one appearance.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    /// Mica sits behind the window, so the root paints nothing.
    pub mica: bool,
    pub background: Hsla,
    /// Raised surfaces that need an opaque fill: dropdown lists.
    pub surface: Hsla,
    pub text: Hsla,
    pub text_secondary: Hsla,
    /// Disabled labels: secondary text at reduced opacity.
    pub text_disabled: Hsla,
    pub hairline: Hsla,
    /// Input and control outlines, one step stronger than the hairline.
    /// About 1.6:1 against the pane, short of the 3:1 WCAG asks of a field's
    /// edge; the label beside each field carries it (see the ledger).
    pub control_border: Hsla,
    pub hover: Hsla,
    pub selected: Hsla,
    /// Pressed controls: one step past selected.
    pub pressed: Hsla,
    pub brass: Hsla,
    pub brass_fill: Hsla,
    pub attention: Hsla,
    /// The mark's block when something needs a look. Darker than `attention` on
    /// dark and lighter than ink on light, so it differs from brass in
    /// lightness, not only in hue (DESIGN.md "Color").
    pub mark_attention: Hsla,
    /// The 1 px focus ring: secondary text, like smolcast.
    pub focus: Hsla,
    /// Text selection in fields.
    pub selection: Hsla,
    pub shadow: Hsla,
    /// The Windows close button's hover fill.
    pub close_hover: Hsla,
}

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

fn white(alpha: f32) -> Hsla {
    hsla(0., 0., 1., alpha)
}

fn black(alpha: f32) -> Hsla {
    hsla(0., 0., 0., alpha)
}

impl Theme {
    pub fn new(appearance: WindowAppearance, mica: bool) -> Self {
        match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::dark(mica),
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::light(mica),
        }
    }

    fn dark(mica: bool) -> Self {
        let brass = hex(0x00D4_AD62);
        let surface = hex(0x001F_1F1E);
        let text_secondary = hex(0x009A_9A96);
        Self {
            dark: true,
            mica,
            background: hex(0x0016_1616),
            surface,
            text: hex(0x00EC_ECEA),
            text_secondary,
            text_disabled: text_secondary.opacity(0.55),
            hairline: white(0.09),
            control_border: white(0.16),
            hover: white(0.05),
            selected: white(0.08),
            pressed: white(0.11),
            brass,
            brass_fill: brass.opacity(0.16),
            attention: hex(0x00F0_7060),
            mark_attention: hex(0x00D9_3A2B),
            focus: text_secondary,
            selection: white(0.18),
            shadow: black(0.40),
            close_hover: hex(0x00C4_2B1C),
        }
    }

    fn light(mica: bool) -> Self {
        let brass = hex(0x008C_6A2C);
        let surface = hex(0x00FF_FFFF);
        let text_secondary = hex(0x0062_625E);
        Self {
            dark: false,
            mica,
            background: hex(0x00F7_F7F5),
            surface,
            text: hex(0x001A_1A19),
            text_secondary,
            text_disabled: text_secondary.opacity(0.55),
            hairline: black(0.09),
            control_border: black(0.16),
            hover: black(0.04),
            selected: black(0.06),
            pressed: black(0.09),
            brass,
            brass_fill: brass.opacity(0.14),
            attention: hex(0x00C2_410C),
            mark_attention: hex(0x007A_1A10),
            focus: text_secondary,
            selection: black(0.14),
            shadow: black(0.14),
            close_hover: hex(0x00C4_2B1C),
        }
    }

    /// What the window root paints: nothing over Mica.
    pub fn root_fill(&self) -> Hsla {
        if self.mica {
            gpui::transparent_black()
        } else {
            self.background
        }
    }
}

/// Type sizes (DESIGN.md: title 20, section 14 semibold, body 14, secondary 12).
pub mod size {
    use gpui::{Pixels, px};

    pub const TITLE: Pixels = px(20.);
    pub const BODY: Pixels = px(14.);
    pub const SECONDARY: Pixels = px(12.);
    /// The window buttons' glyphs, at Windows' own size.
    pub const GLYPH: Pixels = px(10.);
    /// Beside secondary text, and the dropdown's chevron.
    pub const SMALL_ICON: Pixels = SECONDARY;
    /// Beside body text: the same em as the text, so a full-height icon
    /// draws 1.4 times as tall as the capitals.
    pub const ICON: Pixels = BODY;
    /// The plus fills 13/16 of its em where other icons fill 14 to 16, so
    /// it gets a larger em to look the same size.
    pub const ICON_PLUS: Pixels = px(16.);
    /// The square that centers every icon, so labels line up in a column.
    pub const ICON_CELL: Pixels = px(16.);
}

/// Space and shape on the 4 px grid.
pub mod space {
    use gpui::{Pixels, px};

    pub const WINDOW_PAD: Pixels = px(24.);
    pub const SECTION_GAP: Pixels = px(24.);
    pub const ROW: Pixels = px(40.);
    pub const CONTROL: Pixels = px(32.);
    /// Between a field and its open list.
    pub const LIST_GAP: Pixels = px(4.);
    /// Around an open list's rows.
    pub const LIST_PAD: Pixels = px(4.);
    /// What the wheel counts as a line in an open list. Windows sends three
    /// lines a notch unless its settings say otherwise.
    pub const WHEEL_LINE: Pixels = px(20.);
    pub const RADIUS_CONTROL: Pixels = px(6.);
    pub const RADIUS_CHIP: Pixels = px(4.);
}

/// Motion (DESIGN.md "Motion", read with Emil Kowalski's and Jakub Krehel's
/// rules): every duration, distance and spring the windows use.
///
/// Build with `LATCH_SLOW=1` in the environment to run all of it at a tenth of
/// its speed and look for flaws (Jakub: slow it down before calling it done).
pub mod motion {
    use std::f32::consts::TAU;
    use std::time::Duration;

    use gpui::SpringConfig;

    const SLOW: u64 = if option_env!("LATCH_SLOW").is_some() {
        10
    } else {
        1
    };

    pub const fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms * SLOW)
    }

    /// A critically damped spring (Apple's damping 1.0: no bounce, since no
    /// click applies a force worth overshooting) with this response, in
    /// seconds. It turns around from its current place, at its current speed.
    const fn spring(response: f32) -> SpringConfig {
        #[allow(clippy::cast_precision_loss)] // 1 or 10
        let frequency = TAU / (response * SLOW as f32);
        SpringConfig::new(frequency * frequency, 2. * frequency, 1.)
    }

    /// The block dropping into the L's crook.
    pub const THROW: Duration = ms(230);
    /// The block lifting back out: faster than the throw, as an exit.
    pub const RELEASE: Duration = ms(190);

    /// The pointer over a control: quick in, a little slower out, so a sweep
    /// down a list leaves a short trail instead of a flicker.
    pub const HOVER_IN: Duration = ms(100);
    pub const HOVER_OUT: Duration = ms(180);
    /// A press answers within a few frames and lets go more slowly.
    pub const PRESS_IN: Duration = ms(60);
    pub const PRESS_OUT: Duration = ms(190);
    /// How far a pressed control's fill sinks on every side, in logical px.
    pub const SINK: f32 = 1.;

    /// A dropdown out of its trigger, the drop overlay, an error message.
    pub const MICRO: Duration = ms(150);
    /// How far a dropdown travels down from its trigger as it arrives.
    pub const MENU_DROP: f32 = 4.;
    /// The flyout rising out of the taskbar: a small popover, so 125 to
    /// 200 ms (Emil), and a touch longer than a dropdown because the whole
    /// window moves.
    pub const ENTER: Duration = ms(200);
    /// How far the flyout's window travels, in logical px: the gap it keeps
    /// from the taskbar, so it starts touching it.
    pub const ENTER_RISE: f32 = 12.;
    /// The opacity of a page and the flyout's content on their first frame.
    pub const DIM: f32 = 0.4;
    /// A settings page chosen with the pointer.
    pub const PAGE: Duration = ms(200);
    /// How far a page travels, from the side of the rail it sits on.
    pub const PAGE_TRAVEL: f32 = 8.;
    /// A row new in the rail.
    pub const ROW: Duration = ms(250);
    pub const ROW_TRAVEL: f32 = 6.;
    /// Words that change in place, and how far the new ones rise.
    pub const SWAP: Duration = ms(190);
    pub const SWAP_RISE: f32 = 4.;
    /// One icon turning into another.
    pub const ICON: Duration = ms(250);
    /// How long the check stays on an action that has finished.
    pub const DONE: Duration = ms(1200);
    /// The engaged chip and dot appear as the block lands, not before it.
    pub const WITH_THROW: Duration = ms(75);
    /// One turn of the busy ring. Fast: a quick spinner makes the same wait
    /// feel shorter (Emil).
    pub const TURN: Duration = ms(1000);
    /// An error repeated: how long it shakes and how far it reaches.
    pub const SHAKE: Duration = ms(350);
    pub const SHAKE_REACH: f32 = 4.;

    /// A click on a switch counts as the cause of its next change for this
    /// long; a change with no click behind it (a config reload, another
    /// game's page) snaps instead of sliding.
    pub const INTENT: Duration = ms(1000);
    /// The switch knob and the segmented fill: it reads as about 190 ms.
    pub const SWITCH: SpringConfig = spring(0.19);
    /// Settled once within half a percent of the travel (under 0.1 px).
    pub const SWITCH_EPSILON: f32 = 0.005;
    /// The rail: its selection travelling to a page, and its rows making
    /// room. Longer distances than a switch, so a longer response.
    pub const GLIDE: SpringConfig = spring(0.28);
    /// An open list under the mouse wheel. Two thirds of a notch pass in the
    /// first 90 ms, so the list answers at once and still glides to a stop.
    pub const WHEEL: SpringConfig = spring(0.25);
}

/// `cubic-bezier(x1, y1, x2, y2)` as an easing function of normalized time.
pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32) -> impl Fn(f32) -> f32 {
    move |t: f32| {
        let t = t.clamp(0., 1.);
        // Solve x(s) = t for s with Newton's method, then return y(s).
        let curve = |a: f32, b: f32, s: f32| {
            let inv = 1. - s;
            3. * inv * inv * s * a + 3. * inv * s * s * b + s * s * s
        };
        let slope = |a: f32, b: f32, s: f32| {
            let inv = 1. - s;
            3. * inv * inv * a + 6. * inv * s * (b - a) + 3. * s * s * (1. - b)
        };
        let mut s = t;
        for _ in 0..8 {
            let dx = slope(x1, x2, s);
            if dx.abs() < 1e-5 {
                break;
            }
            s = (s - (curve(x1, x2, s) - t) / dx).clamp(0., 1.);
        }
        curve(y1, y2, s)
    }
}

/// The DESIGN.md curve, `cubic-bezier(0.2, 0, 0, 1)`: slow out of rest and
/// slow into it, for the block, which moves on screen from one place to
/// another (Emil: ease-in-out for movement).
pub fn standard_curve() -> impl Fn(f32) -> f32 {
    cubic_bezier(0.2, 0., 0., 1.)
}

/// Emil's strong ease-out, `cubic-bezier(0.23, 1, 0.32, 1)`, for anything
/// arriving: it moves at once, so the panel answers the click.
pub fn enter_curve() -> impl Fn(f32) -> f32 {
    cubic_bezier(0.23, 1., 0.32, 1.)
}

/// The font families this machine has. `init` resolves them once.
#[derive(Debug, Clone)]
pub struct Fonts {
    pub ui: SharedString,
    pub mono: SharedString,
    /// Segoe Fluent Icons on Windows 11, Segoe MDL2 Assets on 10.
    pub icons: SharedString,
}

impl Global for Fonts {}

impl Fonts {
    /// Pick the first installed family of each stack in DESIGN.md.
    pub fn resolve(cx: &App) -> Self {
        let installed = cx.text_system().all_font_names();
        let pick = |stack: &[&'static str]| -> SharedString {
            stack
                .iter()
                .find(|family| installed.iter().any(|name| name == *family))
                .or_else(|| stack.last())
                .map_or_else(|| SharedString::new_static("Segoe UI"), |f| (*f).into())
        };
        Self {
            ui: pick(&["Segoe UI Variable", "Segoe UI Variable Text", "Segoe UI"]),
            mono: pick(&["Cascadia Mono", "Consolas"]),
            icons: pick(&glyph::FAMILIES),
        }
    }

    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }
}

/// Icon code points, shared with the native tray menu.
pub use crate::win::glyph;

/// Width of the settings rail.
pub const RAIL_WIDTH: Pixels = px(232.);
/// The flyout's logical width.
pub const FLYOUT_WIDTH: Pixels = px(320.);
/// Height of the title bar the app draws.
pub const TITLEBAR: Pixels = px(32.);
