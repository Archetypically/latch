//! The icon inside another program's exe, as pixels.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, GetDIBits,
    HBITMAP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW,
};

use super::glyph::OwnedBitmap;

/// The first icon in the exe at `path`, the one Explorer shows, `size` pixels
/// square: BGRA, straight alpha. `None` if the file is gone, has no icon, or
/// Windows won't let Latch read it. Reads the file, so call it off the UI
/// thread. Nothing in the exe runs.
pub fn load(path: &Path, size: u32) -> Option<Vec<u8>> {
    let edge = i32::try_from(size).ok()?;
    // The call takes a fixed buffer, so a path past MAX_PATH has no icon.
    let mut file = [0_u16; 260];
    let mut wide = path.as_os_str().encode_wide();
    for slot in &mut file[..259] {
        let Some(unit) = wide.next() else { break };
        *slot = unit;
    }
    if wide.next().is_some() {
        return None;
    }
    let mut icons = [HICON::default()];
    // SAFETY: `file` is null-terminated and `icons` has room for the one icon
    // asked for.
    let found = unsafe { PrivateExtractIconsW(&file, 0, edge, edge, Some(&mut icons), None, 0) };
    if found != 1 || icons[0].is_invalid() {
        return None;
    }
    let icon = OwnedIcon(icons[0]);

    let mut info = ICONINFO::default();
    // SAFETY: the icon is live and `info` receives two bitmaps we then own.
    unsafe { GetIconInfo(icon.0, &raw mut info) }.ok()?;
    let mask = OwnedBitmap(info.hbmMask);
    let color = OwnedBitmap(info.hbmColor);
    if color.0.is_invalid() {
        // Black and white only: no exe from this century.
        return None;
    }
    let mut pixels = read(color.0, edge)?;
    // An icon without an alpha channel keeps its shape in the mask, where
    // white means see-through.
    if pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0) {
        let mask = read(mask.0, edge)?;
        for (pixel, mask) in pixels
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(mask.as_chunks::<4>().0)
        {
            pixel[3] = if mask[0] == 0 { 255 } else { 0 };
        }
    }
    Some(pixels)
}

/// The pixels of a bitmap `edge` square, top row first, as 32-bit BGRA.
fn read(bitmap: HBITMAP, edge: i32) -> Option<Vec<u8>> {
    let rows = u32::try_from(edge).ok()?;
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: u32::try_from(size_of::<BITMAPINFOHEADER>()).ok()?,
            biWidth: edge,
            biHeight: -edge,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0_u8; (rows as usize).pow(2) * 4];
    // SAFETY: the bitmap is in no DC, `info` asks for `edge` 32-bit rows, and
    // `pixels` holds exactly that many bytes.
    let copied = unsafe {
        let dc = CreateCompatibleDC(None);
        let copied = GetDIBits(
            dc,
            bitmap,
            0,
            rows,
            Some(pixels.as_mut_ptr().cast()),
            &raw mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(dc);
        copied
    };
    (copied == edge).then_some(pixels)
}

struct OwnedIcon(HICON);

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        // SAFETY: PrivateExtractIconsW made this icon for us; destroyed once.
        let _ = unsafe { DestroyIcon(self.0) };
    }
}
