//! The settings window: pages on the left, the selected page on the right,
//! the live state along the bottom.
//!
//! Every change saves at once. The window edits an in-memory [`Config`],
//! writes it with [`config::save`] (which keeps the file's comments), then
//! tells the runtime to reload. If the file changes on disk, the window
//! reloads it when it regains focus or when the runtime reports new state.

mod about;
mod add;

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Bounds, Context, Div, DragMoveEvent, ElementId,
    Entity, ExternalPaths, FocusHandle, Focusable as _, FontWeight, KeyDownEvent, MouseButton,
    Pixels, ScrollHandle, ScrollStrategy, SharedString, Subscription, Task, TitlebarOptions,
    UniformListScrollHandle, Window, WindowBackgroundAppearance, WindowBounds, WindowControlArea,
    WindowKind, WindowOptions, canvas, deferred, div, fill, point, prelude::*, px, relative, size,
};

use super::app_icon::{AppIcon, AppIcons};
use super::controls::{self, OnSelect, PickerItem, Tone};
use super::mark::{MarkState, mark};
use super::motion::{Arrival, Look, MotionExt as _, feel, fresh, glide, shake};
use super::platform;
use super::text_input::{Dropdown, Revert, TextInput, TextInputEvent};
use super::theme::{Fonts, RAIL_WIDTH, TITLEBAR, Theme, glyph, motion, size as type_size, space};
use super::{FocusNext, FocusPrevious, Live, Windows};
use crate::core::config::DetectionMode;
use crate::core::config::{self, Config, Game};
use crate::core::search::{self, Query};
use crate::core::state::{
    AccessStep, Command, Detection, Fallback, GrantStatus, IconState, Snapshot,
};
use crate::win::hdr::DisplayInfo;
use crate::win::{file_dialog, paths, setup as win_setup};

/// How long "Click again" waits for the second click on Remove.
const CONFIRM_FOR: Duration = motion::ms(4000);
/// The most rows a dropdown shows at once. The half row says there are more.
const PICKER_ROWS: f32 = 7.5;
/// An open dropdown stays this far from the window's edge.
const PICKER_EDGE: Pixels = px(8.);
/// Page Up and Page Down move this many rows in a dropdown.
const PICKER_PAGE: usize = 7;
/// Width of text fields and dropdowns on the right of a row.
const FIELD_WIDTH: f32 = 248.;
/// Width of a caption button (minimize, maximize, close), as Windows draws them.
const CAPTION_WIDTH: f32 = 46.;
/// How long "Saved" shows in the status bar after a change: it fades in
/// fast, holds, and fades out slowly, so it confirms without asking to be
/// read (Emil: exits may be slower when nothing waits on them).
const SAVED_FOR: Duration = motion::ms(2200);
/// A dragged game this close to the end of the games list scrolls it, at up
/// to [`PULL_MAX`] every [`PULL_EVERY`]: about ten rows a second.
const PULL_EDGE: Pixels = px(32.);
const PULL_MAX: Pixels = px(8.);
const PULL_EVERY: Duration = Duration::from_millis(16);
/// Under the rail's last page.
const RAIL_FOOT: Pixels = px(12.);
/// The status bar with one line of text.
const STATUS_BAR: Pixels = px(37.);
/// How far beside the rail a dragged game can wander and still be over it.
const DRAG_SLACK: f32 = 48.;

/// The rail's measures, in logical px. Rows glide to where these put them, so
/// they have to match what gpui draws, which rounds every length to device
/// pixels by itself.
#[derive(Debug, Clone, Copy)]
struct Rail {
    heading: f32,
    gap: f32,
    row: f32,
    /// A row with a note.
    noted: f32,
    divider: f32,
    /// Above the first row when there are no games to head.
    pad: f32,
}

impl Rail {
    const HEADING: Pixels = px(32.);
    const GAP: Pixels = px(2.);
    const ROW: Pixels = px(36.);
    const NOTED: Pixels = px(50.);
    const DIVIDER: Pixels = px(17.);
    const PAD: Pixels = px(8.);

    fn at(scale: f32) -> Self {
        // gpui rounds halves down.
        let drawn = |length: Pixels| (f32::from(length) * scale - 0.5).ceil() / scale;
        Self {
            heading: drawn(Self::HEADING),
            gap: drawn(Self::GAP),
            row: drawn(Self::ROW),
            noted: drawn(Self::NOTED),
            divider: drawn(Self::DIVIDER),
            pad: drawn(Self::PAD),
        }
    }

    /// How tall `game`'s row is.
    fn game(self, game: &Game) -> f32 {
        if game.display_name().eq_ignore_ascii_case(&game.exe) {
            self.row
        } else {
            self.noted
        }
    }
}

pub fn open(cx: &mut App) {
    open_with(cx, None);
}

/// Open on General, for the one-time event access note.
pub fn open_at_general(cx: &mut App) {
    open_with(cx, Some(Page::General));
}

fn open_with(cx: &mut App, start: Option<Page>) {
    let mica = Live::get(cx).mica;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(760.), px(560.)),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some("Latch settings".into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        focus: true,
        show: true,
        kind: WindowKind::Normal,
        is_movable: true,
        is_resizable: true,
        is_minimizable: true,
        window_min_size: Some(size(px(640.), px(440.))),
        window_background: if mica {
            WindowBackgroundAppearance::MicaBackdrop
        } else {
            WindowBackgroundAppearance::Opaque
        },
        app_id: Some("Archetypically.Latch".into()),
        ..Default::default()
    };
    cx.global_mut::<Windows>().settings_opening = true;
    let task = cx.open_window(options, |window, cx| {
        // Record the handle at once, so a second request brings this
        // window forward instead of opening another.
        let windows = cx.global_mut::<Windows>();
        windows.settings = window.window_handle().downcast();
        windows.settings_opening = false;
        cx.new(|cx| SettingsView::new(window, cx, start))
    });
    cx.spawn(async move |cx| {
        if let Err(e) = task.await {
            log::warn!("could not open the settings window: {e}");
            cx.update(|cx| cx.global_mut::<Windows>().settings_opening = false);
        }
    })
    .detach();
}

/// What the right pane shows.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Page {
    /// A game, by its key (the lowercased exe).
    Game(String),
    Add,
    Desktop,
    General,
    About,
}

/// The dropdowns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Picker {
    Monitor,
    Sonar,
    DesktopSonar,
}

impl Picker {
    const fn index(self) -> usize {
        match self {
            Self::Monitor => 0,
            Self::Sonar => 1,
            Self::DesktopSonar => 2,
        }
    }

    /// Its name for screen readers.
    const fn label(self) -> &'static str {
        match self {
            Self::Monitor => "Monitor",
            Self::Sonar => "Sonar Game preset",
            Self::DesktopSonar => "Desktop Sonar preset",
        }
    }
}

/// A slow list fetched on a background thread.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Load<T> {
    Loading,
    Ready(T),
    Failed(String),
}

/// Where a problem is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Name,
    Exe,
    Sonar,
    DesktopSonar,
    Add,
    /// The page as a whole.
    Page,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Problem {
    field: Field,
    message: String,
    /// How many times it was already on screen when it happened again.
    again: u32,
    at: Instant,
}

pub struct SettingsView {
    path: PathBuf,
    config: Result<Config, String>,
    /// The file's text as last read or written, to notice outside edits.
    disk_text: Option<String>,
    page: Page,
    /// The page's scroll position.
    scroll: ScrollHandle,
    problem: Option<Problem>,

    root_focus: FocusHandle,
    rail_focus: FocusHandle,
    /// The games list's scroll position.
    games_scroll: ScrollHandle,
    /// Whether the games overflow their list. The handle keeps its last limits
    /// once they fit again.
    games_overflow: Cell<bool>,
    /// Scrolls the games list while a dragged game is held near its top or
    /// bottom, by this much a frame.
    drag_pull: Pixels,
    drag_pull_task: Option<Task<()>>,
    name_input: Entity<TextInput>,
    exe_input: Entity<TextInput>,
    add_input: Entity<TextInput>,
    sonar_input: Entity<TextInput>,
    desktop_sonar_input: Entity<TextInput>,

    displays: Load<Vec<DisplayInfo>>,
    presets: Load<Vec<String>>,
    /// Add a game's search.
    search: add::Search,

    picker: Option<Picker>,
    /// The search field that covers the open dropdown's trigger, and what it
    /// holds.
    picker_input: Entity<TextInput>,
    picker_typed: String,
    /// The highlighted row, among those that fit what someone typed.
    highlight: usize,
    picker_scroll: UniformListScrollHandle,
    triggers: [FocusHandle; 3],
    /// Where each trigger sat in the last frame.
    trigger_bounds: [Rc<Cell<Bounds<Pixels>>>; 3],
    /// Counts dropdown openings, so each one fades in once.
    picker_generation: u64,
    /// The open dropdown came from the pointer; one opened from the keyboard
    /// shows at once, since keys repeat and the fade would only slow them.
    picker_fade: bool,
    /// The throw generation when the window opened; the status mark slides
    /// only for later changes.
    opened_throw: u64,

    /// The game waiting for its second click on Remove, and since when.
    confirm_remove: Option<(String, Instant)>,
    /// Counts Remove confirmations, so each one's countdown plays once.
    confirm_generation: u64,
    /// The file window that Browse opened is up.
    browsing: bool,
    /// Files dragged over the window: what a drop would do.
    file_drag: Option<FileDrag>,
    /// When the last change was saved, for "Saved" in the status bar, and
    /// a count so each one fades in once.
    saved: Option<(Instant, u64)>,
    /// A game just added to the rail and when, with a count, so its row slides
    /// in once.
    arrived: Option<(String, Instant, u64)>,
    /// Counts pages chosen with the pointer, so each arrives once, and the
    /// side the last one came from: -1 from above in the rail, 1 from below.
    turn: (u64, f32),
    /// When the pointer last changed the rail: its selection and rows then
    /// glide to their places. A key press or a reload moves them at once.
    glides: Option<Instant>,
    /// How tall the rail's inside was in the last frame.
    rail_height: Rc<Cell<Option<Pixels>>>,
    /// The game being dragged in the rail.
    drag: Option<RailDrag>,
    /// The game just let go of, on its way from the pointer to its row, and
    /// a count so each one settles once.
    settling: Option<Settling>,
    settle_generation: u64,
    _subscriptions: Vec<Subscription>,
}

/// Files dragged over the settings window, sorted by what a drop does.
#[derive(Debug, Clone)]
struct FileDrag {
    /// Exe names not in the list yet: a drop adds them.
    new: Vec<String>,
    /// Exe names already listed: a drop shows them.
    listed: Vec<String>,
    /// Files that are neither an .exe nor a shortcut to one.
    skipped: usize,
}

/// A game being dragged in the rail.
#[derive(Debug, Clone)]
struct GameDrag {
    key: String,
    name: SharedString,
    icon: AppIcon,
}

/// Where a dragged game would land.
#[derive(Debug, Clone)]
struct RailDrag {
    key: String,
    /// Where in the row the pointer took hold.
    grip: gpui::Point<gpui::Pixels>,
    /// The pointer, as last seen.
    at: gpui::Point<gpui::Pixels>,
    /// The list in the window, as of the last move.
    list: Bounds<gpui::Pixels>,
    /// Its place in the list if let go now.
    to: usize,
    rail: Rail,
}

/// A dropped game's row gliding from under the pointer into its place.
#[derive(Debug, Clone)]
struct Settling {
    key: String,
    at: Instant,
    generation: u64,
    /// How far from its place it was let go, in logical px.
    from: (f32, f32),
}

/// What follows the pointer while a game is dragged: the row, lifted.
struct GameDragView {
    name: SharedString,
    icon: AppIcon,
}

impl Render for GameDragView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = super::theme(window, cx);
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .w(RAIL_WIDTH - px(16.))
            .h(space::CONTROL + px(4.))
            .px(px(12.))
            .rounded(space::RADIUS_CONTROL)
            .border_1()
            .border_color(theme.hairline)
            .bg(theme.surface)
            .shadow(vec![gpui::BoxShadow {
                color: theme.shadow,
                offset: point(px(0.), px(6.)),
                blur_radius: px(16.),
                spread_radius: px(0.),
                inset: false,
            }])
            .font_family(Fonts::global(cx).ui.clone())
            .text_size(type_size::BODY)
            .line_height(px(20.))
            .text_color(theme.text)
            .child(self.icon.or_glyph(glyph::GAME, &theme, cx))
            .child(div().truncate().child(self.name.clone()))
    }
}

/// Capitalize the first letter and end with a period.
fn sentence(text: &str) -> String {
    let text = text.trim();
    let mut chars = text.chars();
    let mut out = chars
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().collect());
    out.push_str(chars.as_str());
    if !out.ends_with(['.', '!', '?', '…']) {
        out.push('.');
    }
    out
}

/// The config file's error as shown in the UI. The runtime publishes the
/// error's one-line summary (`line 3: expected a boolean`); the full parser
/// report goes to the log.
pub(super) fn config_error_line(error: &str) -> String {
    format!("Config file error: {}", error.trim())
}

/// `None` for blank text, else the trimmed text.
fn non_empty(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Turn what someone typed into an exe name: drop quotes and any folder,
/// and add `.exe` when there is no extension.
fn normalize_exe(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_matches('"').trim();
    let name = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed).trim();
    if name.is_empty() {
        return Err("Type the game's file name, like Overwatch.exe.".to_owned());
    }
    if name.contains('.') {
        Ok(name.to_owned())
    } else {
        Ok(format!("{name}.exe"))
    }
}

/// Where `exe` is, if `raw`, what someone typed for it, is a full path.
fn typed_path(raw: &str, exe: &str) -> Option<PathBuf> {
    let path = Path::new(raw.trim().trim_matches('"').trim());
    path.is_absolute().then(|| path.with_file_name(exe))
}

/// Find `current` among `items` (after the first, "none" entry), adding it
/// with `note` if the live list does not have it.
fn with_current(
    mut items: Vec<PickerItem>,
    current: Option<String>,
    note: &'static str,
) -> (Vec<PickerItem>, Option<usize>) {
    let Some(current) = current else {
        return (items, Some(0));
    };
    if let Some(index) = items
        .iter()
        .skip(1)
        .position(|item| item.label.eq_ignore_ascii_case(&current))
    {
        return (items, Some(index + 1));
    }
    items.push(PickerItem::new(current).note(note));
    let index = items.len() - 1;
    (items, Some(index))
}

/// HDR choice to segment index: don't change / restore, on, off.
const fn hdr_index(hdr: Option<bool>) -> usize {
    match hdr {
        None => 0,
        Some(true) => 1,
        Some(false) => 2,
    }
}

const fn hdr_choice(index: usize) -> Option<bool> {
    match index {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

impl SettingsView {
    #[allow(clippy::too_many_lines)] // one element tree; splitting it scatters the layout
    fn new(window: &mut Window, cx: &mut Context<Self>, start: Option<Page>) -> Self {
        let path = Live::get(cx).services.config_path();
        let config = config::load_or_create(&path).map_err(|e| sentence(&e.to_string()));
        let disk_text = fs::read_to_string(&path).ok();
        let page = match &config {
            Ok(_) if start.is_some() => start.unwrap_or(Page::General),
            Ok(c) => c.games.first().map_or(Page::Add, |g| Page::Game(g.key())),
            Err(_) => Page::General,
        };

        let name_input =
            cx.new(|cx| TextInput::new("Name", "Same as the file name", false, window, cx));
        let exe_input =
            cx.new(|cx| TextInput::new("Executable", "Overwatch.exe", true, window, cx));
        let dropdown = Self::search_dropdown(cx);
        let add_input = cx.new(|cx| {
            TextInput::new(
                "Find a game",
                "Search, or type a file name",
                false,
                window,
                cx,
            )
            .with_dropdown(glyph::SEARCH, dropdown)
        });
        let dropdown = Self::picker_dropdown(cx);
        let picker_input = cx.new(|cx| {
            TextInput::new("Search", "Search", false, window, cx)
                .with_dropdown(glyph::SEARCH, dropdown)
                .without_tab_stop()
        });
        let sonar_input =
            cx.new(|cx| TextInput::new("Sonar Game preset", "Don't change", false, window, cx));
        let desktop_sonar_input = cx.new(|cx| {
            TextInput::new(
                "Desktop Sonar preset",
                "Restore previous",
                false,
                window,
                cx,
            )
        });

        let mut subscriptions = vec![
            cx.observe_global_in::<Live>(window, |this, window, cx| {
                this.reload_if_changed(window, cx);
                cx.notify();
            }),
            cx.observe_global::<AppIcons>(|_, cx| cx.notify()),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.reload_if_changed(window, cx);
                }
            }),
            cx.observe_window_appearance(window, |_, _, cx| cx.notify()),
            cx.subscribe_in(&name_input, window, |this, _, event, window, cx| {
                if let TextInputEvent::Commit(text) = event {
                    let name = non_empty(text);
                    this.save_game(Field::Name, window, cx, |game| game.name = name);
                }
            }),
            cx.subscribe_in(&exe_input, window, |this, _, event, window, cx| {
                if let TextInputEvent::Commit(text) = event {
                    this.commit_exe(text, window, cx);
                }
            }),
            cx.subscribe_in(
                &add_input,
                window,
                |this, _, event, window, cx| match event {
                    TextInputEvent::Changed(text) => {
                        // Typing answers a problem with the last try.
                        if this.problem.as_ref().is_some_and(|p| p.field == Field::Add) {
                            this.problem = None;
                        }
                        this.search_typed(text, cx);
                    }
                    TextInputEvent::Submit(_) => this.search_entered(window, cx),
                    TextInputEvent::Commit(_) => {}
                },
            ),
            cx.subscribe_in(
                &picker_input,
                window,
                |this, _, event, window, cx| match event {
                    TextInputEvent::Changed(text) => {
                        text.clone_into(&mut this.picker_typed);
                        this.aim_picker();
                        cx.notify();
                    }
                    TextInputEvent::Submit(_) => this.pick(this.highlight, window, cx),
                    TextInputEvent::Commit(_) => {}
                },
            ),
            cx.subscribe_in(&sonar_input, window, |this, _, event, window, cx| {
                if let TextInputEvent::Commit(text) = event {
                    this.set_game_preset(non_empty(text), window, cx);
                }
            }),
            cx.subscribe_in(
                &desktop_sonar_input,
                window,
                |this, _, event, window, cx| {
                    if let TextInputEvent::Commit(text) = event {
                        this.set_desktop_preset(non_empty(text), window, cx);
                    }
                },
            ),
        ];

        // Closing the window does not blur the fields: save a pending edit.
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let _ = view.update(cx, |this, cx| this.save_pending_edits(window, cx));
            true
        });

        let root_focus = cx.focus_handle();
        window.focus(&root_focus, cx);
        let rail_focus = cx.focus_handle().tab_stop(true);
        // Its ring is on the selected row, which may be scrolled away.
        subscriptions.push(cx.on_focus(&rail_focus, window, |this, _, cx| {
            this.reveal_game();
            cx.notify();
        }));
        let search_focus = add_input.focus_handle(cx);
        // gpui sends focus events while it draws, and drops a redraw asked
        // for then, so the list opens and closes just after.
        let focus = search_focus.clone();
        subscriptions.push(cx.on_focus(&search_focus, window, move |_, window, cx| {
            let focus = focus.clone();
            cx.defer_in(window, move |this, window, cx| {
                if focus.is_focused(window) {
                    this.open_search(window, cx);
                }
            });
        }));
        let focus = search_focus.clone();
        subscriptions.push(cx.on_blur(&search_focus, window, move |_, window, cx| {
            let focus = focus.clone();
            cx.defer_in(window, move |this, window, cx| {
                if !focus.is_focused(window) {
                    this.close_search(cx);
                }
            });
        }));
        let picker_focus = picker_input.focus_handle(cx);
        let focus = picker_focus.clone();
        subscriptions.push(cx.on_blur(&picker_focus, window, move |_, window, cx| {
            let focus = focus.clone();
            cx.defer_in(window, move |this, window, cx| {
                if !focus.is_focused(window) {
                    this.picker = None;
                    cx.notify();
                }
            });
        }));
        let mut this = Self {
            path,
            config,
            disk_text,
            page,
            scroll: ScrollHandle::new(),
            problem: None,
            root_focus,
            rail_focus,
            games_scroll: ScrollHandle::new(),
            games_overflow: Cell::new(false),
            drag_pull: px(0.),
            drag_pull_task: None,
            name_input,
            exe_input,
            add_input,
            sonar_input,
            desktop_sonar_input,
            displays: Load::Loading,
            presets: Load::Loading,
            search: add::Search::default(),
            picker: None,
            highlight: 0,
            picker_input,
            picker_typed: String::new(),
            picker_scroll: UniformListScrollHandle::new(),
            triggers: [
                cx.focus_handle().tab_stop(true),
                cx.focus_handle().tab_stop(true),
                cx.focus_handle().tab_stop(true),
            ],
            trigger_bounds: Default::default(),
            picker_generation: 0,
            picker_fade: false,
            opened_throw: Live::get(cx).throw.generation,
            confirm_remove: None,
            confirm_generation: 0,
            browsing: false,
            file_drag: None,
            saved: None,
            arrived: None,
            turn: (0, 0.),
            glides: None,
            rail_height: Rc::default(),
            drag: None,
            settling: None,
            settle_generation: 0,
            _subscriptions: subscriptions,
        };
        this.sync_inputs(window, cx);
        this.load_displays(cx);
        this.load_presets(window, cx);
        if this.page == Page::Add {
            this.scan_games(cx);
            window.focus(&this.search_focus(cx), cx);
            // A new window sends no focus event for this.
            this.open_search(window, cx);
        }
        this
    }

    // Loading -------------------------------------------------------------

    fn load_displays(&mut self, cx: &mut Context<Self>) {
        self.displays = Load::Loading;
        let services = Live::get(cx).services.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { services.displays() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.displays = match result {
                    Ok(list) => Load::Ready(list),
                    Err(e) => {
                        log::debug!("settings: displays unavailable: {e}");
                        Load::Failed(sentence(&e))
                    }
                };
                if this.picker == Some(Picker::Monitor) {
                    this.aim_picker();
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_presets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.presets = Load::Loading;
        let services = Live::get(cx).services.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { services.sonar_presets() })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.presets = match result {
                    Ok(list) => Load::Ready(list),
                    Err(e) => {
                        log::debug!("settings: presets unavailable: {e}");
                        Load::Failed(sentence(&e))
                    }
                };
                if let Some(picker @ (Picker::Sonar | Picker::DesktopSonar)) = this.picker {
                    if matches!(this.presets, Load::Failed(_)) {
                        // A text field takes the dropdown's place.
                        this.picker = None;
                        window.focus(&this.preset_input(picker).focus_handle(cx), cx);
                    } else {
                        this.aim_picker();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // Config --------------------------------------------------------------

    /// Re-read the file if something else changed it.
    fn reload_if_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = fs::read_to_string(&self.path).ok();
        if text == self.disk_text {
            return;
        }
        log::debug!("settings: config changed on disk, reloading");
        self.glides = None;
        self.config = match &text {
            Some(text) => Config::parse(text).map_err(|e| sentence(&e.to_string())),
            None => config::load_or_create(&self.path).map_err(|e| sentence(&e.to_string())),
        };
        self.disk_text = text;
        if self.config.is_err() {
            self.show(Page::General);
        } else if let Page::Game(key) = &self.page
            && self.game(key).is_none()
        {
            self.show(
                self.games()
                    .first()
                    .map_or(Page::Add, |g| Page::Game(g.key())),
            );
        }
        self.sync_inputs(window, cx);
        cx.notify();
    }

    fn games(&self) -> &[Game] {
        self.config.as_ref().map_or(&[], |c| c.games.as_slice())
    }

    fn game(&self, key: &str) -> Option<&Game> {
        self.config.as_ref().ok()?.game(key)
    }

    fn selected_game(&self) -> Option<&Game> {
        match &self.page {
            Page::Game(key) => self.game(key),
            _ => None,
        }
    }

    fn set_problem(&mut self, field: Field, message: String, cx: &mut Context<Self>) {
        let again = self
            .problem
            .as_ref()
            .filter(|p| p.field == field && p.message == message)
            .map_or(0, |p| p.again.wrapping_add(1));
        self.problem = Some(Problem {
            field,
            message,
            again,
            at: Instant::now(),
        });
        cx.notify();
    }

    /// Apply `change` and save. On failure nothing changes and the error
    /// shows at `field`.
    fn save(
        &mut self,
        field: Field,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Config),
    ) -> bool {
        let Ok(current) = &self.config else {
            return false;
        };
        let mut next = current.clone();
        change(&mut next);
        if next == *current {
            self.problem = None;
            return true;
        }
        match config::save(&self.path, &next) {
            Ok(()) => {
                for game in &current.games {
                    let key = game.key();
                    if next.game(&key).is_none() {
                        AppIcons::forget(cx, &key);
                    }
                }
                self.config = Ok(next);
                self.disk_text = fs::read_to_string(&self.path).ok();
                self.problem = None;
                Live::get(cx).services.send(Command::ReloadConfig);
                self.note_saved(cx);
                cx.notify();
                true
            }
            Err(e) => {
                log::warn!("settings: could not save the config: {e}");
                self.set_problem(
                    field,
                    format!("Could not save. {}", sentence(&e.to_string())),
                    cx,
                );
                false
            }
        }
    }

    /// Change the selected game and save. On failure the fields show the
    /// saved values again.
    fn save_game(
        &mut self,
        field: Field,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Game),
    ) -> bool {
        let Page::Game(key) = self.page.clone() else {
            return false;
        };
        let saved = self.save(field, cx, |config| {
            if let Some(game) = config.games.iter_mut().find(|g| g.key() == key) {
                change(game);
            }
        });
        if !saved {
            self.sync_inputs(window, cx);
        }
        saved
    }

    /// Show "Saved" in the status bar. A save while it still shows keeps the
    /// one on screen instead of blinking it out and in again.
    fn note_saved(&mut self, cx: &mut Context<Self>) {
        let showing = self
            .saved
            .is_some_and(|(at, _)| at.elapsed() < SAVED_FOR.mul_f32(0.7));
        if showing {
            return;
        }
        let generation = self.saved.map_or(1, |(_, g)| g.wrapping_add(1));
        self.saved = Some((Instant::now(), generation));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVED_FOR).await;
            let _ = this.update(cx, |this, cx| {
                if this.saved.is_some_and(|(_, g)| g == generation) {
                    this.saved = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Put the config's values into the text fields, except one being
    /// edited right now.
    fn sync_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (name, exe, preset) = self.selected_game().map_or_else(Default::default, |g| {
            (
                g.name.clone().unwrap_or_default(),
                g.exe.clone(),
                g.sonar_preset.clone().unwrap_or_default(),
            )
        });
        let desktop = self
            .config
            .as_ref()
            .ok()
            .and_then(|c| c.desktop.sonar_preset.clone())
            .unwrap_or_default();
        for (input, text) in [
            (&self.name_input, name),
            (&self.exe_input, exe),
            (&self.sonar_input, preset),
            (&self.desktop_sonar_input, desktop),
        ] {
            input.update(cx, |input, cx| {
                if !input.is_editing(window) {
                    input.set_text(text, cx);
                }
            });
        }
    }

    // Edits ---------------------------------------------------------------

    fn commit_exe(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Page::Game(key) = self.page.clone() else {
            return;
        };
        let exe = match normalize_exe(text) {
            Ok(exe) => exe,
            Err(message) => {
                self.set_problem(Field::Exe, message, cx);
                self.sync_inputs(window, cx);
                return;
            }
        };
        let new_key = exe.to_lowercase();
        if new_key != key && self.game(&new_key).is_some() {
            self.set_problem(Field::Exe, format!("Another game already uses {exe}."), cx);
            self.sync_inputs(window, cx);
            return;
        }
        let stored = exe.clone();
        if self.save_game(Field::Exe, window, cx, |game| game.exe = stored) {
            if let Some(path) = typed_path(text, &exe) {
                AppIcons::learn(cx, &new_key, &path);
            }
            self.page = Page::Game(new_key);
            self.exe_input
                .update(cx, |input, cx| input.set_text(exe, cx));
        }
    }

    fn set_hdr(&mut self, hdr: Option<bool>, window: &mut Window, cx: &mut Context<Self>) {
        self.save_game(Field::Page, window, cx, |game| game.hdr = hdr);
    }

    fn set_game_preset(
        &mut self,
        preset: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_game(Field::Sonar, window, cx, |game| game.sonar_preset = preset);
    }

    fn set_desktop_preset(
        &mut self,
        preset: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.save(Field::DesktopSonar, cx, |c| c.desktop.sonar_preset = preset) {
            self.sync_inputs(window, cx);
        }
    }

    /// Add the game that runs as `exe`, a file name the list does not have,
    /// and show its page. `path` is where it is, if known.
    fn add_game(
        &mut self,
        exe: &str,
        path: Option<&Path>,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = exe.to_lowercase();
        let mut game = Game::new(exe);
        game.name = name;
        if self.save(Field::Add, cx, |c| c.games.push(game)) {
            if let Some(path) = path {
                AppIcons::learn(cx, &key, path);
            }
            self.clear_search(cx);
            if !window.last_input_was_keyboard() {
                self.arrive(&key);
            }
            self.select(Page::Game(key), window, cx);
        } else {
            // The problem shows where the list is.
            self.close_search(cx);
        }
    }

    fn arrive(&mut self, key: &str) {
        let generation = self
            .arrived
            .as_ref()
            .map_or(1, |(_, _, g)| g.wrapping_add(1));
        self.arrived = Some((key.to_owned(), Instant::now(), generation));
    }

    /// The exes in dragged files, by name: an `.exe`, or the exe a shortcut
    /// opens. The second number counts files that were neither.
    fn games_in(paths: &[PathBuf]) -> (Vec<(String, PathBuf)>, usize) {
        let mut exes: Vec<(String, PathBuf)> = Vec::new();
        let mut other = 0;
        for path in paths {
            let ext = |p: &Path| {
                p.extension()
                    .map(|e| e.to_string_lossy().to_ascii_lowercase())
            };
            let exe = match ext(path).as_deref() {
                Some("exe") => Some(path.clone()),
                Some("lnk") => win_setup::shortcut_target(path)
                    .filter(|target| ext(target).as_deref() == Some("exe")),
                _ => None,
            };
            match exe.and_then(|exe| Some((exe.file_name()?.to_string_lossy().into_owned(), exe))) {
                Some((name, exe)) if !exes.iter().any(|(e, _)| e.eq_ignore_ascii_case(&name)) => {
                    exes.push((name, exe));
                }
                Some(_) => {}
                None => other += 1,
            }
        }
        (exes, other)
    }

    /// Files dropped on the window or picked with Browse: add each game not
    /// listed yet, in one save, and show the last one.
    fn add_files(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        self.file_drag = None;
        cx.notify();
        if self.config.is_err() {
            return;
        }
        let (exes, _) = Self::games_in(paths);
        let fresh: Vec<String> = exes
            .iter()
            .map(|(exe, _)| exe)
            .filter(|exe| self.game(&exe.to_lowercase()).is_none())
            .cloned()
            .collect();
        let Some(last) = exes.last().map(|(exe, _)| exe.to_lowercase()) else {
            self.select(Page::Add, window, cx);
            self.set_problem(
                Field::Add,
                "Choose a game's .exe, or a shortcut to one.".to_owned(),
                cx,
            );
            return;
        };
        // Where this page shows a problem.
        let field = if self.page == Page::Add {
            Field::Add
        } else {
            Field::Page
        };
        let added = fresh.clone();
        if !fresh.is_empty()
            && !self.save(field, cx, move |c| {
                c.games.extend(added.into_iter().map(Game::new));
            })
        {
            return;
        }
        self.clear_search(cx);
        // Listed games too: dropping a game that moved finds its icon again.
        for (exe, path) in &exes {
            AppIcons::learn(cx, &exe.to_lowercase(), path);
        }
        let shown = fresh.last().map_or(last, |exe| exe.to_lowercase());
        if !fresh.is_empty() {
            self.arrive(&shown);
        }
        self.select(Page::Game(shown), window, cx);
    }

    /// Move a game to `to` in the list (the rail's order, and the file's).
    fn move_game(&mut self, key: &str, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(from) = self.games().iter().position(|g| g.key() == key) else {
            return;
        };
        let to = to.min(self.games().len().saturating_sub(1));
        if from == to {
            return;
        }
        if self.save(Field::Page, cx, |c| {
            let game = c.games.remove(from);
            c.games.insert(to, game);
        }) {
            self.glide_if_pointer(window);
            self.select(Page::Game(key.to_owned()), window, cx);
            // The page may not have changed, but the row has moved.
            self.reveal_game();
        }
    }

    /// The rail changed: with the pointer it glides there.
    fn glide_if_pointer(&mut self, window: &Window) {
        self.glides = (!window.last_input_was_keyboard()).then(Instant::now);
    }

    /// The games list's scroll position, which gpui applies only while the
    /// list scrolls.
    fn list_offset(&self) -> Pixels {
        self.games_scroll.offset().y
    }

    /// The pointer moved with a game in hand: the other rows make room where
    /// it would land. Near the games list's top or bottom the list also
    /// scrolls under it, faster the closer it gets.
    fn drag_game(
        &mut self,
        event: &DragMoveEvent<GameDrag>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The button came up where no release reached this window: another
        // app took the focus.
        if event.event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            cx.stop_active_drag(window);
            cx.notify();
            return;
        }
        let (at, list) = (event.event.position, event.bounds);
        if let Some(drag) = &mut self.drag {
            drag.at = at;
            drag.list = list;
        }
        self.aim_drag(cx);
        let past = (at.y - (list.bottom() - PULL_EDGE)).max(px(0.))
            - (list.top() + PULL_EDGE - at.y).max(px(0.));
        let resting = self.drag_pull == px(0.);
        self.drag_pull = PULL_MAX * (past / PULL_EDGE).clamp(-1., 1.);
        if self.drag_pull == px(0.) || !resting {
            return;
        }
        self.drag_pull_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PULL_EVERY).await;
                let pulling = this.update(cx, |this, cx| {
                    if !cx.has_active_drag() {
                        this.drag_pull = px(0.);
                    }
                    let end = if this.games_overflow.get() {
                        this.games_scroll.max_offset().y
                    } else {
                        px(0.)
                    };
                    let was = this.games_scroll.offset();
                    let y = (was.y - this.drag_pull).clamp(-end, px(0.));
                    if y != was.y {
                        this.games_scroll.set_offset(point(was.x, y));
                        this.aim_drag(cx);
                        cx.notify();
                    }
                    this.drag_pull != px(0.)
                });
                if !matches!(pulling, Ok(true)) {
                    break;
                }
            }
        }));
    }

    /// Work out where the dragged game would land: it takes another row's
    /// place once it covers half of it. Beside the rail it goes back to its
    /// own.
    fn aim_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = &self.drag else { return };
        let list = drag.list;
        let slack = px(DRAG_SLACK);
        let over = drag.at.x > list.left() - slack && drag.at.x < list.right() + slack;
        let to = if over {
            let mut top = f32::from(drag.at.y - drag.grip.y - list.top() - self.list_offset());
            self.games()
                .iter()
                .filter(|game| game.key() != drag.key)
                .take_while(|game| {
                    let height = drag.rail.game(game);
                    let passed = top > height / 2.;
                    top -= height + drag.rail.gap;
                    passed
                })
                .count()
        } else {
            self.games()
                .iter()
                .position(|g| g.key() == drag.key)
                .unwrap_or_default()
        };
        if to != drag.to
            && let Some(drag) = &mut self.drag
        {
            drag.to = to;
            cx.notify();
        }
    }

    /// Let go, anywhere: the rows already show where the game lands. Its row
    /// glides there from the pointer.
    fn drop_game(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else { return };
        cx.notify();
        if !cx.has_active_drag() {
            return;
        }
        let let_go = window.mouse_position()
            - drag.grip
            - drag.list.origin
            - point(px(0.), self.list_offset());
        self.move_game(&drag.key, drag.to, window, cx);
        self.glides = Some(Instant::now());
        let top: f32 = self
            .games()
            .iter()
            .take_while(|game| game.key() != drag.key)
            .map(|game| drag.rail.game(game) + drag.rail.gap)
            .sum();
        if drag.list == Bounds::default() {
            return;
        }
        self.settle_generation = self.settle_generation.wrapping_add(1);
        self.settling = Some(Settling {
            key: drag.key,
            at: Instant::now(),
            generation: self.settle_generation,
            from: (f32::from(let_go.x), f32::from(let_go.y) - top),
        });
    }

    /// How much of the games list shows and where, as a thin line in the
    /// rail's margin, while some of it stays `hidden`.
    fn games_scrollbar(&self, hidden: Pixels, theme: &Theme) -> impl IntoElement {
        let scroll = self.games_scroll.clone();
        let ink = theme.text_disabled;
        canvas(
            |_, _, _| (),
            move |list, (), window, _| {
                let shown = list.size.height;
                let length = (shown * (shown / (shown + hidden))).max(px(24.));
                let top = (shown - length) * (-scroll.offset().y / hidden).clamp(0., 1.);
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(list.right() + px(3.), list.top() + top),
                            size(px(2.), length),
                        ),
                        ink,
                    )
                    .corner_radii(px(1.)),
                );
            },
        )
        .absolute()
        .inset_0()
    }

    fn remove_game(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Page::Game(key) = self.page.clone() else {
            return;
        };
        let confirmed = self
            .confirm_remove
            .as_ref()
            .is_some_and(|(k, at)| *k == key && at.elapsed() < CONFIRM_FOR);
        if !confirmed {
            self.confirm_remove = Some((key, Instant::now()));
            self.confirm_generation = self.confirm_generation.wrapping_add(1);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(CONFIRM_FOR).await;
                let _ = this.update(cx, |this, cx| {
                    if this
                        .confirm_remove
                        .as_ref()
                        .is_some_and(|(_, at)| at.elapsed() >= CONFIRM_FOR)
                    {
                        this.confirm_remove = None;
                        cx.notify();
                    }
                });
            })
            .detach();
            cx.notify();
            return;
        }
        self.confirm_remove = None;
        let position = self.games().iter().position(|g| g.key() == key);
        if self.save(Field::Page, cx, |c| c.games.retain(|g| g.key() != key)) {
            let games = self.games();
            let next = position
                .and_then(|i| games.get(i).or_else(|| games.last()))
                .map_or(Page::Add, |g| Page::Game(g.key()));
            self.select(next, window, cx);
            window.focus(&self.rail_focus, cx);
        }
    }

    /// Save what is typed but not yet committed, for the page shown now.
    /// A field commits on blur, but blur arrives after a rail click has
    /// already changed the page, which would save the text to the wrong game.
    fn save_pending_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let take = |input: &Entity<TextInput>, cx: &mut Context<Self>| {
            input.update(cx, |input, _| input.take_edit())
        };
        if let Some(text) = take(&self.name_input, cx) {
            let name = non_empty(&text);
            self.save_game(Field::Name, window, cx, |game| game.name = name);
        }
        if let Some(text) = take(&self.exe_input, cx) {
            self.commit_exe(&text, window, cx);
        }
        if let Some(text) = take(&self.sonar_input, cx) {
            self.set_game_preset(non_empty(&text), window, cx);
        }
        if let Some(text) = take(&self.desktop_sonar_input, cx) {
            self.set_desktop_preset(non_empty(&text), window, cx);
        }
    }

    /// Bring General forward (the one-time event access note is there).
    pub(super) fn show_general(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.select(Page::General, window, cx);
    }

    /// Put `page` in the right pane, from its top.
    fn show(&mut self, page: Page) {
        if self.page != page {
            self.page = page;
            self.scroll.set_offset(point(px(0.), px(0.)));
            self.reveal_game();
        }
    }

    /// Scroll the games list until the selected game's row shows.
    fn reveal_game(&self) {
        if let Page::Game(key) = &self.page
            && let Some(at) = self.games().iter().position(|g| g.key() == *key)
        {
            self.games_scroll.scroll_to_item(at);
        }
    }

    fn select(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == page {
            return;
        }
        self.save_pending_edits(window, cx);
        if self.page == Page::Add {
            self.clear_search(cx);
        }
        if page == Page::Add {
            self.scan_games(cx);
        }
        // Chosen with the pointer, the page comes from its side of the rail.
        // Arrow keys step through pages quickly, so there it is just there.
        self.glide_if_pointer(window);
        if self.glides.is_some() {
            let pages = self.rail_pages();
            let index = |page: &Page| pages.iter().position(|p| p == page);
            let from = match (index(&self.page), index(&page)) {
                (Some(old), Some(new)) if new < old => -1.,
                (Some(_), Some(_)) => 1.,
                // The page on screen was removed: this one takes its place.
                _ => 0.,
            };
            self.turn = (self.turn.0.wrapping_add(1), from);
        }
        self.show(page);
        self.problem = None;
        self.picker = None;
        self.confirm_remove = None;
        self.sync_inputs(window, cx);
        cx.notify();
    }

    // Rail ----------------------------------------------------------------

    /// The pages in rail order, for arrow keys.
    fn rail_pages(&self) -> Vec<Page> {
        let mut pages: Vec<Page> = self.games().iter().map(|g| Page::Game(g.key())).collect();
        pages.extend([Page::Add, Page::Desktop, Page::General, Page::About]);
        pages
    }

    fn on_rail_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Alt+Up and Alt+Down move the selected game: the keyboard's way to
        // do what dragging a row does.
        if event.keystroke.modifiers.alt
            && let Page::Game(key) = self.page.clone()
            && let Some(at) = self.games().iter().position(|g| g.key() == key)
        {
            let to = match event.keystroke.key.as_str() {
                "up" => at.checked_sub(1),
                "down" => Some(at + 1),
                _ => None,
            };
            if let Some(to) = to {
                cx.stop_propagation();
                self.move_game(&key, to, window, cx);
                return;
            }
        }
        let pages = self.rail_pages();
        let last = pages.len() - 1;
        let current = pages.iter().position(|p| *p == self.page).unwrap_or(0);
        let next = match event.keystroke.key.as_str() {
            "down" => (current + 1).min(last),
            "up" => current.saturating_sub(1),
            "home" => 0,
            "end" => last,
            _ => return,
        };
        cx.stop_propagation();
        if let Some(page) = pages.into_iter().nth(next) {
            self.select(page, window, cx);
        }
    }

    #[allow(clippy::too_many_arguments)] // one call site per rail entry; a struct would only rename them
    fn rail_item(
        &self,
        id: SharedString,
        page: Page,
        icon: AnyElement,
        label: SharedString,
        note: Option<SharedString>,
        dot: bool,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let theme = *theme;
        let selected = self.page == page;
        let ring =
            selected && self.rail_focus.is_focused(window) && window.last_input_was_keyboard();
        let mono = Fonts::global(cx).mono.clone();
        let aria: SharedString = if dot {
            format!("{label}, engaged").into()
        } else {
            label.clone()
        };
        div()
            .id(id)
            .role(gpui::Role::Tab)
            .aria_label(aria)
            .aria_selected(selected)
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(12.))
            .h(if note.is_some() {
                Rail::NOTED
            } else {
                Rail::ROW
            })
            .px(px(12.))
            .rounded(space::RADIUS_CONTROL)
            .border_1()
            .border_color(if ring {
                theme.focus
            } else {
                gpui::transparent_black()
            })
            .cursor_pointer()
            // The selection is drawn once, behind the rows, and glides from
            // one to the next (see `render_rail`).
            .child(feel(Look::fill(
                gpui::transparent_black(),
                if selected {
                    gpui::transparent_black()
                } else {
                    theme.hover
                },
                theme.pressed,
                space::RADIUS_CONTROL,
            )))
            .child(icon)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(type_size::BODY)
                            .line_height(px(20.))
                            .text_color(theme.text)
                            .when(selected, |d| d.font_weight(FontWeight::MEDIUM))
                            .child(label),
                    )
                    .when_some(note, |d, note| {
                        d.child(
                            div()
                                .truncate()
                                .font_family(mono)
                                .text_size(type_size::SECONDARY)
                                .line_height(px(16.))
                                .text_color(theme.text_secondary)
                                .child(note),
                        )
                    }),
            )
            .when(dot, |d| {
                let dot = controls::engaged_dot(theme.brass);
                d.child(self.with_throw(dot, "dot", cx))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select(page.clone(), window, cx);
                // Someone who opens Add a game means to search. Arrow keys
                // passing it leave the focus in the rail.
                let focus = if page == Page::Add {
                    this.search_focus(cx)
                } else {
                    this.rail_focus.clone()
                };
                window.focus(&focus, cx);
            }))
    }

    /// `element` appears because a game just engaged: it fades in as the
    /// block lands. Shown for any other reason, it is simply there.
    fn with_throw(&self, element: Div, id: &'static str, cx: &App) -> AnyElement {
        let throw = Live::get(cx).throw;
        let fresh = throw.generation != self.opened_throw
            && throw.at.is_some_and(|at| at.elapsed() < motion::INTENT);
        if fresh {
            let arrival = Arrival::new(motion::MICRO).after(motion::WITH_THROW);
            element
                .arrive((id, throw.generation), arrival)
                .into_any_element()
        } else {
            element.into_any_element()
        }
    }

    /// Put a rail row at `top`, its place in px from the rail's first row.
    /// When its place changes (a game added, removed or dragged past it) it
    /// glides there from where it is.
    fn place(row: impl IntoElement, key: String, top: f32, moves: bool) -> impl IntoElement {
        div().flex_shrink_0().child(row).with_spring(
            ElementId::Name(key.into()),
            glide(px(top), moves),
            move |row, at| row.relative().top(at - px(top)),
        )
    }

    /// One fill for the selected page (Jakub: a tab indicator travels
    /// between tabs). It carries the eye from the old page to the new one.
    ///
    /// `top` counts as if every game showed. While `hidden` px of the games do
    /// not, they scroll and the pages under them do not, so the fill is
    /// painted where its row is right now, and a game scrolled out of the list
    /// takes its fill with it. `games` holds where the last game's row and the
    /// first page after the games start, if there are games.
    fn selection(
        &self,
        (top, height): (f32, f32),
        games: Option<(f32, f32)>,
        hidden: f32,
        moves: bool,
        theme: &Theme,
    ) -> impl IntoElement {
        let scroll = self.games_scroll.clone();
        let ink = theme.selected;
        let paint = move |top: f32, height: f32| {
            let scroll = scroll.clone();
            canvas(
                |_, _, _| (),
                move |rail, (), window, _| {
                    // 0 in the list, 1 past it, and between the two on the way.
                    let out = games.map_or(1., |(last, after)| {
                        ((top - last) / (after - last)).clamp(0., 1.)
                    });
                    let (shift, mask) = if hidden > 0. {
                        let offset = f32::from(scroll.offset().y);
                        let mask = if out > 0. { rail } else { scroll.bounds() };
                        (offset + (-hidden - offset) * out, mask)
                    } else {
                        (0., rail)
                    };
                    let row = Bounds::new(
                        point(rail.left(), rail.top() + px(top + shift)),
                        size(rail.size.width, px(height)),
                    );
                    window.with_content_mask(Some(gpui::ContentMask { bounds: mask }), |window| {
                        window.paint_quad(fill(row, ink).corner_radii(space::RADIUS_CONTROL));
                    });
                },
            )
            .absolute()
            .inset_0()
        };
        div().absolute().inset_0().with_spring(
            "selected-height",
            glide(height, moves),
            move |d, height| {
                let paint = paint.clone();
                d.child(div().absolute().inset_0().with_spring(
                    "selected-top",
                    glide(top, moves),
                    move |d, top| d.child(paint(top, height)),
                ))
            },
        )
    }

    /// Notes how tall the rail's inside is, for the next frame, and catches
    /// the release of a dragged game wherever the pointer is by then.
    fn watch_rail(&self, cx: &Context<Self>) -> impl IntoElement {
        let seen = self.rail_height.clone();
        let view = cx.weak_entity();
        canvas(
            |_, _, _| (),
            move |rail, (), window, _| {
                if seen.replace(Some(rail.size.height)) != Some(rail.size.height) {
                    window.request_animation_frame();
                }
                window.on_mouse_event(move |event: &gpui::MouseUpEvent, phase, window, cx| {
                    if phase == gpui::DispatchPhase::Capture && event.button == MouseButton::Left {
                        let _ = view.update(cx, |this, cx| this.drop_game(window, cx));
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }

    #[allow(clippy::too_many_lines)] // one element tree; splitting it scatters the layout
    fn render_rail(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_key = Live::get(cx)
            .snapshot
            .active
            .as_ref()
            .map(|a| a.key.clone());
        let heading = |text: &'static str| {
            div()
                .flex_shrink_0()
                .h(Rail::HEADING)
                .px(px(12.))
                .pt(px(12.))
                .text_size(type_size::SECONDARY)
                .line_height(px(16.))
                .text_color(theme.text_secondary)
                .child(text)
        };
        // While a game is dragged the rows stand as they would if it were
        // let go now.
        let drag = self.drag.as_ref().filter(|_| cx.has_active_drag());
        let mut games: Vec<&Game> = self.games().iter().collect();
        if let Some(drag) = drag
            && let Some(from) = games.iter().position(|g| g.key() == drag.key)
        {
            let game = games.remove(from);
            games.insert(drag.to.min(games.len()), game);
        }
        let glides = self.glides.is_some_and(fresh);
        let moves = glides || drag.is_some();
        let rail = Rail::at(window.scale_factor());

        // Every row's place, as if the whole list showed.
        let config_ok = self.config.is_ok();
        let above = rail.heading + rail.gap;
        let mut top = 0.;
        let mut last_top = 0.;
        let mut selected = None;
        let mut rows = Vec::with_capacity(games.len());
        for game in games {
            let key = game.key();
            let height = rail.game(game);
            if self.page == Page::Game(key.clone()) {
                selected = Some((above + top, height));
            }
            let settles = self
                .settling
                .as_ref()
                .is_some_and(|s| s.key == key && fresh(s.at));
            rows.push(Self::place(
                self.game_row(game, active_key.as_deref() == Some(&key), theme, window, cx),
                format!("place-{key}"),
                top,
                // A dropped row comes from the pointer instead.
                moves && !settles,
            ));
            last_top = top;
            top += height + rail.gap;
        }
        let any_games = !rows.is_empty();
        // What does not fit is hidden, and the games then scroll.
        let below = 4. * (rail.row + rail.gap) + rail.divider;
        let room = self
            .rail_height
            .get()
            .unwrap_or_else(|| window.viewport_size().height - TITLEBAR - STATUS_BAR - RAIL_FOOT);
        let hidden = if any_games {
            (above + top + below - f32::from(room)).max(0.)
        } else {
            0.
        };
        // Less than a pixel over still fits.
        let hidden = if hidden < 1. { 0. } else { hidden };
        let scrolls = hidden > 0.;
        self.games_overflow.set(scrolls);
        if !scrolls {
            self.games_scroll.set_offset(point(px(0.), px(0.)));
        }
        let after = above + top;
        let mut top = if config_ok { after } else { rail.pad };
        let mut fixed = |page: Page, glyph, label: &'static str, cx: &mut Context<Self>| {
            if self.page == page {
                selected = Some((top, rail.row));
            }
            let row = self.rail_item(
                label.into(),
                page,
                controls::icon(glyph, cx).into_any_element(),
                label.into(),
                None,
                false,
                theme,
                window,
                cx,
            );
            // While the games scroll, a new one hides more of them and moves
            // nothing under them.
            let place = if scrolls { top - hidden } else { top };
            let row = Self::place(row, format!("place-{label}"), place, moves && !scrolls);
            top += rail.row + rail.gap;
            if label == "Add a game" {
                top += rail.divider + rail.gap;
            }
            row
        };
        let pages = config_ok.then(|| {
            (
                fixed(Page::Add, glyph::ADD, "Add a game", cx),
                fixed(Page::Desktop, glyph::DESKTOP, "Desktop", cx),
            )
        });
        let general = fixed(Page::General, glyph::SETTINGS, "General", cx);
        let about = fixed(Page::About, glyph::INFO, "About", cx);
        let selection = selected.map(|row| {
            let games = any_games.then_some((above + last_top, after));
            self.selection(row, games, hidden, moves, theme)
        });

        div()
            .id("rail")
            .track_focus(&self.rail_focus)
            .role(gpui::Role::TabList)
            .aria_label("Pages")
            .on_key_down(cx.listener(Self::on_rail_key))
            .flex_shrink_0()
            .w(RAIL_WIDTH)
            .h_full()
            .px(px(8.))
            .pb(RAIL_FOOT)
            .border_r_1()
            .border_color(theme.hairline)
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .h_full()
                    .gap(Rail::GAP)
                    .child(self.watch_rail(cx))
                    .children(selection)
                    .when_some(pages, |d, (add, desktop)| {
                        // Only the games scroll, so the other pages stay in
                        // reach however long the list gets.
                        let list = div()
                            .id("games")
                            .flex()
                            .flex_col()
                            .gap(Rail::GAP)
                            .min_h_0()
                            // A list that fits clips nothing, so rows can
                            // glide past its edges.
                            .when(scrolls, |d| {
                                d.overflow_y_scroll().track_scroll(&self.games_scroll)
                            })
                            .on_drag_move(cx.listener(|this, event, window, cx| {
                                this.drag_game(event, window, cx);
                            }))
                            .children(rows);
                        d.child(heading("Games"))
                            .when(any_games, |d| {
                                d.child(
                                    div()
                                        .relative()
                                        .flex()
                                        .flex_col()
                                        .min_h_0()
                                        .child(list)
                                        .when(scrolls, |d| {
                                            d.child(self.games_scrollbar(px(hidden), theme))
                                        }),
                                )
                            })
                            .child(add)
                            .child(
                                div()
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .h(Rail::DIVIDER)
                                    .px(px(12.))
                                    .child(div().w_full().h(px(1.)).bg(theme.hairline)),
                            )
                            .child(desktop)
                    })
                    .when(!config_ok, |d| d.pt(Rail::PAD))
                    .child(general)
                    .child(about),
            )
    }

    /// A game's row in the rail: click to open it, drag to move it.
    fn game_row(
        &self,
        game: &Game,
        engaged: bool,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = game.key();
        let name: SharedString = game.display_name().to_owned().into();
        let note = (!name.eq_ignore_ascii_case(&game.exe)).then(|| game.exe.clone().into());
        let dragged = cx.has_active_drag() && self.drag.as_ref().is_some_and(|d| d.key == key);
        let icon = AppIcons::game(&key, window, cx);
        let grab = GameDrag {
            key: key.clone(),
            name: name.clone(),
            icon: icon.clone(),
        };
        let view = cx.entity().downgrade();
        let row = self
            .rail_item(
                format!("rail-{key}").into(),
                Page::Game(key.clone()),
                icon.or_glyph(glyph::GAME, theme, cx),
                name,
                note,
                engaged,
                theme,
                window,
                cx,
            )
            // The row in hand follows the pointer; this one marks where it
            // would land.
            .when(dragged, |d| d.opacity(0.35))
            .on_drag(grab, move |grab, grip, window, cx| {
                let at = window.mouse_position();
                let rail = Rail::at(window.scale_factor());
                let _ = view.update(cx, |this, cx| {
                    let to = this.games().iter().position(|g| g.key() == grab.key);
                    this.drag = Some(RailDrag {
                        key: grab.key.clone(),
                        grip,
                        at,
                        list: Bounds::default(),
                        to: to.unwrap_or_default(),
                        rail,
                    });
                    cx.notify();
                });
                cx.new(|_| GameDragView {
                    name: grab.name.clone(),
                    icon: grab.icon.clone(),
                })
            });
        if let Some(settling) = self
            .settling
            .as_ref()
            .filter(|s| s.key == key && fresh(s.at))
        {
            let (x, y) = settling.from;
            row.with_spring(
                ("settle", settling.generation),
                gpui::SpringAnimation::new(motion::GLIDE)
                    .to(gpui::AnimationPhase(0.))
                    .from(gpui::AnimationPhase(1.)),
                move |row, away| row.relative().left(px(x * away.0)).top(px(y * away.0)),
            )
            .into_any_element()
        } else if let Some((_, _, generation)) = self
            .arrived
            .as_ref()
            .filter(|(k, at, _)| *k == key && fresh(*at))
        {
            // Just added: it fades in and slides a few px from the left, so
            // the eye finds it.
            let arrival = Arrival::new(motion::ROW).from(-motion::ROW_TRAVEL, 0.);
            row.arrive(("arrived", *generation), arrival)
                .into_any_element()
        } else {
            row.into_any_element()
        }
    }

    // Pickers -------------------------------------------------------------

    fn picker_items(&self, picker: Picker) -> (Vec<PickerItem>, Option<usize>) {
        match picker {
            Picker::Monitor => {
                let current = self.selected_game().and_then(|g| g.monitor.clone());
                let mut items = vec![PickerItem::new("Every HDR display")];
                if let Load::Ready(displays) = &self.displays {
                    items.extend(displays.iter().map(|d| {
                        let item = PickerItem::new(d.name.clone());
                        if d.hdr_supported {
                            item
                        } else {
                            item.note("No HDR")
                        }
                    }));
                }
                with_current(items, current, "Not connected")
            }
            Picker::Sonar => {
                let current = self.selected_game().and_then(|g| g.sonar_preset.clone());
                self.preset_items("Don't change", current)
            }
            Picker::DesktopSonar => {
                let current = self
                    .config
                    .as_ref()
                    .ok()
                    .and_then(|c| c.desktop.sonar_preset.clone());
                self.preset_items("Restore previous", current)
            }
        }
    }

    fn preset_items(
        &self,
        none: &'static str,
        current: Option<String>,
    ) -> (Vec<PickerItem>, Option<usize>) {
        let mut items = vec![PickerItem::new(none)];
        if let Load::Ready(presets) = &self.presets {
            items.extend(presets.iter().cloned().map(PickerItem::new));
        }
        with_current(items, current, "Not in GG")
    }

    /// The rows of an open dropdown: what fits the search, by index in
    /// `items`, best first.
    fn picker_rows(&self, items: &[PickerItem]) -> Vec<usize> {
        search::matches(&Query::new(&self.picker_typed), items, |query, item| {
            query.fit(&item.label)
        })
        .into_iter()
        .map(|(_, index)| index)
        .collect()
    }

    fn open_picker(&mut self, picker: Picker, window: &mut Window, cx: &mut Context<Self>) {
        // A list that failed may work now: GG started, a display woke up.
        match picker {
            Picker::Monitor if matches!(self.displays, Load::Failed(_)) => self.load_displays(cx),
            Picker::Sonar | Picker::DesktopSonar if matches!(self.presets, Load::Failed(_)) => {
                self.load_presets(window, cx);
            }
            _ => {}
        }
        self.picker = Some(picker);
        self.picker_generation = self.picker_generation.wrapping_add(1);
        self.picker_fade = !window.last_input_was_keyboard();
        self.picker_typed.clear();
        self.picker_input.update(cx, |input, cx| {
            input.set_label(picker.label());
            input.set_text("", cx);
        });
        self.aim_picker();
        window.focus(&self.picker_input.focus_handle(cx), cx);
        cx.notify();
    }

    /// Highlight the open dropdown's current choice, or the best match for
    /// what someone typed, and bring it into view.
    fn aim_picker(&mut self) {
        let Some(picker) = self.picker else { return };
        self.highlight = if self.picker_typed.trim().is_empty() {
            self.picker_items(picker).1.unwrap_or(0)
        } else {
            0
        };
        self.picker_scroll
            .scroll_to_item(self.highlight, ScrollStrategy::Center);
    }

    fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = self.picker.take() {
            window.focus(&self.triggers[picker.index()], cx);
            cx.notify();
        }
    }

    /// Take a row of the open dropdown.
    fn pick(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.picker else { return };
        let (items, _) = self.picker_items(picker);
        let Some(&index) = self.picker_rows(&items).get(row) else {
            return;
        };
        let value = (index > 0).then(|| items[index].label.to_string());
        self.close_picker(window, cx);
        match picker {
            Picker::Monitor => {
                self.save_game(Field::Page, window, cx, |game| game.monitor = value);
            }
            Picker::Sonar => self.set_game_preset(value, window, cx),
            Picker::DesktopSonar => self.set_desktop_preset(value, window, cx),
        }
    }

    fn on_picker_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        let Some(picker) = self.picker else { return };
        if keys.modifiers.modified() {
            return;
        }
        let rows = self.picker_rows(&self.picker_items(picker).0).len();
        let to = match keys.key.as_str() {
            "down" => self.highlight + 1,
            "up" => self.highlight.saturating_sub(1),
            "pagedown" => self.highlight + PICKER_PAGE,
            "pageup" => self.highlight.saturating_sub(PICKER_PAGE),
            _ => return,
        };
        self.highlight = to.min(rows.saturating_sub(1));
        self.picker_scroll
            .scroll_to_item(self.highlight, ScrollStrategy::Nearest);
        cx.stop_propagation();
        cx.notify();
    }

    fn render_picker(
        &self,
        picker: Picker,
        disabled: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let (items, selected) = self.picker_items(picker);
        let text = selected
            .and_then(|i| items.get(i))
            .or_else(|| items.first())
            .map_or_else(SharedString::default, |item| item.label.clone());
        let open = self.picker == Some(picker);
        let trigger = controls::picker_trigger(
            ("picker", picker.index()),
            text,
            picker.label(),
            open,
            disabled,
            &self.triggers[picker.index()],
            theme,
            cx,
        )
        .when(!disabled, |d| {
            d.on_click(cx.listener(move |this, _, window, cx| {
                this.open_picker(picker, window, cx);
            }))
        });
        let bounds = self.trigger_bounds[picker.index()].clone();
        div()
            .relative()
            .w(px(FIELD_WIDTH))
            .flex_shrink_0()
            .on_children_prepainted(move |children, _, _| {
                if let Some(trigger) = children.first() {
                    bounds.set(*trigger);
                }
            })
            .child(trigger)
            .when(open, |d| {
                // The search field takes the trigger's place. Deferred, so
                // that its list draws over the rows below.
                d.child(
                    deferred(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .w_full()
                            .occlude()
                            .rounded(space::RADIUS_CONTROL)
                            .bg(theme.surface)
                            .capture_action(cx.listener(|this, _: &Revert, window, cx| {
                                this.close_picker(window, cx);
                                cx.stop_propagation();
                            }))
                            // Tab goes on from the dropdown's place in the page.
                            .on_action(cx.listener(|this, _: &FocusNext, window, cx| {
                                this.close_picker(window, cx);
                                window.focus_next(cx);
                            }))
                            .on_action(cx.listener(|this, _: &FocusPrevious, window, cx| {
                                this.close_picker(window, cx);
                                window.focus_prev(cx);
                            }))
                            .on_key_down(cx.listener(Self::on_picker_key))
                            .child(self.picker_input.clone()),
                    )
                    .with_priority(1),
                )
            })
    }

    /// The open dropdown's list, as its search field asks for it while it
    /// draws.
    fn picker_dropdown(cx: &Context<Self>) -> Dropdown {
        let view = cx.weak_entity();
        Rc::new(move |_, window, cx| {
            view.update(cx, |this, cx| this.render_picker_list(window, cx))
                .ok()
                .flatten()
        })
    }

    fn render_picker_list(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let picker = self.picker?;
        let theme = super::theme(window, cx);
        let (items, selected) = self.picker_items(picker);
        let rows = self.picker_rows(&items);

        // Under the field, or above it where that has more room. Goes by the
        // whole list, so that it stays put while someone types.
        let field = self.trigger_bounds[picker.index()].get();
        let chrome = space::LIST_GAP + space::LIST_PAD * 2. + px(2.) + PICKER_EDGE;
        let below = window.viewport_size().height - field.bottom() - chrome;
        let over = field.top() - TITLEBAR - chrome;
        #[allow(clippy::cast_precision_loss)] // hundreds of rows at most
        let height = |rows: usize| space::CONTROL * (rows as f32).min(PICKER_ROWS);
        let above = below < height(items.len()) && over > below;
        let room = if above { over } else { below }.max(space::CONTROL * 1.5);

        let menu = controls::list_panel("picker-menu", picker.label(), &theme);
        let menu = if rows.is_empty() {
            let loading = match picker {
                Picker::Monitor => matches!(self.displays, Load::Loading),
                Picker::Sonar | Picker::DesktopSonar => matches!(self.presets, Load::Loading),
            };
            menu.child(Self::list_message(
                if loading { "Loading…" } else { "No match." },
                &theme,
            ))
        } else {
            let view = cx.weak_entity();
            let on_pick: OnSelect = Rc::new(move |row, window, cx| {
                let _ = view.update(cx, |this, cx| this.pick(row, window, cx));
            });
            menu.child(
                controls::picker_rows(
                    rows.iter().map(|&index| items[index].clone()).collect(),
                    rows.iter().position(|&index| Some(index) == selected),
                    self.highlight,
                    &theme,
                    cx,
                    &on_pick,
                )
                .track_scroll(&self.picker_scroll)
                .h(height(rows.len()).min(room)),
            )
        };
        Some(self.hang(menu, above))
    }

    /// A line in an open list, in place of its rows or above them.
    fn list_message(text: &'static str, theme: &Theme) -> Div {
        div()
            .flex()
            .items_center()
            .h(px(36.))
            .px(px(8.))
            .child(controls::secondary(text, theme).min_w_0().truncate())
    }

    /// Hang an open list on its field, as wide and just under it, or just
    /// `above`. The list keeps the wheel, also at its ends, so the page behind
    /// stays still.
    fn hang(&self, list: gpui::Stateful<Div>, above: bool) -> AnyElement {
        // From inside the field's 1 px border to outside it.
        let off = space::CONTROL - px(1.) + space::LIST_GAP;
        div()
            .absolute()
            .map(|d| if above { d.bottom(off) } else { d.top(off) })
            .left(px(-1.))
            .right(px(-1.))
            .occlude()
            .cursor_default()
            // The field keeps the focus and its caret through a click.
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .child(self.fade_in(list, above))
            .into_any_element()
    }

    /// The open dropdown, arriving over 120 ms when the pointer opened it:
    /// it fades in while settling 4 px away from its field, so it reads as
    /// coming out of it (gpui cannot scale a div, which is how Emil anchors a
    /// popover to its trigger). Ease-out, so it moves on the first frame.
    /// Closing is instant: the user has already moved on.
    fn fade_in(&self, menu: gpui::Stateful<Div>, above: bool) -> AnyElement {
        if !self.picker_fade {
            return menu.into_any_element();
        }
        let from = if above {
            motion::MENU_DROP
        } else {
            -motion::MENU_DROP
        };
        menu.arrive(
            ("picker-fade", self.picker_generation),
            Arrival::new(motion::MICRO).from(0., from),
        )
        .into_any_element()
    }

    /// Escape anywhere in the window lets go of a dragged game where it
    /// was, or takes back a pending Remove.
    fn on_root_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key != "escape" {
            return;
        }
        let dragging = self.drag.take().is_some() && cx.stop_active_drag(window);
        if dragging || self.confirm_remove.take().is_some() {
            cx.stop_propagation();
            cx.notify();
        }
    }

    // Pages ---------------------------------------------------------------

    /// The problem at `field`, if any. It drops in from the control it is
    /// about; the same problem again shakes, since nothing else would change.
    fn problem_at(&self, field: Field, theme: &Theme) -> Option<AnyElement> {
        let problem = self.problem.as_ref().filter(|p| p.field == field)?;
        let message = controls::attention(problem.message.clone(), theme);
        Some(if !fresh(problem.at) {
            message.into_any_element()
        } else if problem.again == 0 {
            let id = ElementId::Name(problem.message.clone().into());
            let arrival = Arrival::new(motion::MICRO).from(0., -motion::SWAP_RISE);
            message.arrive(id, arrival).into_any_element()
        } else {
            shake(message, ("again", problem.again)).into_any_element()
        })
    }

    /// A right-hand control with notes and its problem, if any, under it.
    fn stack(
        &self,
        field: Field,
        control: impl IntoElement,
        notes: Vec<Div>,
        theme: &Theme,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .w(px(FIELD_WIDTH))
            .flex_shrink_0()
            .child(control)
            .children(notes)
            .children(self.problem_at(field, theme))
    }

    fn page_title(title: impl Into<SharedString>, theme: &Theme) -> Div {
        div().flex().items_center().gap(px(12.)).pb(px(8.)).child(
            div()
                .min_w_0()
                .truncate()
                .text_size(type_size::TITLE)
                .line_height(px(28.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text)
                .child(title.into()),
        )
    }

    fn page_problem(&self, theme: &Theme) -> Option<Div> {
        self.problem_at(Field::Page, theme)
            .map(|p| div().pt(px(12.)).child(p))
    }

    const fn preset_input(&self, picker: Picker) -> &Entity<TextInput> {
        match picker {
            Picker::DesktopSonar => &self.desktop_sonar_input,
            _ => &self.sonar_input,
        }
    }

    /// A preset field: a dropdown while GG answers, a text field when it
    /// doesn't, so a name can still be typed.
    fn preset_control(
        &self,
        picker: Picker,
        field: Field,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let input = self.preset_input(picker);
        match &self.presets {
            Load::Failed(error) => self.stack(
                field,
                input.clone(),
                vec![controls::secondary(
                    format!("{error} Type the preset name as GG shows it."),
                    theme,
                )],
                theme,
            ),
            Load::Loading => self.stack(
                field,
                self.render_picker(picker, false, theme, cx),
                vec![controls::secondary("Loading presets from GG…", theme)],
                theme,
            ),
            Load::Ready(_) => self.stack(
                field,
                self.render_picker(picker, false, theme, cx),
                Vec::new(),
                theme,
            ),
        }
    }

    #[allow(clippy::too_many_lines)] // one element tree; splitting it scatters the layout
    fn render_game(&self, game: &Game, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let engaged = Live::get(cx)
            .snapshot
            .active
            .as_ref()
            .is_some_and(|a| a.key == game.key());
        let view = cx.entity().downgrade();
        let on_hdr: OnSelect = Rc::new(move |index, window, cx| {
            let _ = view.update(cx, |this, cx| this.set_hdr(hdr_choice(index), window, cx));
        });
        let hdr_unset = game.hdr.is_none();
        let compat_disabled = game.hdr != Some(true);
        let confirming = self
            .confirm_remove
            .as_ref()
            .is_some_and(|(k, _)| *k == game.key());
        let monitor_notes = match (&self.displays, hdr_unset) {
            (_, true) | (Load::Ready(_), false) => Vec::new(),
            (Load::Loading, false) => vec![controls::secondary("Loading displays…", theme)],
            (Load::Failed(error), false) => vec![controls::attention(error.clone(), theme)],
        };

        div()
            .flex()
            .flex_col()
            .child(
                Self::page_title(game.display_name().to_owned(), theme).when(engaged, |d| {
                    d.child(self.with_throw(controls::engaged_chip(theme), "chip", cx))
                }),
            )
            .child(controls::row(
                "Name",
                Some("For the tray menu and toasts.".into()),
                false,
                self.stack(Field::Name, self.name_input.clone(), Vec::new(), theme),
                theme,
            ))
            .child(controls::row(
                "Executable",
                Some("The file name to watch for.".into()),
                false,
                self.stack(Field::Exe, self.exe_input.clone(), Vec::new(), theme),
                theme,
            ))
            .child(controls::row(
                "HDR",
                Some("While the game runs.".into()),
                false,
                controls::segmented(
                    "hdr",
                    &["Don't change", "On", "Off"],
                    hdr_index(game.hdr),
                    false,
                    theme,
                    cx,
                    &on_hdr,
                ),
                theme,
            ))
            .child(controls::row(
                "Monitor",
                Some(if hdr_unset {
                    "Set HDR to On or Off first.".into()
                } else {
                    "The display to switch.".into()
                }),
                hdr_unset,
                self.stack(
                    Field::Page,
                    self.render_picker(Picker::Monitor, hdr_unset, theme, cx),
                    monitor_notes,
                    theme,
                ),
                theme,
            ))
            .child(controls::row(
                "Sonar Game preset",
                Some("While the game runs.".into()),
                false,
                self.preset_control(Picker::Sonar, Field::Sonar, theme, cx),
                theme,
            ))
            .child(controls::row(
                "Compatibility restart",
                Some(
                    if compat_disabled {
                        "Set HDR to On first. For games that read HDR only at launch."
                    } else {
                        "For games that read HDR only at launch. Reopens the game once if it \
                         started with HDR off."
                    }
                    .into(),
                ),
                compat_disabled,
                controls::switch(
                    "compat",
                    game.compatibility_restart && !compat_disabled,
                    compat_disabled,
                    "Compatibility restart",
                    theme,
                    cx,
                    Rc::new(cx.listener(|this, on: &bool, window, cx| {
                        let on = *on;
                        this.save_game(Field::Page, window, cx, |g| {
                            g.compatibility_restart = on;
                        });
                    })),
                ),
                theme,
            ))
            .children(self.page_problem(theme))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .pt(space::SECTION_GAP)
                    .child(
                        controls::icon_button(
                            "remove",
                            glyph::REMOVE,
                            if confirming {
                                "Click again to remove"
                            } else {
                                "Remove game"
                            },
                            Tone::Danger,
                            false,
                            theme,
                            cx,
                        )
                        .relative()
                        .when(confirming, |d| {
                            d.child(Self::countdown(self.confirm_generation, theme))
                        })
                        .on_click(cx.listener(|this, _, window, cx| this.remove_game(window, cx))),
                    )
                    .when(confirming, |d| {
                        d.child(
                            controls::secondary("The game stays on your PC.", theme)
                                .flex_1()
                                .min_w_0()
                                .arrive(
                                    ("remove-hint", self.confirm_generation),
                                    Arrival::new(motion::MICRO).from(-motion::SWAP_RISE, 0.),
                                ),
                        )
                    }),
            )
            .into_any_element()
    }

    /// The time left to click Remove again: a hairline along the button's
    /// foot that drains linearly (it shows time passing, so no easing).
    fn countdown(generation: u64, theme: &Theme) -> impl IntoElement {
        div()
            .absolute()
            .left(px(8.))
            .right(px(8.))
            .bottom(px(3.))
            .h(px(1.))
            .child(
                div()
                    .h_full()
                    .rounded_full()
                    .bg(theme.attention.opacity(0.6))
                    .with_animation(
                        ElementId::NamedInteger("confirm".into(), generation),
                        Animation::new(CONFIRM_FOR),
                        |bar, t| bar.w(relative(1. - t)),
                    ),
            )
    }

    fn render_desktop(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Ok(config) = &self.config else {
            return controls::nothing();
        };
        let view = cx.entity().downgrade();
        let on_hdr: OnSelect = Rc::new(move |index, _, cx| {
            let _ = view.update(cx, |this, cx| {
                this.save(Field::Page, cx, |c| c.desktop.hdr = hdr_choice(index));
            });
        });
        div()
            .flex()
            .flex_col()
            .child(Self::page_title("Desktop", theme))
            .child(controls::secondary(
                "When no game in your list runs.",
                theme,
            ))
            .child(div().h(px(8.)))
            .child(controls::row(
                "HDR",
                Some("After the game quits.".into()),
                false,
                controls::segmented(
                    "desktop-hdr",
                    &["Restore previous", "On", "Off"],
                    hdr_index(config.desktop.hdr),
                    false,
                    theme,
                    cx,
                    &on_hdr,
                ),
                theme,
            ))
            .child(controls::row(
                "Sonar Game preset",
                Some("After the game quits.".into()),
                false,
                self.preset_control(Picker::DesktopSonar, Field::DesktopSonar, theme, cx),
                theme,
            ))
            .children(self.page_problem(theme))
            .into_any_element()
    }

    #[allow(clippy::too_many_lines)] // one element tree; splitting it scatters the layout
    fn render_general(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let autostart = Live::get(cx).status.autostart;
        let config = self.config.as_ref().ok();
        let editable = config.is_some();
        let toasts = config.is_some_and(|c| c.general.toasts);

        div()
            .flex()
            .flex_col()
            .child(Self::page_title("General", theme))
            .when_some(self.config.as_ref().err(), |d, error| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .pb(px(8.))
                        .child(controls::attention(
                            format!("Can't read the config file. {error}"),
                            theme,
                        ))
                        .child(controls::secondary(
                            "Fix it in a text editor, save, and come back here.",
                            theme,
                        ))
                        .child(div().flex().pt(px(8.)).child(Self::open_button(
                            "fix-config",
                            glyph::FILE,
                            &self.path,
                            theme,
                            cx,
                        ))),
                )
            })
            .child(controls::row(
                "Show toasts",
                Some("When a game engages or releases.".into()),
                !editable,
                controls::switch(
                    "toasts",
                    toasts,
                    !editable,
                    "Show toasts",
                    theme,
                    cx,
                    Rc::new(cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
                        this.save(Field::Page, cx, |c| c.general.toasts = on);
                    })),
                ),
                theme,
            ))
            .child(controls::row(
                "Start with Windows",
                Some("Opens in the tray at sign-in.".into()),
                false,
                controls::switch(
                    "autostart",
                    autostart,
                    false,
                    "Start with Windows",
                    theme,
                    cx,
                    Rc::new(|on: &bool, _: &mut Window, cx: &mut App| {
                        Live::get(cx).services.set_autostart(*on);
                    }),
                ),
                theme,
            ))
            .children(self.page_problem(theme))
            .child(self.render_detection(theme, cx))
            .into_any_element()
    }

    /// Game detection: the event-driven or polling choice, what is running,
    /// the one-time event access note, and the way to remove that access.
    fn render_detection(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Ok(config) = &self.config else {
            return controls::nothing();
        };
        let live = Live::get(cx);
        let detection = live.snapshot.detection.clone();
        let grant = live.status.grant.clone();
        let granted = live.status.event_access;
        let mode = config.general.detection;
        let seconds = config.general.poll_interval().as_secs_f32();
        let lag = format!("changes can lag up to {seconds:.1} seconds.");
        let view = cx.entity().downgrade();
        let on_mode: OnSelect = Rc::new(move |index, _, cx| {
            let mode = if index == 0 {
                DetectionMode::Events
            } else {
                DetectionMode::Polling
            };
            let _ = view.update(cx, |this, cx| {
                this.save(Field::Page, cx, |c| c.general.detection = mode);
            });
        });
        let description: Option<SharedString> = match (&detection, mode) {
            (Detection::Events, _) => Some("Reacts as a game starts or quits.".into()),
            (_, DetectionMode::Polling) => Some(sentence(&lag).into()),
            _ => None,
        };
        let mut body = div().flex().flex_col();
        body = body.child(controls::row(
            "Detection",
            description,
            false,
            controls::segmented(
                "detection",
                &["Event-driven, faster", "Polling, slower"],
                usize::from(mode == DetectionMode::Polling),
                false,
                theme,
                cx,
                &on_mode,
            ),
            theme,
        ));
        match &detection {
            Detection::Fallback(Fallback::Unavailable(message)) => {
                body = body.child(div().pt(px(8.)).child(controls::attention(
                    format!("{} Still trying. Until then, {lag}", sentence(message)),
                    theme,
                )));
            }
            Detection::Fallback(Fallback::NeedsAccess { granted }) => {
                body = body.child(Self::render_access_note(*granted, &grant, &lag, theme, cx));
            }
            _ => {}
        }
        body = body.children(Self::render_access_removal(
            granted, &grant, &detection, theme, cx,
        ));
        div()
            .flex()
            .flex_col()
            .child(controls::section("Game detection", theme))
            .child(body)
            .into_any_element()
    }

    /// The way to take event access back, and how the last step went when
    /// no access note is showing it.
    fn render_access_removal(
        granted: bool,
        grant: &GrantStatus,
        detection: &Detection,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let waiting = *grant == GrantStatus::Waiting;
        let mut rows = Vec::new();
        if granted {
            rows.push(controls::row(
                "Event access",
                Some("Undoes the admin step and switches to polling.".into()),
                false,
                controls::icon_button(
                    "remove-access",
                    glyph::REMOVE,
                    "Remove…",
                    Tone::Danger,
                    waiting,
                    theme,
                    cx,
                )
                .when(!waiting, |d| {
                    d.on_click(cx.listener(|_, _, _, cx| {
                        Live::get(cx).services.event_access(AccessStep::Remove);
                    }))
                }),
                theme,
            ));
        }
        match grant {
            GrantStatus::Removed if *detection == Detection::Polling => {
                rows.push(
                    div()
                        .pt(px(8.))
                        .child(controls::secondary("Switched to polling.", theme)),
                );
            }
            GrantStatus::Failed(message)
                if !matches!(detection, Detection::Fallback(Fallback::NeedsAccess { .. })) =>
            {
                rows.push(
                    div()
                        .pt(px(8.))
                        .child(controls::attention(sentence(message), theme)),
                );
            }
            _ => {}
        }
        rows
    }

    /// The admin ask, in words: what it is for and what happens without it.
    /// `granted`: the step ran before, yet Windows still refuses.
    fn render_access_note(
        granted: bool,
        grant: &GrantStatus,
        lag: &str,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let waiting = *grant == GrantStatus::Waiting;
        let (title, detail) = if granted {
            (
                "Windows still refuses event-driven detection.",
                "Allow it again, or keep polling.",
            )
        } else {
            (
                "Event-driven detection needs a one-time admin step.",
                "It lets your account see programs start and quit. It works right away, and you can \
                 remove it here later.",
            )
        };
        let outcome = match grant {
            GrantStatus::Cancelled => Some(controls::secondary(
                "No approval, so still polling. You can ask again.",
                theme,
            )),
            GrantStatus::Failed(message) => Some(controls::attention(sentence(message), theme)),
            _ => None,
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .py(px(12.))
            .border_b_1()
            .border_color(theme.hairline)
            .child(
                div()
                    .text_size(type_size::BODY)
                    .line_height(px(20.))
                    .text_color(theme.text)
                    .child(title),
            )
            .child(controls::secondary(detail, theme))
            .child(controls::secondary(format!("Without it, {lag}"), theme))
            .children(outcome)
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .pt(px(4.))
                    .child(
                        controls::busy_button(
                            "grant-access",
                            glyph::ADMIN,
                            if waiting {
                                "Waiting for Windows…"
                            } else {
                                "Allow…"
                            },
                            Tone::Primary,
                            waiting,
                            theme,
                        )
                        .when(!waiting, |d| {
                            d.on_click(cx.listener(|_, _, _, cx| {
                                Live::get(cx).services.event_access(AccessStep::Grant);
                            }))
                        }),
                    )
                    .child(
                        controls::icon_button(
                            "keep-polling",
                            glyph::TIMER,
                            "Keep polling",
                            Tone::Quiet,
                            waiting,
                            theme,
                            cx,
                        )
                        .when(!waiting, |d| {
                            d.on_click(cx.listener(|this, _, _, cx| {
                                this.save(Field::Page, cx, |c| {
                                    c.general.detection = DetectionMode::Polling;
                                });
                            }))
                        }),
                    ),
            )
    }

    fn render_page(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let page = match self.page.clone() {
            Page::Game(key) => match self.game(&key).cloned() {
                Some(game) => self.render_game(&game, theme, cx),
                None => controls::nothing(),
            },
            Page::Add => self.render_add(theme, cx),
            Page::Desktop => self.render_desktop(theme, cx),
            Page::General => self.render_general(theme, cx),
            Page::About => self.render_about(theme, cx),
        };
        // A page chosen with the pointer comes in from its side of the rail.
        let (turn, side) = self.turn;
        if turn == 0 {
            return page;
        }
        let arrival = Arrival::new(motion::PAGE)
            .from(0., motion::PAGE_TRAVEL * side)
            .dimmed();
        div()
            .child(page)
            .arrive(("page", turn), arrival)
            .into_any_element()
    }

    // Chrome --------------------------------------------------------------

    fn render_titlebar(theme: &Theme, window: &Window, cx: &App) -> impl IntoElement {
        let theme = *theme;
        let icons = Fonts::global(cx).icons.clone();
        let caption =
            |id: &'static str, icon: &'static str, area: WindowControlArea, close: bool| {
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(CAPTION_WIDTH))
                    .h_full()
                    .font_family(icons.clone())
                    .text_size(type_size::GLYPH)
                    .text_color(theme.text)
                    .window_control_area(area)
                    .when(close, |d| {
                        d.hover(move |s| s.bg(theme.close_hover).text_color(gpui::white()))
                    })
                    .when(!close, |d| {
                        d.hover(move |s| s.bg(theme.hover))
                            .active(move |s| s.bg(theme.pressed))
                    })
                    .child(icon)
            };
        let maximized = window.is_maximized();
        let active = window.is_window_active();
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
                    .text_color(if active {
                        theme.text
                    } else {
                        theme.text_secondary
                    })
                    .child("Latch settings"),
            )
            .child(caption(
                "min",
                glyph::MINIMIZE,
                WindowControlArea::Min,
                false,
            ))
            .child(caption(
                "max",
                if maximized {
                    glyph::RESTORE
                } else {
                    glyph::MAXIMIZE
                },
                WindowControlArea::Max,
                false,
            ))
            .child(caption(
                "close",
                glyph::CLOSE,
                WindowControlArea::Close,
                true,
            ))
    }

    fn render_status(
        snapshot: &Snapshot,
        opened: u64,
        saved: Option<(Instant, u64)>,
        theme: &Theme,
        window: &Window,
        cx: &App,
    ) -> impl IntoElement {
        let icon = AppIcons::engaged(snapshot, theme, window, cx);
        let state = MarkState {
            engaged: snapshot.active.is_some() && !snapshot.paused,
            attention: snapshot.icon_state() == IconState::Attention,
        };
        let headline: SharedString = match (&snapshot.active, snapshot.paused) {
            (_, true) => "Paused".into(),
            (Some(game), false) => format!("{} engaged", game.name).into(),
            (None, false) => "No game running".into(),
        };
        let mut facts: Vec<AnyElement> = Vec::new();
        for status in &snapshot.dimensions {
            let label = status.kind.label();
            if let Some(error) = &status.error {
                let text = status.kind.labeled_error(error);
                let fact = controls::attention(text.clone(), theme);
                facts.push(fact.swap(label, text).into_any_element());
            } else if let Some(state) = &status.state {
                let text = status.kind.labeled_value(" ", &state.value);
                let ink = if state.engaged {
                    theme.brass
                } else {
                    theme.text_secondary
                };
                let fact = controls::secondary(text.clone(), theme).text_color(ink);
                facts.push(fact.swap(label, text).into_any_element());
            }
        }
        if let Some(error) = &snapshot.config_error {
            facts.push(controls::attention(config_error_line(error), theme).into_any_element());
        }
        div()
            .id("status")
            .role(gpui::Role::Status)
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(12.))
            .min_h(px(36.))
            .px(px(16.))
            .py(px(8.))
            .border_t_1()
            .border_color(theme.hairline)
            .child(mark("status-mark", state, opened, 16., theme, cx))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(6.))
                    .text_size(type_size::SECONDARY)
                    .line_height(px(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text)
                    .children(icon)
                    .child(headline.clone())
                    .swap("headline", headline),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .flex_1()
                    .min_w_0()
                    .gap_x(px(16.))
                    .gap_y(px(2.))
                    .children(facts),
            )
            .when_some(saved, |d, (_, generation)| {
                d.child(Self::saved_note(generation, theme, cx))
            })
    }

    /// "Saved", for a moment after each change: every change saves at once,
    /// with no button to press, so this says it took. It fades in fast and
    /// out slowly. With "Animation effects" off it shows, then goes.
    fn saved_note(generation: u64, theme: &Theme, cx: &App) -> AnyElement {
        let note = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(6.))
            .text_size(type_size::SECONDARY)
            .line_height(px(16.))
            .text_color(theme.text_secondary)
            .child(
                div()
                    .font_family(Fonts::global(cx).icons.clone())
                    .text_size(type_size::SMALL_ICON)
                    .child(glyph::CHECK),
            )
            .child("Saved");
        if cx.reduce_motion() {
            return note.into_any_element();
        }
        note.with_animation(
            ElementId::NamedInteger("saved".into(), generation),
            Animation::new(SAVED_FOR),
            |note, t| {
                let opacity = if t < 0.06 {
                    t / 0.06
                } else if t < 0.7 {
                    1.
                } else {
                    (1. - t) / 0.3
                };
                note.opacity(opacity)
            },
        )
        .into_any_element()
    }

    /// Over the window while files are dragged onto it: what a drop adds.
    fn render_drop(drag: &FileDrag, theme: &Theme) -> impl IntoElement {
        let (title, detail): (SharedString, Option<SharedString>) =
            match (drag.new.as_slice(), drag.listed.as_slice()) {
                ([], []) => (
                    "No game .exe here".into(),
                    Some("Drop the game's .exe, or a shortcut to it.".into()),
                ),
                ([], [one]) => (format!("Your list already has {one}").into(), None),
                ([], _) => ("Your list already has these games".into(), None),
                ([one], _) => (format!("Drop to add {one}").into(), None),
                (many, _) => (format!("Drop to add {} games", many.len()).into(), None),
            };
        let detail = detail.or_else(|| {
            (drag.skipped > 0).then(|| "Skips anything but an .exe or a shortcut to one.".into())
        });
        div()
            .absolute()
            .top(TITLEBAR)
            .left_0()
            .right_0()
            .bottom_0()
            .p(px(12.))
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(4.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(theme.focus)
                    .bg(theme.background.opacity(0.94))
                    .child(
                        div()
                            .text_size(type_size::BODY)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text)
                            .child(title),
                    )
                    .when_some(detail, |d, detail| {
                        d.child(controls::secondary(detail, theme))
                    }),
            )
            .arrive("drop-overlay", Arrival::new(motion::MICRO))
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = super::theme(window, cx);
        let font = Fonts::global(cx).ui.clone();
        let snapshot = Live::get(cx).snapshot.clone();

        let page = self.render_page(&theme, cx);

        div()
            .id("settings")
            .track_focus(&self.root_focus)
            .key_context("LatchSettings")
            .on_key_down(cx.listener(Self::on_root_key))
            .on_action(cx.listener(|_, _: &FocusNext, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &FocusPrevious, window, cx| window.focus_prev(cx)))
            // Drop a game's .exe or its shortcut anywhere on the window.
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<ExternalPaths>, _, cx| {
                    if this.file_drag.is_none() {
                        let (exes, skipped) = Self::games_in(event.drag(cx).paths());
                        let (listed, new) = exes
                            .into_iter()
                            .map(|(exe, _)| exe)
                            .partition(|exe| this.game(&exe.to_lowercase()).is_some());
                        this.file_drag = Some(FileDrag {
                            new,
                            listed,
                            skipped,
                        });
                        cx.notify();
                    }
                }),
            )
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.add_files(paths.paths(), window, cx);
            }))
            .on_file_drop_exit(cx.listener(|this, _, _, cx| {
                this.file_drag = None;
                cx.notify();
            }))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.root_fill())
            .font_family(font)
            .text_size(type_size::BODY)
            .text_color(theme.text)
            .child(Self::render_titlebar(&theme, window, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_rail(&theme, window, cx))
                    .child(
                        div()
                            .id("pane")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            // An open dropdown would ride along past the title
                            // bar. Its own list keeps the wheel to itself.
                            .on_scroll(cx.listener(|this, _, window, cx| {
                                this.close_picker(window, cx);
                            }))
                            .child(
                                div()
                                    .max_w(px(640.))
                                    .px(space::WINDOW_PAD)
                                    .pt(px(8.))
                                    .pb(space::WINDOW_PAD)
                                    .child(page),
                            ),
                    ),
            )
            .child(Self::render_status(
                &snapshot,
                self.opened_throw,
                self.saved,
                &theme,
                window,
                cx,
            ))
            .when_some(
                self.file_drag.clone().filter(|_| self.config.is_ok()),
                |d, drag| d.child(Self::render_drop(&drag, &theme)),
            )
    }
}
