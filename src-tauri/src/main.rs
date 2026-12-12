//! OmniBar Windows tray app backend.
//!
//! Security model: the Rust backend owns ALL secrets (OS Credential Manager
//! via the `keyring` crate) and ALL network requests. The React renderer only
//! receives sanitized [`ProviderSnapshot`]s — secrets are never sent to the
//! frontend, logged, or included in error messages.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use omnibar_core::history::UsageSample;
use omnibar_core::{ProviderSnapshot, SecretStore};
use std::sync::Arc;
use std::time::Duration;

use omnibar_service::{compute_snapshots, current_settings, parse_provider, AppSettings, AppState};
/// Localized tray strings. The renderer owns the full dictionaries in
/// src/locales/*.json; the tray only needs these four labels + tooltip.
fn tray_labels(
    lang: &str,
) -> (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
) {
    match lang {
        "es" => (
            "Actualizar cuotas",
            "Ajustes",
            "Mostrar u ocultar la barra",
            "Iniciar con Windows",
            "Salir de OmniBar",
            "OmniBar — cuotas de planes de IA",
        ),
        _ => (
            "Refresh quotas",
            "Settings",
            "Show/hide floating bar",
            "Start with Windows",
            "Quit OmniBar",
            "OmniBar — AI plan quotas",
        ),
    }
}

fn tray_menu(
    app: &tauri::AppHandle,
    lang: &str,
) -> Result<tauri::menu::Menu<tauri::Wry>, Box<dyn std::error::Error>> {
    use tauri::menu::{Menu, MenuItem};
    let (refresh, settings, widget, autostart, quit, _) = tray_labels(lang);
    let refresh_item = MenuItem::with_id(app, "refresh", refresh, true, None::<&str>)?;
    let settings_item = MenuItem::with_id(app, "settings", settings, true, None::<&str>)?;
    let widget_item = MenuItem::with_id(app, "widget", widget, true, None::<&str>)?;
    let autostart_item = MenuItem::with_id(app, "autostart", autostart, true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", quit, true, None::<&str>)?;
    Ok(Menu::with_items(
        app,
        &[
            &refresh_item,
            &settings_item,
            &widget_item,
            &autostart_item,
            &quit_item,
        ],
    )?)
}

#[tauri::command]
fn get_settings(state: tauri::State<'_, Arc<AppState>>) -> Result<AppSettings, String> {
    Ok(current_settings(&state))
}

/// Merge-update persisted settings. Language changes rebuild the tray menu
/// immediately so native UI follows the new language without a restart.
#[tauri::command]
fn update_settings(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
    language: Option<String>,
    theme: Option<String>,
    font: Option<String>,
    mono_font: Option<String>,
    refresh_interval_minutes: Option<u64>,
    alert_threshold_percent: Option<f64>,
    widget_on_startup: Option<bool>,
    panel_on_startup: Option<bool>,
) -> Result<AppSettings, String> {
    let old_language = current_settings(&state).language;
    let updated = omnibar_service::settings_update(
        &state,
        omnibar_service::SettingsPatch {
            language,
            theme,
            font,
            mono_font,
            refresh_interval_minutes,
            alert_threshold_percent,
            widget_on_startup,
            panel_on_startup,
        },
    )?;
    {
        use tauri::Emitter as _;
        let _ = app.emit("settings-updated", &updated);
    }

    if updated.language != old_language {
        if let Some(tray) = app.tray_by_id("omnibar-tray") {
            let menu = tray_menu(&app, &updated.language).map_err(|e| e.to_string())?;
            tray.set_menu(Some(menu)).map_err(|e| e.to_string())?;
            let (_, _, _, _, _, tooltip) = tray_labels(&updated.language);
            tray.set_tooltip(Some(tooltip)).map_err(|e| e.to_string())?;
        }
    }
    Ok(updated)
}

#[tauri::command]
fn get_history(state: tauri::State<'_, Arc<AppState>>) -> Result<Vec<UsageSample>, String> {
    Ok(state.history.lock().map(|h| h.clone()).unwrap_or_default())
}

#[tauri::command]
async fn get_snapshots(
    state: tauri::State<'_, Arc<AppState>>,
) -> Result<Vec<ProviderSnapshot>, String> {
    Ok(compute_snapshots(&state).await)
}

/// Store a pasted API key / token in the OS credential vault. The secret is
/// write-only from the renderer's perspective: it is never read back to the UI.
#[tauri::command]
fn save_secret(
    state: tauri::State<'_, Arc<AppState>>,
    provider: String,
    secret: String,
) -> Result<(), String> {
    let provider = parse_provider(&provider)?;
    let secret = secret.trim();
    if secret.is_empty() {
        return Err("empty secret".into());
    }
    state
        .store
        .set(provider, "default", secret)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_secret(state: tauri::State<'_, Arc<AppState>>, provider: String) -> Result<(), String> {
    let provider = parse_provider(&provider)?;
    state
        .store
        .delete(provider, "default")
        .map_err(|e| e.to_string())
}

fn show_window(app: &tauri::AppHandle, label: &str) {
    use tauri::Manager;
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Set the window's VISIBLE top-left at (visible_x, visible_y), compensating
/// for the invisible shadow frame Windows includes in outer positions.
fn set_visible_position(window: &tauri::WebviewWindow, visible_x: i32, visible_y: i32) {
    let outer_pos = window
        .outer_position()
        .unwrap_or(tauri::PhysicalPosition { x: 0, y: 0 });
    let inner_pos = window.inner_position().unwrap_or(outer_pos);
    // outer_pos is up-left of inner_pos by the shadow inset (shx/shy <= 0),
    // so the outer position must be shifted by that same (negative) offset.
    let shx = outer_pos.x - inner_pos.x;
    let shy = outer_pos.y - inner_pos.y;
    let _ = window.set_position(tauri::PhysicalPosition {
        x: visible_x + shx,
        y: visible_y + shy,
    });
}

/// Visible (inner) size in physical pixels, falling back to outer size.
fn visible_size(window: &tauri::WebviewWindow) -> (i32, i32) {
    if let Ok(s) = window.inner_size() {
        if s.width > 0 && s.height > 0 {
            return (s.width as i32, s.height as i32);
        }
    }
    let o = window.outer_size().unwrap_or(tauri::PhysicalSize {
        width: 0,
        height: 0,
    });
    (o.width as i32, o.height as i32)
}

/// Spawn position flush against the corner where the taskbar ends (where the
/// tray lives), for any taskbar edge: bottom→bottom-right, top→top-right,
/// left→bottom-left, right→bottom-right. The occupied edge is detected by
/// comparing the monitor's work area against its full area (largest inset).
#[derive(Debug, Clone, Copy, PartialEq)]
enum TaskbarSide {
    Bottom,
    Top,
    Left,
    Right,
}

fn taskbar_side(monitor: &tauri::Monitor) -> TaskbarSide {
    let wa = monitor.work_area();
    let mp = monitor.position();
    let ms = monitor.size();
    let left = wa.position.x - mp.x;
    let top = wa.position.y - mp.y;
    let right = (mp.x + ms.width as i32) - (wa.position.x + wa.size.width as i32);
    let bottom = (mp.y + ms.height as i32) - (wa.position.y + wa.size.height as i32);
    if left > 0 && left >= top && left >= right && left >= bottom {
        TaskbarSide::Left
    } else if top > 0 && top >= right && top >= bottom {
        TaskbarSide::Top
    } else if right > bottom {
        TaskbarSide::Right
    } else {
        TaskbarSide::Bottom
    }
}

fn taskbar_corner_spawn(monitor: &tauri::Monitor, w: i32, h: i32) -> (i32, i32) {
    let wa = monitor.work_area();
    let x0 = wa.position.x;
    let y0 = wa.position.y;
    let x1 = x0 + wa.size.width as i32;
    let y1 = y0 + wa.size.height as i32;
    // Flush (0px) against the taskbar edge, at the end where the tray lives.
    match taskbar_side(monitor) {
        TaskbarSide::Left => (x0, y1 - h),
        TaskbarSide::Top => (x1 - w, y0),
        TaskbarSide::Right | TaskbarSide::Bottom => (x1 - w, y1 - h),
    }
}

/// Show the panel positioned next to the tray icon (or bottom-right of the
/// work area when there is no tray rect, e.g. single-instance callback).
fn show_panel_positioned(
    app: &tauri::AppHandle,
    anchor: Option<(tauri::PhysicalPosition<f64>, tauri::PhysicalSize<u32>)>,
) {
    use tauri::Manager;
    let Some(window) = app.get_webview_window("panel") else {
        return;
    };
    let _ = window.show();
    let _ = window.set_focus();
    let Ok(outer) = window.outer_size() else {
        return;
    };
    // Monitor containing the tray icon rect (never the click point's guess):
    // spawn is anchored to the icon's own rectangle, then clamped on-screen.
    let monitor = anchor
        .as_ref()
        .and_then(|(pos, size)| {
            window
                .monitor_from_point(
                    pos.x + size.width as f64 / 2.0,
                    pos.y + size.height as f64 / 2.0,
                )
                .ok()
                .flatten()
        })
        .or_else(|| window.primary_monitor().ok().flatten())
        .or_else(|| window.current_monitor().ok().flatten());
    let (area_pos, area_size) = monitor
        .as_ref()
        .map(|m| {
            let wa = m.work_area();
            (wa.position, wa.size)
        })
        .unwrap_or_else(|| {
            (
                tauri::PhysicalPosition { x: 0, y: 0 },
                tauri::PhysicalSize {
                    width: 1920,
                    height: 1040,
                },
            )
        });
    let (pw, ph) = visible_size(&window);
    let _ = outer;
    // Spawn is ALWAYS the taskbar corner of the tray icon's monitor —
    // never derived from the click point or the overflow flyout rect,
    // which left the panel inset from the screen edge.
    let (mut x, mut y) = if let Some(m) = monitor.as_ref() {
        taskbar_corner_spawn(m, pw, ph)
    } else {
        (
            area_pos.x + area_size.width as i32 - pw - 4,
            area_pos.y + area_size.height as i32 - ph - 4,
        )
    };
    x = x.clamp(
        area_pos.x,
        (area_pos.x + area_size.width as i32 - pw).max(area_pos.x),
    );
    y = y.clamp(
        area_pos.y,
        (area_pos.y + area_size.height as i32 - ph).max(area_pos.y),
    );
    set_visible_position(&window, x, y);
    let _ = window.set_focus();
}

/// Spawn the widget bar in the corner above the taskbar (bottom-right of the
/// work area), like a tray accessory. Manual drags afterwards are respected
/// until it is hidden and shown again.
/// Installed font families on this machine (Windows registry / fc-list),
/// deduped by family (style variants like Bold/Italic collapse to the base
/// family) and sorted — like Gentle Shell's system font picker.
#[tauri::command]
fn list_fonts() -> Vec<String> {
    omnibar_service::list_fonts()
}

fn toggle_widget_window(app: &tauri::AppHandle) {
    use tauri::Manager;
    let Some(window) = app.get_webview_window("widget") else {
        return;
    };
    if window.is_visible().unwrap_or(false) {
        let _ = window.hide();
        return;
    }
    let _ = window.show();
    let (vw, vh) = visible_size(&window);
    let (x, y) = window
        .primary_monitor()
        .ok()
        .flatten()
        .map(|m| taskbar_corner_spawn(&m, vw, vh))
        .unwrap_or((1920 - vw, 1040 - vh));
    set_visible_position(&window, x, y);
}

/// Toggle the widget bar (titlebar widget button).
#[tauri::command]
fn toggle_widget(app: tauri::AppHandle) {
    toggle_widget_window(&app);
}

/// Open the standalone Settings window (same navigation as reference apps).
#[tauri::command]
fn open_settings(app: tauri::AppHandle) {
    show_window(&app, "settings");
}

/// Open the extended panel window (used by clicking the widget bar).
#[tauri::command]
fn open_panel(app: tauri::AppHandle) {
    show_window(&app, "panel");
}

// --- Login command adapters: flows live in omnibar-service (T9). These
// handlers preserve the exact frontend command surface and add the
// Tauri-only side effect (snapshots-updated emit on login completion).

/// After a background login flow completes, push fresh snapshots once.
fn watch_login(app: tauri::AppHandle, state: Arc<AppState>, provider: &'static str) {
    tauri::async_runtime::spawn(async move {
        use tauri::Emitter as _;
        // Loopback flows budget 5 min; Kimi device polling 15 min.
        for _ in 0..930 {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let status = omnibar_service::auth_login_status(&state, provider.to_string())
                .unwrap_or_default();
            if status == "complete" {
                let snaps = compute_snapshots(&state).await;
                let _ = app.emit("snapshots-updated", &snaps);
                break;
            }
            if status.starts_with("failed") || status == "none" {
                break;
            }
        }
    });
}

#[tauri::command]
fn start_claude_login(state: tauri::State<'_, Arc<AppState>>) -> Result<String, String> {
    omnibar_service::start_claude_login(&state)
}

#[tauri::command]
async fn complete_claude_login(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
    code: String,
) -> Result<(), String> {
    omnibar_service::complete_claude_login(&state, code).await?;
    use tauri::Emitter as _;
    let snaps = compute_snapshots(&state).await;
    let _ = app.emit("snapshots-updated", &snaps);
    Ok(())
}

#[tauri::command]
async fn start_codex_login(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
) -> Result<String, String> {
    let st = state.inner().clone();
    let url = omnibar_service::start_codex_login(&st).await?;
    watch_login(app, st, "codex");
    Ok(url)
}

#[tauri::command]
async fn start_antigravity_login(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
) -> Result<String, String> {
    let st = state.inner().clone();
    let url = omnibar_service::start_antigravity_login(&st).await?;
    watch_login(app, st, "antigravity");
    Ok(url)
}

#[tauri::command]
async fn start_kimi_login(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
) -> Result<omnibar_service::KimiStartInfo, String> {
    let st = state.inner().clone();
    let info = omnibar_service::start_kimi_login(&st).await?;
    watch_login(app, st, "kimi");
    Ok(info)
}

#[tauri::command]
fn auth_login_status(
    state: tauri::State<'_, Arc<AppState>>,
    provider: String,
) -> Result<String, String> {
    omnibar_service::auth_login_status(&state, provider)
}

#[tauri::command]
fn cancel_login(state: tauri::State<'_, Arc<AppState>>, provider: String) -> Result<(), String> {
    omnibar_service::cancel_login(&state, provider)
}

fn main() {
    let state = Arc::new(AppState::new());

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_panel_positioned(app, None);
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .manage(state.clone())
        .setup(move |app| {
            use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
            use tauri::Emitter;
            use tauri::Manager as _;

            // Load persisted settings + history (the service owns both files).
            if let Ok(dir) = app.path().app_config_dir() {
                state.load_from_config_dir(&dir);
            }
            let lang = current_settings(&state).language;
            let menu = tray_menu(app.handle(), &lang)?;
            let (_, _, _, _, _, tooltip) = tray_labels(&lang);

            let tray = TrayIconBuilder::with_id("omnibar-tray")
                .icon(
                    app.default_window_icon()
                        .cloned()
                        .expect("bundled app icon required (icons/icon.png)"),
                )
                .tooltip(tooltip)
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, event| match event.id.as_ref() {
                    "refresh" => {
                        use tauri::Manager as _;
                        let st = app.state::<Arc<AppState>>().inner().clone();
                        let handle = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let snaps = compute_snapshots(&st).await;
                            let _ = handle.emit("snapshots-updated", &snaps);
                        });
                        show_panel_positioned(app, None);
                    }
                    "settings" => show_window(app, "settings"),
                    "widget" => toggle_widget_window(app),
                    "autostart" => {
                        use tauri_plugin_autostart::ManagerExt as _;
                        let m = app.autolaunch();
                        if m.is_enabled().unwrap_or(false) {
                            let _ = m.disable();
                        } else {
                            let _ = m.enable();
                        }
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        position: _click_position,
                        rect,
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        // Plain toggle: a tray click shows the panel when hidden
                        // and hides it when visible. (Gating hide on is_focused
                        // made it unreachable: clicking through the notification
                        // overflow flyout always blurs the panel first.)
                        let visible = app
                            .get_webview_window("panel")
                            .map(|w| w.is_visible().unwrap_or(false))
                            .unwrap_or(false);
                        if visible {
                            use tauri::Manager as _;
                            if let Some(w) = app.get_webview_window("panel") {
                                let _ = w.hide();
                            }
                        } else {
                            let scale = app
                                .get_webview_window("panel")
                                .and_then(|w| w.scale_factor().ok())
                                .unwrap_or(1.0);
                            let size = match rect.size {
                                tauri::Size::Physical(s) => s,
                                tauri::Size::Logical(s) => tauri::PhysicalSize {
                                    width: (s.width * scale) as u32,
                                    height: (s.height * scale) as u32,
                                },
                            };
                            let rect_pos = match rect.position {
                                tauri::Position::Physical(p) => tauri::PhysicalPosition {
                                    x: p.x as f64,
                                    y: p.y as f64,
                                },
                                tauri::Position::Logical(p) => tauri::PhysicalPosition {
                                    x: p.x * scale,
                                    y: p.y * scale,
                                },
                            };
                            // Anchor on the icon rect itself, not the click point.
                            show_panel_positioned(app, Some((rect_pos, size)));
                        }
                    }
                })
                .build(app)?;
            // The tray icon must outlive setup(): dropping the handle unregisters it.
            std::mem::forget(tray);

            // Per-surface startup visibility (configured separately in Settings).
            let startup = current_settings(&state);
            if startup.widget_on_startup {
                toggle_widget_window(app.handle());
            }
            if startup.panel_on_startup {
                show_panel_positioned(app.handle(), None);
            }

            // Periodic refresh: push sanitized snapshots to any open window.
            let handle = app.handle().clone();
            let periodic_state = state.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    // Interval is re-read each cycle so settings apply live.
                    let mins = current_settings(&periodic_state)
                        .refresh_interval_minutes
                        .max(1);
                    tokio::time::sleep(Duration::from_secs(mins * 60)).await;
                    let snaps = compute_snapshots(&periodic_state).await;
                    let _ = handle.emit("snapshots-updated", &snaps);
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_snapshots,
            save_secret,
            delete_secret,
            get_settings,
            update_settings,
            open_settings,
            open_panel,
            get_history,
            start_claude_login,
            complete_claude_login,
            start_codex_login,
            start_antigravity_login,
            start_kimi_login,
            auth_login_status,
            cancel_login,
            toggle_widget,
            list_fonts
        ])
        .run(tauri::generate_context!())
        .expect("error while running OmniBar");
}
