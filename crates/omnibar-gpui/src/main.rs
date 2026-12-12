//! OmniBar GPUI shell — native tray panel, widget bar and settings.
//!
//! One Rust process over the shared `omnibar-service` backend: no
//! WebView, no renderer IPC; secrets never leave this process.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod backdrop;
mod charts;
mod i18n;
mod panel;
mod settings;
mod shell;
mod text_input;
mod themes;
mod tray;
mod widget;

use gpui::{App, QuitMode};
use gpui_platform::application;
use omnibar_service::{current_settings, AppState};
use shell::{claim_single_instance, fetch_and_publish, open_panel_at, open_widget, Shell};
use std::path::PathBuf;
use std::sync::Arc;

/// OS config dir (`%APPDATA%\dev.omnibar.app` on Windows) holding
/// settings.json/history.jsonl; credentials live in the OS vault under
/// the same service name previous installs used.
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

fn main() {
    application()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            // One instance only (a second launch exits; the tray owns the UI).
            claim_single_instance();
            // Shared backend service: settings/history live in the OS
            // app-config dir, credentials in the OS vault. The app lives
            // tray-only until a surface opens.
            let state = Arc::new(AppState::new());
            if let Some(dir) = config_dir() {
                state.load_from_config_dir(&dir);
            }
            let shell = Arc::new(Shell::new(state));
            tray::init(shell.clone(), cx);
            // Periodic refresh (interval re-read each cycle so changes
            // apply live): warms the cache, updates open surfaces + tray.
            let loop_shell = shell.clone();
            cx.spawn(async move |cx| loop {
                let mins = current_settings(&loop_shell.service)
                    .refresh_interval_minutes
                    .max(1);
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(mins * 60))
                    .await;
                fetch_and_publish(cx, &loop_shell).await;
            })
            .detach();
            // Per-surface startup visibility (Settings toggles).
            let startup = current_settings(&shell.service);
            if startup.widget_on_startup {
                open_widget(cx, &shell);
            }
            if startup.panel_on_startup {
                open_panel_at(cx, &shell, None);
            }
            cx.activate(true);
        });
}
