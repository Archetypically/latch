//! The tray flyout: a small Mica panel above the tray icon with the live
//! state and the actions from the tray menu. It closes when it loses focus
//! or on Escape.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Context, FocusHandle, FontWeight, KeyDownEvent, Pixels, SharedString, Size,
    Subscription, Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions,
    canvas, div, prelude::*, px, size,
};

use super::app_icon::AppIcons;
use super::controls;
use super::mark::{MarkState, mark};
use super::motion::{Arrival, Look, MotionExt as _, Sign, feel, swap_icon};
use super::platform::{self, Anchor};
use super::theme::{FLYOUT_WIDTH, Theme, enter_curve, glyph, motion, size as type_size, space};
use super::{FocusNext, FocusPrevious, Live, Windows};
use crate::core::dimension::DimensionKind;
use crate::core::state::{Command, DimensionStatus, Finished, IconState, Snapshot};

/// A tray click this soon after the flyout closed itself caused that close.
pub const REOPEN_GUARD: Duration = Duration::from_millis(300);
/// How long a press on the tray icon that closed the flyout swallows the toggle
/// its release sends.
pub const SWALLOW_FOR: Duration = Duration::from_secs(2);

const PAD: Pixels = px(16.);

/// The flyout's height for `snapshot`, from the layout below, so the first
/// frame already has the right size; the window still fits its content on first
/// paint, which corrects wrapped text.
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
    // Opened with the pointer, the flyout rises out of the taskbar. From the
    // keyboard (the cursor sits off the icon) it shows at once: Emil animates
    // nothing a key press starts.
    let clicked = anchor.is_none_or(platform::cursor_in);
    let rise = if clicked && !cx.reduce_motion() {
        motion::ENTER_RISE
    } else {
        0.
    };
    let (bounds, display_id) = platform::flyout_bounds(anchor, FLYOUT_WIDTH, height, rise, cx);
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
        // The tray click gave this process the right to take the foreground;
        // use it now, so the flyout becomes active and closes when it loses
        // focus. gpui's activation below runs a tick later.
        platform::bring_to_front(window);
        window.activate_window();
        // Record the handle before anything can ask to close the flyout.
        let windows = cx.global_mut::<Windows>();
        windows.flyout = window.window_handle().downcast();
        windows.flyout_opening = false;
        cx.new(|cx| FlyoutView::new(anchor, clicked, rise, window, cx))
    });
    cx.spawn(async move |cx| {
        if let Err(e) = task.await {
            log::warn!("could not open the flyout: {e}");
            cx.update(|cx| cx.global_mut::<Windows>().flyout_opening = false);
        }
    })
    .detach();
}

/// Close the flyout, if open.
pub fn close(cx: &mut App) {
    let windows = cx.global_mut::<Windows>();
    let Some(handle) = windows.flyout.take() else {
        return;
    };
    windows.flyout_closed = Some(Instant::now());
    let _ = handle.update(cx, |_, window, _| window.remove_window());
}

/// An action that may change nothing the flyout shows, so it says when it has
/// finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Reapply,
    Release,
}

/// Where the flyout's window sits on its way up from the taskbar.
#[derive(Debug, Clone, Copy)]
struct Rise {
    /// How far it started from its place, in logical px.
    from: f32,
    /// When it drew its first frame.
    began: Option<Instant>,
    /// Where the last frame left it.
    away: f32,
}

impl Rise {
    /// Where the window belongs now, and whether it has further to go.
    fn now(&mut self) -> (f32, bool) {
        let began = *self.began.get_or_insert_with(Instant::now);
        let t = began.elapsed().as_secs_f32() / motion::ENTER.as_secs_f32();
        (self.from * (1. - enter_curve()(t)), t < 1.)
    }
}

pub struct FlyoutView {
    focus: FocusHandle,
    anchor: Option<Anchor>,
    /// The content size of the window's last fit, shared with the canvas that
    /// measures it.
    fitted: Rc<Cell<Option<Size<Pixels>>>>,
    /// The throw generation when the flyout opened; the mark slides only
    /// for later changes.
    opened_throw: u64,
    /// The pointer opened the flyout, so its content fades in.
    clicked: bool,
    /// The window's rise, shared with the canvas that moves it.
    rise: Rc<Cell<Rise>>,
    /// The runtime's counts as last seen, to notice when an action finishes.
    finished: Finished,
    /// The action that last finished, and a count so a second one restarts
    /// its check.
    done: Option<(Act, u64)>,
    _subscriptions: Vec<Subscription>,
}

impl FlyoutView {
    fn new(
        anchor: Option<Anchor>,
        clicked: bool,
        rise: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let subscriptions = vec![
            cx.observe_global::<AppIcons>(|_, cx| cx.notify()),
            cx.observe_global::<Live>(|this, cx| {
                this.note_finished(cx);
                cx.notify();
            }),
            cx.observe_window_appearance(window, |_, _, cx| cx.notify()),
            cx.observe_window_activation(window, move |_, window, cx| {
                if !window.is_window_active() {
                    // A press on the tray icon took the focus: its release
                    // toggles, and that toggle must not reopen the flyout.
                    if anchor.is_some_and(platform::cursor_in) {
                        cx.global_mut::<Windows>().swallow_toggle = Some(Instant::now());
                    }
                    // A window cannot remove itself during its own update.
                    cx.defer(close);
                }
            }),
        ];
        Self {
            focus,
            anchor,
            fitted: Rc::default(),
            opened_throw: Live::get(cx).throw.generation,
            clicked,
            rise: Rc::new(Cell::new(Rise {
                from: rise,
                began: None,
                away: rise,
            })),
            finished: Live::get(cx).snapshot.finished,
            done: None,
            _subscriptions: subscriptions,
        }
    }

    /// Re-apply and Release all often leave every value the same. When one has
    /// run without an error, its icon turns into a check for a moment; an error
    /// shows under its row instead.
    fn note_finished(&mut self, cx: &mut Context<Self>) {
        let snapshot = &Live::get(cx).snapshot;
        let last = std::mem::replace(&mut self.finished, snapshot.finished);
        let act = if snapshot.finished.reapply != last.reapply {
            Act::Reapply
        } else if snapshot.finished.release != last.release {
            Act::Release
        } else {
            return;
        };
        if snapshot.dimensions.iter().any(|d| d.error.is_some()) {
            return;
        }
        let count = self.done.map_or(1, |(_, count)| count.wrapping_add(1));
        self.done = Some((act, count));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(motion::DONE).await;
            let _ = this.update(cx, |this, cx| {
                if this.done == Some((act, count)) {
                    this.done = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The icon of an action [`Self::note_finished`] watches.
    fn sign(&self, act: Act, glyph: &'static str) -> Sign {
        if self.done.is_some_and(|(done, _)| done == act) {
            Sign::Glyph(glyph::CHECK)
        } else {
            Sign::Glyph(glyph)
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
                    "Until the game closes.".into(),
                ),
                (None, false) => (
                    "No game running".into(),
                    "Waiting for a game in your list.".into(),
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
                            .child(div().min_w_0().child(title.clone()))
                            .swap("title", title),
                    )
                    .child(controls::secondary(detail.clone(), theme).swap("detail", detail)),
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
            .id(status.kind.label())
            .flex()
            .flex_col()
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
                                    .child(value.clone())
                                    .swap("value", value),
                            ),
                    ),
            )
            .child(
                div()
                    .children(
                        status
                            .error
                            .clone()
                            .map(|error| controls::attention(error, theme).pt(px(2.))),
                    )
                    .swap("error", status.error.clone().unwrap_or_default()),
            )
    }

    fn action(
        id: &'static str,
        sign: Sign,
        label: impl Into<SharedString>,
        theme: &Theme,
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
            .focus_visible(move |s| s.border_color(theme.focus))
            .child(feel(Look::fill(
                gpui::transparent_black(),
                theme.hover,
                theme.pressed,
                space::RADIUS_CONTROL,
            )))
            .child(swap_icon("icon", sign))
            .child(div().child(label.clone()).swap("label", label))
            .on_click(move |_, window, cx| on_click(window, cx))
    }

    /// The flyout's one entrance: the window itself rises 12 px out of the
    /// taskbar's edge, backdrop and all, while its content fades in, 200 ms on
    /// a strong ease-out, like the Windows 11 tray flyouts it sits beside. The
    /// panel carries its rows, so nothing inside staggers. It closes at once: a
    /// dismissed popup should get out of the way. With "Animation effects" off
    /// the window stays put and the content still fades. gpui cannot animate a
    /// window, so the canvas in `render` moves it, one step a frame.
    fn arrive(&self, content: gpui::Div) -> AnyElement {
        if self.clicked {
            content
                .arrive("flyout-arrive", Arrival::new(motion::ENTER).dimmed())
                .into_any_element()
        } else {
            content.into_any_element()
        }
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
        let rise = self.rise.clone();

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
                self.arrive(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .w_full()
                        .p(PAD)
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
                            Sign::Glyph(hdr_icon),
                            hdr_label,
                            &theme,
                            move |_, cx| Self::send(Command::ForceHdr(!hdr_on), cx),
                        ))
                        .child(Self::action(
                            "reapply",
                            self.sign(Act::Reapply, glyph::REAPPLY),
                            "Re-apply profile",
                            &theme,
                            |_, cx| {
                                Self::send(Command::Reapply, cx);
                            },
                        ))
                        .child(Self::action(
                            "release",
                            self.sign(Act::Release, glyph::RELEASE),
                            "Release all",
                            &theme,
                            |_, cx| {
                                Self::send(Command::ReleaseAll, cx);
                            },
                        ))
                        .child(Self::action(
                            "pause",
                            Sign::Glyph(pause_icon),
                            pause_label,
                            &theme,
                            move |_, cx| {
                                Self::send(Command::SetPaused(!paused), cx);
                            },
                        ))
                        .child(hairline())
                        .child(Self::action(
                            "settings",
                            Sign::Glyph(glyph::SETTINGS),
                            "Settings…",
                            &theme,
                            |_, cx| {
                                cx.defer(|cx| {
                                    close(cx);
                                    super::open_settings(cx);
                                });
                            },
                        ))
                        .child(Self::action(
                            "quit",
                            Sign::Glyph(glyph::QUIT),
                            "Quit Latch",
                            &theme,
                            |_, cx| {
                                Live::get(cx).services.quit();
                            },
                        ))
                        // Fit the window to the content, keeping it by the tray, and
                        // carry it up while it arrives.
                        .child(
                            canvas(
                                move |bounds, window, cx| {
                                    let content = size(FLYOUT_WIDTH, bounds.size.height.ceil());
                                    let mut at = rise.get();
                                    let (away, rising) = at.now();
                                    let fits = fitted.get().is_some_and(|f| {
                                        (f.height - content.height).abs() < px(1.)
                                    });
                                    if rising {
                                        window.request_animation_frame();
                                    }
                                    // Less than a tenth of a px counts as no
                                    // move.
                                    let moved =
                                        (away - at.away).abs() > 0.1 || (!rising && at.away > 0.);
                                    if fits && !moved {
                                        rise.set(at);
                                        return;
                                    }
                                    at.away = away;
                                    rise.set(at);
                                    // Set now, so the frames before the fit runs ask
                                    // for it only once.
                                    fitted.set(Some(content));
                                    platform::fit_flyout(window, anchor, content, away, cx);
                                },
                                |_, (), _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        ),
                ),
            )
    }
}
