//! The icon of an archive: a page with the letters of its format. An image, not a gpui `svg`,
//! because gpui paints an `svg` in one color.

use std::sync::{Arc, LazyLock};

use fardo_core::Format;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::theme::formats;

static PAGE: LazyLock<Arc<Image>> = LazyLock::new(|| {
    let page = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 68"><path d="M9 7a5 5 0 0 1 5-5h25l16 16v43a5 5 0 0 1-5 5H14a5 5 0 0 1-5-5z" fill="#f6f7f9" stroke="#c3c7d0" stroke-width="1.5"/><path d="M39 2v11a5 5 0 0 0 5 5h11z" fill="#d5d8e0"/><path d="M17 27h30" stroke="#c3c7d0" stroke-width="3" stroke-linecap="round"/></svg>"##;
    Arc::new(Image::from_bytes(
        ImageFormat::Svg,
        page.as_bytes().to_vec(),
    ))
});

/// The height of the page for its width.
const RATIO: f32 = 68.0 / 64.0;

/// The page of a format, `width` logical pixels wide. Without a format, a page with nothing.
pub fn format_icon(format: Option<Format>, width: f32) -> Div {
    let height = width * RATIO;
    let letters = format.map_or("", Format::short_label);
    let size = if letters.len() < 3 { 0.25 } else { 0.227 };
    div()
        .relative()
        .flex_none()
        .w(px(width))
        .h(px(height))
        .child(img(PAGE.clone()).size_full())
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(height * 0.15))
                .flex()
                .justify_center()
                .text_size(px(width * size))
                .line_height(px(width * 0.27))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(formats::color(format))
                .child(letters),
        )
}
