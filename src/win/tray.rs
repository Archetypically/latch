//! The notification-area icon and its right-click menu.
//!
//! Runs on its own thread with its own hidden window and message loop, so it
//! never shares gpui's event loop. Other threads talk to it only through
//! [`Tray::update`] and [`Tray::shutdown`], which store state and post a
//! message; everything Win32 happens on the tray thread.

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::CreateBitmap;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, GetSystemMetricsForDpi, SystemParametersInfoForDpi,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
    NIN_SELECT, NINF_KEY, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER,
    Shell_NotifyIconGetRect, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DestroyWindow, DispatchMessageW, GetMessageW, GetSystemMetrics, HICON, HMENU,
    ICONINFO, MENU_ITEM_FLAGS, MENUITEMINFOW, MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING,
    MIIM_BITMAP, MSG, NONCLIENTMETRICSW, PostMessageW, PostQuitMessage, RegisterClassExW,
    RegisterWindowMessageW, SM_CXSMICON, SM_MENUDROPALIGNMENT, SPI_GETHIGHCONTRAST,
    SPI_GETNONCLIENTMETRICS, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetForegroundWindow,
    SetMenuDefaultItem, SetMenuItemInfoW, SystemParametersInfoW, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTALIGN, TPM_RIGHTBUTTON, TrackPopupMenuEx,
    TranslateMessage, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_NULL, WM_SETTINGCHANGE, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{BOOL, HSTRING, PCSTR, PCWSTR, w};

use crate::core::dimension::{DimensionKind, DimensionState};
use crate::core::state::{AppStatus, Command, IconState, Snapshot, UpdateStatus};
use crate::win::glyph::{self, Ink, OwnedBitmap, Painter};
use crate::win::icon;

/// What the tray asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayAction {
    /// Pass straight to the runtime.
    Command(Command),
    /// Left click: show or hide the flyout. `anchor` holds the icon's rectangle
    /// in physical screen pixels (left, top, right, bottom), when Windows says.
    ToggleFlyout {
        anchor: Option<(i32, i32, i32, i32)>,
    },
    OpenSettings,
    OpenConfigFile,
    OpenLog,
    CheckForUpdates,
    SetAutostart(bool),
    Quit,
}

/// Handle to the tray thread. Cheap to clone; dropping does not remove the icon.
#[derive(Debug, Clone)]
pub struct Tray {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    /// The tray window, as an integer because `HWND` does not implement `Send`.
    hwnd: isize,
    /// The latest state. The tray thread reads it on [`WM_REFRESH`] and when
    /// the menu opens.
    state: Shared,
    thread: Mutex<Option<JoinHandle<()>>>,
}

/// The state the app thread writes and the tray thread reads.
type Shared = Arc<Mutex<(Snapshot, AppStatus)>>;

/// Shell callback for the icon (mouse and keyboard events).
const WM_TRAY: u32 = WM_APP + 1;
/// New state waits in [`Inner::state`].
const WM_REFRESH: u32 = WM_APP + 2;
/// Our icon's id under our window. A uID, not a GUID: a GUID binds the icon to
/// the exe path, which trips over updates and moved binaries.
const ICON_ID: u32 = 1;
/// Keyboard activation of the icon (Enter or Space on it).
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;
/// Clicks closer together than this count as one gesture. Windows sends a
/// second `NIN_SELECT` for a double click and two `NIN_KEYSELECT` for Enter;
/// without this, the flyout would open and close at once. Matches Windows'
/// default double-click time.
const GESTURE: Duration = Duration::from_millis(500);
/// The longest a menu line can get, in characters, before Latch cuts it.
const LINE_MAX: usize = 64;
/// How long [`Tray::shutdown`] waits for the thread to finish.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(1);

impl Tray {
    /// Start the tray thread and show the icon.
    pub fn spawn(on_action: Box<dyn Fn(TrayAction) + Send + 'static>) -> Result<Self, String> {
        let state: Shared = Arc::default();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<isize, String>>();
        let thread_state = Arc::clone(&state);
        let handle = thread::Builder::new()
            .name("latch-tray".into())
            .spawn(move || run(on_action, thread_state, &ready_tx))
            .map_err(|e| format!("could not start the tray thread: {e}"))?;
        let hwnd = ready_rx
            .recv()
            .map_err(|_| "the tray thread stopped during startup".to_owned())??;
        Ok(Self {
            inner: Arc::new(Inner {
                hwnd,
                state,
                thread: Mutex::new(Some(handle)),
            }),
        })
    }

    /// Redraw the icon, tooltip and menu for new state.
    pub fn update(&self, snapshot: &Snapshot, status: &AppStatus) {
        if let Ok(mut state) = self.inner.state.lock() {
            *state = (snapshot.clone(), status.clone());
        }
        self.post(WM_REFRESH);
    }

    /// Remove the icon and end the thread.
    pub fn shutdown(&self) {
        self.post(WM_CLOSE);
        let Some(handle) = self.inner.thread.lock().ok().and_then(|mut t| t.take()) else {
            return;
        };
        let deadline = Instant::now() + SHUTDOWN_WAIT;
        while !handle.is_finished() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        if handle.is_finished() {
            let _ = handle.join();
        } else {
            log::warn!("the tray thread did not stop in time");
        }
    }

    fn post(&self, message: u32) {
        // SAFETY: posting to a window handle stays safe even after its window
        // goes away; the call then fails, and we ignore that.
        let _ = unsafe { PostMessageW(Some(hwnd(self.inner.hwnd)), message, WPARAM(0), LPARAM(0)) };
    }
}

fn hwnd(raw: isize) -> HWND {
    HWND(raw as *mut c_void)
}

// ---------------------------------------------------------------------------
// The tray thread
// ---------------------------------------------------------------------------

/// Where Windows keeps the taskbar's light or dark choice.
const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const WINDOW_CLASS: PCWSTR = w!("Latch.Tray");

thread_local! {
    /// The tray thread's own state. Each message borrows it briefly, never
    /// across a call that can pump messages (the menu's modal loop).
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

/// The id of Explorer's `TaskbarCreated` broadcast. `run` registers it once.
static TASKBAR_CREATED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// What the tray thread knows between messages.
struct Window {
    on_action: Box<dyn Fn(TrayAction) + Send>,
    shared: Shared,
    /// The notification area holds the icon.
    added: bool,
    /// The icon Windows last received, and what we drew it for.
    icon: Option<(IconKey, OwnedIcon)>,
    /// Icon edge in physical pixels at the window's DPI.
    size: u32,
    light_taskbar: bool,
    last_select: Option<Instant>,
}

/// Everything an icon's pixels depend on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct IconKey {
    state: IconState,
    size: u32,
    light_taskbar: bool,
}

/// An icon handle that destroys itself on drop.
struct OwnedIcon(HICON);

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        // SAFETY: we created this icon and nothing else destroys it; the
        // shell keeps its own copy.
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

/// The tray thread's body: window, icon, message loop.
fn run(
    on_action: Box<dyn Fn(TrayAction) + Send>,
    shared: Shared,
    ready: &mpsc::Sender<Result<isize, String>>,
) {
    let window = match create_window() {
        Ok(window) => window,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    allow_dark_menus();
    // SAFETY: a static null-terminated string.
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    TASKBAR_CREATED.store(taskbar_created, std::sync::atomic::Ordering::Relaxed);

    WINDOW.with_borrow_mut(|slot| {
        *slot = Some(Window {
            on_action,
            shared,
            added: false,
            icon: None,
            size: icon_size(window),
            light_taskbar: light_taskbar(),
            last_select: None,
        });
    });
    with_window(|w| w.sync(window));
    let _ = ready.send(Ok(window.0 as isize));

    let mut msg = MSG::default();
    // SAFETY: a standard message loop on the thread that owns the window.
    unsafe {
        while GetMessageW(&raw mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }
    }
    // Destroys the last icon.
    WINDOW.with_borrow_mut(Option::take);
}

/// Runs `f` on the tray thread's state, if it exists and nothing borrows it.
fn with_window<T>(f: impl FnOnce(&mut Window) -> T) -> Option<T> {
    WINDOW.with(|cell| cell.try_borrow_mut().ok()?.as_mut().map(f))
}

fn create_window() -> Result<HWND, String> {
    // SAFETY: static wide strings name the class and the window, the window
    // procedure has a valid `extern "system"` signature, and the module handle
    // comes from our own exe.
    unsafe {
        let instance = GetModuleHandleW(None).map_err(|e| format!("no module handle: {e}"))?;
        let class = WNDCLASSEXW {
            cbSize: cb_size::<WNDCLASSEXW>(),
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: WINDOW_CLASS,
            ..Default::default()
        };
        // Fails harmlessly if the class already exists; creating the window
        // below does the real check.
        RegisterClassExW(&raw const class);
        // A hidden tool window, not a message-only one: message-only windows
        // miss the broadcasts we need (TaskbarCreated, WM_SETTINGCHANGE).
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            WINDOW_CLASS,
            w!("Latch"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .map_err(|e| format!("could not create the tray window: {e}"))
    }
}

extern "system" fn wndproc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_TRAY => on_icon_event(window, wparam, lparam),
        WM_REFRESH => {
            with_window(|w| w.sync(window));
        }
        WM_SETTINGCHANGE => {
            // Any setting change may carry a new scale; only ImmersiveColorSet
            // changes the taskbar theme. `sync` redraws the icon only if one of
            // them changed.
            let color = is_color_change(lparam);
            with_window(|w| {
                if color {
                    w.light_taskbar = light_taskbar();
                    refresh_menu_themes();
                }
                w.size = icon_size(window);
                w.sync(window);
            });
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            with_window(|w| {
                w.size = icon_size(window);
                w.sync(window);
            });
        }
        WM_CLOSE => {
            with_window(|w| w.remove(window));
            // SAFETY: our own window, on its own thread.
            let _ = unsafe { DestroyWindow(window) };
        }
        WM_DESTROY => {
            // SAFETY: ends this thread's message loop.
            unsafe { PostQuitMessage(0) };
        }
        // Sign-out or shutdown: never block it, but release before Windows
        // ends the process.
        windows::Win32::UI::WindowsAndMessaging::WM_QUERYENDSESSION => return LRESULT(1),
        windows::Win32::UI::WindowsAndMessaging::WM_ENDSESSION if wparam.0 != 0 => {
            // The app's callback answers Quit by blocking (bounded) until the
            // runtime has released and joined. Windows may end the process once
            // this returns, so the release comes first.
            log::info!("session ending: releasing");
            with_window(|w| w.emit(TrayAction::Quit));
        }
        m if m != 0 && m == TASKBAR_CREATED.load(std::sync::atomic::Ordering::Relaxed) => {
            // Explorer restarted and forgot every icon: add ours again.
            log::debug!("taskbar restarted; adding the tray icon again");
            with_window(|w| {
                w.added = false;
                w.sync(window);
            });
        }
        // SAFETY: default handling for everything else, with the arguments
        // Windows gave us.
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    LRESULT(0)
}

impl Window {
    fn emit(&self, action: TrayAction) {
        (self.on_action)(action);
    }

    fn snapshot(&self) -> (Snapshot, AppStatus) {
        self.shared
            .lock()
            .map_or_else(|_| Default::default(), |state| state.clone())
    }

    /// Bring the icon and tooltip in line with the latest state, and add the
    /// icon if the taskbar lacks it. Redraws the icon only when its look
    /// changed.
    fn sync(&mut self, window: HWND) {
        let (snapshot, _) = self.snapshot();
        let key = IconKey {
            state: snapshot.icon_state(),
            size: self.size,
            light_taskbar: self.light_taskbar,
        };
        let fresh = match &self.icon {
            Some((drawn, _)) if *drawn == key => None,
            _ => create_icon(
                &icon::render(key.state, key.size, key.light_taskbar),
                key.size,
            ),
        };

        let mut data = icon_data(window);
        data.uFlags = NIF_TIP | NIF_SHOWTIP | NIF_ICON;
        data.hIcon = fresh
            .as_ref()
            .or(self.icon.as_ref().map(|(_, icon)| icon))
            .map_or_else(HICON::default, |icon| icon.0);
        fill(&mut data.szTip, &snapshot.tooltip());

        if self.added {
            // A failed modify leaves the icon in place (a busy Explorer): keep
            // `added` and try again on the next sync. Only TaskbarCreated means
            // the icon has gone.
            // SAFETY: this fully initialized `data` names our own icon.
            if !unsafe { Shell_NotifyIconW(NIM_MODIFY, &raw const data) }.as_bool() {
                log::debug!("the taskbar did not take the icon update; retrying on the next");
            }
        } else {
            data.uFlags |= NIF_MESSAGE;
            data.uCallbackMessage = WM_TRAY;
            // SAFETY: as above. Fails while Explorer does not run; the
            // TaskbarCreated broadcast brings us back here when it starts. It
            // also fails if the icon somehow remains, so then modify.
            self.added = unsafe {
                Shell_NotifyIconW(NIM_ADD, &raw const data).as_bool()
                    || Shell_NotifyIconW(NIM_MODIFY, &raw const data).as_bool()
            };
            if self.added {
                data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                // SAFETY: as above.
                let _ = unsafe { Shell_NotifyIconW(NIM_SETVERSION, &raw const data) };
            } else {
                log::debug!("the taskbar refused the tray icon; waiting for TaskbarCreated");
            }
        }
        // The shell copied the pixels, so the old icon can go now.
        if let Some(icon) = fresh {
            self.icon = Some((key, icon));
        }
    }

    fn remove(&mut self, window: HWND) {
        if self.added {
            let data = icon_data(window);
            // SAFETY: `data` names our own icon.
            let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &raw const data) };
            self.added = false;
        }
    }

    /// True for the first select of a gesture; false for the echoes a double
    /// click or the Enter key send.
    fn starts_gesture(&mut self) -> bool {
        let now = Instant::now();
        let first = self
            .last_select
            .is_none_or(|last| now.duration_since(last) > GESTURE);
        self.last_select = Some(now);
        first
    }
}

/// A `NOTIFYICONDATAW` that names our icon and sets nothing else.
fn icon_data(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: cb_size::<NOTIFYICONDATAW>(),
        hWnd: window,
        uID: ICON_ID,
        ..Default::default()
    }
}

/// Handles the shell's callback. With `NOTIFYICON_VERSION_4` the low word of
/// `lparam` holds the event, and `wparam` packs the anchor point.
fn on_icon_event(window: HWND, wparam: WPARAM, lparam: LPARAM) {
    let (event, _) = split(lparam.0);
    match event {
        NIN_SELECT | NIN_KEYSELECT => {
            with_window(|w| {
                if w.starts_gesture() {
                    w.emit(TrayAction::ToggleFlyout {
                        anchor: icon_rect(window),
                    });
                }
            });
        }
        WM_CONTEXTMENU => {
            let (x, y) = split_signed(wparam.0);
            show_menu(window, x, y);
        }
        _ => {}
    }
}

/// The icon's rectangle in physical screen pixels, when the shell knows it.
fn icon_rect(window: HWND) -> Option<(i32, i32, i32, i32)> {
    let id = NOTIFYICONIDENTIFIER {
        cbSize: cb_size::<NOTIFYICONIDENTIFIER>(),
        hWnd: window,
        uID: ICON_ID,
        ..Default::default()
    };
    // SAFETY: this fully initialized `id` names our own icon.
    let rect = unsafe { Shell_NotifyIconGetRect(&raw const id) }.ok()?;
    Some((rect.left, rect.top, rect.right, rect.bottom))
}

/// The low and high 16-bit words of a message parameter.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // unpacks 16-bit words on purpose
fn split(value: isize) -> (u32, u32) {
    let value = value as usize;
    ((value & 0xFFFF) as u32, ((value >> 16) & 0xFFFF) as u32)
}

/// The low and high words as signed screen coordinates (multi-monitor
/// setups put the taskbar at negative positions).
#[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)] // unpacks 16-bit words on purpose
fn split_signed(value: usize) -> (i32, i32) {
    (
        i32::from(value as u16 as i16),
        i32::from((value >> 16) as u16 as i16),
    )
}

// ---------------------------------------------------------------------------
// The menu
// ---------------------------------------------------------------------------

/// The size of a menu's icons, in physical pixels.
#[derive(Debug, Clone, Copy)]
struct IconSize {
    /// The bitmap's edge: Windows' small-icon size.
    cell: u32,
    /// The glyph's em inside it.
    em: u32,
}

impl IconSize {
    /// Takes its size from the menu's own font, a twelfth over its em. A
    /// full-height icon then draws 1.4 times as tall as the capitals, the same
    /// as in Latch's windows (DESIGN.md "Icons").
    fn new(window: HWND, cell: u32) -> Self {
        let mut metrics = NONCLIENTMETRICSW {
            cbSize: cb_size::<NONCLIENTMETRICSW>(),
            ..Default::default()
        };
        // SAFETY: this query fills a NONCLIENTMETRICSW, `metrics` states its
        // size, and we own `window`.
        let text = unsafe {
            SystemParametersInfoForDpi(
                SPI_GETNONCLIENTMETRICS.0,
                metrics.cbSize,
                Some((&raw mut metrics).cast()),
                0,
                GetDpiForWindow(window),
            )
        }
        .map_or(0, |()| metrics.lfMenuFont.lfHeight.unsigned_abs());
        // Without an answer, Windows' default: 12 px text beside 16 px icons.
        let text = if text == 0 { cell * 3 / 4 } else { text };
        Self {
            cell,
            em: (text * 13 + 6) / 12,
        }
    }
}

/// A popup menu and the action behind each command id.
struct Menu {
    handle: HMENU,
    /// Command id `n` runs `actions[n - 1]`. Id 0 means "nothing chosen".
    actions: Vec<TrayAction>,
    /// The items' icons, which the menu shows but does not own. Fields drop
    /// after `Drop::drop` has destroyed the menu, so they outlive it.
    icons: Vec<OwnedBitmap>,
    /// `None` when the menu goes without icons: high contrast, or no icon
    /// font.
    painter: Option<(Painter, Ink)>,
}

impl Drop for Menu {
    fn drop(&mut self) {
        // SAFETY: we created this menu and nothing else owns it.
        let _ = unsafe { DestroyMenu(self.handle) };
    }
}

impl Menu {
    fn new(icons: IconSize) -> Option<Self> {
        // SAFETY: no preconditions.
        let handle = unsafe { CreatePopupMenu() }.ok()?;
        Some(Self {
            handle,
            actions: Vec::new(),
            icons: Vec::new(),
            painter: menu_ink().and_then(|ink| Some((Painter::new(icons.cell, icons.em)?, ink))),
        })
    }

    fn append(&self, flags: MENU_ITEM_FLAGS, id: usize, text: &str) {
        let text = HSTRING::from(menu_text(text));
        // SAFETY: `handle` names our live menu and `text` outlives the call;
        // the menu copies the string.
        let _ = unsafe { AppendMenuW(self.handle, flags, id, &text) };
    }

    /// A gray line that reports state and does nothing.
    fn info(&self, text: &str) {
        self.append(MF_STRING | MF_GRAYED, 0, text);
    }

    /// A command with an icon; returns its id.
    fn item(&mut self, glyph: &str, text: &str, action: TrayAction) -> u32 {
        self.item_with(Some(glyph), text, action, MF_STRING)
    }

    /// Pass no `glyph` for an item that can carry a check mark: Windows draws
    /// an icon in the check mark's place, which would hide it.
    fn item_with(
        &mut self,
        glyph: Option<&str>,
        text: &str,
        action: TrayAction,
        flags: MENU_ITEM_FLAGS,
    ) -> u32 {
        self.actions.push(action);
        let id = self.actions.len();
        self.append(flags, id, text);
        let id = u32::try_from(id).expect("a tray menu has a handful of items");
        if let Some(glyph) = glyph {
            self.set_icon(id, glyph, flags.contains(MF_GRAYED));
        }
        id
    }

    /// Put `glyph` beside item `id`.
    fn set_icon(&mut self, id: u32, glyph: &str, disabled: bool) {
        let Some((painter, mut ink)) = self.painter.as_ref().map(|(p, ink)| (p, *ink)) else {
            return;
        };
        if disabled {
            ink.alpha = DISABLED_ALPHA;
        }
        let Some(icon) = painter.paint(glyph, ink) else {
            return;
        };
        let info = MENUITEMINFOW {
            cbSize: cb_size::<MENUITEMINFOW>(),
            fMask: MIIM_BITMAP,
            hbmpItem: icon.0,
            ..Default::default()
        };
        // SAFETY: `id` names a command in our live menu, `info` sets the field
        // its mask names, and `icons` keeps the bitmap until the menu goes
        // away.
        if unsafe { SetMenuItemInfoW(self.handle, id, false, &raw const info) }.is_ok() {
            self.icons.push(icon);
        }
    }

    fn separator(&self) {
        self.append(MF_SEPARATOR, 0, "");
    }

    fn action(&self, id: i32) -> Option<TrayAction> {
        let index = usize::try_from(id).ok()?.checked_sub(1)?;
        self.actions.get(index).cloned()
    }

    /// The whole menu for this state. Each opening builds a fresh one.
    fn build(snapshot: &Snapshot, status: &AppStatus, icons: IconSize) -> Option<Self> {
        let mut menu = Self::new(icons)?;

        menu.info(&headline(snapshot));
        for row in &snapshot.dimensions {
            menu.info(&dimension_line(
                row.kind,
                row.state.as_ref(),
                row.error.as_deref(),
            ));
        }
        if let Some(error) = &snapshot.config_error {
            menu.info(&format!("Config file error: {error}"));
        }
        menu.separator();

        let hdr_on = snapshot
            .dimension(DimensionKind::Hdr)
            .and_then(|row| row.state.as_ref())
            .is_some_and(|state| state.value.eq_ignore_ascii_case("on"));
        let (hdr_icon, hdr_label, hdr_target) = if hdr_on {
            (glyph::HDR_OFF, "Turn HDR off", false)
        } else {
            (glyph::HDR_ON, "Turn HDR on", true)
        };
        menu.item(
            hdr_icon,
            hdr_label,
            TrayAction::Command(Command::ForceHdr(hdr_target)),
        );
        menu.item(
            glyph::REAPPLY,
            "Re-apply profile",
            TrayAction::Command(Command::Reapply),
        );
        menu.item(
            glyph::RELEASE,
            "Release all",
            TrayAction::Command(Command::ReleaseAll),
        );
        menu.separator();

        let (pause_icon, pause_label, pause) = if snapshot.paused {
            (glyph::RESUME, "Resume watching", false)
        } else {
            (glyph::PAUSE, "Pause watching", true)
        };
        menu.item(
            pause_icon,
            pause_label,
            TrayAction::Command(Command::SetPaused(pause)),
        );
        let settings = menu.item(glyph::SETTINGS, "Settings…", TrayAction::OpenSettings);
        menu.item(glyph::FILE, "Open config file", TrayAction::OpenConfigFile);
        menu.item(glyph::LOG, "Open log", TrayAction::OpenLog);
        let autostart = if status.autostart {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        menu.item_with(
            None,
            "Start with Windows",
            TrayAction::SetAutostart(!status.autostart),
            autostart,
        );
        let (update_icon, update_label, busy) = update_line(status);
        let update_flags = if busy {
            MF_STRING | MF_GRAYED
        } else {
            MF_STRING
        };
        menu.item_with(
            Some(update_icon),
            &update_label,
            TrayAction::CheckForUpdates,
            update_flags,
        );
        menu.separator();
        menu.item(glyph::QUIT, "Quit Latch", TrayAction::Quit);

        // SAFETY: `settings` names a command in our live menu.
        let _ = unsafe { SetMenuDefaultItem(menu.handle, settings, 0) };
        Some(menu)
    }
}

/// "Overwatch engaged", "No game running" or "Paused".
fn headline(snapshot: &Snapshot) -> String {
    match (&snapshot.active, snapshot.paused) {
        (_, true) => "Paused".to_owned(),
        (Some(game), false) => format!("{} engaged", game.name),
        (None, false) => "No game running".to_owned(),
    }
}

/// "HDR: On, AW3225QF", "No HDR display", "Sonar: Overwatch", or what went wrong.
fn dimension_line(
    kind: DimensionKind,
    state: Option<&DimensionState>,
    error: Option<&str>,
) -> String {
    match (error, state) {
        (Some(error), _) => kind.labeled_error(error),
        (None, Some(state)) => {
            let line = kind.labeled_value(": ", &state.value);
            match &state.detail {
                Some(detail) => format!("{line}, {detail}"),
                None => line,
            }
        }
        (None, None) => format!("{}: Unknown", kind.label()),
    }
}

/// The update item's icon and label, and whether to disable it: a check or an
/// install runs, or an update waits.
fn update_line(status: &AppStatus) -> (&'static str, String, bool) {
    match &status.update {
        UpdateStatus::Idle => (glyph::SYNC, "Check for updates".to_owned(), false),
        UpdateStatus::Checking => (glyph::SYNC, "Checking for updates…".to_owned(), true),
        UpdateStatus::UpToDate => (
            glyph::SYNC,
            format!("Latch {}, latest version", status.version),
            false,
        ),
        UpdateStatus::Installing { version } => {
            (glyph::DOWNLOAD, format!("Installing {version}…"), true)
        }
        UpdateStatus::Deferred { version } => (
            glyph::DOWNLOAD,
            format!("Update {version} waits for the game to close"),
            true,
        ),
        UpdateStatus::Failed(_) => (glyph::SYNC, "Retry the update check".to_owned(), false),
    }
}

/// One menu line: the first line of `text`, cut to [`LINE_MAX`] characters,
/// with `&` doubled so Windows does not read it as a mnemonic.
fn menu_text(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default().replace('\t', " ");
    let line = if line.chars().count() > LINE_MAX {
        let mut cut: String = line.chars().take(LINE_MAX - 1).collect();
        cut.truncate(cut.trim_end().len());
        cut.push('…');
        cut
    } else {
        line
    };
    line.replace('&', "&&")
}

/// Shows the menu at (`x`, `y`) and runs the user's choice. Runs a modal loop,
/// so it must not hold the [`WINDOW`] borrow.
fn show_menu(window: HWND, x: i32, y: i32) {
    let Some(((snapshot, status), cell)) = with_window(|w| (w.snapshot(), w.size)) else {
        return;
    };
    let Some(menu) = Menu::build(&snapshot, &status, IconSize::new(window, cell)) else {
        return;
    };
    // SAFETY: plain calls on our own window and menu, on the thread that owns
    // both. Windows documents the foreground dance for notification icon menus:
    // without it the menu does not close when you click away.
    let chosen = unsafe {
        let _ = SetForegroundWindow(window);
        let align = if GetSystemMetrics(SM_MENUDROPALIGNMENT) == 0 {
            TPM_LEFTALIGN
        } else {
            TPM_RIGHTALIGN
        };
        let flags = align | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY;
        let chosen = TrackPopupMenuEx(menu.handle, flags.0, x, y, window, None);
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        chosen
    };
    if let Some(action) = menu.action(chosen.0) {
        with_window(|w| w.emit(action));
    }
}

// ---------------------------------------------------------------------------
// Pixels, DPI and theme
// ---------------------------------------------------------------------------

/// The small-icon size at the window's DPI, in physical pixels.
fn icon_size(window: HWND) -> u32 {
    // SAFETY: plain queries on our own window.
    let px = unsafe {
        match GetDpiForWindow(window) {
            0 => GetSystemMetrics(SM_CXSMICON),
            dpi => GetSystemMetricsForDpi(SM_CXSMICON, dpi),
        }
    };
    u32::try_from(px).ok().filter(|&px| px > 0).unwrap_or(16)
}

/// Whether the taskbar uses the light theme. Dark if Windows does not say.
fn light_taskbar() -> bool {
    windows_registry::CURRENT_USER
        .open(PERSONALIZE)
        .and_then(|key| key.get_u32("SystemUsesLightTheme"))
        .is_ok_and(|light| light != 0)
}

/// How strongly a disabled item's icon shows, near Windows' gray labels.
const DISABLED_ALPHA: u8 = 102;

/// The menu's text color, for its icons. `None` in high contrast: there a
/// highlighted item swaps its colors, and an icon in the old one could vanish
/// into the highlight.
fn menu_ink() -> Option<Ink> {
    if high_contrast() {
        return None;
    }
    // The menu goes dark when apps do, if this Windows has dark menus.
    let dark = uxtheme_ordinal(135).is_some()
        && windows_registry::CURRENT_USER
            .open(PERSONALIZE)
            .and_then(|key| key.get_u32("AppsUseLightTheme"))
            .is_ok_and(|light| light == 0);
    let rgb = if dark { [255; 3] } else { [0; 3] };
    Some(Ink { rgb, alpha: 255 })
}

fn high_contrast() -> bool {
    let mut info = HIGHCONTRASTW {
        cbSize: cb_size::<HIGHCONTRASTW>(),
        ..Default::default()
    };
    // SAFETY: this query fills a HIGHCONTRASTW, and `info` states its size.
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            info.cbSize,
            Some((&raw mut info).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default(),
        )
    }
    .is_ok_and(|()| info.dwFlags.contains(HCF_HIGHCONTRASTON))
}

/// Whether a `WM_SETTINGCHANGE` announces the light/dark theme switch.
fn is_color_change(lparam: LPARAM) -> bool {
    if lparam.0 == 0 {
        return false;
    }
    let area = PCWSTR(lparam.0 as *const u16);
    // SAFETY: for WM_SETTINGCHANGE a non-null lParam points to a
    // null-terminated wide string naming the changed area, valid for this
    // message.
    let area = unsafe { area.as_wide() };
    area.iter().copied().eq("ImmersiveColorSet".encode_utf16())
}

/// An icon from straight-alpha RGBA pixels, `size` square.
///
/// A 32-bit top-down DIB carries the color and alpha; Windows reads icon alpha
/// as straight (not premultiplied), the same as in `.ico` files. Only drawing
/// paths that ignore alpha use the all-zero mask.
fn create_icon(rgba: &[u8], size: u32) -> Option<OwnedIcon> {
    let edge = i32::try_from(size).ok()?;
    if rgba.len() != (size as usize).pow(2) * 4 {
        return None;
    }
    let (color, bits) = glyph::dib(size)?;
    // SAFETY: the DIB section owns `size * size * 4` bytes at `bits` (32 bpp
    // rows need no padding) for as long as `color` lives, and nothing else
    // touches them.
    let pixels = unsafe { std::slice::from_raw_parts_mut(bits.cast::<u8>(), rgba.len()) };
    let (dst, _) = pixels.as_chunks_mut::<4>();
    let (src, _) = rgba.as_chunks::<4>();
    for (dst, &[r, g, b, a]) in dst.iter_mut().zip(src) {
        *dst = [b, g, r, a];
    }

    // Windows pads 1 bpp rows to 16 bits.
    let stride = size.div_ceil(16) as usize * 2;
    let zeros = vec![0_u8; stride * size as usize];
    // SAFETY: `zeros` holds a full 1 bpp bitmap of this size.
    let mask = OwnedBitmap(unsafe { CreateBitmap(edge, edge, 1, 1, Some(zeros.as_ptr().cast())) });
    if mask.0.is_invalid() {
        return None;
    }

    let info = ICONINFO {
        fIcon: BOOL::from(true),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask.0,
        hbmColor: color.0,
    };
    // SAFETY: valid bitmaps; the icon copies them, so we may drop them
    // afterwards.
    unsafe { CreateIconIndirect(&raw const info) }
        .ok()
        .map(OwnedIcon)
}

/// An undocumented uxtheme export, found by ordinal. `None` on builds that lack
/// it (before Windows 10 1903), where menus stay light.
fn uxtheme_ordinal(ordinal: u16) -> Option<unsafe extern "system" fn() -> isize> {
    // SAFETY: loads a system DLL by name; it stays loaded for the process.
    let uxtheme = unsafe { LoadLibraryW(w!("uxtheme.dll")) }.ok()?;
    // SAFETY: an ordinal lookup passes the ordinal in the name pointer's low
    // word, as GetProcAddress documents.
    unsafe { GetProcAddress(uxtheme, PCSTR(usize::from(ordinal) as *const u8)) }
}

/// Lets popup menus follow the system's dark mode.
///
/// Uses uxtheme exports that Microsoft does not document, by ordinal: 135
/// `SetPreferredAppMode` (1 = allow dark), then [`refresh_menu_themes`].
/// Explorer and many apps rely on them.
fn allow_dark_menus() {
    type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
    type Proc = unsafe extern "system" fn() -> isize;
    const ALLOW_DARK: i32 = 1;

    if let Some(f) = uxtheme_ordinal(135) {
        // SAFETY: ordinal 135 has taken one int and returned an int since
        // Windows 10 1903; earlier builds have no such export.
        unsafe { std::mem::transmute::<Proc, SetPreferredAppMode>(f)(ALLOW_DARK) };
    }
    refresh_menu_themes();
}

/// Re-reads the light/dark choice and redraws menu themes with it: 104
/// `RefreshImmersiveColorPolicyState` and 136 `FlushMenuThemes`, both
/// `void(void)`. Runs at start and when the theme changes.
fn refresh_menu_themes() {
    type VoidFn = unsafe extern "system" fn();
    type Proc = unsafe extern "system" fn() -> isize;
    for ordinal in [104, 136] {
        if let Some(f) = uxtheme_ordinal(ordinal) {
            // SAFETY: both ordinals take and return nothing, since Windows
            // 10 1903; earlier builds have no such export.
            unsafe { std::mem::transmute::<Proc, VoidFn>(f)() };
        }
    }
}

/// Copies `text` into a fixed wide buffer, cut to fit, null-terminated.
fn fill(buffer: &mut [u16], text: &str) {
    let room = buffer.len().saturating_sub(1);
    let mut len = 0;
    for (slot, unit) in buffer.iter_mut().zip(text.encode_utf16().take(room)) {
        *slot = unit;
        len += 1;
    }
    if let Some(end) = buffer.get_mut(len) {
        *end = 0;
    }
}

/// `cbSize` for a Win32 struct.
fn cb_size<T>() -> u32 {
    u32::try_from(size_of::<T>()).expect("Win32 structs stay far below 4 GiB")
}
