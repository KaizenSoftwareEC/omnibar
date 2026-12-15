//! Transient on-screen alert overlay (ROADMAP §1): a frameless themed card
//! at the taskbar corner showing one alert event. Clicking it dismisses;
//! the shell auto-dismisses after a few seconds (generation-guarded so a
//! newer alert is never closed by an older timer).

use crate::shell::Shell;
use gpui::{
    div, px, rgb, App, AppContext, Context, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Render, Styled, Window,
};
use service::current_settings;
use std::sync::Arc;

pub struct OverlayView {
    shell: Arc<Shell>,
    title: String,
    body: String,
}

impl Render for OverlayView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = current_settings(&self.shell.service);
        let t = crate::themes::theme_tokens(&settings.theme);
        let locales = crate::i18n::Locales::shared();
        div()
            .size_full()
            .bg(rgb(t.surface))
            .border_1()
            .border_color(rgb(t.surface_edge))
            .rounded(px(8.0))
            .p_3()
            .flex()
            .flex_col()
            .gap_1()
            .cursor_pointer()
            .child(div().text_base().child(self.title.clone()))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(t.text_dim))
                    .child(self.body.clone()),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(t.text_dim))
                    .child(locales.t(&settings.language, "alerts.overlayDismiss")),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    crate::shell::close_alert_overlay(cx, &this.shell);
                }),
            )
    }
}

pub(crate) fn overlay_entity(
    _window: &mut Window,
    cx: &mut App,
    shell: &Arc<Shell>,
    title: String,
    body: String,
) -> gpui::Entity<OverlayView> {
    cx.new(|_| OverlayView {
        shell: shell.clone(),
        title,
        body,
    })
}
