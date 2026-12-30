//! The color of each family of formats, on the white page of their icon. The page is the same in
//! every theme, as the files of the desktop, so these do not come from the palette.

use fardo_core::Format;
use gpui_kit::{Hsla, rgb};

/// The color of the letters of a format.
pub fn color(format: Option<Format>) -> Hsla {
    let color = match format {
        Some(Format::Zip) => 0x7d5700,
        Some(Format::SevenZ) => 0x1c5fa0,
        Some(Format::Tar(_) | Format::Single(_)) => 0x0f6e52,
        Some(Format::Rar) => 0xa3326f,
        _ => 0x5c606e,
    };
    rgb(color).into()
}
