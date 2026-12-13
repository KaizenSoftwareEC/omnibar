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
    /// Armed by mouse-down (see the position watcher in `widget_entity`):
    /// the watcher only polls the window origin while a drag may be in
    /// progress, instead of forcing a main-thread update 4x/s forever.
    drag_watch: Arc<std::sync::atomic::AtomicBool>,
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
            drag_watch: Arc::new(std::sync::atomic::AtomicBool::new(false)),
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

/// Exact-fit widget size: width from the displayed segment count
/// (capped at four, 52px each plus gaps/padding at the current font
/// size), height from the tallest window stack. No empty space: the
/// strip is only as wide as its icons and bars. The empty state gets
/// room for the app title.
pub(crate) fn widget_size(segments: usize, max_windows: usize, font_size: f32) -> (f32, f32) {
    let shown = segments.min(4);
    let width = if shown == 0 {
        120.0
    } else {
        // +2px slack so rounding/border never clips a bar.
        font_size * 0.5 + shown as f32 * 52.0 + (shown - 1) as f32 * (font_size * 0.5) + 2.0
    };
    let bars = max_windows.max(1) as f32;
    let height = font_size * 0.5
        + 16.0
        + font_size * 0.25
        + bars * 4.0
        + (bars - 1.0) * (font_size * 0.25)
        + 6.0;
    (width.round(), height.round())
}

/// One stacked mini-bar per quota window, in snapshot order (Antigravity:
/// Gemini weekly, Gemini 5h, Claude/GPT weekly). Each entry is
/// (remaining %, below-threshold) so color is decided per window, not by
/// the tightest one. A windowless snapshot keeps the single full bar.
fn window_bars(
    snap: &ProviderSnapshot,
    alert_cfg: &core::alerts::AlertConfig,
    settings: &service::AppSettings,
) -> Vec<(f64, bool)> {
    if snap.windows.is_empty() {
        return vec![(100.0, false)];
    }
    snap.windows
        .iter()
        .filter_map(|w| {
            // Optional per-kind filters (Settings → Barrita → Funcionalidad).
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
            Some((remaining, below))
        })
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
        let mut segments = div().flex().gap_2();
        // Widget strip fits at most four account segments.
        for snap in configured.iter().take(4) {
            // Stack one mini-bar per window (Gemini above Claude on
            // Antigravity) instead of only the tightest window.
            let mut bars = div().flex().flex_col().gap_1();
            for (bar_remaining, below) in window_bars(snap, &alert_cfg, &s) {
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
                            .opacity(s.widget_icons_opacity as f32 / 100.0)
                            .child(crate::panel::provider_icon(snap.provider)),
                    )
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
        // No background paint here: the kit Root's surface background
        // (alpha = widget_bg_opacity, set in apply_kit_theme) is what
        // shows through — painting our own alpha on top would double-apply.
        let mut widget_border = rgb(t.surface_edge);
        widget_border.a = s.widget_border_opacity as f32 / 100.0;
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
            .font_family(SharedString::from(crate::themes::resolve_font_family(
                &s.font, false,
            )))
            .border_1()
            .border_color(widget_border)
            .text_color(rgb(t.text))
            .cursor_pointer()
            .window_control_area(WindowControlArea::Drag)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _window, _cx| {
                    this.down_pos = Some(event.position);
                    this.dragged = false;
                    this.drag_watch
                        .store(true, std::sync::atomic::Ordering::Relaxed);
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
            .child(segments);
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
    use super::{widget_size, window_bars};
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

    #[test]
    fn widget_size_fits_content_without_empty_space() {
        // (segments, max windows stacked, font size) -> (width, height)
        assert_eq!(widget_size(3, 3, 14.0), (179.0, 52.0));
        assert_eq!(widget_size(1, 1, 14.0), (61.0, 37.0));
        assert_eq!(widget_size(4, 4, 14.0), (238.0, 59.0));
        assert_eq!(widget_size(2, 2, 16.0), (122.0, 46.0));
        // Empty state keeps room for the app title.
        assert_eq!(widget_size(0, 1, 14.0), (120.0, 37.0));
        // Segment display is capped at four however many are configured.
        assert_eq!(widget_size(9, 3, 14.0), widget_size(4, 3, 14.0));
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
    });
    view
}
