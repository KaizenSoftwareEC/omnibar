//! GPUI widget bar: 288px-wide surface (height grows with the tallest
//! window stack) with per-account mini segments (brand icon + one
//! stacked bar per quota window) and the worst-provider line.
//! Draggable by the surface itself (clicks after a >6px drag are
//! suppressed); a plain click opens the panel. Sparkline/chart detail is
//! T12; the bar itself is the at-a-glance surface.

use crate::i18n::Locales;
use crate::shell::Shell;
use core::{configured_panel_snapshots, ProviderSnapshot};
use gpui::{
    div, px, rgb, App, AppContext, Context, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, SharedString, Styled,
    Window, WindowControlArea,
};
use service::{compute_snapshots, current_settings, AppState};
use std::sync::Arc;

pub struct WidgetView {
    shell: Arc<Shell>,
    pub lang: String,
    locales: Locales,
    pub snapshots: Vec<ProviderSnapshot>,
    down_pos: Option<Point<Pixels>>,
    dragged: bool,
}

impl WidgetView {
    pub fn new(shell: Arc<Shell>, lang: String, locales: Locales) -> Self {
        let snapshots = shell
            .last_snapshots
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        Self {
            shell,
            lang,
            locales,
            snapshots,
            down_pos: None,
            dragged: false,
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

/// One stacked mini-bar per quota window, in snapshot order (Antigravity:
/// Gemini weekly, Gemini 5h, Claude/GPT weekly). Each entry is
/// (remaining %, below-threshold) so color is decided per window, not by
/// the tightest one. A windowless snapshot keeps the single full bar.
fn window_bars(snap: &ProviderSnapshot, alert_cfg: &core::alerts::AlertConfig) -> Vec<(f64, bool)> {
    if snap.windows.is_empty() {
        return vec![(100.0, false)];
    }
    snap.windows
        .iter()
        .map(|w| {
            let remaining = w.remaining_percent();
            let below = alert_cfg
                .threshold_for(
                    snap.provider,
                    core::alerts::classify_window(&w.id, w.window_seconds),
                )
                .is_some_and(|t| remaining < t);
            (remaining, below)
        })
        .collect()
}

/// Tightest window across *all* configured snapshots — not just the
/// four segments the strip can display — as (snapshot index, window id,
/// remaining %). Ties keep the first snapshot. The display cap is a
/// layout constraint and must not hide an exhausted later account.
fn worst_window(snaps: &[ProviderSnapshot]) -> Option<(usize, String, f64)> {
    let mut worst: Option<(usize, String, f64)> = None;
    for (idx, snap) in snaps.iter().enumerate() {
        let Some(w) = snap.windows.iter().min_by(|a, b| {
            a.remaining_percent()
                .partial_cmp(&b.remaining_percent())
                .unwrap_or(std::cmp::Ordering::Equal)
        }) else {
            continue;
        };
        let remaining = w.remaining_percent();
        let better = match &worst {
            None => true,
            Some((_, _, pct)) => remaining < *pct,
        };
        if better {
            worst = Some((idx, w.id.clone(), remaining));
        }
    }
    worst
}

impl Render for WidgetView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let render_started = std::time::Instant::now();
        let s = current_settings(&self.shell.service);
        window.set_rem_size(px(s.font_size));
        let t = crate::themes::theme_tokens(&s.theme);
        let alert_cfg = s.alert_config();
        let configured = configured_panel_snapshots(&self.snapshots);
        let mut segments = div().flex().gap_2();
        // Widget strip fits at most four account segments.
        for snap in configured.iter().take(4) {
            // Stack one mini-bar per window (Gemini above Claude on
            // Antigravity) instead of only the tightest window.
            let mut bars = div().flex().flex_col().gap_1();
            for (bar_remaining, below) in window_bars(snap, &alert_cfg) {
                let fill = if below { t.critical } else { t.accent };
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
                                .bg(rgb(fill)),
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
                    .child(crate::panel::provider_icon(snap.provider))
                    .child(bars),
            );
        }
        if configured.is_empty() {
            segments = segments.child(
                div()
                    .text_sm()
                    .text_color(rgb(t.text_dim))
                    .child(self.locales.t(&self.lang, "app.title")),
            );
        }
        // Worst case scans every configured account, even those whose
        // segment does not fit in the strip.
        let worst_win = worst_window(&configured);
        let worst_line = match &worst_win {
            Some((idx, window_id, pct)) => {
                let snap = &configured[*idx];
                let name = match &snap.account_label {
                    Some(label) => format!("{} · {}", snap.provider.display_name(), label),
                    None => snap.provider.display_name().to_string(),
                };
                let window_label = snap
                    .windows
                    .iter()
                    .find(|w| &w.id == window_id)
                    .map(|w| {
                        if w.label.contains('.') {
                            self.locales.t(&self.lang, &w.label)
                        } else {
                            w.label.clone()
                        }
                    })
                    .unwrap_or_default();
                format!("{name} {window_label} {pct:.0}%")
            }
            None => String::new(),
        };
        let spark_points: Vec<(i64, f64)> = match &worst_win {
            Some((idx, window_id, _)) => {
                let worst_snap = &configured[*idx];
                let provider = worst_snap.provider;
                let account_id = &worst_snap.account_id;
                let now = service::now_unix();
                let mut pts: Vec<(i64, f64)> = self
                    .shell
                    .service
                    .history
                    .lock()
                    .map(|h| {
                        h.iter()
                            .filter(|s| {
                                s.provider == provider
                                    && &s.account_id == account_id
                                    && &s.window_id == window_id
                                    && s.sampled_at_unix >= now - 86_400
                            })
                            .map(|s| (s.sampled_at_unix, s.used_percent))
                            .collect()
                    })
                    .unwrap_or_default();
                pts.sort_by_key(|p| p.0);
                pts
            }
            None => Vec::new(),
        };

        let element = div()
            .id(SharedString::from("widget-root"))
            .size_full()
            .flex()
            .flex_col()
            .gap_1()
            .px_2()
            .py_1()
            .rounded(px(8.0))
            .overflow_hidden()
            .bg(rgb(t.bg))
            .font_family(SharedString::from(crate::themes::resolve_font_family(
                &s.font, false,
            )))
            .border_1()
            .border_color(rgb(t.surface_edge))
            .text_color(rgb(t.text))
            .cursor_pointer()
            .window_control_area(WindowControlArea::Drag)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _window, _cx| {
                    this.down_pos = Some(event.position);
                    this.dragged = false;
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
            .child(segments)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(t.text_dim))
                            .child(worst_line),
                    )
                    .child(if spark_points.len() >= 2 {
                        div()
                            .w(px(72.0))
                            .h(px(18.0))
                            .child(crate::charts::sparkline(spark_points, t.accent))
                    } else {
                        div()
                    }),
            );
        tracing::debug!(
            surface = "widget",
            ms = render_started.elapsed().as_millis() as u64,
            "render done"
        );
        element
    }
}

#[cfg(test)]
mod tests {
    use super::window_bars;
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

    fn acct_snap(account: &str, used: f64) -> ProviderSnapshot {
        let mut s = snap(vec![win("5h", used)]);
        s.account_id = account.to_string();
        s
    }

    #[test]
    fn worst_window_scans_beyond_displayed_four() {
        // The strip displays only 4 segments, but the worst case must
        // still surface an exhausted 5th/6th account.
        let snaps: Vec<ProviderSnapshot> = (0..6)
            .map(|i| acct_snap(&format!("acc-{i}"), if i == 5 { 100.0 } else { 10.0 }))
            .collect();
        assert_eq!(
            super::worst_window(&snaps),
            Some((5, "5h".to_string(), 0.0))
        );
        // Ties keep the first account, matching prior scan semantics.
        let snaps: Vec<ProviderSnapshot> = (0..3)
            .map(|i| acct_snap(&format!("acc-{i}"), 90.0))
            .collect();
        assert_eq!(
            super::worst_window(&snaps),
            Some((0, "5h".to_string(), 10.0))
        );
        assert_eq!(super::worst_window(&[]), None);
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
            window_bars(&s, &cfg),
            vec![(70.0, false), (5.0, true), (0.0, true)]
        );
        // No windows: a single full placeholder bar, as before.
        assert_eq!(window_bars(&snap(vec![]), &cfg), vec![(100.0, false)]);
    }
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
    let window_handle = window.window_handle();
    view.update(cx, |_, cx| {
        WidgetView::spawn_refresh(task_state, cx);
        // Position watcher: after a platform move-loop drag GPUI never
        // delivers mouse_up, so persistence polls the window origin and
        // saves once it stays put (250ms x2). Baseline is the spawn
        // position, so nothing is written until the user actually moves it.
        cx.spawn(async move |_this, cx| {
            let mut saved = current_settings(&pos_shell.service).widget_position;
            let mut pending: Option<(i32, i32)> = None;
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                let pos = window_handle.update(cx, |_view, window, _cx| {
                    let origin = window.bounds().origin;
                    (f32::from(origin.x) as i32, f32::from(origin.y) as i32)
                });
                let Ok(pos) = pos else {
                    tracing::debug!("widget position watcher: window update failed, stopping");
                    break; // widget window closed: stop watching
                };
                tracing::trace!(?pos, saved = ?saved, "widget position poll");
                if saved.is_none() && pending.is_none() {
                    saved = Some(pos);
                    continue;
                }
                if Some(pos) == saved {
                    pending = None;
                    continue;
                }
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
                    pending = None;
                } else {
                    pending = Some(pos);
                }
            }
        })
        .detach();
    });
    view
}
