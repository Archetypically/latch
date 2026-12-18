//! Small controls shared by the settings window and the flyout: buttons, a
//! switch, a segmented control, a dropdown, and the label-and-control row.
//!
//! Every control has hover, pressed, keyboard focus and disabled states.
//! Focus is a 1 px ring in secondary text (DESIGN.md), drawn on a border
//! that is transparent until the control has keyboard focus.

use std::rc::Rc;
use std::time::Instant;

use gpui::{
    AnimationExt as _, AnyElement, App, Div, ElementId, FocusHandle, FontWeight, Global, Hsla,
    SharedString, SpringAnimation, SpringPlayback, Stateful, Window, div, prelude::*, px,
};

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

/// A text button 32 px tall. Add `.on_click` to it; a disabled button
/// takes no clicks and no focus.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    tone: Tone,
    disabled: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let label = label.into();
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
        .aria_label(label.clone())
        .role(gpui::Role::Button)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .h(space::CONTROL)
        .px(px(12.))
        .rounded(space::RADIUS_CONTROL)
        .border_1()
        .text_size(size::BODY)
        .whitespace_nowrap()
        .child(label);
    if disabled {
        return base
            .border_color(theme.hairline)
            .text_color(theme.text_disabled);
    }
    let (hover, pressed) = match tone {
        Tone::Primary => (fill.opacity(0.88), fill.opacity(0.78)),
        Tone::Quiet | Tone::Danger => (theme.hover, theme.pressed),
    };
    let focus = theme.focus;
    base.tab_index(0)
        .cursor_pointer()
        .bg(fill)
        .text_color(ink)
        .border_color(border)
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(pressed))
        .focus_visible(move |s| s.border_color(focus))
}

/// The switch the user last clicked, the value the click asked for, and
/// when. A switch slides its knob only for the change its own click caused.
struct SwitchIntent {
    id: ElementId,
    on: bool,
    at: Instant,
}

impl Global for SwitchIntent {}

/// Knob travel inside the track: 40 wide, less a 1 px border and 4 px of
/// padding each side, less the 12 px knob.
const KNOB_TRAVEL: f32 = 18.;

/// An on/off switch. The visible label sits beside it; `label` names it
/// for screen readers. Add `.on_click` to change the value.
///
/// The knob slides when a click (or Enter or Space on the focused switch)
/// changes the value, and turns around from where it is if clicked again
/// mid-slide. A change with no click behind it, a window opening, a config
/// reload, another game's page, draws the new state at once. Track and
/// knob colors follow the knob, so the switch is one object in motion.
pub fn switch(
    id: impl Into<ElementId>,
    on: bool,
    disabled: bool,
    label: impl Into<SharedString>,
    theme: &Theme,
    cx: &App,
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

    let caused_by_click = cx.try_global::<SwitchIntent>().is_some_and(|intent| {
        intent.id == id && intent.on == on && intent.at.elapsed() < motion::INTENT
    });
    let spring = SpringAnimation::new(motion::SWITCH)
        .to(on)
        .with_epsilon(motion::SWITCH_EPSILON)
        .playback(if caused_by_click {
            SpringPlayback::Running
        } else {
            SpringPlayback::Completed
        });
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
            track
                .border_color(at.interpolate(edge_off, edge_on))
                .bg(at.interpolate(track_off, track_on))
                .child(
                    div()
                        .relative()
                        .left(px(KNOB_TRAVEL * at.0))
                        .size(px(12.))
                        .rounded_full()
                        .bg(at.interpolate(knob_off, knob_on)),
                )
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
        .flex_shrink_0()
        .p(px(2.))
        .rounded_full()
        .border_1()
        .border_color(gpui::transparent_black())
        .child(toggle);
    if disabled {
        return wrapper;
    }
    let (hover, pressed, focus) = (theme.hover, theme.pressed, theme.focus);
    wrapper
        .tab_index(0)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(pressed))
        .focus_visible(move |s| s.border_color(focus))
        // Runs beside the caller's own click handler, which flips the value.
        .on_click(move |_, _, cx| {
            cx.set_global(SwitchIntent {
                id: id.clone(),
                on: !on,
                at: Instant::now(),
            });
        })
}

/// One choice among a few short options, like Leave alone / On / Off.
pub fn segmented(
    id: &'static str,
    options: &[&'static str],
    selected: usize,
    disabled: bool,
    theme: &Theme,
    on_select: &OnSelect,
) -> Div {
    let theme = *theme;
    div()
        .flex()
        .flex_shrink_0()
        .h(space::CONTROL)
        .p(px(2.))
        .gap(px(2.))
        .rounded(space::RADIUS_CONTROL)
        .border_1()
        .border_color(if disabled {
            theme.hairline
        } else {
            theme.control_border
        })
        .children(options.iter().enumerate().map(|(index, option)| {
            let is_selected = index == selected;
            let ink = match (disabled, is_selected) {
                (true, _) => theme.text_disabled,
                (false, true) => theme.text,
                (false, false) => theme.text_secondary,
            };
            let segment = div()
                .id((id, index))
                .aria_label(*option)
                .role(gpui::Role::RadioButton)
                .aria_selected(is_selected)
                .flex()
                .items_center()
                .px(px(12.))
                .rounded(space::RADIUS_CHIP)
                .border_1()
                .border_color(gpui::transparent_black())
                .text_size(size::BODY)
                .whitespace_nowrap()
                .text_color(ink)
                // Selection is fill and ink, not weight: a bolder label is
                // wider, and the segments would shift as the choice moves.
                .when(is_selected, |d| d.bg(theme.selected))
                .child(*option);
            if disabled {
                return segment;
            }
            let on_select = on_select.clone();
            segment
                .tab_index(0)
                .cursor_pointer()
                .when(!is_selected, |d| {
                    d.hover(move |s| s.bg(theme.hover).text_color(theme.text))
                })
                .active(move |s| s.bg(theme.pressed))
                .focus_visible(move |s| s.border_color(theme.focus))
                .on_click(move |_, window, cx| on_select(index, window, cx))
        }))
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
        .child(div().min_w_0().flex_1().truncate().child(text.into()))
        .child(
            div()
                .flex_shrink_0()
                .font_family(icons)
                .text_size(size::GLYPH)
                .text_color(if disabled {
                    theme.text_disabled
                } else {
                    theme.text_secondary
                })
                .child(glyph::CHEVRON_DOWN),
        );
    if disabled {
        return base;
    }
    let (hover, pressed, ring) = (theme.hover, theme.pressed, theme.focus);
    base.track_focus(focus)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(pressed))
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
                .when(index == highlight, |d| {
                    d.aria_active_descendant().bg(theme.hover)
                })
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(8.))
                .h(space::CONTROL)
                .px(px(8.))
                .rounded(space::RADIUS_CHIP)
                .cursor_pointer()
                .hover(move |s| s.bg(theme.hover))
                .active(move |s| s.bg(theme.pressed))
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
                .when_some(description, |d, text| d.child(secondary(text, theme))),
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
