//! OmniBar GPUI shell — native tray panel, widget bar and settings.
//!
//! One Rust process over the shared `service` backend: no
//! WebView, no renderer IPC; secrets never leave this process.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod backdrop;
mod charts;
mod hotkey;
mod i18n;
mod notify;
mod overlay;
mod panel;
mod settings;
mod shell;
mod themes;
mod tray;
mod widget;

use gpui::{App, QuitMode};
use gpui_platform::application;
use service::{current_settings, AppState};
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

/// Log rotation threshold: an append-only log larger than this at startup
/// is renamed aside (previous backup replaced) before the new one opens.
const LOG_ROTATE_BYTES: u64 = 5 * 1024 * 1024;

/// Rename an oversized log to `<name>.old` so the file stays bounded
/// across restarts instead of growing for the life of the install.
fn rotate_log_if_large(path: &std::path::Path) {
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    if meta.len() <= LOG_ROTATE_BYTES {
        return;
    }
    let old = path.with_extension("log.old");
    let _ = std::fs::rename(path, old);
}

/// Dev diagnostics: tracing to `<config_dir>/omnibar.log`.
/// Level from `OMNIBAR_LOG` (or `RUST_LOG`), else debug in dev builds
/// and info in release. Set `OMNIBAR_LOG=trace` for component-level noise.
fn init_logging() {
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;
    let directive = std::env::var("OMNIBAR_LOG")
        .ok()
        .or_else(|| std::env::var("RUST_LOG").ok());
    let filter = match directive.as_deref() {
        Some(d) => tracing_subscriber::EnvFilter::new(d),
        None if cfg!(debug_assertions) => {
            tracing_subscriber::EnvFilter::new("gpui=debug,service=debug,core=debug")
        }
        None => tracing_subscriber::EnvFilter::new("info"),
    };
    // Panic hook: mirror panics (location + backtrace) into the same
    // log file. Release builds may abort on panic (fail-fast crash
    // with no log line), which previously left crash diagnosis to
    // dump archaeology. Hook runs before abort and writes directly.
    if let Some(dir) = config_dir() {
        let log_path = dir.join("omnibar.log");
        rotate_log_if_large(&log_path);
        std::panic::set_hook(Box::new(move |info| {
            let backtrace = std::backtrace::Backtrace::force_capture();
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log_path)
            {
                use std::io::Write;
                let _ = writeln!(f, "\nPANIC: {info}\n{backtrace}");
            }
        }));
    }
    let file = config_dir().and_then(|dir| {
        std::fs::create_dir_all(&dir).ok()?;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("omnibar.log"))
            .ok()
    });
    let file_layer = file.map(|f| {
        tracing_subscriber::fmt::layer()
            .with_writer(f)
            .with_ansi(false)
    });
    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(file_layer)
        .try_init();
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        "OmniBar starting; logs at <config_dir>/omnibar.log (OMNIBAR_LOG to change level)"
    );
}

/// Headless `--status` mode (ROADMAP §3): compute fresh snapshots without
/// launching the GUI and print them as JSON. Exit codes: 0 = every
/// configured provider is Ok, 1 = some configured provider is not Ok,
/// 2 = no provider configured (or the payload could not be serialized).
fn run_status_cli() -> i32 {
    let state = Arc::new(AppState::new());
    if let Some(dir) = config_dir() {
        state.load_from_config_dir(&dir);
    }
    let snaps = tokio_runtime().block_on(service::compute_snapshots(&state));
    let Ok(json) = serde_json::to_string_pretty(&snaps) else {
        return 2;
    };
    println!("{json}");
    use std::io::Write as _;
    let _ = std::io::stdout().flush();
    status_exit_code(&snaps)
}

/// PRIMARYLANGID (low 10 bits of a LANGID) for Spanish is 0x0a
/// (e.g. es-ES 0x040a, es-MX 0x080a); 0x04 would be Chinese.
fn is_spanish_primary(langid: u16) -> bool {
    langid & 0x3ff == 0x0a
}

/// Exit-code mapping for `--status`: 2 when nothing is configured,
/// 1 when some configured provider is not Ok, else 0.
fn status_exit_code(snaps: &[core::ProviderSnapshot]) -> i32 {
    let mut any_configured = false;
    for snap in snaps {
        if matches!(snap.status, core::SnapshotStatus::AuthRequired) {
            continue;
        }
        any_configured = true;
        if !matches!(snap.status, core::SnapshotStatus::Ok) {
            return 1;
        }
    }
    if any_configured {
        0
    } else {
        2
    }
}

/// Due check for the periodic refresh scheduler: Manual (0) is never due;
/// the first poll (no fetch yet) is due; afterwards due once the effective
/// interval has elapsed since the last fetch.
fn refresh_due(
    last_fetch: Option<std::time::Instant>,
    now: std::time::Instant,
    eff_mins: u64,
) -> bool {
    if eff_mins == 0 {
        return false;
    }
    match last_fetch {
        None => true,
        Some(t) => now
            .checked_duration_since(t)
            .is_some_and(|d| d >= std::time::Duration::from_secs(eff_mins * 60)),
    }
}

/// OS UI language for first-launch seeding: Spanish locales → "es", else "en".
fn detected_system_language() -> &'static str {
    #[cfg(windows)]
    {
        use windows::Win32::Globalization::GetUserDefaultUILanguage;
        let lang = unsafe { GetUserDefaultUILanguage() };
        if is_spanish_primary(lang) {
            return "es";
        }
        return "en";
    }
    #[cfg(not(windows))]
    {
        let lang = std::env::var("LC_ALL")
            .or_else(|_| std::env::var("LANG"))
            .unwrap_or_default();
        if lang.to_lowercase().starts_with("es") {
            "es"
        } else {
            "en"
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--status") {
        std::process::exit(run_status_cli());
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "OmniBar {}
Usage:
  omnibar            Launch the tray app
  omnibar --status   Print provider quota snapshots as JSON and exit
                     (exit 0 = all configured Ok, 1 = some not Ok,
                      2 = none configured)",
            env!("CARGO_PKG_VERSION")
        );
        return;
    }
    init_logging();
    application()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            gpui_component::init(cx);
            // One instance only (a second launch exits; the tray owns the UI).
            claim_single_instance();
            // Shared backend service: settings/history live in the OS
            // app-config dir, credentials in the OS vault. The app lives
            // tray-only until a surface opens.
            let state = Arc::new(AppState::new());
            // First launch (no settings file yet): seed the UI language from
            // the OS instead of the English default (ROADMAP §9).
            let first_launch = config_dir()
                .map(|d| !d.join("settings.json").exists())
                .unwrap_or(false);
            if let Some(dir) = config_dir() {
                state.load_from_config_dir(&dir);
            }
            if first_launch {
                let detected = detected_system_language();
                if detected != current_settings(&state).language {
                    let _ = service::settings_update(
                        &state,
                        service::SettingsPatch {
                            language: Some(detected.to_string()),
                            ..Default::default()
                        },
                    );
                }
            }
            let shell = Arc::new(Shell::new(state));
            // Seed surfaces from the history-backed cache so providers
            // show immediately (stale) before the first fetch lands.
            if let Ok(mut slot) = shell.last_snapshots.lock() {
                if let Ok(cache) = shell.service.cache.lock() {
                    *slot = cache.values().cloned().collect();
                }
            }
            {
                let s = current_settings(&shell.service);
                crate::themes::apply_kit_theme(cx, &crate::themes::theme_tokens(&s.theme), &s);
            }
            tray::init(shell.clone(), cx);
            crate::hotkey::init(shell.clone(), cx);
            // Periodic refresh, due-based (ROADMAP §5): poll settings every
            // 15 s and fetch when the effective interval elapses. Manual (0)
            // parks auto-refresh; low-power caps at 30 min; adaptive pulls
            // to 1 min while user activity is recent. Settings changes apply
            // live without waiting out a long sleep.
            let loop_shell = shell.clone();
            cx.spawn(async move |cx| {
                let mut last_fetch: Option<std::time::Instant> = None;
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(15))
                        .await;
                    let settings = current_settings(&loop_shell.service);
                    let eff = settings
                        .effective_refresh_minutes(crate::shell::activity_recent(&loop_shell));
                    // A manual/tray fetch also counts: the service stamps
                    // every completed fetch, and the scheduler adopts the
                    // newest stamp so it cannot fire a duplicate seconds
                    // after a manual refresh.
                    if let Some(stamped) = loop_shell.service.last_fetch_instant() {
                        if last_fetch.is_none_or(|l| stamped > l) {
                            last_fetch = Some(stamped);
                        }
                    }
                    let due = refresh_due(last_fetch, std::time::Instant::now(), eff);
                    if due {
                        fetch_and_publish(cx, &loop_shell).await;
                        last_fetch = loop_shell
                            .service
                            .last_fetch_instant()
                            .or(Some(std::time::Instant::now()));
                    }
                }
            })
            .detach();
            // Alert tick: reset-soon + credential-expiry warnings run every
            // minute, independent of the (possibly much longer) refresh.
            let tick_shell = shell.clone();
            cx.spawn(async move |cx| loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(60))
                    .await;
                crate::shell::alert_tick(cx, &tick_shell);
            })
            .detach();
            // Per-surface startup visibility (Settings toggles). The
            // widget opens immediately: surfaces seed from the
            // history-backed cache loaded above, so providers show
            // (marked stale) until the first fetch lands.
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

#[cfg(test)]
mod tests {
    use super::is_spanish_primary;

    #[test]
    fn moved_account_order_swaps_within_bounds() {
        use crate::settings::moved_account_order;
        let order = vec![
            "acc-1".to_string(),
            "default".to_string(),
            "acc-2".to_string(),
        ];
        assert_eq!(moved_account_order(&order, "acc-1", -1), None);
        assert_eq!(moved_account_order(&order, "acc-2", 1), None);
        assert_eq!(moved_account_order(&order, "missing", 1), None);
        assert_eq!(
            moved_account_order(&order, "default", -1).unwrap(),
            vec!["default", "acc-1", "acc-2"]
        );
        assert_eq!(
            moved_account_order(&order, "default", 1).unwrap(),
            vec!["acc-1", "acc-2", "default"]
        );
        assert_eq!(moved_account_order(&order, "default", 0), None);
    }

    #[test]
    fn is_spanish_primary_cases() {
        // Verifier probe (§9 first-launch language): es-ES/es-MX are
        // 0x040a/0x080a; 0x0804 is Chinese, 0x0409 is English.
        assert!(is_spanish_primary(0x040a));
        assert!(is_spanish_primary(0x080a));
        assert!(!is_spanish_primary(0x0804));
        assert!(!is_spanish_primary(0x0409));
    }

    #[test]
    fn status_exit_code_matrix() {
        use super::status_exit_code;
        use core::{ProviderSnapshot, SnapshotStatus};
        let snap = |status: SnapshotStatus| ProviderSnapshot {
            provider: core::ProviderId::Claude,
            account_id: "default".to_string(),
            account_label: None,
            auth_method: None,
            plan: None,
            windows: vec![],
            balances: vec![],
            status,
            fetched_at_unix: 0,
            stale: false,
            detail: None,
            detail_value: None,
        };
        assert_eq!(status_exit_code(&[]), 2);
        assert_eq!(status_exit_code(&[snap(SnapshotStatus::AuthRequired)]), 2);
        assert_eq!(
            status_exit_code(&[snap(SnapshotStatus::Ok), snap(SnapshotStatus::AuthRequired)]),
            0
        );
        assert_eq!(
            status_exit_code(&[snap(SnapshotStatus::Ok), snap(SnapshotStatus::Unavailable)]),
            1
        );
        assert_eq!(status_exit_code(&[snap(SnapshotStatus::AuthExpired)]), 1);
        assert_eq!(
            status_exit_code(&[snap(SnapshotStatus::RateLimited {
                retry_after_secs: None
            })]),
            1
        );
    }

    #[test]
    fn refresh_due_boundaries() {
        use super::refresh_due;
        use std::time::{Duration, Instant};
        let now = Instant::now();
        assert!(refresh_due(None, now, 5));
        assert!(!refresh_due(None, now, 0));
        assert!(!refresh_due(Some(now), now, 5));
        assert!(!refresh_due(Some(now - Duration::from_secs(299)), now, 5));
        assert!(refresh_due(Some(now - Duration::from_secs(300)), now, 5));
        // Clock skew (last fetch in the future) is not due, never panics.
        assert!(!refresh_due(Some(now + Duration::from_secs(10)), now, 5));
        assert!(!refresh_due(Some(now - Duration::from_secs(3600)), now, 0));
    }

    #[test]
    fn log_rotation_renames_only_oversized_logs() {
        use super::{rotate_log_if_large, LOG_ROTATE_BYTES};
        let dir =
            std::env::temp_dir().join(format!("omnibar-log-rotate-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("omnibar.log");
        let old_path = dir.join("omnibar.log.old");

        std::fs::write(&path, b"hello").unwrap();
        rotate_log_if_large(&path);
        assert_eq!(std::fs::read(&path).unwrap(), b"hello");
        assert!(!old_path.exists());

        let big = vec![b'x'; (LOG_ROTATE_BYTES + 1) as usize];
        std::fs::write(&path, &big).unwrap();
        rotate_log_if_large(&path);
        assert!(!path.exists());
        assert_eq!(
            std::fs::metadata(&old_path).unwrap().len(),
            LOG_ROTATE_BYTES + 1
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
