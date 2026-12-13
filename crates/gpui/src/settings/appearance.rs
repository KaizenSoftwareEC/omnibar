//! Settings → Apariencia pane: theme preview cards (core/animated/
//! popular) and OS font pickers.

use super::*;

/// One OS font family as a kit Select item: the row and the trigger both
/// render the name in its own font.
#[derive(Clone)]
pub(super) struct FontItem {
    name: String,
}

impl gpui_component::searchable_list::SearchableListItem for FontItem {
    type Value = String;

    fn title(&self) -> SharedString {
        SharedString::from(self.name.clone())
    }

    fn display_title(&self) -> Option<gpui::AnyElement> {
        Some(
            div()
                .font_family(SharedString::from(self.name.clone()))
                .child(self.name.clone())
                .into_any_element(),
        )
    }

    fn render(&self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        div()
            .font_family(SharedString::from(self.name.clone()))
            .child(self.name.clone())
    }

    fn value(&self) -> &String {
        &self.name
    }
}

impl SettingsView {
    fn preview_card(
        &self,
        cx: &mut Context<Self>,
        id: &'static str,
        label: String,
        active: bool,
    ) -> Stateful<Div> {
        let t = crate::themes::theme_tokens(id);
        let edge = self.tokens().surface_edge;
        div()
            .id(SharedString::from(format!("theme-{id}")))
            .w(px(150.0))
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .bg(rgb(t.surface))
            .border_1()
            .border_color(rgb(if active { t.accent } else { edge }))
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
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .child(div().text_sm().text_color(rgb(t.text)).child(label))
                    // Selected theme: check in the top-right corner.
                    .child(if active {
                        crate::panel::material_icon(
                            crate::panel::MaterialIcon::Check,
                            14.0,
                            t.accent,
                        )
                        .into_any_element()
                    } else {
                        div().w(px(14.0)).h(px(14.0)).into_any_element()
                    }),
            )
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

    pub(super) fn appearance_pane(&self, cx: &mut Context<Self>, fonts_tab: bool) -> Div {
        let settings = current_settings(&self.state);
        let edge = self.tokens().surface_edge;
        let mut pane = div().flex().flex_col().gap_3();
        if fonts_tab {
            pane = pane
                .child(div().text_base().child(self.t("settings.font")))
                .child(
                    Select::new(&self.ui_font_select)
                        .w_full()
                        .bg(rgb(self.tokens().bar_track))
                        .placeholder(settings.font.clone())
                        .search_placeholder(self.t("settings.fontSearch")),
                )
                .child(div().text_base().child(self.t("settings.monoFont")))
                .child(
                    Select::new(&self.mono_font_select)
                        .w_full()
                        .bg(rgb(self.tokens().bar_track))
                        .placeholder(settings.mono_font.clone())
                        .search_placeholder(self.t("settings.fontSearch")),
                )
                .child(div().text_base().child(self.t("settings.fontWeight")))
                .child(
                    Select::new(&self.weight_select)
                        .w_full()
                        .bg(rgb(self.tokens().bar_track)),
                )
                .child(div().text_base().child(self.t("settings.fontStyle")))
                .child(
                    Select::new(&self.style_select)
                        .w_full()
                        .bg(rgb(self.tokens().bar_track)),
                )
                .child(self.size_stepper(
                    cx,
                    self.t("settings.fontSize"),
                    format!("{:.0} px", settings.font_size),
                    "font-size-minus",
                    "font-size-plus",
                    SettingsPatch {
                        font_size: Some((settings.font_size - 1.0).clamp(10.0, 28.0)),
                        ..Default::default()
                    },
                    SettingsPatch {
                        font_size: Some((settings.font_size + 1.0).clamp(10.0, 28.0)),
                        ..Default::default()
                    },
                ))
                .child(self.size_stepper(
                    cx,
                    self.t("settings.monoFontSize"),
                    format!("{:.0} px", settings.mono_font_size),
                    "mono-size-minus",
                    "mono-size-plus",
                    SettingsPatch {
                        mono_font_size: Some((settings.mono_font_size - 1.0).clamp(9.0, 24.0)),
                        ..Default::default()
                    },
                    SettingsPatch {
                        mono_font_size: Some((settings.mono_font_size + 1.0).clamp(9.0, 24.0)),
                        ..Default::default()
                    },
                ))
                .child(self.size_stepper(
                    cx,
                    self.t("settings.lineHeight"),
                    if settings.line_height > 0.0 {
                        format!("{:.1}", settings.line_height)
                    } else {
                        "auto".to_string()
                    },
                    "line-height-minus",
                    "line-height-plus",
                    SettingsPatch {
                        line_height: Some(if settings.line_height <= 1.1 {
                            0.0
                        } else {
                            ((settings.line_height - 0.1) * 10.0).round() / 10.0
                        }),
                        ..Default::default()
                    },
                    SettingsPatch {
                        line_height: Some(if settings.line_height <= 0.0 {
                            1.0
                        } else {
                            ((settings.line_height + 0.1) * 10.0).round() / 10.0
                        }),
                        ..Default::default()
                    },
                ));
        } else {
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
                        .border_color(rgb(if active { accent } else { edge }))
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
                                .flex()
                                .items_center()
                                .justify_between()
                                .w_full()
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(rgb(text))
                                        .child(label.to_string()),
                                )
                                // Selected theme: check in the top-right corner.
                                .child(if active {
                                    crate::panel::material_icon(
                                        crate::panel::MaterialIcon::Check,
                                        14.0,
                                        accent,
                                    )
                                    .into_any_element()
                                } else {
                                    div().w(px(14.0)).h(px(14.0)).into_any_element()
                                }),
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
                            Some(first) => {
                                first.to_uppercase().collect::<String>() + chars.as_str()
                            }
                            None => raw,
                        }
                    };
                    row = row.child(self.preview_card(cx, id, label, settings.theme == *id));
                }
                pane = pane.child(row);
            }
        }
        pane
    }

    /// Label + [-] value [+] row applying a settings patch per step.
    pub(super) fn size_stepper(
        &self,
        cx: &mut Context<Self>,
        label: String,
        value: String,
        minus_id: &'static str,
        plus_id: &'static str,
        minus_patch: SettingsPatch,
        plus_patch: SettingsPatch,
    ) -> Div {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(div().text_base().child(label))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new(minus_id)
                            .label("−")
                            .compact()
                            .secondary()
                            .on_click(cx.listener(move |this, _event, _window, cx| {
                                this.apply(minus_patch.clone(), cx)
                            })),
                    )
                    .child(div().text_sm().child(value))
                    .child(
                        Button::new(plus_id)
                            .label("+")
                            .compact()
                            .secondary()
                            .on_click(cx.listener(move |this, _event, _window, cx| {
                                this.apply(plus_patch.clone(), cx)
                            })),
                    ),
            )
    }

    /// Push the loaded OS families into both selects and restore the
    /// current selection (called when the background font load lands).
    pub(super) fn sync_font_selects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        tracing::debug!(count = self.fonts.len(), "syncing font selects");
        let items: Vec<FontItem> = self
            .fonts
            .iter()
            .map(|name| FontItem { name: name.clone() })
            .collect();
        let settings = current_settings(&self.state);
        self.ui_font_select.update(cx, |s, cx| {
            s.set_items(SearchableVec::new(items.clone()), window, cx);
            s.set_selected_value(&settings.font, window, cx);
        });
        self.mono_font_select.update(cx, |s, cx| {
            s.set_items(SearchableVec::new(items), window, cx);
            s.set_selected_value(&settings.mono_font, window, cx);
        });
    }
}
