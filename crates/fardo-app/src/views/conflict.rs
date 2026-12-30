//! The question of a name already taken: both files side by side, and what to do.

use std::rc::Rc;

use fardo_archive::{Answer, OnConflict};
use fardo_core::Listing;
use gpui_kit::assets::IconName;
use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use rust_i18n::t;
use telaio_ui::components::{
    DangerButton, GhostButton, ModalPlacement, PrimaryButton, framed_dialog, labelled_checkbox,
    modal_body, modal_footer, modal_header_with_icon,
};

use crate::state::format;
use crate::state::launch::name_of;
use crate::state::locale::plural;
use crate::theme::metrics::{CONFLICT_WIDTH, RADIUS_MD};
use crate::theme::{Palette, PaletteExt};

use super::jobs::Question;

/// One of the two files.
#[derive(Clone)]
struct Side {
    size: Option<u64>,
    modified: Option<i64>,
}

struct State {
    question: Question,
    format: &'static str,
    folder: String,
    new: Side,
    old: Side,
    /// Whether the answer is for the next conflicts too.
    all: bool,
}

/// Asks about a conflict. Closing the dialog drops the question, which cancels the task. `answered`
/// runs with every answer.
pub(super) fn open(
    question: Question,
    listing: &Listing,
    folder: String,
    answered: impl Fn(&mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let conflict = &question.0;
    let entry = listing.entries.get(conflict.entry);
    let old = Side {
        size: Some(conflict.size),
        modified: conflict.modified,
    };
    let state = cx.new(|_| State {
        format: listing.format.label(),
        folder,
        new: Side {
            size: entry.and_then(|entry| entry.size),
            modified: entry.and_then(|entry| entry.modified),
        },
        old,
        all: false,
        question,
    });
    let answered: Rc<dyn Fn(&mut App)> = Rc::new(answered);
    window.open_dialog(cx, move |dialog, window, _| {
        let (ok, content) = (state.clone(), state.clone());
        let (on_ok, on_click) = (answered.clone(), answered.clone());
        framed_dialog(
            dialog.overlay_closable(false).on_ok(move |_, _, cx| {
                answer(&ok, OnConflict::KeepBoth, cx);
                on_ok(cx);
                true
            }),
            CONFLICT_WIDTH,
            None,
            ModalPlacement::DEFAULT,
            window,
            move |_, cx| render(&content, &on_click, cx),
        )
    });
}

fn answer(state: &Entity<State>, action: OnConflict, cx: &App) {
    let state = state.read(cx);
    let _ = state.question.1.send(Answer::Do {
        action,
        all: state.all,
    });
}

fn render(state: &Entity<State>, answered: &Rc<dyn Fn(&mut App)>, cx: &mut App) -> AnyElement {
    let palette = cx.palette();
    let shown = state.read(cx);
    let conflict = &shown.question.0;
    let newer = |a: &Side, b: &Side| match (a.modified, b.modified) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    };
    let button = |action: OnConflict| {
        let (state, answered) = (state.clone(), answered.clone());
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            answer(&state, action, cx);
            window.close_dialog(cx);
            answered(cx);
        }
    };
    let toggle = state.clone();
    let others = conflict.others;
    v_flex()
        .child(modal_header_with_icon(
            IconName::TriangleAlert,
            palette.warning,
            t!("conflict.title", name = name_of(&conflict.path)),
            cx,
        ))
        .child(
            modal_body()
                .child(
                    div()
                        .text_color(palette.fg_muted)
                        .child(t!("conflict.text", folder = shown.folder.as_str())),
                )
                .child(
                    h_flex()
                        .items_stretch()
                        .gap(px(12.0))
                        .child(card(
                            t!("conflict.new", format = shown.format).into(),
                            &shown.new,
                            newer(&shown.new, &shown.old),
                            &palette,
                        ))
                        .child(card(
                            t!("conflict.old").into(),
                            &shown.old,
                            newer(&shown.old, &shown.new),
                            &palette,
                        )),
                )
                .when(others > 0, |body| {
                    body.child(
                        labelled_checkbox(
                            "conflict-all",
                            shown.all,
                            plural("conflict.all", others),
                            &palette,
                        )
                        .on_change(move |checked, _, cx| {
                            toggle.update(cx, |state, cx| {
                                state.all = *checked;
                                cx.notify();
                            });
                        }),
                    )
                }),
        )
        .child(
            modal_footer(cx)
                .child(
                    GhostButton::new("conflict-skip", t!("conflict.skip"))
                        .on_click(button(OnConflict::Skip)),
                )
                .child(div().flex_1())
                .child(
                    DangerButton::new("conflict-replace", t!("conflict.replace"))
                        .on_click(button(OnConflict::Replace)),
                )
                .child(
                    PrimaryButton::new("conflict-keep", t!("conflict.keep_both"))
                        .autofocus()
                        .on_click(button(OnConflict::KeepBoth)),
                ),
        )
        .into_any_element()
}

fn card(label: SharedString, side: &Side, newer: bool, palette: &Palette) -> impl IntoElement {
    v_flex()
        .flex_1()
        .min_w_0()
        .p(px(12.0))
        .rounded(px(RADIUS_MD))
        .border_1()
        .border_color(palette.border)
        .bg(palette.raised)
        .text_size(px(12.0))
        .line_height(px(18.0))
        .text_color(palette.fg_muted)
        .child(label)
        .child(
            div()
                .mt(px(6.0))
                .text_size(px(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(palette.fg)
                .child(side.size.map(format::bytes).unwrap_or_default()),
        )
        .child(format::date(side.modified))
        .child(
            div()
                .h(px(18.0))
                .text_color(palette.success)
                .when(newer, |line| line.child(t!("conflict.newer"))),
        )
}
