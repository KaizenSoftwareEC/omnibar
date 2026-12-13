//! Settings → Proveedores pane: configured rows, add-provider picker,
//! paste-key save/remove and browser/device login forms.

use super::*;
use gpui::Focusable;

/// Union of account ids already in use for a provider: configured
/// snapshots plus registry entries. One definition shared by the
/// per-account row and the provider-picker add path so generated ids
/// can never collide with an existing account on either path.
fn existing_account_ids(
    configured: &[ProviderSnapshot],
    provider: ProviderId,
    registered: &[AccountMeta],
) -> Vec<String> {
    let mut ids: Vec<String> = configured
        .iter()
        .filter(|x| x.provider == provider)
        .map(|x| x.account_id.clone())
        .collect();
    for a in registered {
        if a.provider == provider.vault_id() && !ids.contains(&a.id) {
            ids.push(a.id.clone());
        }
    }
    ids
}

impl SettingsView {
    /// Persist one provider's alert threshold mode (None = back to Global).
    fn apply_provider_alert(
        &mut self,
        provider: ProviderId,
        setting: Option<ProviderAlertSetting>,
        cx: &mut Context<Self>,
    ) {
        let mut map = current_settings(&self.state).provider_thresholds;
        match setting {
            Some(s) => {
                map.insert(provider.vault_id().to_string(), s);
            }
            None => {
                map.remove(provider.vault_id());
            }
        }
        self.apply(
            SettingsPatch {
                provider_thresholds: Some(map),
                ..Default::default()
            },
            cx,
        );
    }

    pub(super) fn providers_pane(&self, cx: &mut Context<Self>) -> Div {
        let t = self.tokens();
        let mut pane = div().flex().flex_col().gap_3();
        let configured = configured_panel_snapshots(&self.snapshots);
        if configured.is_empty() {
            pane = pane.child(
                div()
                    .text_sm()
                    .text_color(rgb(t.text_dim))
                    .child(self.t("settings.providersEmpty")),
            );
        }
        let mut provider_counts: std::collections::HashMap<ProviderId, usize> = Default::default();
        for s in &configured {
            *provider_counts.entry(s.provider).or_insert(0) += 1;
        }
        let mut provider_seen: std::collections::HashMap<ProviderId, usize> = Default::default();
        let widget_hidden_keys: std::collections::HashSet<(String, String)> =
            current_settings(&self.state)
                .provider_accounts
                .iter()
                .filter(|a| a.widget_hidden)
                .map(|a| (a.provider.clone(), a.id.clone()))
                .collect();
        for (global_index, snap) in configured.iter().enumerate() {
            let provider = snap.provider;
            let account_id = snap.account_id.clone();
            let account_count = provider_counts[&provider];
            let acct_index = {
                let e = provider_seen.entry(provider).or_insert(0);
                let i = *e;
                *e += 1;
                i
            };
            let account_chip: Option<String> = if account_count > 1 {
                Some(snap.account_label.clone().unwrap_or_else(|| {
                    format!("{} {}", self.t("settings.account"), acct_index + 1)
                }))
            } else {
                snap.account_label.clone()
            };
            let account_chip_text = snap.account_label.clone().unwrap_or_default();
            let account_badge: Option<String> = match snap.auth_method.as_deref() {
                Some("oauth") => Some(self.t("settings.authBadgeOauth")),
                Some("key") => Some(self.t("settings.authBadgeKey")),
                _ => None,
            };
            let mut name_row = div()
                .flex()
                .items_center()
                .gap_2()
                .child(crate::panel::provider_icon(provider))
                .child(div().text_base().child(provider.display_name().to_string()));
            if let Some(chip) = &account_chip {
                name_row = name_row.child(
                    div()
                        .text_xs()
                        .text_color(rgb(t.text_dim))
                        .child(chip.clone()),
                );
            }
            if let Some(badge) = &account_badge {
                name_row = name_row.child(
                    div()
                        .text_xs()
                        .text_color(rgb(t.text_dim))
                        .child(badge.clone()),
                );
            }
            let is_editing = self.editing_account == Some((provider, account_id.clone()));
            let is_confirming = self.confirming_remove == Some((provider, account_id.clone()));
            let existing_ids = existing_account_ids(
                &configured,
                provider,
                &current_settings(&self.state).provider_accounts,
            );
            // Per-provider alert mode: Global / Custom % / Off (ROADMAP §1).
            let current = current_settings(&self.state);
            let setting = current
                .provider_thresholds
                .get(provider.vault_id())
                .copied();
            let mode_off = setting.is_some_and(|s| s.disabled);
            let mode_custom = setting.is_some_and(|s| !s.disabled && s.custom_percent.is_some());
            let mut mode_row = div().flex().items_center().gap_2().mt_1().child(
                div()
                    .text_sm()
                    .text_color(rgb(t.text_dim))
                    .child(self.t("settings.alertMode")),
            );
            for (key, active, label_key) in [
                (
                    "global",
                    !mode_custom && !mode_off,
                    "settings.alertModeGlobal",
                ),
                ("custom", mode_custom, "settings.alertModeCustom"),
                ("off", mode_off, "settings.alertModeOff"),
            ] {
                let mut b = Button::new(SharedString::from(format!(
                    "alertmode-{key}-{}",
                    provider.vault_id()
                )))
                .label(self.t(label_key))
                .small()
                .compact();
                b = if active { b.primary() } else { b.secondary() };
                mode_row =
                    mode_row.child(b.on_click(cx.listener(move |this, _event, _window, cx| {
                        let settings_now = current_settings(&this.state);
                        let existing = settings_now
                            .provider_thresholds
                            .get(provider.vault_id())
                            .copied();
                        let next = match key {
                            "global" => None,
                            "off" => Some(ProviderAlertSetting {
                                custom_percent: existing.and_then(|s| s.custom_percent),
                                disabled: true,
                            }),
                            _ => {
                                let typed = this
                                    .provider_threshold_inputs
                                    .get(&provider)
                                    .and_then(|i| i.read(cx).value().trim().parse::<f64>().ok());
                                let percent = typed
                                    .or_else(|| existing.and_then(|s| s.custom_percent))
                                    .unwrap_or(settings_now.alert_threshold_percent);
                                Some(ProviderAlertSetting {
                                    custom_percent: Some(percent),
                                    disabled: false,
                                })
                            }
                        };
                        this.apply_provider_alert(provider, next, cx);
                    })));
            }
            if mode_custom {
                if let Some(input) = self.provider_threshold_inputs.get(&provider) {
                    mode_row = mode_row.child(Input::new(input).w(px(72.0))).child(
                        Button::new(SharedString::from(format!(
                            "alertapply-{}",
                            provider.vault_id()
                        )))
                        .label(self.t("settings.apply"))
                        .small()
                        .compact()
                        .primary()
                        .on_click(cx.listener(
                            move |this, _event, _window, cx| {
                                let parsed = this
                                    .provider_threshold_inputs
                                    .get(&provider)
                                    .and_then(|i| i.read(cx).value().trim().parse::<f64>().ok());
                                match parsed {
                                    Some(percent) => this.apply_provider_alert(
                                        provider,
                                        Some(ProviderAlertSetting {
                                            custom_percent: Some(percent),
                                            disabled: false,
                                        }),
                                        cx,
                                    ),
                                    None => {
                                        this.message = Some(this.t("settings.configFailed"));
                                        cx.notify();
                                    }
                                }
                            },
                        )),
                    );
                }
            }
            let account_id_r = account_id.clone();
            let account_id_c = account_id.clone();
            pane = pane.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .p_3()
                    .bg(rgb(t.surface))
                    .border_1()
                    .border_color(rgb(t.surface_edge))
                    .rounded_md()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(name_row)
                            .child(if is_editing {
                                let provider_c = provider;
                                let account_c = account_id.clone();
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(Input::new(&self.rename_input).flex_1())
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "rename-save-{}-{account_id}",
                                            provider.vault_id()
                                        )))
                                        .label(self.t("settings.save"))
                                        .small()
                                        .compact()
                                        .primary()
                                        .on_click(
                                            cx.listener(move |this, _event, _window, cx| {
                                                let raw = this
                                                    .rename_input
                                                    .read(cx)
                                                    .value()
                                                    .trim()
                                                    .to_string();
                                                let label =
                                                    if raw.is_empty() { None } else { Some(raw) };
                                                this.register_account(
                                                    provider_c,
                                                    &account_c,
                                                    LabelUpdate::Set(label),
                                                    cx,
                                                );
                                                this.editing_account = None;
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "rename-cancel-{}-{account_id}",
                                            provider.vault_id()
                                        )))
                                        .label(self.t("auth.cancel"))
                                        .small()
                                        .compact()
                                        .secondary()
                                        .on_click(
                                            cx.listener(move |this, _event, _window, cx| {
                                                this.editing_account = None;
                                                cx.notify();
                                            }),
                                        ),
                                    )
                            } else {
                                div()
                                    .text_sm()
                                    .text_color(rgb(t.text_dim))
                                    .child(self.detail_text(snap))
                            })
                            .child(mode_row),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child({
                                let is_hidden = widget_hidden_keys.contains(&(
                                    provider.vault_id().to_string(),
                                    account_id.clone(),
                                ));
                                let account_vis = account_id.clone();
                                gpui_component::switch::Switch::new(SharedString::from(format!(
                                    "toggle-widget-visible-{}-{account_id}",
                                    provider.vault_id()
                                )))
                                .checked(!is_hidden)
                                .on_click(cx.listener(
                                    move |this, checked: &bool, _w, cx| {
                                        this.set_account_widget_hidden(
                                            provider,
                                            &account_vis,
                                            !*checked,
                                            cx,
                                        )
                                    },
                                ))
                            })
                            .child({
                                let mut btn = div()
                                    .id(SharedString::from(format!(
                                        "move-up-{}-{account_id}",
                                        provider.vault_id()
                                    )))
                                    .px_1()
                                    .py_1()
                                    .rounded_md()
                                    .child(crate::panel::material_icon(
                                        crate::panel::MaterialIcon::ArrowUp,
                                        12.0,
                                        if global_index > 0 { t.text } else { t.text_dim },
                                    ));
                                if global_index > 0 {
                                    let account_up = account_id.clone();
                                    btn = btn
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(t.bar_track)))
                                        .on_click(cx.listener(move |this, _e, _w, cx| {
                                            this.move_account(provider, &account_up, -1, cx)
                                        }));
                                }
                                btn
                            })
                            .child({
                                let mut btn = div()
                                    .id(SharedString::from(format!(
                                        "move-down-{}-{account_id}",
                                        provider.vault_id()
                                    )))
                                    .px_1()
                                    .py_1()
                                    .rounded_md()
                                    .child(crate::panel::material_icon(
                                        crate::panel::MaterialIcon::ArrowDown,
                                        12.0,
                                        if global_index + 1 < configured.len() {
                                            t.text
                                        } else {
                                            t.text_dim
                                        },
                                    ));
                                if global_index + 1 < configured.len() {
                                    let account_down = account_id.clone();
                                    btn = btn
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(t.bar_track)))
                                        .on_click(cx.listener(move |this, _e, _w, cx| {
                                            this.move_account(provider, &account_down, 1, cx)
                                        }));
                                }
                                btn
                            })
                            .child(
                                Button::new(SharedString::from(format!(
                                    "rename-{}-{account_id}",
                                    provider.vault_id()
                                )))
                                .label(self.t("settings.rename"))
                                .small()
                                .compact()
                                .secondary()
                                .on_click(cx.listener(
                                    move |this, _event, window, cx| {
                                        this.editing_account =
                                            Some((provider, account_id_r.clone()));
                                        let seed = account_chip_text.clone();
                                        this.rename_input.update(cx, |field, cx| {
                                            field.set_value(&seed, window, cx);
                                        });
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(if existing_ids.len() < MAX_ACCOUNTS_PER_PROVIDER {
                                let ids_c = existing_ids.clone();
                                div().child(
                                    Button::new(SharedString::from(format!(
                                        "add-account-{}-{account_id}",
                                        provider.vault_id()
                                    )))
                                    .label(self.t("settings.addAccount"))
                                    .small()
                                    .compact()
                                    .secondary()
                                    .on_click(cx.listener(move |this, _event, _window, cx| {
                                        this.selected = Some(provider);
                                        this.adding = true;
                                        this.login_account =
                                            Some(super::generate_account_id(&ids_c));
                                        cx.notify();
                                    })),
                                )
                            } else {
                                div()
                            })
                            .child(if is_confirming {
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "confirm-remove-{}-{account_id}",
                                            provider.vault_id()
                                        )))
                                        .label(self.t("settings.confirmRemove"))
                                        .small()
                                        .compact()
                                        .primary()
                                        .on_click(
                                            cx.listener(move |this, _event, _window, cx| {
                                                this.remove_provider(provider, &account_id_c, cx)
                                            }),
                                        ),
                                    )
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "cancel-remove-{}-{account_id}",
                                            provider.vault_id()
                                        )))
                                        .label(self.t("auth.cancel"))
                                        .small()
                                        .compact()
                                        .secondary()
                                        .on_click(
                                            cx.listener(move |this, _event, _window, cx| {
                                                this.confirming_remove = None;
                                                cx.notify();
                                            }),
                                        ),
                                    )
                            } else {
                                div().child(
                                    Button::new(SharedString::from(format!(
                                        "remove-{}-{account_id}",
                                        provider.vault_id()
                                    )))
                                    .label(self.t("settings.remove"))
                                    .small()
                                    .compact()
                                    .secondary()
                                    .on_click(cx.listener(move |this, _event, _window, cx| {
                                        this.confirming_remove =
                                            Some((provider, account_id.clone()));
                                        cx.notify();
                                    })),
                                )
                            }),
                    ),
            );
        }

        pane = pane.child(
            Button::new("toggle-add")
                .label(self.t(if self.adding {
                    "settings.hideUnconfigured"
                } else {
                    "settings.addProvider"
                }))
                .small()
                .compact()
                .secondary()
                .on_click(cx.listener(|this, _event, _window, cx| {
                    this.adding = !this.adding;
                    cx.notify();
                })),
        );

        if self.adding {
            let mut picker = div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_sm().child(self.t("settings.selectProvider")));
            let mut row = div().flex().flex_wrap().gap_2();
            for provider in ProviderId::all_ordered() {
                let active = self.selected == Some(provider);
                let mut pick_btn =
                    Button::new(SharedString::from(format!("pick-{}", provider.vault_id())))
                        .accessibility_label(provider.display_name().to_string())
                        .small()
                        .compact()
                        .child(crate::panel::provider_icon(provider))
                        .child(div().child(provider.display_name().to_string()));
                pick_btn = if active {
                    pick_btn.primary()
                } else {
                    pick_btn.secondary()
                };
                let ids_for_gen = existing_account_ids(
                    &configured,
                    provider,
                    &current_settings(&self.state).provider_accounts,
                );
                // Any existing account (configured snapshot OR registry
                // entry) means the picker must mint a fresh account id,
                // never reuse the legacy "default" slot.
                let already = !ids_for_gen.is_empty();
                row = row.child(
                    pick_btn.on_click(cx.listener(move |this, _event, window, cx| {
                        this.selected = Some(provider);
                        // Land keyboard focus in the secret field so the
                        // expanded form is ready to type into.
                        let secret_handle = this.secret.read(cx).focus_handle(cx);
                        window.focus(&secret_handle, cx);
                        this.login_account = if already {
                            Some(super::generate_account_id(&ids_for_gen))
                        } else {
                            None
                        };
                        cx.notify();
                    })),
                );
            }
            picker = picker.child(row);
            pane = pane.child(picker);
        }

        if let Some(provider) = self.selected {
            let method_key = format!("settings.method{}", provider.display_name());
            let mut form = div()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .bg(rgb(t.surface))
                .border_1()
                .border_color(rgb(t.surface_edge))
                .rounded_md()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(crate::panel::provider_icon(provider))
                        .child(
                            div()
                                .text_sm()
                                .text_color(rgb(t.text_dim))
                                .child(self.t(&method_key)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(Input::new(&self.secret).flex_1())
                        .child(
                            Button::new("save-secret")
                                .label(self.t("settings.save"))
                                .small()
                                .compact()
                                .primary()
                                .on_click(cx.listener(move |this, _event, window, cx| {
                                    this.save_secret(provider, window, cx)
                                })),
                        ),
                )
                .child(
                    div().flex().gap_2().child(
                        Button::new("provider-login")
                            .label(self.t("auth.login"))
                            .small()
                            .compact()
                            .secondary()
                            .on_click(cx.listener(move |this, _event, _window, cx| {
                                this.start_login(provider, cx)
                            })),
                    ),
                );
            if self.login_account.is_some() {
                form = form.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().text_sm().child(self.t("settings.accountLabel")))
                        .child(Input::new(&self.account_label_input).flex_1()),
                );
            }
            if provider == ProviderId::Claude {
                form = form
                    .child(div().text_sm().child(self.t("auth.pasteCode")))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(Input::new(&self.claude_code).flex_1())
                            .child(
                                Button::new("claude-complete")
                                    .label(self.t("auth.complete"))
                                    .small()
                                    .compact()
                                    .primary()
                                    .on_click(cx.listener(|this, _event, _window, cx| {
                                        this.complete_claude(cx)
                                    })),
                            ),
                    );
            }
            if provider == ProviderId::Kimi {
                form = form.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(div().text_sm().child(self.t("settings.kimiInternational")))
                        .child(
                            gpui_component::switch::Switch::new("toggle-kimi-international")
                                .checked(current_settings(&self.state).kimi_international)
                                .on_click(cx.listener(move |this, checked, _w, cx| {
                                    this.apply(
                                        SettingsPatch {
                                            kimi_international: Some(*checked),
                                            ..Default::default()
                                        },
                                        cx,
                                    )
                                })),
                        ),
                );
                if let Some(code) = &self.kimi_code {
                    form = form
                        .child(div().text_sm().child(self.t("auth.kimiInstruction")))
                        .child(
                            div()
                                .text_lg()
                                .font_family(SharedString::from(
                                    crate::themes::resolve_font_family(
                                        &current_settings(&self.state).mono_font,
                                        true,
                                    ),
                                ))
                                .child(code.clone()),
                        );
                }
            }
            match self.login_status.as_deref() {
                Some("pending") => {
                    form = form.child(
                        div()
                            .flex()
                            .gap_2()
                            .child(div().text_sm().child(self.t("auth.waiting")))
                            .child(
                                Button::new("login-cancel")
                                    .label(self.t("auth.cancel"))
                                    .small()
                                    .compact()
                                    .secondary()
                                    .on_click(cx.listener(move |this, _event, _window, cx| {
                                        let acc = this.form_account();
                                        let _ = cancel_login(
                                            &this.state,
                                            provider.vault_id().to_string(),
                                            acc,
                                        );
                                        this.login_status = None;
                                        cx.notify();
                                    })),
                            ),
                    );
                }
                Some(status) if status.starts_with("failed") => {
                    form = form.child(div().text_sm().child(self.t("auth.failed")));
                }
                _ => {}
            }
            pane = pane.child(form);
        }
        pane
    }
}
