//! About: the version and its updates, where Latch comes from, and the two
//! files someone may want to open.

use std::path::Path;
use std::rc::Rc;

use gpui::{AnyElement, Context, Div, SharedString, Stateful, div, prelude::*, px};

use super::{Field, SettingsView, paths, sentence};
use crate::core::state::UpdateStatus;
use crate::ui::Live;
use crate::ui::controls::{self, Tone};
use crate::ui::motion::MotionExt as _;
use crate::ui::theme::{Fonts, Theme, glyph, size as type_size, space};

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
const LICENSE: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "#license");

impl SettingsView {
    #[allow(clippy::too_many_lines)] // one element tree; splitting it scatters the layout
    pub(super) fn render_about(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let status = Live::get(cx).status.clone();
        let config = self.config.as_ref().ok();
        let editable = config.is_some();
        let check_updates = config.is_some_and(|c| c.general.check_updates);

        let (update_text, update_failed): (SharedString, bool) = match &status.update {
            UpdateStatus::Idle => ("No update check yet.".into(), false),
            UpdateStatus::Checking => ("Checking…".into(), false),
            UpdateStatus::UpToDate => ("You have the latest version.".into(), false),
            UpdateStatus::Installing { version } => (
                format!("Installing {version}, then restarting.").into(),
                false,
            ),
            UpdateStatus::Deferred { version } => (
                format!("{version} installs when the game closes.").into(),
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
        let link = |id: &'static str, url: &'static str, theme: &Theme, cx: &mut Context<Self>| {
            controls::icon_button(id, glyph::OPEN, "Open", Tone::Quiet, false, theme, cx)
                .on_click(cx.listener(move |_, _, _, cx| Live::get(cx).services.open_link(url)))
        };

        div()
            .flex()
            .flex_col()
            .child(Self::page_title("About", theme))
            .child(controls::row_with(
                format!("Latch {}", status.version),
                (!update_failed).then(|| {
                    controls::secondary(update_text.clone(), theme)
                        .swap("update-status", update_text.clone())
                }),
                false,
                controls::busy_button(
                    "check-now",
                    glyph::SYNC,
                    "Check now",
                    Tone::Quiet,
                    busy,
                    theme,
                )
                .when(!busy, |d| {
                    d.on_click(cx.listener(|_, _, _, cx| {
                        Live::get(cx).services.check_for_updates();
                    }))
                }),
                theme,
            ))
            .child({
                let error = if update_failed {
                    update_text
                } else {
                    SharedString::default()
                };
                div()
                    .when(update_failed, |d| {
                        d.py(px(8.))
                            .child(controls::attention(error.clone(), theme))
                    })
                    .swap("update-failed", error)
            })
            .child(controls::row(
                "Check for updates daily",
                Some("Installs new versions between games.".into()),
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
            .children(self.page_problem(theme))
            .child(controls::row(
                "Source code",
                Some("On GitHub.".into()),
                false,
                link("open-source", REPOSITORY, theme, cx),
                theme,
            ))
            .child(controls::row(
                "License",
                Some("MIT or Apache 2.0.".into()),
                false,
                link("open-license", LICENSE, theme, cx),
                theme,
            ))
            .child(controls::section("Files", theme))
            .child(Self::file_row(
                "open-config",
                glyph::FILE,
                "Config file",
                &self.path,
                theme,
                cx,
            ))
            .child(Self::file_row(
                "open-log",
                glyph::LOG,
                "Log",
                &paths::log_path(),
                theme,
                cx,
            ))
            .into_any_element()
    }

    fn file_row(
        id: &'static str,
        glyph: &'static str,
        label: &'static str,
        path: &Path,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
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
                            .font_family(Fonts::global(cx).mono.clone())
                            .text_size(type_size::SECONDARY)
                            .line_height(px(16.))
                            .text_color(theme.text_secondary)
                            .child(path.display().to_string()),
                    ),
            )
            .child(Self::open_button(id, glyph, path, theme, cx))
    }

    /// "Open" for a file, in its default app.
    pub(super) fn open_button(
        id: &'static str,
        glyph: &'static str,
        path: &Path,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let path = path.to_owned();
        controls::icon_button(id, glyph, "Open", Tone::Quiet, false, theme, cx)
            .on_click(cx.listener(move |_, _, _, cx| Live::get(cx).services.open_path(&path)))
    }
}
