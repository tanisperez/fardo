//! Quick look: a file of the archive over the window, with the space bar. The file goes to a
//! folder of the cache, never to the one of the archive.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use rust_i18n::t;
use telaio_ui::components::scrollbar::list_overlay;
use telaio_ui::components::{
    CloseButton, EmptyState, ModalPlacement, SecondaryButton, framed_dialog,
};

use crate::state::format;
use crate::theme::PaletteExt;
use crate::theme::metrics::{MODAL_HEADER_HEIGHT, QUICK_LOOK, QUICK_LOOK_LINE};

use super::root::AppView;

/// The largest image that is drawn.
const MOST_IMAGE: u64 = 64 * 1024 * 1024;
/// How much of a text is shown.
const MOST_TEXT: u64 = 128 * 1024;
const MOST_LINES: usize = 2_000;

/// What a file shows.
#[derive(Clone)]
enum Look {
    Image(PathBuf),
    /// The lines, and whether there are more.
    Text(Arc<Vec<SharedString>>, bool),
    Nothing,
}

/// Works out what a file shows. Blocking.
fn look_at(path: &Path) -> Look {
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy());
    let extension = extension.unwrap_or_default().to_lowercase();
    let size = std::fs::metadata(path).map_or(0, |data| data.len());
    if matches!(
        extension.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "ico"
    ) && size <= MOST_IMAGE
    {
        return Look::Image(path.to_path_buf());
    }
    let mut bytes = Vec::new();
    let read = std::fs::File::open(path)
        .and_then(|file| file.take(MOST_TEXT).read_to_end(&mut bytes))
        .is_ok();
    match text_of(&bytes).filter(|_| read) {
        None => Look::Nothing,
        Some(text) => {
            let mut lines: Vec<SharedString> = text
                .lines()
                .take(MOST_LINES)
                .map(|line| line.replace('\t', "    ").into())
                .collect();
            let shown: usize = text.lines().count();
            // An empty file is a text too.
            if lines.is_empty() {
                lines.push(SharedString::default());
            }
            Look::Text(Arc::new(lines), size > MOST_TEXT || shown > MOST_LINES)
        }
    }
}

/// The text of some bytes, `None` when they are not one. The last character can be cut.
fn text_of(bytes: &[u8]) -> Option<String> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if bytes.contains(&0) {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text.to_string()),
        Err(error) if error.error_len().is_none() => {
            let whole = &bytes[..error.valid_up_to()];
            Some(String::from_utf8_lossy(whole).into_owned())
        }
        // A text of the old Windows encodings has few of these. Something else has many.
        Err(_) => {
            let strange = bytes
                .iter()
                .filter(|byte| **byte < 0x20 && !matches!(**byte, b'\t' | b'\n' | b'\r'))
                .count();
            (strange == 0).then(|| bytes.iter().map(|byte| *byte as char).collect())
        }
    }
}

impl AppView {
    pub(super) fn quick_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session() else {
            return;
        };
        let Some(id) = session.single().filter(|id| !session.tree.is_folder(*id)) else {
            return;
        };
        let name = SharedString::from(session.tree.name(id).to_string());
        let size = format::bytes(session.tree.size(id));
        self.bring_out(id, window, cx, move |_, path, window, cx| {
            let look = cx.background_spawn(async move { look_at(&path) });
            cx.spawn_in(window, async move |this, cx| {
                let look = look.await;
                let _ = this.update_in(cx, |_, window, cx| {
                    show(name, size, look, cx.entity(), window, cx);
                });
            })
            .detach();
        });
    }
}

fn show(
    name: SharedString,
    size: String,
    look: Look,
    view: Entity<AppView>,
    window: &mut Window,
    cx: &mut Context<AppView>,
) {
    let focus = cx.focus_handle();
    let keys = focus.clone();
    let scroll = UniformListScrollHandle::new();
    window.open_dialog(cx, move |dialog, window, _| {
        let viewport = window.viewport_size();
        let width = QUICK_LOOK.0.min(f32::from(viewport.width) - 80.0);
        let height = QUICK_LOOK.1.min(f32::from(viewport.height) - 80.0);
        let (name, size, look) = (name.clone(), size.clone(), look.clone());
        let (view, keys, scroll) = (view.clone(), keys.clone(), scroll.clone());
        framed_dialog(
            dialog,
            width,
            Some(height),
            ModalPlacement::Centered,
            window,
            move |_, cx| {
                let palette = cx.palette();
                let open = view.clone();
                v_flex()
                    .size_full()
                    .track_focus(&keys)
                    .on_key_down(|event: &KeyDownEvent, window, cx| {
                        if event.keystroke.key == "space" {
                            cx.stop_propagation();
                            window.close_dialog(cx);
                        }
                    })
                    .child(
                        h_flex()
                            .flex_none()
                            .h(px(MODAL_HEADER_HEIGHT))
                            .pl(px(12.0))
                            .pr(px(10.0))
                            .gap(px(10.0))
                            .items_center()
                            .border_b_1()
                            .border_color(palette.border)
                            .child(CloseButton::new("quick-look-close"))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(name.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.0))
                                    .text_color(palette.fg_muted)
                                    .child(size.clone()),
                            )
                            .child(
                                SecondaryButton::new("quick-look-open", t!("action.open"))
                                    .icon(IconName::ExternalLink)
                                    .on_click(move |_, window, cx| {
                                        window.close_dialog(cx);
                                        open.update(cx, |view, cx| view.open_item(window, cx));
                                    }),
                            ),
                    )
                    .child(render_look(&look, &scroll, cx))
                    .into_any_element()
            },
        )
    });
    window.defer(cx, move |window, cx| focus.focus(window, cx));
}

fn render_look(look: &Look, scroll: &UniformListScrollHandle, cx: &App) -> AnyElement {
    let palette = cx.palette();
    match look {
        Look::Image(path) => div()
            .flex_1()
            .min_h_0()
            .p(px(16.0))
            .flex()
            .items_center()
            .justify_center()
            .child(
                img(path.clone())
                    .max_w_full()
                    .max_h_full()
                    .object_fit(ObjectFit::ScaleDown),
            )
            .into_any_element(),
        Look::Text(lines, more) => {
            let mono = cx.theme().mono_font_family.clone();
            let lines = lines.clone();
            v_flex()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(
                            uniform_list("quick-look-lines", lines.len(), move |range, _, _| {
                                range
                                    .map(|line| {
                                        div()
                                            .h(px(QUICK_LOOK_LINE))
                                            .whitespace_nowrap()
                                            .child(lines[line].clone())
                                    })
                                    .collect::<Vec<_>>()
                            })
                            .track_scroll(scroll)
                            .size_full()
                            .px(px(16.0))
                            .py(px(10.0))
                            .font_family(mono)
                            .text_size(px(12.5))
                            .line_height(px(QUICK_LOOK_LINE)),
                        )
                        .child(list_overlay(scroll, "quick-look-scrollbar", &palette)),
                )
                .when(*more, |column| {
                    column.child(
                        div()
                            .flex_none()
                            .px(px(16.0))
                            .py(px(8.0))
                            .border_t_1()
                            .border_color(palette.border)
                            .text_size(px(12.0))
                            .text_color(palette.fg_muted)
                            .child(t!("quick_look.more")),
                    )
                })
                .into_any_element()
        }
        Look::Nothing => v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .child(
                EmptyState::new(t!("quick_look.nothing"))
                    .icon(IconName::EyeOff)
                    .description(t!("quick_look.nothing_detail")),
            )
            .into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::text_of;

    #[test]
    fn a_text_is_told_from_something_else() {
        assert_eq!(text_of(b"hola\n").as_deref(), Some("hola\n"));
        assert_eq!(text_of(b"\xef\xbb\xbfa").as_deref(), Some("a"));
        // Cut in the middle of the letter.
        assert_eq!(text_of(b"a\xc3").as_deref(), Some("a"));
        // Latin 1.
        assert_eq!(text_of(b"a\xf1o").as_deref(), Some("a\u{f1}o"));
        assert_eq!(text_of(b"MZ\x00\x01"), None);
        assert_eq!(text_of(b"\xff\x01\x02"), None);
    }
}
