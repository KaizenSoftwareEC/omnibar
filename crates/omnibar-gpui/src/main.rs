//! OmniBar GPUI shell — panel surface (S6/T7).
//!
//! Native Rust UI over `omnibar-core` snapshots: no WebView, no renderer
//! IPC, secrets never leave this process (same invariant as the Tauri
//! shell). This slice renders the visual-only panel: themed titlebar,
//! alphabetical provider cards with quota bars, and the honest empty
//! state when no provider is configured. Backend fetch, Settings, tray
//! and widget surfaces land in T8–T10; locale/theme loading in T9/T11.

use gpui::{
    div, px, rgb, size, App, AppContext, Bounds, Context, IntoElement, ParentElement, QuitMode,
    Render, Styled, TaskExt, Window, WindowBounds, WindowOptions,
};
use gpui_platform::application;
use omnibar_core::{
    configured_panel_snapshots, ProviderSnapshot, SnapshotStatus, CRITICAL_REMAINING_PERCENT,
};

/// Gentle theme tokens (`src/themes.css` `[data-theme="gentle"]`) as RGB.
/// T11 replaces this struct with the full 47-theme token registry.
struct Gentle;
impl Gentle {
    const BG: u32 = 0x06080f;
    const SURFACE: u32 = 0x0d0f14;
    const SURFACE_EDGE: u32 = 0x313342;
    const TEXT: u32 = 0xf3f6f9;
    const TEXT_DIM: u32 = 0x5c6170;
    const ACCENT: u32 = 0x7fb4ca;
    const CRITICAL: u32 = 0xcb7c94;
    const BAR_TRACK: u32 = 0x161d2e;
}

/// Panel inner width: 320px window − content padding − card padding.
const BAR_TRACK_PX: f32 = 320.0 - 24.0 - 24.0;

struct PanelView {
    /// Raw snapshots; the canonical configured-only + alphabetical rule
    /// (`configured_panel_snapshots`, core) is applied at render time.
    snapshots: Vec<ProviderSnapshot>,
}

impl PanelView {
    fn card(&self, snap: &ProviderSnapshot) -> impl IntoElement {
        let critical = snap.is_critical(CRITICAL_REMAINING_PERCENT);
        let mut card = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(rgb(Gentle::SURFACE))
            .border_1()
            .border_color(rgb(if critical {
                Gentle::CRITICAL
            } else {
                Gentle::SURFACE_EDGE
            }))
            .rounded_md()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(
                        div()
                            .text_base()
                            .child(snap.provider.display_name().to_string()),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(Gentle::TEXT_DIM))
                            .child(snap.plan.clone().unwrap_or_default()),
                    ),
            );

        for window in &snap.windows {
            let remaining = window.remaining_percent();
            let fill = if remaining < CRITICAL_REMAINING_PERCENT {
                Gentle::CRITICAL
            } else {
                Gentle::ACCENT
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
                            .child(div().child(window.label.clone()))
                            .child(div().child(format!("{remaining:.0}%"))),
                    )
                    .child(
                        div()
                            .w(px(BAR_TRACK_PX))
                            .h(px(12.0))
                            .rounded_full()
                            .bg(rgb(Gentle::BAR_TRACK))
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
            card = card.child(
                div()
                    .text_sm()
                    .text_color(rgb(Gentle::TEXT_DIM))
                    .child(format!(
                        "{}: {} {}",
                        balance.label, balance.amount, balance.currency
                    )),
            );
        }

        // `detail` may carry an i18n key until the locale loader lands (T9);
        // expired-session copy is user-facing state, never a secret.
        if !matches!(snap.status, SnapshotStatus::Ok) {
            if let Some(detail) = &snap.detail {
                card = card.child(
                    div()
                        .text_sm()
                        .text_color(rgb(Gentle::TEXT_DIM))
                        .child(detail.clone()),
                );
            }
        }
        card
    }
}

impl Render for PanelView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let panel = configured_panel_snapshots(&self.snapshots);

        let mut content = div().flex().flex_col().gap_3().p_3();
        if panel.is_empty() {
            // Honest empty state (locale key `app.empty`; ES/EN loading in T9).
            content = content.child(div().text_sm().text_color(rgb(Gentle::TEXT_DIM)).child(
                "No data yet. Open the desktop app and sign in to see your usage.".to_string(),
            ));
        } else {
            for snap in &panel {
                content = content.child(self.card(snap));
            }
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(Gentle::BG))
            .text_color(rgb(Gentle::TEXT))
            .child(
                div()
                    .h(px(36.0))
                    .flex()
                    .items_center()
                    .px_3()
                    .border_b_1()
                    .border_color(rgb(Gentle::SURFACE_EDGE))
                    .child(div().text_sm().child("OmniBar".to_string())),
            )
            .child(content)
    }
}

fn main() {
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            // Panel is fixed-size like the Tauri panel surface (320px visual
            // column, not user-draggable); frameless themed chrome is T10.
            let bounds = Bounds::centered(None, size(px(320.0), px(520.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    is_resizable: false,
                    ..Default::default()
                },
                |_, cx| {
                    cx.new(|_| PanelView {
                        snapshots: Vec::new(),
                    })
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
