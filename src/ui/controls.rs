//! Small controls shared by the settings window and the flyout: buttons, a
//! switch, a segmented control, a dropdown, and the label-and-control row.
//!
//! Every control has hover, pressed, keyboard focus and disabled states.
//! Focus is a 1 px ring in secondary text (DESIGN.md), drawn on a border
//! that is transparent until the control has keyboard focus.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    AnimationExt as _, AnimationPhase, AnyElement, App, Bounds, DispatchPhase, Div, ElementId,
    FocusHandle, FontWeight, Global, Hsla, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels,
    SharedString, SpringAnimation, SpringPlayback, Stateful, Window, div, prelude::*, px,
};

use super::motion::{Look, MotionExt as _, Sign, feel, swap_icon};
use super::theme::{Fonts, Theme, glyph, motion, size, space};

/// A click handler that several elements share.
pub type OnSelect = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Button weight. One `Primary` per view at most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Quiet,
    Primary,
    Danger,
}

/// The icon beside a menu item's, an action's or a button's label. It takes
/// the ink of the text around it, so tones and disabled states carry over.
/// Give the label a 20 px line: Segoe's capitals center 1 px below the
/// middle of their line, and the icon sits down to match.
pub fn icon(glyph: &'static str, cx: &App) -> Div {
    icon_at(glyph, 1., cx)
}

/// [`icon`] on its way in, at `scale` of its size in the same cell. Whole
/// pixels, so a growing icon rasterizes at a handful of sizes and no more.
pub(super) fn icon_at(glyph: &'static str, scale: f32, cx: &App) -> Div {
    let size = if glyph == glyph::ADD {
        size::ICON_PLUS
    } else {
        size::ICON
    };
    let size = px((f32::from(size) * scale).round());
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .relative()
        .top(px(1.))
        .size(size::ICON_CELL)
        .font_family(Fonts::global(cx).icons.clone())
        .font_weight(FontWeight::NORMAL)
        .text_size(size)
        .line_height(size::ICON_CELL)
        .child(glyph)
}

/// A button 32 px tall with only a label, for Cancel and Close. Add
/// `.on_click` to it; a disabled button takes no clicks and no focus.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    tone: Tone,
    disabled: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let label = label.into();
    button_frame(id.into(), label.clone(), tone, disabled, theme)
        .px(px(12.))
        .child(label)
}

/// [`button`] with an icon before the label.
pub fn icon_button(
    id: impl Into<ElementId>,
    glyph: &'static str,
    label: impl Into<SharedString>,
    tone: Tone,
    disabled: bool,
    theme: &Theme,
    cx: &App,
) -> Stateful<Div> {
    with_icon(id, icon(glyph, cx), label, tone, disabled, theme)
}

/// [`icon_button`] whose work takes a moment: while `busy`, a turning ring
/// takes the icon's place and the button takes no clicks.
pub fn busy_button(
    id: impl Into<ElementId>,
    glyph: &'static str,
    label: impl Into<SharedString>,
    tone: Tone,
    busy: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let sign = if busy { Sign::Busy } else { Sign::Glyph(glyph) };
    with_icon(id, swap_icon("icon", sign), label, tone, busy, theme)
}

fn with_icon(
    id: impl Into<ElementId>,
    icon: impl IntoElement,
    label: impl Into<SharedString>,
    tone: Tone,
    disabled: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let label = label.into();
    button_frame(id.into(), label.clone(), tone, disabled, theme)
        .gap(px(6.))
        // 2 px less beside the icon, whose cell has room of its own.
        .pl(px(10.))
        .pr(px(12.))
        .child(icon)
        .child(div().child(label.clone()).swap_on_click("label", label))
}

/// A button without its content or side padding.
fn button_frame(
    id: ElementId,
    label: SharedString,
    tone: Tone,
    disabled: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let (fill, ink, border) = match tone {
        Tone::Quiet => (gpui::transparent_black(), theme.text, theme.control_border),
        Tone::Primary => (theme.text, theme.background, theme.text),
        Tone::Danger => (
            gpui::transparent_black(),
            theme.attention,
            theme.attention.opacity(0.45),
        ),
    };
    let base = div()
        .id(id)
        .aria_label(label)
        .role(gpui::Role::Button)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .h(space::CONTROL)
        .rounded(space::RADIUS_CONTROL)
        .border_1()
        .text_size(size::BODY)
        .line_height(px(20.))
        .whitespace_nowrap();
    if disabled {
        return base
            .border_color(theme.hairline)
            .text_color(theme.text_disabled);
    }
    let look = match tone {
        // The primary fill reaches the edge, so it needs no outline.
        Tone::Primary => Look::fill(
            fill,
            fill.opacity(0.88),
            fill.opacity(0.78),
            space::RADIUS_CONTROL,
        ),
        Tone::Quiet | Tone::Danger => {
            Look::fill(fill, theme.hover, theme.pressed, space::RADIUS_CONTROL)
                .outline(border, border)
        }
    };
    let focus = theme.focus;
    base.tab_index(0)
        .cursor_pointer()
        .text_color(ink)
        // Only the focus ring; `feel` draws the outline, which sinks with
        // the fill.
        .border_color(gpui::transparent_black())
        .focus_visible(move |s| s.border_color(focus))
        .child(feel(look))
}

/// The switch the user last changed, the value it changed to, and when. A
/// switch slides its knob only for a change its own click or drag caused.
struct SwitchIntent {
    id: ElementId,
    on: bool,
    at: Instant,
}

impl Global for SwitchIntent {}

/// The switch under a held pointer: where the press began, where the knob
/// is now (0 off, 1 on), and whether the pointer has moved enough to count
/// as a drag rather than a tap.
struct SwitchDrag {
    id: ElementId,
    start_x: Pixels,
    start: f32,
    at: f32,
    dragged: bool,
}

/// At most one switch is held at a time.
#[derive(Default)]
struct HeldSwitch(Option<SwitchDrag>);

impl Global for HeldSwitch {}

/// Knob travel inside the track: 40 wide, less a 1 px border and 4 px of
/// padding each side, less the 12 px knob.
const KNOB_TRAVEL: f32 = 18.;
const KNOB: f32 = 12.;
/// How much wider the knob grows while pressed: the switch gives under the
/// finger, the way a physical toggle does before it flips.
const KNOB_STRETCH: f32 = 4.;
/// How much the knob grows under the pointer, as Windows' own switch does.
const KNOB_SWELL: f32 = 2.;
/// Pointer travel, in px, below which a press and release is a tap.
const TAP_SLOP: f32 = 3.;

/// The switch under the pointer.
#[derive(Default)]
struct HoveredSwitch(Option<ElementId>);

impl Global for HoveredSwitch {}

/// Called with the switch's new value.
pub type OnToggle = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// An on/off switch. The visible label sits beside it; `label` names it for
/// screen readers. `on_toggle` gets the new value.
///
/// Tap it, press Enter or Space on it, or drag the knob: while the pointer
/// is down the knob follows it 1:1 (Emil's track phase), and on release it
/// settles on the nearer side with the spring. A press widens the knob a
/// little, so the switch answers the press before it flips, and the pointer
/// over it swells the knob by 2 px. The knob slides
/// only for the switch's own change; a window opening, a config reload or
/// another game's page draws the new state at once. Track and knob colors
/// follow the knob, so the switch is one object in motion.
#[allow(clippy::too_many_lines)] // one control: its drawing and its three ways in
pub fn switch(
    id: impl Into<ElementId>,
    on: bool,
    disabled: bool,
    label: impl Into<SharedString>,
    theme: &Theme,
    cx: &App,
    on_toggle: OnToggle,
) -> Stateful<Div> {
    let id = id.into();
    let (on_ink, off_ink) = if disabled {
        (theme.text_disabled, theme.text_disabled)
    } else {
        (theme.text, theme.text_secondary)
    };
    // Off, the track is the on color at zero alpha, so the fill fades in
    // place instead of passing through another color.
    let (track_off, track_on) = (on_ink.opacity(0.), on_ink);
    let (edge_off, edge_on) = (off_ink, on_ink);
    let (knob_off, knob_on) = (off_ink, theme.background);

    let held = cx
        .try_global::<HeldSwitch>()
        .and_then(|held| held.0.as_ref())
        .filter(|drag| drag.id == id && !disabled);
    // A change the user just made shows at once, even where the value comes
    // back later (Start with Windows goes through the app): the knob heads
    // for the intended side instead of snapping back in between.
    let intent = cx
        .try_global::<SwitchIntent>()
        .filter(|intent| intent.id == id && intent.at.elapsed() < motion::INTENT)
        .map(|intent| intent.on);
    let shown = intent.unwrap_or(on);
    // Held: the knob is wherever the pointer put it, with no spring between
    // (a spring would trail the finger). Released: it springs from there.
    let spring = match held {
        Some(drag) => SpringAnimation::new(motion::SWITCH)
            .to(AnimationPhase(drag.at))
            .playback(SpringPlayback::Completed),
        None => SpringAnimation::new(motion::SWITCH)
            .to(AnimationPhase::from(shown))
            .playback(if intent.is_some() {
                SpringPlayback::Running
            } else {
                SpringPlayback::Completed
            }),
    }
    .with_epsilon(motion::SWITCH_EPSILON);
    let press = SpringAnimation::new(motion::SWITCH)
        .to(held.is_some())
        .with_epsilon(motion::SWITCH_EPSILON);
    let hovered = !disabled
        && cx
            .try_global::<HoveredSwitch>()
            .is_some_and(|hovered| hovered.0.as_ref() == Some(&id));
    let swell = SpringAnimation::new(motion::SWITCH)
        .to(hovered)
        .with_epsilon(motion::SWITCH_EPSILON);
    let toggle = div()
        .flex()
        .items_center()
        .w(px(40.))
        .h(px(20.))
        .px(px(4.))
        .rounded_full()
        .border_1()
        .with_spring("switch-knob", spring, move |track, phase| {
            let at = phase.clamp(0.0..=1.0);
            // The knob fills a slot that slides and stretches, and spills out
            // of it on every side as it swells.
            let knob = div()
                .absolute()
                .rounded_full()
                .bg(at.interpolate(knob_off, knob_on))
                .with_spring("switch-swell", swell, move |knob, swelled| {
                    knob.inset(px(-KNOB_SWELL / 2. * swelled.clamp(0.0..=1.0).0))
                });
            let knob = div().relative().h(px(KNOB)).child(knob).with_spring(
                "switch-press",
                press,
                move |slot, pressed| {
                    // Grows toward the middle of the track, so it never
                    // leaves the track at either end.
                    let stretch = KNOB_STRETCH * pressed.clamp(0.0..=1.0).0;
                    slot.w(px(KNOB + stretch))
                        .left(px((KNOB_TRAVEL - stretch) * at.0))
                },
            );
            track
                .border_color(at.interpolate(edge_off, edge_on))
                .bg(at.interpolate(track_off, track_on))
                .child(knob)
        });
    let wrapper = div()
        .id(id.clone())
        .aria_label(label.into())
        .role(gpui::Role::Switch)
        .aria_toggled(if on {
            gpui::Toggled::True
        } else {
            gpui::Toggled::False
        })
        .relative()
        .flex_shrink_0()
        .p(px(2.))
        .rounded_full()
        .border_1()
        .border_color(gpui::transparent_black())
        // The halo behind the track, under the pointer and pressed.
        .when(!disabled, |d| {
            d.child(feel(Look::fill(
                gpui::transparent_black(),
                theme.hover,
                theme.pressed,
                px(99.),
            )))
        })
        .child(toggle);
    if disabled {
        return wrapper;
    }
    let focus = theme.focus;
    let press_id = id.clone();
    let click_id = id.clone();
    let hover_id = id.clone();
    let click_toggle = on_toggle.clone();
    wrapper
        .tab_index(0)
        .cursor_pointer()
        .focus_visible(move |s| s.border_color(focus))
        .on_hover(move |hovered, window, cx| {
            let last = &mut cx.default_global::<HoveredSwitch>().0;
            if *hovered {
                *last = Some(hover_id.clone());
            } else if last.as_ref() == Some(&hover_id) {
                *last = None;
            }
            window.refresh();
        })
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            let start = if on { 1. } else { 0. };
            cx.set_global(HeldSwitch(Some(SwitchDrag {
                id: press_id.clone(),
                start_x: event.position.x,
                start,
                at: start,
                dragged: false,
            })));
            window.refresh();
        })
        // Enter and Space. A pointer press settles on release, in
        // `follow_pointer`; a tap so quick that the release came before that
        // listener was drawn lands here instead.
        .on_click(move |event, window, cx| {
            if !event.is_keyboard() {
                let held = cx.default_global::<HeldSwitch>();
                if !held.0.as_ref().is_some_and(|drag| drag.id == click_id) {
                    return;
                }
                held.0 = None;
                window.refresh();
            }
            record_switch(&click_id, !on, cx);
            click_toggle(&!on, window, cx);
        })
        .when(held.is_some(), |d| {
            d.child(follow_pointer(id.clone(), on, on_toggle))
        })
}

/// While a switch is held, follow the pointer anywhere in the window, and
/// settle the switch when the button comes up, inside the switch or not.
fn follow_pointer(id: ElementId, on: bool, on_toggle: OnToggle) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |_, (), window, _| {
            let move_id = id.clone();
            let move_toggle = on_toggle.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                // The button came up where no release reached us (focus
                // went to another window mid-press): settle as a release.
                if event.pressed_button != Some(MouseButton::Left) {
                    settle(&move_id, on, &move_toggle, window, cx);
                    return;
                }
                let Some(drag) = cx.global_mut::<HeldSwitch>().0.as_mut() else {
                    return;
                };
                let dx = f32::from(event.position.x - drag.start_x);
                drag.dragged |= dx.abs() > TAP_SLOP;
                drag.at = (drag.start + dx / KNOB_TRAVEL).clamp(0., 1.);
                window.refresh();
            });
            let id = id.clone();
            let on_toggle = on_toggle.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    settle(&id, on, &on_toggle, window, cx);
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// The held switch is let go: a tap flips it, a drag lands on the nearer
/// side, and a drag that ends where it began changes nothing.
fn settle(id: &ElementId, on: bool, on_toggle: &OnToggle, window: &mut Window, cx: &mut App) {
    let Some(drag) = cx.default_global::<HeldSwitch>().0.take() else {
        return;
    };
    window.refresh();
    if drag.id != *id {
        return;
    }
    let next = if drag.dragged { drag.at >= 0.5 } else { !on };
    record_switch(id, next, cx);
    if next != on {
        on_toggle(&next, window, cx);
    }
}

fn record_switch(id: &ElementId, on: bool, cx: &mut App) {
    cx.set_global(SwitchIntent {
        id: id.clone(),
        on,
        at: Instant::now(),
    });
}

/// Where each segment of a segmented control sat in the last frame, by the
/// control's id, so the selection can slide between them.
#[derive(Default)]
struct Segments(HashMap<&'static str, Vec<Bounds<Pixels>>>);

impl Global for Segments {}

/// The segmented control the user last clicked, the option, and when.
struct SegmentIntent {
    id: &'static str,
    index: usize,
    at: Instant,
}

impl Global for SegmentIntent {}

/// One choice among a few short options, like Leave alone / On / Off.
///
/// The selection is one fill that slides to the clicked option on the
/// switch's spring (Jakub: a tab indicator travels between tabs), so the
/// eye follows the choice. Keys, a reload or another game's page move it at
/// once. The first frame, before the segments have been measured, draws the
/// fill under the selected option directly.
#[allow(clippy::too_many_lines, clippy::cast_precision_loss)] // one control; a handful of options
pub fn segmented(
    id: &'static str,
    options: &[&'static str],
    selected: usize,
    disabled: bool,
    theme: &Theme,
    cx: &App,
    on_select: &OnSelect,
) -> Div {
    let theme = *theme;
    let measured = cx
        .try_global::<Segments>()
        .and_then(|m| m.0.get(id))
        .filter(|bounds| bounds.len() == options.len())
        .cloned();
    let caused_by_click = cx.try_global::<SegmentIntent>().is_some_and(|intent| {
        intent.id == id && intent.index == selected && intent.at.elapsed() < motion::INTENT
    });
    let target = AnimationPhase(selected as f32);
    let indicator = match (&measured, disabled) {
        (Some(bounds), false) => {
            let spring = SpringAnimation::new(motion::SWITCH)
                .to(target)
                .with_epsilon(motion::SWITCH_EPSILON)
                .playback(if caused_by_click {
                    SpringPlayback::Running
                } else {
                    SpringPlayback::Completed
                });
            let bounds = bounds.clone();
            div()
                .absolute()
                .top_0()
                .rounded(space::RADIUS_CHIP)
                .bg(theme.selected)
                .with_spring("segment-fill", spring, move |fill, at| {
                    let last = bounds.len() - 1;
                    let at = at.0.clamp(0., last as f32);
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let low = (at.floor() as usize).min(last);
                    let high = (low + 1).min(last);
                    let t = at - at.floor();
                    let origin = bounds[0].origin.x;
                    let left = AnimationPhase(t)
                        .interpolate(bounds[low].origin.x, bounds[high].origin.x)
                        - origin;
                    let width = AnimationPhase(t)
                        .interpolate(bounds[low].size.width, bounds[high].size.width);
                    fill.left(left).w(width).h(bounds[low].size.height)
                })
                .into_any_element()
        }
        _ => div().absolute().into_any_element(),
    };
    let slides = measured.is_some() && !disabled;
    let segments = options.iter().enumerate().map(|(index, option)| {
        let is_selected = index == selected;
        // The ink follows the fill: same spring, same start, so an option
        // brightens as the fill reaches it.
        let ink = SpringAnimation::new(motion::SWITCH)
            .to(is_selected)
            .with_epsilon(motion::SWITCH_EPSILON)
            .playback(if caused_by_click {
                SpringPlayback::Running
            } else {
                SpringPlayback::Completed
            });
        let label = div()
            .child(*option)
            .with_spring(("ink", index), ink, move |label, on| {
                label.text_color(if disabled {
                    theme.text_disabled
                } else {
                    on.interpolate_clamped(theme.text_secondary, theme.text)
                })
            });
        let segment = div()
            .id((id, index))
            .aria_label(*option)
            .role(gpui::Role::RadioButton)
            .aria_selected(is_selected)
            .flex()
            .items_center()
            .h_full()
            .px(px(12.))
            .rounded(space::RADIUS_CHIP)
            .border_1()
            .border_color(gpui::transparent_black())
            .text_size(size::BODY)
            .whitespace_nowrap()
            // Selection is fill and ink, not weight: a bolder label is
            // wider, and the segments would shift as the choice moves.
            .when(is_selected && !slides, |d| d.bg(theme.selected));
        if disabled {
            return segment.child(label);
        }
        let on_select = on_select.clone();
        segment
            .tab_index(0)
            .cursor_pointer()
            .focus_visible(move |s| s.border_color(theme.focus))
            .child(feel(Look::fill(
                gpui::transparent_black(),
                if is_selected {
                    gpui::transparent_black()
                } else {
                    theme.hover
                },
                theme.pressed,
                space::RADIUS_CHIP,
            )))
            .child(label)
            .on_click(move |event, window, cx| {
                if !event.is_keyboard() {
                    cx.set_global(SegmentIntent {
                        id,
                        index,
                        at: Instant::now(),
                    });
                }
                on_select(index, window, cx);
            })
    });
    div()
        .flex()
        .flex_shrink_0()
        .h(space::CONTROL)
        .p(px(2.))
        .rounded(space::RADIUS_CONTROL)
        .border_1()
        .border_color(if disabled {
            theme.hairline
        } else {
            theme.control_border
        })
        .child(
            div()
                .relative()
                .flex()
                .h_full()
                .gap(px(2.))
                // The fill first, so the labels draw over it.
                .child(indicator)
                .children(segments)
                .on_children_prepainted(move |bounds, _, cx| {
                    let segments: Vec<Bounds<Pixels>> = bounds.into_iter().skip(1).collect();
                    let store = cx.default_global::<Segments>();
                    if store.0.get(id) != Some(&segments) {
                        store.0.insert(id, segments);
                    }
                }),
        )
}

/// The closed state of a dropdown: the current choice and a chevron.
#[allow(clippy::too_many_arguments)] // each is a distinct visual input; a struct would only rename them
pub fn picker_trigger(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    label: impl Into<SharedString>,
    open: bool,
    disabled: bool,
    focus: &FocusHandle,
    theme: &Theme,
    cx: &App,
) -> Stateful<Div> {
    let icons = Fonts::global(cx).icons.clone();
    let border = match (disabled, open) {
        (true, _) => theme.hairline,
        (false, true) => theme.focus,
        (false, false) => theme.control_border,
    };
    let base = div()
        .id(id)
        .aria_label(label.into())
        .role(gpui::Role::ComboBox)
        .aria_expanded(open)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .w_full()
        .h(space::CONTROL)
        .pl(px(10.))
        .pr(px(8.))
        .rounded(space::RADIUS_CONTROL)
        .border_1()
        .border_color(border)
        .text_size(size::BODY)
        .text_color(if disabled {
            theme.text_disabled
        } else {
            theme.text
        })
        .when(!disabled, |d| {
            d.child(feel(Look::fill(
                gpui::transparent_black(),
                theme.hover,
                theme.pressed,
                space::RADIUS_CONTROL,
            )))
        })
        .child({
            let text = text.into();
            let value = div().min_w_0().flex_1().truncate().child(text.clone());
            value.swap_on_click("value", text)
        })
        .child(
            div()
                .flex_shrink_0()
                .font_family(icons)
                .text_size(size::SMALL_ICON)
                .text_color(if disabled {
                    theme.text_disabled
                } else {
                    theme.text_secondary
                })
                .child(glyph::CHEVRON_DOWN)
                // Open, the chevron leans the way the list went.
                .with_spring(
                    "chevron",
                    SpringAnimation::new(motion::SWITCH)
                        .to(open)
                        .with_epsilon(motion::SWITCH_EPSILON),
                    |chevron, open| chevron.relative().top(px(2. * open.0)),
                ),
        );
    if disabled {
        return base;
    }
    let ring = theme.focus;
    base.track_focus(focus)
        .cursor_pointer()
        .focus_visible(move |s| s.border_color(ring))
}

/// One entry in a dropdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerItem {
    pub label: SharedString,
    /// A short note after the label, like "Not connected".
    pub note: Option<SharedString>,
}

impl PickerItem {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            note: None,
        }
    }

    #[must_use]
    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = Some(note.into());
        self
    }
}

/// The open list of a dropdown. Keyboard handling stays with the owner,
/// which knows the highlighted row.
pub fn picker_menu(
    id: &'static str,
    items: &[PickerItem],
    selected: Option<usize>,
    highlight: usize,
    theme: &Theme,
    cx: &App,
    on_pick: &OnSelect,
) -> Stateful<Div> {
    let theme = *theme;
    let icons = Fonts::global(cx).icons.clone();
    div()
        .id(id)
        .role(gpui::Role::ListBox)
        .flex()
        .flex_col()
        .w_full()
        .max_h(px(264.))
        .overflow_y_scroll()
        .p(px(4.))
        .rounded(space::RADIUS_CONTROL)
        .border_1()
        .border_color(theme.hairline)
        .bg(theme.surface)
        .shadow(vec![gpui::BoxShadow {
            color: theme.shadow,
            offset: gpui::point(px(0.), px(8.)),
            blur_radius: px(24.),
            spread_radius: px(0.),
            inset: false,
        }])
        .text_size(size::BODY)
        .children(items.iter().enumerate().map(|(index, item)| {
            let on_pick = on_pick.clone();
            let is_selected = selected == Some(index);
            div()
                .id((id, index))
                .role(gpui::Role::ListBoxOption)
                .aria_label(item.label.clone())
                .aria_selected(is_selected)
                .when(
                    index == highlight,
                    gpui::StatefulInteractiveElement::aria_active_descendant,
                )
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(8.))
                .h(space::CONTROL)
                .px(px(8.))
                .rounded(space::RADIUS_CHIP)
                .cursor_pointer()
                .child(
                    // Arrow keys move the highlight at once: only the
                    // pointer's part of the fill eases.
                    feel(Look::fill(
                        if index == highlight {
                            theme.hover
                        } else {
                            gpui::transparent_black()
                        },
                        theme.hover,
                        theme.pressed,
                        space::RADIUS_CHIP,
                    ))
                    .borderless(),
                )
                .child(
                    div()
                        .w(px(16.))
                        .flex_shrink_0()
                        .font_family(icons.clone())
                        .text_size(size::ICON)
                        .text_color(theme.text)
                        .when(is_selected, |d| d.child(glyph::CHECK)),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_color(theme.text)
                        .child(item.label.clone()),
                )
                .when_some(item.note.clone(), |d, note| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .text_size(size::SECONDARY)
                            .text_color(theme.text_secondary)
                            .child(note),
                    )
                })
                .on_click(move |_, window, cx| on_pick(index, window, cx))
        }))
}

/// A settings row: label and description on the left, control on the right.
pub fn row(
    label: impl Into<SharedString>,
    description: Option<SharedString>,
    disabled: bool,
    control: impl IntoElement,
    theme: &Theme,
) -> Div {
    let description = description.map(|text| secondary(text, theme));
    row_with(label, description, disabled, control, theme)
}

/// [`row`] with a description that is an element, for one that changes.
pub fn row_with(
    label: impl Into<SharedString>,
    description: Option<impl IntoElement>,
    disabled: bool,
    control: impl IntoElement,
    theme: &Theme,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(space::SECTION_GAP)
        .min_h(space::ROW)
        .py(px(12.))
        .border_b_1()
        .border_color(theme.hairline)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .text_size(size::BODY)
                        .line_height(px(20.))
                        .text_color(if disabled {
                            theme.text_disabled
                        } else {
                            theme.text
                        })
                        .child(label.into()),
                )
                .children(description),
        )
        .child(control)
}

/// Secondary text: 12 px, wraps.
pub fn secondary(text: impl Into<SharedString>, theme: &Theme) -> Div {
    div()
        .text_size(size::SECONDARY)
        .line_height(px(16.))
        .text_color(theme.text_secondary)
        .child(text.into())
}

/// A plain sentence in the attention color, for errors.
pub fn attention(text: impl Into<SharedString>, theme: &Theme) -> Div {
    div()
        .text_size(size::SECONDARY)
        .line_height(px(16.))
        .text_color(theme.attention)
        .child(text.into())
}

/// A section heading inside a pane: 14 semibold.
pub fn section(text: impl Into<SharedString>, theme: &Theme) -> Div {
    div()
        .pt(space::SECTION_GAP)
        .pb(px(4.))
        .text_size(size::BODY)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.text)
        .child(text.into())
}

/// The brass "Engaged" chip.
pub fn engaged_chip(theme: &Theme) -> Div {
    div()
        .flex_shrink_0()
        .px(px(6.))
        .py(px(2.))
        .rounded(space::RADIUS_CHIP)
        .bg(theme.brass_fill)
        .text_size(size::SECONDARY)
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.brass)
        .child("Engaged")
}

/// The brass dot beside an engaged game in the rail.
pub fn engaged_dot(color: Hsla) -> Div {
    div().flex_shrink_0().size(px(6.)).rounded_full().bg(color)
}

/// An empty element, for `match` arms that draw nothing.
pub fn nothing() -> AnyElement {
    div().into_any_element()
}
