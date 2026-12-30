//! The question of a password: over the archive when its names are visible.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use rust_i18n::t;
use telaio_ui::components::{
    ModalPlacement, PrimaryButton, SecondaryButton, framed_dialog, modal_body, modal_footer,
    modal_header_with_icon,
};
use telaio_ui::metrics::MODAL_WIDTH_DEFAULT;

use std::sync::Arc;

use fardo_archive::Control;

use crate::state::errors;
use crate::theme::PaletteExt;

use super::root::AppView;

/// What runs once the password is right.
type Then = Box<dyn FnOnce(&mut AppView, &mut Window, &mut Context<AppView>)>;

/// The dialog while it is open.
struct State {
    input: Entity<InputState>,
    name: String,
    error: Option<String>,
    checking: bool,
    then: Option<Then>,
    _enter: Option<Subscription>,
}

/// The field of a password, with its error under it.
pub(super) fn password_field(
    input: &Entity<InputState>,
    error: Option<String>,
    cx: &App,
) -> impl IntoElement + use<> {
    let palette = cx.palette();
    let field = gpui_kit::component::input::Input::new(input)
        // `Styled`'s: the one of `Input` only sizes the fields with several lines.
        .map(Styled::h_full)
        .mask_toggle();
    v_flex()
        .w_full()
        .gap(px(7.0))
        .child(
            div().h(px(telaio_ui::metrics::CONTROL_HEIGHT)).child(
                telaio_ui::components::HoverInput::new(
                    ("password", input.entity_id()),
                    input,
                    field,
                )
                .focus_halo(true)
                .invalid(error.is_some())
                .h_full(),
            ),
        )
        .children(error.map(|error| {
            div()
                .text_size(px(12.0))
                .text_color(palette.danger)
                .child(error)
        }))
}

/// A field for a password.
pub(super) fn password_input<V>(
    placeholder: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Entity<InputState> {
    let placeholder = placeholder.into();
    cx.new(|cx| {
        InputState::new(window, cx)
            .masked(true)
            .placeholder(placeholder)
    })
}

impl AppView {
    /// Asks for the password of the archive on screen, and goes on with `then` when it is right.
    pub(super) fn ask_password(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(session) = self.session() else {
            return;
        };
        let name = session.archive.name();
        let input = password_input(t!("password.placeholder"), window, cx);
        let view = cx.weak_entity();
        let state = cx.new(|_| State {
            input: input.clone(),
            name,
            error: None,
            checking: false,
            then: Some(Box::new(then)),
            _enter: None,
        });
        let enter = window.subscribe(&input, cx, {
            let (state, view) = (state.downgrade(), view.clone());
            move |_, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    if let Some(state) = state.upgrade() {
                        try_password(&state, &view, window, cx);
                    }
                }
                InputEvent::Change => {
                    let _ = state.update(cx, |state, cx| {
                        state.error = None;
                        cx.notify();
                    });
                }
                _ => {}
            }
        });
        state.update(cx, |state, _| state._enter = Some(enter));
        window.open_dialog(cx, move |dialog, window, _| {
            let (state, view) = (state.clone(), view.clone());
            framed_dialog(
                dialog.overlay_closable(false),
                MODAL_WIDTH_DEFAULT,
                None,
                ModalPlacement::DEFAULT,
                window,
                move |_, cx| render(&state, &view, cx),
            )
        });
        window.defer(cx, move |window, cx| {
            input.update(cx, |input, cx| input.focus(window, cx));
        });
    }
}

fn try_password(
    state: &Entity<State>,
    view: &WeakEntity<AppView>,
    window: &mut Window,
    cx: &mut App,
) {
    let shown = state.read(cx);
    let password = shown.input.read(cx).value();
    if shown.checking || password.is_empty() {
        return;
    }
    let archive = view
        .read_with(cx, |view, _| {
            view.session().map(|session| session.archive.clone())
        })
        .ok()
        .flatten();
    let Some(archive) = archive else {
        return;
    };
    state.update(cx, |state, cx| {
        state.checking = true;
        cx.notify();
    });
    let opened = cx.background_spawn(async move {
        archive
            .as_ref()
            .clone()
            .with_password(&password, &Control::new())
    });
    let (state, view) = (state.downgrade(), view.clone());
    window
        .spawn(cx, async move |cx| {
            let opened = opened.await;
            let _ = cx.update(|window, cx| {
                // Closing the dialog is giving up.
                let Some(state) = state.upgrade() else {
                    return;
                };
                match opened {
                    Ok(archive) => {
                        let then = state.update(cx, |state, _| state.then.take());
                        window.close_dialog(cx);
                        let _ = view.update(cx, |view, cx| {
                            if let Some(session) = view.session_mut() {
                                session.archive = Arc::new(archive);
                            }
                            if let Some(then) = then {
                                then(view, window, cx);
                            }
                        });
                    }
                    Err(error) => state.update(cx, |state, cx| {
                        state.checking = false;
                        state.error = Some(errors::message(&error));
                        cx.notify();
                    }),
                }
            });
        })
        .detach();
}

fn render(state: &Entity<State>, view: &WeakEntity<AppView>, cx: &mut App) -> AnyElement {
    let palette = cx.palette();
    let shown = state.read(cx);
    let (state, view) = (state.clone(), view.clone());
    v_flex()
        .child(modal_header_with_icon(
            IconName::Lock,
            palette.accent_text,
            t!("password.title"),
            cx,
        ))
        .child(
            modal_body()
                .child(
                    div()
                        .text_color(palette.fg_muted)
                        .child(t!("password.text", name = shown.name.as_str())),
                )
                .child(password_field(&shown.input, shown.error.clone(), cx)),
        )
        .child(
            modal_footer(cx)
                .child(
                    SecondaryButton::new("password-cancel", t!("action.cancel"))
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .child(
                    PrimaryButton::new("password-ok", t!("action.continue"))
                        .disabled(shown.checking)
                        .on_click(move |_, window, cx| try_password(&state, &view, window, cx)),
                ),
        )
        .into_any_element()
}
