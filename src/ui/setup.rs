//! The setup and uninstall windows: Latch's own install flow, in its own
//! visual language rather than a stock installer's dialogs.
//!
//! Setup offers two ways in on its first page, Install (recommended) and
//! Run without installing (portable), then one page of options, then the
//! install itself, and ends with the mark's throw: the block drops into the
//! L's crook to show Latch in place. When someone opens a newer exe by hand,
//! setup shows one page instead, which upgrades the installed copy. Uninstall
//! mirrors setup and ends with the block lifting back out. These windows run
//! in their own short-lived gpui app, before the tray exists; what happens
//! after they close (starting the installed copy, deleting this exe) runs once
//! gpui has returned.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Bounds, Context, Div, FocusHandle, FontWeight,
    KeyDownEvent, PathPromptOptions, QuitMode, SharedString, TitlebarOptions, Window,
    WindowBackgroundAppearance, WindowBounds, WindowControlArea, WindowKind, WindowOptions, div,
    prelude::*, px, size,
};

use super::controls::{self, Tone};
use super::mark::{MarkState, mark_with};
use super::motion::{Arrival, Look, MotionExt as _, feel};
use super::theme::{Fonts, TITLEBAR, Theme, glyph, motion, size as type_size, space};
use super::{Throw, platform};
use crate::core::setup::megabytes;
use crate::win::event_access::{self, Outcome};
use crate::win::instance::{self, InstanceGuard};
use crate::win::setup::{self as win_setup, InstallChoices, Step};

/// The window's job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Install,
    /// Replace the older installed copy with this exe, keeping its choices.
    Upgrade,
    Uninstall,
}

/// How long a running Latch gets to release its game and quit.
const QUIT_WAIT: Duration = Duration::from_secs(10);
/// The progress page stays at least this long, so a fast install reads as
/// a step that happened rather than a flash.
const MIN_WORKING: Duration = motion::ms(750);
/// A beat between the last page arriving and the block moving, so the eye
/// lands on the mark first (Emil: choreograph, one lead at a time).
const THROW_DELAY: Duration = motion::ms(330);
/// Page content arrives in up to three parts: the heading, the text, the
/// controls, one after another on the first page. People see setup once, so
/// it may take a little longer than the settings window's motion (Jakub:
/// expressive motion for rare moments).
const ARRIVE: Duration = motion::ms(300);
const ARRIVE_STAGGER: Duration = motion::ms(90);
const ARRIVE_RISE: f32 = 8.;
/// The working page's bar sweeps once per this long, linearly: it shows
/// time passing, not progress, so no easing.
const SWEEP: Duration = motion::ms(1400);

/// What to do once the window has closed and gpui has returned.
#[derive(Debug, Default)]
enum Then {
    #[default]
    Nothing,
    /// Start this exe in the tray; `true` opens its settings too.
    Start(PathBuf, bool),
    /// Delete this exe once it has exited, then this folder if empty.
    RemoveSelf(Option<PathBuf>),
}

/// Show the setup or uninstall window and return when it closes. `asked`:
/// someone opened setup on purpose (`--setup`, or a newer exe), rather than a
/// first start offering it, so it opens even while another Latch runs.
pub fn run(mode: Mode, asked: bool) -> ExitCode {
    // Setup holds the single-instance mutex while its window shows: a second
    // double-click opens nothing, and the copy setup starts waits for it.
    let guard = instance::acquire(Duration::ZERO);
    if guard.is_none() && mode == Mode::Install && !asked {
        log::info!("setup: another Latch already runs; exiting");
        return ExitCode::SUCCESS;
    }
    let then = Arc::new(Mutex::new(Then::Nothing));
    let shared = Arc::clone(&then);
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            cx.set_global(Fonts::resolve(cx));
            cx.set_reduce_motion(platform::reduced_motion());
            cx.bind_keys([
                gpui::KeyBinding::new("tab", super::FocusNext, None),
                gpui::KeyBinding::new("shift-tab", super::FocusPrevious, None),
            ]);
            open(cx, mode, guard, shared);
        });
    let then = std::mem::take(&mut *then.lock().unwrap_or_else(PoisonError::into_inner));
    match then {
        Then::Nothing => {}
        Then::Start(exe, open_settings) => {
            if let Err(e) = win_setup::start(&exe, open_settings) {
                log::warn!("setup: {e}");
                return ExitCode::FAILURE;
            }
        }
        Then::RemoveSelf(dir) => {
            if let Err(e) = win_setup::remove_self_after_exit(dir.as_deref()) {
                log::warn!("uninstall: {e}");
            }
        }
    }
    ExitCode::SUCCESS
}

fn open(cx: &mut App, mode: Mode, guard: Option<InstanceGuard>, then: Arc<Mutex<Then>>) {
    let mica = platform::mica_supported();
    let title: SharedString = match mode {
        Mode::Install | Mode::Upgrade => "Latch setup".into(),
        Mode::Uninstall => "Uninstall Latch".into(),
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(560.), px(460.)),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some(title),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        focus: true,
        show: true,
        kind: WindowKind::Normal,
        is_movable: true,
        is_resizable: false,
        is_minimizable: true,
        window_background: if mica {
            WindowBackgroundAppearance::MicaBackdrop
        } else {
            WindowBackgroundAppearance::Opaque
        },
        app_id: Some("Archetypically.Latch".into()),
        ..Default::default()
    };
    let opened = cx.open_window(options, move |window, cx| {
        cx.new(|cx| SetupView::new(mode, mica, guard, then, window, cx))
    });
    cx.spawn(async move |cx| {
        if let Err(e) = opened.await {
            log::warn!("setup: could not open the window: {e}");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    /// Install or run portable; for an upgrade, the only page before it runs.
    Welcome,
    /// Folder, shortcuts, Start with Windows.
    Options,
    /// What uninstall removes, and two choices.
    Confirm,
    Working,
    Done,
}

/// A message from the worker thread.
enum Report {
    Step(Step),
    Installed(Result<PathBuf, String>, Option<InstanceGuard>),
    Uninstalled(Result<Option<PathBuf>, String>, Option<InstanceGuard>),
}

#[allow(clippy::struct_excessive_bools)] // independent switches on the pages
struct SetupView {
    mode: Mode,
    mica: bool,
    page: Page,
    /// Goes up on every page change, so each page's arrival plays once.
    generation: u64,
    /// The page came by going back.
    back: bool,
    choices: InstallChoices,
    /// The version an upgrade replaces.
    replaces: Option<String>,
    remove_data: bool,
    remove_access: bool,
    access_granted: bool,
    step: Option<Step>,
    error: Option<String>,
    /// Someone started uninstall from a copy other than the installed one, so
    /// it must not act: it would quit the running Latch and remove nothing.
    refused: bool,
    installed: Option<PathBuf>,
    started: Option<Instant>,
    guard: Option<InstanceGuard>,
    then: Arc<Mutex<Then>>,
    /// The block's drop on the last page.
    throw: Option<Throw>,
    focus: FocusHandle,
}

impl SetupView {
    fn new(
        mode: Mode,
        mica: bool,
        guard: Option<InstanceGuard>,
        then: Arc<Mutex<Then>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // Nothing closes the window while setup moves files. Closing the
        // install's last page starts Latch in the tray, as Close does.
        let view = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            let Some(view) = view.upgrade() else {
                return true;
            };
            let this = view.read(cx);
            if this.page == Page::Working {
                return false;
            }
            if this.page == Page::Done
                && let Some(exe) = this.installed.clone()
            {
                this.set_then(Then::Start(exe, false));
            }
            true
        });
        let access_granted = mode == Mode::Uninstall && event_access::granted();
        let refused = mode == Mode::Uninstall && !win_setup::is_installed_copy();
        Self {
            mode,
            mica,
            page: match mode {
                Mode::Install | Mode::Upgrade => Page::Welcome,
                Mode::Uninstall => Page::Confirm,
            },
            generation: 0,
            choices: InstallChoices::current(),
            replaces: win_setup::installed_version(),
            back: false,
            remove_data: false,
            remove_access: access_granted,
            access_granted,
            step: None,
            error: refused.then(|| {
                "Nothing to remove here. Uninstall Latch from Installed apps in Windows Settings."
                    .to_owned()
            }),
            refused,
            installed: None,
            started: None,
            guard,
            then,
            throw: None,
            focus,
        }
    }

    fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        self.back = page == Page::Welcome;
        self.page = page;
        self.generation = self.generation.wrapping_add(1);
        cx.notify();
    }

    fn set_then(&self, then: Then) {
        *self.then.lock().unwrap_or_else(PoisonError::into_inner) = then;
    }

    /// Write the portable marker and start this same exe, with settings
    /// open so the choice shows something.
    fn run_portable(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        win_setup::keep_portable();
        if let Ok(exe) = std::env::current_exe() {
            self.set_then(Then::Start(exe, true));
        }
        window.remove_window();
        cx.quit();
    }

    fn pick_folder(cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Install here".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = answer.await else {
                return;
            };
            let Some(picked) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let dir = install_dir_in(&picked);
                if let Some(problem) = win_setup::unusable_dir(&dir) {
                    this.error = Some(problem.to_owned());
                } else {
                    this.choices.dir = dir;
                    this.error = None;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_work(&mut self, cx: &mut Context<Self>) {
        if self.refused {
            return;
        }
        self.error = None;
        self.step = None;
        self.started = Some(Instant::now());
        self.go(Page::Working, cx);
        let (tx, rx) = async_channel::unbounded::<Report>();
        let guard = self.guard.take();
        let mode = self.mode;
        let choices = self.choices.clone();
        let (remove_data, remove_access) = (self.remove_data, self.remove_access);
        std::thread::spawn(move || {
            let progress = |step: Step| {
                let _ = tx.send_blocking(Report::Step(step));
            };
            let guard = guard.or_else(|| {
                progress(Step::Closing);
                instance::take_over(QUIT_WAIT)
            });
            let report = match mode {
                Mode::Install | Mode::Upgrade => {
                    let result = if guard.is_some() {
                        win_setup::install(&choices, &progress)
                    } else {
                        Err(STILL_RUNNING.to_owned())
                    };
                    Report::Installed(result, guard)
                }
                Mode::Uninstall => {
                    let result = if guard.is_some() {
                        uninstall(remove_data, remove_access, &progress)
                    } else {
                        Err(STILL_RUNNING.to_owned())
                    };
                    Report::Uninstalled(result, guard)
                }
            };
            let _ = tx.send_blocking(report);
        });
        cx.spawn(async move |this, cx| {
            while let Ok(report) = rx.recv().await {
                let finished = !matches!(report, Report::Step(_));
                if finished && let Ok(Some(started)) = this.read_with(cx, |this, _| this.started) {
                    let left = MIN_WORKING.saturating_sub(started.elapsed());
                    cx.background_executor().timer(left).await;
                }
                if this
                    .update(cx, |this, cx| this.on_report(report, cx))
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();
    }

    fn on_report(&mut self, report: Report, cx: &mut Context<Self>) {
        match report {
            Report::Step(step) => {
                self.step = Some(step);
                cx.notify();
            }
            Report::Installed(result, guard) => {
                self.guard = guard;
                match result {
                    Ok(exe) => {
                        log::info!("setup: installed {}", exe.display());
                        self.installed = Some(exe);
                        self.finish(true, cx);
                    }
                    Err(e) if self.mode == Mode::Upgrade => self.fail(e, Page::Welcome, cx),
                    Err(e) => self.fail(e, Page::Options, cx),
                }
            }
            Report::Uninstalled(result, guard) => {
                self.guard = guard;
                match result {
                    Ok(dir) => {
                        log::info!("uninstall: done");
                        // The exe goes once this window has closed.
                        self.set_then(Then::RemoveSelf(dir));
                        self.finish(false, cx);
                    }
                    Err(e) => self.fail(e, Page::Confirm, cx),
                }
            }
        }
    }

    fn fail(&mut self, error: String, page: Page, cx: &mut Context<Self>) {
        log::warn!("setup: {error}");
        self.error = Some(error);
        self.go(page, cx);
    }

    /// The last page, then, a beat later, the block moves: into the L's
    /// crook for an install, back out for an uninstall.
    fn finish(&mut self, engaged: bool, cx: &mut Context<Self>) {
        self.go(Page::Done, cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(THROW_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                this.throw = Some(Throw {
                    engaged,
                    generation: 1,
                    at: Some(Instant::now()),
                    from: if engaged { 0. } else { 1. },
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// Leave the install's last page: Latch starts in the tray either way,
    /// since the page says it runs there; Open Latch also opens settings.
    fn leave_installed(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(exe) = self.installed.clone() {
            self.set_then(Then::Start(exe, open));
        }
        window.remove_window();
        cx.quit();
    }

    fn close(window: &mut Window, cx: &mut App) {
        window.remove_window();
        cx.quit();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Enter on a focused control clicks it; the keys below work window-wide.
        if window.focused(cx).is_some_and(|f| f != self.focus) {
            if event.keystroke.key == "escape" {
                window.focus(&self.focus, cx);
            }
            return;
        }
        match (event.keystroke.key.as_str(), self.page) {
            ("enter", Page::Welcome) if self.mode == Mode::Upgrade => self.start_work(cx),
            ("enter", Page::Welcome) => self.go(Page::Options, cx),
            ("enter", Page::Options | Page::Confirm) => self.start_work(cx),
            ("enter" | "escape", Page::Done) if self.mode != Mode::Uninstall => {
                self.leave_installed(event.keystroke.key == "enter", window, cx);
            }
            ("escape", Page::Options) => self.go(Page::Welcome, cx),
            ("escape" | "enter", Page::Done) | ("escape", Page::Welcome | Page::Confirm) => {
                Self::close(window, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

const STILL_RUNNING: &str = "Latch still runs. Quit it from its tray icon, then try again.";

/// Uninstall: event access first, since removing it needs this exe.
fn uninstall(
    remove_data: bool,
    remove_access: bool,
    progress: &dyn Fn(Step),
) -> Result<Option<PathBuf>, String> {
    if remove_access {
        progress(Step::EventAccess);
        match event_access::run_step(crate::core::state::AccessStep::Remove) {
            Outcome::Done => {}
            Outcome::Cancelled => {
                return Err(
                    "No approval, so everything stays. Try again, or turn off Remove event access."
                        .to_owned(),
                );
            }
            Outcome::Failed(message) => return Err(message),
        }
    }
    win_setup::uninstall(remove_data, progress)
}

/// A picked folder gets a `Latch` folder inside it, as installers do,
/// unless it already has that name.
fn install_dir_in(picked: &Path) -> String {
    let named_latch = picked
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("latch"));
    let dir = if named_latch {
        picked.to_owned()
    } else {
        picked.join("Latch")
    };
    dir.to_string_lossy().into_owned()
}

// Drawing ------------------------------------------------------------------

impl SetupView {
    /// One part of a page arriving: it fades in and rises a few px. Going
    /// back, it comes from above instead. Plays once per page.
    fn arrive(&self, index: u32, part: Div) -> AnyElement {
        let rise = if self.back { -ARRIVE_RISE } else { ARRIVE_RISE };
        let arrival = Arrival::new(ARRIVE).from(0., rise);
        // Only the first page staggers. A later one replaces a full page, so
        // its parts come together and never leave that space empty.
        let arrival = if self.generation == 0 {
            arrival.after(ARRIVE_STAGGER * index)
        } else {
            arrival.dimmed()
        };
        part.arrive(("arrive", self.generation * 8 + u64::from(index)), arrival)
            .into_any_element()
    }

    fn heading(&self, title: &str, theme: &Theme, cx: &App) -> Div {
        // Installed reads as engaged. Until the last page's throw, the block
        // stays where the flow started: out for setup, in for uninstall.
        let state = MarkState {
            engaged: self
                .throw
                .map_or(self.mode == Mode::Uninstall, |throw| throw.engaged),
            attention: false,
        };
        let throw = self.throw.unwrap_or(Throw {
            engaged: state.engaged,
            generation: 0,
            at: None,
            from: 0.,
        });
        // The mark stands on every page, so only the first brings it in.
        let mark = mark_with("setup-mark", state, throw, 0, 40., theme, cx);
        let mark = if self.generation == 0 {
            let arrival = Arrival::new(ARRIVE).from(0., ARRIVE_RISE);
            div().child(mark).arrive("mark", arrival).into_any_element()
        } else {
            mark
        };
        div().flex().items_center().gap(px(16.)).child(mark).child(
            self.arrive(
                0,
                div()
                    .min_w_0()
                    .text_size(type_size::TITLE)
                    .line_height(px(28.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text)
                    .child(title.to_owned()),
            ),
        )
    }

    fn body(text: impl Into<SharedString>, theme: &Theme) -> Div {
        div()
            .text_size(type_size::BODY)
            .line_height(px(20.))
            .text_color(theme.text_secondary)
            .child(text.into())
    }

    /// What went wrong, if anything. It drops in like the ones in settings.
    fn problem(&self, theme: &Theme) -> Option<impl IntoElement> {
        let error = self.error.clone()?;
        let arrival = Arrival::new(motion::MICRO).from(0., -motion::SWAP_RISE);
        Some(controls::attention(error.clone(), theme).arrive(SharedString::from(error), arrival))
    }

    /// A large choice on the first page: a glyph, a label, a note.
    fn choice(
        id: &'static str,
        icon: &'static str,
        label: &'static str,
        note: &'static str,
        theme: &Theme,
        cx: &App,
    ) -> gpui::Stateful<Div> {
        let theme = *theme;
        div()
            .id(id)
            .role(gpui::Role::Button)
            .aria_label(label)
            .tab_index(0)
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(48.))
            .px(px(14.))
            .rounded(space::RADIUS_CONTROL)
            .border_1()
            .border_color(gpui::transparent_black())
            .cursor_pointer()
            .focus_visible(move |s| s.border_color(theme.focus))
            .child(feel(
                Look::fill(
                    gpui::transparent_black(),
                    theme.hover,
                    theme.pressed,
                    space::RADIUS_CONTROL,
                )
                .outline(theme.hairline, theme.control_border),
            ))
            .child(controls::icon(icon, cx).text_color(theme.text))
            .child(
                div()
                    .flex_1()
                    .text_size(type_size::BODY)
                    .line_height(px(20.))
                    .text_color(theme.text)
                    .child(label),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(type_size::SECONDARY)
                    .text_color(theme.text_secondary)
                    .child(note),
            )
    }

    fn render_welcome(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(self.heading("Install Latch", theme, cx))
            .child(self.arrive(
                1,
                Self::body(
                    "Turns on HDR and your Sonar preset when a game starts, and puts them back when \
                     it quits. Installs in your user folder, with no admin rights.",
                    theme,
                ),
            ))
            .child(
                self.arrive(
                    2,
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            Self::choice(
                                "install",
                                glyph::DOWNLOAD,
                                "Install",
                                "Recommended",
                                theme,
                                cx,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.go(Page::Options, cx))),
                        )
                        .child(
                            Self::choice(
                                "portable",
                                glyph::FOLDER,
                                "Run without installing",
                                "Portable",
                                theme,
                                cx,
                            )
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.run_portable(window, cx);
                                },
                            )),
                        )
                        .child(controls::secondary(
                            "Portable runs from its current folder, with no shortcuts.",
                            theme,
                        )),
                ),
            )
    }

    fn render_upgrade(&self, theme: &Theme, cx: &App) -> Div {
        let new = env!("CARGO_PKG_VERSION");
        let text = self.replaces.as_ref().map_or_else(
            || format!("Installs {new}. Your games and settings stay."),
            |old| format!("Replaces {old} with {new}. Your games and settings stay."),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(self.heading("Upgrade Latch", theme, cx))
            .child(self.arrive(1, Self::body(text, theme)))
            .children(self.problem(theme))
    }

    #[allow(clippy::too_many_lines)] // one page's element tree
    fn render_options(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let mono = Fonts::global(cx).mono.clone();
        let folder = div()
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
                            .text_size(type_size::BODY)
                            .line_height(px(20.))
                            .text_color(theme.text)
                            .child("Folder"),
                    )
                    .child(
                        div()
                            .truncate()
                            .font_family(mono)
                            .text_size(type_size::SECONDARY)
                            .line_height(px(16.))
                            .text_color(theme.text_secondary)
                            .child(self.choices.dir.clone())
                            .swap("dir", self.choices.dir.clone()),
                    ),
            )
            .child(
                controls::icon_button(
                    "folder",
                    glyph::BROWSE,
                    "Change…",
                    Tone::Quiet,
                    false,
                    theme,
                    cx,
                )
                .on_click(cx.listener(|_, _, _, cx| Self::pick_folder(cx))),
            );
        let toggle = |id: &'static str,
                      label: &'static str,
                      description: &'static str,
                      on: bool,
                      set: fn(&mut Self, bool),
                      cx: &mut Context<Self>| {
            controls::row(
                label,
                Some(description.into()),
                false,
                controls::switch(
                    id,
                    on,
                    false,
                    label,
                    theme,
                    cx,
                    std::rc::Rc::new(cx.listener(move |this, on: &bool, _, cx| {
                        set(this, *on);
                        cx.notify();
                    })),
                ),
                theme,
            )
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.heading("Install options", theme, cx))
            .child(
                self.arrive(
                    1,
                    div()
                        .flex()
                        .flex_col()
                        .child(folder)
                        .child(toggle(
                            "start-menu",
                            "Start menu shortcut",
                            "Find Latch in Start.",
                            self.choices.start_menu,
                            |this, on| this.choices.start_menu = on,
                            cx,
                        ))
                        .child(toggle(
                            "desktop",
                            "Desktop shortcut",
                            "Open Latch from the desktop.",
                            self.choices.desktop,
                            |this, on| this.choices.desktop = on,
                            cx,
                        ))
                        .child(toggle(
                            "autostart",
                            "Start with Windows",
                            "Opens in the tray at sign-in.",
                            self.choices.autostart,
                            |this, on| this.choices.autostart = on,
                            cx,
                        ))
                        .children(self.problem(theme).map(|p| div().pt(px(12.)).child(p))),
                ),
            )
    }

    fn render_confirm(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let mut choices = div().flex().flex_col().child(controls::row(
            "Delete settings and log",
            Some("Keep them to start with the same games next time.".into()),
            false,
            controls::switch(
                "remove-data",
                self.remove_data,
                false,
                "Delete settings and log",
                theme,
                cx,
                std::rc::Rc::new(cx.listener(|this, on: &bool, _, cx| {
                    this.remove_data = *on;
                    cx.notify();
                })),
            ),
            theme,
        ));
        if self.access_granted {
            choices = choices.child(controls::row(
                "Remove event access",
                Some("Undoes the admin step. Windows asks you to approve.".into()),
                false,
                controls::switch(
                    "remove-access",
                    self.remove_access,
                    false,
                    "Remove event access",
                    theme,
                    cx,
                    std::rc::Rc::new(cx.listener(|this, on: &bool, _, cx| {
                        this.remove_access = *on;
                        cx.notify();
                    })),
                ),
                theme,
            ));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(self.heading("Uninstall Latch", theme, cx))
            .child(self.arrive(
                1,
                Self::body(
                    "Puts HDR and Sonar back if a game runs, then removes latch.exe, its shortcuts \
                     and its Start with Windows entry.",
                    theme,
                ),
            ))
            .child(self.arrive(
                2,
                choices.children(self.problem(theme).map(|p| div().pt(px(12.)).child(p))),
            ))
    }

    fn render_working(&self, theme: &Theme, cx: &App) -> Div {
        let label = self.step.map_or(
            match self.mode {
                Mode::Install => "Installing…",
                Mode::Upgrade => "Upgrading…",
                Mode::Uninstall => "Uninstalling…",
            },
            Step::label,
        );
        let sweep = div()
            .absolute()
            .top_0()
            .h_full()
            .w(px(96.))
            .rounded_full()
            .bg(theme.text_secondary)
            .with_animation(
                "sweep",
                Animation::new(SWEEP).repeat(),
                // From fully left of the track to fully right: 96 + 384.
                |bar, t| bar.left(px(-96. + 480. * t)),
            );
        let title = match self.mode {
            Mode::Install => "Installing Latch",
            Mode::Upgrade => "Upgrading Latch",
            Mode::Uninstall => "Uninstalling Latch",
        };
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(self.heading(title, theme, cx))
            .child(
                self.arrive(
                    1,
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(Self::body(label, theme).swap("step", label))
                        .child(
                            div()
                                .relative()
                                .w(px(384.))
                                .h(px(2.))
                                .rounded_full()
                                .overflow_hidden()
                                .bg(theme.hairline)
                                .child(sweep),
                        ),
                ),
            )
    }

    fn render_done(&self, theme: &Theme, cx: &App) -> Div {
        let (title, text) = match self.mode {
            Mode::Install => (
                "Setup finished",
                "Look for the tray icon. Open it to choose your games.",
            ),
            Mode::Upgrade => ("Upgrade finished", "Look for the tray icon."),
            Mode::Uninstall => (
                "Uninstall finished",
                "Closing this window deletes latch.exe.",
            ),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(self.heading(title, theme, cx))
            .child(self.arrive(1, Self::body(text, theme)))
    }

    /// Buttons along the bottom, with the version on the left.
    fn render_footer(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let mut buttons = div().flex().items_center().gap(px(8.));
        let note: SharedString = match self.page {
            Page::Options => format!("Uses {}", megabytes(win_setup::exe_size())).into(),
            _ => format!("Latch {}", env!("CARGO_PKG_VERSION")).into(),
        };
        let plain = |id: &'static str, label: &'static str, tone| {
            controls::button(id, label, tone, false, theme)
        };
        let button = |id: &'static str, icon, label: &'static str, tone| {
            controls::icon_button(id, icon, label, tone, false, theme, cx)
        };
        match (self.page, self.mode) {
            (Page::Welcome, mode) => {
                buttons = buttons
                    .child(
                        plain("cancel", "Cancel", Tone::Quiet)
                            .on_click(|_, window, cx| Self::close(window, cx)),
                    )
                    .when(mode == Mode::Upgrade, |d| {
                        d.child(
                            button("go", glyph::DOWNLOAD, "Upgrade", Tone::Primary)
                                .on_click(cx.listener(|this, _, _, cx| this.start_work(cx))),
                        )
                    });
            }
            (Page::Options, _) => {
                buttons = buttons
                    .child(
                        button("back", glyph::BACK, "Back", Tone::Quiet)
                            .on_click(cx.listener(|this, _, _, cx| this.go(Page::Welcome, cx))),
                    )
                    .child(
                        button("go", glyph::DOWNLOAD, "Install", Tone::Primary)
                            .on_click(cx.listener(|this, _, _, cx| this.start_work(cx))),
                    );
            }
            (Page::Confirm, _) if self.refused => {
                buttons = buttons.child(
                    plain("close", "Close", Tone::Primary)
                        .on_click(|_, window, cx| Self::close(window, cx)),
                );
            }
            (Page::Confirm, _) => {
                buttons = buttons
                    .child(
                        plain("cancel", "Cancel", Tone::Quiet)
                            .on_click(|_, window, cx| Self::close(window, cx)),
                    )
                    .child(
                        button("go", glyph::REMOVE, "Uninstall", Tone::Danger)
                            .on_click(cx.listener(|this, _, _, cx| this.start_work(cx))),
                    );
            }
            (Page::Working, _) => {}
            (Page::Done, Mode::Install | Mode::Upgrade) => {
                buttons = buttons
                    .child(plain("close", "Close", Tone::Quiet).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.leave_installed(false, window, cx);
                        },
                    )))
                    .child(
                        button("open", glyph::OPEN, "Open Latch", Tone::Primary).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.leave_installed(true, window, cx);
                            }),
                        ),
                    );
            }
            (Page::Done, Mode::Uninstall) => {
                buttons = buttons.child(
                    plain("close", "Close", Tone::Primary)
                        .on_click(|_, window, cx| Self::close(window, cx)),
                );
            }
        }
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .h(px(64.))
            .px(space::WINDOW_PAD)
            .border_t_1()
            .border_color(theme.hairline)
            .child(controls::secondary(note, theme))
            .child(buttons)
    }

    fn render_titlebar(&self, theme: &Theme, window: &Window, cx: &App) -> Div {
        let theme = *theme;
        let icons = Fonts::global(cx).icons.clone();
        let title = match self.mode {
            Mode::Install | Mode::Upgrade => "Latch setup",
            Mode::Uninstall => "Uninstall Latch",
        };
        let working = self.page == Page::Working;
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .h(TITLEBAR)
            .w_full()
            .child(
                div()
                    .id("drag")
                    .flex()
                    .items_center()
                    .flex_1()
                    .h_full()
                    .pl(px(16.))
                    .window_control_area(WindowControlArea::Drag)
                    .text_size(type_size::SECONDARY)
                    .text_color(if window.is_window_active() {
                        theme.text
                    } else {
                        theme.text_secondary
                    })
                    .child(title),
            )
            .child(
                div()
                    .id("close")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(46.))
                    .h_full()
                    .font_family(icons)
                    .text_size(type_size::GLYPH)
                    .text_color(if working {
                        theme.text_disabled
                    } else {
                        theme.text
                    })
                    .when(!working, |d| {
                        d.window_control_area(WindowControlArea::Close)
                            .hover(move |s| s.bg(theme.close_hover).text_color(gpui::white()))
                    })
                    .child(glyph::CLOSE),
            )
    }
}

impl Render for SetupView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::new(window.appearance(), self.mica);
        let font = Fonts::global(cx).ui.clone();
        let page = match self.page {
            Page::Welcome if self.mode == Mode::Upgrade => self.render_upgrade(&theme, cx),
            Page::Welcome => self.render_welcome(&theme, cx),
            Page::Options => self.render_options(&theme, cx),
            Page::Confirm => self.render_confirm(&theme, cx),
            Page::Working => self.render_working(&theme, cx),
            Page::Done => self.render_done(&theme, cx),
        };
        div()
            .id("setup")
            .track_focus(&self.focus)
            .key_context("LatchSetup")
            .on_key_down(cx.listener(Self::on_key))
            .on_action(cx.listener(|_, _: &super::FocusNext, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &super::FocusPrevious, window, cx| {
                window.focus_prev(cx);
            }))
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.root_fill())
            .font_family(font)
            .text_size(type_size::BODY)
            .text_color(theme.text)
            .child(self.render_titlebar(&theme, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px(space::WINDOW_PAD)
                    .pt(px(16.))
                    .child(page),
            )
            .child(self.render_footer(&theme, cx))
    }
}
