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
                    .child(btn(
                        cx,
                        "lang-en".to_string(),
                        "English".to_string(),
                        self.lang == "en",
                        |this, cx| {
                            this.apply(
                                SettingsPatch {
                                    language: Some("en".to_string()),
                                    ..Default::default()
                                },
                                cx,
                            )
                        },
                    ))
                    .child(btn(
                        cx,
                        "lang-es".to_string(),
                        "Español".to_string(),
                        self.lang == "es",
                        |this, cx| {
                            this.apply(
                                SettingsPatch {
                                    language: Some("es".to_string()),
                                    ..Default::default()
                                },
                                cx,
                            )
                        },
                    )),
            )
            .child(div().text_base().child(self.t("settings.refreshInterval")))
            .child(div().flex().gap_2().child(self.interval.clone()).child(btn(
                cx,
                "apply-interval".to_string(),
                self.t("settings.apply"),
                true,
                |this, cx| {
                    let parsed = this.interval.read(cx).text.trim().parse::<u64>().ok();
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
                },
            )))
            .child(div().text_base().child(self.t("settings.alertThreshold")))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(self.threshold.clone())
                    .child(btn(
                        cx,
                        "apply-threshold".to_string(),
                        self.t("settings.apply"),
                        true,
                        |this, cx| {
                            let parsed = this.threshold.read(cx).text.trim().parse::<f64>().ok();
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
                        },
                    )),
            )
            .child(div().text_base().child(self.t("settings.surfaces")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(self.t("settings.widgetOnStartup")))
                    .child(btn(
                        cx,
                        "toggle-widget-startup".to_string(),
                        self.t(if settings.widget_on_startup {
                            "settings.autostartOn"
                        } else {
                            "settings.autostartOff"
                        }),
                        settings.widget_on_startup,
                        move |this, cx| {
                            let current = current_settings(&this.state).widget_on_startup;
                            this.apply(
                                SettingsPatch {
                                    widget_on_startup: Some(!current),
                                    ..Default::default()
                                },
                                cx,
                            )
                        },
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(self.t("settings.panelOnStartup")))
                    .child(btn(
                        cx,
                        "toggle-panel-startup".to_string(),
                        self.t(if settings.panel_on_startup {
                            "settings.autostartOn"
                        } else {
                            "settings.autostartOff"
                        }),
                        settings.panel_on_startup,
                        move |this, cx| {
                            let current = current_settings(&this.state).panel_on_startup;
                            this.apply(
                                SettingsPatch {
                                    panel_on_startup: Some(!current),
                                    ..Default::default()
                                },
                                cx,
                            )
                        },
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(self.t("settings.autostart")))
                    .child(btn(
                        cx,
                        "toggle-autostart".to_string(),
                        self.t(if self.autostart_on {
                            "settings.autostartOn"
                        } else {
                            "settings.autostartOff"
                        }),
                        self.autostart_on,
                        move |this, cx| {
                            match crate::autostart::set_enabled(!this.autostart_on) {
                                Ok(()) => {
                                    this.autostart_on = !this.autostart_on;
                                    this.message = Some(this.t("settings.configSaved"));
                                    crate::tray::refresh_tray();
                                }
                                Err(_) => this.message = Some(this.t("settings.configFailed")),
                            }
                            cx.notify()
                        },
                    )),
            );
        pane
    }
}
