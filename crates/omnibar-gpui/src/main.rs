//! OmniBar GPUI shell — panel + Settings surfaces (S6/T7–T9).
//!
//! Native Rust UI over the shared `omnibar-service` backend: no WebView,
//! no renderer IPC, secrets never leave this process (same invariant as
//! the Tauri shell). The panel is visual-only (provider cards, quota
//! bars, honest empty state); configuration lives in the Settings
//! window. Tray/widget surfaces land in T10; full themes/scenes in T11.

mod i18n;
mod settings;
mod text_input;

use gpui::{
    div, px, rgb, size, App, AppContext, Bounds, Context, InteractiveElement, IntoElement,
    ParentElement, QuitMode, Render, SharedString, StatefulInteractiveElement, Styled, TaskExt,
    Window, WindowBounds, WindowOptions,
};
use gpui_platform::application;
use i18n::Locales;
use omnibar_core::{
    configured_panel_snapshots, ProviderSnapshot, SnapshotStatus, CRITICAL_REMAINING_PERCENT,
};
use omnibar_service::{compute_snapshots, current_settings, AppState};
use settings::SettingsView;
use std::path::PathBuf;
use std::sync::Arc;

/// Tauri `app_config_dir` equivalent (`src-tauri/tauri.conf.json` identifier),
/// so the GPUI shell reads the same settings.json/history.jsonl the Tauri
/// shell wrote. Secrets are shared too (same vault service + ids).
fn config_dir() -> Option<PathBuf> {
    const IDENTIFIER: &str = "dev.omnibar.app";
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(|v| PathBuf::from(v).join(IDENTIFIER))
    } else if let Ok(x) = std::env::var("XDG_CONFIG_HOME") {
        Some(PathBuf::from(x).join(IDENTIFIER))
    } else {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config").join(IDENTIFIER))
    }
}

/// Process-wide tokio runtime backing service calls (reqwest + login
/// polling tasks). GPUI's own executor drives the UI; service futures
/// run here via `block_on`/`spawn` from background threads.
pub(crate) fn tokio_runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime")
    })
}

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
    state: Arc<AppState>,
    lang: String,
    locales: Locales,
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

        // `detail` may carry an i18n key (translated via the shared
        // locales); expired-session copy is user-facing, never a secret.
        if !matches!(snap.status, SnapshotStatus::Ok) {
            if let Some(detail) = &snap.detail {
                let text = if detail.starts_with("detail.") {
                    self.locales.t(&self.lang, detail)
                } else {
                    detail.clone()
                };
                card = card.child(
                    div()
                        .text_sm()
                        .text_color(rgb(Gentle::TEXT_DIM))
                        .child(text),
                );
            }
        }
        card
    }
}

impl Render for PanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = configured_panel_snapshots(&self.snapshots);

        let mut content = div().flex().flex_col().gap_3().p_3();
        if panel.is_empty() {
            // Honest empty state (locale key `app.empty`, ES/EN shared JSON).
            content = content.child(
                div()
                    .text_sm()
                    .text_color(rgb(Gentle::TEXT_DIM))
                    .child(self.locales.t(&self.lang, "app.empty")),
            );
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
                    .justify_between()
                    .px_3()
                    .border_b_1()
                    .border_color(rgb(Gentle::SURFACE_EDGE))
                    .child(
                        div()
                            .text_sm()
                            .child(self.locales.t(&self.lang, "app.title")),
                    )
                    .child(
                        div()
                            .id(SharedString::from("open-settings"))
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(Gentle::SURFACE_EDGE)))
                            .on_click(cx.listener(|this, _event, _window, cx| {
                                let state = this.state.clone();
                                let bounds = Bounds::centered(None, size(px(760.0), px(560.0)), cx);
                                let _ = cx.open_window(
                                    WindowOptions {
                                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                                        is_resizable: true,
                                        ..Default::default()
                                    },
                                    move |_, cx| {
                                        let view =
                                            cx.new(|cx| SettingsView::new(state.clone(), cx));
                                        let refresh_state = state.clone();
                                        view.update(cx, |_, cx| {
                                            SettingsView::spawn_refresh(refresh_state, cx)
                                        });
                                        view
                                    },
                                );
                            }))
                            .child(
                                div()
                                    .text_sm()
                                    .child(self.locales.t(&self.lang, "settings.title")),
                            ),
                    ),
            )
            .child(content)
    }
}

fn main() {
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            // Shared backend service (T8): same settings/history/vault as
            // the Tauri shell. First fetch runs async on the background
            // executor (reqwest needs a tokio reactor — block_on there).
            let state = Arc::new(AppState::new());
            if let Some(dir) = config_dir() {
                state.load_from_config_dir(&dir);
            }
            // Panel is fixed-size like the Tauri panel surface (320px visual
            // column, not user-draggable); frameless themed chrome is T10.
            let bounds = Bounds::centered(None, size(px(320.0), px(520.0)), cx);
            let window_state = state.clone();
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    is_resizable: false,
                    ..Default::default()
                },
                move |_, cx| {
                    let task_state = window_state.clone();
                    let lang = current_settings(&window_state).language;
                    let view = cx.new(|_| PanelView {
                        snapshots: Vec::new(),
                        state: window_state.clone(),
                        lang,
                        locales: Locales::load(),
                    });
                    view.update(cx, |_, cx| {
                        cx.spawn(async move |this, cx| {
                            let snaps = cx
                                .background_executor()
                                .spawn(async move {
                                    tokio_runtime().block_on(compute_snapshots(&task_state))
                                })
                                .await;
                            let _ = this.update(cx, |view, cx| {
                                view.snapshots = snaps;
                                cx.notify();
                            });
                        })
                        .detach();
                    });
                    view
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
