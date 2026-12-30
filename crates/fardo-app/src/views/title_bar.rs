//! The title bar: the app, opening and making an archive, the search in the middle and Settings.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use rust_i18n::t;
use telaio_ui::components::{
    CloseButton, HoverInput, KeyCap, no_drag, title_button, vertical_divider,
};

use crate::actions::*;
use crate::theme::PaletteExt;
use crate::theme::metrics::{
    LOGO_SIZE, RADIUS_MD, SEARCH_HEIGHT, SEARCH_MIN_WINDOW, SEARCH_WIDTH, TITLE_BAR_HEIGHT,
    TITLE_BUTTON_SIZE,
};

use super::keys::with_hint;
use super::logo::logo;
use super::root::AppView;

impl AppView {
    pub(super) fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session().is_some() {
            self.searching = true;
            self.search.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
            cx.notify();
        }
    }

    pub(super) fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.searching = false;
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        if let Some(session) = self.session_mut() {
            session.search("");
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// From the search to the first thing it found.
    fn leave_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        if let Some(session) = self.session_mut()
            && session.cursor().is_none()
        {
            session.move_cursor(1, false);
        }
        cx.notify();
    }

    fn text_button(
        id: &'static str,
        icon: IconName,
        label: SharedString,
        action: &dyn Action,
        cx: &App,
    ) -> Button {
        let palette = cx.palette();
        Button::new(id)
            .ghost()
            .h(px(TITLE_BUTTON_SIZE))
            .px_2()
            .rounded(px(RADIUS_MD - 2.0))
            .text_color(palette.fg)
            .icon(Icon::new(icon).small().text_color(palette.fg_muted))
            .child(label.clone())
            .tooltip(with_hint(label, action, cx))
    }

    pub(super) fn render_title_bar(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = cx.palette();
        let wide = f32::from(window.viewport_size().width) >= SEARCH_MIN_WINDOW;
        let searchable = self.session().is_some();
        let open = Self::text_button(
            "title-open",
            IconName::FolderOpen,
            t!("action.open").into(),
            &OpenArchive,
            cx,
        )
        .on_click(cx.listener(|this, _, window, cx| this.ask_to_open(window, cx)));
        let new = Self::text_button(
            "title-new",
            IconName::Plus,
            t!("action.new").into(),
            &NewArchive,
            cx,
        )
        .on_click(cx.listener(|this, _, window, cx| this.ask_new(window, cx)));
        let bar = telaio_app::window::title_bar(window, cx)
            // Without this, the button of Linux closes the window and nothing asks before.
            .on_close_window(cx.listener(|view, _, window, cx| {
                if view.should_close(window, cx) {
                    window.remove_window();
                }
            }))
            .h(px(TITLE_BAR_HEIGHT))
            .child(
                h_flex()
                    .size_full()
                    .items_center()
                    .gap(px(4.0))
                    .child(logo(LOGO_SIZE))
                    .child(
                        div()
                            .ml(px(4.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(fardo_cli::IDENTITY.name),
                    )
                    .child(vertical_divider(16.0, &palette).ml(px(8.0)).mr(px(4.0)))
                    .child(no_drag(open))
                    .child(no_drag(new))
                    .when(searchable && !wide && self.searching, |bar| {
                        bar.child(
                            no_drag(self.render_search(window, cx))
                                .flex_1()
                                .min_w_0()
                                .mx(px(6.0)),
                        )
                    })
                    .when(wide || !self.searching, |bar| bar.child(div().flex_1()))
                    .children(self.render_update_button(cx).map(no_drag))
                    .when(searchable && !wide && !self.searching, |bar| {
                        bar.child(no_drag(
                            title_button("title-find", IconName::Search)
                                .tooltip(with_hint(t!("search.placeholder"), &Find, cx))
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.open_search(window, cx)),
                                ),
                        ))
                    })
                    .child(no_drag(
                        title_button("title-settings", IconName::Settings)
                            .tooltip(with_hint(t!("settings.title"), &OpenSettings, cx))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.open_settings(window, cx)),
                            ),
                    ))
                    .child(div().w(px(2.0))),
            );
        if !searchable || !wide {
            return bar.into_any_element();
        }
        // Centered on the whole window: the bar lays its controls out beside the window buttons,
        // so centering inside it would be off by half their width.
        div()
            .relative()
            .w_full()
            .flex_none()
            .child(bar)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(no_drag(self.render_search(window, cx)).w(px(SEARCH_WIDTH))),
            )
            .into_any_element()
    }

    fn render_search(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let palette = cx.palette();
        let empty = self.search.read(cx).value().is_empty();
        let focused = self.search.read(cx).focus_handle(cx).is_focused(window);
        let end = match empty && !focused {
            true => super::keys::hint(&Find, cx)
                .map(|keys| KeyCap::new(keys).small().into_any_element()),
            false => Some(
                CloseButton::new("search-close")
                    .on_click(cx.listener(|this, _, window, cx| this.close_search(window, cx)))
                    .into_any_element(),
            ),
        };
        let field = Input::new(&self.search)
            .h(px(SEARCH_HEIGHT))
            .prefix(
                Icon::new(IconName::Search)
                    .with_size(px(14.0))
                    .text_color(palette.fg_subtle),
            )
            .when_some(end, |field, end| field.suffix(end));
        div()
            .id("search")
            .w_full()
            .h(px(SEARCH_HEIGHT))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => {
                        cx.stop_propagation();
                        this.close_search(window, cx);
                    }
                    "down" | "enter" => {
                        cx.stop_propagation();
                        this.leave_search(window, cx);
                    }
                    _ => {}
                }
            }))
            .child(HoverInput::new("search-input", &self.search, field).focus_halo(true))
    }
}
