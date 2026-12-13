//! Settings → General pane: language, refresh interval, alert
//! threshold, per-surface startup toggles and autostart.

use super::*;

impl SettingsView {
    pub(super) fn general_pane(&self, cx: &mut Context<Self>) -> Div {
        let settings = current_settings(&self.state);
        let t = self.tokens();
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
            .child({
                // Discrete cadence choices (ROADMAP §5); 0 = Manual.
                let mut row = div().flex().flex_wrap().gap_2();
                for value in service::REFRESH_INTERVAL_CHOICES {
                    let active = settings.refresh_interval_minutes == value;
                    let label = if value == 0 {
                        self.t("settings.refreshManual")
                    } else {
                        self.locales.t_repl(
                            &self.lang,
                            "settings.refreshOptionMinutes",
                            &[("count", &value.to_string())],
                        )
                    };
                    let mut b =
                        Button::new(SharedString::from(format!("refresh-interval-{value}")))
                            .label(label)
                            .small()
                            .compact();
                    b = if active { b.primary() } else { b.secondary() };
                    row = row.child(b.on_click(cx.listener(move |this, _event, _window, cx| {
                        this.apply(
                            SettingsPatch {
                                refresh_interval_minutes: Some(value),
                                ..Default::default()
                            },
                            cx,
                        )
                    })));
                }
                row
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(self.t("settings.lowPower")))
                    .child(
                        gpui_component::switch::Switch::new("toggle-low-power")
                            .checked(settings.low_power_enabled)
                            .on_click(cx.listener(move |this, checked, _w, cx| {
                                this.apply(
                                    SettingsPatch {
                                        low_power_enabled: Some(*checked),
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
                    .child(div().text_sm().child(self.t("settings.refreshAdaptive")))
                    .child(
                        gpui_component::switch::Switch::new("toggle-refresh-adaptive")
                            .checked(settings.refresh_adaptive_enabled)
                            .on_click(cx.listener(move |this, checked, _w, cx| {
                                this.apply(
                                    SettingsPatch {
                                        refresh_adaptive_enabled: Some(*checked),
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
                    .child(div().text_sm().child(self.t("settings.refreshOnOpen")))
                    .child(
                        gpui_component::switch::Switch::new("toggle-refresh-on-open")
                            .checked(settings.refresh_on_panel_open)
                            .on_click(cx.listener(move |this, checked, _w, cx| {
                                this.apply(
                                    SettingsPatch {
                                        refresh_on_panel_open: Some(*checked),
                                        ..Default::default()
                                    },
                                    cx,
                                )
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
            .child(
                div()
                    .text_base()
                    .child(self.t("settings.alertSessionThreshold")),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(Input::new(&self.session_threshold).flex_1())
                    .child(
                        Button::new("apply-session-threshold")
                            .label(self.t("settings.apply"))
                            .small()
                            .compact()
                            .primary()
                            .on_click(cx.listener(|this, _event, _window, cx| {
                                let raw =
                                    this.session_threshold.read(cx).value().trim().to_string();
                                if raw.is_empty() {
                                    this.apply(
                                        SettingsPatch {
                                            alert_session_threshold_percent: Some(None),
                                            ..Default::default()
                                        },
                                        cx,
                                    );
                                } else if let Ok(percent) = raw.parse::<f64>() {
                                    this.apply(
                                        SettingsPatch {
                                            alert_session_threshold_percent: Some(Some(percent)),
                                            ..Default::default()
                                        },
                                        cx,
                                    );
                                } else {
                                    this.message = Some(this.t("settings.configFailed"));
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .child(
                div()
                    .text_base()
                    .child(self.t("settings.alertWeeklyThreshold")),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(Input::new(&self.weekly_threshold).flex_1())
                    .child(
                        Button::new("apply-weekly-threshold")
                            .label(self.t("settings.apply"))
                            .small()
                            .compact()
                            .primary()
                            .on_click(cx.listener(|this, _event, _window, cx| {
                                let raw = this.weekly_threshold.read(cx).value().trim().to_string();
                                if raw.is_empty() {
                                    this.apply(
                                        SettingsPatch {
                                            alert_weekly_threshold_percent: Some(None),
                                            ..Default::default()
                                        },
                                        cx,
                                    );
                                } else if let Ok(percent) = raw.parse::<f64>() {
                                    this.apply(
                                        SettingsPatch {
                                            alert_weekly_threshold_percent: Some(Some(percent)),
                                            ..Default::default()
                                        },
                                        cx,
                                    );
                                } else {
                                    this.message = Some(this.t("settings.configFailed"));
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(t.text_dim))
                    .child(self.t("settings.alertThresholdHint")),
            )
            .child(div().text_base().child(self.t("settings.notifications")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(self.t("settings.alertToast")))
                    .child(
                        gpui_component::switch::Switch::new("toggle-alert-toast")
                            .checked(settings.alerts_toast_enabled)
                            .on_click(cx.listener(move |this, checked, _w, cx| {
                                this.apply(
                                    SettingsPatch {
                                        alerts_toast_enabled: Some(*checked),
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
                    .child(div().text_sm().child(self.t("settings.alertSound")))
                    .child(
                        gpui_component::switch::Switch::new("toggle-alert-sound")
                            .checked(settings.alerts_sound_enabled)
                            .on_click(cx.listener(move |this, checked, _w, cx| {
                                this.apply(
                                    SettingsPatch {
                                        alerts_sound_enabled: Some(*checked),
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
                    .child(div().text_sm().child(self.t("settings.alertOverlay")))
                    .child(
                        gpui_component::switch::Switch::new("toggle-alert-overlay")
                            .checked(settings.alerts_overlay_enabled)
                            .on_click(cx.listener(move |this, checked, _w, cx| {
                                this.apply(
                                    SettingsPatch {
                                        alerts_overlay_enabled: Some(*checked),
                                        ..Default::default()
                                    },
                                    cx,
                                )
                            })),
                    ),
            )
            .child(div().text_base().child(self.t("settings.panelDisplay")))
            .child(div().text_base().child(self.t("settings.resetFormat")))
            .child({
                let mut row = div().flex().flex_wrap().gap_2();
                for (value, key) in [
                    ("countdown", "settings.resetCountdown"),
                    ("clock", "settings.resetClock"),
                ] {
                    let active = settings.reset_format == value;
                    let mut b = Button::new(SharedString::from(format!("reset-format-{value}")))
                        .label(self.t(key))
                        .small()
                        .compact();
                    b = if active { b.primary() } else { b.secondary() };
                    row = row.child(b.on_click(cx.listener(move |this, _event, _window, cx| {
                        this.apply(
                            SettingsPatch {
                                reset_format: Some(value.to_string()),
                                ..Default::default()
                            },
                            cx,
                        )
                    })));
                }
                row
            })
            .child(div().text_base().child(self.t("settings.overviewLayout")))
            .child({
                let mut row = div().flex().flex_wrap().gap_2();
                for (value, key) in [
                    ("detailed", "settings.layoutDetailed"),
                    ("compact", "settings.layoutCompact"),
                ] {
                    let active = settings.overview_layout == value;
                    let mut b = Button::new(SharedString::from(format!("overview-layout-{value}")))
                        .label(self.t(key))
                        .small()
                        .compact();
                    b = if active { b.primary() } else { b.secondary() };
                    row = row.child(b.on_click(cx.listener(move |this, _event, _window, cx| {
                        this.apply(
                            SettingsPatch {
                                overview_layout: Some(value.to_string()),
                                ..Default::default()
                            },
                            cx,
                        )
                    })));
                }
                row
            })
            .child(div().text_base().child(self.t("settings.maxProviders")))
            .child({
                let mut row = div().flex().flex_wrap().gap_2();
                for value in 1..=6u64 {
                    let active = settings.overview_max_providers == value;
                    let mut b = Button::new(SharedString::from(format!("max-providers-{value}")))
                        .label(format!("{value}"))
                        .small()
                        .compact();
                    b = if active { b.primary() } else { b.secondary() };
                    row = row.child(b.on_click(cx.listener(move |this, _event, _window, cx| {
                        this.apply(
                            SettingsPatch {
                                overview_max_providers: Some(value),
                                ..Default::default()
                            },
                            cx,
                        )
                    })));
                }
                row
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(self.t("settings.minimalMode")))
                    .child(
                        gpui_component::switch::Switch::new("toggle-minimal-mode")
                            .checked(settings.minimal_mode)
                            .on_click(cx.listener(move |this, checked, _w, cx| {
                                this.apply(
                                    SettingsPatch {
                                        minimal_mode: Some(*checked),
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
                    .child(div().text_sm().child(self.t("settings.barsShowUsed")))
                    .child(
                        gpui_component::switch::Switch::new("toggle-bars-show-used")
                            .checked(settings.bars_show_used)
                            .on_click(cx.listener(move |this, checked, _w, cx| {
                                this.apply(
                                    SettingsPatch {
                                        bars_show_used: Some(*checked),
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
                    .child(
                        div()
                            .text_sm()
                            .child(self.t("settings.showThresholdMarkers")),
                    )
                    .child(
                        gpui_component::switch::Switch::new("toggle-threshold-markers")
                            .checked(settings.show_threshold_markers)
                            .on_click(cx.listener(move |this, checked, _w, cx| {
                                this.apply(
                                    SettingsPatch {
                                        show_threshold_markers: Some(*checked),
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
                    .child(div().text_sm().child(self.t("settings.showBalances")))
                    .child(
                        gpui_component::switch::Switch::new("toggle-show-balances")
                            .checked(settings.show_balances)
                            .on_click(cx.listener(move |this, checked, _w, cx| {
                                this.apply(
                                    SettingsPatch {
                                        show_balances: Some(*checked),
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
                    .child(div().text_sm().child(self.t("settings.showSpend")))
                    .child(
                        gpui_component::switch::Switch::new("toggle-show-spend")
                            .checked(settings.show_spend)
                            .on_click(cx.listener(move |this, checked, _w, cx| {
                                this.apply(
                                    SettingsPatch {
                                        show_spend: Some(*checked),
                                        ..Default::default()
                                    },
                                    cx,
                                )
                            })),
                    ),
            )
            .child(div().text_base().child(self.t("settings.shortcuts")))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(t.text_dim))
                    .child(self.t("settings.shortcutsHint")),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(self.t("settings.hotkeyPanel")))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("capture-hotkey-panel")
                                    .label(if self.capturing_hotkey == Some(HotkeySlot::Panel) {
                                        self.t("settings.hotkeyCapturing")
                                    } else {
                                        settings.hotkey_panel_combo.clone()
                                    })
                                    .small()
                                    .compact()
                                    .secondary()
                                    .on_click(cx.listener(|this, _event, _window, cx| {
                                        this.capturing_hotkey = Some(HotkeySlot::Panel);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                gpui_component::switch::Switch::new("toggle-hotkey-panel")
                                    .checked(settings.hotkey_panel_enabled)
                                    .on_click(cx.listener(move |this, checked, _w, cx| {
                                        this.apply(
                                            SettingsPatch {
                                                hotkey_panel_enabled: Some(*checked),
                                                ..Default::default()
                                            },
                                            cx,
                                        )
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(self.t("settings.hotkeyCycle")))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("capture-hotkey-cycle")
                                    .label(if self.capturing_hotkey == Some(HotkeySlot::Cycle) {
                                        self.t("settings.hotkeyCapturing")
                                    } else {
                                        settings.hotkey_cycle_combo.clone()
                                    })
                                    .small()
                                    .compact()
                                    .secondary()
                                    .on_click(cx.listener(|this, _event, _window, cx| {
                                        this.capturing_hotkey = Some(HotkeySlot::Cycle);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                gpui_component::switch::Switch::new("toggle-hotkey-cycle")
                                    .checked(settings.hotkey_cycle_enabled)
                                    .on_click(cx.listener(move |this, checked, _w, cx| {
                                        this.apply(
                                            SettingsPatch {
                                                hotkey_cycle_enabled: Some(*checked),
                                                ..Default::default()
                                            },
                                            cx,
                                        )
                                    })),
                            ),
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
