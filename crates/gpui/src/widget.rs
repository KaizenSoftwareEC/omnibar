//! GPUI widget bar: 288px-wide surface (height grows with the tallest
//! window stack) with per-account mini segments (brand icon + one
//! stacked bar per quota window). Icons and bars only — no text row.
//! Draggable by the surface itself (clicks after a >6px drag are
//! suppressed); a plain click opens the panel. Sparkline/chart detail is
//! T12; the bar itself is the at-a-glance surface.

use crate::i18n::Locales;
use crate::shell::Shell;
use core::{configured_panel_snapshots, ProviderSnapshot};
use gpui::{
    canvas, div, point, px, rgb, App, AppContext, Bounds, Canvas, Context, Div, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, MouseUpEvent, ParentElement, PathBuilder, Pixels,
    Point, Render, SharedString, Styled, Window, WindowControlArea,
};
use service::{compute_snapshots, current_settings, AppState};
use std::sync::Arc;

/// Maximum account segments rendered (and measured) in the widget bar;
/// matches the panel's `overview_max_providers` upper bound so a fifth
/// provider (e.g. local OpenCode) is never silently dropped.
const MAX_WIDGET_ACCOUNTS: usize = 6;

pub struct WidgetView {
    shell: Arc<Shell>,
    pub lang: String,
    locales: Locales,
    pub snapshots: Vec<ProviderSnapshot>,
    /// Layout this window was created for. Settings layout changes do
    /// not switch the render live (that would show the new layout in
    /// the old-sized container until the watcher recreates); the new
    /// window created by the watcher picks up the new layout.
    shown_layout: String,
    down_pos: Option<Point<Pixels>>,
    dragged: bool,
    /// Armed by mouse-down (see the position watcher in `widget_entity`):
    /// the watcher only polls the window origin while a drag may be in
    /// progress, instead of forcing a main-thread update 4x/s forever.
    drag_watch: Arc<std::sync::atomic::AtomicBool>,
    /// Last measured content size from the measure canvas in render
    /// (see the auto-fit watcher in `widget_entity`).
    measured: Arc<std::sync::Mutex<Option<(f32, f32)>>>,
}

impl WidgetView {
    pub fn new(shell: Arc<Shell>, lang: String, locales: Locales) -> Self {
        let snapshots = shell
            .last_snapshots
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        let shown_layout = current_settings(&shell.service).widget_layout;
        Self {
            shell,
            lang,
            locales,
            snapshots,
            shown_layout,
            down_pos: None,
            dragged: false,
            drag_watch: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            measured: Arc::new(std::sync::Mutex::new(None)),
        }
    }

    pub fn spawn_refresh(state: Arc<AppState>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let snaps = cx
                .background_executor()
                .spawn(async move { crate::tokio_runtime().block_on(compute_snapshots(&state)) })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.snapshots = snaps;
                cx.notify();
            });
        })
        .detach();
    }
}

/// Donut layout canvas diameter (the rings square), font-scaled.
/// The window is wider (232 at font 14) and taller by the legend
/// rows below the canvas; see `widget_size`.
fn donut_diameter(font_size: f32) -> f32 {
    (176.0 * font_size / 14.0).round()
}

/// Uniform container padding on every side (the root renders
/// `.p(px(widget_pad))`): window size is always content + 2*pad in
/// both dimensions — the HTML box model, same spacing left/right/
/// top/bottom, no leftover space. Content measures derive from the
/// actual accounts/windows, so the container adapts to the content.
fn widget_pad(font_size: f32) -> f32 {
    font_size * 0.75
}

/// Widest rendered minimal row (account heading, or window label +
/// gap + percent), estimated from the actual strings at their text
/// styles (text_xs ~0.41*font/char, text_sm ~0.40, text_base ~0.61).
fn minimal_column_width(
    configured: &[ProviderSnapshot],
    alert_cfg: &core::alerts::AlertConfig,
    s: &service::AppSettings,
    locales: &crate::i18n::Locales,
    lang: &str,
) -> f32 {
    let mut widest = 0.0f32;
    for snap in configured.iter().take(MAX_WIDGET_ACCOUNTS) {
        widest = widest.max(account_heading(snap).chars().count() as f32 * s.font_size * 0.40);
        for (label, remaining, _below) in window_entries(snap, alert_cfg, s) {
            let pct = format!("{remaining:.0}%");
            let w = translate_window_label(locales, lang, &label)
                .chars()
                .count() as f32
                * s.font_size
                * 0.41
                + s.font_size * 0.5
                + pct.chars().count() as f32 * s.font_size * 0.61;
            widest = widest.max(w);
        }
    }
    widest
}

/// Donut legend data per account: (heading, tightest remaining %,
/// any window below threshold), outermost ring first.
fn donut_rows(
    configured: &[ProviderSnapshot],
    alert_cfg: &core::alerts::AlertConfig,
    s: &service::AppSettings,
) -> Vec<(String, f64, bool)> {
    configured
        .iter()
        .take(MAX_WIDGET_ACCOUNTS)
        .map(|snap| {
            let entries = window_entries(snap, alert_cfg, s);
            let tightest = entries.iter().map(|e| e.1).fold(100.0f64, f64::min);
            let below = entries.iter().any(|e| e.2);
            (account_heading(snap), tightest, below)
        })
        .collect()
}

/// Donut content width: canvas diameter or widest legend row
/// (chip + gap + name at text_xs + gap + percent at text_sm).
fn donut_content_width(rows: &[(String, f64, bool)], s: &service::AppSettings) -> f32 {
    let mut widest = donut_diameter(s.font_size);
    for (name, remaining, _below) in rows {
        let pct = format!("{remaining:.0}%");
        let w = 8.0
            + s.font_size * 0.5
            + name.chars().count() as f32 * s.font_size * 0.41
            + s.font_size * 0.5
            + pct.chars().count() as f32 * s.font_size * 0.55;
        widest = widest.max(w);
    }
    widest
}

/// Exact-fit widget size from the actual configured accounts:
/// rendered content (per-account window entries: counts, labels,
/// percents) + uniform padding on both sides of each axis. Unknown
/// layouts fall back to classic. The empty state (title text) keeps
/// a minimal title-sized box in every layout.
pub(crate) fn widget_size(snaps: &[ProviderSnapshot], s: &service::AppSettings) -> (f32, f32) {
    let f = s.font_size;
    // Text line-height factor: GPUI's default is phi (1.618 x font
    // size) unless the user set a custom line height (themes.rs).
    let lh = if s.line_height > 0.0 {
        s.line_height
    } else {
        1.618
    };
    let pad = widget_pad(f);
    let shown = snaps.len().min(MAX_WIDGET_ACCOUNTS);
    if shown == 0 {
        return (120.0, (f * lh * 0.875 + pad * 2.0).round());
    }
    let alert_cfg = s.alert_config();
    let entries: Vec<Vec<(String, f64, bool)>> = snaps
        .iter()
        .take(MAX_WIDGET_ACCOUNTS)
        .map(|snap| window_entries(snap, &alert_cfg, s))
        .collect();
    let (content_w, content_h) = match s.widget_layout.as_str() {
        "rings" => {
            let w = shown as f32 * 64.0 + (shown - 1) as f32 * (f * 0.5);
            let h = entries
                .iter()
                .map(|e| 16.0 + e.len() as f32 * (f * 0.25) + e.len() as f32 * 38.0)
                .fold(0.0f32, f32::max);
            (w, h)
        }
        "minimal" => {
            let locales = crate::i18n::Locales::shared();
            let w = minimal_column_width(snaps, &alert_cfg, s, &locales, &s.language);
            let mut h = 0.0f32;
            for (i, e) in entries.iter().enumerate() {
                if i > 0 {
                    h += f * 0.75;
                }
                // Heading line + per-row (text line + 2px hairline)
                // + block gaps (heading-to-first-row and between rows).
                h += f * lh * 0.875 + e.len() as f32 * (f * lh + 4.0) + e.len() as f32 * (f * 0.25);
            }
            (w, h)
        }
        "donut" => {
            let rows = donut_rows(snaps, &alert_cfg, s);
            let w = donut_content_width(&rows, s);
            let legend_h =
                rows.len() as f32 * (f * lh * 0.875) + rows.len().saturating_sub(1) as f32 * 2.0;
            let h = donut_diameter(f) + f * 0.5 + legend_h;
            (w, h)
        }
        _ => {
            let w = shown as f32 * 52.0 + (shown - 1) as f32 * (f * 0.5);
            let h = entries
                .iter()
                .map(|e| {
                    let n = e.len() as f32;
                    if n == 0.0 {
                        16.0
                    } else {
                        16.0 + f * 0.25 + n * 4.0 + (n - 1.0) * (f * 0.25)
                    }
                })
                .fold(0.0f32, f32::max);
            (w, h)
        }
    };
    (
        (content_w + pad * 2.0).round(),
        (content_h + pad * 2.0).round(),
    )
}

/// One stacked mini-bar per quota window, in snapshot order (Antigravity:
/// Gemini weekly, Gemini 5h, Claude/GPT weekly). Each entry is
/// (remaining %, below-threshold) so color is decided per window, not by
/// the tightest one. A windowless snapshot keeps the single full bar.
/// Visible quota windows of one account as (label, remaining %,
/// below-threshold), in snapshot order. Shared by every layout;
/// `window_bars` is the label-less view the classic strip and tests use.
fn window_entries(
    snap: &ProviderSnapshot,
    alert_cfg: &core::alerts::AlertConfig,
    settings: &service::AppSettings,
) -> Vec<(String, f64, bool)> {
    if snap.windows.is_empty() {
        let limited = matches!(snap.status, core::SnapshotStatus::RateLimited { .. });
        return vec![(String::new(), 100.0, limited)];
    }
    snap.windows
        .iter()
        .filter_map(|w| {
            // Optional per-kind filters (Settings → Barra flotante → Funcionalidad).
            let shown = crate::panel::kind_visible(settings, w);
            if !shown {
                return None;
            }
            let remaining = w.remaining_percent();
            let below = alert_cfg
                .threshold_for(
                    snap.provider,
                    core::alerts::classify_window(&w.id, w.window_seconds),
                )
                .is_some_and(|t| remaining < t);
            Some((w.label.clone(), remaining, below))
        })
        .collect()
}

fn window_bars(
    snap: &ProviderSnapshot,
    alert_cfg: &core::alerts::AlertConfig,
    settings: &service::AppSettings,
) -> Vec<(f64, bool)> {
    window_entries(snap, alert_cfg, settings)
        .into_iter()
        .map(|(_label, remaining, below)| (remaining, below))
        .collect()
}

impl Render for WidgetView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let render_started = std::time::Instant::now();
        let s = current_settings(&self.shell.service);
        window.set_rem_size(px(s.font_size));
        let t = crate::themes::theme_tokens(&s.theme);
        let alert_cfg = s.alert_config();
        // Per-account widget visibility (Settings → Cuentas switches):
        // hidden accounts keep their snapshots for the panel but get
        // no segment in the floating bar.
        let configured: Vec<ProviderSnapshot> = configured_panel_snapshots(&self.snapshots)
            .into_iter()
            .filter(|snap| !s.is_widget_hidden(snap.provider, &snap.account_id))
            .collect();
        // Window exact-fit sizing is enforced by shell recreation in
        // fetch_and_publish when the desired size changes (live
        // resize() does not resize the painted surface on Windows).
        // Widget strip fits up to MAX_WIDGET_ACCOUNTS segments. The layout
        // setting picks the disposition; classic keeps the bar strip.
        let segments = if configured.is_empty() {
            div().child(
                div()
                    .text_sm()
                    .text_color(rgb(t.text_dim))
                    .child(self.locales.t(&self.lang, "app.title")),
            )
        } else {
            match self.shown_layout.as_str() {
                "rings" => rings_segments(&configured, &alert_cfg, &s, &t),
                "minimal" => {
                    minimal_segments(&configured, &alert_cfg, &s, &self.locales, &self.lang, &t)
                }
                "donut" => donut_segments(&configured, &alert_cfg, &s, &t),
                _ => classic_segments(&configured, &alert_cfg, &s, &t),
            }
        };
        // No background paint here: the kit Root's surface background
        // (alpha = widget_bg_opacity, set in apply_kit_theme) is what
        // shows through — painting our own alpha on top would double-apply.
        let mut widget_border = rgb(t.surface_edge);
        widget_border.a = s.widget_border_opacity as f32 / 100.0;
        // Auto-fit measure: an invisible canvas covering the content
        // wrapper records its laid-out bounds every frame; the
        // auto-fit watcher in widget_entity resizes the window to
        // content + uniform padding (native fit, no recreation).
        let measured = self.measured.clone();
        let measure_canvas = canvas(
            move |_, _, _| 0f32,
            move |bounds: Bounds<Pixels>, _, _window: &mut Window, _| {
                if let Ok(mut slot) = measured.lock() {
                    *slot = Some((f32::from(bounds.size.width), f32::from(bounds.size.height)));
                }
            },
        )
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .right(px(0.))
        .bottom(px(0.));
        let mut element = div()
            .id(SharedString::from("widget-root"))
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .p(px(s.font_size * 0.75))
            .rounded(px(crate::shell::WINDOW_RADIUS_PX))
            .overflow_hidden()
            .font_family(SharedString::from(crate::themes::resolve_font_family(
                &s.font, false,
            )))
            .border_1()
            .border_color(widget_border)
            .text_color(rgb(t.text))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _window, _cx| {
                    this.down_pos = Some(event.position);
                    this.dragged = false;
                    this.drag_watch
                        .store(true, std::sync::atomic::Ordering::Relaxed);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _event: &MouseDownEvent, _window, cx| {
                    crate::shell::toggle_panel(cx, &this.shell, None);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, _window, cx| {
                    // Toggle on mouse-up, not on_click: the root is a Drag
                    // control area, and the platform window-move loop
                    // consumes the click event, so on_click never fires.
                    if let Some(down) = this.down_pos {
                        let dx = (event.position.x - down.x).abs();
                        let dy = (event.position.y - down.y).abs();
                        if dx > px(6.0) || dy > px(6.0) {
                            this.dragged = true;
                        }
                    }
                    let was_drag = this.dragged;
                    this.down_pos = None;
                    this.dragged = false;
                    this.drag_watch
                        .store(false, std::sync::atomic::Ordering::Relaxed);
                    if was_drag {
                        // Position persistence runs in widget_entity's
                        // watcher loop: after a platform move-loop drag,
                        // GPUI never delivers this mouse_up, so saving
                        // here would never happen.
                    } else {
                        crate::shell::toggle_panel(cx, &this.shell, None);
                    }
                }),
            )
            .child(div().relative().child(segments).child(measure_canvas));
        // Locked widgets keep click-to-open-panel but lose the drag
        // control area (the window is always created movable; the
        // lock is enforced live here and in the position watcher).
        if !s.widget_position_locked {
            element = element.window_control_area(WindowControlArea::Drag);
        }
        tracing::debug!(
            surface = "widget",
            ms = render_started.elapsed().as_millis() as u64,
            "render done"
        );
        element
    }
}

/// "Provider · account" heading for the minimal/donut layouts; the
/// account label is dropped when it is the implicit default account.
fn account_heading(snap: &ProviderSnapshot) -> String {
    match &snap.account_label {
        Some(label) if !label.is_empty() && label != "default" => {
            format!("{} · {label}", snap.provider.display_name())
        }
        _ => snap.provider.display_name().to_string(),
    }
}

/// Parser window labels may be i18n keys ("window.claudeWeekly");
/// translate dotted keys, pass raw names through (same rule as notify).
fn translate_window_label(locales: &crate::i18n::Locales, lang: &str, label: &str) -> String {
    if label.contains('.') {
        locales.t(lang, label)
    } else {
        label.to_string()
    }
}

/// Classic disposition: one 52px segment per account, icon over one
/// stacked mini-bar per quota window.
fn classic_segments(
    configured: &[ProviderSnapshot],
    alert_cfg: &core::alerts::AlertConfig,
    s: &service::AppSettings,
    t: &crate::themes::ThemeTokens,
) -> Div {
    let mut segments = div().flex().gap_2();
    for snap in configured.iter().take(MAX_WIDGET_ACCOUNTS) {
        // Stack one mini-bar per window (Gemini above Claude on
        // Antigravity) instead of only the tightest window.
        let mut bars = div().flex().flex_col().gap_1();
        for (bar_remaining, below) in window_bars(snap, alert_cfg, s) {
            let mut fill = rgb(if below { t.critical } else { t.accent });
            fill.a = s.widget_bars_opacity as f32 / 100.0;
            bars = bars.child(
                div()
                    .w(px(44.0))
                    .h(px(4.0))
                    .rounded_full()
                    .bg(rgb(t.bar_track))
                    .child(
                        div()
                            .h_full()
                            .w(px(44.0 * (bar_remaining / 100.0) as f32))
                            .rounded_full()
                            .bg(fill),
                    ),
            );
        }
        segments = segments.child(
            div()
                .w(px(52.0))
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .w(px(16.0))
                        .h(px(16.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(s.widget_icons_opacity as f32 / 100.0)
                        .child(crate::panel::provider_icon(snap.provider, t.text)),
                )
                .child(bars),
        );
    }
    segments
}

/// Stroke one circular arc (sampled polyline) sweeping clockwise from
/// `start_deg` (0 = east, -90 = top). Same canvas pattern as charts.rs.
fn paint_arc(
    window: &mut Window,
    center: Point<Pixels>,
    radius: f32,
    width: f32,
    color: u32,
    alpha: f32,
    start_deg: f32,
    sweep_deg: f32,
) {
    if sweep_deg <= 0.0 || radius <= 0.0 {
        return;
    }
    let mut paint = rgb(color);
    paint.a = alpha;
    let mut builder = PathBuilder::stroke(px(width));
    let steps = ((sweep_deg / 4.0).ceil() as i32).max(1);
    for i in 0..=steps {
        let angle = (start_deg + sweep_deg * i as f32 / steps as f32).to_radians();
        let p = point(
            center.x + px(radius * angle.cos()),
            center.y + px(radius * angle.sin()),
        );
        if i == 0 {
            builder.move_to(p);
        } else {
            builder.line_to(p);
        }
    }
    if let Ok(path) = builder.build() {
        window.paint_path(path, paint);
    }
}

/// One remaining-percent ring: track circle plus the filled arc,
/// both painted on a square canvas (same pattern as charts.rs).
fn ring_canvas(remaining: f64, color: u32, track: u32, bars_alpha: f32) -> Canvas<f32> {
    let sweep = (remaining.clamp(0.0, 100.0) / 100.0) as f32 * 360.0;
    canvas(
        move |_, _, _| 0f32,
        move |bounds: Bounds<Pixels>, _, window: &mut Window, _| {
            let stroke = 3.5;
            let center = point(
                bounds.origin.x + bounds.size.width * 0.5,
                bounds.origin.y + bounds.size.height * 0.5,
            );
            let radius = f32::from(bounds.size.width) * 0.5 - stroke * 0.5;
            paint_arc(window, center, radius, stroke, track, 0.35, -90.0, 360.0);
            paint_arc(
                window, center, radius, stroke, color, bars_alpha, -90.0, sweep,
            );
        },
    )
    .size_full()
}

/// Rings disposition (reference 1): classic segment columns, but one
/// ring with its percent inside per quota window instead of a bar.
fn rings_segments(
    configured: &[ProviderSnapshot],
    alert_cfg: &core::alerts::AlertConfig,
    s: &service::AppSettings,
    t: &crate::themes::ThemeTokens,
) -> Div {
    let mono = SharedString::from(crate::themes::resolve_font_family(&s.mono_font, true));
    let mut row = div().flex().gap_2();
    for snap in configured.iter().take(MAX_WIDGET_ACCOUNTS) {
        let mut col = div()
            .w(px(64.0))
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .child(
                div()
                    .w(px(16.0))
                    .h(px(16.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(s.widget_icons_opacity as f32 / 100.0)
                    .child(crate::panel::provider_icon(snap.provider, t.text)),
            );
        for (_label, remaining, below) in window_entries(snap, alert_cfg, s) {
            let color = if below { t.critical } else { t.accent };
            col = col.child(
                div()
                    .relative()
                    .w(px(38.0))
                    .h(px(38.0))
                    .child(ring_canvas(
                        remaining,
                        color,
                        t.bar_track,
                        s.widget_bars_opacity as f32 / 100.0,
                    ))
                    .child(
                        div()
                            .absolute()
                            .left(px(0.))
                            .top(px(0.))
                            .right(px(0.))
                            .bottom(px(0.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_xs()
                                    .text_color(rgb(t.text))
                                    .child(format!("{remaining:.0}%")),
                            ),
                    ),
            );
        }
        row = row.child(col);
    }
    row
}

/// Minimal disposition (reference 2): typographic column, one block
/// per account — dim heading, then per window a label, a large
/// percent, and a hairline progress row. No sparklines: the widget
/// only carries current snapshots, not history series.
fn minimal_segments(
    configured: &[ProviderSnapshot],
    alert_cfg: &core::alerts::AlertConfig,
    s: &service::AppSettings,
    locales: &crate::i18n::Locales,
    lang: &str,
    t: &crate::themes::ThemeTokens,
) -> Div {
    let width = minimal_column_width(configured, alert_cfg, s, locales, lang);
    let mono = SharedString::from(crate::themes::resolve_font_family(&s.mono_font, true));
    // Hairline spans the full content column (root padding is outside).
    let track_w = width;
    let mut col = div()
        .flex()
        .flex_col()
        .w(px(width))
        .gap(px(s.font_size * 0.75));
    for snap in configured.iter().take(MAX_WIDGET_ACCOUNTS) {
        let mut block = div().flex().flex_col().gap(px(s.font_size * 0.25)).child(
            div()
                .text_sm()
                .text_color(rgb(t.text_dim))
                .child(account_heading(snap)),
        );
        for (label, remaining, below) in window_entries(snap, alert_cfg, s) {
            let mut fill = rgb(if below { t.critical } else { t.accent });
            fill.a = s.widget_bars_opacity as f32 / 100.0;
            block = block.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_xs()
                                    .text_color(rgb(t.text_dim))
                                    .child(translate_window_label(locales, lang, &label)),
                            )
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_base()
                                    .text_color(rgb(t.text))
                                    .child(format!("{remaining:.0}%")),
                            ),
                    )
                    .child(
                        div()
                            .w(px(track_w))
                            .h(px(2.0))
                            .rounded_full()
                            .bg(rgb(t.bar_track))
                            .child(
                                div()
                                    .h_full()
                                    .w(px(track_w * (remaining.clamp(0.0, 100.0) / 100.0) as f32))
                                    .rounded_full()
                                    .bg(fill),
                            ),
                    ),
            );
        }
        col = col.child(block);
    }
    col
}

/// Donut disposition (reference 3): concentric rings, one per account
/// (tightest visible window, outermost first), tightest overall
/// percent in the center, and a symmetric legend under the rings
/// (color chip + account + percent per ring). Side callouts were
/// dropped: they collided with the center readout and overflowed
/// the window edges asymmetrically.
fn donut_segments(
    configured: &[ProviderSnapshot],
    alert_cfg: &core::alerts::AlertConfig,
    s: &service::AppSettings,
    t: &crate::themes::ThemeTokens,
) -> Div {
    let size = donut_diameter(s.font_size);
    let mono = SharedString::from(crate::themes::resolve_font_family(&s.mono_font, true));
    let rings = donut_rows(configured, alert_cfg, s);
    let overall = rings.iter().map(|r| r.1).fold(100.0f64, f64::min);
    let canvas_data: Vec<(f32, u32)> = rings
        .iter()
        .map(|r| {
            (
                (r.1 / 100.0) as f32,
                if r.2 { t.critical } else { t.accent },
            )
        })
        .collect();
    let track = t.bar_track;
    let alpha = s.widget_bars_opacity as f32 / 100.0;
    let total_w = donut_content_width(&rings, s);
    let root = div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(s.font_size * 0.5))
        .w(px(total_w))
        .child(
            div()
                .relative()
                .w(px(size))
                .h(px(size))
                .child(
                    canvas(
                        move |_, _, _| 0f32,
                        move |bounds: Bounds<Pixels>, _, window: &mut Window, _| {
                            let w = f32::from(bounds.size.width);
                            let h = f32::from(bounds.size.height);
                            let center = point(
                                bounds.origin.x + bounds.size.width * 0.5,
                                bounds.origin.y + bounds.size.height * 0.5,
                            );
                            let stroke = (w.min(h) * 0.09).max(6.0);
                            let gap = stroke * 0.35;
                            let mut radius = w.min(h) * 0.5 - stroke * 0.5;
                            for (frac, color) in &canvas_data {
                                paint_arc(window, center, radius, stroke, track, 0.5, -90.0, 360.0);
                                paint_arc(
                                    window,
                                    center,
                                    radius,
                                    stroke,
                                    *color,
                                    alpha,
                                    -90.0,
                                    frac.clamp(0.0, 1.0) * 360.0,
                                );
                                radius -= stroke + gap;
                            }
                        },
                    )
                    .size_full(),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(0.))
                        .top(px(0.))
                        .right(px(0.))
                        .bottom(px(0.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_base()
                                .text_color(rgb(t.text))
                                .child(format!("{overall:.0}%")),
                        ),
                ),
        );
    // Symmetric legend under the rings: one row per account, ring
    // color chip + name + percent. Same accounts in the same order
    // as the rings (outermost first).
    let mut legend = div().flex().flex_col().w(px(total_w)).gap(px(2.0));
    for (name, remaining, below) in &rings {
        let chip = if *below { t.critical } else { t.accent };
        legend = legend.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().w(px(8.0)).h(px(8.0)).rounded_full().bg(rgb(chip)))
                .child(
                    div()
                        .flex_1()
                        .text_xs()
                        .text_color(rgb(t.text_dim))
                        .child(name.clone()),
                )
                .child(
                    div()
                        .font_family(mono.clone())
                        .text_sm()
                        .text_color(rgb(t.text))
                        .child(format!("{remaining:.0}%")),
                ),
        );
    }
    root.child(legend)
}

#[cfg(test)]
mod tests {
    use super::{autofit_needs_check, widget_size, window_bars};
    use core::{ProviderId, ProviderSnapshot, QuotaWindow, SnapshotStatus};

    fn snap(windows: Vec<QuotaWindow>) -> ProviderSnapshot {
        ProviderSnapshot {
            provider: ProviderId::Antigravity,
            account_id: "default".to_string(),
            account_label: None,
            auth_method: Some("oauth".to_string()),
            plan: None,
            windows,
            balances: vec![],
            status: SnapshotStatus::Ok,
            fetched_at_unix: 0,
            stale: false,
            detail: None,
            detail_value: None,
        }
    }

    fn win(id: &str, used: f64) -> QuotaWindow {
        QuotaWindow {
            id: id.to_string(),
            label: id.to_string(),
            used_percent: used,
            resets_at_unix: None,
            window_seconds: None,
        }
    }

    fn settings_for(layout: &str) -> service::AppSettings {
        let mut s = service::AppSettings::default();
        s.font_size = 14.0;
        s.widget_layout = layout.to_string();
        s
    }

    fn account(
        provider: ProviderId,
        label: Option<&str>,
        wins: Vec<(&str, f64)>,
    ) -> ProviderSnapshot {
        let mut snap = snap(wins.iter().map(|(id, used)| win(id, *used)).collect());
        snap.provider = provider;
        snap.account_label = label.map(|l| l.to_string());
        snap
    }

    #[test]
    fn windowless_rate_limited_snapshot_marks_fallback_bar_critical() {
        let mut s = snap(vec![]);
        assert_eq!(
            super::window_bars(
                &s,
                &core::alerts::AlertConfig::default(),
                &settings_for("classic")
            ),
            vec![(100.0, false)]
        );
        s.status = SnapshotStatus::RateLimited {
            retry_after_secs: Some(600),
        };
        assert_eq!(
            super::window_bars(
                &s,
                &core::alerts::AlertConfig::default(),
                &settings_for("classic")
            ),
            vec![(100.0, true)]
        );
    }

    #[test]
    fn widget_size_covers_fifth_provider() {
        let five = vec![
            account(ProviderId::Antigravity, None, vec![("a", 10.0)]),
            account(ProviderId::Claude, None, vec![("a", 20.0)]),
            account(ProviderId::Codex, None, vec![("a", 30.0)]),
            account(ProviderId::Kimi, None, vec![("a", 40.0)]),
            account(ProviderId::OpenCode, None, vec![("a", 50.0)]),
        ];
        // Classic: 5 × 52px segments + 4 × 7px gaps + 2 × 10.5px padding.
        assert_eq!(widget_size(&five, &settings_for("classic")), (309.0, 45.0));
    }

    #[test]
    fn widget_size_fits_content_without_empty_space() {
        // Box model: size = rendered content + uniform pad
        // (0.75*font = 10.5px per side at font 14) on both axes.
        let three = vec![
            account(
                ProviderId::Claude,
                None,
                vec![("a", 0.0), ("b", 50.0), ("c", 100.0)],
            ),
            account(
                ProviderId::Codex,
                None,
                vec![("a", 0.0), ("b", 50.0), ("c", 100.0)],
            ),
            account(
                ProviderId::Kimi,
                None,
                vec![("a", 0.0), ("b", 50.0), ("c", 100.0)],
            ),
        ];
        let one = vec![account(ProviderId::Claude, None, vec![("a", 0.0)])];
        // Classic: 52px segments; height from tallest account.
        assert_eq!(widget_size(&three, &settings_for("classic")), (191.0, 60.0));
        assert_eq!(widget_size(&one, &settings_for("classic")), (73.0, 45.0));
        // Unknown layouts fall back to classic.
        assert_eq!(widget_size(&three, &settings_for("bogus")), (191.0, 60.0));
        // Rings: 64px segments, 38px ring per window.
        assert_eq!(widget_size(&three, &settings_for("rings")), (227.0, 162.0));
        assert_eq!(widget_size(&one, &settings_for("rings")), (85.0, 79.0));
        // Minimal/donut accounts mirroring real label lengths.
        let minimal_accounts = vec![
            account(ProviderId::Kimi, None, vec![("5 horas", 100.0)]),
            account(
                ProviderId::Antigravity,
                Some("Salema"),
                vec![
                    ("Límite semanal de Gemini", 0.0),
                    ("Límite de 5 horas de Gemini", 0.0),
                    ("Límite semanal de Claude/GPT", 100.0),
                ],
            ),
            account(
                ProviderId::Antigravity,
                Some("Hitsu"),
                vec![
                    ("Límite semanal de Gemini", 0.0),
                    ("Límite de 5 horas de Gemini", 0.0),
                    ("Límite semanal de Claude/GPT", 90.0),
                    ("Límite de 5 horas de Claude/GPT", 0.0),
                ],
            ),
        ];
        assert_eq!(
            widget_size(&minimal_accounts, &settings_for("minimal")),
            (240.0, 343.0)
        );
        assert_eq!(
            widget_size(&minimal_accounts, &settings_for("donut")),
            (197.0, 267.0)
        );
        assert_eq!(widget_size(&one, &settings_for("donut")), (197.0, 224.0));
        // Empty state keeps room for the app title in every layout.
        assert_eq!(widget_size(&[], &settings_for("classic")), (120.0, 41.0));
        assert_eq!(widget_size(&[], &settings_for("donut")), (120.0, 41.0));
        // Segment display is capped at six however many are configured.
        let six: Vec<_> = (0..6)
            .map(|_| {
                account(
                    ProviderId::Claude,
                    None,
                    vec![("a", 0.0), ("b", 0.0), ("c", 0.0)],
                )
            })
            .collect();
        let mut seven = six.clone();
        seven.push(one[0].clone());
        assert_eq!(
            widget_size(&seven, &settings_for("rings")),
            widget_size(&six, &settings_for("rings"))
        );
    }

    #[test]
    fn window_bars_stack_every_window_in_order_with_per_window_threshold() {
        // Antigravity shape: Gemini weekly on top, Gemini 5h, then the
        // Claude/GPT weekly bucket — each bar flags its own threshold.
        let s = snap(vec![
            win("Gemini Models:gemini-weekly", 30.0),
            win("Gemini Models:gemini-5h", 95.0),
            win("Claude and GPT models:3p-weekly", 100.0),
        ]);
        let cfg = core::alerts::AlertConfig::default();
        assert_eq!(
            window_bars(&s, &cfg, &service::AppSettings::default()),
            vec![(70.0, false), (5.0, true), (0.0, true)]
        );
        // No windows: a single full placeholder bar, as before.
        assert_eq!(
            window_bars(&snap(vec![]), &cfg, &service::AppSettings::default()),
            vec![(100.0, false)]
        );
    }

    #[test]
    fn autofit_check_only_fires_on_new_measurement_or_settings_version() {
        let m = Some((266.0, 78.0));
        // Nothing measured yet: never wake the window thread.
        assert!(!autofit_needs_check(m, 3, None, 3));
        // First sight of a measurement: check once.
        assert!(autofit_needs_check(None, 3, m, 3));
        // Steady state: same measurement, same settings version — stay parked.
        assert!(!autofit_needs_check(m, 3, m, 3));
        // Settings changed (font size moves padding/content): check again.
        assert!(autofit_needs_check(m, 3, m, 4));
        // Content resized: check again.
        assert!(autofit_needs_check(m, 3, Some((266.0, 90.0)), 3));
    }
}

/// Whether the auto-fit watcher must wake the window thread for a check:
/// only on the first measured size, a changed measurement, or a settings
/// version bump (font size moves padding/content even at the same
/// measurement). Steady state stays parked in the background executor.
fn autofit_needs_check(
    last_seen: Option<(f32, f32)>,
    last_version: u64,
    measured: Option<(f32, f32)>,
    version: u64,
) -> bool {
    measured.is_some() && (last_seen != measured || last_version != version)
}

pub(crate) fn widget_entity(
    window: &mut Window,
    cx: &mut App,
    shell: &Arc<crate::shell::Shell>,
) -> gpui::Entity<WidgetView> {
    let lang = current_settings(&shell.service).language;
    let view = cx.new(|_| WidgetView::new(shell.clone(), lang, Locales::load()));
    let task_state = shell.service.clone();
    let pos_shell = shell.clone();
    let drag_watch = view.read(cx).drag_watch.clone();
    let window_handle = window.window_handle();
    let fit_handle = window.window_handle();
    let fit_shell = shell.clone();
    let measured = view.read(cx).measured.clone();
    let fit_drag_watch = drag_watch.clone();
    view.update(cx, |_, cx| {
        WidgetView::spawn_refresh(task_state, cx);
        // Position watcher: after a platform move-loop drag GPUI never
        // delivers mouse_up, so persistence polls the window origin and
        // saves once it stays put (250ms x2). Baseline is the spawn
        // position, so nothing is written until the user actually moves it.
        cx.spawn(async move |_this, cx| {
            let mut saved = current_settings(&pos_shell.service).widget_position;
            let mut pending: Option<(i32, i32)> = None;
            let mut stable_polls: u32 = 0;
            // Set when this press actually persisted a new position; only
            // then may the watcher disarm itself after ~1 s stable. A
            // press held still has saved nothing, so the watch stays armed
            // until the drag/release it is waiting for.
            let mut saved_this_press = false;
            let mut last_idle_poll = std::time::Instant::now()
                .checked_sub(std::time::Duration::from_secs(2))
                .unwrap_or_else(std::time::Instant::now);
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                let armed = drag_watch.load(std::sync::atomic::Ordering::Relaxed);
                if !armed {
                    saved_this_press = false;
                    if pending.is_none() {
                        // Idle: poll at most every 2 s instead of never —
                        // a release landing before the next armed poll, or
                        // a window-manager move with no press, is still
                        // observed (then persisted via `pending` at full
                        // cadence) instead of reverting on restart.
                        if last_idle_poll.elapsed() < std::time::Duration::from_secs(2) {
                            continue;
                        }
                        last_idle_poll = std::time::Instant::now();
                    }
                }
                let pos = window_handle.update(cx, |_view, window, _cx| {
                    let origin = window.bounds().origin;
                    (f32::from(origin.x) as i32, f32::from(origin.y) as i32)
                });
                let Ok(pos) = pos else {
                    tracing::debug!("widget position watcher: window update failed, stopping");
                    break; // widget window closed: stop watching
                };
                if current_settings(&pos_shell.service).widget_position_locked {
                    // Locked: adopt the origin as the new baseline
                    // (spawn snap, monitor changes) but never persist
                    // position moves to settings.
                    saved = Some(pos);
                    pending = None;
                    continue;
                }
                tracing::trace!(?pos, saved = ?saved, "widget position poll");
                if saved.is_none() && pending.is_none() {
                    saved = Some(pos);
                    continue;
                }
                if Some(pos) == saved {
                    pending = None;
                    stable_polls += 1;
                    if saved_this_press && stable_polls >= 4 {
                        // ~1 s unmoved after this press saved a position:
                        // disarm until the next mouse-down. Covers the
                        // move-loop case where mouse_up never arrives; a
                        // resume afterwards is still caught by the 2 s
                        // idle poll above.
                        drag_watch.store(false, std::sync::atomic::Ordering::Relaxed);
                        saved_this_press = false;
                        stable_polls = 0;
                    }
                    continue;
                }
                stable_polls = 0;
                if pending == Some(pos) {
                    let _ = service::settings_update(
                        &pos_shell.service,
                        service::SettingsPatch {
                            widget_position: Some(Some(pos)),
                            ..Default::default()
                        },
                    );
                    tracing::debug!(?pos, "widget position saved");
                    saved = Some(pos);
                    saved_this_press = true;
                    pending = None;
                } else {
                    pending = Some(pos);
                }
            }
        })
        .detach();
        // Auto-fit watcher (native measurement): GPUI windows do not
        // shrink-to-fit by themselves and `window.resize()` does not
        // resize the painted surface on Windows, so: measure the
        // rendered content (measure canvas in render records the
        // segments wrapper bounds every frame) and, when it changes,
        // recreate the window once at the measured size, anchored at
        // the captured physical top-left. Lock/layer changes do not
        // alter the measured size, so they never recreate.
        cx.spawn(async move |_this, cx| {
            // Seed from the shared applied-size slot: after a
            // recreation the new watcher must recognize the desired
            // size as already applied even if the OS clamped the
            // window to a larger minimum (else: recreate loop).
            let mut last_applied: Option<(f32, f32)> = fit_shell
                .widget_applied_size
                .lock()
                .ok()
                .and_then(|slot| *slot);
            // Last measurement + settings version that completed a check.
            // Polls finding neither changed stay parked in the background
            // instead of waking the window thread 4x/s forever.
            let mut last_seen: Option<(f32, f32)> = None;
            let mut last_version = service::settings_version(&fit_shell.service);
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                // Cheap gate first: read the measured slot + settings
                // version without waking the window thread. Only a changed
                // measurement or settings version earns a window update.
                let measured_snapshot = measured.lock().ok().and_then(|slot| *slot);
                let version = service::settings_version(&fit_shell.service);
                if !autofit_needs_check(last_seen, last_version, measured_snapshot, version) {
                    continue;
                }
                let polled = fit_handle.update(cx, |_view, window, _cx| {
                    let measured_now = measured.lock().ok().and_then(|slot| *slot);
                    let inner = match window.inner_window_bounds() {
                        gpui::WindowBounds::Windowed(bounds) => bounds.size,
                        _ => window.bounds().size,
                    };
                    (
                        measured_now,
                        (f32::from(inner.width), f32::from(inner.height)),
                    )
                });
                let Ok((measured_now, inner_size)) = polled else {
                    break; // widget window closed: stop watching
                };
                let Some((content_w, content_h)) = measured_now else {
                    continue;
                };
                let pad = current_settings(&fit_shell.service).font_size * 0.75;
                let desired = (content_w + pad * 2.0, content_h + pad * 2.0);
                // A check counts as completed (measurement + version marked
                // seen) in every branch except the mid-drag defer below, so
                // a drag-blocked recreation retries on the next poll while
                // steady state stays parked.
                let mut defer = false;
                if last_applied == Some(desired) {
                    // Already applied at exactly this size.
                } else if (desired.0 - inner_size.0).abs() < 2.0
                    && (desired.1 - inner_size.1).abs() < 2.0
                {
                    // Compare against the INNER (client) size: desired is
                    // a client size. Comparing against outer frame bounds
                    // mismatches by the frame delta forever (recreate loop,
                    // see omnibar.log WindowId spam).
                    last_applied = Some(desired);
                    if let Ok(mut slot) = fit_shell.widget_applied_size.lock() {
                        *slot = Some(desired);
                    }
                } else if last_applied.is_some_and(|(lw, lh)| {
                    (desired.0 - lw).abs() < 2.0 && (desired.1 - lh).abs() < 2.0
                }) {
                    // Within tolerance of the last applied size.
                } else {
                    // Never recreate mid-drag (widget or panel): closing
                    // windows while GPUI processes move events correlates
                    // with borrow errors and a fail-fast crash (2026-12-13).
                    let panel_dragging =
                        fit_shell.panel_dragging.lock().map(|d| *d).unwrap_or(false);
                    if panel_dragging || fit_drag_watch.load(std::sync::atomic::Ordering::Relaxed) {
                        defer = true;
                    } else {
                        cx.update(|cx| {
                            crate::shell::recreate_widget_sized(cx, &fit_shell, desired)
                        });
                        last_applied = Some(desired);
                    }
                }
                if !defer {
                    last_seen = Some((content_w, content_h));
                    last_version = version;
                }
            }
        })
        .detach();
    });
    view
}
