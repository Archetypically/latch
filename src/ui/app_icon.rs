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

use gpui::{
    AnyElement, App, Global, Pixels, RenderImage, Rgba, Window, WindowAppearance, div, img,
    prelude::*, px,
};
use image::{Frame, RgbaImage};

use super::controls;
use super::theme::{Theme, size, space};
use crate::core::game_paths::GamePaths;
use crate::core::state::Snapshot;
use crate::win::exe_icon;

/// One app's icon, as far as Latch has it.
#[derive(Debug, Clone)]
pub enum AppIcon {
    /// Being read. Its place stays empty, so nothing flashes or moves.
    Loading,
    Ready(Arc<RenderImage>, Faint),
    /// No path yet, no icon in the exe, or Windows won't let Latch read it.
    Missing,
}

/// Which backgrounds an icon all but vanishes on: black artwork on the dark
/// one, white on the light one.
#[derive(Debug, Clone, Copy)]
pub struct Faint {
    dark: bool,
    light: bool,
}

/// How far a faint icon's tile reaches past it.
const TILE_MARGIN: Pixels = px(2.);
/// An icon is faint when less than this share of it stands out.
const LEGIBLE_SHARE: f32 = 0.1;
/// What standing out takes: the contrast WCAG asks of graphics.
const LEGIBLE_CONTRAST: f32 = 3.;

impl Faint {
    /// From the icon's straight-alpha BGRA pixels.
    fn measure(pixels: &[u8]) -> Self {
        let on = |appearance| {
            let ground = Rgba::from(Theme::new(appearance, false).background);
            legible_share(pixels, ground) < LEGIBLE_SHARE
        };
        Self {
            dark: on(WindowAppearance::Dark),
            light: on(WindowAppearance::Light),
        }
    }
}

/// How much of the icon, by coverage, contrasts with `ground`.
fn legible_share(pixels: &[u8], ground: Rgba) -> f32 {
    let base = luminance([ground.r, ground.g, ground.b]);
    let (mut all, mut legible) = (0., 0.);
    for &[b, g, r, a] in pixels.as_chunks::<4>().0 {
        let alpha = f32::from(a) / 255.;
        let over = |ink: u8, under: f32| f32::from(ink) / 255. * alpha + under * (1. - alpha);
        let shown = luminance([over(r, ground.r), over(g, ground.g), over(b, ground.b)]);
        all += alpha;
        if (shown.max(base) + 0.05) / (shown.min(base) + 0.05) >= LEGIBLE_CONTRAST {
            legible += alpha;
        }
    }
    if all > 0. { legible / all } else { 0. }
}

/// WCAG relative luminance of an sRGB color.
fn luminance(rgb: [f32; 3]) -> f32 {
    let [r, g, b] = rgb.map(|c| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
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
    pub fn engaged(
        snapshot: &Snapshot,
        theme: &Theme,
        window: &Window,
        cx: &App,
    ) -> Option<AnyElement> {
        let game = snapshot.active.as_ref().filter(|_| !snapshot.paused)?;
        Self::game(&game.key, window, cx).element(theme)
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
            let icon = cx
                .background_executor()
                .spawn(async move { AppIcon::read(&path, edge) })
                .await
                .unwrap_or(AppIcon::Missing);
            cx.update(|cx| {
                cx.global_mut::<Self>().icons.get_mut().insert(key, icon);
            });
        })
        .detach();
        AppIcon::Loading
    }
}

impl AppIcon {
    fn read(path: &Path, edge: u32) -> Option<Self> {
        let pixels = exe_icon::load(path, edge)?;
        let faint = Faint::measure(&pixels);
        for appearance in [WindowAppearance::Dark, WindowAppearance::Light] {
            let ground = Rgba::from(Theme::new(appearance, false).background);
            log::info!(
                "SHARE {:.3} {appearance:?} {}",
                legible_share(&pixels, ground),
                path.display()
            );
        }
        // gpui takes its pixels in BGRA order, as Windows gives them.
        let image = RgbaImage::from_raw(edge, edge, pixels)?;
        let image = RenderImage::new(vec![Frame::new(image)]);
        Some(Self::Ready(Arc::new(image), faint))
    }

    /// The icon in the cell every icon gets, or `fallback` from Windows' own
    /// icon font when there is none.
    pub fn or_glyph(&self, fallback: &'static str, theme: &Theme, cx: &App) -> AnyElement {
        self.element(theme)
            .unwrap_or_else(|| controls::icon(fallback, cx).into_any_element())
    }

    /// The icon in the cell every icon gets; `None` when it is missing. One
    /// that would vanish on this theme sits on a small tile.
    pub fn element(&self, theme: &Theme) -> Option<AnyElement> {
        // 1 px down, as `controls::icon` sits, to center on the capitals.
        let cell = div()
            .flex_shrink_0()
            .relative()
            .top(px(1.))
            .size(size::ICON_CELL);
        match self {
            Self::Loading => Some(cell.into_any_element()),
            Self::Ready(image, faint) => {
                let faint = if theme.dark { faint.dark } else { faint.light };
                Some(
                    cell.when(faint, |cell| {
                        cell.child(
                            div()
                                .absolute()
                                .inset(-TILE_MARGIN)
                                .rounded(space::RADIUS_CHIP)
                                .bg(theme.text_secondary),
                        )
                    })
                    .child(img(image.clone()).size_full())
                    .into_any_element(),
                )
            }
            Self::Missing => None,
        }
    }
}
