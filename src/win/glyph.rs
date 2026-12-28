//! The icons beside Latch's menu items, actions and buttons: code points in
//! the font Windows ships for this (Segoe Fluent Icons on 11, Segoe MDL2
//! Assets on 10, which has every one of these too), and the bitmaps the
//! native tray menu needs.
//!
//! One glyph has one meaning, in every window and in the tray menu. Latch
//! ships no icon font or artwork of its own for these.

use std::ffi::c_void;

use windows::Win32::Foundation::COLORREF;
use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS,
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, FW_NORMAL, GdiFlush, GetTextFaceW, HBITMAP, HDC, HFONT, OUT_DEFAULT_PRECIS,
    SelectObject, SetBkMode, SetTextColor, TRANSPARENT, TextOutW,
};
use windows::core::{HSTRING, PCWSTR};

pub const CHEVRON_DOWN: &str = "\u{E70D}";
pub const CHECK: &str = "\u{E73E}";
pub const MINIMIZE: &str = "\u{E921}";
pub const MAXIMIZE: &str = "\u{E922}";
pub const RESTORE: &str = "\u{E923}";
pub const CLOSE: &str = "\u{E8BB}";

/// Turn HDR on: a full sun.
pub const HDR_ON: &str = "\u{E706}";
/// Turn HDR off: the smaller sun.
pub const HDR_OFF: &str = "\u{EC8A}";
pub const REAPPLY: &str = "\u{E72C}";
/// An open padlock: Latch lets go.
pub const RELEASE: &str = "\u{E785}";
pub const PAUSE: &str = "\u{E769}";
pub const RESUME: &str = "\u{E768}";
pub const SETTINGS: &str = "\u{E713}";
pub const QUIT: &str = "\u{E7E8}";
/// The config file.
pub const FILE: &str = "\u{E7C3}";
/// The log: what happened, newest last.
pub const LOG: &str = "\u{E81C}";
/// Check for updates.
pub const SYNC: &str = "\u{E895}";
/// Install, or an update coming in.
pub const DOWNLOAD: &str = "\u{E896}";
/// A game whose own icon Latch does not have.
pub const GAME: &str = "\u{E7FC}";
/// A running app whose own icon Latch does not have.
pub const APP: &str = "\u{ECAA}";
/// The desktop page: what holds when no game runs.
pub const DESKTOP: &str = "\u{E7F4}";
pub const ADD: &str = "\u{E710}";
/// Remove, or uninstall.
pub const REMOVE: &str = "\u{E74D}";
/// Windows will ask for admin approval.
pub const ADMIN: &str = "\u{EA18}";
/// Polling: checking on a timer.
pub const TIMER: &str = "\u{E916}";
pub const BACK: &str = "\u{E72B}";
pub const FOLDER: &str = "\u{E8B7}";
/// Pick a folder or a file.
pub const BROWSE: &str = "\u{E838}";
/// Find something by typing.
pub const SEARCH: &str = "\u{E721}";
/// About Latch.
pub const INFO: &str = "\u{E946}";
/// Open a window.
pub const OPEN: &str = "\u{E8A7}";

/// The icon fonts, best first.
pub const FAMILIES: [&str; 2] = ["Segoe Fluent Icons", "Segoe MDL2 Assets"];

/// A GDI bitmap that deletes itself on drop.
pub struct OwnedBitmap(pub HBITMAP);

impl Drop for OwnedBitmap {
    fn drop(&mut self) {
        // SAFETY: we created this bitmap, and whatever used it has copied it or
        // no longer exists.
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

/// Describes a 32-bit bitmap `edge` square: BGRA, top row first.
pub fn bgra_info(edge: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: u32::try_from(size_of::<BITMAPINFOHEADER>()).expect("a 40-byte struct"),
            biWidth: edge,
            // Negative height: rows run top to bottom.
            biHeight: -edge,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// A zeroed 32-bit top-down bitmap, `size` square, and its pixels: `size *
/// size * 4` bytes in BGRA order, valid while the bitmap lives.
pub fn dib(size: u32) -> Option<(OwnedBitmap, *mut c_void)> {
    let info = bgra_info(i32::try_from(size).ok()?);
    let mut bits: *mut c_void = std::ptr::null_mut();
    // SAFETY: `info` describes a valid 32-bit DIB and `bits` receives its
    // pixel pointer.
    let bitmap = unsafe {
        CreateDIBSection(
            None,
            &raw const info,
            DIB_RGB_COLORS,
            &raw mut bits,
            None,
            0,
        )
    }
    .ok()
    .map(OwnedBitmap)?;
    (!bits.is_null()).then_some((bitmap, bits))
}

/// A menu's ink: a color and how strongly it shows (255 for full).
#[derive(Debug, Clone, Copy)]
pub struct Ink {
    pub rgb: [u8; 3],
    pub alpha: u8,
}

/// Draws glyphs as bitmaps for a native menu, at one size.
pub struct Painter {
    dc: HDC,
    font: HFONT,
    /// The bitmap's edge.
    cell: u32,
    /// The glyph's em, centered in the cell.
    em: u32,
}

impl Painter {
    /// `None` when Windows has neither icon font: the menu then has no icons,
    /// where a substitute font would draw empty boxes.
    pub fn new(cell: u32, em: u32) -> Option<Self> {
        // SAFETY: a memory DC with no preconditions.
        let dc = unsafe { CreateCompatibleDC(None) };
        if dc.is_invalid() {
            return None;
        }
        let mut painter = Self {
            dc,
            font: HFONT::default(),
            cell: cell.max(em),
            em,
        };
        FAMILIES
            .into_iter()
            .any(|family| painter.use_font(family))
            .then_some(painter)
    }

    /// Select `family` at this size; false if Windows gave another font.
    fn use_font(&mut self, family: &str) -> bool {
        let Ok(height) = i32::try_from(self.em) else {
            return false;
        };
        let name = HSTRING::from(family);
        let mut face = [0_u16; 64];
        // SAFETY: `name` outlives the call, we own the DC, and the new font
        // replaces the previous one in it before we delete that one.
        let len = unsafe {
            let font = CreateFontW(
                // Negative: the em square, the glyph's whole cell.
                -height,
                0,
                0,
                0,
                FW_NORMAL.0.cast_signed(),
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                // Gray edges: they become the alpha channel.
                ANTIALIASED_QUALITY,
                0,
                PCWSTR(name.as_ptr()),
            );
            if font.is_invalid() {
                return false;
            }
            SelectObject(self.dc, font.into());
            if !self.font.is_invalid() {
                let _ = DeleteObject(self.font.into());
            }
            self.font = font;
            GetTextFaceW(self.dc, Some(&mut face))
        };
        if len <= 0 {
            return false;
        }
        let end = face
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(face.len());
        String::from_utf16_lossy(&face[..end]) == family
    }

    /// `glyph` in `ink` on a transparent square. Menus want premultiplied
    /// alpha.
    pub fn paint(&self, glyph: &str, ink: Ink) -> Option<OwnedBitmap> {
        let (bitmap, bits) = dib(self.cell)?;
        let inset = i32::try_from((self.cell - self.em) / 2).ok()?;
        let text: Vec<u16> = glyph.encode_utf16().collect();
        // SAFETY: we own the DC, the font in it and the bitmap. The bitmap
        // leaves the DC before anything else uses it, and GdiFlush finishes the
        // drawing before we read the pixels.
        let drawn = unsafe {
            let previous = SelectObject(self.dc, bitmap.0.into());
            SetBkMode(self.dc, TRANSPARENT);
            SetTextColor(self.dc, COLORREF(0x00FF_FFFF));
            let drawn = TextOutW(self.dc, inset, inset, &text).as_bool();
            let _ = GdiFlush();
            SelectObject(self.dc, previous);
            drawn
        };
        if !drawn {
            return None;
        }
        // SAFETY: `dib` made `cell * cell * 4` bytes at `bits`, they live as
        // long as `bitmap`, and nothing else touches them.
        let pixels = unsafe {
            std::slice::from_raw_parts_mut(bits.cast::<u8>(), (self.cell as usize).pow(2) * 4)
        };
        let (pixels, _) = pixels.as_chunks_mut::<4>();
        let scale = |a: u8, b: u8| -> u8 {
            u8::try_from((u16::from(a) * u16::from(b) + 127) / 255).unwrap_or(u8::MAX)
        };
        let [r, g, b] = ink.rgb;
        for pixel in pixels {
            // White text on black: any channel gives the coverage.
            let alpha = scale(pixel[1], ink.alpha);
            *pixel = [scale(b, alpha), scale(g, alpha), scale(r, alpha), alpha];
        }
        Some(bitmap)
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        // SAFETY: we own both. Deleting the DC first lets go of the font.
        unsafe {
            let _ = DeleteDC(self.dc);
            if !self.font.is_invalid() {
                let _ = DeleteObject(self.font.into());
            }
        }
    }
}
