//! Motion on gpui (DESIGN.md "Motion"): the pieces every window animates with.
//!
//! gpui 0.3 has one-shot animations and springs, but no hover transitions, no
//! transforms on divs, and a reduced-motion switch that drops a whole
//! animation, fades included. This module fills those gaps:
//!
//! - [`Feel`] eases a control's hover and pressed fills, and sinks the fill by
//!   a pixel under the pointer, where the web would scale the control.
//! - [`Arrive`] brings an element in once: a fade and a few px of travel.
//! - [`Swap`] does the same for content that changes in place, only when it
//!   changes.
//! - [`SwapIcon`] cross-fades one icon into another.
//! - [`ListScroll`] glides an open list under the mouse wheel.
//!
//! With "Animation effects" off, all of them keep the fade and drop the
//! movement. None asks for frames once it has settled.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, BorderStyle, Bounds, Corners, DispatchPhase, Div, Edges, Element, ElementId,
    GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, IntoElement, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Position, ScrollDelta,
    ScrollEvent, ScrollStrategy, SharedString, SpringAnimation, SpringPlayback, SpringState,
    SpringTarget, Style, Styled, TimedTransformation, Transformation, UniformList,
    UniformListScrollHandle, Window, canvas, div, point, prelude::*, px, svg,
};

use super::controls;
use super::theme::{Theme, enter_curve, motion, size, space};

/// A spring heading for `target`: it moves when `moves` says so, and otherwise
/// takes its place at once (a key press, a reload, another page).
pub fn glide<T: SpringTarget>(target: T, moves: bool) -> SpringAnimation<T> {
    SpringAnimation::new(motion::GLIDE)
        .to(target)
        .with_epsilon(0.05)
        .playback(if moves {
            SpringPlayback::Running
        } else {
            SpringPlayback::Completed
        })
}

/// Whether what happened at `at` may still move something. An element that
/// shows again later (a list that scrolls, a page someone comes back to)
/// does not replay it.
pub fn fresh(at: Instant) -> bool {
    at.elapsed() < motion::INTENT
}

// Hover and press ----------------------------------------------------------

/// A control's fill at rest, under the pointer and pressed. The outline, if
/// any, draws with the fill so the two sink together.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub rest: Hsla,
    pub hover: Hsla,
    pub pressed: Hsla,
    pub outline: Hsla,
    pub outline_hover: Hsla,
    pub radius: Pixels,
}

impl Look {
    /// A fill with no outline.
    pub const fn fill(rest: Hsla, hover: Hsla, pressed: Hsla, radius: Pixels) -> Self {
        Self {
            rest,
            hover,
            pressed,
            outline: CLEAR,
            outline_hover: CLEAR,
            radius,
        }
    }

    /// A row of an open list. Arrow keys move the highlight at once: only the
    /// pointer's part of the fill eases.
    pub fn option(highlighted: bool, theme: &Theme) -> Self {
        let (rest, hover) = if highlighted {
            (theme.selected, theme.selected)
        } else {
            (CLEAR, theme.hover)
        };
        Self::fill(rest, hover, theme.pressed, space::RADIUS_CHIP)
    }

    #[must_use]
    pub const fn outline(mut self, rest: Hsla, hover: Hsla) -> Self {
        self.outline = rest;
        self.outline_hover = hover;
        self
    }
}

const CLEAR: Hsla = Hsla {
    h: 0.,
    s: 0.,
    l: 0.,
    a: 0.,
};

/// `from` to `to`, where a clear end only fades the other color.
fn mix(from: Hsla, to: Hsla, t: f32) -> Hsla {
    if from.a == 0. {
        to.opacity(t)
    } else if to.a == 0. {
        from.opacity(1. - t)
    } else {
        gpui::Interpolate::interpolate(from, to, t)
    }
}

/// The fill behind a control that answers the pointer. Make it the control's
/// first child, and give the control a 1 px border (its focus ring): the fill
/// covers the control border to border.
///
/// The pointer coming in shows fast and leaving fades a little slower, both on
/// color alone. Pressing darkens the fill and sinks it 1 px on every side,
/// which on a button comes to Emil's `scale(0.97)`; the label can't shrink with
/// it in gpui. Dragging off a pressed control lifts it again, since letting go
/// there does nothing.
pub fn feel(look: Look) -> Feel {
    Feel {
        look,
        over: 1.,
        tell: None,
    }
}

pub struct Feel {
    look: Look,
    /// How far past the control's inside the fill reaches: its border.
    over: f32,
    tell: Option<Rc<Cell<f32>>>,
}

impl Feel {
    /// Write how far the hover has come, 0 to 1, on every paint, for a part of
    /// the control that paints after the fill.
    #[must_use]
    pub fn tell(mut self, hover: Rc<Cell<f32>>) -> Self {
        self.tell = Some(hover);
        self
    }

    /// For a control with no border to cover.
    #[must_use]
    pub const fn borderless(mut self) -> Self {
        self.over = 0.;
        self
    }
}

struct FeelState {
    /// How far the hover and the press have come, 0 to 1.
    hover: Cell<f32>,
    press: Cell<f32>,
    /// What the last frame saw, so a pointer move asks for a frame only when
    /// it crosses the control's edge.
    hovered: Cell<bool>,
    down: Cell<bool>,
    /// The last frame while something moves.
    at: Cell<Option<Instant>>,
}

impl FeelState {
    /// Under the pointer from the start: already lit, not lighting up.
    fn new(hovered: bool) -> Self {
        Self {
            hover: Cell::new(if hovered { 1. } else { 0. }),
            press: Cell::new(0.),
            hovered: Cell::new(hovered),
            down: Cell::new(false),
            at: Cell::new(None),
        }
    }

    /// Move both values toward where they belong. True while either still
    /// moves.
    fn step(&self, hovered: bool) -> bool {
        let now = Instant::now();
        let elapsed = self.at.get().map_or(Duration::ZERO, |at| now - at);
        let toward = |value: &Cell<f32>, on: bool, enter: Duration, leave: Duration| {
            let (goal, over) = if on { (1., enter) } else { (0., leave) };
            let by = elapsed.as_secs_f32() / over.as_secs_f32();
            let from = value.get();
            let next = if from < goal {
                (from + by).min(goal)
            } else {
                (from - by).max(goal)
            };
            value.set(next);
            (next - goal).abs() > f32::EPSILON
        };
        let hover = toward(&self.hover, hovered, motion::HOVER_IN, motion::HOVER_OUT);
        let press = toward(
            &self.press,
            hovered && self.down.get(),
            motion::PRESS_IN,
            motion::PRESS_OUT,
        );
        let moving = hover || press;
        self.at.set(moving.then_some(now));
        moving
    }
}

/// Hit tests keep the pointer's last place when it leaves the window, so ask
/// the window too. Entering and leaving it draws the window again.
fn hovers(hitbox: &Hitbox, window: &Window, cx: &App) -> bool {
    window.is_window_hovered() && !cx.has_active_drag() && hitbox.is_hovered(window)
}

/// `ease` for colors: slow at both ends, and the same backwards, so a hover
/// that turns around does not jump.
fn ease(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

impl Element for Feel {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some("feel".into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            position: Position::Absolute,
            inset: Edges::all(px(-self.over).into()),
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        _: &mut App,
    ) -> Hitbox {
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(id) = id else { return };
        let state = window.with_element_state(id, |state: Option<Rc<FeelState>>, window| {
            let state =
                state.unwrap_or_else(|| Rc::new(FeelState::new(hovers(hitbox, window, cx))));
            (state.clone(), state)
        });
        let hovered = hovers(hitbox, window, cx);
        state.hovered.set(hovered);
        if state.step(hovered) {
            window.request_animation_frame();
        }

        let (hover, press) = (ease(state.hover.get()), ease(state.press.get()));
        if let Some(tell) = &self.tell {
            tell.set(hover);
        }
        let look = self.look;
        let fill = mix(mix(look.rest, look.hover, hover), look.pressed, press);
        let outline = mix(look.outline, look.outline_hover, hover);
        let bounds = bounds.inset(px(motion::SINK * press));
        let radii = Corners::all(look.radius).clamp_radii_for_quad_size(bounds.size);
        window.paint_quad(gpui::quad(
            bounds,
            radii,
            fill,
            px(if outline.a > 0. { 1. } else { 0. }),
            outline,
            BorderStyle::default(),
        ));

        let view = window.current_view();
        let (moved, over) = (state.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture {
                return;
            }
            // The button came up where no release reached this window.
            let lost = event.pressed_button.is_none() && moved.down.take();
            if lost || hovers(&over, window, cx) != moved.hovered.get() {
                cx.notify(view);
            }
        });
        let (pressed, over) = (state.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture
                && event.button == MouseButton::Left
                && over.is_hovered(window)
            {
                pressed.down.set(true);
                cx.notify(view);
            }
        });
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture
                && event.button == MouseButton::Left
                && state.down.take()
            {
                cx.notify(view);
            }
        });
    }
}

// Arrivals -----------------------------------------------------------------

/// How something arrives: how long it takes, how long it waits first, and
/// where it starts, in px from its place.
#[derive(Debug, Clone, Copy)]
pub struct Arrival {
    pub over: Duration,
    pub after: Duration,
    pub from: (f32, f32),
    /// Its opacity on the first frame.
    pub dim: f32,
}

impl Arrival {
    pub const fn new(over: Duration) -> Self {
        Self {
            over,
            after: Duration::ZERO,
            from: (0., 0.),
            dim: 0.,
        }
    }

    #[must_use]
    pub const fn from(mut self, x: f32, y: f32) -> Self {
        self.from = (x, y);
        self
    }

    #[must_use]
    pub const fn after(mut self, wait: Duration) -> Self {
        self.after = wait;
        self
    }

    /// Something that fills its place, like a page: it starts partly
    /// visible, so its place never flashes empty.
    #[must_use]
    pub const fn dimmed(mut self) -> Self {
        self.dim = motion::DIM;
        self
    }

    /// `element` at `elapsed` into its arrival, and whether it has further to
    /// go.
    fn apply<E: Styled>(self, element: E, elapsed: Duration, cx: &App) -> (E, bool) {
        let t = elapsed.saturating_sub(self.after).as_secs_f32() / self.over.as_secs_f32();
        let eased = enter_curve()(t);
        let element = element.opacity(self.dim + (1. - self.dim) * eased);
        let (x, y) = self.from;
        let element = if cx.reduce_motion() || (x == 0. && y == 0.) {
            element
        } else {
            let away = 1. - eased;
            element.relative().left(px(x * away)).top(px(y * away))
        };
        (element, t < 1.)
    }
}

/// An element that arrives once, when an element with this id first shows.
/// It fades in on Emil's strong ease-out while travelling to its place.
pub struct Arrive<E> {
    id: ElementId,
    arrival: Arrival,
    element: Option<E>,
}

/// Content that changes in place: it arrives again whenever `key` changes, and
/// shows at once the first time.
pub struct Swap<E> {
    id: ElementId,
    key: SharedString,
    /// Only a change the pointer made moves; one from the keyboard shows at
    /// once.
    pointer: bool,
    arrival: Arrival,
    element: Option<E>,
}

pub trait MotionExt: Styled + IntoElement + Sized {
    fn arrive(self, id: impl Into<ElementId>, arrival: Arrival) -> Arrive<Self> {
        Arrive {
            id: id.into(),
            arrival,
            element: Some(self),
        }
    }

    /// Text that changes with `key`: the new words rise 4 px into place.
    fn swap(self, id: impl Into<ElementId>, key: impl Into<SharedString>) -> Swap<Self> {
        Swap {
            id: id.into(),
            key: key.into(),
            pointer: false,
            arrival: Arrival::new(motion::SWAP).from(0., motion::SWAP_RISE),
            element: Some(self),
        }
    }

    /// [`Self::swap`] for a control's own words, which a key press may have
    /// changed.
    fn swap_on_click(self, id: impl Into<ElementId>, key: impl Into<SharedString>) -> Swap<Self> {
        Swap {
            pointer: true,
            ..self.swap(id, key)
        }
    }
}

impl<E: Styled + IntoElement> MotionExt for E {}

/// Each wrapper lays out and paints only its own element, restyled, so layout
/// never sees the wrapper.
macro_rules! wrapper {
    ($name:ident, $element:ident) => {
        impl<$element: Styled + IntoElement + 'static> Element for $name<$element> {
            type RequestLayoutState = AnyElement;
            type PrepaintState = ();

            fn id(&self) -> Option<ElementId> {
                Some(self.id.clone())
            }

            fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
                None
            }

            fn request_layout(
                &mut self,
                id: Option<&GlobalElementId>,
                _: Option<&InspectorElementId>,
                window: &mut Window,
                cx: &mut App,
            ) -> (LayoutId, AnyElement) {
                let mut element = self.restyle(id, window, cx);
                (element.request_layout(window, cx), element)
            }

            fn prepaint(
                &mut self,
                _: Option<&GlobalElementId>,
                _: Option<&InspectorElementId>,
                _: Bounds<Pixels>,
                element: &mut AnyElement,
                window: &mut Window,
                cx: &mut App,
            ) {
                element.prepaint(window, cx);
            }

            fn paint(
                &mut self,
                _: Option<&GlobalElementId>,
                _: Option<&InspectorElementId>,
                _: Bounds<Pixels>,
                element: &mut AnyElement,
                (): &mut (),
                window: &mut Window,
                cx: &mut App,
            ) {
                element.paint(window, cx);
            }
        }
    };
}

wrapper!(Arrive, E);
wrapper!(Swap, E);

impl<E: Styled + IntoElement + 'static> Arrive<E> {
    fn restyle(
        &mut self,
        id: Option<&GlobalElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let Some(element) = self.element.take() else {
            return div().into_any_element();
        };
        let Some(id) = id else {
            return element.into_any_element();
        };
        let now = Instant::now();
        let began = window.with_element_state(id, |began: Option<Instant>, _| {
            let began = began.unwrap_or(now);
            (began, began)
        });
        let (element, moving) = self.arrival.apply(element, now - began, cx);
        if moving {
            window.request_animation_frame();
        }
        element.into_any_element()
    }
}

impl<E: Styled + IntoElement + 'static> Swap<E> {
    fn restyle(
        &mut self,
        id: Option<&GlobalElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let Some(element) = self.element.take() else {
            return div().into_any_element();
        };
        let Some(id) = id else {
            return element.into_any_element();
        };
        let now = Instant::now();
        let key = self.key.clone();
        let still = self.pointer && window.last_input_was_keyboard();
        let changed =
            window.with_element_state(id, |state: Option<(SharedString, Option<Instant>)>, _| {
                let changed = match state {
                    Some((last, at)) if last == key => at,
                    Some(_) if !still => Some(now),
                    _ => None,
                };
                (changed, (key, changed))
            });
        let Some(changed) = changed else {
            return element.into_any_element();
        };
        let (element, moving) = self.arrival.apply(element, now - changed, cx);
        if moving {
            window.request_animation_frame();
        }
        element.into_any_element()
    }
}

/// Says no: a short sideways shake that dies out, for an error already on
/// screen when someone tries the same thing again. With "Animation effects" off
/// the message fades in again instead.
pub fn shake<E: Styled + IntoElement + 'static>(element: E, id: impl Into<ElementId>) -> Shake<E> {
    Shake {
        id: id.into(),
        element: Some(element),
    }
}

pub struct Shake<E> {
    id: ElementId,
    element: Option<E>,
}

wrapper!(Shake, E);

impl<E: Styled + IntoElement + 'static> Shake<E> {
    fn restyle(
        &mut self,
        id: Option<&GlobalElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let Some(element) = self.element.take() else {
            return div().into_any_element();
        };
        let Some(id) = id else {
            return element.into_any_element();
        };
        let now = Instant::now();
        let began = window.with_element_state(id, |began: Option<Instant>, _| {
            let began = began.unwrap_or(now);
            (began, began)
        });
        let t = (now - began).as_secs_f32() / motion::SHAKE.as_secs_f32();
        if t >= 1. {
            return element.into_any_element();
        }
        window.request_animation_frame();
        if cx.reduce_motion() {
            return element.opacity(t).into_any_element();
        }
        // Two swings, each smaller than the last.
        let swing = (t * std::f32::consts::TAU * 2.).sin() * (1. - t);
        element
            .relative()
            .left(px(motion::SHAKE_REACH * swing))
            .into_any_element()
    }
}

// The wheel ----------------------------------------------------------------

/// An open list's scroll position. gpui moves a list by a whole wheel notch at
/// once, about two rows. Here a notch glides, and quick notches add up. A
/// touchpad, which already sends small steps, moves the list directly.
#[derive(Clone, Default)]
pub struct ListScroll {
    handle: UniformListScrollHandle,
    glide: Rc<Cell<Option<Glide>>>,
}

/// Offsets run from 0 at the top down to minus what the list hides.
#[derive(Clone, Copy)]
struct Glide {
    y: SpringState,
    to: f32,
    at: Instant,
}

const fn at_rest(y: f32) -> SpringState {
    SpringState {
        position: y,
        velocity: 0.,
    }
}

impl ListScroll {
    /// Bring `row` into view at once, for keys, typing and a list that opens.
    pub fn show(&self, row: usize, strategy: ScrollStrategy) {
        self.glide.set(None);
        self.handle.scroll_to_item(row, strategy);
    }

    /// `list` at this position, with the wheel over it.
    pub fn scroll(&self, list: UniformList, window: &Window) -> Div {
        self.step(window);
        let scroll = self.clone();
        div()
            .relative()
            .flex()
            .flex_col()
            .child(list.track_scroll(&self.handle))
            // It paints after the list, so it hears the wheel first, and the
            // list never jumps.
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |_, hitbox, window, _| {
                        let (line, view) = (window.line_height(), window.current_view());
                        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window)
                            {
                                scroll.turn(event.delta, line, cx);
                                cx.stop_propagation();
                                cx.notify(view);
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
    }

    /// The wheel turned, or fingers moved on a touchpad.
    fn turn(&self, delta: ScrollDelta, line: Pixels, cx: &App) {
        let by = delta.pixel_delta(line);
        // Shift turns the wheel sideways, which moves these lists too.
        let by = f32::from(if by.y == px(0.) { by.x } else { by.y });
        let mut glide = self.glide.get().unwrap_or_else(|| {
            let y = f32::from(self.handle.0.borrow().base_handle.offset().y);
            Glide {
                y: at_rest(y),
                to: y,
                at: Instant::now(),
            }
        });
        // Free-spinning wheels and older touchpads send fractions of a line.
        let notch = !delta.precise() && by.abs() >= f32::from(line);
        if notch && !cx.reduce_motion() {
            // Turning back starts from here, not from where the last notches
            // were heading.
            let y = glide.y.position;
            let from = if (glide.to - y) * by < 0. {
                y
            } else {
                glide.to
            };
            glide.to = self.within(from + by);
        } else {
            glide.y.position = self.within(glide.y.position + by);
            glide.to = self.within(glide.to + by);
            self.place(px(glide.y.position));
        }
        self.glide.set(Some(glide));
    }

    /// Move the glide on to this frame, and ask for another until it settles.
    fn step(&self, window: &Window) {
        let Some(mut glide) = self.glide.take() else {
            return;
        };
        let now = Instant::now();
        let elapsed = (now - glide.at).as_secs_f32();
        glide.at = now;
        glide.y = motion::WHEEL.step(glide.y, glide.to, elapsed);
        if motion::WHEEL.is_settled(glide.y, glide.to, 0.5) {
            self.place(px(glide.to));
            return;
        }
        // At either end the list stops, whatever speed quick notches gave it.
        let y = self.within(glide.y.position);
        if (y - glide.y.position).abs() > f32::EPSILON {
            glide.y = at_rest(y);
        }
        // Whole device pixels keep the rows' text and fills in step.
        self.place(window.pixel_snap(px(y)));
        self.glide.set(Some(glide));
        window.request_animation_frame();
    }

    /// `y`, or the nearest end of the list.
    fn within(&self, y: f32) -> f32 {
        let hidden = self.handle.0.borrow().base_handle.max_offset().y;
        y.clamp(-f32::from(hidden), 0.)
    }

    fn place(&self, y: Pixels) {
        let handle = &self.handle.0.borrow().base_handle;
        handle.set_offset(point(handle.offset().x, y));
    }
}

// Icons --------------------------------------------------------------------

/// What an action's icon shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    Glyph(&'static str),
    /// A turning ring: Latch or Windows still works on it.
    Busy,
}

/// An icon that changes with what its action does, or did: the new one grows
/// from half size as the old one fades (Jakub's contextual icon swap). gpui
/// cannot scale an element, but it can set the glyph at a smaller size.
pub fn swap_icon(id: impl Into<ElementId>, sign: Sign) -> SwapIcon {
    SwapIcon {
        id: id.into(),
        sign,
    }
}

pub struct SwapIcon {
    id: ElementId,
    sign: Sign,
}

struct SwapIconState {
    sign: Sign,
    before: Option<(Sign, Instant)>,
}

impl SwapIcon {
    fn draw(sign: Sign, scale: f32, ink: Hsla, cx: &App) -> AnyElement {
        match sign {
            Sign::Glyph(glyph) => controls::icon_at(glyph, scale, cx).into_any_element(),
            Sign::Busy => ring(ink),
        }
    }
}

impl Element for SwapIcon {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, AnyElement) {
        let now = Instant::now();
        let sign = self.sign;
        let before = id.and_then(|id| {
            window.with_element_state(id, |state: Option<SwapIconState>, _| {
                let before = match state {
                    Some(state) if state.sign == sign => state.before,
                    Some(state) => Some((state.sign, now)),
                    None => None,
                };
                (before, SwapIconState { sign, before })
            })
        });
        let ink = window.text_style().color;
        let t = before.map_or(1., |(_, at)| {
            ((now - at).as_secs_f32() / motion::ICON.as_secs_f32()).min(1.)
        });
        let eased = enter_curve()(t);
        let grown = if cx.reduce_motion() {
            1.
        } else {
            0.5 + 0.5 * eased
        };
        let layer = |child: AnyElement, opacity: f32| {
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .opacity(opacity)
                .child(child)
        };
        let mut element = div()
            .relative()
            .flex_shrink_0()
            .size(size::ICON_CELL)
            .when_some(before.filter(|_| t < 1.), |d, (old, _)| {
                d.child(layer(Self::draw(old, 1., ink, cx), 1. - eased))
            })
            .child(layer(Self::draw(sign, grown, ink, cx), eased))
            .into_any_element();
        if t < 1. {
            window.request_animation_frame();
        }
        (element.request_layout(window, cx), element)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        element: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        element.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        element: &mut AnyElement,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        element.paint(window, cx);
    }
}

/// A quarter arc over a faint whole circle, like Windows' progress
/// ring. gpui turns it in the scene it already has, without drawing the
/// window again, and holds it still with "Animation effects" off, where the
/// words beside it carry the state.
fn ring(ink: Hsla) -> AnyElement {
    const RING: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 28 28" fill="none" stroke="#000" stroke-width="3"><circle cx="14" cy="14" r="10.5" stroke-opacity="0.25"/><path d="M14 3.5a10.5 10.5 0 0 1 10.5 10.5" stroke-linecap="round"/></svg>"##;
    svg()
        .data(RING)
        .flex_shrink_0()
        .size(size::ICON)
        .text_color(ink)
        .with_timed_transformation(TimedTransformation::rotation(
            motion::TURN,
            Transformation::default(),
        ))
        .into_any_element()
}
