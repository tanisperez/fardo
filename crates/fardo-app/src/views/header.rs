//! The strip with the name of the archive, what can be done with all of it, and the notices.

use fardo_core::NodeId;
use gpui_kit::assets::IconName;
use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use rust_i18n::t;
use telaio_ui::components::{GhostButton, IconButton, InlineMessageKind, NoticeBar};

use crate::actions::*;
use crate::state::format;
use crate::state::locale::plural;
use crate::theme::PaletteExt;
use crate::theme::metrics::{HEADER_HEIGHT, HEADER_ICON, WIDE_WINDOW};

use super::format_icon::format_icon;
use super::keys::with_hint;
use super::root::AppView;

/// Something to know about the archive. Each one shows once.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Notice {
    /// It opens and extracts, but it cannot change.
    ReadOnly,
    /// Some files cannot be read.
    Damaged,
    /// The archive ends before it should.
    Truncated,
    /// Some entries try to leave the destination.
    Blocked,
    /// Every file is right, and how many there are.
    Tested(usize),
    /// How many changes were saved.
    Saved(usize),
    /// Another application changed a file that was opened from here.
    Edited(NodeId),
    /// The file of the archive is not the one that was opened.
    Changed,
    /// Something could not be done.
    Problem(String),
}

impl Notice {
    /// Whether the archive is like that, and not something that happened.
    fn is_about_the_archive(&self) -> bool {
        matches!(
            self,
            Notice::ReadOnly | Notice::Damaged | Notice::Truncated | Notice::Blocked
        )
    }
}

/// The strip under the title bar.
pub(super) fn strip(cx: &App) -> Div {
    h_flex()
        .flex_none()
        .w_full()
        .h(px(HEADER_HEIGHT))
        .pl(px(16.0))
        .pr(px(14.0))
        .gap(px(12.0))
        .items_center()
        .border_b_1()
        .border_color(cx.palette().border)
}

/// The name of an archive over what is said of it.
pub(super) fn name_and_detail(name: String, detail: String, cx: &App) -> Div {
    v_flex()
        .flex_1()
        .min_w_0()
        .gap(px(2.0))
        .child(
            div()
                .truncate()
                .text_size(px(15.0))
                .line_height(px(20.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(name),
        )
        .child(
            div()
                .truncate()
                .text_size(px(12.0))
                .line_height(px(16.0))
                .text_color(cx.palette().fg_muted)
                .child(detail),
        )
}

impl AppView {
    pub(super) fn notify_about(&mut self, notice: Notice, cx: &mut Context<Self>) {
        // What happened before is old news.
        self.notices.retain(|other| {
            other.is_about_the_archive()
                || matches!(other, Notice::Edited(_))
                || std::mem::discriminant(other) != std::mem::discriminant(&notice)
        });
        if !self.notices.contains(&notice) {
            self.notices.push(notice);
        }
        cx.notify();
    }

    /// Something starts: what the last thing left goes away.
    pub(super) fn forget_news(&mut self) {
        self.outcome = None;
        self.notices.retain(|notice| {
            notice.is_about_the_archive() || matches!(notice, Notice::Edited(_) | Notice::Changed)
        });
    }

    pub(super) fn render_header(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let session = self.session()?;
        let narrow = f32::from(window.viewport_size().width) < WIDE_WINDOW;
        let archive = &session.archive;
        let listing = archive.listing();
        let can_add = self.can_modify();
        let busy = self.job.is_some();
        let detail = format::summary(listing, session.count(), session.pending(), narrow);
        let add =
            cx.listener(|this, _: &ClickEvent, window, cx| this.ask_to_add(false, window, cx));
        let test = cx.listener(|this, _: &ClickEvent, window, cx| this.test(window, cx));
        let buttons = match narrow {
            true => h_flex()
                .child(
                    IconButton::new("header-add", IconName::FilePlus)
                        .large()
                        .tooltip(t!("action.add"))
                        .disabled(!can_add)
                        .on_click(add),
                )
                .child(
                    IconButton::new("header-test", IconName::ShieldCheck)
                        .large()
                        .tooltip(with_hint(t!("action.test"), &Test, cx))
                        .disabled(busy)
                        .on_click(test),
                ),
            false => h_flex()
                .gap(px(6.0))
                .child(
                    GhostButton::new("header-add", t!("action.add"))
                        .icon(IconName::FilePlus)
                        .disabled(!can_add)
                        .on_click(add),
                )
                .child(
                    GhostButton::new("header-test", t!("action.test"))
                        .icon(IconName::ShieldCheck)
                        .disabled(busy)
                        .on_click(test),
                ),
        };
        Some(
            strip(cx)
                .child(format_icon(Some(listing.format), HEADER_ICON))
                .child(name_and_detail(archive.name(), detail, cx))
                .child(buttons.flex_none())
                .into_any_element(),
        )
    }

    pub(super) fn render_notices(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.notices
            .iter()
            .enumerate()
            .filter_map(|(index, notice)| self.render_notice(index, notice, cx))
            .collect()
    }

    fn render_notice(
        &self,
        index: usize,
        notice: &Notice,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if let Notice::Problem(text) = notice {
            return Some(self.render_problem(index, text, cx));
        }
        let session = self.session()?;
        let label = session.format().label();
        let weak = cx.weak_entity();
        // What a button of the notice does.
        let act = move |act: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            let weak = weak.clone();
            move |window: &mut Window, cx: &mut App| {
                let _ = weak.update(cx, |this, cx| act(this, window, cx));
            }
        };
        let bar = |kind, text: String| NoticeBar::new(format!("notice-{index}"), kind, text);
        let bar = match notice {
            Notice::ReadOnly => bar(
                InlineMessageKind::Info,
                match session.archive.listing().parts > 1 {
                    true => t!("notice.read_only_parts").into_owned(),
                    false => t!("notice.read_only", format = label).into_owned(),
                },
            )
            .action(
                t!("notice.convert"),
                act(|this, window, cx| this.convert(window, cx)),
            ),
            Notice::Damaged => bar(
                InlineMessageKind::Danger,
                t!(
                    "notice.damaged",
                    format = label,
                    damaged = session.damaged(),
                    files = format::files(session.count().0)
                )
                .into_owned(),
            ),
            Notice::Truncated => bar(
                InlineMessageKind::Danger,
                t!("notice.truncated", format = label).into_owned(),
            ),
            Notice::Blocked => bar(
                InlineMessageKind::Warning,
                plural("notice.blocked", session.archive.listing().blocked()),
            )
            .action(
                t!("notice.see_blocked"),
                act(|this, _, cx| this.show_blocked(cx)),
            ),
            Notice::Tested(files) => {
                bar(InlineMessageKind::Success, plural("notice.tested", *files))
            }
            Notice::Saved(changes) => {
                bar(InlineMessageKind::Success, plural("notice.saved", *changes))
            }
            Notice::Edited(id) => bar(
                InlineMessageKind::Info,
                t!("notice.edited", name = session.tree.name(*id)).into_owned(),
            )
            .action(t!("notice.update", format = label), {
                let (weak, id) = (cx.weak_entity(), *id);
                move |_, cx| {
                    let _ = weak.update(cx, |this, cx| this.take_edited(id, cx));
                }
            }),
            Notice::Changed => bar(
                InlineMessageKind::Warning,
                t!("notice.changed").into_owned(),
            )
            .action(
                t!("notice.open_again"),
                act(|this, window, cx| this.open_again(window, cx)),
            ),
            Notice::Problem(_) => return None,
        };
        // What is dangerous stays on screen.
        let bar = match notice {
            Notice::Blocked | Notice::Changed => bar,
            _ => bar.on_close(Self::closing(notice, cx)),
        };
        Some(bar.into_any_element())
    }

    fn render_problem(&self, index: usize, text: &str, cx: &mut Context<Self>) -> AnyElement {
        let notice = Notice::Problem(text.to_string());
        NoticeBar::new(
            format!("notice-{index}"),
            InlineMessageKind::Danger,
            text.to_string(),
        )
        .on_close(Self::closing(&notice, cx))
        .into_any_element()
    }

    /// Takes a notice away.
    fn closing(notice: &Notice, cx: &mut Context<Self>) -> impl Fn(&mut Window, &mut App) + use<> {
        let (weak, notice) = (cx.weak_entity(), notice.clone());
        move |_, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.notices.retain(|other| *other != notice);
                cx.notify();
            });
        }
    }

    /// Selects the entries that are never extracted.
    fn show_blocked(&mut self, cx: &mut Context<Self>) {
        if let Some(first) = self
            .session_mut()
            .and_then(|session| session.select_blocked())
        {
            self.scroll.scroll_to_item(first, ScrollStrategy::Center);
        }
        cx.notify();
    }
}
