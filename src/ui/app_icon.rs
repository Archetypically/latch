//! Games' and running apps' own icons, read from their exes.
//!
//! [`AppIcons`] is a global apart from [`super::Live`]: it knows where each
//! game's exe is and keeps every icon read so far. A view asks for an icon
//! while it renders. The first ask reads the exe on a background thread, and
//! the view, which observes the global, draws again when the icon is there.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{AnyElement, App, Global, RenderImage, Window, div, img, prelude::*, px};
use image::{Frame, RgbaImage};

use super::controls;
use super::theme::size;
use crate::core::game_paths::GamePaths;
use crate::core::state::Snapshot;
use crate::win::exe_icon;

/// One app's icon, as far as Latch has it.
#[derive(Debug, Clone)]
pub enum AppIcon {
    /// Being read. Its place stays empty, so nothing flashes or moves.
    Loading,
    Ready(Arc<RenderImage>),
    /// No path yet, no icon in the exe, or Windows won't let Latch read it.
    Missing,
}

pub struct AppIcons {
    paths: GamePaths,
    /// By exe and size in device pixels, so a second display with another
    /// scale gets its own sharp copy.
    icons: RefCell<HashMap<(PathBuf, u32), AppIcon>>,
}

impl Global for AppIcons {}

impl AppIcons {
    pub fn new(paths: GamePaths) -> Self {
        Self {
            paths,
            icons: RefCell::default(),
        }
    }

    /// Remember where a game's exe is. An icon that was missing there is
    /// looked for again: the drive may be back.
    pub fn learn(cx: &mut App, key: &str, path: &Path) {
        let icons = cx.global_mut::<Self>();
        icons.paths.learn(key, path);
        icons
            .icons
            .get_mut()
            .retain(|(exe, _), icon| exe != path || !matches!(icon, AppIcon::Missing));
    }

    pub fn forget(cx: &mut App, key: &str) {
        cx.global_mut::<Self>().paths.forget(key);
    }

    /// The icon of the game with this key.
    pub fn game(key: &str, window: &Window, cx: &App) -> AppIcon {
        cx.global::<Self>()
            .paths
            .get(key)
            .map_or(AppIcon::Missing, |path| Self::exe(path, window, cx))
    }

    /// The engaged game's icon, for the headline that names it. Without one
    /// the headline stands alone: the mark beside it already says "game".
    pub fn engaged(snapshot: &Snapshot, window: &Window, cx: &App) -> Option<AnyElement> {
        let game = snapshot.active.as_ref().filter(|_| !snapshot.paused)?;
        Self::game(&game.key, window, cx).element()
    }

    /// The icon of the exe at `path`.
    pub fn exe(path: &Path, window: &Window, cx: &App) -> AppIcon {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 16 to 80
        let edge = (f32::from(size::ICON_CELL) * window.scale_factor()).round() as u32;
        let key = (path.to_owned(), edge);
        let mut icons = cx.global::<Self>().icons.borrow_mut();
        if let Some(icon) = icons.get(&key) {
            return icon.clone();
        }
        icons.insert(key.clone(), AppIcon::Loading);
        cx.spawn(async move |cx| {
            let path = key.0.clone();
            let pixels = cx
                .background_executor()
                .spawn(async move { exe_icon::load(&path, edge) })
                .await;
            // gpui takes its pixels in BGRA order, as Windows gives them.
            let icon = pixels
                .and_then(|pixels| RgbaImage::from_raw(edge, edge, pixels))
                .map_or(AppIcon::Missing, |image| {
                    AppIcon::Ready(Arc::new(RenderImage::new(vec![Frame::new(image)])))
                });
            cx.update(|cx| {
                cx.global_mut::<Self>().icons.get_mut().insert(key, icon);
            });
        })
        .detach();
        AppIcon::Loading
    }
}

impl AppIcon {
    /// The icon in the cell every icon gets, or `fallback` from Windows' own
    /// icon font when there is none.
    pub fn or_glyph(&self, fallback: &'static str, cx: &App) -> AnyElement {
        self.element()
            .unwrap_or_else(|| controls::icon(fallback, cx).into_any_element())
    }

    /// The icon in the cell every icon gets; `None` when it is missing.
    pub fn element(&self) -> Option<AnyElement> {
        // 1 px down, as `controls::icon` sits, to center on the capitals.
        let cell = div()
            .flex_shrink_0()
            .relative()
            .top(px(1.))
            .size(size::ICON_CELL);
        match self {
            Self::Loading => Some(cell.into_any_element()),
            Self::Ready(image) => Some(
                cell.child(img(image.clone()).size_full())
                    .into_any_element(),
            ),
            Self::Missing => None,
        }
    }
}
