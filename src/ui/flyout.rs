//! The tray flyout: a small Mica panel above the tray icon with the live
//! state and the actions from the tray menu. It closes when it loses focus
//! or on Escape.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    Animation, AnimationExt as _, App, Context, FocusHandle, FontWeight, KeyDownEvent, Pixels,
    SharedString, Size, Subscription, Window, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions, canvas, div, prelude::*, px, size,
};

use super::app_icon::AppIcons;
use super::controls;
use super::mark::{MarkState, mark};
use super::platform::{self, Anchor, Edge};
use super::theme::{FLYOUT_WIDTH, Theme, enter_curve, glyph, motion, size as type_size, space};
use super::{FocusNext, FocusPrevious, Live, Windows};
use crate::core::dimension::DimensionKind;
use crate::core::state::{Command, DimensionStatus, IconState, Snapshot};

/// A tray click this soon after the flyout closed itself is the click that
/// closed it.
pub const REOPEN_GUARD: Duration = Duration::from_millis(300);
/// How long a press on the tray icon that closed the flyout swallows the
/// toggle its release sends.
pub const SWALLOW_FOR: Duration = Duration::from_secs(2);

const PAD: Pixels = px(16.);

/// The flyout's height for `snapshot`, worked out from the layout below so
/// the first frame is already the right size; the window still fits its
/// content on first paint, which corrects wrapped text.
fn estimated_height(snapshot: &Snapshot) -> Pixels {
    const HEADER: f32 = 36.; // title 20 + detail 16, beside a 24 px mark
    const HAIRLINE: f32 = 17.; // 1 px + 8 px above and below
    const ROW: f32 = 39.; // 8 px above and below one line of 14 px text
    const ROW_ERROR: f32 = 18.; // 2 px gap + one 16 px line
    const CONFIG_ERROR: f32 = 32.; // 8 px above and below one 16 px line
    const ACTION: f32 = 36.;
    const ACTIONS: f32 = 6.;
    let rows = snapshot
        .dimensions
        .iter()
        .map(|d| ROW + if d.error.is_some() { ROW_ERROR } else { 0. })
        .sum::<f32>();
    let config_error = if snapshot.config_error.is_some() {
        CONFIG_ERROR
    } else {
        0.
    };
    px(2. * f32::from(PAD) + HEADER + 3. * HAIRLINE + rows + config_error + ACTIONS * ACTION)
}

pub fn open(cx: &mut App, anchor: Option<Anchor>) {
    let height = estimated_height(&Live::get(cx).snapshot);
    let (bounds, display_id, edge) = platform::flyout_bounds(anchor, FLYOUT_WIDTH, height, cx);
    let mica = Live::get(cx).mica;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: true,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id,
        window_background: if mica {
            WindowBackgroundAppearance::MicaBackdrop
        } else {
            WindowBackgroundAppearance::Opaque
        },
        ..Default::default()
    };
    cx.global_mut::<Windows>().flyout_opening = true;
    let task = cx.open_window(options, move |window, cx| {
        platform::round_corners(window);
        // The tray click gave this process the right to take the
        // foreground; use it now, so the flyout is active and closes when
        // it loses focus. gpui's activation below runs a tick later.
        platform::bring_to_front(window);
        window.activate_window();
        // Record the handle before anything can ask to close the flyout.
        let windows = cx.global_mut::<Windows>();
        windows.flyout = window.window_handle().downcast();
        windows.flyout_opening = false;
        cx.new(|cx| FlyoutView::new(anchor, edge, window, cx))
    });
    cx.spawn(async move |cx| {
        if let Err(e) = task.await {
            log::warn!("could not open the flyout: {e}");
            cx.update(|cx| cx.global_mut::<Windows>().flyout_opening = false);
        }
    })
    .detach();
}

/// Close the flyout if it is open.
pub fn close(cx: &mut App) {
    let windows = cx.global_mut::<Windows>();
    let Some(handle) = windows.flyout.take() else {
        return;
    };
    windows.flyout_closed = Some(Instant::now());
    let _ = handle.update(cx, |_, window, _| window.remove_window());
}

pub struct FlyoutView {
    focus: FocusHandle,
    anchor: Option<Anchor>,
    /// The content size the window was last fitted to, shared with the
    /// canvas that measures it.
    fitted: Rc<Cell<Option<Size<Pixels>>>>,
    /// The throw generation when the flyout opened; the mark slides only
    /// for later changes.
    opened_throw: u64,
    /// The taskbar edge the flyout arrives from.
    edge: Edge,
    _subscriptions: Vec<Subscription>,
}

impl FlyoutView {
    fn new(
        anchor: Option<Anchor>,
        edge: Edge,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let subscriptions = vec![
            cx.observe_global::<Live>(|_, cx| cx.notify()),
            cx.observe_global::<AppIcons>(|_, cx| cx.notify()),
            cx.observe_window_appearance(window, |_, _, cx| cx.notify()),
            cx.observe_window_activation(window, move |_, window, cx| {
                if !window.is_window_active() {
                    // A press on the tray icon took the focus: its release
                    // toggles, and that toggle must not reopen the flyout.
                    if anchor.is_some_and(platform::cursor_in) {
                        cx.global_mut::<Windows>().swallow_toggle = Some(Instant::now());
                    }
                    // A window cannot remove itself while it is updating.
                    cx.defer(close);
                }
            }),
        ];
        Self {
            focus,
            anchor,
            fitted: Rc::default(),
            opened_throw: Live::get(cx).throw.generation,
            edge,
            _subscriptions: subscriptions,
        }
    }

    #[allow(clippy::unused_self)] // cx.listener needs a method that takes &mut self
    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => cx.defer(close),
            "down" => window.focus_next(cx),
            "up" => window.focus_prev(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Run `command` and keep the flyout open to show the result.
    fn send(command: Command, cx: &App) {
        Live::get(cx).services.send(command);
    }

    fn header(
        snapshot: &Snapshot,
        opened: u64,
        theme: &Theme,
        window: &Window,
        cx: &App,
    ) -> impl IntoElement {
        let state = MarkState {
            engaged: snapshot.active.is_some(),
            attention: snapshot.icon_state() == IconState::Attention,
        };
        let (title, detail): (SharedString, SharedString) =
            match (&snapshot.active, snapshot.paused) {
                (_, true) => ("Paused".into(), "Nothing engages until you resume.".into()),
                (Some(game), false) => (
                    format!("{} engaged", game.name).into(),
                    "Its settings hold until the game closes.".into(),
                ),
                (None, false) => (
                    "No game running".into(),
                    "Latch engages when a game in your list starts.".into(),
                ),
            };
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(mark("flyout-mark", state, opened, 24., theme, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .text_size(type_size::BODY)
                            .line_height(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text)
                            // A long name wraps; the icon stays by its first line.
                            .children(AppIcons::engaged(snapshot, theme, window, cx).map(|icon| {
                                div()
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .h(px(20.))
                                    .child(icon)
                            }))
                            .child(div().min_w_0().child(title)),
                    )
                    .child(controls::secondary(detail, theme)),
            )
    }

    fn dimension_row(status: &DimensionStatus, theme: &Theme) -> impl IntoElement {
        let (value, detail): (SharedString, Option<SharedString>) = match &status.state {
            Some(state) => (
                state.value.clone().into(),
                state.detail.clone().map(Into::into),
            ),
            None => ("Unknown".into(), None),
        };
        let engaged = status.state.as_ref().is_some_and(|s| s.engaged);
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .py(px(8.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .text_size(type_size::BODY)
                            .text_color(theme.text_secondary)
                            .child(status.kind.label()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(8.))
                            .min_w_0()
                            .when_some(detail, |d, detail| {
                                d.child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(type_size::SECONDARY)
                                        .text_color(theme.text_secondary)
                                        .child(detail),
                                )
                            })
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(type_size::BODY)
                                    .text_color(if engaged { theme.brass } else { theme.text })
                                    .child(value),
                            ),
                    ),
            )
            .when_some(status.error.clone(), |d, error| {
                d.child(controls::attention(error, theme))
            })
    }

    fn action(
        id: &'static str,
        glyph: &'static str,
        label: impl Into<SharedString>,
        theme: &Theme,
        cx: &App,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        let theme = *theme;
        let label = label.into();
        div()
            .id(id)
            .role(gpui::Role::MenuItem)
            .aria_label(label.clone())
            .tab_index(0)
            .flex()
            .items_center()
            // With the border, the label starts under the headline's text.
            .gap(px(12.))
            .h(px(36.))
            .px(px(7.))
            .rounded(space::RADIUS_CONTROL)
            .border_1()
            .border_color(gpui::transparent_black())
            .text_size(type_size::BODY)
            .line_height(px(20.))
            .text_color(theme.text)
            .cursor_pointer()
            .hover(move |s| s.bg(theme.hover))
            .active(move |s| s.bg(theme.pressed))
            .focus_visible(move |s| s.border_color(theme.focus))
            .child(controls::icon(glyph, cx))
            .child(label)
            .on_click(move |_, window, cx| on_click(window, cx))
    }

    /// The flyout's one entrance: the content fades in while travelling a
    /// few px out of the taskbar edge, 160 ms on a strong ease-out, like the
    /// Windows 11 tray flyouts it sits beside. It plays once, when the
    /// window opens (the id never changes, and gpui keeps the finished
    /// state while the flyout stays open). The panel carries its rows and
    /// actions, so nothing inside staggers. Closing is instant: a dismissed
    /// popup should get out of the way. With "Animation effects" off the
    /// content is simply there. gpui animates elements, not windows, so the
    /// Mica backdrop itself appears at once and the content arrives on it.
    fn arrive(edge: Edge, content: gpui::Div) -> gpui::AnimationElement<gpui::Div> {
        let (dx, dy) = edge.toward();
        content.with_animation(
            "flyout-arrive",
            Animation::new(motion::ENTER).with_easing(enter_curve()),
            move |content, t| {
                let away = motion::ENTER_RISE * (1. - t);
                content.opacity(t).left(px(dx * away)).top(px(dy * away))
            },
        )
    }
}

impl Render for FlyoutView {
    #[allow(clippy::too_many_lines)] // one element tree; splitting it scatters the layout
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = super::theme(window, cx);
        let live = Live::get(cx);
        let snapshot = live.snapshot.clone();
        let fonts = super::theme::Fonts::global(cx).ui.clone();

        let hdr_on = snapshot
            .dimension(DimensionKind::Hdr)
            .and_then(|d| d.state.as_ref())
            .is_some_and(|s| s.value.eq_ignore_ascii_case("on"));
        let paused = snapshot.paused;
        let (pause_icon, pause_label) = if paused {
            (glyph::RESUME, "Resume watching")
        } else {
            (glyph::PAUSE, "Pause watching")
        };
        let (hdr_icon, hdr_label) = if hdr_on {
            (glyph::HDR_OFF, "Turn HDR off")
        } else {
            (glyph::HDR_ON, "Turn HDR on")
        };
        let hairline = || div().h(px(1.)).my(px(8.)).bg(theme.hairline);

        let anchor = self.anchor;
        let fitted = self.fitted.clone();

        div()
            .id("flyout")
            .track_focus(&self.focus)
            .key_context("LatchFlyout")
            .on_key_down(cx.listener(Self::on_key_down))
            .on_action(cx.listener(|_, _: &FocusNext, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &FocusPrevious, window, cx| window.focus_prev(cx)))
            .size_full()
            .bg(theme.root_fill())
            .font_family(fonts)
            .text_color(theme.text)
            .child(
                Self::arrive(
                    self.edge,
                    div().relative().flex().flex_col().w_full().p(PAD),
                )
                .child(Self::header(
                    &snapshot,
                    self.opened_throw,
                    &theme,
                    window,
                    cx,
                ))
                .child(hairline())
                .children(
                    snapshot
                        .dimensions
                        .iter()
                        .map(|status| Self::dimension_row(status, &theme)),
                )
                .when_some(snapshot.config_error.clone(), |d, error| {
                    d.child(div().py(px(8.)).child(controls::attention(
                        super::settings::config_error_line(&error),
                        &theme,
                    )))
                })
                .child(hairline())
                .child(Self::action(
                    "hdr",
                    hdr_icon,
                    hdr_label,
                    &theme,
                    cx,
                    move |_, cx| Self::send(Command::ForceHdr(!hdr_on), cx),
                ))
                .child(Self::action(
                    "reapply",
                    glyph::REAPPLY,
                    "Re-apply profile",
                    &theme,
                    cx,
                    |_, cx| {
                        Self::send(Command::Reapply, cx);
                    },
                ))
                .child(Self::action(
                    "release",
                    glyph::RELEASE,
                    "Release all",
                    &theme,
                    cx,
                    |_, cx| {
                        Self::send(Command::ReleaseAll, cx);
                    },
                ))
                .child(Self::action(
                    "pause",
                    pause_icon,
                    pause_label,
                    &theme,
                    cx,
                    move |_, cx| {
                        Self::send(Command::SetPaused(!paused), cx);
                    },
                ))
                .child(hairline())
                .child(Self::action(
                    "settings",
                    glyph::SETTINGS,
                    "Settings…",
                    &theme,
                    cx,
                    |_, cx| {
                        cx.defer(|cx| {
                            close(cx);
                            super::open_settings(cx);
                        });
                    },
                ))
                .child(Self::action(
                    "quit",
                    glyph::QUIT,
                    "Quit Latch",
                    &theme,
                    cx,
                    |_, cx| {
                        Live::get(cx).services.quit();
                    },
                ))
                // Fit the window to the content, keeping it by the tray.
                .child(
                    canvas(
                        move |bounds, window, cx| {
                            let content = size(FLYOUT_WIDTH, bounds.size.height.ceil());
                            if fitted
                                .get()
                                .is_some_and(|f| (f.height - content.height).abs() < px(1.))
                            {
                                return;
                            }
                            // Set now, so the frames before the fit runs ask
                            // for it only once.
                            fitted.set(Some(content));
                            platform::fit_flyout(window, anchor, content, cx);
                        },
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                ),
            )
    }
}
