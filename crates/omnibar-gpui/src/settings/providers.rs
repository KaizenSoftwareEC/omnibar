//! Settings → Proveedores pane: configured rows, add-provider picker,
//! paste-key save/remove and browser/device login forms.

use super::*;

impl SettingsView {
    pub(super) fn providers_pane(&self, cx: &mut Context<Self>) -> Div {
        let mut pane = div().flex().flex_col().gap_3();
        let configured = configured_panel_snapshots(&self.snapshots);
        if configured.is_empty() {
            pane = pane.child(
                div()
                    .text_sm()
                    .text_color(rgb(TEXT_DIM))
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
                    .bg(rgb(SURFACE))
                    .border_1()
                    .border_color(rgb(SURFACE_EDGE))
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
                                    .text_color(rgb(TEXT_DIM))
                                    .child(self.detail_text(snap)),
                            ),
                    )
                    .child(btn(
                        cx,
                        format!("remove-{}", provider.vault_id()),
                        self.t("settings.remove"),
                        false,
                        move |this, cx| this.remove_provider(provider, cx),
                    )),
            );
        }

        pane = pane.child(btn(
            cx,
            "toggle-add".to_string(),
            self.t(if self.adding {
                "settings.hideUnconfigured"
            } else {
                "settings.addProvider"
            }),
            false,
            |this, cx| {
                this.adding = !this.adding;
                cx.notify();
            },
        ));

        if self.adding {
            let mut picker = div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_sm().child(self.t("settings.selectProvider")));
            let mut row = div().flex().flex_wrap().gap_2();
            for provider in ProviderId::all_ordered() {
                let active = self.selected == Some(provider);
                row = row.child(btn(
                    cx,
                    format!("pick-{}", provider.vault_id()),
                    provider.display_name().to_string(),
                    active,
                    move |this, cx| {
                        this.selected = Some(provider);
                        cx.notify();
                    },
                ));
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
                .bg(rgb(SURFACE))
                .border_1()
                .border_color(rgb(SURFACE_EDGE))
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
                                .text_color(rgb(TEXT_DIM))
                                .child(self.t(&method_key)),
                        ),
                )
                .child(div().flex().gap_2().child(self.secret.clone()).child(btn(
                    cx,
                    "save-secret".to_string(),
                    self.t("settings.save"),
                    true,
                    move |this, cx| this.save_secret(provider, cx),
                )))
                .child(div().flex().gap_2().child(btn(
                    cx,
                    "provider-login".to_string(),
                    self.t("auth.login"),
                    false,
                    move |this, cx| this.start_login(provider, cx),
                )));
            if provider == ProviderId::Claude {
                form = form
                    .child(div().text_sm().child(self.t("auth.pasteCode")))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(self.claude_code.clone())
                            .child(btn(
                                cx,
                                "claude-complete".to_string(),
                                self.t("auth.complete"),
                                true,
                                |this, cx| this.complete_claude(cx),
                            )),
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
                            .child(btn(
                                cx,
                                "login-cancel".to_string(),
                                self.t("auth.cancel"),
                                false,
                                move |this, cx| {
                                    let _ =
                                        cancel_login(&this.state, provider.vault_id().to_string());
                                    this.login_status = None;
                                    cx.notify();
                                },
                            )),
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
