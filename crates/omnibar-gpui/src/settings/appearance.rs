//! Settings → Apariencia pane: theme preview cards (core/animated/
//! popular) and OS font pickers.

use super::*;

impl SettingsView {
    fn preview_card(
        &self,
        cx: &mut Context<Self>,
        id: &'static str,
        label: String,
        active: bool,
    ) -> Stateful<Div> {
        let t = crate::themes::theme_tokens(id);
        div()
            .id(SharedString::from(format!("theme-{id}")))
            .w(px(150.0))
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .bg(rgb(t.surface))
            .border_1()
            .border_color(rgb(if active { t.accent } else { SURFACE_EDGE }))
            .rounded_md()
            .cursor_pointer()
            .hover(move |s| s.border_color(rgb(t.accent)))
            .on_click(cx.listener(move |this, _e, _w, cx| {
                this.apply(
                    SettingsPatch {
                        theme: Some(id.to_string()),
                        ..Default::default()
                    },
                    cx,
                )
            }))
            .child(div().text_sm().text_color(rgb(t.text)).child(label))
            .child(
                div()
                    .h(px(6.0))
                    .w(px(80.0))
                    .rounded_full()
                    .bg(rgb(t.accent)),
            )
            .child(
                div()
                    .h(px(6.0))
                    .w(px(80.0))
                    .rounded_full()
                    .bg(rgb(t.bar_track)),
            )
    }

    pub(super) fn appearance_pane(&self, cx: &mut Context<Self>) -> Div {
        let settings = current_settings(&self.state);
        let mut pane = div().flex().flex_col().gap_3();
        pane = pane.child(div().text_base().child(self.t("settings.themeCatCore")));
        let mut grid = div().flex().flex_wrap().gap_2();
        for (id, label) in CORE_LABELS {
            let t = crate::themes::theme_tokens(id);
            let (surface, text, accent) = (t.surface, t.text, t.accent);
            let active = settings.theme == id;
            grid = grid.child(
                div()
                    .id(SharedString::from(format!("theme-{id}")))
                    .w(px(150.0))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2()
                    .bg(rgb(surface))
                    .border_1()
                    .border_color(rgb(if active { accent } else { SURFACE_EDGE }))
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.border_color(rgb(accent)))
                    .on_click(cx.listener(move |this, _e, _w, cx| {
                        this.apply(
                            SettingsPatch {
                                theme: Some(id.to_string()),
                                ..Default::default()
                            },
                            cx,
                        )
                    }))
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(text))
                            .child(label.to_string()),
                    )
                    .child(div().h(px(6.0)).w(px(80.0)).rounded_full().bg(rgb(accent))),
            );
        }
        pane = pane.child(grid);

        for (heading_key, ids) in [
            ("settings.themeCatAnimated", ANIMATED_THEMES),
            ("settings.themeCatPopular", POPULAR_THEMES),
        ] {
            pane = pane.child(div().text_base().child(self.t(heading_key)));
            let mut row = div().flex().flex_wrap().gap_2();
            for id in ids {
                let label = {
                    let raw = id.replace('-', " ");
                    let mut chars = raw.chars();
                    match chars.next() {
                        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                        None => raw,
                    }
                };
                row = row.child(self.preview_card(cx, id, label, settings.theme == *id));
            }
            pane = pane.child(row);
        }

        pane = pane
            .child(div().text_base().child(self.t("settings.font")))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(TEXT_DIM))
                    .child(settings.font.clone()),
            )
            .child(self.font_list(cx, true, &settings.font))
            .child(div().text_base().child(self.t("settings.monoFont")))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(TEXT_DIM))
                    .child(settings.mono_font.clone()),
            )
            .child(self.font_list(cx, false, &settings.mono_font));
        pane
    }

    fn font_list(&self, cx: &mut Context<Self>, is_ui: bool, current: &str) -> Stateful<Div> {
        let mut list = div()
            .id(SharedString::from(if is_ui {
                "ui-font-list"
            } else {
                "mono-font-list"
            }))
            .overflow_y_scroll()
            .h(px(132.0))
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(rgb(SURFACE_EDGE))
            .rounded_md();
        for (i, family) in self.fonts.iter().enumerate() {
            let family = family.clone();
            let family_label = family.clone();
            let active = family == current;
            list = list.child(
                div()
                    .id(SharedString::from(format!(
                        "{}-font-{i}",
                        if is_ui { "ui" } else { "mono" }
                    )))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(0x161d2e)))
                    .on_click(cx.listener(move |this, _e, _w, cx| {
                        let patch = if is_ui {
                            SettingsPatch {
                                font: Some(family.clone()),
                                ..Default::default()
                            }
                        } else {
                            SettingsPatch {
                                mono_font: Some(family.clone()),
                                ..Default::default()
                            }
                        };
                        this.apply(patch, cx)
                    }))
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(if active { ACCENT } else { TEXT }))
                            .child(family_label),
                    ),
            );
        }
        list
    }
}
