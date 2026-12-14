//! Settings → General sub-pages (split by sidebar subcategory):
//! startup & language, refresh, alerts, keys and data. The panel
//! display group lives in general_panel_pane under Apariencia.

use super::*;

impl SettingsView {
    pub(super) fn general_startup_pane(&self, cx: &mut Context<Self>) -> Div {
        let settings = current_settings(&self.state);
        let mut pane = div().flex().flex_col().gap_3();
        pane = pane
            .child(
                self.setting_row(
                    self.t("app.language"),
                    div()
                        .flex()
                        .gap_2()
                        .child({
                            let mut b = Button::new("lang-en").label("English").compact();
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
                            let mut b = Button::new("lang-es").label("Español").compact();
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
                ),
            )
            .child(self.section_label(self.t("settings.surfaces")))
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
    pub(super) fn general_refresh_pane(&self, cx: &mut Context<Self>) -> Div {
        let settings = current_settings(&self.state);
        let mut pane = div().flex().flex_col().gap_3();
        pane = pane
            .child(self.setting_row(self.t("settings.refreshInterval"), {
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
            }))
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
            );
        pane
    }
    pub(super) fn general_alerts_pane(&self, cx: &mut Context<Self>) -> Div {
        let settings = current_settings(&self.state);
        let t = self.tokens();
        let mut pane = div().flex().flex_col().gap_3();
        pane = pane
            .child(
                self.setting_row(
                    self.t("settings.alertThreshold"),
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Input::new(&self.threshold)
                                .w(px(140.0))
                                .bg(rgb(self.tokens().bar_track)),
                        )
                        .child(
                            Button::new("apply-threshold")
                                .label(self.t("settings.apply"))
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
                ),
            )
            .child(
                self.setting_row(
                    self.t("settings.alertSessionThreshold"),
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Input::new(&self.session_threshold)
                                .w(px(140.0))
                                .bg(rgb(self.tokens().bar_track)),
                        )
                        .child(
                            Button::new("apply-session-threshold")
                                .label(self.t("settings.apply"))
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
                                                alert_session_threshold_percent: Some(Some(
                                                    percent,
                                                )),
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
                ),
            )
            .child(
                self.setting_row(
                    self.t("settings.alertWeeklyThreshold"),
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Input::new(&self.weekly_threshold)
                                .w(px(140.0))
                                .bg(rgb(self.tokens().bar_track)),
                        )
                        .child(
                            Button::new("apply-weekly-threshold")
                                .label(self.t("settings.apply"))
                                .compact()
                                .primary()
                                .on_click(cx.listener(|this, _event, _window, cx| {
                                    let raw =
                                        this.weekly_threshold.read(cx).value().trim().to_string();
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
                ),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(t.text_dim))
                    .child(self.t("settings.alertThresholdHint")),
            )
            .child(self.section_label(self.t("settings.notifications")))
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
            );
        let mut sound_row = div().flex().flex_wrap().gap_2();
        let mut sound_options: Vec<(String, Option<String>)> =
            vec![(self.t("settings.soundDefault"), None)];
        for (name, _) in crate::notify::BUILTIN_SOUNDS {
            let label_key = match *name {
                "chime" => "settings.soundChime",
                "ding" => "settings.soundDing",
                "alert" => "settings.soundAlert",
                "pop" => "settings.soundPop",
                _ => "settings.soundChord",
            };
            sound_options.push((self.t(label_key), Some(name.to_string())));
        }
        for file in crate::notify::custom_sound_files() {
            sound_options.push((file.clone(), Some(format!("custom:{file}"))));
        }
        for (label, value) in sound_options {
            let selected = settings.alert_sound_name == value;
            let mut b = Button::new(SharedString::from(format!(
                "sound-{}",
                value.clone().unwrap_or_else(|| "default".to_string())
            )))
            .label(label)
            .compact();
            b = if selected { b.primary() } else { b.secondary() };
            sound_row =
                sound_row.child(b.on_click(cx.listener(move |this, _event, _window, cx| {
                    crate::notify::play_alert_sound_named(value.as_deref());
                    this.apply(
                        SettingsPatch {
                            alert_sound_name: Some(value.clone()),
                            ..Default::default()
                        },
                        cx,
                    );
                })));
        }
        pane = pane
            .child(self.setting_row(
                self.t("settings.alertSoundChoice"),
                div().flex_1().child(sound_row),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        Button::new("open-sounds-folder")
                            .label(self.t("settings.openSoundsFolder"))
                            .compact()
                            .secondary()
                            .on_click(cx.listener(|_this, _event, _window, _cx| {
                                let _ = open_sounds_dir();
                            })),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(t.text_dim))
                            .child(self.t("settings.soundCustomHint")),
                    ),
            );
        pane
    }

    fn update_last_checked_label(&self, last_checked_at: i64, now_unix: i64) -> String {
        if last_checked_at <= 0 {
            return self.t("settings.updateNever");
        }
        let diff = (now_unix - last_checked_at).max(0);
        if diff < 60 {
            self.t("settings.updateLastCheckedJustNow")
        } else if diff < 3600 {
            self.locales.t_repl(
                &self.lang,
                "settings.updateLastCheckedMinutes",
                &[("count", &(diff / 60).to_string())],
            )
        } else if diff < 86_400 {
            self.locales.t_repl(
                &self.lang,
                "settings.updateLastCheckedHours",
                &[("count", &(diff / 3600).to_string())],
            )
        } else {
            self.locales.t_repl(
                &self.lang,
                "settings.updateLastCheckedDays",
                &[("count", &(diff / 86_400).to_string())],
            )
        }
    }

    fn start_update_check(&mut self, cx: &mut Context<Self>) {
        if self
            .shell
            .update_checking
            .lock()
            .map(|g| *g)
            .unwrap_or(false)
        {
            return;
        }
        let shell = self.shell.clone();
        cx.spawn(async move |this, cx| {
            let result = crate::shell::check_for_update(cx, &shell, true).await;
            let _ = this.update(cx, |view, cx| {
                view.message = Some(match &result {
                    Ok(Some(info)) => view.locales.t_repl(
                        &view.lang,
                        "settings.updateAvailable",
                        &[("version", &info.version)],
                    ),
                    Ok(None) => view.t("settings.updateUpToDate"),
                    Err(_) => view.t("settings.updateCheckFailed"),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn start_update_install(&mut self, cx: &mut Context<Self>) {
        if self
            .shell
            .update_downloading
            .lock()
            .map(|g| *g)
            .unwrap_or(false)
        {
            return;
        }
        let shell = self.shell.clone();
        cx.spawn(async move |this, cx| {
            let result = crate::shell::download_and_install_update(cx, &shell).await;
            let _ = this.update(cx, |view, cx| {
                view.message = Some(match &result {
                    Ok(()) => view.t("settings.updateInstallStarted"),
                    Err(e)
                        if e == "download verification failed" || e == "download size mismatch" =>
                    {
                        view.t("settings.updateVerifyFailed")
                    }
                    Err(_) => view.t("settings.updateDownloadFailed"),
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// Accent banner shown on every Settings page (except Updates itself)
    /// while a newer version is known and not dismissed.
    pub(super) fn update_banner(&self, cx: &mut Context<Self>) -> Option<Div> {
        let settings = current_settings(&self.state);
        let info = self.shell.app_update.lock().ok().and_then(|g| g.clone())?;
        if settings.update_dismissed_version.as_deref() == Some(info.version.as_str()) {
            return None;
        }
        let t = self.tokens();
        let version = info.version.clone();
        let downloading = self
            .shell
            .update_downloading
            .lock()
            .map(|g| *g)
            .unwrap_or(false);
        Some(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(t.accent))
                        .child(self.locales.t_repl(
                            &self.lang,
                            "settings.updateBanner",
                            &[("version", &info.version)],
                        )),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            Button::new("update-banner-install")
                                .label(self.t(if downloading {
                                    "settings.updateDownloading"
                                } else {
                                    "settings.updateDownloadInstall"
                                }))
                                .compact()
                                .primary()
                                .on_click(cx.listener(|this, _event, _window, cx| {
                                    this.start_update_install(cx)
                                })),
                        )
                        .child(
                            Button::new("update-banner-dismiss")
                                .label(self.t("settings.updateDismiss"))
                                .compact()
                                .secondary()
                                .on_click(cx.listener(move |this, _event, _window, cx| {
                                    this.apply(
                                        SettingsPatch {
                                            update_dismissed_version: Some(Some(version.clone())),
                                            ..Default::default()
                                        },
                                        cx,
                                    )
                                })),
                        ),
                ),
        )
    }

    pub(super) fn general_updates_pane(&self, cx: &mut Context<Self>) -> Div {
        let settings = current_settings(&self.state);
        let mono = SharedString::from(crate::themes::resolve_font_family(
            &settings.mono_font,
            true,
        ));
        let t = self.tokens();
        let info = self.shell.app_update.lock().ok().and_then(|g| g.clone());
        let checking = self
            .shell
            .update_checking
            .lock()
            .map(|g| *g)
            .unwrap_or(false);
        let downloading = self
            .shell
            .update_downloading
            .lock()
            .map(|g| *g)
            .unwrap_or(false);
        let failed = self
            .shell
            .update_check_failed
            .lock()
            .map(|g| *g)
            .unwrap_or(false);
        let (status_key, status_accent) = if checking {
            ("settings.updateChecking", false)
        } else if info.is_some() {
            ("settings.updateAvailable", true)
        } else if failed {
            ("settings.updateCheckFailed", false)
        } else if settings.update_last_checked_at > 0 {
            ("settings.updateUpToDate", false)
        } else {
            ("settings.updateNoneChecked", false)
        };
        let status_text = if let Some(info) = &info {
            if checking {
                self.t(status_key)
            } else {
                self.locales
                    .t_repl(&self.lang, status_key, &[("version", &info.version)])
            }
        } else {
            self.t(status_key)
        };
        let latest_known = self
            .shell
            .update_latest_known_version
            .lock()
            .ok()
            .and_then(|g| g.clone());
        let mut buttons = div().flex().flex_wrap().gap_2().child(
            Button::new("update-check-now")
                .label(self.t(if checking {
                    "settings.updateChecking"
                } else {
                    "settings.updateCheckNow"
                }))
                .compact()
                .primary()
                .on_click(cx.listener(|this, _event, _window, cx| this.start_update_check(cx))),
        );
        if info.is_some() {
            buttons = buttons.child(
                Button::new("update-download-install")
                    .label(self.t(if downloading {
                        "settings.updateDownloading"
                    } else {
                        "settings.updateDownloadInstall"
                    }))
                    .compact()
                    .primary()
                    .on_click(
                        cx.listener(|this, _event, _window, cx| this.start_update_install(cx)),
                    ),
            );
        }
        let mut pane = div().flex().flex_col().gap_3();
        pane = pane
            .child(self.section_label(self.t("settings.updatesSection")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .child(self.t("settings.updateCurrentVersion")),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_family(mono.clone())
                            .child(env!("CARGO_PKG_VERSION")),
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
                            .child(self.t("settings.updateLatestVersion")),
                    )
                    .child(div().text_sm().font_family(mono).child(match &info {
                        Some(info) => info.version.clone(),
                        None => match &latest_known {
                            Some(v) => v.clone(),
                            None => {
                                if settings.update_last_checked_at > 0 {
                                    env!("CARGO_PKG_VERSION").to_string()
                                } else {
                                    self.t("settings.updateNoneChecked")
                                }
                            }
                        },
                    })),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(if status_accent { t.accent } else { t.text_dim }))
                    .child(status_text),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(self.t("settings.updateLastChecked")))
                    .child(div().text_sm().child(self.update_last_checked_label(
                        settings.update_last_checked_at,
                        service::now_unix(),
                    ))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(self.t("settings.updateAutoCheck")))
                    .child(
                        gpui_component::switch::Switch::new("toggle-update-checks")
                            .checked(settings.update_checks_enabled)
                            .on_click(cx.listener(move |this, checked, _w, cx| {
                                this.apply(
                                    SettingsPatch {
                                        update_checks_enabled: Some(*checked),
                                        ..Default::default()
                                    },
                                    cx,
                                )
                            })),
                    ),
            )
            .child(buttons);
        pane
    }

    pub(super) fn general_panel_pane(&self, cx: &mut Context<Self>) -> Div {
        let settings = current_settings(&self.state);
        let mut pane = div().flex().flex_col().gap_3();
        pane = pane
            .child(self.section_label(self.t("settings.panelDisplay")))
            .child(self.setting_row(self.t("settings.resetFormat"), {
                let mut row = div().flex().flex_wrap().gap_2();
                for (value, key) in [
                    ("countdown", "settings.resetCountdown"),
                    ("clock", "settings.resetClock"),
                ] {
                    let active = settings.reset_format == value;
                    let mut b = Button::new(SharedString::from(format!("reset-format-{value}")))
                        .label(self.t(key))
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
            }))
            .child(self.setting_row(self.t("settings.overviewLayout"), {
                let mut row = div().flex().flex_wrap().gap_2();
                for (value, key) in [
                    ("detailed", "settings.layoutDetailed"),
                    ("compact", "settings.layoutCompact"),
                ] {
                    let active = settings.overview_layout == value;
                    let mut b = Button::new(SharedString::from(format!("overview-layout-{value}")))
                        .label(self.t(key))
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
            }))
            .child(self.setting_row(self.t("settings.multiAccountLayout"), {
                let mut row = div().flex().flex_wrap().gap_2();
                for (value, key) in [
                    ("segmented", "settings.layoutSegmented"),
                    ("stacked", "settings.layoutStacked"),
                ] {
                    let active = settings.multi_account_layout == value;
                    let mut b =
                        Button::new(SharedString::from(format!("multi-account-layout-{value}")))
                            .label(self.t(key))
                            .compact();
                    b = if active { b.primary() } else { b.secondary() };
                    row = row.child(b.on_click(cx.listener(move |this, _event, _window, cx| {
                        this.apply(
                            SettingsPatch {
                                multi_account_layout: Some(value.to_string()),
                                ..Default::default()
                            },
                            cx,
                        )
                    })));
                }
                row
            }))
            .child(self.setting_row(self.t("settings.maxProviders"), {
                let mut row = div().flex().flex_wrap().gap_2();
                for value in 1..=6u64 {
                    let active = settings.overview_max_providers == value;
                    let mut b = Button::new(SharedString::from(format!("max-providers-{value}")))
                        .label(format!("{value}"))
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
            }))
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
            );
        pane
    }
    pub(super) fn general_keys_pane(&self, cx: &mut Context<Self>) -> Div {
        let settings = current_settings(&self.state);
        let t = self.tokens();
        let mut pane = div().flex().flex_col().gap_3();
        pane = pane
            .child(self.section_label(self.t("settings.shortcuts")))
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
            );
        pane
    }
    pub(super) fn general_widget_style_pane(&self, cx: &mut Context<Self>) -> Div {
        let settings = current_settings(&self.state);
        let mut pane = div().flex().flex_col().gap_3();
        pane = pane
            .child(self.section_label(self.t("settings.widgetLayout")))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(self.widget_layout_card(
                        cx,
                        "classic",
                        "settings.widgetLayoutClassic",
                        settings.widget_layout == "classic",
                    ))
                    .child(self.widget_layout_card(
                        cx,
                        "rings",
                        "settings.widgetLayoutRings",
                        settings.widget_layout == "rings",
                    ))
                    .child(self.widget_layout_card(
                        cx,
                        "minimal",
                        "settings.widgetLayoutMinimal",
                        settings.widget_layout == "minimal",
                    ))
                    .child(self.widget_layout_card(
                        cx,
                        "donut",
                        "settings.widgetLayoutDonut",
                        settings.widget_layout == "donut",
                    )),
            )
            .child(self.percent_slider_row(cx, "settings.widgetBgOpacity", &self.widget_bg_slider))
            .child(self.percent_slider_row(
                cx,
                "settings.widgetBorderOpacity",
                &self.widget_border_slider,
            ))
            .child(self.percent_slider_row(
                cx,
                "settings.widgetIconsOpacity",
                &self.widget_icons_slider,
            ))
            .child(self.percent_slider_row(
                cx,
                "settings.widgetBarsOpacity",
                &self.widget_bars_slider,
            ));
        pane
    }

    /// Label + slider + live percentage readout for a 0-100 setting.
    fn percent_slider_row(
        &self,
        cx: &mut Context<Self>,
        label_key: &str,
        state: &gpui::Entity<SliderState>,
    ) -> Div {
        let value = state.read(cx).value().end().round() as i32;
        let mono = SharedString::from(crate::themes::resolve_font_family(
            &current_settings(&self.state).mono_font,
            true,
        ));
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(div().flex_1().text_sm().child(self.t(label_key)))
            .child(div().w(px(180.0)).child(Slider::new(state)))
            .child(
                div()
                    .w(px(44.0))
                    .text_sm()
                    .font_family(mono)
                    .child(format!("{value}%")),
            )
    }

    /// One segment of the widget layer selector (Normal / Always on
    /// top / Desktop only): primary when it matches the effective
    /// layer, secondary otherwise. Selecting a segment writes both
    /// persisted flags so exactly one layer is in effect.
    fn widget_layer_button(
        &self,
        cx: &mut Context<Self>,
        id: &'static str,
        label_key: &str,
        active: bool,
        always_on_top: bool,
        desktop_only: bool,
    ) -> Button {
        let mut button = Button::new(id).label(self.t(label_key)).compact();
        button = if active {
            button.primary()
        } else {
            button.secondary()
        };
        button.on_click(cx.listener(move |this, _event, _window, cx| {
            this.apply(
                SettingsPatch {
                    widget_always_on_top: Some(always_on_top),
                    widget_desktop_only: Some(desktop_only),
                    ..Default::default()
                },
                cx,
            )
        }))
    }

    /// One segment of the widget layout selector (Classic / Rings /
    /// Minimal / Donut): primary when it matches the current layout.
    /// Widget layout preview card (same frame as the theme cards):
    /// a miniature of the bar style plus its caption; click applies.
    fn widget_layout_card(
        &self,
        cx: &mut Context<Self>,
        value: &'static str,
        label_key: &'static str,
        active: bool,
    ) -> Stateful<Div> {
        let t = self.tokens();
        let edge = t.surface_edge;
        let mono = SharedString::from(crate::themes::resolve_font_family(
            &current_settings(&self.state).mono_font,
            true,
        ));
        let mini_bar = |fill_w: f32, color: u32| {
            div()
                .w(px(30.0))
                .h(px(4.0))
                .rounded_full()
                .bg(rgb(t.surface_edge))
                .child(div().h_full().w(px(fill_w)).rounded_full().bg(rgb(color)))
        };
        let preview: Div = match value {
            "rings" => {
                let mut row = div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .justify_center()
                    .h_full();
                for (c, pct) in [(t.accent, "62%"), (t.warn, "38%"), (t.ok, "84%")] {
                    row = row.child(
                        div()
                            .w(px(34.0))
                            .h(px(34.0))
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(c))
                            .bg(rgb(t.bar_track))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_xs()
                                    .text_color(rgb(t.text))
                                    .child(pct),
                            ),
                    );
                }
                row
            }
            "minimal" => div()
                .flex()
                .flex_col()
                .gap_2()
                .justify_center()
                .h_full()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_xs().text_color(rgb(t.text_dim)).child("Claude"))
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_base()
                                .text_color(rgb(t.text))
                                .child("62%"),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(2.0))
                        .rounded_full()
                        .bg(rgb(t.surface_edge))
                        .child(div().h_full().w(px(90.0)).rounded_full().bg(rgb(t.accent))),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_xs().text_color(rgb(t.text_dim)).child("Codex"))
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_base()
                                .text_color(rgb(t.text))
                                .child("38%"),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(2.0))
                        .rounded_full()
                        .bg(rgb(t.surface_edge))
                        .child(div().h_full().w(px(55.0)).rounded_full().bg(rgb(t.warn))),
                ),
            "donut" => div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_1()
                .h_full()
                .child(
                    div()
                        .w(px(44.0))
                        .h(px(44.0))
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(t.accent))
                        .bg(rgb(t.surface))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .w(px(28.0))
                                .h(px(28.0))
                                .rounded_full()
                                .border_1()
                                .border_color(rgb(t.warn))
                                .bg(rgb(t.bar_track))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .font_family(mono.clone())
                                        .text_xs()
                                        .text_color(rgb(t.text))
                                        .child("38%"),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap_1()
                        .child(div().w(px(5.0)).h(px(5.0)).rounded_full().bg(rgb(t.accent)))
                        .child(div().w(px(5.0)).h(px(5.0)).rounded_full().bg(rgb(t.warn)))
                        .child(div().w(px(5.0)).h(px(5.0)).rounded_full().bg(rgb(t.ok))),
                ),
            _ => {
                let mut row = div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .justify_center()
                    .h_full();
                for (c, w1, w2) in [
                    (t.accent, 28.0, 20.0),
                    (t.warn, 18.0, 12.0),
                    (t.ok, 24.0, 16.0),
                ] {
                    row = row.child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_1()
                            .child(div().w(px(10.0)).h(px(10.0)).rounded_full().bg(rgb(c)))
                            .child(mini_bar(w1, c))
                            .child(mini_bar(w2, c)),
                    );
                }
                row
            }
        };
        div()
            .id(SharedString::from(format!("widget-layout-{value}")))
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
                        widget_layout: Some(value.to_string()),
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
                    .border_color(rgb(edge))
                    .bg(rgb(t.bar_track))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .flex_col()
                            .p_2()
                            .child(preview),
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
                            .text_color(rgb(if active { t.text } else { t.text_dim }))
                            .child(self.t(label_key)),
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

    pub(super) fn general_widget_function_pane(&self, cx: &mut Context<Self>) -> Div {
        let settings = current_settings(&self.state);
        let mut pane = div().flex().flex_col().gap_3();
        pane = pane
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(self.t("settings.widgetShowWeekly")))
                    .child(
                        gpui_component::switch::Switch::new("toggle-widget-weekly")
                            .checked(settings.widget_show_weekly)
                            .on_click(cx.listener(move |this, checked, _w, cx| {
                                this.apply(
                                    SettingsPatch {
                                        widget_show_weekly: Some(*checked),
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
                    .child(div().text_sm().child(self.t("settings.widgetShowSession")))
                    .child(
                        gpui_component::switch::Switch::new("toggle-widget-session")
                            .checked(settings.widget_show_session)
                            .on_click(cx.listener(move |this, checked, _w, cx| {
                                this.apply(
                                    SettingsPatch {
                                        widget_show_session: Some(*checked),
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
                    .child(div().text_sm().child(self.t("settings.widgetShowOther")))
                    .child(
                        gpui_component::switch::Switch::new("toggle-widget-other")
                            .checked(settings.widget_show_other)
                            .on_click(cx.listener(move |this, checked, _w, cx| {
                                this.apply(
                                    SettingsPatch {
                                        widget_show_other: Some(*checked),
                                        ..Default::default()
                                    },
                                    cx,
                                )
                            })),
                    ),
            )
            .child(
                self.setting_row(
                    self.t("settings.widgetLayer"),
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(self.widget_layer_button(
                            cx,
                            "widget-layer-normal",
                            "settings.widgetLayerNormal",
                            settings.widget_layer() == service::WidgetLayer::Normal,
                            false,
                            false,
                        ))
                        .child(self.widget_layer_button(
                            cx,
                            "widget-layer-on-top",
                            "settings.widgetLayerOnTop",
                            settings.widget_layer() == service::WidgetLayer::AlwaysOnTop,
                            true,
                            false,
                        ))
                        .child(self.widget_layer_button(
                            cx,
                            "widget-layer-desktop",
                            "settings.widgetLayerDesktop",
                            settings.widget_layer() == service::WidgetLayer::DesktopOnly,
                            false,
                            true,
                        )),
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
                            .child(self.t("settings.widgetPositionLocked")),
                    )
                    .child(
                        gpui_component::switch::Switch::new("toggle-widget-position-locked")
                            .checked(settings.widget_position_locked)
                            .on_click(cx.listener(move |this, checked, _w, cx| {
                                this.apply(
                                    SettingsPatch {
                                        widget_position_locked: Some(*checked),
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
                    .child(div().text_sm().child(self.t("settings.widgetEnabled")))
                    .child(
                        gpui_component::switch::Switch::new("toggle-widget-enabled")
                            .checked(settings.widget_enabled)
                            .on_click(cx.listener(move |this, checked, _w, cx| {
                                this.apply(
                                    SettingsPatch {
                                        widget_enabled: Some(*checked),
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
            );
        pane
    }

    pub(super) fn general_data_pane(&self, cx: &mut Context<Self>) -> Div {
        let t = self.tokens();
        let mut pane = div().flex().flex_col().gap_3();
        pane = pane
            .child(self.section_label(self.t("settings.diagnostics")))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(t.text_dim))
                    .child(self.t("settings.importPrefsHint")),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        Button::new("diagnostics-export")
                            .label(self.t("settings.exportDiagnostics"))
                            .compact()
                            .secondary()
                            .on_click(cx.listener(|this, _event, _window, cx| {
                                match write_diagnostics(this) {
                                    Ok(path) => this.message = Some(path.display().to_string()),
                                    Err(_) => this.message = Some(this.t("settings.configFailed")),
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("open-logs-folder")
                            .label(self.t("settings.openLogsFolder"))
                            .compact()
                            .secondary()
                            .on_click(cx.listener(|this, _event, _window, cx| {
                                if open_config_dir() {
                                } else {
                                    this.message = Some(this.t("settings.configFailed"));
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("prefs-export")
                            .label(self.t("settings.exportPrefs"))
                            .compact()
                            .secondary()
                            .on_click(cx.listener(|this, _event, _window, cx| {
                                match write_preferences_export(this) {
                                    Ok(path) => this.message = Some(path.display().to_string()),
                                    Err(_) => this.message = Some(this.t("settings.configFailed")),
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("prefs-import")
                            .label(self.t("settings.importPrefs"))
                            .compact()
                            .primary()
                            .on_click(cx.listener(|this, _event, window, cx| {
                                match read_preferences_import(&this.state) {
                                    Ok(imported) => {
                                        // Patch from the normalized saved value so
                                        // apply() cannot reject what import accepted.
                                        if let Ok(saved) =
                                            import_settings(&this.state, imported.clone())
                                        {
                                            this.apply(patch_from_imported(&saved), cx);
                                            this.sync_control_states(window, cx);
                                        } else {
                                            this.message = Some(this.t("settings.configFailed"));
                                            cx.notify();
                                        }
                                    }
                                    Err(_) => {
                                        this.message = Some(this.t("settings.configFailed"));
                                        cx.notify();
                                    }
                                }
                            })),
                    ),
            );
        pane
    }
}

/// Redact a single log line at the earliest token/secret-looking key: keep
/// everything up to that key's separator, drop the rest of the line. The
/// earliest marker wins regardless of list order, so a later-listed secret
/// earlier in the line cannot leak past an earlier-listed one.
fn redact_log_line(line: &str) -> String {
    let lower = line.to_lowercase();
    let mut earliest: Option<(usize, usize)> = None; // (marker pos, separator index)
    for marker in [
        "token",
        "authorization",
        "password",
        "passwd",
        "secret",
        "api_key",
        "apikey",
        "credential",
    ] {
        if let Some(pos) = lower.find(marker) {
            if let Some(sep) = line[pos..].find([':', '=']) {
                let at = pos + sep;
                if earliest.is_none_or(|(p, _)| at < p) {
                    earliest = Some((at, at));
                }
            }
        }
    }
    match earliest {
        Some((at, _)) => format!("{} ***", &line[..at + 1]),
        None => line.to_string(),
    }
}

/// Write the diagnostics bundle (system summary + redacted log tail) into
/// the config dir, following the CSV export pattern. Contains no secrets:
/// settings carry no credentials and log lines are redacted above.
fn write_diagnostics(view: &SettingsView) -> Result<std::path::PathBuf, String> {
    let dir = crate::config_dir().ok_or_else(|| "no config dir".to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let settings = current_settings(&view.state);
    let mut out = format!(
        "OmniBar diagnostics\nversion: {}\nos: {}/{}\nlanguage: {}\n\nproviders:\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        settings.language
    );
    for snap in configured_panel_snapshots(&view.snapshots) {
        let worst = snap
            .worst_remaining_percent()
            .map(|p| format!("{p:.0}%"))
            .unwrap_or_else(|| "-".to_string());
        out.push_str(&format!(
            "- {} {:?} worst={}\n",
            snap.provider.display_name(),
            snap.status,
            worst
        ));
    }
    out.push_str("\nsettings:\n");
    out.push_str(&serde_json::to_string_pretty(&settings).unwrap_or_default());
    out.push_str("\n\nlog tail (redacted):\n");
    let log = std::fs::read_to_string(dir.join("omnibar.log")).unwrap_or_default();
    let tail: Vec<&str> = log.lines().rev().take(200).collect();
    for line in tail.iter().rev() {
        out.push_str(&redact_log_line(line));
        out.push('\n');
    }
    let path = dir.join("omnibar-diagnostics.txt");
    std::fs::write(&path, out).map_err(|e| e.to_string())?;
    Ok(path)
}

fn open_sounds_dir() -> bool {
    let Some(dir) = crate::config_dir() else {
        return false;
    };
    let sounds = dir.join("sounds");
    if std::fs::create_dir_all(&sounds).is_err() {
        return false;
    }
    #[cfg(windows)]
    let spawned = std::process::Command::new("explorer").arg(&sounds).spawn();
    #[cfg(not(windows))]
    let spawned = std::process::Command::new("xdg-open").arg(&sounds).spawn();
    spawned.is_ok()
}

fn open_config_dir() -> bool {
    let Some(dir) = crate::config_dir() else {
        return false;
    };
    #[cfg(windows)]
    let spawned = std::process::Command::new("explorer").arg(&dir).spawn();
    #[cfg(not(windows))]
    let spawned = std::process::Command::new("xdg-open").arg(&dir).spawn();
    spawned.is_ok()
}

fn write_preferences_export(view: &SettingsView) -> Result<std::path::PathBuf, String> {
    let dir = crate::config_dir().ok_or_else(|| "no config dir".to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("omnibar-settings-export.json");
    let text =
        serde_json::to_string_pretty(&current_settings(&view.state)).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(path)
}

fn read_preferences_import(state: &AppState) -> Result<AppSettings, String> {
    let _ = state;
    let dir = crate::config_dir().ok_or_else(|| "no config dir".to_string())?;
    let text = std::fs::read_to_string(dir.join("omnibar-settings-import.json"))
        .map_err(|e| e.to_string())?;
    serde_json::from_str::<AppSettings>(&text).map_err(|e| e.to_string())
}

/// Map a whole imported settings value onto the patch the view applies, so
/// the usual apply side effects (theme, repaint, saved message) run once.
fn patch_from_imported(s: &AppSettings) -> SettingsPatch {
    SettingsPatch {
        language: Some(s.language.clone()),
        theme: Some(s.theme.clone()),
        font: Some(s.font.clone()),
        mono_font: Some(s.mono_font.clone()),
        font_weight: Some(s.font_weight),
        font_style: Some(s.font_style.clone()),
        font_size: Some(s.font_size),
        mono_font_size: Some(s.mono_font_size),
        line_height: Some(s.line_height),
        refresh_interval_minutes: Some(s.refresh_interval_minutes),
        low_power_enabled: Some(s.low_power_enabled),
        refresh_adaptive_enabled: Some(s.refresh_adaptive_enabled),
        refresh_on_panel_open: Some(s.refresh_on_panel_open),
        reset_format: Some(s.reset_format.clone()),
        minimal_mode: Some(s.minimal_mode),
        bars_show_used: Some(s.bars_show_used),
        show_threshold_markers: Some(s.show_threshold_markers),
        show_balances: Some(s.show_balances),
        show_spend: Some(s.show_spend),
        overview_layout: Some(s.overview_layout.clone()),
        multi_account_layout: Some(s.multi_account_layout.clone()),
        overview_max_providers: Some(s.overview_max_providers),
        hotkey_panel_enabled: Some(s.hotkey_panel_enabled),
        hotkey_panel_combo: Some(s.hotkey_panel_combo.clone()),
        hotkey_cycle_enabled: Some(s.hotkey_cycle_enabled),
        hotkey_cycle_combo: Some(s.hotkey_cycle_combo.clone()),
        kimi_international: Some(s.kimi_international),
        provider_accounts: Some(s.provider_accounts.clone()),
        local_accounts: Some(s.local_accounts.clone()),
        alert_threshold_percent: Some(s.alert_threshold_percent),
        alerts_toast_enabled: Some(s.alerts_toast_enabled),
        alerts_sound_enabled: Some(s.alerts_sound_enabled),
        alerts_overlay_enabled: Some(s.alerts_overlay_enabled),
        update_checks_enabled: Some(s.update_checks_enabled),
        update_last_checked_at: Some(s.update_last_checked_at),
        update_dismissed_version: Some(s.update_dismissed_version.clone()),
        update_notified_version: Some(s.update_notified_version.clone()),
        update_pending: Some(s.update_pending.clone()),
        alert_session_threshold_percent: Some(s.alert_session_threshold_percent),
        alert_weekly_threshold_percent: Some(s.alert_weekly_threshold_percent),
        provider_thresholds: Some(s.provider_thresholds.clone()),
        widget_on_startup: Some(s.widget_on_startup),
        panel_on_startup: Some(s.panel_on_startup),
        widget_position: Some(s.widget_position),
        widget_show_session: Some(s.widget_show_session),
        widget_show_weekly: Some(s.widget_show_weekly),
        widget_show_other: Some(s.widget_show_other),
        widget_bg_opacity: Some(s.widget_bg_opacity),
        widget_border_opacity: Some(s.widget_border_opacity),
        widget_icons_opacity: Some(s.widget_icons_opacity),
        widget_bars_opacity: Some(s.widget_bars_opacity),
        widget_always_on_top: Some(s.widget_always_on_top),
        widget_enabled: Some(s.widget_enabled),
        widget_position_locked: Some(s.widget_position_locked),
        widget_desktop_only: Some(s.widget_desktop_only),
        widget_layout: Some(s.widget_layout.clone()),
        alert_sound_name: Some(s.alert_sound_name.clone()),
        // Device identity stays per-install: never exported/imported.
        device_id: None,
    }
}

#[cfg(test)]
mod tests {
    use super::redact_log_line;

    #[test]
    fn redact_log_line_redacts_values() {
        // Verifier probes (§9 diagnostics): no secret value survives,
        // regardless of which marker appears first in the line.
        assert!(!redact_log_line("x token=abc123 y").contains("abc123"));
        let out = redact_log_line("password=abc access_token=xyz");
        assert!(!out.contains("abc") && !out.contains("xyz"), "got {out:?}");
        assert!(!redact_log_line("Authorization: Bearer abc").contains("abc"));
        assert!(!redact_log_line("API_KEY=zzz").contains("zzz"));
        // Marker-free lines pass through byte-identical.
        let plain = "2026-01-01 INFO provider snapshot ready";
        assert_eq!(redact_log_line(plain), plain);
    }
}
