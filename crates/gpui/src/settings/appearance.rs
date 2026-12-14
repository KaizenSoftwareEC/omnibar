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
        let info = crate::themes::theme(id);
        let t = info.tokens;
        let edge = self.tokens().surface_edge;
        let sky: Vec<u32> = if info.sky.len() >= 2 {
            info.sky.clone()
        } else {
            vec![t.bg, t.surface]
        };
        let sky_top = sky[0];
        let sky_mid = sky[sky.len() / 2];
        let sky_bot = sky[sky.len() - 1];
        let alpha = |c: u32, a: f32| {
            let mut x = rgb(c);
            x.a = a;
            x
        };
        let mut dots = div().flex().gap_1();
        for c in [t.critical, t.warn, t.ok, t.accent_2, t.accent, t.text] {
            dots = dots.child(div().w(px(5.0)).h(px(5.0)).rounded_full().bg(rgb(c)));
        }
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
            .rounded_lg()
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
                    .relative()
                    .h(px(86.0))
                    .rounded_md()
                    .overflow_hidden()
                    .border_1()
                    .border_color(rgb(t.surface_edge))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .flex_col()
                            .child(div().flex_1().bg(rgb(sky_top)))
                            .child(div().flex_1().bg(rgb(sky_mid)))
                            .child(div().flex_1().bg(rgb(sky_bot))),
                    )
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .p_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .h(px(6.0))
                                            .w(px(44.0))
                                            .rounded_full()
                                            .bg(alpha(t.accent, 0.85)),
                                    )
                                    .child(
                                        div()
                                            .w(px(10.0))
                                            .h(px(10.0))
                                            .rounded_full()
                                            .bg(rgb(t.accent)),
                                    ),
                            )
                            .child(
                                div()
                                    .h(px(6.0))
                                    .w(px(72.0))
                                    .rounded_full()
                                    .bg(alpha(t.text, 0.55)),
                            )
                            .child(
                                div()
                                    .h(px(6.0))
                                    .w(px(48.0))
                                    .rounded_full()
                                    .bg(alpha(t.text_dim, 0.6)),
                            )
                            .child(
                                div()
                                    .h(px(6.0))
                                    .w(px(60.0))
                                    .rounded_full()
                                    .bg(alpha(t.accent_2, 0.7)),
                            )
                            .child(div().flex_1())
                            .child(dots),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(if active {
                                t.text
                            } else {
                                self.tokens().text_dim
                            }))
                            .child(label),
                    )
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
    }

    /// Small-caps section heading shared by Fonts/Themes (Gentle Shell
    /// section-label style) over the current theme tokens.
    pub(super) fn section_label(&self, text: String) -> Div {
        let t = self.tokens();
        div()
            .text_xs()
            .text_color(rgb(t.text_dim))
            .child(text.to_uppercase())
    }

    /// Label left, control right-aligned at a fixed width (shared by
    /// the Fonts/Themes sub-controls below and the General pane).
    pub(super) fn setting_row<E: IntoElement>(&self, label: String, control: E) -> Div {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(div().text_base().child(label))
            .child(control)
    }

    /// One Reading Desk tile: framed live preview well plus a caption
    /// row (slot label, resolved family, current size).
    fn desk_tile(&self, label: String, family: String, size: String, content: Div) -> Div {
        let t = self.tokens();
        div()
            .flex_1()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .bg(rgb(t.surface))
            .border_1()
            .border_color(rgb(t.surface_edge))
            .rounded_lg()
            .child(
                div()
                    .h(px(118.0))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_2()
                    .bg(rgb(t.bar_track))
                    .border_1()
                    .border_color(rgb(t.surface_edge))
                    .rounded_md()
                    .overflow_hidden()
                    .child(content),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_sm().child(label))
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .text_color(rgb(t.text_dim))
                            .child(family),
                    )
                    .child(div().text_xs().text_color(rgb(t.text_dim)).child(size)),
            )
    }

    fn mono_span(&self, text: &str, color: u32, family: SharedString) -> Div {
        div()
            .font_family(family)
            .text_xs()
            .text_color(rgb(color))
            .child(text.to_string())
    }

    /// Interface size as a percentage alias of `font_size`
    /// (16px = 100%, 80-150% in +/-10% steps): writes the same field
    /// the rem scales from, so no new persisted setting is needed.
    fn interface_size_row(&self, cx: &mut Context<Self>, settings: &AppSettings) -> Div {
        let t = self.tokens();
        let pct = ((settings.font_size / 16.0) * 100.0).round() as i32;
        let mono = SharedString::from(crate::themes::resolve_font_family(
            &settings.mono_font,
            true,
        ));
        let reset = if pct != 100 {
            Button::new("interface-size-reset")
                .label(self.t("settings.interfaceSizeReset"))
                .compact()
                .secondary()
                .on_click(cx.listener(|this, _e, _w, cx| {
                    this.apply(
                        SettingsPatch {
                            font_size: Some(16.0),
                            ..Default::default()
                        },
                        cx,
                    )
                }))
                .into_any_element()
        } else {
            div().into_any_element()
        };
        div()
            .flex()
            .items_start()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_base().child(self.t("settings.interfaceSize")))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(t.text_dim))
                            .child(self.t("settings.interfaceSizeHint")),
                    ),
            )
            .child(
                div().flex().items_center().gap_2().child(reset).child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .p_1()
                        .bg(rgb(t.bar_track))
                        .border_1()
                        .border_color(rgb(t.surface_edge))
                        .rounded_md()
                        .child(
                            Button::new("interface-size-minus")
                                .label("−")
                                .compact()
                                .secondary()
                                .on_click(cx.listener(move |this, _e, _w, cx| {
                                    let p = (pct - 10).clamp(80, 150);
                                    this.apply(
                                        SettingsPatch {
                                            font_size: Some(p as f32 * 16.0 / 100.0),
                                            ..Default::default()
                                        },
                                        cx,
                                    )
                                })),
                        )
                        .child(
                            div()
                                .w(px(48.0))
                                .text_center()
                                .font_family(mono)
                                .child(format!("{pct}%")),
                        )
                        .child(
                            Button::new("interface-size-plus")
                                .label("+")
                                .compact()
                                .secondary()
                                .on_click(cx.listener(move |this, _e, _w, cx| {
                                    let p = (pct + 10).clamp(80, 150);
                                    this.apply(
                                        SettingsPatch {
                                            font_size: Some(p as f32 * 16.0 / 100.0),
                                            ..Default::default()
                                        },
                                        cx,
                                    )
                                })),
                        ),
                ),
            )
    }

    /// Reading Desk: three live preview tiles for what this app
    /// actually shows — Interface type, the quota Panel overview and
    /// the floating Widget bar — painted from the applied settings
    /// and theme tokens.
    fn reading_desk(&self, settings: &AppSettings) -> Div {
        let t = self.tokens();
        let ui_family =
            SharedString::from(crate::themes::resolve_font_family(&settings.font, false));
        let mono_family = SharedString::from(crate::themes::resolve_font_family(
            &settings.mono_font,
            true,
        ));
        let pct = ((settings.font_size / 16.0) * 100.0).round() as i32;
        let mut chip_bg = rgb(t.accent);
        chip_bg.a = 0.18;
        let ui_tile = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .font_family(ui_family.clone())
                    .text_lg()
                    .text_color(rgb(t.accent_2))
                    .child("Aa Éé Ññ"),
            )
            .child(
                div()
                    .font_family(ui_family.clone())
                    .text_sm()
                    .text_color(rgb(t.text))
                    .child(self.t("settings.sampleUiLine1")),
            )
            .child(
                div()
                    .font_family(ui_family.clone())
                    .text_xs()
                    .text_color(rgb(t.text_dim))
                    .child(self.t("settings.sampleUiLine2")),
            )
            .child(
                div().p_1().rounded_sm().bg(chip_bg).child(
                    div()
                        .font_family(ui_family.clone())
                        .text_xs()
                        .text_color(rgb(t.accent))
                        .child(self.t("settings.sampleUiChip")),
                ),
            );
        let panel_tile = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .font_family(ui_family.clone())
                            .text_xs()
                            .text_color(rgb(t.text))
                            .child("Claude"),
                    )
                    .child(self.mono_span("62%", t.accent, mono_family.clone())),
            )
            .child(
                div()
                    .w_full()
                    .h(px(6.0))
                    .rounded_full()
                    .bg(rgb(t.bar_track))
                    .child(
                        div()
                            .w(px(82.0))
                            .h(px(6.0))
                            .rounded_full()
                            .bg(rgb(t.accent)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .font_family(ui_family.clone())
                            .text_xs()
                            .text_color(rgb(t.text))
                            .child("Codex"),
                    )
                    .child(self.mono_span("38%", t.warn, mono_family.clone())),
            )
            .child(
                div()
                    .w_full()
                    .h(px(6.0))
                    .rounded_full()
                    .bg(rgb(t.bar_track))
                    .child(div().w(px(50.0)).h(px(6.0)).rounded_full().bg(rgb(t.warn))),
            )
            .child(
                div()
                    .font_family(ui_family.clone())
                    .text_xs()
                    .text_color(rgb(t.text_dim))
                    .child(self.t("settings.samplePanelHint")),
            );
        let mut widget_segments = div().flex().items_center().gap_2();
        for (c, w) in [(t.accent, 46.0), (t.warn, 30.0), (t.ok, 58.0)] {
            widget_segments = widget_segments.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(rgb(c)))
                    .child(div().w(px(w)).h(px(6.0)).rounded_full().bg(rgb(c))),
            );
        }
        let widget_tile = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .p_2()
                    .bg(rgb(t.surface))
                    .border_1()
                    .border_color(rgb(t.surface_edge))
                    .rounded_full()
                    .child(div().w(px(8.0)).h(px(8.0)).rounded_full().bg(rgb(t.accent)))
                    .child(widget_segments),
            )
            .child(
                div()
                    .font_family(ui_family.clone())
                    .text_xs()
                    .text_color(rgb(t.text))
                    .child(self.t("settings.sampleWidgetLine")),
            )
            .child(
                div()
                    .font_family(ui_family.clone())
                    .text_xs()
                    .text_color(rgb(t.text_dim))
                    .child("Kimi · 84%"),
            )
            .child(
                div()
                    .font_family(ui_family.clone())
                    .text_xs()
                    .text_color(rgb(t.text_dim))
                    .child("Antigravity · 71%"),
            );
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(self.section_label(self.t("settings.readingDesk")))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(t.accent))
                            .child(self.t("settings.livePreview")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(self.desk_tile(
                        self.t("settings.deskInterface"),
                        crate::themes::resolve_font_family(&settings.font, false),
                        format!("{pct}%"),
                        ui_tile,
                    ))
                    .child(self.desk_tile(
                        self.t("settings.deskCode"),
                        crate::themes::resolve_font_family(&settings.font, false),
                        format!("{:.0} px", settings.font_size),
                        panel_tile,
                    ))
                    .child(self.desk_tile(
                        self.t("settings.deskTerminal"),
                        crate::themes::resolve_font_family(&settings.font, false),
                        format!("{:.0} px", settings.font_size),
                        widget_tile,
                    )),
            )
    }

    pub(super) fn appearance_pane(&self, cx: &mut Context<Self>, fonts_tab: bool) -> Div {
        let settings = current_settings(&self.state);
        let mut pane = div().flex().flex_col().gap_3();
        if fonts_tab {
            pane = pane
                .child(self.interface_size_row(cx, &settings))
                .child(self.reading_desk(&settings))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(div().text_base().child(self.t("settings.font")))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_lg()
                                        .font_family(SharedString::from(
                                            crate::themes::resolve_font_family(
                                                &settings.font,
                                                false,
                                            ),
                                        ))
                                        .child("Aa"),
                                )
                                .child(
                                    Select::new(&self.ui_font_select)
                                        .w(px(210.0))
                                        .bg(rgb(self.tokens().bar_track))
                                        .placeholder(
                                            if settings.font.is_empty() || settings.font == "system"
                                            {
                                                self.t("settings.defaultFont")
                                            } else {
                                                settings.font.clone()
                                            },
                                        )
                                        .search_placeholder(self.t("settings.fontSearch")),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(div().text_base().child(self.t("settings.monoFont")))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_lg()
                                        .font_family(SharedString::from(
                                            crate::themes::resolve_font_family(
                                                &settings.mono_font,
                                                true,
                                            ),
                                        ))
                                        .child("123"),
                                )
                                .child(
                                    Select::new(&self.mono_font_select)
                                        .w(px(210.0))
                                        .bg(rgb(self.tokens().bar_track))
                                        .placeholder(
                                            if settings.mono_font.is_empty()
                                                || settings.mono_font == "system"
                                            {
                                                self.t("settings.defaultFont")
                                            } else {
                                                settings.mono_font.clone()
                                            },
                                        )
                                        .search_placeholder(self.t("settings.fontSearch")),
                                ),
                        ),
                )
                .child(
                    self.setting_row(
                        self.t("settings.fontWeight"),
                        div().w(px(210.0)).child(
                            Select::new(&self.weight_select)
                                .w_full()
                                .bg(rgb(self.tokens().bar_track)),
                        ),
                    ),
                )
                .child(
                    self.setting_row(
                        self.t("settings.fontStyle"),
                        div().w(px(210.0)).child(
                            Select::new(&self.style_select)
                                .w_full()
                                .bg(rgb(self.tokens().bar_track)),
                        ),
                    ),
                )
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
            pane = pane.child(self.section_label(self.t("settings.themeCatCore")));
            let mut grid = div().flex().flex_wrap().gap_2();
            for (id, label) in CORE_LABELS {
                grid =
                    grid.child(self.preview_card(cx, id, label.to_string(), settings.theme == id));
            }
            pane = pane.child(grid);

            for (heading_key, ids) in [
                ("settings.themeCatAnimated", ANIMATED_THEMES),
                ("settings.themeCatPopular", POPULAR_THEMES),
            ] {
                pane = pane.child(self.section_label(self.t(heading_key)));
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
        let mono = SharedString::from(crate::themes::resolve_font_family(
            &current_settings(&self.state).mono_font,
            true,
        ));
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
                    .child(div().text_sm().font_family(mono).child(value))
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
