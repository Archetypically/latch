//! The few Win32 calls the windows need that gpui does not offer: reduced
//! motion, whether this Windows has Mica, round corners on the flyout, and
//! placing the flyout by the tray icon in physical pixels (and knowing which
//! edge it sits against, so it arrives from there).

use gpui::{App, Bounds, DisplayId, Pixels, Point, Size, Window, point, px, size};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_COLOR_DEFAULT, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetCursorPos, GetWindowRect, IsWindow, SPI_GETCLIENTAREAANIMATION,
    SWP_NOACTIVATE, SWP_NOZORDER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetForegroundWindow,
    SetWindowPos, SystemParametersInfoW,
};
use windows::core::BOOL;

/// Windows 11 22H2: the first build where gpui applies the Mica backdrop.
const MICA_BUILD: u32 = 22_621;

/// True with "Animation effects" off in Windows settings.
pub fn reduced_motion() -> bool {
    let mut enabled = BOOL(1);
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL through the pointer,
    // which points at a live local.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_ok() && !enabled.as_bool()
}

/// Whether gpui can put Mica behind a window on this build of Windows.
pub fn mica_supported() -> bool {
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: u32::try_from(size_of::<OSVERSIONINFOW>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: the pointer points at `info`, a live OSVERSIONINFOW with its size
    // field set, as RtlGetVersion requires.
    let status = unsafe { RtlGetVersion(&raw mut info) };
    status.is_ok() && info.dwBuildNumber >= MICA_BUILD
}

pub fn hwnd(window: &Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
        _ => None,
    }
}

/// Ask DWM for Windows 11 round corners and the system's 1 px border, which
/// gpui turns off for pop-up windows.
pub fn round_corners(window: &Window) {
    let Some(hwnd) = hwnd(window) else { return };
    let corner = DWMWCP_ROUND;
    let border = DWMWA_COLOR_DEFAULT;
    // SAFETY: both attributes read a value of exactly the size passed, from a
    // live local, for a window this thread owns.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corner).cast(),
            u32::try_from(size_of_val(&corner)).unwrap_or(0),
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&raw const border).cast(),
            u32::try_from(size_of_val(&border)).unwrap_or(0),
        );
    }
}

/// The tray icon's rectangle in physical pixels: left, top, right, bottom.
pub type Anchor = (i32, i32, i32, i32);

/// Whether the cursor sits over `anchor` right now (both in physical pixels).
pub fn cursor_in(anchor: Anchor) -> bool {
    let mut cursor = POINT::default();
    // SAFETY: GetCursorPos writes one POINT into a live local.
    if unsafe { GetCursorPos(&raw mut cursor) }.is_err() {
        return false;
    }
    let (left, top, right, bottom) = anchor;
    (left..right).contains(&cursor.x) && (top..bottom).contains(&cursor.y)
}

/// Ask Windows to make `window` the foreground window. Windows refuses
/// unless this process may take the foreground, as it may right after a
/// click on its tray icon.
pub fn bring_to_front(window: &Window) {
    let Some(hwnd) = hwnd(window) else { return };
    // SAFETY: a plain call on a window this thread owns.
    let _ = unsafe { SetForegroundWindow(hwnd) };
}

/// Where the flyout goes, in physical pixels, and the monitor's scale.
#[derive(Debug, Clone, Copy)]
struct Placement {
    rect: RECT,
    scale: f32,
    edge: Edge,
}

/// The screen edge the flyout sits against, where the taskbar sits too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Bottom,
    Top,
    Left,
    Right,
}

impl Edge {
    /// The unit offset, in logical px, that points from the flyout's resting
    /// place back toward this edge: it arrives from there.
    pub const fn toward(self) -> (f32, f32) {
        match self {
            Self::Bottom => (0., 1.),
            Self::Top => (0., -1.),
            Self::Left => (-1., 0.),
            Self::Right => (1., 0.),
        }
    }
}

/// Gap between the flyout and the taskbar or screen edge, in logical px.
const EDGE_GAP: f32 = 12.;

/// Place a `width` by `height` (logical) flyout by `anchor`, inside the
/// work area of the anchor's monitor. Without an anchor, use the cursor.
fn placement(anchor: Option<Anchor>, width: f32, height: f32) -> Placement {
    let anchor = anchor.unwrap_or_else(|| {
        let mut cursor = POINT::default();
        // SAFETY: GetCursorPos writes one POINT into a live local.
        let _ = unsafe { GetCursorPos(&raw mut cursor) };
        (cursor.x, cursor.y, cursor.x, cursor.y)
    });
    let (left, top, right, bottom) = anchor;
    let center = POINT {
        x: i32::midpoint(left, right),
        y: i32::midpoint(top, bottom),
    };
    // SAFETY: MonitorFromPoint takes a point by value; NEAREST always returns
    // a monitor.
    let monitor = unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: u32::try_from(size_of::<MONITORINFO>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: the pointer points at `info`, a live MONITORINFO with cbSize set.
    let _ = unsafe { GetMonitorInfoW(monitor, &raw mut info) };
    let (mut dpi_x, mut dpi_y) = (96_u32, 96_u32);
    // SAFETY: both pointers point at live locals.
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &raw mut dpi_x, &raw mut dpi_y) };
    #[allow(clippy::cast_precision_loss)] // a DPI stays a small integer
    let scale = dpi_x.max(96) as f32 / 96.;

    let work = info.rcWork;
    let to_px = |logical: f32| {
        #[allow(clippy::cast_possible_truncation)] // window sizes fit in i32
        let physical = (logical * scale).round() as i32;
        physical
    };
    let (w, h, gap) = (to_px(width), to_px(height), to_px(EDGE_GAP));
    let clamp_x = |x: i32| x.clamp(work.left + gap, (work.right - w - gap).max(work.left + gap));
    let clamp_y = |y: i32| y.clamp(work.top + gap, (work.bottom - h - gap).max(work.top + gap));

    let (x, y, edge) = if top >= work.bottom {
        // Taskbar at the bottom (the usual case).
        (
            clamp_x(center.x - w / 2),
            work.bottom - h - gap,
            Edge::Bottom,
        )
    } else if bottom <= work.top {
        (clamp_x(center.x - w / 2), work.top + gap, Edge::Top)
    } else if right <= work.left {
        (work.left + gap, clamp_y(center.y - h / 2), Edge::Left)
    } else if left >= work.right {
        (work.right - w - gap, clamp_y(center.y - h / 2), Edge::Right)
    } else {
        // The icon sits inside the work area: the overflow menu, or an
        // auto-hide taskbar (whose work area covers the whole monitor). Sit
        // beside the icon on the side away from the nearest monitor edge, and
        // arrive from that edge, where the taskbar sits.
        let screen = info.rcMonitor;
        let edge = [
            (bottom.abs_diff(screen.bottom), Edge::Bottom),
            (top.abs_diff(screen.top), Edge::Top),
            (left.abs_diff(screen.left), Edge::Left),
            (right.abs_diff(screen.right), Edge::Right),
        ]
        .into_iter()
        .min_by_key(|&(distance, _)| distance)
        .map_or(Edge::Bottom, |(_, edge)| edge);
        match edge {
            Edge::Bottom => (clamp_x(center.x - w / 2), clamp_y(top - h - gap), edge),
            Edge::Top => (clamp_x(center.x - w / 2), clamp_y(bottom + gap), edge),
            Edge::Left => (clamp_x(right + gap), clamp_y(center.y - h / 2), edge),
            Edge::Right => (clamp_x(left - w - gap), clamp_y(center.y - h / 2), edge),
        }
    };
    Placement {
        rect: RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        },
        scale,
        edge,
    }
}

impl Placement {
    /// The same place, `away` logical px closer to the taskbar's edge: the
    /// flyout partway through its rise.
    fn toward_edge(self, away: f32) -> Self {
        let (dx, dy) = self.edge.toward();
        #[allow(clippy::cast_possible_truncation)] // a few px
        let shift = |by: f32| (by * away * self.scale).round() as i32;
        let (x, y) = (shift(dx), shift(dy));
        Self {
            rect: RECT {
                left: self.rect.left + x,
                top: self.rect.top + y,
                right: self.rect.right + x,
                bottom: self.rect.bottom + y,
            },
            ..self
        }
    }
}

/// Initial window bounds for the flyout, in gpui's per-display logical
/// coordinates (physical divided by that display's scale), and the display.
/// `away` says how far toward the taskbar it starts.
pub fn flyout_bounds(
    anchor: Option<Anchor>,
    width: Pixels,
    height: Pixels,
    away: f32,
    cx: &App,
) -> (Bounds<Pixels>, Option<DisplayId>) {
    let Placement { rect, scale, .. } =
        placement(anchor, f32::from(width), f32::from(height)).toward_edge(away);
    #[allow(clippy::cast_precision_loss)] // screen coordinates stay small
    let origin: Point<Pixels> = point(px(rect.left as f32 / scale), px(rect.top as f32 / scale));
    let display = cx
        .displays()
        .into_iter()
        .find(|d| d.bounds().contains(&origin))
        .map(|d| d.id());
    (Bounds::new(origin, size(width, height)), display)
}

/// Move and resize the flyout so its content area takes `content` (logical px),
/// still by the anchor, and `away` logical px toward the taskbar while it
/// rises.
///
/// The move runs on a later turn of the message loop, not now. `SetWindowPos`
/// sends `WM_SIZE` straight to gpui's window procedure, which needs the App
/// that a frame or an update holds, so a resize from inside one never reached
/// gpui: it logged `RefCell already borrowed` and kept laying out at the old
/// size while Windows showed the new one, clipping the flyout.
pub fn fit_flyout(
    window: &Window,
    anchor: Option<Anchor>,
    content: Size<Pixels>,
    away: f32,
    cx: &App,
) {
    let Some(hwnd) = hwnd(window) else { return };
    let Placement { rect, .. } =
        placement(anchor, f32::from(content.width), f32::from(content.height)).toward_edge(away);
    cx.spawn(async move |_| set_client_rect(hwnd, rect))
        .detach();
}

/// Place `hwnd` so its client area covers `client` (physical px, screen
/// coordinates). gpui's pop-up windows keep a frame Windows draws invisibly
/// (7 px at 100% on the left, right and bottom), so the window rect has to
/// exceed the client rect by that frame.
fn set_client_rect(hwnd: HWND, client: RECT) {
    let (mut frame, mut inner, mut origin) = (RECT::default(), RECT::default(), POINT::default());
    // SAFETY: plain calls on a window this thread owns (or one it owned:
    // IsWindow catches a flyout that closed before this ran); every pointer
    // points at a live local.
    let measured = unsafe {
        IsWindow(Some(hwnd)).as_bool()
            && GetWindowRect(hwnd, &raw mut frame).is_ok()
            && GetClientRect(hwnd, &raw mut inner).is_ok()
            && ClientToScreen(hwnd, &raw mut origin).as_bool()
    };
    if !measured {
        return;
    }
    let left = origin.x - frame.left;
    let top = origin.y - frame.top;
    let right = (frame.right - frame.left) - inner.right - left;
    let bottom = (frame.bottom - frame.top) - inner.bottom - top;
    // SAFETY: as above; the flags keep the current z-order and activation.
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            None,
            client.left - left,
            client.top - top,
            (client.right - client.left) + left + right,
            (client.bottom - client.top) + top + bottom,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
}
