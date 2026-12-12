//! Settings → General pane: language, refresh interval, alert
//! threshold, per-surface startup toggles and autostart.

use super::*;

impl SettingsView {
    pub(super) fn general_pane(&self, cx: &mut Context<Self>) -> Div {
        let settings = current_settings(&self.state);
        let mut pane = div().flex().flex_col().gap_3();
        pane = pane
            .child(div().text_base().child(self.t("app.language")))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child({
                        let mut b = Button::new("lang-en").label("English").small().compact();
                        b = if self.lang == "en" {
                            b.primary()
                        } else {
                            b.secondary()
                        };
                        b.on_click(cx.listener(|this, _event, _window, cx| {
                            this.apply(
                                SettingsPatch {
                                    language: Some("en".to_string()),
                                    ..Default::default()
                                },
                                cx,
                            )
                        }))
                    })
                    .child({
                        let mut b = Button::new("lang-es").label("Español").small().compact();
                        b = if self.lang == "es" {
                            b.primary()
                        } else {
                            b.secondary()
                        };
                        b.on_click(cx.listener(|this, _event, _window, cx| {
                            this.apply(
                                SettingsPatch {
                                    language: Some("es".to_string()),
                                    ..Default::default()
                                },
                                cx,
                            )
                        }))
                    }),
            )
            .child(div().text_base().child(self.t("settings.refreshInterval")))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(Input::new(&self.interval).flex_1())
                    .child(
                        Button::new("apply-interval")
                            .label(self.t("settings.apply"))
                            .small()
                            .compact()
                            .primary()
                            .on_click(cx.listener(|this, _event, _window, cx| {
                                let parsed =
                                    this.interval.read(cx).value().trim().parse::<u64>().ok();
                                match parsed {
                                    Some(minutes) => this.apply(
                                        SettingsPatch {
                                            refresh_interval_minutes: Some(minutes),
                                            ..Default::default()
                                        },
                                        cx,
                                    ),
                                    None => {
                                        this.message = Some(this.t("settings.configFailed"));
                                        cx.notify();
                                    }
                                }
                            })),
                    ),
            )
            .child(div().text_base().child(self.t("settings.alertThreshold")))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(Input::new(&self.threshold).flex_1())
                    .child(
                        Button::new("apply-threshold")
                            .label(self.t("settings.apply"))
                            .small()
                            .compact()
                            .primary()
                            .on_click(cx.listener(|this, _event, _window, cx| {
                                let parsed =
                                    this.threshold.read(cx).value().trim().parse::<f64>().ok();
                                match parsed {
                                    Some(percent) => this.apply(
                                        SettingsPatch {
                                            alert_threshold_percent: Some(percent),
                                            ..Default::default()
                                        },
                                        cx,
                                    ),
                                    None => {
                                        this.message = Some(this.t("settings.configFailed"));
                                        cx.notify();
                                    }
                                }
                            })),
                    ),
            )
            .child(div().text_base().child(self.t("settings.surfaces")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(self.t("settings.widgetOnStartup")))
                    .child(
                        gpui_component::switch::Switch::new("toggle-widget-startup")
                            .checked(settings.widget_on_startup)
                            .on_click(cx.listener(move |this, checked, _w, cx| {
                                this.apply(
                                    SettingsPatch {
                                        widget_on_startup: Some(*checked),
                                        ..Default::default()
                                    },
                                    cx,
                                )
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(self.t("settings.panelOnStartup")))
                    .child(
                        gpui_component::switch::Switch::new("toggle-panel-startup")
                            .checked(settings.panel_on_startup)
                            .on_click(cx.listener(move |this, checked, _w, cx| {
                                this.apply(
                                    SettingsPatch {
                                        panel_on_startup: Some(*checked),
                                        ..Default::default()
                                    },
                                    cx,
                                )
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(self.t("settings.autostart")))
                    .child(
                        gpui_component::switch::Switch::new("toggle-autostart")
                            .checked(self.autostart_on)
                            .on_click(cx.listener(move |this, checked, _w, cx| {
                                match crate::autostart::set_enabled(*checked) {
                                    Ok(()) => {
                                        this.autostart_on = *checked;
                                        this.message = Some(this.t("settings.configSaved"));
                                        crate::tray::refresh_tray();
                                    }
                                    Err(_) => this.message = Some(this.t("settings.configFailed")),
                                }
                                cx.notify()
                            })),
                    ),
            );
        pane
    }
}
