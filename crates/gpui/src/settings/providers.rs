//! Settings → Proveedores pane: configured rows, add-provider picker,
//! paste-key save/remove and browser/device login forms.

use super::*;

impl SettingsView {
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
        for snap in &configured {
            let provider = snap.provider;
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
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(crate::panel::provider_icon(provider))
                                    .child(
                                        div()
                                            .text_base()
                                            .child(provider.display_name().to_string()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(t.text_dim))
                                    .child(self.detail_text(snap)),
                            ),
                    )
                    .child(
                        Button::new(SharedString::from(format!(
                            "remove-{}",
                            provider.vault_id()
                        )))
                        .label(self.t("settings.remove"))
                        .small()
                        .compact()
                        .secondary()
                        .on_click(cx.listener(
                            move |this, _event, _window, cx| this.remove_provider(provider, cx),
                        )),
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
                        .label(provider.display_name().to_string())
                        .small()
                        .compact();
                pick_btn = if active {
                    pick_btn.primary()
                } else {
                    pick_btn.secondary()
                };
                row = row.child(pick_btn.on_click(cx.listener(
                    move |this, _event, _window, cx| {
                        this.selected = Some(provider);
                        cx.notify();
                    },
                )));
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
                                        let _ = cancel_login(
                                            &this.state,
                                            provider.vault_id().to_string(),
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
