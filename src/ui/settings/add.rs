//! Add a game: one search field over installed games and running apps.
//!
//! The field works as a combo box. It keeps the focus while the arrow keys
//! move a highlight in the list under it, Enter takes the highlighted row,
//! and Escape closes the list. When Latch can only guess a game's exe, the
//! list asks which file runs it before adding anything, because a wrong name
//! would never engage and never say so.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, Context, FocusHandle, Focusable as _, KeyDownEvent, MouseButton,
    Pixels, ScrollStrategy, SharedString, Stateful, Window, div, prelude::*, px, uniform_list,
};

use super::{Field, Page, SettingsView, file_dialog, normalize_exe, platform, typed_path};
use crate::core::config::exe_stem;
use crate::core::game_search::{self, Found, file_name};
use crate::core::stores::FoundGame;
use crate::ui::Live;
use crate::ui::app_icon::{AppIcon, AppIcons};
use crate::ui::controls::{self, Tone};
use crate::ui::motion::{Arrival, Look, MotionExt as _, feel};
use crate::ui::text_input::{Dropdown, Revert};
use crate::ui::theme::{Fonts, TITLEBAR, Theme, glyph, motion, size as type_size, space};

/// A row holds a name over a file name, like the rail's.
const ROW: f32 = 48.;
/// The most rows the list shows at once. The half row hints at more.
const ROWS: f32 = 6.5;
/// A game's files take the place of its row, so the second half of a double
/// click, or a held Enter, would land on one unread. This long passes first.
const READ_FOR: Duration = Duration::from_millis(600);
/// Page Up and Page Down move this many rows.
const PAGE: usize = 5;

/// One row of the search.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Row {
    /// By index in the finds.
    Found(usize),
    /// Add what someone typed, by this file name.
    Typed(String),
}

/// The search's state: what someone could add, and the open list.
#[derive(Default)]
pub(super) struct Search {
    /// The last visit's finds stay until the new scan ends.
    finds: Option<Vec<Found>>,
    scanning: bool,
    typed: String,
    open: bool,
    rows: Vec<Row>,
    /// The highlighted row. None until someone types a good match or moves, so
    /// a stray Enter adds nothing.
    at: Option<usize>,
    /// The game that needs an exe from the user; the list then shows its files.
    choosing: Option<FoundGame>,
    /// Counts steps the pointer took into a game's files (1) and back (-1), so
    /// each side of the step arrives once, from where it lies.
    step: (u64, f32),
    /// When the question appeared, or someone last answered it too soon.
    asked: Option<Instant>,
    scroll: gpui::UniformListScrollHandle,
}

/// What a row shows.
struct RowLook {
    icon: AnyElement,
    title: SharedString,
    /// The title holds a file name.
    mono: bool,
    /// The second line, in the file names' face.
    detail: Option<SharedString>,
    /// At the right edge: the store, or what sets the row apart.
    note: Option<SharedString>,
}

impl SettingsView {
    // State ---------------------------------------------------------------

    /// Look again for installed games and running apps, in the background.
    /// The last finds stay up meanwhile.
    pub(super) fn scan_games(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.search.scanning, true) {
            return;
        }
        let services = Live::get(cx).services.clone();
        cx.spawn(async move |this, cx| {
            let finds = cx
                .background_executor()
                .spawn(async move { services.games_to_add() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.search.scanning = false;
                if this.search.finds.as_ref() == Some(&finds) {
                    return cx.notify();
                }
                if this.search.choosing.is_some() {
                    // The highlight sits on that game's files.
                    this.search.finds = Some(finds);
                    return;
                }
                // The open list may have a highlighted row: stay on it.
                let old = this.search.finds.replace(finds);
                let on = this.highlighted_in(old.as_deref()).cloned();
                this.list_rows();
                if let Some(at) = on.and_then(|on| this.row_of(&on)) {
                    this.search.at = Some(at);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn search_typed(&mut self, typed: &str, cx: &mut Context<Self>) {
        typed.clone_into(&mut self.search.typed);
        self.search.choosing = None;
        self.search.open = true;
        self.list_rows();
        self.search.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    /// The field got the focus, or a click with its list closed.
    pub(super) fn open_search(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.search.open {
            return;
        }
        self.search.open = true;
        self.search.choosing = None;
        // The list comes out of the field the way the dropdowns do.
        self.picker_generation = self.picker_generation.wrapping_add(1);
        self.picker_fade = !window.last_input_was_keyboard();
        self.list_rows();
        self.search.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    pub(super) fn close_search(&mut self, cx: &mut Context<Self>) {
        self.search.open = false;
        self.search.step = (0, 0.);
        if self.search.choosing.take().is_some() {
            self.list_rows();
        }
        cx.notify();
    }

    /// Empty the field and close its list.
    pub(super) fn clear_search(&mut self, cx: &mut Context<Self>) {
        self.add_input
            .update(cx, |input, cx| input.set_text("", cx));
        self.search.typed.clear();
        self.close_search(cx);
    }

    /// Work out the rows for the typed text.
    fn list_rows(&mut self) {
        if self.search.choosing.is_some() {
            return;
        }
        let search = &self.search;
        let blank = search.typed.trim().is_empty();
        let finds = search.finds.as_deref().unwrap_or_default();
        let fits = game_search::matches(finds, &search.typed);
        let only_loose = fits.iter().all(|(fit, _)| fit.is_loose());
        let mut fits: Vec<usize> = fits.into_iter().map(|(_, i)| i).collect();
        if blank {
            // Games to add, then those added, then running apps.
            fits.sort_by_key(|&i| (matches!(finds[i], Found::App(_)), self.listed(&finds[i])));
        }
        let by_name = (!blank).then(|| self.typed_exe()).flatten().filter(|exe| {
            let found = fits
                .iter()
                .any(|&i| finds[i].exe().eq_ignore_ascii_case(exe));
            // Someone who types a title does not mean a file name, unless
            // nothing else fits well.
            !found && (self.typed_a_file() || (only_loose && search.finds.is_some()))
        });
        let mut rows: Vec<Row> = fits.into_iter().map(Row::Found).collect();
        if let Some(exe) = by_name {
            // A title typed with a slip more likely means the game.
            let at = if self.typed_a_file() { 0 } else { rows.len() };
            rows.insert(at, Row::Typed(exe));
        }
        // A loose match may miss the game someone meant, so Enter alone
        // never adds one.
        let sure = !matches!(rows.first(), Some(Row::Found(_)) if only_loose);
        self.search.at = (!blank && sure && !rows.is_empty()).then_some(0);
        self.search.rows = rows;
    }

    /// The highlighted find, by its index in `finds`.
    fn highlighted_in<'a>(&self, finds: Option<&'a [Found]>) -> Option<&'a Found> {
        match self.search.rows.get(self.search.at?)? {
            &Row::Found(i) => finds?.get(i),
            Row::Typed(_) => None,
        }
    }

    fn row_of(&self, found: &Found) -> Option<usize> {
        let finds = self.search.finds.as_deref()?;
        let same = |i: usize| {
            finds.get(i).is_some_and(|other| {
                other.name() == found.name() && other.exe().eq_ignore_ascii_case(found.exe())
            })
        };
        self.search
            .rows
            .iter()
            .position(|row| matches!(row, &Row::Found(i) if same(i)))
    }

    /// The file name in the typed text.
    fn typed_exe(&self) -> Option<String> {
        normalize_exe(&format!(
            "{}.exe",
            game_search::typed_stem(&self.search.typed)
        ))
        .ok()
        .filter(|exe| exe.len() > ".exe".len())
    }

    fn typed_a_file(&self) -> bool {
        let typed = self.search.typed.trim().trim_matches('"');
        exe_stem(typed) != typed || game_search::is_path(typed)
    }

    fn has_exe(&self, exe: &str) -> bool {
        self.game(&exe.to_lowercase()).is_some()
    }

    fn listed(&self, found: &Found) -> bool {
        match found {
            Found::Game(game) => game.exes.iter().any(|exe| self.has_exe(file_name(exe))),
            Found::App(app) => self.has_exe(&app.exe),
        }
    }

    /// Rows in the open list: the finds, or a game's files and Browse.
    fn row_count(&self) -> usize {
        match &self.search.choosing {
            Some(game) => game.exes.len() + 1,
            None => self.search.rows.len(),
        }
    }

    // Keys ----------------------------------------------------------------

    fn on_search_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        if keys.modifiers.modified() {
            return;
        }
        let Some(last) = self.row_count().checked_sub(1) else {
            return;
        };
        let at = self.search.at;
        let to = match keys.key.as_str() {
            "down" | "up" if !self.search.open => at,
            "down" => Some(at.map_or(0, |at| (at + 1).min(last))),
            "up" => Some(at.map_or(last, |at| at.saturating_sub(1))),
            "pagedown" => Some(at.map_or(0, |at| (at + PAGE).min(last))),
            "pageup" => Some(at.map_or(0, |at| at.saturating_sub(PAGE))),
            _ => return,
        };
        cx.stop_propagation();
        self.search.open = true;
        self.picker_fade = false;
        self.search.at = to;
        if let Some(to) = to {
            self.search
                .scroll
                .scroll_to_item(to, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    /// Escape goes back one step: from a game's files to the search, then
    /// closes the list, then clears the field.
    fn on_search_escape(&mut self, _: &Revert, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.choosing.is_some() && self.search.open {
            self.back_to_search(window, cx);
        } else if self.search.open {
            self.close_search(cx);
        } else if !self.search.typed.is_empty() {
            self.clear_search(cx);
        } else {
            return;
        }
        cx.stop_propagation();
    }

    fn back_to_search(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.step(-1., window);
        let game = self.search.choosing.take();
        self.list_rows();
        // Back on the game it came from.
        self.search.at = game.and_then(|game| self.row_of(&Found::Game(game)));
        if let Some(at) = self.search.at {
            self.search
                .scroll
                .scroll_to_item(at, ScrollStrategy::Center);
        }
        cx.notify();
    }

    /// The open list swaps the finds for a game's files, or back. Keys skip
    /// the movement.
    fn step(&mut self, side: f32, window: &Window) {
        if !window.last_input_was_keyboard() {
            self.search.step = (self.search.step.0.wrapping_add(1), side);
        }
    }

    /// Enter in the field.
    pub(super) fn search_entered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.search.at {
            Some(at) if self.search.open => self.take_row(at, window, cx),
            _ => self.open_search(window, cx),
        }
    }

    // Picking -------------------------------------------------------------

    fn take_row(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(game) = self.search.choosing.clone() {
            let asked = self.search.asked.replace(Instant::now());
            if asked.is_some_and(|at| at.elapsed() < READ_FOR) {
                return;
            }
            match game.exes.get(at) {
                Some(exe) => self.add_found(&game, &exe.clone(), window, cx),
                None => self.browse(Some(game), window, cx),
            }
            return;
        }
        let finds = self.search.finds.as_deref().unwrap_or_default();
        match self.search.rows.get(at).cloned() {
            Some(Row::Typed(exe)) => {
                let path = typed_path(&self.search.typed, &exe);
                self.add_or_show(&exe, path.as_deref(), None, window, cx);
            }
            Some(Row::Found(i)) => match finds.get(i).cloned() {
                Some(Found::App(app)) => {
                    self.add_or_show(&app.exe, app.path.as_deref(), None, window, cx);
                }
                Some(Found::Game(game)) => {
                    let listed = game
                        .exes
                        .iter()
                        .find(|exe| self.has_exe(file_name(exe)))
                        .cloned();
                    if let Some(exe) = listed {
                        self.add_found(&game, &exe, window, cx);
                    } else if game.sure {
                        self.add_found(&game, game.exe(), window, cx);
                    } else {
                        self.step(1., window);
                        self.search.choosing = Some(game);
                        self.search.asked = Some(Instant::now());
                        // The best guess, so a second Enter takes it.
                        self.search.at = Some(0);
                        self.search.scroll.scroll_to_item(0, ScrollStrategy::Top);
                        cx.notify();
                    }
                }
                None => {}
            },
            None => {}
        }
    }

    fn add_found(
        &mut self,
        game: &FoundGame,
        exe: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_or_show(file_name(exe), Some(exe), Some(&game.name), window, cx);
    }

    /// Add the game that runs as `exe`, or show its page if the list has it.
    fn add_or_show(
        &mut self,
        exe: &str,
        path: Option<&Path>,
        name: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = exe.to_lowercase();
        if self.has_exe(exe) {
            // Picking a listed game finds its icon too.
            if let Some(path) = path {
                AppIcons::learn(cx, &key, path);
            }
            self.clear_search(cx);
            self.select(Page::Game(key), window, cx);
        } else {
            let name = name.filter(|name| !name.eq_ignore_ascii_case(exe_stem(exe)));
            self.add_game(exe, path, name.map(str::to_owned), window, cx);
        }
        // The field that had the focus went with the page.
        if self.page != Page::Add {
            window.focus(&self.rail_focus, cx);
        }
    }

    /// Open Windows' file window to find games' exes, and add what it picks.
    /// For `game`, it opens in that game's folder and the pick gets its name.
    fn browse(&mut self, game: Option<FoundGame>, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.browsing, true) {
            return;
        }
        let owner = platform::hwnd(window).map(|hwnd| hwnd.0 as isize);
        let folder: Option<PathBuf> = game.as_ref().map(|game| game.folder.clone());
        let (tx, rx) = async_channel::bounded(1);
        // A thread of its own: the file window blocks it until it closes.
        std::thread::spawn(move || {
            let _ = tx.send_blocking(file_dialog::pick_exes(owner, folder.as_deref()));
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = rx.recv().await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.browsing = false;
                match (picked, game) {
                    (Ok(Ok(paths)), _) if paths.is_empty() => {}
                    (Ok(Ok(paths)), Some(game)) if paths.len() == 1 => {
                        match Self::games_in(&paths).0.first() {
                            Some((_, exe)) => this.add_found(&game, exe, window, cx),
                            None => this.add_files(&paths, window, cx),
                        }
                    }
                    (Ok(Ok(paths)), _) => {
                        this.add_files(&paths, window, cx);
                        // The button that had the focus went with the page.
                        if this.page != Page::Add {
                            window.focus(&this.rail_focus, cx);
                        }
                    }
                    (failed, _) => {
                        log::warn!("settings: the file window failed: {failed:?}");
                        this.set_problem(
                            Field::Add,
                            "Windows could not open its file window. Type the file name instead."
                                .to_owned(),
                            cx,
                        );
                    }
                }
            });
        })
        .detach();
    }

    // Drawing -------------------------------------------------------------

    /// The field's list, as the field asks for it while it draws.
    pub(super) fn search_dropdown(cx: &Context<Self>) -> Dropdown {
        let view = cx.weak_entity();
        std::rc::Rc::new(move |field, window: &mut Window, cx: &mut App| {
            view.update(cx, |this, cx| this.render_search_list(field, window, cx))
                .ok()
                .flatten()
        })
    }

    pub(super) fn search_focus(&self, cx: &App) -> FocusHandle {
        self.add_input.focus_handle(cx)
    }

    pub(super) fn render_add(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .child(Self::page_title("Add a game", theme))
            .child(controls::secondary(
                "Installed games and running apps.",
                theme,
            ))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .pt(px(16.))
                    .child(
                        div()
                            .id("search")
                            .flex_1()
                            .min_w_0()
                            .capture_action(cx.listener(Self::on_search_escape))
                            .on_key_down(cx.listener(Self::on_search_key))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| this.open_search(window, cx)),
                            )
                            .child(self.add_input.clone()),
                    )
                    .child(
                        controls::icon_button(
                            "browse",
                            glyph::BROWSE,
                            "Browse…",
                            Tone::Quiet,
                            false,
                            theme,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.browse(None, window, cx))),
                    ),
            )
            // Nothing goes under the open list: the list lies in the page,
            // not over it, so anything after it would draw on top.
            .when(!self.search.open, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .pt(px(8.))
                        .children(self.problem_at(Field::Add, theme))
                        .child(controls::secondary(
                            "Missing one? Drop its .exe or a shortcut here.",
                            theme,
                        )),
                )
            })
            .into_any_element()
    }

    /// The open list under the field, or `None` while closed.
    fn render_search_list(
        &mut self,
        field: Option<Bounds<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.search.open || self.page != Page::Add {
            return None;
        }
        let theme = crate::ui::theme(window, cx);
        let count = self.row_count();
        let heading = self.search_heading(&theme, cx);
        // As tall as its rows, as long as that fits above the status bar.
        let bottom = field.map_or(TITLEBAR * 5., |field| field.bottom() + px(6.));
        let chrome = f32::from(space::LIST_GAP) * 2.
            + f32::from(super::STATUS_BAR)
            + 10.
            + if heading.is_some() { 36. } else { 0. };
        let room = f32::from(window.viewport_size().height - bottom) - chrome;
        #[allow(clippy::cast_precision_loss)] // hundreds of rows at most
        let rows = (count as f32).min(ROWS).min((room / ROW).max(1.5));
        let label: SharedString = self.search.choosing.as_ref().map_or_else(
            || "Games and running apps".into(),
            |game| format!("Which file runs {}?", game.name).into(),
        );
        let list = (count > 0).then(|| {
            uniform_list(
                "search-rows",
                count,
                cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                    range
                        .map(|at| this.render_search_row(at, count, &theme, window, cx))
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.search.scroll)
            .h(px(rows * ROW))
        });
        let content = div().flex().flex_col().children(heading).children(list);
        let (step, side) = self.search.step;
        let content = if step == 0 {
            content.into_any_element()
        } else {
            let arrival = Arrival::new(motion::MICRO).from(motion::MENU_DROP * side, 0.);
            content.arrive(("step", step), arrival).into_any_element()
        };
        let menu = controls::list_panel("search-list", label, &theme).child(content);
        Some(self.hang(menu, false))
    }

    /// What stands above the rows: a question, a problem, or why no find shows.
    fn search_heading(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let search = &self.search;
        if let Some(game) = &search.choosing {
            return Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(36.))
                    .pl(px(4.))
                    .pr(px(8.))
                    .child(Self::back_button(theme, cx))
                    .child(
                        controls::secondary(format!("Which file runs {}?", game.name), theme)
                            .min_w_0()
                            .truncate(),
                    )
                    .into_any_element(),
            );
        }
        // A problem with the last try, over a list that opened again after it.
        if let Some(problem) = self.problem_at(Field::Add, theme) {
            return Some(
                div()
                    .px(px(8.))
                    .py(px(10.))
                    .child(problem)
                    .into_any_element(),
            );
        }
        let typed_only = matches!(search.rows.as_slice(), [Row::Typed(_)]);
        let text = if search.finds.is_none() && (search.rows.is_empty() || typed_only) {
            "Looking for games…"
        } else if search.rows.is_empty() {
            "Found nothing. Type a file name, or browse."
        } else if typed_only {
            "No match. Add it by file name:"
        } else {
            return None;
        };
        Some(Self::list_message(text, theme).into_any_element())
    }

    /// Back from a game's files. Keys use Escape, so it takes no focus from
    /// the field.
    fn back_button(theme: &Theme, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        div()
            .id("search-back")
            .role(gpui::Role::Button)
            .aria_label("Back")
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(space::RADIUS_CHIP)
            .cursor_pointer()
            .text_color(theme.text)
            .child(
                feel(Look::fill(
                    gpui::transparent_black(),
                    theme.hover,
                    theme.pressed,
                    space::RADIUS_CHIP,
                ))
                .borderless(),
            )
            .child(controls::icon(glyph::BACK, cx).top_0())
            .on_click(cx.listener(|this, _, window, cx| this.back_to_search(window, cx)))
    }

    fn look(&self, at: usize, theme: &Theme, window: &Window, cx: &App) -> RowLook {
        let icon = |path: Option<&Path>, fallback| {
            path.map_or(AppIcon::Missing, |path| AppIcons::exe(path, window, cx))
                .or_glyph(fallback, theme, cx)
        };
        if let Some(game) = &self.search.choosing {
            let Some(exe) = game.exes.get(at) else {
                return RowLook {
                    icon: controls::icon(glyph::BROWSE, cx).into_any_element(),
                    title: "Browse its folder…".into(),
                    mono: false,
                    detail: None,
                    note: None,
                };
            };
            let folder = exe
                .parent()
                .and_then(|dir| dir.strip_prefix(&game.folder).ok())
                .map(|dir| dir.display().to_string())
                .filter(|dir| !dir.is_empty());
            return RowLook {
                icon: icon(Some(exe), glyph::GAME),
                title: file_name(exe).to_owned().into(),
                mono: true,
                detail: folder.map(Into::into),
                note: (at == 0).then(|| "Best guess".into()),
            };
        }
        let finds = self.search.finds.as_deref().unwrap_or_default();
        match self.search.rows.get(at) {
            Some(Row::Typed(exe)) => {
                let listed = self.has_exe(exe);
                RowLook {
                    icon: match typed_path(&self.search.typed, exe) {
                        Some(path) => icon(Some(&path), glyph::ADD),
                        None => controls::icon(glyph::ADD, cx).into_any_element(),
                    },
                    title: exe.clone().into(),
                    mono: true,
                    detail: None,
                    note: listed.then(|| "In your list".into()),
                }
            }
            Some(&Row::Found(i)) if i < finds.len() => {
                let found = &finds[i];
                let listed = self.listed(found);
                let note: SharedString = match found {
                    _ if listed => "In your list".into(),
                    Found::Game(game) => game.store.label().into(),
                    Found::App(_) => "Running".into(),
                };
                match found {
                    Found::Game(game) => {
                        let others = game.exes.len() - 1;
                        let in_list = game.exes.iter().find(|exe| self.has_exe(file_name(exe)));
                        let path = in_list.map_or(game.exe(), PathBuf::as_path);
                        let exe = file_name(path);
                        RowLook {
                            icon: icon(Some(path), glyph::GAME),
                            title: game.name.clone().into(),
                            mono: false,
                            detail: Some(match others {
                                _ if game.sure || listed => exe.to_owned().into(),
                                0 => format!("{exe}, a guess").into(),
                                1 => format!("{exe} or 1 other").into(),
                                n => format!("{exe} or {n} others").into(),
                            }),
                            note: Some(note),
                        }
                    }
                    Found::App(app) => RowLook {
                        icon: icon(app.path.as_deref(), glyph::APP),
                        title: app.exe.clone().into(),
                        mono: true,
                        detail: None,
                        note: Some(note),
                    },
                }
            }
            _ => RowLook {
                icon: controls::nothing(),
                title: SharedString::default(),
                mono: false,
                detail: None,
                note: None,
            },
        }
    }

    fn render_search_row(
        &self,
        at: usize,
        count: usize,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = *theme;
        let fonts = Fonts::global(cx).clone();
        let RowLook {
            icon,
            title,
            mono,
            detail,
            note,
        } = self.look(at, &theme, window, cx);
        let highlighted = self.search.at == Some(at);
        let spoken: Vec<&str> = [Some(&title), detail.as_ref(), note.as_ref()]
            .into_iter()
            .flatten()
            .map(AsRef::as_ref)
            .collect();
        let secondary = |text: SharedString| {
            div()
                .text_size(type_size::SECONDARY)
                .line_height(px(16.))
                .text_color(theme.text_secondary)
                .child(text)
        };
        div()
            .id(("search-row", at))
            .role(gpui::Role::ListBoxOption)
            .aria_label(spoken.join(", "))
            .aria_selected(highlighted)
            .aria_position_in_set(at + 1)
            .aria_size_of_set(count)
            .when(
                highlighted,
                gpui::StatefulInteractiveElement::aria_active_descendant,
            )
            .flex()
            .items_center()
            .gap(px(12.))
            .w_full()
            .h(px(ROW))
            .px(px(8.))
            .rounded(space::RADIUS_CHIP)
            .cursor_pointer()
            .text_color(theme.text)
            .child(feel(Look::option(highlighted, &theme)).borderless())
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
                            .when(mono, |d| d.font_family(fonts.mono.clone()))
                            .text_size(type_size::BODY)
                            .line_height(px(20.))
                            .child(title),
                    )
                    .when_some(detail, |d, detail| {
                        d.child(secondary(detail).truncate().font_family(fonts.mono.clone()))
                    }),
            )
            .when_some(note, |d, note| d.child(secondary(note).flex_shrink_0()))
            .on_click(cx.listener(move |this, _, window, cx| this.take_row(at, window, cx)))
            .into_any_element()
    }
}
