//! Panel surface: provider cards with quota bars, the per-provider
//! detail pages (24h trend, 7-day bars, CSV export) and the painted
//! aurora background layer.

use super::i18n::Locales;
use super::shell::{toggle_settings_window, Shell};
use super::themes;
use crate::{config_dir, tokio_runtime};
use core::{
    configured_panel_snapshots, ProviderId, ProviderSnapshot, SnapshotStatus,
    CRITICAL_REMAINING_PERCENT,
};
use gpui::{
    div, px, rgb, App, AppContext, Context, Div, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Window,
};
use service::{compute_snapshots, current_settings};
use std::sync::Arc;

/// Panel inner width: 320px window − content padding − card padding.
const BAR_TRACK_PX: f32 = 320.0 - 24.0 - 24.0;

pub(crate) fn provider_icon(id: ProviderId) -> gpui::Img {
    // Brand marks are vendored SVGs (assets/providers/, same artwork the
    // Tauri shell inlined): decoded once via resvg, authored fills kept.
    // A fresh Arc<Image> per call would defeat the renderer's cache and
    // re-decode on every frame.
    static ANTIGRAVITY: std::sync::OnceLock<std::sync::Arc<gpui::Image>> =
        std::sync::OnceLock::new();
    static CLAUDE: std::sync::OnceLock<std::sync::Arc<gpui::Image>> = std::sync::OnceLock::new();
    static CODEX: std::sync::OnceLock<std::sync::Arc<gpui::Image>> = std::sync::OnceLock::new();
    static KIMI: std::sync::OnceLock<std::sync::Arc<gpui::Image>> = std::sync::OnceLock::new();
    let (bytes, cache): (&[u8], &std::sync::OnceLock<std::sync::Arc<gpui::Image>>) = match id {
        ProviderId::Antigravity => (
            include_bytes!("../assets/providers/antigravity.svg"),
            &ANTIGRAVITY,
        ),
        ProviderId::Claude => (include_bytes!("../assets/providers/claude.svg"), &CLAUDE),
        ProviderId::Codex => (include_bytes!("../assets/providers/codex.svg"), &CODEX),
        ProviderId::Kimi => (include_bytes!("../assets/providers/kimi.svg"), &KIMI),
    };
    let image = cache.get_or_init(|| {
        std::sync::Arc::new(gpui::Image::from_bytes(
            gpui::ImageFormat::Svg,
            bytes.to_vec(),
        ))
    });
    gpui::img(gpui::ImageSource::Image(image.clone()))
        .w(px(16.0))
        .h(px(16.0))
}

/// Monochrome Material UI icons vendored in `assets/icons/` (Apache-2.0,
/// see NOTICE.md), painted via GPUI's tintable `svg()` element.
#[derive(Clone, Copy)]
pub(crate) enum MaterialIcon {
    Close,
    Minimize,
    Maximize,
    Accounts,
    Palette,
    Settings,
}

pub(crate) fn material_icon(icon: MaterialIcon, size: f32, color: u32) -> gpui::Svg {
    let bytes: &[u8] = match icon {
        MaterialIcon::Close => include_bytes!("../assets/icons/close.svg"),
        MaterialIcon::Minimize => include_bytes!("../assets/icons/minimize.svg"),
        MaterialIcon::Maximize => include_bytes!("../assets/icons/maximize.svg"),
        MaterialIcon::Accounts => include_bytes!("../assets/icons/accounts.svg"),
        MaterialIcon::Palette => include_bytes!("../assets/icons/palette.svg"),
        MaterialIcon::Settings => include_bytes!("../assets/icons/settings.svg"),
    };
    gpui::svg()
        .data(bytes)
        .w(px(size))
        .h(px(size))
        .text_color(rgb(color))
}

pub(crate) struct PanelView {
    /// Raw snapshots; the canonical configured-only + alphabetical rule
    /// (`configured_panel_snapshots`, core) is applied at render time.
    pub(crate) snapshots: Vec<ProviderSnapshot>,
    shell: Arc<Shell>,
    pub(crate) lang: String,
    locales: Locales,
    detail: Option<ProviderId>,
    message: Option<String>,
    content_scroll: gpui::ScrollHandle,
}

impl PanelView {
    fn card(&self, snap: &ProviderSnapshot, cx: &mut Context<Self>) -> impl IntoElement {
        let t = crate::themes::theme_tokens(&current_settings(&self.shell.service).theme);
        let critical = snap.is_critical(CRITICAL_REMAINING_PERCENT);
        let provider = snap.provider;
        let mut card = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(rgb(t.surface))
            .border_1()
            .border_color(rgb(if critical { t.critical } else { t.surface_edge }))
            .rounded_md()
            .shadow(vec![gpui::BoxShadow {
                color: {
                    let mut c = rgb(0x000000);
                    c.a = 0.35;
                    c.into()
                },
                offset: gpui::point(px(0.), px(2.)),
                blur_radius: px(8.),
                spread_radius: px(0.),
                inset: false,
            }])
            .id(SharedString::from(format!("card-{}", provider.vault_id())))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _e, _w, cx| {
                this.detail = Some(provider);
                this.message = None;
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(provider_icon(provider))
                            .child(div().text_base().child(provider.display_name().to_string())),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(t.text_dim))
                            .child(snap.plan.clone().unwrap_or_default()),
                    ),
            );

        for window in &snap.windows {
            let remaining = window.remaining_percent();
            let fill = if remaining < CRITICAL_REMAINING_PERCENT {
                t.critical
            } else {
                t.accent
            };
            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_sm()
                            .child(div().child(self.window_label(window)))
                            .child(div().child(format!("{remaining:.0}%"))),
                    )
                    .child(
                        div()
                            .w(px(BAR_TRACK_PX))
                            .h(px(12.0))
                            .rounded_full()
                            .bg(rgb(t.bar_track))
                            .child(
                                div()
                                    .h_full()
                                    .w(px(BAR_TRACK_PX * (remaining / 100.0) as f32))
                                    .rounded_full()
                                    .bg(rgb(fill)),
                            ),
                    ),
            );
        }

        for balance in &snap.balances {
            card = card.child(div().text_sm().text_color(rgb(t.text_dim)).child(format!(
                "{}: {} {}",
                balance.label, balance.amount, balance.currency
            )));
        }

        // `detail` may carry an i18n key (translated via the shared
        // locales); expired-session copy is user-facing, never a secret.
        if !matches!(snap.status, SnapshotStatus::Ok) {
            if let Some(detail) = &snap.detail {
                let text = if detail.starts_with("detail.") {
                    self.locales.t(&self.lang, detail)
                } else {
                    detail.clone()
                };
                card = card.child(div().text_sm().text_color(rgb(t.text_dim)).child(text));
            }
        }
        card
    }

    fn window_label(&self, window: &core::QuotaWindow) -> String {
        if window.label.contains('.') {
            self.locales.t(&self.lang, &window.label)
        } else {
            window.label.clone()
        }
    }

    fn detail_view(&self, snap: &ProviderSnapshot, cx: &mut Context<Self>) -> Div {
        let t = crate::themes::theme_tokens(&current_settings(&self.shell.service).theme);
        let provider = snap.provider;
        let samples: Vec<core::history::UsageSample> = self
            .shell
            .service
            .history
            .lock()
            .map(|h| h.clone())
            .unwrap_or_default();
        let now = service::now_unix();
        let mut pane = div().flex().flex_col().gap_3();

        pane = pane.child(
            div()
                .id(SharedString::from("detail-back"))
                .px_2()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .hover(move |s| s.bg(rgb(t.surface_edge)))
                .on_click(cx.listener(|this, _e, _w, cx| {
                    this.detail = None;
                    cx.notify();
                }))
                .child(
                    div()
                        .text_sm()
                        .child(self.locales.t(&self.lang, "nav.back")),
                ),
        );
        pane = pane.child(self.card(snap, cx));

        // 24h trend: short (5h/session) + long (7d/week) windows.
        let is_long = |w: &core::QuotaWindow| {
            (w.window_seconds.unwrap_or(0) >= 604_800)
                || format!("{} {}", w.id, w.label)
                    .to_lowercase()
                    .contains("7d")
                || format!("{} {}", w.id, w.label)
                    .to_lowercase()
                    .contains("week")
        };
        let is_short = |w: &core::QuotaWindow| {
            w.window_seconds == Some(18_000)
                || format!("{} {}", w.id, w.label)
                    .to_lowercase()
                    .contains("5h")
                || format!("{} {}", w.id, w.label)
                    .to_lowercase()
                    .contains("session")
        };
        let long = snap.windows.iter().find(|w| is_long(w));
        let short = snap
            .windows
            .iter()
            .find(|w| Some(w.id.as_str()) != long.map(|l| l.id.as_str()) && is_short(w));
        let picked: Vec<&core::QuotaWindow> = [short, long].into_iter().flatten().collect();
        let picked: Vec<&core::QuotaWindow> = if picked.is_empty() {
            snap.windows.iter().take(2).collect()
        } else {
            picked
        };
        let series: Vec<crate::charts::Series> = picked
            .iter()
            .map(|w| crate::charts::Series {
                points: samples
                    .iter()
                    .filter(|s| {
                        s.provider == provider
                            && s.window_id == w.id
                            && s.sampled_at_unix >= now - 86_400
                    })
                    .map(|s| (s.sampled_at_unix, s.used_percent))
                    .collect(),
            })
            .collect();
        let has_data = series.iter().any(|s| s.points.len() >= 2);
        let chart_colors = [t.accent, t.warn, t.accent_2];
        let mut trend = div()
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
                    .text_base()
                    .child(self.locales.t(&self.lang, "stats.title")),
            );
        if has_data {
            let mut legend = div().flex().gap_3();
            for (i, w) in picked.iter().enumerate() {
                legend = legend.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .w(px(8.0))
                                .h(px(8.0))
                                .rounded_full()
                                .bg(rgb(chart_colors[i % chart_colors.len()])),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(t.text_dim))
                                .child(self.window_label(w)),
                        ),
                );
            }
            trend = trend
                .child(
                    div()
                        .h(px(120.0))
                        .child(crate::charts::trend_chart(series, &chart_colors)),
                )
                .child(legend);
        } else {
            trend = trend.child(
                div()
                    .text_sm()
                    .text_color(rgb(t.text_dim))
                    .child(self.locales.t(&self.lang, "stats.notEnough")),
            );
        }
        pane = pane.child(trend);

        // Last-7-days usage change for the longest window (core daily_deltas).
        if let Some(primary) = snap
            .windows
            .iter()
            .max_by_key(|w| w.window_seconds.unwrap_or(0))
        {
            let deltas = core::history::daily_deltas(&samples, provider, &primary.id, now);
            let max_delta = deltas
                .iter()
                .map(|d| d.delta_percent)
                .fold(1.0f64, f64::max);
            let today_delta = deltas.last().map(|d| d.delta_percent).unwrap_or(0.0);
            let mut bars = div().flex().gap_2().justify_between();
            for (i, d) in deltas.iter().enumerate() {
                let is_today = i + 1 == deltas.len();
                let bar_h = (d.delta_percent / max_delta * 56.0).max(2.0) as f32;
                bars = bars.child(
                    div()
                        .w(px(36.0))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_1()
                        .child(div().text_xs().text_color(rgb(t.text_dim)).child(
                            if d.delta_percent > 0.0 {
                                format!("+{}", d.delta_percent.round() as i64)
                            } else {
                                "0".to_string()
                            },
                        ))
                        .child(
                            div().h(px(56.0)).flex().items_end().child(
                                div()
                                    .w(px(18.0))
                                    .h(px(bar_h))
                                    .rounded(px(2.0))
                                    .bg(rgb(if is_today { t.accent } else { t.text_dim })),
                            ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(t.text_dim))
                                .child(crate::charts::weekday_label(d.day_start_unix, &self.lang)),
                        ),
                );
            }
            let mut daily = div()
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
                        .justify_between()
                        .child(
                            div()
                                .text_base()
                                .child(self.locales.t(&self.lang, "stats.dailyTitle")),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(rgb(t.text_dim))
                                .child(self.window_label(primary)),
                        ),
                )
                .child(bars);
            if today_delta > 0.0 {
                daily = daily.child(div().text_sm().text_color(rgb(t.accent)).child(
                    self.locales.t_repl(
                        &self.lang,
                        "stats.todayChange",
                        &[("value", &format!("{}", today_delta.round() as i64))],
                    ),
                ));
            }
            pane = pane.child(daily);
        }

        // CSV export of this provider's samples (core writer).
        pane = pane.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .id(SharedString::from("detail-export"))
                        .px_3()
                        .py_1()
                        .rounded_md()
                        .cursor_pointer()
                        .bg(rgb(t.surface))
                        .border_1()
                        .border_color(rgb(t.surface_edge))
                        .hover(move |s| s.bg(rgb(t.surface_edge)))
                        .on_click(cx.listener(move |this, _e, _w, cx| {
                            let mut filtered: Vec<core::history::UsageSample> = this
                                .shell
                                .service
                                .history
                                .lock()
                                .map(|h| {
                                    h.iter()
                                        .filter(|s| s.provider == provider)
                                        .cloned()
                                        .collect()
                                })
                                .unwrap_or_default();
                            filtered.sort_by_key(|s| s.sampled_at_unix);
                            let csv = core::history::samples_to_csv(&filtered);
                            let path = config_dir()
                                .unwrap_or_default()
                                .join(format!("history-{}.csv", provider.vault_id()));
                            match std::fs::write(&path, csv) {
                                Ok(()) => this.message = Some(path.display().to_string()),
                                Err(_) => {
                                    this.message =
                                        Some(this.locales.t(&this.lang, "settings.configFailed"))
                                }
                            }
                            cx.notify();
                        }))
                        .child(
                            div()
                                .text_sm()
                                .child(self.locales.t(&self.lang, "stats.export")),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(t.text_dim))
                        .child(self.message.clone().unwrap_or_default()),
                ),
        );
        pane
    }
}

impl Render for PanelView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let render_started = std::time::Instant::now();
        let s = current_settings(&self.shell.service);
        window.set_rem_size(px(s.font_size));
        let theme_info = crate::themes::theme(&s.theme);
        let t = theme_info.tokens;
        let panel = configured_panel_snapshots(&self.snapshots);

        if self.detail.is_some() && !panel.iter().any(|s| Some(s.provider) == self.detail) {
            self.detail = None;
        }
        let detail_snap = self
            .detail
            .and_then(|pid| panel.iter().find(|s| s.provider == pid).cloned());
        let mut content = div()
            .id(SharedString::from("panel-content"))
            .flex()
            .flex_1()
            .flex_col()
            .gap_3()
            .p_3()
            .overflow_y_scroll()
            .track_scroll(&self.content_scroll);
        if let Some(snap) = &detail_snap {
            content = content.child(self.detail_view(snap, cx));
        } else if panel.is_empty() {
            // Honest empty state card (no providers configured yet).
            content = content.child(
                div()
                    .p_3()
                    .bg(rgb(t.surface))
                    .border_1()
                    .border_color(rgb(t.surface_edge))
                    .rounded_md()
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(t.text_dim))
                            .child(self.locales.t(&self.lang, "settings.providersEmpty")),
                    ),
            );
        } else {
            for snap in &panel {
                content = content.child(self.card(snap, cx));
            }
        }

        let mut dots = div().flex().gap_2().justify_center();
        dots = dots.child(
            div()
                .id(SharedString::from("dot-overview"))
                .w(px(8.0))
                .h(px(8.0))
                .rounded_full()
                .cursor_pointer()
                .bg(rgb(if self.detail.is_none() {
                    t.accent
                } else {
                    t.surface_edge
                }))
                .on_click(cx.listener(|this, _e, _w, cx| {
                    this.detail = None;
                    cx.notify();
                })),
        );
        for snap in &panel {
            let provider = snap.provider;
            let active = self.detail == Some(provider);
            dots = dots.child(
                div()
                    .id(SharedString::from(format!("dot-{}", provider.vault_id())))
                    .w(px(8.0))
                    .h(px(8.0))
                    .rounded_full()
                    .cursor_pointer()
                    .bg(rgb(if active { t.accent } else { t.surface_edge }))
                    .on_click(cx.listener(move |this, _e, _w, cx| {
                        this.detail = Some(provider);
                        this.message = None;
                        cx.notify();
                    })),
            );
        }

        use gpui_component::scroll::ScrollableElement;
        let content = if f32::from(self.content_scroll.max_offset().y) < 0.0 {
            content.vertical_scrollbar(&self.content_scroll)
        } else {
            content
        };

        let root = div()
            .size_full()
            .flex()
            .flex_col()
            .relative()
            // Always opaque: the scene canvas paints over this, and any
            // pixel it leaves (or a sky-less theme) must not show through.
            .bg(rgb(t.bg))
            .text_color(rgb(t.text))
            .font_family(SharedString::from(crate::themes::resolve_font_family(
                &s.font, false,
            )))
            .rounded(px(8.0))
            .overflow_hidden()
            .border_1()
            .border_color(rgb(t.surface_edge));
        let mut root = crate::themes::styled_text(root, &s);
        if theme_info.scene.is_some() {
            root = root.child(crate::backdrop::backdrop_canvas(
                "panel",
                theme_info.clone(),
                SharedString::from(crate::themes::resolve_font_family(
                    &current_settings(&self.shell.service).mono_font,
                    true,
                )),
            ));
        }
        let element = root
            .child(
                div()
                    .h(px(36.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .child(div().text_sm().child(format!(
                        "{} - {}",
                        self.locales.t(&self.lang, "app.title"),
                        self.locales.t(&self.lang, "nav.overview")
                    )))
                    .child(
                        div().flex().items_center().gap_1().child(
                            div()
                                .id(SharedString::from("open-settings"))
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(t.surface_edge)))
                                .on_click(cx.listener(|this, _event, _window, cx| {
                                    toggle_settings_window(cx, &this.shell);
                                }))
                                .child(material_icon(MaterialIcon::Settings, 14.0, t.text)),
                        ),
                    ),
            )
            .child(content)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .px_3()
                    .pb_2()
                    .child(dots)
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(t.text_dim))
                            .child(self.locales.t(&self.lang, "app.footer")),
                    ),
            );
        tracing::debug!(
            surface = "panel",
            ms = render_started.elapsed().as_millis() as u64,
            "render done"
        );
        element
    }
}

/// Whether the Settings window currently holds focus (counts as
/// "interacting with OmniBar" for panel auto-dismiss).
fn settings_window_active<C: gpui::AppContext>(cx: &mut C, shell: &Shell) -> bool {
    let Some(any) = shell.settings.lock().ok().and_then(|g| *g) else {
        return false;
    };
    let Some(handle) = any.downcast::<gpui_component::Root>() else {
        return false;
    };
    handle
        .update(cx, |_root, window, _cx| window.is_window_active())
        .unwrap_or(false)
}

pub(crate) fn panel_entity(
    window: &mut Window,
    cx: &mut App,
    shell: &Arc<Shell>,
) -> gpui::Entity<PanelView> {
    let panel_handle = window.window_handle().downcast::<gpui_component::Root>();
    let lang = current_settings(&shell.service).language;
    let view = cx.new(|_| PanelView {
        snapshots: shell
            .last_snapshots
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default(),
        shell: shell.clone(),
        lang,
        locales: Locales::load(),
        detail: None,
        message: None,
        content_scroll: gpui::ScrollHandle::new(),
    });
    let task_state = shell.service.clone();
    let anim_shell = shell.clone();
    view.update(cx, |_, cx| {
        cx.spawn(async move |this, cx| {
            let snaps = cx
                .background_executor()
                .spawn(async move { tokio_runtime().block_on(compute_snapshots(&task_state)) })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.snapshots = snaps;
                cx.notify();
            });
        })
        .detach();
        // Animation tick for painted scenes (aurora): no-op cost when the
        // active theme has no animated scene (checked per tick, cheap).
        // Also drives popup auto-dismiss: the panel closes itself once
        // focus has left OmniBar entirely (panel AND settings inactive),
        // like a tray popup. Interacting with the panel or Settings
        // (both OmniBar windows) keeps it open.
        cx.spawn(async move |this, cx| {
            let mut seen_active = false;
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(33))
                    .await;
                let mut should_close = false;
                if let Some(handle) = &panel_handle {
                    if let Ok(active) =
                        handle.update(cx, |_root, window, _cx| window.is_window_active())
                    {
                        if active {
                            seen_active = true;
                        } else if seen_active && !settings_window_active(cx, &anim_shell) {
                            should_close = true;
                        }
                    }
                }
                if should_close {
                    tracing::debug!("panel auto-dismiss: focus left OmniBar");
                    let shell_close = anim_shell.clone();
                    let _ = this.update(cx, |_view, cx| {
                        crate::shell::toggle_panel(cx, &shell_close, None)
                    });
                    break;
                }
                if this
                    .update(cx, |_view, cx| {
                        if themes::theme(&current_settings(&anim_shell.service).theme)
                            .scene
                            .is_some()
                        {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break; // view dropped (window closed): stop the tick
                }
            }
        })
        .detach();
    });
    view
}
