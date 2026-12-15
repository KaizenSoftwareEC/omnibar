//! Panel surface: provider cards with quota bars, the per-provider
//! detail pages (24h trend, 7-day bars) and the painted
//! aurora background layer.

use super::i18n::Locales;
use super::shell::{open_settings_add_account, toggle_settings_window, Shell};
use super::themes;
use crate::tokio_runtime;
use core::{configured_panel_snapshots, ProviderId, ProviderSnapshot, SnapshotStatus};
use gpui::{
    div, px, rgb, App, AppContext, Context, Div, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window,
};
use service::{compute_snapshots, current_settings};
use std::sync::Arc;

/// Panel inner width: 320px window − content padding − card padding.
const BAR_TRACK_PX: f32 = 320.0 - 24.0 - 24.0;
/// Panel window width; pager pages are exactly one window wide.
const PANEL_PAGE_W_PX: f32 = 320.0;

pub(crate) fn provider_icon(id: ProviderId, text_color: u32) -> gpui::AnyElement {
    // All provider SVGs share a 24x24 canvas with an 18-unit visible height
    // centered at y=12. Full-color brand marks use resvg via `img()` (cached
    // Arc<Image>); monochrome marks (Kimi's K, OpenCode) use GPUI's tintable
    // `svg()` alpha mask so `currentColor` follows the theme's text token
    // instead of baking to black on dark backgrounds.
    match id {
        ProviderId::Antigravity | ProviderId::Claude | ProviderId::Codex => {
            static ANTIGRAVITY: std::sync::OnceLock<std::sync::Arc<gpui::Image>> =
                std::sync::OnceLock::new();
            static CLAUDE: std::sync::OnceLock<std::sync::Arc<gpui::Image>> =
                std::sync::OnceLock::new();
            static CODEX: std::sync::OnceLock<std::sync::Arc<gpui::Image>> =
                std::sync::OnceLock::new();
            let (bytes, cache): (&[u8], &std::sync::OnceLock<std::sync::Arc<gpui::Image>>) =
                match id {
                    ProviderId::Antigravity => (
                        include_bytes!("../assets/providers/antigravity.svg"),
                        &ANTIGRAVITY,
                    ),
                    ProviderId::Claude => {
                        (include_bytes!("../assets/providers/claude.svg"), &CLAUDE)
                    }
                    ProviderId::Codex => (include_bytes!("../assets/providers/codex.svg"), &CODEX),
                    _ => unreachable!(),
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
                .into_any_element()
        }
        ProviderId::Kimi => div()
            .relative()
            .w(px(16.0))
            .h(px(16.0))
            .child(
                gpui::svg()
                    .data(include_bytes!("../assets/providers/kimi.svg"))
                    .size(px(16.0))
                    .text_color(rgb(text_color)),
            )
            .child(
                gpui::svg()
                    .data(include_bytes!("../assets/providers/kimi-dot.svg"))
                    .size(px(16.0))
                    .text_color(rgb(0x1783ff))
                    .absolute()
                    .left(px(0.0))
                    .top(px(0.0)),
            )
            .into_any_element(),
        ProviderId::OpenCode => gpui::svg()
            .data(include_bytes!("../assets/providers/opencode.svg"))
            .size(px(16.0))
            .text_color(rgb(text_color))
            .into_any_element(),
    }
}

/// Locale key for non-currency balance units (tokens / prompts).
fn balance_unit_key(currency: &str) -> Option<&'static str> {
    match currency {
        "tokens" => Some("balance.unitTokens"),
        "prompts" => Some("balance.unitPrompts"),
        _ => None,
    }
}

/// Presentational state for OpenCode's free-lane daily limit track.
/// Rendered with the exact quota-bar geometry without fabricating a
/// `QuotaWindow` (so history, pace and alerts never see fake percentages).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OpenCodeLimitBar {
    limited: bool,
    resets_at_unix: Option<i64>,
}

fn open_code_limit_bar(snap: &ProviderSnapshot) -> Option<OpenCodeLimitBar> {
    if snap.provider != ProviderId::OpenCode || !snap.windows.is_empty() {
        return None;
    }
    match snap.status {
        SnapshotStatus::RateLimited { .. } => Some(OpenCodeLimitBar {
            limited: true,
            resets_at_unix: snap.detail_value,
        }),
        SnapshotStatus::Ok | SnapshotStatus::Unavailable => Some(OpenCodeLimitBar {
            limited: false,
            resets_at_unix: None,
        }),
        _ => None,
    }
}

/// Compact display for large local token counters (e.g. `1.95M`, `43.2k`)
/// while leaving currency balances untouched.
fn format_balance_amount(amount: f64, currency: &str) -> String {
    if currency == "tokens" && amount.is_finite() && amount >= 10_000.0 {
        let (divisor, suffix) = if amount >= 1_000_000_000.0 {
            (1_000_000_000.0, "B")
        } else if amount >= 1_000_000.0 {
            (1_000_000.0, "M")
        } else {
            (1_000.0, "k")
        };
        let scaled = format!("{:.2}", amount / divisor);
        let trimmed = scaled.trim_end_matches('0').trim_end_matches('.');
        return format!("{trimmed}{suffix}");
    }
    format!("{amount}")
}

/// Short single-line axis tick for daily token bars (`482k`, `135M`, `1.2B`)
/// so values never wrap mid-number inside narrow bar columns.
fn format_chart_token_tick(tokens: u64) -> String {
    let n = tokens as f64;
    if tokens >= 10_000_000_000 {
        format!("{:.0}B", n / 1_000_000_000.0)
    } else if tokens >= 1_000_000_000 {
        format!("{:.1}B", n / 1_000_000_000.0)
    } else if tokens >= 1_000_000 {
        format!("{:.0}M", n / 1_000_000.0)
    } else if tokens >= 10_000 {
        format!("{:.0}k", n / 1_000.0)
    } else {
        format!("{tokens}")
    }
}

/// Pick the window shown by "Cambio de uso (7 días)": prefer weekly windows
/// over session/other, and among ties pick the one with real 7-day usage
/// (e.g. Antigravity's used Gemini weekly over an unused Claude/GPT weekly).
fn select_daily_window<'a>(
    windows: &[&'a core::QuotaWindow],
    samples: &[core::history::UsageSample],
    provider: ProviderId,
    account_id: &str,
    now: i64,
    utc_offset_secs: i32,
) -> Option<(&'a core::QuotaWindow, Vec<core::history::DayDelta>)> {
    let rank = |w: &core::QuotaWindow| match core::alerts::classify_window(&w.id, w.window_seconds)
    {
        core::alerts::WindowKind::Weekly => 2u8,
        core::alerts::WindowKind::Other => 1,
        core::alerts::WindowKind::Session => 0,
    };
    windows
        .iter()
        .map(|&w| {
            let deltas = core::history::daily_deltas_in_tz(
                samples,
                provider,
                account_id,
                &w.id,
                now,
                utc_offset_secs,
            );
            let total_cents: i64 = deltas
                .iter()
                .map(|d| (d.delta_percent * 100.0).round() as i64)
                .sum();
            (w, deltas, total_cents)
        })
        .max_by(|a, b| {
            (rank(a.0), a.2, std::cmp::Reverse(&a.0.id)).cmp(&(
                rank(b.0),
                b.2,
                std::cmp::Reverse(&b.0.id),
            ))
        })
        .map(|(w, deltas, _)| (w, deltas))
}

fn mix_bytes(h: &mut u64, bytes: &[u8]) {
    for b in bytes {
        *h ^= u64::from(*b);
        *h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

fn mix_u64(h: &mut u64, v: u64) {
    mix_bytes(h, &v.to_le_bytes());
}

/// Cheap deterministic fingerprint (FNV-1a style) of one account's samples:
/// any append, collapse, or value change flips it.
fn history_fingerprint(
    samples: &[core::history::UsageSample],
    provider: ProviderId,
    account_id: &str,
) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    mix_bytes(&mut h, provider.vault_id().as_bytes());
    mix_bytes(&mut h, account_id.as_bytes());
    let mut n = 0u64;
    for s in samples {
        if s.provider == provider && s.account_id == account_id {
            n += 1;
            mix_bytes(&mut h, s.window_id.as_bytes());
            mix_u64(&mut h, s.sampled_at_unix as u64);
            mix_u64(&mut h, s.used_percent.to_bits());
        }
    }
    mix_u64(&mut h, n);
    h
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DetailCacheKey {
    provider: ProviderId,
    account_id: String,
    hist_sig: u64,
    snap_sig: u64,
    settings_sig: u64,
    now_sec: i64,
    utc_offset_secs: i32,
}

fn detail_cache_key(
    snap: &ProviderSnapshot,
    settings: &service::AppSettings,
    hist_sig: u64,
    now_sec: i64,
    utc_offset_secs: i32,
) -> DetailCacheKey {
    let mut snap_sig = 0xcbf2_9ce4_8422_2325u64;
    mix_u64(&mut snap_sig, snap.fetched_at_unix as u64);
    for w in &snap.windows {
        mix_bytes(&mut snap_sig, w.id.as_bytes());
        mix_u64(&mut snap_sig, w.used_percent.to_bits());
        mix_u64(&mut snap_sig, w.resets_at_unix.unwrap_or(-1) as u64);
        mix_u64(&mut snap_sig, w.window_seconds.unwrap_or(0));
    }
    let mut settings_sig = 0xcbf2_9ce4_8422_2325u64;
    mix_u64(&mut settings_sig, u64::from(settings.widget_show_session));
    mix_u64(&mut settings_sig, u64::from(settings.widget_show_weekly));
    mix_u64(&mut settings_sig, u64::from(settings.widget_show_other));
    mix_u64(&mut settings_sig, u64::from(settings.minimal_mode));
    DetailCacheKey {
        provider: snap.provider,
        account_id: snap.account_id.clone(),
        hist_sig,
        snap_sig,
        settings_sig,
        now_sec,
        utc_offset_secs,
    }
}

/// Trend window ids (short first, then long; first two visible as fallback),
/// the same pick the detail trend chart has always made.
fn trend_window_ids(snap: &ProviderSnapshot, settings: &service::AppSettings) -> Vec<String> {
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
    let visible_windows: Vec<&core::QuotaWindow> = snap
        .windows
        .iter()
        .filter(|w| kind_visible(settings, w))
        .collect();
    let long = visible_windows.iter().find(|w| is_long(w)).copied();
    let short = visible_windows
        .iter()
        .find(|w| Some(w.id.as_str()) != long.map(|l| l.id.as_str()) && is_short(w))
        .copied();
    let picked: Vec<&core::QuotaWindow> = [short, long].into_iter().flatten().collect();
    let picked: Vec<&core::QuotaWindow> = if picked.is_empty() {
        visible_windows.iter().take(2).copied().collect()
    } else {
        picked
    };
    picked.iter().map(|w| w.id.clone()).collect()
}

/// Memoized history-derived computations for one detail page render.
#[derive(Clone)]
struct DetailCalcs {
    key: DetailCacheKey,
    pace: Vec<core::pace::PaceReport>,
    trend_window_ids: Vec<String>,
    trend_points: Vec<Vec<(i64, f64)>>,
    daily: Option<(String, Vec<core::history::DayDelta>)>,
}

/// Monochrome Material UI icons vendored in `assets/icons/` (Apache-2.0,
/// see NOTICE.md), painted via GPUI's tintable `svg()` element.
#[derive(Clone, Copy)]
pub(crate) enum MaterialIcon {
    ArrowBack,
    ArrowUp,
    ArrowDown,
    Close,
    Minimize,
    Maximize,
    Restore,
    Accounts,
    Palette,
    Settings,
    Check,
    Widgets,
}

pub(crate) fn material_icon(icon: MaterialIcon, size: f32, color: u32) -> gpui::Svg {
    let bytes: &[u8] = match icon {
        MaterialIcon::ArrowBack => include_bytes!("../assets/icons/arrow_back.svg"),
        MaterialIcon::ArrowUp => include_bytes!("../assets/icons/arrow_upward.svg"),
        MaterialIcon::ArrowDown => include_bytes!("../assets/icons/arrow_downward.svg"),
        MaterialIcon::Close => include_bytes!("../assets/icons/close.svg"),
        MaterialIcon::Minimize => include_bytes!("../assets/icons/minimize.svg"),
        MaterialIcon::Maximize => include_bytes!("../assets/icons/maximize.svg"),
        MaterialIcon::Restore => include_bytes!("../assets/icons/restore.svg"),
        MaterialIcon::Accounts => include_bytes!("../assets/icons/accounts.svg"),
        MaterialIcon::Palette => include_bytes!("../assets/icons/palette.svg"),
        MaterialIcon::Settings => include_bytes!("../assets/icons/settings.svg"),
        MaterialIcon::Check => include_bytes!("../assets/icons/check.svg"),
        MaterialIcon::Widgets => include_bytes!("../assets/icons/widgets.svg"),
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
    detail: Option<(ProviderId, String)>,
    message: Option<String>,
    content_scroll: gpui::ScrollHandle,
    /// Page last rendered, to reset scroll whenever the visible page
    /// changes (dots, swipe, keys, card click, back).
    page_seen: Option<Option<(ProviderId, String)>>,
    focus_handle: gpui::FocusHandle,
    pager_drag: Option<PagerDrag>,
    /// Set while a vertical grab-scroll is in flight so the release
    /// does not also fire the card click underneath the pointer.
    suppress_click: bool,
    /// Last rendered panel height (window-local px), updated in
    /// render; used to treat leaving the panel vertically mid-drag
    /// as a release.
    panel_height: f32,
    page_anim: Option<PageAnim>,
    /// Memoized pace/trend/daily computations for the open detail page,
    /// keyed by history fingerprint + snapshot + settings + second, so the
    /// 33 ms scene tick does not re-sort history or hold its lock per frame.
    detail_cache: std::cell::RefCell<Option<DetailCalcs>>,
}

/// In-flight horizontal pager drag: start point plus a smoothed
/// release velocity for the momentum projection in `swipe_page`.
struct PagerDrag {
    start_x: f32,
    last_x: f32,
    start_y: f32,
    last_y: f32,
    last_at: std::time::Instant,
    velocity_px_per_ms: f32,
    velocity_y_px_per_ms: f32,
    /// Axis lock for this gesture: once movement is clearly more
    /// vertical than horizontal, the drag grab-scrolls the content
    /// instead of paging sideways.
    vertical: bool,
    axis_locked: bool,
    /// Page where the gesture started. The swipe destination is
    /// computed from here, so a card click fired by the same gesture
    /// cannot compound with the paging (drag from overview across a
    /// card would otherwise open that card AND page from it).
    start_detail: Option<(ProviderId, String)>,
}

/// Release settle animation: the strip slides from the release offset
/// to its resting position (neighbor fully in when paging, current
/// page back when cancelled), then commits `target_detail`.
struct PageAnim {
    from_offset: f32,
    to_offset: f32,
    started_at: std::time::Instant,
    duration_ms: f32,
    neighbor_after: bool,
    neighbor_idx: Option<usize>,
    target_detail: Option<(ProviderId, String)>,
}

impl PageAnim {
    fn elapsed_ms(&self) -> f32 {
        self.started_at.elapsed().as_secs_f32() * 1000.0
    }
    fn finished(&self) -> bool {
        self.elapsed_ms() >= self.duration_ms
    }
}

#[derive(Clone, Copy, PartialEq)]
enum CardVariant {
    /// Overview, full detail.
    Detailed,
    /// Overview, denser cards (no plan/balances, tighter).
    Compact,
    /// Provider detail page card (minimal mode filters windows).
    Detail,
}

/// Drop shadow shared by panel cards (overview + detail sections).
pub(crate) fn card_shadow() -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color: {
            let mut c = rgb(0x000000);
            c.a = 0.35;
            c.into()
        },
        offset: gpui::point(px(0.), px(2.)),
        blur_radius: px(8.),
        spread_radius: px(0.),
        inset: false,
    }]
}

impl PanelView {
    fn card(
        &self,
        snap: &ProviderSnapshot,
        cx: &mut Context<Self>,
        variant: CardVariant,
        sibling_count: usize,
        sibling_index: usize,
    ) -> impl IntoElement {
        let settings = current_settings(&self.shell.service);
        let t = crate::themes::theme_tokens(&settings.theme);
        let alert_cfg = settings.alert_config();
        let compact = variant == CardVariant::Compact;
        let minimal_detail = variant == CardVariant::Detail && settings.minimal_mode;
        let provider = snap.provider;
        let shadow = if compact { vec![] } else { card_shadow() };
        let account_id_c = snap.account_id.clone();
        let mut card = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(rgb(t.surface))
            .border_1()
            .border_color(rgb(t.surface_edge))
            .rounded_md()
            .shadow(shadow)
            .id(SharedString::from(format!(
                "card-{}-{}",
                provider.vault_id(),
                snap.account_id
            )))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _e, _w, cx| {
                if this.suppress_click {
                    this.suppress_click = false;
                    return;
                }
                this.detail = Some((provider, account_id_c.clone()));
                this.message = None;
                cx.notify();
            }));
        if compact {
            card = card.p_2().gap_1();
        }
        let mut name_row = div()
            .flex()
            .items_center()
            .gap_1()
            .child(div().text_base().child(provider.display_name().to_string()));
        if sibling_count > 1 {
            let chip = snap.account_label.clone().unwrap_or_else(|| {
                format!(
                    "{} {}",
                    self.locales.t(&self.lang, "settings.account"),
                    sibling_index + 1
                )
            });
            name_row = name_row.child(div().text_xs().text_color(rgb(t.text_dim)).child(chip));
        }
        let mut header = div().flex().items_center().justify_between().child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(provider_icon(provider, t.text))
                .child(name_row),
        );
        // Right-side plan text: suppressed when it just repeats the
        // provider name already in the name row (Antigravity's plan
        // is literally "Antigravity").
        if !compact
            && !minimal_detail
            && snap
                .plan
                .as_deref()
                .is_some_and(|plan| plan != provider.display_name())
        {
            header = header.child(
                div()
                    .text_sm()
                    .text_color(rgb(t.text_dim))
                    .child(snap.plan.clone().unwrap_or_default()),
            );
        }
        card = card.child(header);

        let body = self.card_body(snap, &settings, &t, &alert_cfg, compact, minimal_detail);
        card.child(body)
    }

    /// Window bars + balances + status detail shared by plain account
    /// cards and by each account block inside a stacked provider card.
    fn card_body(
        &self,
        snap: &ProviderSnapshot,
        settings: &service::AppSettings,
        t: &themes::ThemeTokens,
        alert_cfg: &core::alerts::AlertConfig,
        compact: bool,
        minimal_detail: bool,
    ) -> Div {
        let provider = snap.provider;
        let mono = SharedString::from(crate::themes::resolve_font_family(
            &settings.mono_font,
            true,
        ));
        let window_threshold = |w: &core::QuotaWindow| {
            alert_cfg.threshold_for(
                provider,
                core::alerts::classify_window(&w.id, w.window_seconds),
            )
        };
        let bar_h = if compact { 8.0 } else { 12.0 };
        // Window bars + balances + status detail, shared by the plain
        // card and each account block of a stacked provider card.
        let mut body = div().flex().flex_col().gap_2();
        if compact {
            body = body.gap_1();
        }
        let visible: Vec<&core::QuotaWindow> = snap
            .windows
            .iter()
            .filter(|window| {
                kind_visible(settings, window)
                    && !(minimal_detail
                        && core::alerts::classify_window(&window.id, window.window_seconds)
                            == core::alerts::WindowKind::Other)
            })
            .collect();
        // Multi-model providers (Antigravity): label each model group
        // once as a subheader instead of repeating it on every bar.
        let mut distinct_groups: Vec<String> = Vec::new();
        for w in &visible {
            let g = window_group(&w.id);
            if !g.is_empty() && !distinct_groups.contains(&g) {
                distinct_groups.push(g);
            }
        }
        let multi_group = distinct_groups.len() > 1;
        let mut prev_group = String::new();
        for window in visible {
            let group = window_group(&window.id);
            if multi_group && !group.is_empty() && group != prev_group {
                body = body.child(
                    div()
                        .text_xs()
                        .text_color(rgb(t.text_dim))
                        .child(self.group_label(&group)),
                );
            }
            if !group.is_empty() {
                prev_group = group.clone();
            }
            let remaining = window.remaining_percent();
            let used = window.used_percent.clamp(0.0, 100.0);
            let shown_pct = if settings.bars_show_used {
                used
            } else {
                remaining
            };
            let threshold = window_threshold(window);
            let fill = if remaining <= 0.0 || threshold.is_some_and(|thr| remaining < thr) {
                t.critical
            } else {
                t.accent
            };
            let mut label_row = div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().child(self.short_window_label(window)));
            if let Some(reset) = self.reset_text(window, &settings) {
                label_row =
                    label_row.child(div().text_xs().text_color(rgb(t.text_dim)).child(reset));
            }
            let mut track = div()
                .w(px(BAR_TRACK_PX))
                .h(px(bar_h))
                .rounded_full()
                .bg(rgb(t.bar_track))
                .relative()
                .child(
                    div()
                        .h_full()
                        .w(px(BAR_TRACK_PX * (shown_pct / 100.0) as f32))
                        .rounded_full()
                        .bg(rgb(fill)),
                );
            if settings.show_threshold_markers {
                if let Some(thr) = threshold {
                    // In used-mode the breach boundary sits at 100-thr.
                    let marker_pct = if settings.bars_show_used {
                        100.0 - thr
                    } else {
                        thr
                    };
                    track = track.child(
                        div()
                            .absolute()
                            .left(px(
                                BAR_TRACK_PX * (marker_pct.clamp(0.0, 100.0) / 100.0) as f32
                            ))
                            .top(px(0.))
                            .w(px(2.))
                            .h_full()
                            .bg(rgb(t.critical)),
                    );
                }
            }
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_sm()
                            .child(label_row)
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .child(format!("{shown_pct:.0}%")),
                            ),
                    )
                    .child(track),
            );
        }

        let limit_bar = open_code_limit_bar(snap);
        if let Some(bar) = limit_bar.filter(|_| !compact) {
            let mut label_row = div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().child(self.locales.t(&self.lang, "panel.freeDailyLimit")));
            if bar.limited {
                if let Some(resets) = bar.resets_at_unix {
                    let caption = if settings.reset_format == "clock" {
                        self.locales.t_repl(
                            &self.lang,
                            "panel.resetAt",
                            &[("when", &clock_hhmm(resets))],
                        )
                    } else {
                        let diff = (resets - service::now_unix()).max(0);
                        self.locales.t_repl(
                            &self.lang,
                            "panel.resetIn",
                            &[("when", &countdown_text(diff))],
                        )
                    };
                    label_row =
                        label_row.child(div().text_xs().text_color(rgb(t.text_dim)).child(caption));
                }
            }
            let right_key = if bar.limited {
                "panel.freeLimitReached"
            } else {
                "panel.freeQuotaUnavailable"
            };
            let right_color = if bar.limited { t.critical } else { t.text_dim };
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_sm()
                            .child(label_row)
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_color(rgb(right_color))
                                    .child(self.locales.t(&self.lang, right_key)),
                            ),
                    )
                    .child(
                        div()
                            .w(px(BAR_TRACK_PX))
                            .h(px(bar_h))
                            .rounded_full()
                            .bg(rgb(t.bar_track))
                            .child(
                                div()
                                    .h_full()
                                    .w(px(if bar.limited { BAR_TRACK_PX } else { 0.0 }))
                                    .rounded_full()
                                    .bg(rgb(t.critical)),
                            ),
                    ),
            );
        }

        if settings.show_balances && !compact {
            for balance in &snap.balances {
                let label = if balance.label.starts_with("balance.") {
                    self.locales.t(&self.lang, &balance.label)
                } else {
                    balance.label.clone()
                };
                let unit = match balance_unit_key(&balance.currency) {
                    Some(key) => self.locales.t(&self.lang, key),
                    None => balance.currency.clone(),
                };
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_sm()
                        .child(div().text_color(rgb(t.text_dim)).child(label))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .font_family(mono.clone())
                                .child(format_balance_amount(balance.amount, &balance.currency))
                                .child(div().text_xs().text_color(rgb(t.text_dim)).child(unit)),
                        ),
                );
            }
        }

        // `detail` may carry an i18n key (translated via the shared
        // locales); expired-session copy is user-facing, never a secret.
        // OpenCode also shows its `Ok` hint when no Console session exists;
        // an active free-limit 429 is already conveyed by the limit bar.
        let show_detail = if limit_bar.is_some_and(|b| b.limited) {
            false
        } else {
            !matches!(snap.status, SnapshotStatus::Ok) || snap.provider == ProviderId::OpenCode
        };
        if !compact && show_detail {
            if let Some(detail) = &snap.detail {
                let text = if detail.starts_with("detail.") {
                    self.locales.t(&self.lang, detail)
                } else {
                    detail.clone()
                };
                body = body.child(div().text_xs().text_color(rgb(t.text_dim)).child(text));
            }
        }
        body
    }

    /// Stacked multi-account overview card: one provider card holding
    /// one block per account (chip + that account's bars). Clicking a
    /// block opens that account's detail page, like a plain card.
    fn stacked_provider_card(
        &self,
        provider: ProviderId,
        snaps: &[&ProviderSnapshot],
        cx: &mut Context<Self>,
        compact: bool,
    ) -> impl IntoElement {
        let settings = current_settings(&self.shell.service);
        let t = crate::themes::theme_tokens(&settings.theme);
        let alert_cfg = settings.alert_config();
        let shadow = if compact { vec![] } else { card_shadow() };
        let mut card = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(rgb(t.surface))
            .border_1()
            .border_color(rgb(t.surface_edge))
            .rounded_md()
            .shadow(shadow)
            .id(SharedString::from(format!(
                "stacked-{}",
                provider.vault_id()
            )));
        if compact {
            card = card.p_2().gap_1();
        }
        let mut header = div().flex().items_center().justify_between().child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(provider_icon(provider, t.text))
                .child(div().text_base().child(provider.display_name().to_string())),
        );
        if !compact {
            if let Some(plan) = snaps
                .first()
                .and_then(|s| s.plan.clone())
                .filter(|plan| plan != provider.display_name())
            {
                header = header.child(div().text_sm().text_color(rgb(t.text_dim)).child(plan));
            }
        }
        card = card.child(header);
        for (idx, snap) in snaps.iter().enumerate() {
            let account_id = snap.account_id.clone();
            let chip = snap.account_label.clone().unwrap_or_else(|| {
                format!(
                    "{} {}",
                    self.locales.t(&self.lang, "settings.account"),
                    idx + 1
                )
            });
            let block = div()
                .flex()
                .flex_col()
                .gap_1()
                .id(SharedString::from(format!(
                    "stack-{}-{account_id}",
                    provider.vault_id()
                )))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _e, _w, cx| {
                    this.detail = Some((provider, account_id.clone()));
                    this.message = None;
                    cx.notify();
                }))
                .child(div().text_sm().text_color(rgb(t.text_dim)).child(chip))
                .child(self.card_body(snap, &settings, &t, &alert_cfg, compact, false));
            card = card.child(block);
        }
        card
    }

    /// Localized reset caption for one window (countdown or clock per settings).
    fn reset_text(
        &self,
        window: &core::QuotaWindow,
        settings: &service::AppSettings,
    ) -> Option<String> {
        let resets = window.resets_at_unix?;
        if settings.reset_format == "clock" {
            Some(self.locales.t_repl(
                &self.lang,
                "panel.resetAt",
                &[("when", &clock_hhmm(resets))],
            ))
        } else {
            let diff = (resets - service::now_unix()).max(0);
            Some(self.locales.t_repl(
                &self.lang,
                "panel.resetIn",
                &[("when", &countdown_text(diff))],
            ))
        }
    }

    fn window_label(&self, window: &core::QuotaWindow) -> String {
        if window.label.contains('.') {
            self.locales.t(&self.lang, &window.label)
        } else {
            window.label.clone()
        }
    }

    /// Card label for a window: the generic short kind ("5 horas",
    /// "7 días") shared by every provider, keeping a scoped model
    /// suffix when the raw label carries one ("7 días · Sonnet").
    /// Kinds without a short form keep their full label.
    fn short_window_label(&self, window: &core::QuotaWindow) -> String {
        let Some(key) = short_kind_key(window) else {
            return self.window_label(window);
        };
        let base = self.locales.t(&self.lang, key);
        if window.label.starts_with("window.") {
            if let Some(suffix) = window.label.split(" · ").nth(1) {
                let suffix = suffix.trim();
                if !suffix.is_empty() {
                    return format!("{base} · {suffix}");
                }
            }
        }
        base
    }

    /// Display name for a model group (short localized form when known).
    fn group_label(&self, group: &str) -> String {
        match group_label_key(group) {
            Some(key) => self.locales.t(&self.lang, key),
            None => group.to_string(),
        }
    }

    /// Advance the visible page: overview -> first provider -> ... -> overview.
    pub(crate) fn cycle_next(&mut self, cx: &mut Context<Self>) {
        self.cycle_page(cx, true);
    }

    /// Finish an in-flight pager drag at `end_x` (window-local):
    /// pages according to `swipe_page`, anchored at the gesture start.
    /// Called on mouse-up and when the drag leaves the window (a
    /// release outside never reaches the panel, which would otherwise
    /// leave the slide strip frozen mid-gesture).
    /// Clamp a desired scroll offset to the valid range
    /// [-max_offset, 0]. GPUI's max_offset is the POSITIVE overflow
    /// amount (content - viewport, floored at 0; see div.rs
    /// scroll_max) — treating it as a negative bound inverted the
    /// clamp and panicked (min > max; see the PANIC line in
    /// omnibar.log). Non-finite inputs fall back to 0 (top).
    fn clamp_scroll_offset(handle: &gpui::ScrollHandle, raw: f32) -> f32 {
        // GPUI semantics (div.rs): max_offset is the POSITIVE overflow
        // amount (content_size - bounds_size, floored at 0); valid
        // offsets are [-max_offset, 0]. (The vertical-drag crash was
        // clamp(max_y, 0) with positive max_y: inverted bounds.)
        let max_y = f32::from(handle.max_offset().y);
        if !raw.is_finite() || !max_y.is_finite() {
            return 0.0;
        }
        raw.clamp(-max_y.max(0.0), 0.0)
    }

    fn finish_pager_drag(&mut self, end_x: f32, cx: &mut Context<Self>) {
        if let Ok(mut d) = self.shell.panel_dragging.lock() {
            *d = false;
        }
        let Some(drag) = self.pager_drag.take() else {
            return;
        };
        if drag.vertical {
            // Grab-scroll release: project the drag velocity (160ms)
            // onto the scroll offset, clamped to the valid range.
            let offset = self.content_scroll.offset();
            let next_y = Self::clamp_scroll_offset(
                &self.content_scroll,
                f32::from(offset.y) + drag.velocity_y_px_per_ms * 160.0,
            );
            self.content_scroll
                .set_offset(gpui::point(offset.x, px(next_y)));
            cx.notify();
            return;
        }
        let delta = end_x - drag.start_x;
        let panel = self.visible_panel_snapshots();
        if panel.is_empty() {
            return;
        }
        let current = drag.start_detail.as_ref().and_then(|(p, a)| {
            panel
                .iter()
                .position(|s| s.provider == *p && &s.account_id == a)
        });
        let step = swipe_page(delta, drag.velocity_px_per_ms);
        if delta.abs() <= 2.0 {
            // Sub-pixel release: no visible slide was in flight, so a
            // paging flick (velocity only) applies instantly.
            if step != 0 {
                self.page_from(&drag.start_detail, step, cx);
            }
            return;
        }
        // Animate the strip from the release offset to rest instead of
        // cutting straight to the target page.
        let (from_offset, neighbor_after) = swipe_preview(delta, PANEL_PAGE_W_PX);
        let peek_idx = page_after_step(panel.len(), current, if neighbor_after { 1 } else { -1 });
        let (target_idx, to_offset) = if step != 0 {
            (
                page_after_step(panel.len(), current, step),
                if neighbor_after {
                    -PANEL_PAGE_W_PX
                } else {
                    0.0
                },
            )
        } else {
            (
                current,
                if neighbor_after {
                    0.0
                } else {
                    -PANEL_PAGE_W_PX
                },
            )
        };
        let target_detail = target_idx.map(|i| (panel[i].provider, panel[i].account_id.clone()));
        self.page_anim = Some(PageAnim {
            from_offset,
            to_offset,
            started_at: std::time::Instant::now(),
            duration_ms: anim_duration_ms(from_offset, to_offset),
            neighbor_after,
            neighbor_idx: peek_idx,
            target_detail,
        });
        // Frame ticker: repaint until the animation commits in render.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(16))
                .await;
            let alive = this
                .update(cx, |view, cx| {
                    if view.page_anim.is_some() {
                        cx.notify();
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
            if !alive {
                break;
            }
        })
        .detach();
    }

    /// Snapshots visible in the panel: configured accounts minus the
    /// per-account switches turned off (Settings → Cuentas). Hidden
    /// accounts keep their snapshots for settings/alerts; they just
    /// get no panel page (overview, dots, cycle, detail).
    fn visible_panel_snapshots(&self) -> Vec<ProviderSnapshot> {
        let settings = current_settings(&self.shell.service);
        configured_panel_snapshots(&self.snapshots)
            .into_iter()
            .filter(|snap| !settings.is_widget_hidden(snap.provider, &snap.account_id))
            .collect()
    }

    fn cycle_page(&mut self, cx: &mut Context<Self>, forward: bool) {
        let base = self.detail.clone();
        self.page_from(&base, if forward { 1 } else { -1 }, cx);
    }

    /// Move to the page `step` away from `base` (+1 next, -1 previous).
    fn page_from(
        &mut self,
        base: &Option<(ProviderId, String)>,
        step: i32,
        cx: &mut Context<Self>,
    ) {
        let panel = self.visible_panel_snapshots();
        if panel.is_empty() {
            self.detail = None;
            cx.notify();
            return;
        }
        let current = base.as_ref().and_then(|(p, a)| {
            panel
                .iter()
                .position(|s| s.provider == *p && &s.account_id == a)
        });
        self.detail = page_after_step(panel.len(), current, step)
            .map(|i| (panel[i].provider, panel[i].account_id.clone()));
        self.message = None;
        cx.notify();
    }

    /// Page contents for one pager page: the account detail when
    /// `detail_snap` is set, otherwise the overview (or the honest
    /// empty state when nothing is configured).
    fn page_body(
        &self,
        detail_snap: Option<&ProviderSnapshot>,
        panel: &[ProviderSnapshot],
        s: &service::AppSettings,
        t: &themes::ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut body = div().flex().flex_col().gap_3();
        if let Some(snap) = detail_snap {
            body = body.child(self.detail_view(snap, cx));
        } else if panel.is_empty() {
            // Honest empty state card (no providers configured yet).
            body = body.child(
                div()
                    .p_3()
                    .bg(rgb(t.surface))
                    .border_1()
                    .border_color(rgb(t.surface_edge))
                    .rounded_md()
                    .shadow(card_shadow())
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(t.text_dim))
                            .child(self.locales.t(&self.lang, "settings.providersEmpty")),
                    ),
            );
        } else {
            let variant = if s.overview_layout == "compact" {
                CardVariant::Compact
            } else {
                CardVariant::Detailed
            };
            if s.multi_account_layout == "stacked" {
                // One card per provider group (the max counts groups in
                // this layout); single-account providers keep plain cards.
                for (provider, idxs) in provider_groups(&panel)
                    .into_iter()
                    .take(s.overview_max_providers as usize)
                {
                    if idxs.len() == 1 {
                        body = body.child(self.card(&panel[idxs[0]], cx, variant, 1, 0));
                    } else {
                        let snaps: Vec<&ProviderSnapshot> =
                            idxs.iter().map(|&i| &panel[i]).collect();
                        body = body.child(self.stacked_provider_card(
                            provider,
                            &snaps,
                            cx,
                            variant == CardVariant::Compact,
                        ));
                    }
                }
            } else {
                let mut sibling_counts: std::collections::HashMap<ProviderId, usize> =
                    Default::default();
                for x in panel {
                    *sibling_counts.entry(x.provider).or_insert(0) += 1;
                }
                let mut sibling_seen: std::collections::HashMap<ProviderId, usize> =
                    Default::default();
                for snap in panel.iter().take(s.overview_max_providers as usize) {
                    let sibling_index = {
                        let e = sibling_seen.entry(snap.provider).or_insert(0);
                        let i = *e;
                        *e += 1;
                        i
                    };
                    body = body.child(self.card(
                        snap,
                        cx,
                        variant,
                        sibling_counts[&snap.provider],
                        sibling_index,
                    ));
                }
            }
        }

        body
    }

    /// The pager content strip: the current page, plus — while a
    /// horizontal drag is in flight — the neighboring page sliding in
    /// from the side the gesture is heading to. At rest it is exactly
    /// the previous single-page scroll container.
    fn page_strip(
        &self,
        panel: &[ProviderSnapshot],
        detail_snap: Option<&ProviderSnapshot>,
        current_idx: Option<usize>,
        s: &service::AppSettings,
        t: &themes::ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Div {
        use gpui_component::scroll::ScrollableElement;
        let make_container = |body: Div, scrollable: bool| {
            // Stateful from the start (the .id() conversion) so the
            // scrollable variant's scrollbar wrapper keeps one type.
            let mut container = div()
                .id(SharedString::from(if scrollable {
                    "panel-content"
                } else {
                    "panel-content-preview"
                }))
                .w(px(PANEL_PAGE_W_PX))
                .flex_none()
                .h_full()
                .flex()
                .flex_col()
                .gap_3()
                .p_3();
            if scrollable {
                container = container
                    .overflow_y_scroll()
                    .track_scroll(&self.content_scroll);
                if f32::from(self.content_scroll.max_offset().y) < 0.0 {
                    container = container.vertical_scrollbar(&self.content_scroll);
                }
            }
            container.child(body)
        };
        let cur_body = self.page_body(detail_snap, panel, s, t, cx);
        let drag_delta = self
            .pager_drag
            .as_ref()
            .map(|d| {
                if d.vertical {
                    0.0
                } else {
                    d.last_x - d.start_x
                }
            })
            .unwrap_or(0.0);
        // Live preview source: an in-flight drag follows the pointer;
        // after release the settle animation plays the same strip
        // from the release offset to rest.
        let preview: Option<(f32, bool, Option<&ProviderSnapshot>)> =
            if drag_delta.abs() > 2.0 && !panel.is_empty() {
                let (offset, neighbor_after) = swipe_preview(drag_delta, PANEL_PAGE_W_PX);
                let step = if neighbor_after { 1 } else { -1 };
                Some((
                    offset,
                    neighbor_after,
                    page_after_step(panel.len(), current_idx, step).map(|i| &panel[i]),
                ))
            } else if let Some(anim) = &self.page_anim {
                Some((
                    anim_offset(
                        anim.from_offset,
                        anim.to_offset,
                        anim.elapsed_ms(),
                        anim.duration_ms,
                    ),
                    anim.neighbor_after,
                    anim.neighbor_idx.and_then(|i| panel.get(i)),
                ))
            } else {
                None
            };
        let mut strip = div().flex_1().relative().overflow_hidden();
        if let Some((offset, neighbor_after, neighbor_snap)) = preview {
            let neighbor_body = self.page_body(neighbor_snap, panel, s, t, cx);
            let cur = make_container(cur_body, true);
            let neighbor = make_container(neighbor_body, false);
            let row = div().flex().flex_row().relative().left(px(offset)).h_full();
            strip = if neighbor_after {
                strip.child(row.child(cur).child(neighbor))
            } else {
                strip.child(row.child(neighbor).child(cur))
            };
        } else {
            strip = strip.child(make_container(cur_body, true));
        }
        strip
    }

    /// Pace/trend/daily computations for the detail page, memoized per
    /// (history fingerprint, snapshot, settings, second, tz offset). The
    /// history lock is held only to fingerprint and, on a miss, clone this
    /// account's samples; every sort happens after it is released.
    fn detail_calcs(
        &self,
        snap: &ProviderSnapshot,
        settings: &service::AppSettings,
        now: i64,
    ) -> DetailCalcs {
        let utc_offset_secs = service::local_utc_offset_secs(now);
        enum Outcome {
            Hit(DetailCalcs),
            Miss(Vec<core::history::UsageSample>),
        }
        let (key, outcome) = {
            let empty: Vec<core::history::UsageSample> = Vec::new();
            let guard = self.shell.service.history.lock();
            let samples: &[core::history::UsageSample] = match &guard {
                Ok(h) => h,
                Err(_) => &empty,
            };
            let hist_sig = history_fingerprint(samples, snap.provider, &snap.account_id);
            let key = detail_cache_key(snap, settings, hist_sig, now, utc_offset_secs);
            let hit = self
                .detail_cache
                .borrow()
                .as_ref()
                .filter(|c| c.key == key)
                .cloned();
            let outcome = match hit {
                Some(c) => Outcome::Hit(c),
                None => Outcome::Miss(
                    samples
                        .iter()
                        .filter(|s| s.provider == snap.provider && s.account_id == snap.account_id)
                        .cloned()
                        .collect(),
                ),
            };
            (key, outcome)
        };
        match outcome {
            Outcome::Hit(c) => c,
            Outcome::Miss(relevant) => {
                let pace = core::pace::compute_pace_in_tz(snap, &relevant, now, utc_offset_secs);
                let daily_windows: Vec<&core::QuotaWindow> = snap
                    .windows
                    .iter()
                    .filter(|w| kind_visible(settings, w))
                    .collect();
                let daily = select_daily_window(
                    &daily_windows,
                    &relevant,
                    snap.provider,
                    &snap.account_id,
                    now,
                    utc_offset_secs,
                )
                .map(|(w, d)| (w.id.clone(), d));
                let trend_ids = trend_window_ids(snap, settings);
                let trend_points: Vec<Vec<(i64, f64)>> = trend_ids
                    .iter()
                    .map(|wid| {
                        relevant
                            .iter()
                            .filter(|s| &s.window_id == wid && s.sampled_at_unix >= now - 86_400)
                            .map(|s| (s.sampled_at_unix, s.used_percent))
                            .collect()
                    })
                    .collect();
                let calcs = DetailCalcs {
                    key,
                    pace,
                    trend_window_ids: trend_ids,
                    trend_points,
                    daily,
                };
                *self.detail_cache.borrow_mut() = Some(calcs.clone());
                calcs
            }
        }
    }

    fn detail_view(&self, snap: &ProviderSnapshot, cx: &mut Context<Self>) -> Div {
        let settings = current_settings(&self.shell.service);
        let t = crate::themes::theme_tokens(&settings.theme);
        let provider = snap.provider;
        let mono = SharedString::from(crate::themes::resolve_font_family(
            &settings.mono_font,
            true,
        ));
        let now = service::now_unix();
        // Pace/trend/daily come from `detail_calcs`: the history lock is
        // held only inside it (fingerprint + miss clone), never across the
        // whole render or the 33 ms scene repaints.
        let calcs = self.detail_calcs(snap, &settings, now);
        let mut pane = div().flex().flex_col().gap_3();

        // Back navigation lives in the header (icon next to the gear);
        // this page intentionally starts straight at the account card.
        let all_snaps = self.visible_panel_snapshots();
        let siblings: Vec<&ProviderSnapshot> = all_snaps
            .iter()
            .filter(|x| x.provider == provider)
            .collect();
        let sibling_index = siblings
            .iter()
            .position(|x| x.account_id == snap.account_id)
            .unwrap_or(0);
        pane = pane.child(self.card(snap, cx, CardVariant::Detail, siblings.len(), sibling_index));

        // Pace/burndown from sampled history (ROADMAP §7); hidden in minimal.
        if !settings.minimal_mode {
            let reports = &calcs.pace;
            let visible: Vec<&core::pace::PaceReport> = reports
                .iter()
                .filter(|r| {
                    r.state != core::pace::PaceState::Unknown
                        && snap
                            .windows
                            .iter()
                            .find(|w| w.id == r.window_id)
                            .map_or(true, |w| kind_visible(&settings, w))
                })
                .collect();
            if !visible.is_empty() {
                let mut pace_pane = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_3()
                    .bg(rgb(t.surface))
                    .border_1()
                    .border_color(rgb(t.surface_edge))
                    .rounded_md()
                    .shadow(card_shadow())
                    .child(
                        div()
                            .text_base()
                            .child(self.locales.t(&self.lang, "panel.paceTitle")),
                    );
                let mut pace_groups: Vec<String> = Vec::new();
                for w in &snap.windows {
                    let g = window_group(&w.id);
                    if !g.is_empty() && !pace_groups.contains(&g) {
                        pace_groups.push(g);
                    }
                }
                let pace_multi_group = pace_groups.len() > 1;
                for report in visible {
                    let label = snap
                        .windows
                        .iter()
                        .find(|w| w.id == report.window_id)
                        .map(|w| {
                            pace_window_label(
                                &self.short_window_label(w),
                                &self.group_label(&window_group(&w.id)),
                                pace_multi_group,
                            )
                        })
                        .unwrap_or_else(|| report.window_id.clone());
                    let line = pace_line(report, &label, &self.locales, &self.lang, now);
                    pace_pane = pace_pane.child(div().text_sm().child(line));
                }
                pane = pane.child(pace_pane);
            }
        }

        // 24h trend: short (5h/session) + long (7d/week) windows, from the
        // memoized detail calculations.
        let picked: Vec<&core::QuotaWindow> = calcs
            .trend_window_ids
            .iter()
            .filter_map(|id| snap.windows.iter().find(|w| &w.id == id))
            .collect();
        let series: Vec<crate::charts::Series> = calcs
            .trend_points
            .iter()
            .map(|points| crate::charts::Series {
                points: points.clone(),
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
            .shadow(card_shadow())
            .child(
                div()
                    .text_base()
                    .child(self.locales.t(&self.lang, "stats.title")),
            );
        if has_data {
            let mut legend_groups: Vec<String> = Vec::new();
            for w in &picked {
                let g = window_group(&w.id);
                if !g.is_empty() && !legend_groups.contains(&g) {
                    legend_groups.push(g);
                }
            }
            let legend_multi_group = legend_groups.len() > 1;
            let mut legend = div().flex().flex_wrap().gap_3();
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
                        .child(div().text_xs().text_color(rgb(t.text_dim)).child(
                            pace_window_label(
                                &self.short_window_label(w),
                                &self.group_label(&window_group(&w.id)),
                                legend_multi_group,
                            ),
                        )),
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
        let windowless_opencode = provider == ProviderId::OpenCode && snap.windows.is_empty();
        if !windowless_opencode && !settings.minimal_mode {
            pane = pane.child(trend);
        }

        // Observed OpenCode token charts (24h hourly trend + 7d daily bars),
        // rendered from the read-only local series cache.
        if windowless_opencode && !settings.minimal_mode {
            if let Some(series) =
                service::opencode_usage_series(&self.shell.service, &snap.account_id)
            {
                let section_card = |title: String| {
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .p_3()
                        .bg(rgb(t.surface))
                        .border_1()
                        .border_color(rgb(t.surface_edge))
                        .rounded_md()
                        .shadow(card_shadow())
                        .child(div().text_base().child(title))
                };

                // 1) 24h hourly token trend (auto-scaled, same canvas frame).
                let h_tokens: Vec<(i64, f64)> = series
                    .hourly_24h
                    .iter()
                    .map(|p| (p.bucket_start_unix, p.tokens as f64))
                    .collect();
                let h_max = series
                    .hourly_24h
                    .iter()
                    .map(|p| p.tokens)
                    .max()
                    .unwrap_or(0);
                let mut trend_card =
                    section_card(self.locales.t(&self.lang, "stats.tokenTrend24h"));
                if h_max > 0 {
                    let ceiling = crate::charts::nice_token_ceiling(h_max);
                    trend_card = trend_card
                        .child(div().h(px(120.0)).child(crate::charts::token_trend_chart(
                            h_tokens, ceiling, t.accent,
                        )))
                        .child(div().text_xs().text_color(rgb(t.text_dim)).child(
                            self.locales.t_repl(
                                &self.lang,
                                "stats.tokenTrendHint",
                                &[("max", &format_balance_amount(ceiling, "tokens"))],
                            ),
                        ));
                } else {
                    trend_card = trend_card.child(
                        div()
                            .text_sm()
                            .text_color(rgb(t.text_dim))
                            .child(self.locales.t(&self.lang, "stats.modelBreakdownEmpty")),
                    );
                }
                pane = pane.child(trend_card);

                // 2) 7d daily token bars (local Windows midnight, same bar
                // layout and weekday labels as the quota daily chart).
                let d_max = series.daily_7d.iter().map(|p| p.tokens).max().unwrap_or(0);
                let mut daily_card = section_card(self.locales.t(&self.lang, "stats.dailyTokens"));
                let mut bars = div().flex().gap_2().justify_between();
                for (i, d) in series.daily_7d.iter().enumerate() {
                    let is_today = i + 1 == series.daily_7d.len();
                    let bar_h = if d_max > 0 {
                        (d.tokens as f64 / d_max as f64 * 56.0).max(2.0) as f32
                    } else {
                        2.0
                    };
                    bars = bars.child(
                        div()
                            .w(px(40.0))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_xs()
                                    .whitespace_nowrap()
                                    .text_color(rgb(t.text_dim))
                                    .child(format_chart_token_tick(d.tokens)),
                            )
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
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .child(
                                        div().text_xs().text_color(rgb(t.text_dim)).child(
                                            weekday_parts(&crate::charts::weekday_label_in_tz(
                                                d.bucket_start_unix,
                                                &self.lang,
                                                service::local_utc_offset_secs(d.bucket_start_unix),
                                            ))
                                            .0,
                                        ),
                                    )
                                    .child(
                                        div().text_xs().text_color(rgb(t.text_dim)).child(
                                            weekday_parts(&crate::charts::weekday_label_in_tz(
                                                d.bucket_start_unix,
                                                &self.lang,
                                                service::local_utc_offset_secs(d.bucket_start_unix),
                                            ))
                                            .1,
                                        ),
                                    ),
                            ),
                    );
                }
                daily_card = daily_card.child(bars).child(
                    div()
                        .text_xs()
                        .text_color(rgb(t.text_dim))
                        .child(self.locales.t(&self.lang, "stats.dailyTokensHint")),
                );
                pane = pane.child(daily_card);
            }
        }

        // 7-day per-model token breakdown for windowless local OpenCode
        // accounts (replaces the 24h quota trend, which has no quota samples
        // on the free lane). Shares describe observed consumption, not quota.
        if windowless_opencode && !settings.minimal_mode {
            let mut card = div()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .bg(rgb(t.surface))
                .border_1()
                .border_color(rgb(t.surface_edge))
                .rounded_md()
                .shadow(card_shadow())
                .child(
                    div()
                        .text_base()
                        .child(self.locales.t(&self.lang, "stats.modelBreakdown")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(t.text_dim))
                        .child(self.locales.t(&self.lang, "stats.modelBreakdownHint")),
                );
            let shares = service::opencode_model_breakdown(&self.shell.service, &snap.account_id);
            if shares.is_empty() {
                card = card.child(
                    div()
                        .text_sm()
                        .text_color(rgb(t.text_dim))
                        .child(self.locales.t(&self.lang, "stats.modelBreakdownEmpty")),
                );
            }
            for share in shares.iter().take(6) {
                card = card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .gap_2()
                                .text_sm()
                                .child(div().child(share.model_id.clone()))
                                .child(div().font_family(mono.clone()).child(format!(
                                    "{} · {:.1}%",
                                    format_balance_amount(share.total_tokens as f64, "tokens"),
                                    share.share_percent
                                ))),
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
                                        .w(px(BAR_TRACK_PX
                                            * (share.share_percent.clamp(0.0, 100.0) / 100.0)
                                                as f32))
                                        .rounded_full()
                                        .bg(rgb(t.accent)),
                                ),
                        ),
                );
            }
            pane = pane.child(card);
        }

        // Last-7-days usage change for the best visible window (weekly
        // preferred; among weekly groups, the one with actual usage).
        if let Some((primary, deltas)) = calcs.daily.as_ref().and_then(|(wid, deltas)| {
            snap.windows
                .iter()
                .find(|w| &w.id == wid)
                .map(|w| (w, deltas))
        }) {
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
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(rgb(t.text_dim))
                                .child(if d.delta_percent > 0.0 {
                                    format!("+{}", d.delta_percent.round() as i64)
                                } else {
                                    "0".to_string()
                                }),
                        )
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
                                .flex()
                                .flex_col()
                                .items_center()
                                .child(
                                    div().text_xs().text_color(rgb(t.text_dim)).child(
                                        weekday_parts(&crate::charts::weekday_label_in_tz(
                                            d.day_start_unix,
                                            &self.lang,
                                            service::local_utc_offset_secs(d.day_start_unix),
                                        ))
                                        .0,
                                    ),
                                )
                                .child(
                                    div().text_xs().text_color(rgb(t.text_dim)).child(
                                        weekday_parts(&crate::charts::weekday_label_in_tz(
                                            d.day_start_unix,
                                            &self.lang,
                                            service::local_utc_offset_secs(d.day_start_unix),
                                        ))
                                        .1,
                                    ),
                                ),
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
                .shadow(card_shadow())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_base()
                                .child(self.locales.t(&self.lang, "stats.dailyTitle")),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(t.text_dim))
                                .child(pace_window_label(
                                    &self.short_window_label(primary),
                                    &self.group_label(&window_group(&primary.id)),
                                    snap.windows
                                        .iter()
                                        .map(|w| window_group(&w.id))
                                        .filter(|g| !g.is_empty())
                                        .collect::<std::collections::HashSet<_>>()
                                        .len()
                                        > 1,
                                )),
                        ),
                )
                .child(bars);
            if today_delta > 0.0 && settings.show_spend {
                daily = daily.child(div().text_sm().text_color(rgb(t.accent)).child(
                    self.locales.t_repl(
                        &self.lang,
                        "stats.todayChange",
                        &[("value", &format!("{}", today_delta.round() as i64))],
                    ),
                ));
            }
            daily = daily.child(
                div()
                    .text_xs()
                    .text_color(rgb(t.text_dim))
                    .child(self.locales.t(&self.lang, "stats.dailyHint")),
            );
            if !settings.minimal_mode {
                pane = pane.child(daily);
            }
        }

        pane
    }
}

/// Next visible page index for cycle-provider: overview(None) -> 0 ->
/// 1 -> ... -> last -> overview(None).
/// Consecutive snapshots grouped by provider (panel order is
/// provider-sorted), as (provider, snapshot indices). Used by the
/// stacked multi-account layout; singletons render as plain cards.
/// Model-group prefix of a window id ("Gemini Models:gemini-weekly"
/// -> "Gemini Models"), or empty for flat providers.
fn window_group(id: &str) -> String {
    match id.split_once(':') {
        Some((group, _)) => group.trim().to_string(),
        None => String::new(),
    }
}

/// Locale key for a known model group, when the raw API group name maps
/// to a short display name.
fn group_label_key(group: &str) -> Option<&'static str> {
    let g = group.to_ascii_lowercase();
    if g.contains("gemini") {
        Some("window.groupGemini")
    } else if g.contains("claude") || g.contains("gpt") {
        Some("window.groupClaudeGpt")
    } else {
        None
    }
}

/// Whether a window kind is currently shown (Settings → Barra flotante →
/// Funcionalidad toggles; shared by panel cards and the widget).
pub(crate) fn kind_visible(settings: &service::AppSettings, window: &core::QuotaWindow) -> bool {
    match core::alerts::classify_window(&window.id, window.window_seconds) {
        core::alerts::WindowKind::Session => settings.widget_show_session,
        core::alerts::WindowKind::Weekly => settings.widget_show_weekly,
        core::alerts::WindowKind::Other => settings.widget_show_other,
    }
}

/// Generic short label key for a window by duration/type — the same
/// wording for every provider ("5 horas", "7 días", ...). None keeps
/// the window's own full label (monthly, code-review, ...).
fn short_kind_key(window: &core::QuotaWindow) -> Option<&'static str> {
    if let Some(secs) = window.window_seconds {
        return match secs {
            0..=5400 => Some("window.1h"),
            5401..=21600 => Some("window.5h"),
            21601..=129600 => Some("window.1d"),
            129601..=1209600 => Some("window.7d"),
            _ => None,
        };
    }
    let id = window.id.to_ascii_lowercase();
    if id.contains("5h") || id.contains("session") || id.contains("primary") {
        Some("window.5h")
    } else if id.contains("7d") || id.contains("week") || id.contains("secondary") {
        Some("window.7d")
    } else {
        // Legacy/cached windows may carry neither seconds nor a
        // classifiable id (Kimi's old `limit-{i}` with a raw "7 day"
        // label) — classify by the label text before giving up, so a
        // weekly window never renders as "5 horas".
        let label = window.label.to_ascii_lowercase();
        if label.contains("7 day") || label.contains("7d") || label.contains("week") {
            Some("window.7d")
        } else if label.contains("5 hour") || label.contains("5h") || label.contains("session") {
            Some("window.5h")
        } else {
            None
        }
    }
}

fn provider_groups(panel: &[ProviderSnapshot]) -> Vec<(ProviderId, Vec<usize>)> {
    let mut groups: Vec<(ProviderId, Vec<usize>)> = Vec::new();
    for (idx, snap) in panel.iter().enumerate() {
        match groups.last_mut() {
            Some((provider, idxs)) if *provider == snap.provider => idxs.push(idx),
            _ => groups.push((snap.provider, vec![idx])),
        }
    }
    groups
}

fn next_cycle_index(len: usize, current: Option<usize>) -> Option<usize> {
    if len == 0 {
        return None;
    }
    match current {
        None => Some(0),
        Some(i) if i + 1 < len => Some(i + 1),
        Some(_) => None,
    }
}

/// Inverse of `next_cycle_index`: overview wraps to the last page.
fn prev_cycle_index(len: usize, current: Option<usize>) -> Option<usize> {
    if len == 0 {
        return None;
    }
    match current {
        None => Some(len - 1),
        Some(0) => None,
        Some(i) if i < len => Some(i - 1),
        Some(_) => None,
    }
}

/// Page index `step` away from `current` (None = overview), or None
/// for the overview itself.
fn page_after_step(len: usize, current: Option<usize>, step: i32) -> Option<usize> {
    match step {
        1 => next_cycle_index(len, current),
        -1 => prev_cycle_index(len, current),
        _ => current,
    }
}

/// Minimum horizontal travel before a gesture can page at all, and the
/// projected distance (travel + velocity over the momentum horizon)
/// that pages without a flick.
const SWIPE_MIN_DIST_PX: f32 = 12.0;
const SWIPE_PAGE_DIST_PX: f32 = 48.0;
const SWIPE_FLICK_VEL_PX_PER_MS: f32 = 0.35;
const SWIPE_MOMENTUM_MS: f32 = 180.0;

/// Decide pager paging from a finished horizontal drag: +1 = next page
/// (drag left), -1 = previous (drag right), 0 = stay. Momentum counts:
/// velocity projected over `SWIPE_MOMENTUM_MS` adds to the travel, so a
/// short fast flick pages like a long slow drag.
fn swipe_page(delta_px: f32, velocity_px_per_ms: f32) -> i32 {
    if delta_px.abs() < SWIPE_MIN_DIST_PX {
        return 0;
    }
    let projected = delta_px + velocity_px_per_ms * SWIPE_MOMENTUM_MS;
    if projected <= -SWIPE_PAGE_DIST_PX {
        return 1;
    }
    if projected >= SWIPE_PAGE_DIST_PX {
        return -1;
    }
    if delta_px <= -SWIPE_MIN_DIST_PX && velocity_px_per_ms <= -SWIPE_FLICK_VEL_PX_PER_MS {
        return 1;
    }
    if delta_px >= SWIPE_MIN_DIST_PX && velocity_px_per_ms >= SWIPE_FLICK_VEL_PX_PER_MS {
        return -1;
    }
    0
}

/// Strip offset for the live slide preview: (left offset, neighbor
/// sits after the current page). Dragging left shifts the strip left
/// with the finger; dragging right parks the current page one width
/// to the right so the previous page slides in from the left.
fn swipe_preview(delta_px: f32, page_w: f32) -> (f32, bool) {
    let clamped = delta_px.clamp(-page_w, page_w);
    if clamped < 0.0 {
        (clamped, true)
    } else {
        (clamped - page_w, false)
    }
}

/// Cubic ease-out: fast start, soft landing.
fn ease_out_cubic(p: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    1.0 - (1.0 - p).powi(3)
}

/// Settle-animation duration for a release slide: proportional to the
/// remaining distance, clamped so flicks still feel snappy.
fn anim_duration_ms(from: f32, to: f32) -> f32 {
    ((to - from).abs() / 2.2).clamp(90.0, 260.0)
}

/// Strip offset at `elapsed_ms` into a release animation.
fn anim_offset(from: f32, to: f32, elapsed_ms: f32, duration_ms: f32) -> f32 {
    from + (to - from) * ease_out_cubic(elapsed_ms / duration_ms)
}

/// Label for one window in compact lists (pace lines, trend legend):
/// the generic short kind, prefixed with the model group only when
/// the snapshot carries several groups (Antigravity), so "7 días"
/// stays bare for single-group providers.
/// Split a "lun 7" weekday label into (weekday, day-of-month) for
/// stacked centered rendering in the daily chart.
fn weekday_parts(label: &str) -> (String, String) {
    match label.rsplit_once(' ') {
        Some((day, num)) => (day.to_string(), num.to_string()),
        None => (label.to_string(), String::new()),
    }
}

fn pace_window_label(short: &str, group: &str, multi_group: bool) -> String {
    if multi_group && !group.is_empty() {
        format!("{group} {short}")
    } else {
        short.to_string()
    }
}

/// One localized pace line for the detail pane (state, signed pace,
/// lasts/runs-out suffix, weekday daily target).
pub(crate) fn pace_line(
    report: &core::pace::PaceReport,
    label: &str,
    locales: &Locales,
    lang: &str,
    now: i64,
) -> String {
    let state_key = match report.state {
        core::pace::PaceState::Ahead => "panel.paceAhead",
        core::pace::PaceState::OnTrack => "panel.paceOnTrack",
        core::pace::PaceState::Behind => "panel.paceBehind",
        core::pace::PaceState::Exhausted => "panel.paceExhausted",
        core::pace::PaceState::Unknown => "panel.paceOnTrack",
    };
    let mut line = format!("{label}: {}", locales.t(lang, state_key));
    if let Some(p) = report.pace_percent {
        line.push_str(&format!(" ({p:+.0}%)"));
    }
    // Exhausted already says it all; a "runs out in 0m" suffix is noise.
    if report.state == core::pace::PaceState::Exhausted {
        // no suffix
    } else if report.lasts_until_reset == Some(true) {
        line.push_str(&format!(" · {}", locales.t(lang, "panel.paceLasts")));
    } else if let Some(proj) = report.projected_exhaustion_unix {
        line.push_str(&format!(
            " · {}",
            locales.t_repl(
                lang,
                "panel.paceRunsOut",
                &[("when", &countdown_text((proj - now).max(0)))],
            )
        ));
    }
    if let Some(daily) = report.daily_target_percent {
        line.push_str(&format!(
            " · {}",
            locales.t_repl(
                lang,
                "panel.paceDaily",
                &[("value", &format!("{daily:.1}"))],
            )
        ));
    }
    line
}

pub(crate) fn countdown_text(secs: i64) -> String {
    let d = secs / 86_400;
    let h = (secs % 86_400) / 3_600;
    let m = (secs % 3_600) / 60;
    if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{m}m")
    }
}

fn utc_hhmm(unix: i64) -> String {
    let s = unix.rem_euclid(86_400);
    format!("{:02}:{:02}", s / 3_600, (s % 3_600) / 60)
}

#[cfg(windows)]
fn clock_hhmm(unix: i64) -> String {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
    use windows::Win32::System::Time::FileTimeToSystemTime;
    let ticks = (unix as i128 + 11_644_473_600i128) * 10_000_000;
    if ticks < 0 || ticks > u64::MAX as i128 {
        return utc_hhmm(unix);
    }
    let ticks = ticks as u64;
    let ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut local = FILETIME::default();
    let mut st = SYSTEMTIME::default();
    if unsafe { FileTimeToLocalFileTime(&ft as *const _, &mut local as *mut _) }.is_ok()
        && unsafe { FileTimeToSystemTime(&local, &mut st) }.is_ok()
    {
        return format!("{:02}:{:02}", st.wHour, st.wMinute);
    }
    utc_hhmm(unix)
}

#[cfg(not(windows))]
fn clock_hhmm(unix: i64) -> String {
    utc_hhmm(unix)
}

impl Render for PanelView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let render_started = std::time::Instant::now();
        let s = current_settings(&self.shell.service);
        window.set_rem_size(px(s.font_size));
        self.panel_height = f32::from(window.bounds().size.height);
        let theme_info = crate::themes::theme(&s.theme);
        let t = theme_info.tokens;
        let panel = self.visible_panel_snapshots();

        if self.detail.is_some()
            && !panel
                .iter()
                .any(|s| self.detail == Some((s.provider, s.account_id.clone())))
        {
            self.detail = None;
        }
        // Commit a finished settle animation before rendering so the
        // resting page is the animation's target, seamlessly.
        let finished_target = self
            .page_anim
            .as_ref()
            .filter(|a| a.finished())
            .map(|a| a.target_detail.clone());
        if let Some(target) = finished_target {
            self.detail = target;
            self.page_anim = None;
        }
        if self.page_seen != Some(self.detail.clone()) {
            self.page_seen = Some(self.detail.clone());
            self.content_scroll
                .set_offset(gpui::point(px(0.0), px(0.0)));
        }
        let detail_snap = self.detail.as_ref().and_then(|(pid, aid)| {
            panel
                .iter()
                .find(|s| s.provider == *pid && &s.account_id == aid)
                .cloned()
        });
        let current_idx = detail_snap.as_ref().and_then(|snap| {
            panel
                .iter()
                .position(|x| x.provider == snap.provider && x.account_id == snap.account_id)
        });
        let strip = self.page_strip(&panel, detail_snap.as_ref(), current_idx, &s, &t, cx);
        let mut dots = div().flex().gap_2().justify_center().items_center();
        dots = dots.child(
            div()
                .id(SharedString::from("dot-overview"))
                .w(px(8.0))
                .h(px(8.0))
                .rounded_full()
                .cursor_pointer()
                .tooltip({
                    let tip = self.locales.t(&self.lang, "panel.overview");
                    move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    }
                })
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
            let account_id = snap.account_id.clone();
            let active = self.detail == Some((provider, account_id.clone()));
            let dot_tip = match &snap.account_label {
                Some(label) => format!("{} {label}", provider.display_name()),
                None => provider.display_name().to_string(),
            };
            dots = dots.child(
                div()
                    .id(SharedString::from(format!(
                        "dot-{}-{account_id}",
                        provider.vault_id()
                    )))
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(dot_tip.clone()).build(window, cx)
                    })
                    .w(px(8.0))
                    .h(px(8.0))
                    .rounded_full()
                    .cursor_pointer()
                    .bg(rgb(if active { t.accent } else { t.surface_edge }))
                    .on_click(cx.listener(move |this, _e, _w, cx| {
                        if this.suppress_click {
                            this.suppress_click = false;
                            return;
                        }
                        this.detail = Some((provider, account_id.clone()));
                        this.message = None;
                        cx.notify();
                    })),
            );
        }

        // Terminal "+" pager page: deep-links to Settings → add account
        // (an action, not a detail page, so it stays out of the cycle).
        dots = dots.child(
            div()
                .id(SharedString::from("dot-add-account"))
                .w(px(16.0))
                .h(px(16.0))
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(rgb(t.text_dim))
                .cursor_pointer()
                .child("+")
                .on_click(cx.listener(|this, _e, _w, cx| {
                    open_settings_add_account(cx, &this.shell);
                })),
        );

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
            .rounded(px(crate::shell::WINDOW_RADIUS_PX))
            .overflow_hidden()
            .border_1()
            .border_color(rgb(t.surface_edge))
            // Horizontal swipe paging with momentum: track the drag,
            // project velocity on release (see `swipe_page`). Vertical
            // drags lock to grab-scrolling the content instead (axis
            // decided by dominant direction, see on_mouse_move).
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, _window, _cx| {
                    if let Ok(mut d) = this.shell.panel_dragging.lock() {
                        *d = true;
                    }
                    this.suppress_click = false;
                    this.pager_drag = Some(PagerDrag {
                        start_x: f32::from(event.position.x),
                        last_x: f32::from(event.position.x),
                        start_y: f32::from(event.position.y),
                        last_y: f32::from(event.position.y),
                        last_at: std::time::Instant::now(),
                        velocity_px_per_ms: 0.0,
                        velocity_y_px_per_ms: 0.0,
                        vertical: false,
                        axis_locked: false,
                        start_detail: this.detail.clone(),
                    });
                }),
            )
            .on_mouse_move(
                cx.listener(|this, event: &gpui::MouseMoveEvent, _window, cx| {
                    // Release outside: GPUI may never deliver mouse_up
                    // when the button is released beyond the panel, so
                    // a move with no button pressed (or beyond the
                    // vertical bounds) ends the drag as a release —
                    // otherwise the gesture stays stuck "pressed".
                    if this.pager_drag.is_some()
                        && (event.pressed_button != Some(MouseButton::Left)
                            || event.position.y < px(0.0)
                            || (this.panel_height > 0.0
                                && event.position.y > px(this.panel_height)))
                    {
                        this.finish_pager_drag(f32::from(event.position.x), cx);
                        return;
                    }
                    let mut end_x: Option<f32> = None;
                    if let Some(drag) = &mut this.pager_drag {
                        let now = std::time::Instant::now();
                        let dt_ms = now.duration_since(drag.last_at).as_secs_f32() * 1000.0;
                        let x = f32::from(event.position.x);
                        let y = f32::from(event.position.y);
                        if dt_ms > 0.0 {
                            let inst_x = (x - drag.last_x) / dt_ms;
                            drag.velocity_px_per_ms = drag.velocity_px_per_ms * 0.7 + inst_x * 0.3;
                            let inst_y = (y - drag.last_y) / dt_ms;
                            drag.velocity_y_px_per_ms =
                                drag.velocity_y_px_per_ms * 0.7 + inst_y * 0.3;
                        }
                        if !drag.axis_locked {
                            let dx_total = x - drag.start_x;
                            let dy_total = y - drag.start_y;
                            if dy_total.abs() > 6.0 && dy_total.abs() > dx_total.abs() {
                                drag.vertical = true;
                                drag.axis_locked = true;
                            } else if dx_total.abs() > 6.0 && dx_total.abs() >= dy_total.abs() {
                                drag.axis_locked = true;
                            }
                        }
                        if drag.vertical {
                            // Grab-scroll: content follows the pointer
                            // 1:1 (natural sign: dragging up scrolls
                            // down), applied directly like the kit
                            // scrollbar drag does.
                            let offset = this.content_scroll.offset();
                            let next_y = Self::clamp_scroll_offset(
                                &this.content_scroll,
                                f32::from(offset.y) + (y - drag.last_y),
                            );
                            this.content_scroll
                                .set_offset(gpui::point(offset.x, px(next_y)));
                            this.suppress_click = true;
                        } else if x < 0.0 || x > PANEL_PAGE_W_PX {
                            end_x = Some(x);
                        }
                        drag.last_x = x;
                        drag.last_y = y;
                        drag.last_at = now;
                    }
                    if let Some(x) = end_x {
                        this.finish_pager_drag(x, cx);
                    } else if this.pager_drag.is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseUpEvent, _window, cx| {
                    this.finish_pager_drag(f32::from(event.position.x), cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseUpEvent, _window, cx| {
                    // Released outside the panel: GPUI delivers this
                    // instead of mouse_up, so the gesture ends the
                    // moment the button is let go, outside or not.
                    if this.pager_drag.is_some() {
                        this.finish_pager_drag(f32::from(event.position.x), cx);
                    }
                }),
            );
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
        let mut header_actions = div().flex().items_center().gap_1();
        if self.detail.is_some() {
            header_actions = header_actions.child(
                div()
                    .id(SharedString::from("panel-back"))
                    .tooltip({
                        let tip = self.locales.t(&self.lang, "panel.back");
                        move |window, cx| {
                            gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                        }
                    })
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(t.surface_edge)))
                    .on_click(cx.listener(|this, _e, _w, cx| {
                        this.detail = None;
                        cx.notify();
                    }))
                    .child(material_icon(MaterialIcon::ArrowBack, 14.0, t.text)),
            );
        }
        header_actions = header_actions.child(
            div()
                .id(SharedString::from("open-settings"))
                .tooltip({
                    let tip = self.locales.t(&self.lang, "nav.settings");
                    move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    }
                })
                .px_2()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(t.surface_edge)))
                .on_click(cx.listener(|this, _event, _window, cx| {
                    toggle_settings_window(cx, &this.shell);
                }))
                .child(material_icon(MaterialIcon::Settings, 14.0, t.text)),
        );
        let element = root
            .child(
                div()
                    .h(px(36.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .child(
                        div()
                            .text_sm()
                            .child(self.locales.t(&self.lang, "app.title")),
                    )
                    .child(header_actions),
            )
            .child(strip)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .px_3()
                    .pb_2()
                    .child(dots),
            );
        tracing::debug!(
            surface = "panel",
            ms = render_started.elapsed().as_millis() as u64,
            "render done"
        );
        // Local shortcuts (ROADMAP §3): Ctrl+R refresh, Ctrl+1..9 jump to a
        // provider detail page in configured (alphabetical) order.
        element
            .track_focus(&self.focus_handle)
            .on_key_down(
                cx.listener(|this, event: &gpui::KeyDownEvent, _window, cx| {
                    let ks = &event.keystroke;
                    // Esc closes the panel, like any native flyout.
                    if ks.key == "escape" || ks.key == "esc" {
                        crate::shell::toggle_panel(cx, &this.shell, None);
                        return;
                    }
                    if !ks.modifiers.control || ks.modifiers.alt {
                        return;
                    }
                    let key = ks.key.as_str();
                    if key.eq_ignore_ascii_case("r") {
                        crate::shell::refresh_now(cx, &this.shell);
                    } else if key.len() == 1 && (b'1'..=b'9').contains(&key.as_bytes()[0]) {
                        let idx = (key.as_bytes()[0] - b'1') as usize;
                        let panel = this.visible_panel_snapshots();
                        if let Some(snap) = panel.get(idx) {
                            this.detail = Some((snap.provider, snap.account_id.clone()));
                            this.message = None;
                            cx.notify();
                        }
                    }
                }),
            )
    }
}

#[cfg(windows)]
fn left_mouse_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
    unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000 != 0 }
}

#[cfg(not(windows))]
fn left_mouse_down() -> bool {
    false
}

/// Whether the window under the cursor belongs to this OmniBar process
/// (panel, Settings or floating widget). Anything else is an outside
/// click, including the desktop, another app or the taskbar.
#[cfg(windows)]
fn click_belongs_to_omnibar() -> bool {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetWindowThreadProcessId, WindowFromPoint,
    };
    let mut point = POINT { x: 0, y: 0 };
    let _ = unsafe { GetCursorPos(&mut point) };
    let hwnd = unsafe { WindowFromPoint(point) };
    if hwnd.0.is_null() {
        return false;
    }
    let mut owner_pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut owner_pid as *mut u32)) };
    owner_pid == std::process::id()
}

#[cfg(not(windows))]
fn click_belongs_to_omnibar() -> bool {
    true
}

pub(crate) fn panel_entity(
    window: &mut Window,
    cx: &mut App,
    shell: &Arc<Shell>,
) -> gpui::Entity<PanelView> {
    let lang = current_settings(&shell.service).language;
    let view = cx.new(|cx| PanelView {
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
        suppress_click: false,
        panel_height: 0.0,
        page_seen: None,
        focus_handle: cx.focus_handle(),
        pager_drag: None,
        page_anim: None,
        detail_cache: std::cell::RefCell::new(None),
    });
    let focus_handle = view.read(cx).focus_handle.clone();
    window.focus(&focus_handle, cx);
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
        // Also drives click-outside auto-dismiss. There is no timer or
        // focus-based dismissal: only a new left click outside OmniBar
        // closes the popup.
        cx.spawn(async move |this, cx| {
            let mut mouse_was_down = left_mouse_down();
            // Cached scene check: the theme id is compared as a bare
            // string and the registry lookup only reruns when it changes,
            // instead of cloning all settings 30x/s to test `.scene`.
            let mut cached_theme: Option<String> = None;
            let mut has_scene = false;
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(33))
                    .await;
                let theme_id = service::current_theme_id(&anim_shell.service);
                if cached_theme.as_deref() != Some(theme_id.as_str()) {
                    has_scene = themes::theme(&theme_id).scene.is_some();
                    cached_theme = Some(theme_id);
                }
                let mouse_down = left_mouse_down();
                let should_close = mouse_down && !mouse_was_down && !click_belongs_to_omnibar();
                mouse_was_down = mouse_down;
                if should_close {
                    tracing::debug!("panel auto-dismiss: left click outside OmniBar");
                    let shell_close = anim_shell.clone();
                    let _ = this.update(cx, |_view, cx| {
                        crate::shell::toggle_panel(cx, &shell_close, None)
                    });
                    break;
                }
                if this
                    .update(cx, |_view, cx| {
                        if has_scene {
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

#[cfg(test)]
mod tests {
    use super::{
        balance_unit_key, countdown_text, detail_cache_key, format_balance_amount,
        format_chart_token_tick, history_fingerprint, open_code_limit_bar, select_daily_window,
        trend_window_ids, utc_hhmm,
    };
    use core::{ProviderId, ProviderSnapshot, QuotaWindow, SnapshotStatus};

    #[test]
    fn chart_token_tick_is_compact_and_single_line() {
        assert_eq!(format_chart_token_tick(0), "0");
        assert_eq!(format_chart_token_tick(9_500), "9500");
        assert_eq!(format_chart_token_tick(481_773), "482k");
        assert_eq!(format_chart_token_tick(135_110_000), "135M");
        assert_eq!(format_chart_token_tick(729_670_000), "730M");
        assert_eq!(format_chart_token_tick(1_150_000_000), "1.1B"); // f64 1.15 rounds down
        assert_eq!(format_chart_token_tick(12_400_000_000), "12B");
    }

    #[test]
    fn daily_window_prefers_weekly_with_actual_usage() {
        let day = core::history::local_day_start_unix(1_797_298_000, -18_000);
        let wk = |id: &str, secs: Option<u64>| QuotaWindow {
            id: id.into(),
            label: "window.7d".into(),
            used_percent: 0.0,
            resets_at_unix: None,
            window_seconds: secs,
        };
        let windows = vec![
            wk("Gemini Models:gemini-weekly", None),
            wk("Gemini Models:gemini-5h", None),
            wk("Claude and GPT models:3p-weekly", None),
            wk("Claude and GPT models:3p-5h", None),
        ];
        let refs: Vec<&QuotaWindow> = windows.iter().collect();
        let samples = vec![
            core::history::UsageSample {
                provider: ProviderId::Antigravity,
                account_id: "acc-1".into(),
                window_id: "Gemini Models:gemini-weekly".into(),
                window_label: "window.geminiWeekly".into(),
                used_percent: 10.0,
                sampled_at_unix: day - 60,
            },
            core::history::UsageSample {
                provider: ProviderId::Antigravity,
                account_id: "acc-1".into(),
                window_id: "Gemini Models:gemini-weekly".into(),
                window_label: "window.geminiWeekly".into(),
                used_percent: 35.0,
                sampled_at_unix: day + 60,
            },
        ];
        let (picked, deltas) = select_daily_window(
            &refs,
            &samples,
            ProviderId::Antigravity,
            "acc-1",
            day + 120,
            -18_000,
        )
        .expect("daily window");
        assert_eq!(picked.id, "Gemini Models:gemini-weekly");
        assert!((deltas.last().unwrap().delta_percent - 25.0).abs() < 1e-9);
    }

    fn quota_window(id: &str, label: &str, used: f64, window_seconds: Option<u64>) -> QuotaWindow {
        QuotaWindow {
            id: id.into(),
            label: label.into(),
            used_percent: used,
            resets_at_unix: None,
            window_seconds,
        }
    }

    fn quota_snap(windows: Vec<QuotaWindow>) -> ProviderSnapshot {
        ProviderSnapshot {
            provider: ProviderId::Antigravity,
            account_id: "acc-1".into(),
            account_label: None,
            auth_method: Some("oauth".into()),
            plan: None,
            windows,
            balances: vec![],
            status: SnapshotStatus::Ok,
            fetched_at_unix: 1_797_298_000,
            stale: false,
            detail: None,
            detail_value: None,
        }
    }

    #[test]
    fn detail_cache_key_changes_with_history_snapshot_settings_and_time() {
        let settings = service::AppSettings::default();
        let snap = quota_snap(vec![quota_window(
            "Gemini Models:gemini-weekly",
            "window.geminiWeekly",
            35.0,
            Some(604_800),
        )]);
        let samples = vec![core::history::UsageSample {
            provider: ProviderId::Antigravity,
            account_id: "acc-1".into(),
            window_id: "Gemini Models:gemini-weekly".into(),
            window_label: "window.geminiWeekly".into(),
            used_percent: 35.0,
            sampled_at_unix: 1_797_297_900,
        }];
        let hist_sig = history_fingerprint(&samples, ProviderId::Antigravity, "acc-1");
        let key = detail_cache_key(&snap, &settings, hist_sig, 1_797_298_000, -18_000);
        assert_eq!(
            key,
            detail_cache_key(&snap, &settings, hist_sig, 1_797_298_000, -18_000)
        );

        let mut changed_samples = samples.clone();
        changed_samples[0].used_percent = 36.0;
        let changed_hist = history_fingerprint(&changed_samples, ProviderId::Antigravity, "acc-1");
        assert_ne!(changed_hist, hist_sig);
        assert_ne!(
            key,
            detail_cache_key(&snap, &settings, changed_hist, 1_797_298_000, -18_000)
        );

        let mut changed_snap = quota_snap(vec![quota_window(
            "Gemini Models:gemini-weekly",
            "window.geminiWeekly",
            36.0,
            Some(604_800),
        )]);
        changed_snap.fetched_at_unix = snap.fetched_at_unix; // isolate window value
        assert_ne!(
            key,
            detail_cache_key(&changed_snap, &settings, hist_sig, 1_797_298_000, -18_000)
        );

        let mut changed_settings = settings.clone();
        changed_settings.widget_show_weekly = false;
        assert_ne!(
            key,
            detail_cache_key(&snap, &changed_settings, hist_sig, 1_797_298_000, -18_000)
        );
        assert_ne!(
            key,
            detail_cache_key(&snap, &settings, hist_sig, 1_797_298_001, -18_000)
        );
    }

    #[test]
    fn trend_window_ids_pick_short_then_long_with_fallback() {
        let settings = service::AppSettings::default();
        let snap = quota_snap(vec![
            quota_window(
                "Gemini Models:gemini-weekly",
                "window.geminiWeekly",
                10.0,
                Some(604_800),
            ),
            quota_window(
                "Gemini Models:gemini-5h",
                "window.geminiFiveHour",
                20.0,
                Some(18_000),
            ),
            quota_window(
                "Claude and GPT models:3p-weekly",
                "window.claudeWeekly",
                0.0,
                Some(604_800),
            ),
            quota_window(
                "Claude and GPT models:3p-5h",
                "window.claudeFiveHour",
                0.0,
                Some(18_000),
            ),
        ]);
        assert_eq!(
            trend_window_ids(&snap, &settings),
            ["Gemini Models:gemini-5h", "Gemini Models:gemini-weekly"]
        );

        let monthly_only = quota_snap(vec![quota_window(
            "monthly",
            "window.monthly",
            10.0,
            Some(30 * 86_400),
        )]);
        assert_eq!(trend_window_ids(&monthly_only, &settings), ["monthly"]);
    }

    fn oc_snap(status: SnapshotStatus, detail_value: Option<i64>) -> ProviderSnapshot {
        ProviderSnapshot {
            provider: ProviderId::OpenCode,
            account_id: "acc-1".into(),
            account_label: None,
            auth_method: Some("local".into()),
            plan: None,
            windows: vec![],
            balances: vec![],
            status,
            fetched_at_unix: 0,
            stale: false,
            detail: None,
            detail_value,
        }
    }

    #[test]
    fn open_code_limit_bar_renders_track_only_for_windowless_local_states() {
        let normal = open_code_limit_bar(&oc_snap(SnapshotStatus::Ok, None)).unwrap();
        assert!(!normal.limited);
        assert_eq!(normal.resets_at_unix, None);

        let limited = open_code_limit_bar(&oc_snap(
            SnapshotStatus::RateLimited {
                retry_after_secs: Some(600),
            },
            Some(1_797_293_400),
        ))
        .unwrap();
        assert!(limited.limited);
        assert_eq!(limited.resets_at_unix, Some(1_797_293_400));

        let mut with_windows = oc_snap(SnapshotStatus::Ok, None);
        with_windows.windows.push(core::QuotaWindow {
            id: "5h".into(),
            label: "window.5h".into(),
            used_percent: 10.0,
            resets_at_unix: None,
            window_seconds: Some(18_000),
        });
        assert_eq!(open_code_limit_bar(&with_windows), None);
        assert_eq!(
            open_code_limit_bar(&oc_snap(SnapshotStatus::AuthRequired, None)),
            None
        );
    }

    #[test]
    fn balance_units_map_tokens_and_prompts_to_locale_keys() {
        assert_eq!(balance_unit_key("tokens"), Some("balance.unitTokens"));
        assert_eq!(balance_unit_key("prompts"), Some("balance.unitPrompts"));
        assert_eq!(balance_unit_key("USD"), None);
        assert_eq!(balance_unit_key("CNY"), None);
    }

    #[test]
    fn balance_amount_compacts_large_token_counts_only() {
        assert_eq!(format_balance_amount(4_200.0, "tokens"), "4200");
        assert_eq!(format_balance_amount(43_200.0, "tokens"), "43.2k");
        assert_eq!(format_balance_amount(1_953_897.0, "tokens"), "1.95M");
        assert_eq!(format_balance_amount(62_695_123.0, "tokens"), "62.7M");
        assert_eq!(format_balance_amount(3_980_643_038.0, "tokens"), "3.98B");
        assert_eq!(format_balance_amount(1_500_000.0, "USD"), "1500000");
    }

    #[test]
    fn countdown_and_utc_boundaries() {
        assert_eq!(countdown_text(0), "0m");
        assert_eq!(countdown_text(3599), "59m");
        assert_eq!(countdown_text(3600), "1h 0m");
        assert_eq!(countdown_text(86_399), "23h 59m");
        assert_eq!(countdown_text(86_400), "1d 0h");
        assert_eq!(countdown_text(90_061), "1d 1h");
        assert_eq!(utc_hhmm(0), "00:00");
        assert_eq!(utc_hhmm(86_399), "23:59");
        assert_eq!(utc_hhmm(1_700_000_000), "22:13");
        assert_eq!(utc_hhmm(-1), "23:59");
    }
}

#[cfg(test)]
mod pace_display_tests {
    use super::{
        anim_duration_ms, anim_offset, ease_out_cubic, group_label_key, kind_visible,
        next_cycle_index, pace_line, pace_window_label, page_after_step, prev_cycle_index,
        short_kind_key, swipe_page, window_group,
    };
    use crate::i18n::Locales;
    use core::pace::{PaceReport, PaceState};
    use core::{ProviderId, ProviderSnapshot, QuotaWindow, SnapshotStatus};

    #[test]
    fn prev_cycle_index_mirrors_next() {
        assert_eq!(prev_cycle_index(0, None), None);
        assert_eq!(prev_cycle_index(3, None), Some(2));
        assert_eq!(prev_cycle_index(3, Some(2)), Some(1));
        assert_eq!(prev_cycle_index(3, Some(0)), None);
        assert_eq!(prev_cycle_index(3, Some(7)), None);
        assert_eq!(prev_cycle_index(1, None), Some(0));
        assert_eq!(prev_cycle_index(1, Some(0)), None);
    }

    #[test]
    fn page_after_step_anchors_to_gesture_start() {
        // A drag that also clicks a card must land one page from where
        // the gesture STARTED, not from wherever the click navigated.
        assert_eq!(page_after_step(3, None, 1), Some(0));
        assert_eq!(page_after_step(3, Some(0), 1), Some(1));
        assert_eq!(page_after_step(3, Some(2), 1), None);
        assert_eq!(page_after_step(3, None, -1), Some(2));
        assert_eq!(page_after_step(3, Some(0), -1), None);
        assert_eq!(page_after_step(3, Some(1), 0), Some(1));
        assert_eq!(page_after_step(0, None, 1), None);
    }

    #[test]
    fn page_anim_easing_and_duration() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert_eq!(ease_out_cubic(-0.5), 0.0);
        assert_eq!(ease_out_cubic(1.5), 1.0);
        // Ease-out: past halfway already at p=0.5.
        assert!((ease_out_cubic(0.5) - 0.875).abs() < 1e-6);
        // Release at -30 heading to -320: midpoint in time sits at 87.5%.
        assert!((anim_offset(-30.0, -320.0, 50.0, 100.0) - (-283.75)).abs() < 1e-4);
        assert_eq!(anim_offset(-30.0, -320.0, 0.0, 100.0), -30.0);
        assert_eq!(anim_offset(-30.0, -320.0, 100.0, 100.0), -320.0);
        assert_eq!(anim_offset(-30.0, -320.0, 250.0, 100.0), -320.0);
        // Duration grows with distance, clamped.
        assert_eq!(anim_duration_ms(0.0, -22.0), 90.0);
        assert!(anim_duration_ms(-30.0, -320.0) > 90.0);
        assert_eq!(anim_duration_ms(0.0, -3200.0), 260.0);
    }

    #[test]
    fn weekday_parts_split() {
        assert_eq!(
            super::weekday_parts("lun 7"),
            ("lun".to_string(), "7".to_string())
        );
        assert_eq!(
            super::weekday_parts("dom 13"),
            ("dom".to_string(), "13".to_string())
        );
        assert_eq!(
            super::weekday_parts("Mon 9"),
            ("Mon".to_string(), "9".to_string())
        );
        assert_eq!(super::weekday_parts("x"), ("x".to_string(), String::new()));
    }

    #[test]
    fn kind_visible_follows_widget_toggles() {
        let win = |secs: u64| QuotaWindow {
            id: "x".into(),
            label: "x".into(),
            used_percent: 0.0,
            resets_at_unix: None,
            window_seconds: Some(secs),
        };
        let mut settings = service::AppSettings::default();
        assert!(kind_visible(&settings, &win(604800)));
        settings.widget_show_weekly = false;
        assert!(!kind_visible(&settings, &win(604800)));
        assert!(kind_visible(&settings, &win(18000)));
        settings.widget_show_session = false;
        assert!(!kind_visible(&settings, &win(18000)));
        assert!(kind_visible(&settings, &win(2592000)));
        settings.widget_show_other = false;
        assert!(!kind_visible(&settings, &win(2592000)));
    }

    #[test]
    fn pace_window_label_prefixes_group_only_when_multi() {
        assert_eq!(pace_window_label("7 días", "Gemini", true), "Gemini 7 días");
        assert_eq!(
            pace_window_label("5 horas", "Claude / GPT", true),
            "Claude / GPT 5 horas"
        );
        // Single-group providers keep the bare generic label.
        assert_eq!(pace_window_label("7 días", "Gemini", false), "7 días");
        assert_eq!(pace_window_label("7 días", "", true), "7 días");
    }

    #[test]
    fn window_group_and_short_kind_keys() {
        // Antigravity ids carry the model group as a prefix.
        assert_eq!(window_group("Gemini Models:gemini-weekly"), "Gemini Models");
        assert_eq!(
            window_group("Claude and GPT models:3p-weekly"),
            "Claude and GPT models"
        );
        assert_eq!(window_group("5h"), "");
        assert_eq!(group_label_key("Gemini Models"), Some("window.groupGemini"));
        assert_eq!(
            group_label_key("Claude and GPT models"),
            Some("window.groupClaudeGpt")
        );
        assert_eq!(group_label_key("Other"), None);
        // Generic short labels by duration, then by id shape.
        let by_secs = |secs: u64| QuotaWindow {
            id: "x".into(),
            label: "x".into(),
            used_percent: 0.0,
            resets_at_unix: None,
            window_seconds: Some(secs),
        };
        assert_eq!(short_kind_key(&by_secs(3600)), Some("window.1h"));
        assert_eq!(short_kind_key(&by_secs(18000)), Some("window.5h"));
        assert_eq!(short_kind_key(&by_secs(86400)), Some("window.1d"));
        assert_eq!(short_kind_key(&by_secs(604800)), Some("window.7d"));
        assert_eq!(short_kind_key(&by_secs(2592000)), None);
        let by_id = |id: &str| QuotaWindow {
            id: id.into(),
            label: "x".into(),
            used_percent: 0.0,
            resets_at_unix: None,
            window_seconds: None,
        };
        assert_eq!(short_kind_key(&by_id("session")), Some("window.5h"));
        assert_eq!(short_kind_key(&by_id("weekly_all")), Some("window.7d"));
        // Legacy Kimi cache: opaque limit-{i} id + raw English label,
        // no window_seconds — the weekly one must not fall through to
        // the full label path and render as the 5h window (screenshot).
        let legacy = |id: &str, label: &str| core::QuotaWindow {
            id: id.into(),
            label: label.into(),
            used_percent: 0.0,
            resets_at_unix: None,
            window_seconds: None,
        };
        assert_eq!(
            short_kind_key(&legacy("limit-1", "7 day")),
            Some("window.7d")
        );
        assert_eq!(
            short_kind_key(&legacy("limit-0", "5 hour")),
            Some("window.5h")
        );
        assert_eq!(
            short_kind_key(&by_id("Gemini Models:gemini-5h")),
            Some("window.5h")
        );
        assert_eq!(
            short_kind_key(&by_id("Claude and GPT models:3p-weekly")),
            Some("window.7d")
        );
        assert_eq!(short_kind_key(&by_id("monthly")), None);
    }

    #[test]
    fn swipe_preview_offsets() {
        // Drag left: strip shifts left with the finger, neighbor after.
        assert_eq!(super::swipe_preview(-80.0, 320.0), (-80.0, true));
        assert_eq!(super::swipe_preview(-400.0, 320.0), (-320.0, true));
        // Drag right: neighbor before, strip offset so current page
        // starts one page-width to the right and slides in.
        assert_eq!(super::swipe_preview(80.0, 320.0), (-240.0, false));
        assert_eq!(super::swipe_preview(400.0, 320.0), (0.0, false));
        assert_eq!(super::swipe_preview(0.0, 320.0), (-320.0, false));
    }

    #[test]
    fn swipe_page_thresholds_and_momentum() {
        // Slow drags: projected distance alone decides.
        assert_eq!(swipe_page(0.0, 0.0), 0);
        assert_eq!(swipe_page(-60.0, 0.0), 1);
        assert_eq!(swipe_page(60.0, 0.0), -1);
        assert_eq!(swipe_page(-20.0, 0.0), 0);
        // Flicks: velocity projected over the momentum horizon decides.
        assert_eq!(swipe_page(-20.0, -0.8), 1);
        assert_eq!(swipe_page(20.0, 0.8), -1);
        assert_eq!(swipe_page(-12.0, -0.35), 1);
        // Too-small gestures never page, however fast.
        assert_eq!(swipe_page(-10.0, -2.0), 0);
        // Opposing velocity cancels the drag.
        assert_eq!(swipe_page(-30.0, 0.4), 0);
    }

    #[test]
    fn cycle_index_wraps_through_overview() {
        assert_eq!(next_cycle_index(0, None), None);
        assert_eq!(next_cycle_index(3, None), Some(0));
        assert_eq!(next_cycle_index(3, Some(0)), Some(1));
        assert_eq!(next_cycle_index(3, Some(2)), None);
        assert_eq!(next_cycle_index(3, Some(7)), None);
        assert_eq!(next_cycle_index(1, Some(0)), None);
        // Stacked layout groups consecutive snapshots by provider.
        let mk = |p: ProviderId, a: &str| ProviderSnapshot {
            provider: p,
            account_id: a.to_string(),
            account_label: None,
            auth_method: None,
            plan: None,
            windows: vec![],
            balances: vec![],
            status: SnapshotStatus::Ok,
            fetched_at_unix: 0,
            stale: false,
            detail: None,
            detail_value: None,
        };
        let panel = vec![
            mk(ProviderId::Antigravity, "acc-1"),
            mk(ProviderId::Antigravity, "default"),
            mk(ProviderId::Claude, "default"),
            mk(ProviderId::Kimi, "default"),
            mk(ProviderId::Kimi, "acc-9"),
        ];
        assert_eq!(
            super::provider_groups(&panel),
            vec![
                (ProviderId::Antigravity, vec![0, 1]),
                (ProviderId::Claude, vec![2]),
                (ProviderId::Kimi, vec![3, 4]),
            ]
        );
        assert!(super::provider_groups(&[]).is_empty());
    }

    #[test]
    fn pace_line_formats_states_and_suffixes() {
        let locales = Locales::load();
        let base = PaceReport {
            provider: ProviderId::Claude,
            account_id: "default".to_string(),
            window_id: "5h".into(),
            remaining_percent: 5.0,
            pace_percent: Some(-15.0),
            state: PaceState::Behind,
            burn_rate_per_hour: Some(15.0),
            projected_exhaustion_unix: Some(1_700_003_600),
            lasts_until_reset: Some(false),
            daily_target_percent: None,
            resets_at_unix: Some(1_700_007_200),
        };
        let line = pace_line(&base, "5 hours", &locales, "en", 1_700_000_000);
        assert!(line.contains("behind pace"), "{line}");
        assert!(line.contains("(-15%)"), "{line}");
        assert!(line.contains("runs out in 1h 0m"), "{line}");

        let ahead = PaceReport {
            state: PaceState::Ahead,
            pace_percent: Some(30.0),
            lasts_until_reset: Some(true),
            ..base.clone()
        };
        let line = pace_line(&ahead, "5 hours", &locales, "en", 1_700_000_000);
        assert!(line.contains("ahead of pace"), "{line}");
        assert!(line.contains("lasts to reset"), "{line}");

        let monthly = PaceReport {
            daily_target_percent: Some(6.3),
            lasts_until_reset: Some(true),
            ..base.clone()
        };
        let line = pace_line(&monthly, "monthly", &locales, "en", 1_700_000_000);
        assert!(line.contains("6.3% per weekday"), "{line}");

        // Spanish state text comes from the es dictionary.
        let line = pace_line(&base, "5 h", &locales, "es", 1_700_000_000);
        assert!(line.contains("en déficit"), "{line}");
    }

    #[test]
    fn pace_line_exhausted_has_no_runs_out_suffix() {
        let locales = Locales::load();
        let exhausted = PaceReport {
            state: PaceState::Exhausted,
            pace_percent: Some(-40.0),
            projected_exhaustion_unix: Some(1_700_000_000),
            lasts_until_reset: Some(false),
            ..PaceReport {
                provider: ProviderId::Kimi,
                account_id: "default".to_string(),
                window_id: "usage".into(),
                remaining_percent: 0.0,
                pace_percent: None,
                state: PaceState::Exhausted,
                burn_rate_per_hour: None,
                projected_exhaustion_unix: None,
                lasts_until_reset: None,
                daily_target_percent: None,
                resets_at_unix: None,
            }
        };
        let line = pace_line(&exhausted, "5 horas", &locales, "es", 1_700_000_000);
        assert!(line.contains("agotado"), "{line}");
        assert!(!line.contains("se agota en"), "{line}");
        let line = pace_line(&exhausted, "5 hours", &locales, "en", 1_700_000_000);
        assert!(!line.contains("runs out"), "{line}");
    }
}
