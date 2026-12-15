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

/// Configured snapshots in current registry (user) order for the accounts
/// pane. The view's own snapshot copy can lag the settings order (a
/// coalesced pre-move fetch landing after `move_account` reordered it),
/// while panel/widget are re-sorted by `repaint_surfaces`; deriving the
/// order from current settings here makes the pane reflect a reorder
/// instantly on the next render, exactly like the other surfaces. The
/// implicit-default probe uses snapshot presence instead of vault reads,
/// so rendering never touches the credential store.
fn ordered_configured_snapshots(
    snaps: &[ProviderSnapshot],
    settings: &AppSettings,
) -> Vec<ProviderSnapshot> {
    let mut configured = configured_panel_snapshots(snaps);
    let order: Vec<(ProviderId, String)> = settings
        .resolved_accounts_global(&|p| {
            configured
                .iter()
                .any(|s| s.provider == p && s.account_id == "default")
        })
        .into_iter()
        .map(|(p, id, _)| (p, id))
        .collect();
    core::sort_snapshots_by_order(&mut configured, &order);
    configured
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
        let settings = current_settings(&self.state);
        let configured = ordered_configured_snapshots(&self.snapshots, &settings);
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
            let account_badge: Option<String> = match snap.auth_method.as_deref() {
                Some("oauth") => Some(self.t("settings.authBadgeOauth")),
                Some("key") => Some(self.t("settings.authBadgeKey")),
                Some("local") => Some(self.t("settings.authBadgeLocal")),
                _ => None,
            };
            let mut name_row = div()
                .flex()
                .items_center()
                .gap_2()
                .child(crate::panel::provider_icon(provider, t.text))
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
            let existing_ids =
                existing_account_ids(&configured, provider, &settings.provider_accounts);
            // Sub-line: detail/plan text, unless it just repeats the
            // provider name already shown in the name row (Antigravity's
            // plan is literally "Antigravity") — that duplication also
            // made those rows taller and pushed icon/name off-center.
            let detail_text = self.detail_text(snap);
            let mut left_col = div().flex().flex_col().child(name_row);
            if !detail_text.is_empty() && detail_text != provider.display_name() {
                left_col = left_col.child(
                    div()
                        .text_sm()
                        .text_color(rgb(t.text_dim))
                        .child(detail_text),
                );
            }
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
                    .shadow(crate::panel::card_shadow())
                    .child(left_col)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child({
                                let mut btn = div()
                                    .id(SharedString::from(format!(
                                        "move-up-{}-{account_id}",
                                        provider.vault_id()
                                    )))
                                    .w_8()
                                    .h_8()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_md()
                                    .tooltip({
                                        let tip = self.t("settings.moveUp");
                                        move |window, cx| {
                                            gpui_component::tooltip::Tooltip::new(tip.clone())
                                                .build(window, cx)
                                        }
                                    })
                                    .child(crate::panel::material_icon(
                                        crate::panel::MaterialIcon::ArrowUp,
                                        14.0,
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
                                    .w_8()
                                    .h_8()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_md()
                                    .tooltip({
                                        let tip = self.t("settings.moveDown");
                                        move |window, cx| {
                                            gpui_component::tooltip::Tooltip::new(tip.clone())
                                                .build(window, cx)
                                        }
                                    })
                                    .child(crate::panel::material_icon(
                                        crate::panel::MaterialIcon::ArrowDown,
                                        14.0,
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
                                    "configure-{}-{account_id}",
                                    provider.vault_id()
                                )))
                                .label(self.t("settings.configure"))
                                .compact()
                                .secondary()
                                .on_click(cx.listener({
                                    let account_cfg = account_id.clone();
                                    move |this, _event, window, cx| {
                                        let seed = this
                                            .snapshots
                                            .iter()
                                            .find(|s| {
                                                s.provider == provider
                                                    && s.account_id == account_cfg
                                            })
                                            .and_then(|s| s.account_label.clone())
                                            .unwrap_or_default();
                                        this.rename_input.update(cx, |field, cx| {
                                            field.set_value(&seed, window, cx);
                                        });
                                        this.modal = Some(ModalKind::ConfigureAccount(
                                            provider,
                                            account_cfg.clone(),
                                        ));
                                        cx.notify();
                                    }
                                })),
                            )
                            .child(if existing_ids.len() < MAX_ACCOUNTS_PER_PROVIDER {
                                let ids_c = existing_ids.clone();
                                div().child(
                                    Button::new(SharedString::from(format!(
                                        "add-account-{}-{account_id}",
                                        provider.vault_id()
                                    )))
                                    .label(self.t("settings.addAccount"))
                                    .compact()
                                    .secondary()
                                    .on_click(cx.listener(move |this, _event, _window, cx| {
                                        this.selected = Some(provider);
                                        this.modal = Some(ModalKind::AddAccount);
                                        this.login_account =
                                            Some(super::generate_account_id(&ids_c));
                                        cx.notify();
                                    })),
                                )
                            } else {
                                div()
                            }),
                    ),
            );
        }

        pane
    }

    /// Per-provider alert mode row (Global / Custom % / Off + custom
    /// threshold input), shown inside the configure-account modal.
    fn alert_mode_row(&self, provider: ProviderId, cx: &mut Context<Self>) -> Div {
        let t = self.tokens();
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
            .compact();
            b = if active { b.primary() } else { b.secondary() };
            mode_row = mode_row.child(b.on_click(cx.listener(move |this, _event, _window, cx| {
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
                mode_row = mode_row
                    .child(Input::new(input).w(px(72.0)).bg(rgb(t.bar_track)))
                    .child(
                        Button::new(SharedString::from(format!(
                            "alertapply-{}",
                            provider.vault_id()
                        )))
                        .label(self.t("settings.apply"))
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
        mode_row
    }

    /// Add-account modal body: provider picker + login/key form
    /// (extracted from the pane; opened from the title "Agregar"
    /// button or a row's "Agregar cuenta").
    pub(super) fn add_account_modal(&self, cx: &mut Context<Self>) -> Div {
        let t = self.tokens();
        let configured = configured_panel_snapshots(&self.snapshots);
        let mut root = div().flex().flex_col().gap_3();
        let mut picker = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_sm().child(self.t("settings.selectProvider")));
        for kind in [ProviderKind::Remote, ProviderKind::Local] {
            let kind_key = match kind {
                ProviderKind::Remote => "settings.kindRemote",
                ProviderKind::Local => "settings.kindLocal",
            };
            let mut row = div().flex().flex_wrap().gap_2();
            for provider in ProviderId::all_ordered()
                .into_iter()
                .filter(|p| p.kind() == kind)
            {
                let active = self.selected == Some(provider);
                let mut pick_btn =
                    Button::new(SharedString::from(format!("pick-{}", provider.vault_id())))
                        .accessibility_label(provider.display_name().to_string())
                        .compact()
                        .child(crate::panel::provider_icon(provider, t.text))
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
                        this.message = None;
                        if provider.kind() == ProviderKind::Remote {
                            // Land keyboard focus in the secret field so the
                            // expanded form is ready to type into.
                            let secret_handle = this.secret.read(cx).focus_handle(cx);
                            window.focus(&secret_handle, cx);
                        } else {
                            this.opencode_envs = None;
                        }
                        this.login_account = if already {
                            Some(super::generate_account_id(&ids_for_gen))
                        } else {
                            None
                        };
                        cx.notify();
                    })),
                );
            }
            picker = picker
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(t.text_dim))
                        .child(self.t(kind_key)),
                )
                .child(row);
        }
        root = root.child(picker);
        if let Some(provider) = self.selected {
            let method_key = format!("settings.method{}", provider.display_name());
            let mut form = div().flex().flex_col().gap_2().child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(crate::panel::provider_icon(provider, t.text))
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(t.text_dim))
                            .child(self.t(&method_key)),
                    ),
            );
            if provider.kind() == ProviderKind::Local {
                form = form.child(self.opencode_environment_panel(cx));
                root = root.child(form);
                return root;
            }
            form = form
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(Input::new(&self.secret).flex_1().bg(rgb(t.bar_track)))
                        .child(
                            Button::new("save-secret")
                                .label(self.t("settings.save"))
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
                        .child(
                            Input::new(&self.account_label_input)
                                .flex_1()
                                .bg(rgb(t.bar_track)),
                        ),
                );
            }
            if provider == ProviderId::Claude {
                form = form
                    .child(div().text_sm().child(self.t("auth.pasteCode")))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(Input::new(&self.claude_code).flex_1().bg(rgb(t.bar_track)))
                            .child(
                                Button::new("claude-complete")
                                    .label(self.t("auth.complete"))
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
            root = root.child(form);
        }
        root
    }

    /// Local OpenCode panel: explicit Detect button + detected Windows/WSL
    /// environments to add as local accounts (never reads or imports keys).
    fn opencode_environment_panel(&self, cx: &mut Context<Self>) -> Div {
        let t = self.tokens();
        let detect_label = if self.opencode_scanning {
            self.t("settings.openCodeScanning")
        } else if self.opencode_adding {
            self.t("settings.openCodeAdding")
        } else {
            self.t("settings.openCodeDetect")
        };
        let mut panel = div().flex().flex_col().gap_2().child(
            div().flex().gap_2().child(
                Button::new("opencode-detect")
                    .label(detect_label)
                    .compact()
                    .primary()
                    .on_click(cx.listener(|this, _event, _window, cx| this.detect_opencode(cx))),
            ),
        );
        let Some(envs) = &self.opencode_envs else {
            return panel;
        };
        if envs.is_empty() {
            return panel.child(
                div()
                    .text_sm()
                    .text_color(rgb(t.text_dim))
                    .child(self.t("settings.openCodeEmpty")),
            );
        }
        for (idx, env) in envs.iter().enumerate() {
            let status_key = if !env.running {
                "settings.openCodeStopped"
            } else if env.console_signed_in {
                "settings.openCodeConsole"
            } else {
                "settings.openCodeLocalOnly"
            };
            let mut line = div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .p(px(8.0))
                .rounded(px(6.0))
                .bg(rgb(t.bar_track))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_sm().child(env.environment_label.clone()))
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(t.text_dim))
                                .child(self.t(status_key)),
                        ),
                );
            if env.already_added {
                line = line.child(
                    div()
                        .text_xs()
                        .text_color(rgb(t.text_dim))
                        .child(self.t("settings.openCodeAdded")),
                );
            } else {
                let environment = env.environment.clone();
                line = line.child(
                    Button::new(SharedString::from(format!("opencode-add-{idx}")))
                        .label(self.t("settings.openCodeAdd"))
                        .compact()
                        .secondary()
                        .on_click(cx.listener(move |this, _event, _window, cx| {
                            this.add_opencode_environment(environment.clone(), cx);
                        })),
                );
            }
            panel = panel.child(line);
        }
        panel
    }

    /// Per-account configuration modal body: rename, widget-bar
    /// visibility, alert mode, and removal for one account.
    pub(super) fn configure_account_modal(
        &self,
        provider: ProviderId,
        account_id: &str,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let t = self.tokens();
        let configured = configured_panel_snapshots(&self.snapshots);
        let snap = configured
            .iter()
            .find(|s| s.provider == provider && s.account_id == account_id)?;
        let siblings: Vec<&ProviderSnapshot> = configured
            .iter()
            .filter(|s| s.provider == provider)
            .collect();
        let acct_index = siblings
            .iter()
            .position(|s| s.account_id == account_id)
            .unwrap_or(0);
        let account_chip: Option<String> =
            if siblings.len() > 1 {
                Some(snap.account_label.clone().unwrap_or_else(|| {
                    format!("{} {}", self.t("settings.account"), acct_index + 1)
                }))
            } else {
                snap.account_label.clone()
            };
        let account_badge: Option<String> = match snap.auth_method.as_deref() {
            Some("oauth") => Some(self.t("settings.authBadgeOauth")),
            Some("key") => Some(self.t("settings.authBadgeKey")),
            Some("local") => Some(self.t("settings.authBadgeLocal")),
            _ => None,
        };
        let mut name_row = div()
            .flex()
            .items_center()
            .gap_2()
            .child(crate::panel::provider_icon(provider, t.text))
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
        let hidden = current_settings(&self.state)
            .provider_accounts
            .iter()
            .any(|a| a.provider == provider.vault_id() && a.id == account_id && a.widget_hidden);
        let is_confirming = self.confirming_remove == Some((provider, account_id.to_string()));
        let acc_rename = account_id.to_string();
        let acc_remove = account_id.to_string();
        let mut body = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(name_row)
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(t.text_dim))
                    .child(self.detail_text(snap)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_sm().child(self.t("settings.rename")))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(Input::new(&self.rename_input).flex_1().bg(rgb(t.bar_track)))
                            .child(
                                Button::new("rename-save-modal")
                                    .label(self.t("settings.save"))
                                    .compact()
                                    .primary()
                                    .on_click(cx.listener(move |this, _e, _w, cx| {
                                        let raw =
                                            this.rename_input.read(cx).value().trim().to_string();
                                        let label = if raw.is_empty() { None } else { Some(raw) };
                                        this.register_account(
                                            provider,
                                            &acc_rename,
                                            LabelUpdate::Set(label),
                                            cx,
                                        );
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
                    .child(div().text_sm().child(self.t("settings.widgetVisible")))
                    .child(
                        gpui_component::switch::Switch::new(SharedString::from(format!(
                            "toggle-widget-visible-{}-{account_id}",
                            provider.vault_id()
                        )))
                        .checked(!hidden)
                        .on_click(cx.listener({
                            let acc_vis = account_id.to_string();
                            move |this, checked: &bool, _w, cx| {
                                this.set_account_widget_hidden(provider, &acc_vis, !*checked, cx)
                            }
                        })),
                    ),
            )
            .child(self.alert_mode_row(provider, cx));
        if is_confirming {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel-remove-modal")
                            .label(self.t("auth.cancel"))
                            .compact()
                            .secondary()
                            .on_click(cx.listener(|this, _e, _w, cx| {
                                this.confirming_remove = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("confirm-remove-modal")
                            .label(self.t("settings.confirmRemove"))
                            .compact()
                            .primary()
                            .on_click(cx.listener(move |this, _e, _w, cx| {
                                this.remove_provider(provider, &acc_remove, cx)
                            })),
                    ),
            );
        } else {
            let acc_arm = account_id.to_string();
            body = body.child(
                div().flex().justify_end().child(
                    Button::new("remove-modal")
                        .label(self.t("settings.remove"))
                        .compact()
                        .secondary()
                        .on_click(cx.listener(move |this, _e, _w, cx| {
                            this.confirming_remove = Some((provider, acc_arm.clone()));
                            cx.notify();
                        })),
                ),
            );
        }
        Some(body)
    }
}

#[cfg(test)]
mod tests {
    use super::ordered_configured_snapshots;
    use core::{ProviderId, ProviderSnapshot, SnapshotStatus};

    fn snap(
        provider: ProviderId,
        account_id: &str,
        label: Option<&str>,
        status: SnapshotStatus,
    ) -> ProviderSnapshot {
        ProviderSnapshot {
            provider,
            account_id: account_id.to_string(),
            account_label: label.map(str::to_string),
            auth_method: Some("oauth".into()),
            plan: None,
            windows: vec![],
            balances: vec![],
            status,
            fetched_at_unix: 0,
            stale: false,
            detail: None,
            detail_value: None,
        }
    }

    fn meta(provider: &str, id: &str, label: Option<&str>) -> super::AccountMeta {
        super::AccountMeta {
            provider: provider.to_string(),
            id: id.to_string(),
            label: label.map(str::to_string),
            widget_hidden: false,
        }
    }

    fn keys(snaps: &[ProviderSnapshot]) -> Vec<(ProviderId, String)> {
        snaps
            .iter()
            .map(|s| (s.provider, s.account_id.clone()))
            .collect()
    }

    #[test]
    fn accounts_pane_order_follows_registry_not_stale_snapshot_order() {
        // Registry (user) order after moving Salema up:
        // Kimi, OpenCode, Salema (antigravity default), Hitsu (antigravity acc).
        let settings = service::AppSettings {
            provider_accounts: vec![
                meta("kimi", "default", None),
                meta("opencode", "acc-oc", Some("OpenCode · WSL · Ubuntu")),
                meta("antigravity", "default", Some("Salema")),
                meta("antigravity", "acc-hitsu", Some("Hitsu")),
            ],
            ..Default::default()
        };
        // Stale snapshot order (pre-move fetch / coalesced cache):
        // antigravity accounts first (Hitsu before Salema), then Kimi, OpenCode.
        let snaps = vec![
            snap(
                ProviderId::Antigravity,
                "acc-hitsu",
                Some("Hitsu"),
                SnapshotStatus::Ok,
            ),
            snap(
                ProviderId::Antigravity,
                "default",
                Some("Salema"),
                SnapshotStatus::Ok,
            ),
            snap(ProviderId::Kimi, "default", None, SnapshotStatus::Ok),
            snap(
                ProviderId::OpenCode,
                "acc-oc",
                Some("OpenCode · WSL · Ubuntu"),
                SnapshotStatus::Ok,
            ),
            snap(
                ProviderId::Claude,
                "default",
                None,
                SnapshotStatus::AuthRequired,
            ),
        ];
        let ordered = ordered_configured_snapshots(&snaps, &settings);
        assert_eq!(
            keys(&ordered),
            vec![
                (ProviderId::Kimi, "default".to_string()),
                (ProviderId::OpenCode, "acc-oc".to_string()),
                (ProviderId::Antigravity, "default".to_string()),
                (ProviderId::Antigravity, "acc-hitsu".to_string()),
            ]
        );
    }

    #[test]
    fn accounts_pane_order_appends_implicit_default_after_registered() {
        let settings = service::AppSettings {
            provider_accounts: vec![meta("kimi", "default", None)],
            ..Default::default()
        };
        let snaps = vec![
            snap(ProviderId::OpenCode, "default", None, SnapshotStatus::Ok),
            snap(ProviderId::Kimi, "default", None, SnapshotStatus::Ok),
        ];
        let ordered = ordered_configured_snapshots(&snaps, &settings);
        assert_eq!(
            keys(&ordered),
            vec![
                (ProviderId::Kimi, "default".to_string()),
                (ProviderId::OpenCode, "default".to_string()),
            ]
        );
    }
}
