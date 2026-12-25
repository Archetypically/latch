//! The settings window: pages on the left, the selected page on the right,
//! the live state along the bottom.
//!
//! Every change saves at once. The window edits an in-memory [`Config`],
//! writes it with [`config::save`] (which keeps the file's comments), then
//! tells the runtime to reload. If the file changes on disk, the window
//! reloads it when it regains focus or when the runtime reports new state.

use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Bounds, Context, Div, DragMoveEvent, ElementId,
    Entity, ExternalPaths, FocusHandle, FontWeight, KeyDownEvent, ScrollHandle, SharedString,
    Subscription, TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds,
    WindowControlArea, WindowKind, WindowOptions, anchored, deferred, div, point, prelude::*, px,
    relative, size,
};

use super::controls::{self, OnSelect, PickerItem, Tone};
use super::mark::{MarkState, mark};
use super::motion::{Arrival, Look, MotionExt as _, feel, glide, shake};
use super::text_input::{TextInput, TextInputEvent};
use super::theme::{Fonts, RAIL_WIDTH, TITLEBAR, Theme, glyph, motion, size as type_size, space};
use super::{FocusNext, FocusPrevious, Live, Windows};
use crate::core::config::DetectionMode;
use crate::core::config::{self, Config, Game};
use crate::core::state::{
    AccessStep, Command, Detection, Fallback, GrantStatus, IconState, Snapshot, UpdateStatus,
};
use crate::win::hdr::DisplayInfo;
use crate::win::{paths, setup as win_setup};

/// How long "Click again" waits for the second click on Remove.
const CONFIRM_FOR: Duration = Duration::from_secs(4);
/// A dropdown closed by a click outside ignores a reopen this soon, since
/// that click was on its own trigger.
const REOPEN_GUARD: Duration = Duration::from_millis(250);
/// Running apps listed on the add page, at most.
const RUNNING_LIMIT: usize = 60;
/// Width of text fields and dropdowns on the right of a row.
const FIELD_WIDTH: f32 = 248.;
/// Width of a caption button (minimize, maximize, close), as Windows draws them.
const CAPTION_WIDTH: f32 = 46.;
/// How long "Saved" shows in the status bar after a change: it fades in
/// fast, holds, and fades out slowly, so it confirms without asking to be
/// read (Emil: exits may be slower when nothing waits on them).
const SAVED_FOR: Duration = Duration::from_millis(2200);
/// The rail's measures, in logical px: its heading, the gap between rows, a
/// row, a row with a note, and the divider with its margins. Rows glide to
/// where these put them, so they have to match what is drawn.
const HEADING_HEIGHT: f32 = 32.;
const RAIL_GAP: f32 = 2.;
const ROW_HEIGHT: f32 = 36.;
const NOTED_ROW_HEIGHT: f32 = 50.;
const DIVIDER_HEIGHT: f32 = 17.;
/// How far beside the rail a dragged game can wander and still be over it.
const DRAG_SLACK: f32 = 48.;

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
    name_input: Entity<TextInput>,
    exe_input: Entity<TextInput>,
    add_input: Entity<TextInput>,
    sonar_input: Entity<TextInput>,
    desktop_sonar_input: Entity<TextInput>,

    displays: Load<Vec<DisplayInfo>>,
    presets: Load<Vec<String>>,
    running: Load<Vec<String>>,
    add_filter: String,

    picker: Option<Picker>,
    highlight: usize,
    menu_focus: FocusHandle,
    triggers: [FocusHandle; 3],
    picker_closed: Option<(Picker, Instant)>,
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
    /// Files dragged over the window: what a drop would do.
    file_drag: Option<FileDrag>,
    /// When the last change was saved, for "Saved" in the status bar, and
    /// a count so each one fades in once.
    saved: Option<(Instant, u64)>,
    /// A game just added to the rail, so its row slides in once.
    arrived: Option<(String, u64)>,
    /// Counts pages chosen with the pointer, so each arrives once, and the
    /// side the last one came from: -1 from above in the rail, 1 from below.
    turn: (u64, f32),
    /// The rail's selection and rows glide to their places. Off after a key
    /// press or a reload, which move them at once.
    glides: bool,
    /// The game being dragged in the rail.
    drag: Option<RailDrag>,
    /// The game just let go of, on its way from the pointer to its row.
    settling: Option<Settling>,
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
}

/// Where a dragged game would land.
#[derive(Debug, Clone)]
struct RailDrag {
    key: String,
    /// Where in the row the pointer took hold.
    grip: gpui::Point<gpui::Pixels>,
    /// Its place in the list if let go now.
    to: usize,
    /// The list of games in the window, as last drawn.
    list: Bounds<gpui::Pixels>,
}

/// A dropped game's row gliding from under the pointer into its place.
#[derive(Debug, Clone)]
struct Settling {
    key: String,
    generation: u64,
    /// How far from its place it was let go, in logical px.
    from: (f32, f32),
}

/// What follows the pointer while a game is dragged: the row, lifted.
struct GameDragView {
    name: SharedString,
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
            .child(controls::icon(glyph::GAME, cx))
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

/// HDR choice to segment index: leave alone / restore, on, off.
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
        let add_input =
            cx.new(|cx| TextInput::new("Executable to add", "Overwatch.exe", true, window, cx));
        let sonar_input =
            cx.new(|cx| TextInput::new("Sonar Game preset", "Leave alone", false, window, cx));
        let desktop_sonar_input = cx.new(|cx| {
            TextInput::new(
                "Desktop Sonar preset",
                "Restore previous",
                false,
                window,
                cx,
            )
        });

        let subscriptions = vec![
            cx.observe_global_in::<Live>(window, |this, window, cx| {
                this.reload_if_changed(window, cx);
                cx.notify();
            }),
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
                        this.add_filter.clone_from(text);
                        // Typing answers the "add" hint, so it goes.
                        if this.problem.as_ref().is_some_and(|p| p.field == Field::Add) {
                            this.problem = None;
                        }
                        cx.notify();
                    }
                    TextInputEvent::Submit(text) => this.add_game(text, window, cx),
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
        let mut this = Self {
            path,
            config,
            disk_text,
            page,
            scroll: ScrollHandle::new(),
            problem: None,
            root_focus,
            rail_focus: cx.focus_handle().tab_stop(true),
            name_input,
            exe_input,
            add_input,
            sonar_input,
            desktop_sonar_input,
            displays: Load::Loading,
            presets: Load::Loading,
            running: Load::Loading,
            add_filter: String::new(),
            picker: None,
            highlight: 0,
            menu_focus: cx.focus_handle(),
            triggers: [
                cx.focus_handle().tab_stop(true),
                cx.focus_handle().tab_stop(true),
                cx.focus_handle().tab_stop(true),
            ],
            picker_closed: None,
            picker_generation: 0,
            picker_fade: false,
            opened_throw: Live::get(cx).throw.generation,
            confirm_remove: None,
            confirm_generation: 0,
            file_drag: None,
            saved: None,
            arrived: None,
            turn: (0, 0.),
            glides: false,
            drag: None,
            settling: None,
            _subscriptions: subscriptions,
        };
        this.sync_inputs(window, cx);
        this.load_displays(cx);
        this.load_presets(cx);
        if this.page == Page::Add {
            this.load_running(cx);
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
                cx.notify();
            });
        })
        .detach();
    }

    fn load_presets(&mut self, cx: &mut Context<Self>) {
        self.presets = Load::Loading;
        let services = Live::get(cx).services.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { services.sonar_presets() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.presets = match result {
                    Ok(list) => Load::Ready(list),
                    Err(e) => {
                        log::debug!("settings: presets unavailable: {e}");
                        Load::Failed(sentence(&e))
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn load_running(&mut self, cx: &mut Context<Self>) {
        self.running = Load::Loading;
        let services = Live::get(cx).services.clone();
        cx.spawn(async move |this, cx| {
            let mut list = cx
                .background_executor()
                .spawn(async move { services.running_exes() })
                .await;
            list.sort_by_key(|exe| exe.to_lowercase());
            list.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
            let _ = this.update(cx, |this, cx| {
                this.running = Load::Ready(list);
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
        self.glides = false;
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
                    format!("Not saved. {}", sentence(&e.to_string())),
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

    fn add_game(&mut self, raw: &str, window: &mut Window, cx: &mut Context<Self>) {
        let exe = match normalize_exe(raw) {
            Ok(exe) => exe,
            Err(message) => return self.set_problem(Field::Add, message, cx),
        };
        let key = exe.to_lowercase();
        if self.game(&key).is_some() {
            return self.set_problem(Field::Add, format!("{exe} is already in the list."), cx);
        }
        if self.save(Field::Add, cx, |c| c.games.push(Game::new(exe))) {
            self.add_input
                .update(cx, |input, cx| input.set_text("", cx));
            self.add_filter.clear();
            self.arrive(&key);
            self.select(Page::Game(key), window, cx);
        }
    }

    fn arrive(&mut self, key: &str) {
        let generation = self.arrived.as_ref().map_or(1, |(_, g)| g.wrapping_add(1));
        self.arrived = Some((key.to_owned(), generation));
    }

    /// The exe names in dragged files: an `.exe`, or the exe a shortcut
    /// opens. The second number counts files that were neither.
    fn games_in(paths: &[PathBuf]) -> (Vec<String>, usize) {
        let mut exes: Vec<String> = Vec::new();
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
            match exe.and_then(|exe| exe.file_name().map(|n| n.to_string_lossy().into_owned())) {
                Some(name) if !exes.iter().any(|e| e.eq_ignore_ascii_case(&name)) => {
                    exes.push(name);
                }
                Some(_) => {}
                None => other += 1,
            }
        }
        (exes, other)
    }

    /// Files dropped on the window: add each game not listed yet, in one
    /// save, and show the last one.
    fn drop_files(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        self.file_drag = None;
        cx.notify();
        if self.config.is_err() {
            return;
        }
        let (exes, _) = Self::games_in(paths.paths());
        let fresh: Vec<String> = exes
            .iter()
            .filter(|exe| self.game(&exe.to_lowercase()).is_none())
            .cloned()
            .collect();
        let Some(last) = exes.last().map(|exe| exe.to_lowercase()) else {
            self.select(Page::Add, window, cx);
            self.set_problem(
                Field::Add,
                "Drop a game's .exe file, or a shortcut to one.".to_owned(),
                cx,
            );
            return;
        };
        if fresh.is_empty() {
            self.select(Page::Game(last), window, cx);
            return;
        }
        let added = fresh.clone();
        if self.save(Field::Page, cx, move |c| {
            c.games.extend(added.into_iter().map(Game::new));
        }) {
            let shown = fresh.last().map_or(last, |exe| exe.to_lowercase());
            self.arrive(&shown);
            self.select(Page::Game(shown), window, cx);
        }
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
            self.glides = !window.last_input_was_keyboard();
            self.select(Page::Game(key.to_owned()), window, cx);
        }
    }

    /// How tall `game`'s row is.
    fn row_height(game: &Game) -> f32 {
        if game.display_name().eq_ignore_ascii_case(&game.exe) {
            ROW_HEIGHT
        } else {
            NOTED_ROW_HEIGHT
        }
    }

    /// Where a game dragged to `top` (its row's top edge, in the list) would
    /// land: it takes another row's place once it covers half of it.
    fn landing(&self, key: &str, top: f32) -> usize {
        let mut edge = 0.;
        self.games()
            .iter()
            .filter(|game| game.key() != key)
            .take_while(|game| {
                let height = Self::row_height(game);
                let passed = top > edge + height / 2.;
                edge += height + RAIL_GAP;
                passed
            })
            .count()
    }

    /// The pointer moved with a game in hand: the other rows make room where
    /// it would land, and close up when it leaves the rail.
    fn drag_game(&mut self, event: &DragMoveEvent<GameDrag>, cx: &mut Context<Self>) {
        let Some(mut drag) = self.drag.clone() else {
            return;
        };
        let Some(from) = self.games().iter().position(|g| g.key() == drag.key) else {
            return;
        };
        let at = event.event.position;
        let slack = px(DRAG_SLACK);
        let over = at.x > event.bounds.left() - slack && at.x < event.bounds.right() + slack;
        drag.to = if over {
            self.landing(
                &drag.key,
                f32::from(at.y - drag.grip.y - event.bounds.top()),
            )
        } else {
            from
        };
        drag.list = event.bounds;
        self.drag = Some(drag);
        cx.notify();
    }

    /// Let go: the game lands where the gap is, and its row glides there
    /// from the pointer.
    fn drop_game(&mut self, dropped: &GameDrag, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take().filter(|drag| drag.key == dropped.key) else {
            return;
        };
        self.move_game(&drag.key, drag.to, window, cx);
        self.glides = true;
        let top: f32 = self
            .games()
            .iter()
            .take_while(|game| game.key() != drag.key)
            .map(|game| Self::row_height(game) + RAIL_GAP)
            .sum();
        let let_go = window.mouse_position() - drag.grip - drag.list.origin;
        self.settling = Some(Settling {
            key: drag.key,
            generation: self
                .settling
                .as_ref()
                .map_or(1, |s| s.generation.wrapping_add(1)),
            from: (f32::from(let_go.x), f32::from(let_go.y) - top),
        });
        cx.notify();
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
        }
    }

    fn select(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == page {
            return;
        }
        self.save_pending_edits(window, cx);
        if page == Page::Add {
            self.load_running(cx);
        }
        // Chosen with the pointer, the page comes from its side of the rail.
        // Arrow keys step through pages quickly, so there it is just there.
        self.glides = !window.last_input_was_keyboard();
        if self.glides {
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
        pages.extend([Page::Add, Page::Desktop, Page::General]);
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
        glyph: &'static str,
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
            .items_center()
            .gap(px(12.))
            .h(px(if note.is_some() {
                NOTED_ROW_HEIGHT
            } else {
                ROW_HEIGHT
            }))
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
            .child(controls::icon(glyph, cx))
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
                window.focus(&this.rail_focus, cx);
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

    /// Put a rail row at `top`, its place in the rail in px. When its place
    /// changes (a game added, removed or dragged past it) it glides there
    /// from where it is.
    fn place(row: impl IntoElement, key: String, top: f32, moves: bool) -> impl IntoElement {
        div().flex_shrink_0().child(row).with_spring(
            ElementId::Name(key.into()),
            glide(px(top), moves),
            move |row, at| row.relative().top(at - px(top)),
        )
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
                .px(px(12.))
                .pt(px(12.))
                .pb(px(4.))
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
        let moves = self.glides || drag.is_some();

        let mut top = 0.;
        let mut selected = None;
        let mut list = div().id("games").flex().flex_col().gap(px(RAIL_GAP));
        for game in games {
            let key = game.key();
            let height = Self::row_height(game);
            if self.page == Page::Game(key.clone()) {
                selected = Some((HEADING_HEIGHT + RAIL_GAP + top, height));
            }
            list = list.child(Self::place(
                self.game_row(game, active_key.as_deref() == Some(&key), theme, window, cx),
                format!("place-{key}"),
                top,
                moves,
            ));
            top += height + RAIL_GAP;
        }
        let config_ok = self.config.is_ok();
        let mut top = if config_ok {
            HEADING_HEIGHT + RAIL_GAP + top
        } else {
            8.
        };
        let mut fixed = |page: Page, glyph, label: &'static str, cx: &mut Context<Self>| {
            if self.page == page {
                selected = Some((top, ROW_HEIGHT));
            }
            let row = self.rail_item(
                label.into(),
                page,
                glyph,
                label.into(),
                None,
                false,
                theme,
                window,
                cx,
            );
            let row = Self::place(row, format!("place-{label}"), top, moves);
            top += ROW_HEIGHT + RAIL_GAP;
            if label == "Add a game" {
                top += DIVIDER_HEIGHT + RAIL_GAP;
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

        // One fill for the selected page (Jakub: a tab indicator travels
        // between tabs). It carries the eye from the old page to the new one.
        let fill = selected.map(|(top, height)| {
            div()
                .absolute()
                .left_0()
                .right_0()
                .child(
                    div()
                        .w_full()
                        .rounded(space::RADIUS_CONTROL)
                        .bg(theme.selected)
                        .with_spring("height", glide(px(height), moves), gpui::Styled::h),
                )
                .with_spring("selected", glide(px(top), moves), gpui::Styled::top)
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
            .pb(px(12.))
            .overflow_y_scroll()
            .border_r_1()
            .border_color(theme.hairline)
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(px(RAIL_GAP))
                    .children(fill)
                    .when_some(pages, |d, (add, desktop)| {
                        d.child(heading("Games"))
                            .when(!self.games().is_empty(), |d| {
                                d.child(list.on_drag_move(cx.listener(
                                    |this, event: &DragMoveEvent<GameDrag>, _, cx| {
                                        this.drag_game(event, cx);
                                    },
                                )))
                            })
                            .child(add)
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .h(px(1.))
                                    .mx(px(12.))
                                    .my(px(8.))
                                    .bg(theme.hairline),
                            )
                            .child(desktop)
                    })
                    .when(!config_ok, |d| d.pt(px(8.)))
                    .child(general),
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
        let grab = GameDrag {
            key: key.clone(),
            name: name.clone(),
        };
        let view = cx.entity().downgrade();
        let row = self
            .rail_item(
                format!("rail-{key}").into(),
                Page::Game(key.clone()),
                glyph::GAME,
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
            .on_drag(grab, move |grab, grip, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    let to = this.games().iter().position(|g| g.key() == grab.key);
                    this.settling = None;
                    this.glides = true;
                    this.drag = Some(RailDrag {
                        key: grab.key.clone(),
                        grip,
                        to: to.unwrap_or_default(),
                        list: Bounds::default(),
                    });
                    cx.notify();
                });
                cx.new(|_| GameDragView {
                    name: grab.name.clone(),
                })
            });
        if let Some(settling) = self.settling.as_ref().filter(|s| s.key == key) {
            let (x, y) = settling.from;
            row.with_spring(
                ("settle", settling.generation),
                gpui::SpringAnimation::new(motion::GLIDE)
                    .to(gpui::AnimationPhase(0.))
                    .from(gpui::AnimationPhase(1.)),
                move |row, away| row.relative().left(px(x * away.0)).top(px(y * away.0)),
            )
            .into_any_element()
        } else if let Some((_, generation)) = self.arrived.as_ref().filter(|(k, _)| *k == key) {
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
                self.preset_items("Leave alone", current)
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

    fn toggle_picker(&mut self, picker: Picker, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker == Some(picker) {
            self.close_picker(window, cx);
            return;
        }
        if self
            .picker_closed
            .take()
            .is_some_and(|(p, at)| p == picker && at.elapsed() < REOPEN_GUARD)
        {
            return;
        }
        // A list that failed may work now: GG started, a display woke up.
        match picker {
            Picker::Monitor if matches!(self.displays, Load::Failed(_)) => self.load_displays(cx),
            Picker::Sonar | Picker::DesktopSonar if matches!(self.presets, Load::Failed(_)) => {
                self.load_presets(cx);
            }
            _ => {}
        }
        let (_, selected) = self.picker_items(picker);
        self.picker = Some(picker);
        self.picker_generation = self.picker_generation.wrapping_add(1);
        self.picker_fade = !window.last_input_was_keyboard();
        self.highlight = selected.unwrap_or(0);
        window.focus(&self.menu_focus, cx);
        cx.notify();
    }

    fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = self.picker.take() {
            window.focus(&self.triggers[picker.index()], cx);
            cx.notify();
        }
    }

    fn pick(&mut self, picker: Picker, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (items, _) = self.picker_items(picker);
        let value = if index == 0 {
            None
        } else {
            items.get(index).map(|item| item.label.to_string())
        };
        self.close_picker(window, cx);
        match picker {
            Picker::Monitor => {
                self.save_game(Field::Page, window, cx, |game| game.monitor = value);
            }
            Picker::Sonar => self.set_game_preset(value, window, cx),
            Picker::DesktopSonar => self.set_desktop_preset(value, window, cx),
        }
    }

    fn on_menu_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.picker else { return };
        let last = self.picker_items(picker).0.len().saturating_sub(1);
        match event.keystroke.key.as_str() {
            "down" => self.highlight = (self.highlight + 1).min(last),
            "up" => self.highlight = self.highlight.saturating_sub(1),
            "home" => self.highlight = 0,
            "end" => self.highlight = last,
            "enter" | "space" => {
                cx.stop_propagation();
                self.pick(picker, self.highlight, window, cx);
                return;
            }
            "escape" | "tab" => self.close_picker(window, cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn render_picker(
        &self,
        picker: Picker,
        label: &'static str,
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
            label,
            open,
            disabled,
            &self.triggers[picker.index()],
            theme,
            cx,
        )
        .when(!disabled, |d| {
            d.on_click(cx.listener(move |this, _, window, cx| {
                this.toggle_picker(picker, window, cx);
            }))
        });
        let view = cx.entity().downgrade();
        let on_pick: OnSelect = Rc::new(move |index, window, cx| {
            let _ = view.update(cx, |this, cx| this.pick(picker, index, window, cx));
        });
        div()
            .relative()
            .w(px(FIELD_WIDTH))
            .flex_shrink_0()
            .child(trigger)
            .when(open, |d| {
                d.child(
                    deferred(
                        anchored()
                            .position_mode(gpui::AnchoredPositionMode::Local)
                            .position(point(px(0.), space::CONTROL + px(4.)))
                            .snap_to_window_with_margin(px(8.))
                            .child(
                                div()
                                    .w(px(FIELD_WIDTH))
                                    .track_focus(&self.menu_focus)
                                    .on_key_down(cx.listener(Self::on_menu_key))
                                    .on_mouse_down_out(cx.listener(move |this, _, _, cx| {
                                        if this.picker == Some(picker) {
                                            this.picker = None;
                                            this.picker_closed = Some((picker, Instant::now()));
                                            cx.notify();
                                        }
                                    }))
                                    .child(self.fade_in(controls::picker_menu(
                                        "picker-menu",
                                        &items,
                                        selected,
                                        self.highlight,
                                        theme,
                                        cx,
                                        &on_pick,
                                    ))),
                            ),
                    )
                    .with_priority(1),
                )
            })
    }

    /// The open dropdown, arriving over 120 ms when the pointer opened it:
    /// it fades in while settling 4 px down from its trigger, so it reads as
    /// coming out of the field above it (gpui cannot scale a div, which is
    /// how Emil anchors a popover to its trigger). Ease-out, so it moves on
    /// the first frame. Closing is instant: the user has already moved on.
    fn fade_in(&self, menu: gpui::Stateful<Div>) -> AnyElement {
        if !self.picker_fade {
            return menu.into_any_element();
        }
        menu.arrive(
            ("picker-fade", self.picker_generation),
            Arrival::new(motion::MICRO).from(0., -motion::MENU_DROP),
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
        Some(if problem.again == 0 {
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

    /// A preset field: a dropdown while GG answers, a text field when it
    /// doesn't, so a name can still be typed.
    fn preset_control(
        &self,
        picker: Picker,
        field: Field,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let (input, label) = match picker {
            Picker::DesktopSonar => (&self.desktop_sonar_input, "Desktop Sonar preset"),
            _ => (&self.sonar_input, "Sonar Game preset"),
        };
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
                self.render_picker(picker, label, false, theme, cx),
                vec![controls::secondary("Loading presets from GG…", theme)],
                theme,
            ),
            Load::Ready(_) => self.stack(
                field,
                self.render_picker(picker, label, false, theme, cx),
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
                Some("Latch shows it in the tray menu and in toasts.".into()),
                false,
                self.stack(Field::Name, self.name_input.clone(), Vec::new(), theme),
                theme,
            ))
            .child(controls::row(
                "Executable",
                Some("Latch watches for this file name.".into()),
                false,
                self.stack(Field::Exe, self.exe_input.clone(), Vec::new(), theme),
                theme,
            ))
            .child(controls::row(
                "HDR",
                Some("Latch sets HDR this way while the game runs.".into()),
                false,
                controls::segmented(
                    "hdr",
                    &["Leave alone", "On", "Off"],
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
                    "Latch uses it when HDR is set to On or Off.".into()
                } else {
                    "The display where Latch changes HDR.".into()
                }),
                hdr_unset,
                self.stack(
                    Field::Page,
                    self.render_picker(Picker::Monitor, "Monitor", hdr_unset, theme, cx),
                    monitor_notes,
                    theme,
                ),
                theme,
            ))
            .child(controls::row(
                "Sonar Game preset",
                Some("Latch selects it in SteelSeries GG while the game runs.".into()),
                false,
                self.preset_control(Picker::Sonar, Field::Sonar, theme, cx),
                theme,
            ))
            .child(controls::row(
                "Compatibility restart",
                Some(
                    if compat_disabled {
                        "Set HDR to On to use this. It is for games that read HDR only at launch."
                    } else {
                        "Some games read HDR only at launch. If HDR was off when such a game \
                         started, Latch turns it on, then closes and reopens the game once."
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
                            controls::secondary(
                                format!(
                                    "Removes {} from the list. The game itself stays installed.",
                                    game.exe
                                ),
                                theme,
                            )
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

    #[allow(clippy::too_many_lines)] // one element tree; splitting it scatters the layout
    fn render_add(&self, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mono = Fonts::global(cx).mono.clone();
        let theme = *theme;
        let empty = self.games().is_empty();
        let filter = self.add_filter.trim().to_lowercase();
        let configured: Vec<String> = self.games().iter().map(Game::key).collect();

        let list: AnyElement = match &self.running {
            Load::Loading => {
                controls::secondary("Looking for running apps…", &theme).into_any_element()
            }
            Load::Failed(error) => controls::attention(error.clone(), &theme).into_any_element(),
            Load::Ready(running) => {
                let matches: Vec<String> = running
                    .iter()
                    .filter(|exe| !configured.contains(&exe.to_lowercase()))
                    .filter(|exe| filter.is_empty() || exe.to_lowercase().contains(&filter))
                    .take(RUNNING_LIMIT)
                    .cloned()
                    .collect();
                if matches.is_empty() {
                    controls::secondary(
                        if filter.is_empty() {
                            "No running apps to add. Start the game, then come back."
                        } else {
                            "No running app matches. Press Enter to add it as typed."
                        },
                        &theme,
                    )
                    .into_any_element()
                } else {
                    div()
                        .flex()
                        .flex_col()
                        .children(matches.into_iter().enumerate().map(|(index, exe)| {
                            let label: SharedString = format!("Add {exe}").into();
                            let group: SharedString = format!("running-{index}").into();
                            let focus = window
                                .use_keyed_state(("running-focus", index), cx, |_, cx| {
                                    cx.focus_handle().tab_stop(true)
                                })
                                .read(cx)
                                .clone();
                            let ringed =
                                focus.is_focused(window) && window.last_input_was_keyboard();
                            div()
                                .id(("running", index))
                                .role(gpui::Role::Button)
                                .aria_label(label)
                                .group(group.clone())
                                .track_focus(&focus)
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(12.))
                                .h(px(36.))
                                .px(px(10.))
                                .rounded(space::RADIUS_CONTROL)
                                .border_1()
                                .border_color(gpui::transparent_black())
                                .cursor_pointer()
                                .focus_visible(move |s| s.border_color(theme.focus))
                                .child(feel(Look::fill(
                                    gpui::transparent_black(),
                                    theme.hover,
                                    theme.pressed,
                                    space::RADIUS_CONTROL,
                                )))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .font_family(mono.clone())
                                        .text_size(type_size::BODY)
                                        .line_height(px(20.))
                                        .text_color(theme.text)
                                        .child(exe.clone()),
                                )
                                // One plus per row is noise, so it shows under
                                // the pointer and with keyboard focus.
                                .child(
                                    controls::icon(glyph::ADD, cx)
                                        .text_color(theme.text)
                                        .opacity(if ringed { 1. } else { 0. })
                                        .group_hover(group, |s| s.opacity(1.)),
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.add_game(&exe, window, cx);
                                }))
                        }))
                        .into_any_element()
                }
            }
        };

        let typed = self.add_filter.clone();
        div()
            .flex()
            .flex_col()
            .child(Self::page_title("Add a game", &theme))
            .child(controls::secondary(
                if empty {
                    "No games yet. Type a game's file name, or pick it from the apps running now."
                } else {
                    "Type the game's file name, or pick it from the apps running now."
                },
                &theme,
            ))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .pt(px(16.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .flex_1()
                            .min_w_0()
                            .child(self.add_input.clone())
                            .children(self.problem_at(Field::Add, &theme)),
                    )
                    .child(
                        // Enabled even when empty: a click then says what to
                        // type, where a dimmed button would say nothing.
                        controls::icon_button(
                            "add",
                            glyph::ADD,
                            "Add game",
                            Tone::Primary,
                            false,
                            &theme,
                            cx,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.add_game(&typed, window, cx);
                            },
                        )),
                    ),
            )
            .child(controls::section("Running now", &theme))
            .child(list)
            .into_any_element()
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
                "Latch sets these when no configured game is running.",
                theme,
            ))
            .child(div().h(px(8.)))
            .child(controls::row(
                "HDR",
                Some("Restore previous puts back what each display had before the game.".into()),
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
                Some("Restore previous selects the preset that was active before the game.".into()),
                false,
                self.preset_control(Picker::DesktopSonar, Field::DesktopSonar, theme, cx),
                theme,
            ))
            .children(self.page_problem(theme))
            .into_any_element()
    }

    #[allow(clippy::too_many_lines)] // one element tree; splitting it scatters the layout
    fn render_general(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let status = Live::get(cx).status.clone();
        let mono = Fonts::global(cx).mono.clone();
        let config = self.config.as_ref().ok();
        let editable = config.is_some();
        let toasts = config.is_some_and(|c| c.general.toasts);
        let check_updates = config.is_some_and(|c| c.general.check_updates);

        let (update_text, update_failed): (SharedString, bool) = match &status.update {
            UpdateStatus::Idle => ("Not checked since Latch started.".into(), false),
            UpdateStatus::Checking => ("Checking…".into(), false),
            UpdateStatus::UpToDate => ("Latch is up to date.".into(), false),
            UpdateStatus::Installing { version } => (
                format!("Installing {version}. Latch restarts when it is done.").into(),
                false,
            ),
            UpdateStatus::Deferred { version } => (
                format!("Latch {version} installs when the game closes.").into(),
                false,
            ),
            UpdateStatus::Failed(message) => (sentence(message).into(), true),
        };
        let busy = matches!(
            status.update,
            UpdateStatus::Checking
                | UpdateStatus::Installing { .. }
                | UpdateStatus::Deferred { .. }
        );
        let autostart = status.autostart;
        let path_note = |path: &Path| -> SharedString { path.display().to_string().into() };
        let file_row = |id: &'static str,
                        glyph: &'static str,
                        label: &'static str,
                        path: PathBuf,
                        cx: &mut Context<Self>| {
            let shown = path_note(&path);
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
                                .text_size(type_size::BODY)
                                .line_height(px(20.))
                                .text_color(theme.text)
                                .child(label),
                        )
                        .child(
                            div()
                                .truncate()
                                .font_family(mono.clone())
                                .text_size(type_size::SECONDARY)
                                .line_height(px(16.))
                                .text_color(theme.text_secondary)
                                .child(shown),
                        ),
                )
                .child(
                    controls::icon_button(id, glyph, "Open", Tone::Quiet, false, theme, cx)
                        .on_click(
                            cx.listener(move |_, _, _, cx| Live::get(cx).services.open_path(&path)),
                        ),
                )
        };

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
                            format!("Latch can't read the config file. {error}"),
                            theme,
                        ))
                        .child(controls::secondary(
                            "Fix it in a text editor and save. This window reloads it when you come back.",
                            theme,
                        )),
                )
            })
            .child(controls::row(
                "Show toasts",
                Some("Latch shows a notification when a game engages or releases.".into()),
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
                Some("Latch starts in the tray when you sign in.".into()),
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
            .child(controls::row(
                "Check for updates daily",
                Some("Latch looks for a new release on GitHub once a day.".into()),
                !editable,
                controls::switch(
                    "updates",
                    check_updates,
                    !editable,
                    "Check for updates daily",
                    theme,
                    cx,
                    Rc::new(cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
                        this.save(Field::Page, cx, |c| c.general.check_updates = on);
                    })),
                ),
                theme,
            ))
            .child(controls::row_with(
                "Updates",
                (!update_failed).then(|| {
                    controls::secondary(update_text.clone(), theme)
                        .swap("update-status", update_text.clone())
                }),
                false,
                controls::busy_button("check-now", glyph::SYNC, "Check now", Tone::Quiet, busy, theme).when(
                    !busy,
                    |d| {
                        d.on_click(cx.listener(|_, _, _, cx| {
                            Live::get(cx).services.check_for_updates();
                        }))
                    },
                ),
                theme,
            ))
            .when(update_failed, |d| {
                d.child(div().pt(px(8.)).child(
                    controls::attention(update_text, theme).arrive(
                        "update-failed",
                        Arrival::new(motion::MICRO).from(0., -motion::SWAP_RISE),
                    ),
                ))
            })
            .children(self.page_problem(theme))
            .child(self.render_detection(theme, cx))
            .child(controls::section("Files", theme))
            .child(file_row("open-config", glyph::FILE, "Config file", self.path.clone(), cx))
            .child(file_row("open-log", glyph::LOG, "Log", paths::log_path(), cx))
            .child(
                div()
                    .pt(space::SECTION_GAP)
                    .child(controls::secondary(format!("Latch {}", status.version), theme)),
            )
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
        let lag = format!(
            "Latch checks for games every {seconds:.1} seconds, so HDR and Sonar can change up to \
             that long after a game starts or quits."
        );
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
            (Detection::Events, _) => Some("Windows tells Latch as a game starts or quits.".into()),
            (_, DetectionMode::Polling) => Some(lag.clone().into()),
            (Detection::Fallback(Fallback::SignOutPending), _) => Some(
                format!(
                    "Your account has event access from your next sign-in. Sign out of Windows \
                     and back in to switch. Until then Latch checks for games every {seconds:.1} \
                     seconds."
                )
                .into(),
            ),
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
                    format!(
                        "{} Latch checks for games every {seconds:.1} seconds until events \
                         work, and keeps trying.",
                        sentence(message)
                    ),
                    theme,
                )));
            }
            Detection::Fallback(Fallback::NeedsAccess) => {
                body = body.child(Self::render_access_note(
                    AccessStep::Narrow,
                    &grant,
                    &lag,
                    theme,
                    cx,
                ));
            }
            Detection::Fallback(Fallback::NeedsGroup(_)) => {
                body = body.child(Self::render_access_note(
                    AccessStep::Group,
                    &grant,
                    &lag,
                    theme,
                    cx,
                ));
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
                Some(
                    "Remove what Latch's admin step added to Windows. Latch switches to polling."
                        .into(),
                ),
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
            GrantStatus::Removed => {
                rows.push(div().pt(px(8.)).child(controls::secondary(
                    "Event access removed. Latch is polling.",
                    theme,
                )));
            }
            GrantStatus::Failed(message)
                if !matches!(
                    detection,
                    Detection::Fallback(Fallback::NeedsAccess | Fallback::NeedsGroup(_))
                ) =>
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
    /// `step` is the narrow grant first, or the group when Windows refused
    /// the narrow one.
    fn render_access_note(
        step: AccessStep,
        grant: &GrantStatus,
        lag: &str,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let waiting = *grant == GrantStatus::Waiting;
        let (title, detail, allow) = if step == AccessStep::Group {
            (
                "Windows refused the narrow grant on this PC.",
                "Latch can add your account to Windows' Performance Log Users group instead. \
                 That takes one more admin step and works from your next sign-in. The group \
                 also lets other apps you run read Windows performance traces.",
                "Use the group…",
            )
        } else {
            (
                "Event-driven detection needs a one-time admin step.",
                "Windows lets your account start Latch's own event session and see programs \
                 start, and nothing else. Latch then hears about a game as it starts, instead of \
                 checking on a timer. It works right away, and you can remove it here later.",
                "Allow…",
            )
        };
        let outcome = match grant {
            GrantStatus::Cancelled => Some(controls::secondary(
                "Windows did not get approval, so Latch keeps polling. You can ask again.",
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
                                allow
                            },
                            Tone::Primary,
                            waiting,
                            theme,
                        )
                        .when(!waiting, |d| {
                            d.on_click(cx.listener(move |_, _, _, cx| {
                                Live::get(cx).services.event_access(step);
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
        cx: &App,
    ) -> impl IntoElement {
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
                let text = format!("{label}: {error}");
                let fact = controls::attention(text.clone(), theme);
                facts.push(fact.swap(label, text).into_any_element());
            } else if let Some(state) = &status.state {
                let text = format!("{label} {}", state.value);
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
                    .flex_shrink_0()
                    .text_size(type_size::SECONDARY)
                    .line_height(px(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text)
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
                    "Latch adds games by their .exe file".into(),
                    Some("Drop the game's .exe, or a shortcut to it.".into()),
                ),
                ([], [one]) => (format!("{one} is already in the list").into(), None),
                ([], _) => ("These games are already in the list".into(), None),
                ([one], _) => (format!("Drop to add {one}").into(), None),
                (many, _) => (format!("Drop to add {} games", many.len()).into(), None),
            };
        let detail = detail.or_else(|| {
            (drag.skipped > 0)
                .then(|| "Latch skips files that are not an .exe or a shortcut to one.".into())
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

        let page: AnyElement = match self.page.clone() {
            Page::Game(key) => match self.game(&key).cloned() {
                Some(game) => self.render_game(&game, &theme, cx),
                None => controls::nothing(),
            },
            Page::Add => self.render_add(&theme, window, cx),
            Page::Desktop => self.render_desktop(&theme, cx),
            Page::General => self.render_general(&theme, cx),
        };

        // A page chosen with the pointer comes in from its side of the rail.
        let page = div().child(page).arrive(
            ("page", self.turn.0),
            Arrival::new(if self.turn.0 == 0 {
                Duration::from_millis(1)
            } else {
                motion::PAGE
            })
            .from(0., motion::PAGE_TRAVEL * self.turn.1),
        );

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
                this.drop_files(paths, window, cx);
            }))
            // Let go anywhere: the rows already show where the game lands.
            .on_drop(cx.listener(|this, drag: &GameDrag, window, cx| {
                this.drop_game(drag, window, cx);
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
                cx,
            ))
            .when_some(
                self.file_drag.clone().filter(|_| self.config.is_ok()),
                |d, drag| d.child(Self::render_drop(&drag, &theme)),
            )
    }
}
