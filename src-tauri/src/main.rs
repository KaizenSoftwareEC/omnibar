//! OmniBar Windows tray app backend.
//!
//! Security model: the Rust backend owns ALL secrets (OS Credential Manager
//! via the `keyring` crate) and ALL network requests. The React renderer only
//! receives sanitized [`ProviderSnapshot`]s — secrets are never sent to the
//! frontend, logged, or included in error messages.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use omnibar_core::auth::{
    antigravity_authorize_url, claude_authorize_url, claude_code_payload, codex_authorize_url,
    codex_code_payload, kimi_device_authorization_payload, kimi_device_token_payload,
    parse_token_response, pkce_challenge, ANTIGRAVITY_CLIENT_ID,
};
use omnibar_core::history::UsageSample;
use omnibar_core::{ProviderId, ProviderSnapshot, SecretStore};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;

use omnibar_service::{
    antigravity_client_credentials, antigravity_code_payload_env, auth_http_client,
    compute_snapshots, current_settings, form_pairs, open_url, parse_provider, persist_settings,
    post_form, post_json, random_from, store_tokens, AppSettings, AppState, PendingAuth,
};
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
    let mut updated = current_settings(&state);
    let old_language = updated.language.clone();
    if let Some(language) = language {
        if !matches!(language.as_str(), "en" | "es") {
            return Err(format!("unsupported language: {language}"));
        }
        updated.language = language;
    }
    if let Some(theme) = theme {
        updated.theme = theme;
    }
    if let Some(font) = font {
        updated.font = font;
    }
    if let Some(mono_font) = mono_font {
        updated.mono_font = mono_font;
    }
    if let Some(refresh_interval_minutes) = refresh_interval_minutes {
        updated.refresh_interval_minutes = refresh_interval_minutes;
    }
    if let Some(alert_threshold_percent) = alert_threshold_percent {
        updated.alert_threshold_percent = alert_threshold_percent;
    }
    if let Some(widget_on_startup) = widget_on_startup {
        updated.widget_on_startup = widget_on_startup;
    }
    if let Some(panel_on_startup) = panel_on_startup {
        updated.panel_on_startup = panel_on_startup;
    }
    let updated = updated.normalized();

    if let Ok(mut guard) = state.settings.lock() {
        *guard = updated.clone();
    }
    persist_settings(&state, &updated)?;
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
    #[cfg(windows)]
    {
        windows_list_fonts()
    }
    #[cfg(not(windows))]
    {
        unix_list_fonts()
    }
}

#[cfg(windows)]
fn font_family_from_value_name(raw: &str) -> Option<String> {
    let mut name = raw.trim().to_string();
    for suffix in [" (TrueType)", " (OpenType)"] {
        if let Some(stripped) = name.strip_suffix(suffix) {
            name = stripped.to_string();
        }
    }
    loop {
        let mut changed = false;
        for style in [
            " Negrita Cursiva",
            " Negrita",
            " Cursiva",
            " Bold Italic",
            " Bold",
            " Italic",
            " Oblique",
            " Semibold",
            " Extralight",
            " Ultralight",
            " Light",
            " Medium",
            " Regular",
            " Thin",
            " Heavy",
            " Condensed",
            " Narrow",
            " Roman",
            " Book",
        ] {
            if let Some(stripped) = name.strip_suffix(style) {
                if !stripped.is_empty() {
                    name = stripped.to_string();
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

#[cfg(windows)]
fn windows_list_fonts() -> Vec<String> {
    let mut families = std::collections::BTreeSet::new();
    for hive in [
        r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts",
        r"HKCU\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts",
    ] {
        if let Ok(out) = std::process::Command::new("reg.exe")
            .args(["query", hive])
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                let Some(idx) = line.find("REG_SZ") else {
                    continue;
                };
                if let Some(family) = font_family_from_value_name(line[..idx].trim()) {
                    families.insert(family);
                }
            }
        }
    }
    families.into_iter().collect()
}

#[cfg(not(windows))]
fn unix_list_fonts() -> Vec<String> {
    let mut families = std::collections::BTreeSet::new();
    if let Ok(out) = std::process::Command::new("fc-list")
        .args([":", "family"])
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            if let Some(family) = line.split(',').next() {
                let family = family.trim();
                if !family.is_empty() {
                    families.insert(family.to_string());
                }
            }
        }
    }
    families.into_iter().collect()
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

fn set_pending_status(state: &AppState, provider: ProviderId, status: &str) {
    if let Ok(mut map) = state.pending_auth.lock() {
        match map.get_mut(&provider) {
            Some(p) => p.status = status.to_string(),
            None => {
                map.insert(
                    provider,
                    PendingAuth {
                        verifier: None,
                        state: None,
                        device_code: None,
                        status: status.to_string(),
                    },
                );
            }
        }
    }
}

const PKCE_ALPHABET: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

#[tauri::command]
fn start_claude_login(state: tauri::State<'_, Arc<AppState>>) -> Result<String, String> {
    let verifier = random_from(PKCE_ALPHABET, 64);
    let state_token = random_from(PKCE_ALPHABET, 32);
    let url = claude_authorize_url(&state_token, &pkce_challenge(&verifier));
    if let Ok(mut map) = state.pending_auth.lock() {
        map.insert(
            ProviderId::Claude,
            PendingAuth {
                verifier: Some(verifier),
                state: Some(state_token),
                device_code: None,
                status: "pending".into(),
            },
        );
    }
    open_url(&url);
    Ok(url)
}

#[tauri::command]
async fn complete_claude_login(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
    code: String,
) -> Result<(), String> {
    let pending = {
        let map = state.pending_auth.lock().map_err(|e| e.to_string())?;
        map.get(&ProviderId::Claude)
            .cloned()
            .ok_or_else(|| "no pending Claude login".to_string())?
    };
    let verifier = pending.verifier.ok_or("no pending Claude login")?;
    let input = code.trim().to_string();
    let (code_value, state_value) = if input.starts_with("http") {
        let url = reqwest::Url::parse(&input).map_err(|e| e.to_string())?;
        let mut c = None;
        let mut s = None;
        for (k, v) in url.query_pairs() {
            if k == "code" {
                c = Some(v.into_owned());
            } else if k == "state" {
                s = Some(v.into_owned());
            }
        }
        (c.ok_or("no code in pasted URL")?, s)
    } else if let Some((c, s)) = input.split_once('#') {
        (c.to_string(), Some(s.to_string()))
    } else {
        (input, None)
    };
    if let (Some(expected), Some(got)) = (pending.state.as_deref(), state_value.as_deref()) {
        if expected != got {
            return Err("state mismatch".into());
        }
    }
    let client = auth_http_client();
    let (status, body) = post_json(
        &client,
        "https://platform.claude.com/v1/oauth/token",
        &claude_code_payload(&code_value, &verifier),
        &[("anthropic-beta", "oauth-2025-04-20")],
    )
    .await?;
    if !(200..300).contains(&status) {
        set_pending_status(&state, ProviderId::Claude, "failed:api");
        return Err(format!("Claude token exchange HTTP {status}"));
    }
    let tokens = parse_token_response(&body)?;
    store_tokens(&state, ProviderId::Claude, &tokens)?;
    if let Ok(mut map) = state.pending_auth.lock() {
        map.remove(&ProviderId::Claude);
    }
    {
        use tauri::Emitter as _;
        let snaps = compute_snapshots(&state).await;
        let _ = app.emit("snapshots-updated", &snaps);
    }
    Ok(())
}

/// Shared loopback OAuth callback: binds 127.0.0.1:<port>, waits up to 5 min
/// for the provider redirect, then exchanges the code for tokens.
async fn begin_loopback_login(
    app: &tauri::AppHandle,
    state: &Arc<AppState>,
    provider: ProviderId,
    port: u16,
    verifier: String,
    expected_state: String,
    url: String,
) -> Result<String, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .map_err(|e| format!("cannot bind loopback port {port}: {e}"))?;
    open_url(&url);
    let st = state.clone();
    let app_c = app.clone();
    tauri::async_runtime::spawn(async move {
        use tauri::Emitter as _;
        let accepted = tokio::time::timeout(Duration::from_secs(300), listener.accept()).await;
        let run = async {
            let (mut stream, _) = accepted
                .map_err(|_| "timeout".to_string())?
                .map_err(|e| e.to_string())?;
            let mut buf = vec![0u8; 8192];
            let n = stream.read(&mut buf).await.map_err(|e| e.to_string())?;
            let request = String::from_utf8_lossy(&buf[..n]).to_string();
            let body = "OmniBar login received. You can close this tab.";
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes()).await;
            let _ = stream.flush().await;
            let target = request.split_whitespace().nth(1).unwrap_or("");
            let query = target.split('?').nth(1).unwrap_or("");
            let mut code: Option<String> = None;
            let mut state_got: Option<String> = None;
            for pair in query.split('&') {
                if let Some((k, v)) = pair.split_once('=') {
                    if k == "code" {
                        code = Some(v.to_string());
                    } else if k == "state" {
                        state_got = Some(v.to_string());
                    }
                }
            }
            let code = code.ok_or_else(|| "no code in callback".to_string())?;
            if let Some(got) = state_got.as_deref() {
                if got != expected_state {
                    return Err("state mismatch".to_string());
                }
            }
            let client = auth_http_client();
            let (status, body) = match provider {
                ProviderId::Antigravity => {
                    post_form(
                        &client,
                        "https://oauth2.googleapis.com/token",
                        &form_pairs(&antigravity_code_payload_env(&code, &verifier)),
                        &[],
                    )
                    .await?
                }
                _ => {
                    post_form(
                        &client,
                        "https://auth.openai.com/oauth/token",
                        &form_pairs(&codex_code_payload(&code, &verifier)),
                        &[],
                    )
                    .await?
                }
            };
            if !(200..300).contains(&status) {
                return Err(format!("token exchange HTTP {status}"));
            }
            let tokens = parse_token_response(&body)?;
            store_tokens(&st, provider, &tokens)?;
            Ok::<(), String>(())
        };
        match run.await {
            Ok(()) => {
                set_pending_status(&st, provider, "complete");
                let snaps = compute_snapshots(&st).await;
                let _ = app_c.emit("snapshots-updated", &snaps);
            }
            Err(reason) => set_pending_status(
                &st,
                provider,
                &format!("failed:{}", reason.chars().take(80).collect::<String>()),
            ),
        }
    });
    Ok(url)
}

#[tauri::command]
async fn start_codex_login(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
) -> Result<String, String> {
    let verifier = random_from(PKCE_ALPHABET, 64);
    let state_token = random_from(PKCE_ALPHABET, 32);
    if let Ok(mut map) = state.pending_auth.lock() {
        map.insert(
            ProviderId::Codex,
            PendingAuth {
                verifier: Some(verifier.clone()),
                state: Some(state_token.clone()),
                device_code: None,
                status: "pending".into(),
            },
        );
    }
    let url = codex_authorize_url(&state_token, &pkce_challenge(&verifier));
    begin_loopback_login(
        &app,
        &state,
        ProviderId::Codex,
        1455,
        verifier,
        state_token,
        url,
    )
    .await
}

/// Antigravity login: Google loopback flow on the official client's port.
/// Uses the public installed-app OAuth client (env-overridable, see
/// antigravity_client_credentials). No agy/Antigravity install required.
#[tauri::command]
async fn start_antigravity_login(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
) -> Result<String, String> {
    let verifier = random_from(PKCE_ALPHABET, 64);
    let state_token = random_from(PKCE_ALPHABET, 32);
    if let Ok(mut map) = state.pending_auth.lock() {
        map.insert(
            ProviderId::Antigravity,
            PendingAuth {
                verifier: Some(verifier.clone()),
                state: Some(state_token.clone()),
                device_code: None,
                status: "pending".into(),
            },
        );
    }
    let mut url = antigravity_authorize_url(&state_token, &pkce_challenge(&verifier));
    let (client_id, _) = antigravity_client_credentials();
    if client_id != ANTIGRAVITY_CLIENT_ID {
        url = url.replacen(ANTIGRAVITY_CLIENT_ID, &client_id, 1);
    }
    begin_loopback_login(
        &app,
        &state,
        ProviderId::Antigravity,
        51121,
        verifier,
        state_token,
        url,
    )
    .await
}

#[derive(Debug, Serialize)]
struct KimiStartInfo {
    user_code: String,
    verification_url: String,
}

#[derive(Debug, Default, Deserialize)]
struct KimiDeviceResp {
    #[serde(default)]
    user_code: String,
    #[serde(default)]
    device_code: String,
    #[serde(default)]
    verification_uri: Option<String>,
    #[serde(default)]
    verification_uri_complete: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    expires_in: Option<u64>,
    #[serde(default)]
    #[allow(dead_code)]
    interval: Option<u64>,
}

fn is_trusted_kimi_uri(uri: &str) -> bool {
    if uri.is_empty() {
        return true;
    }
    match reqwest::Url::parse(uri) {
        Ok(u) => {
            u.scheme() == "https"
                && u.host_str()
                    .map(|h| h == "kimi.com" || h.ends_with(".kimi.com"))
                    .unwrap_or(false)
        }
        Err(_) => false,
    }
}

fn kimi_identity_headers() -> Vec<(&'static str, String)> {
    vec![
        ("X-Msh-Platform", "kimi_code_cli".to_string()),
        ("X-Msh-Version", env!("CARGO_PKG_VERSION").to_string()),
        ("X-Msh-Device-Name", "OmniBar".to_string()),
        ("X-Msh-Device-Model", "OmniBar Desktop".to_string()),
    ]
}

#[tauri::command]
async fn start_kimi_login(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
) -> Result<KimiStartInfo, String> {
    let client = auth_http_client();
    let owned_headers = kimi_identity_headers();
    let headers: Vec<(&str, &str)> = owned_headers
        .iter()
        .map(|(k, v)| (*k, v.as_str()))
        .collect();
    let (status, body) = post_form(
        &client,
        "https://auth.kimi.com/api/oauth/device_authorization",
        &form_pairs(&kimi_device_authorization_payload()),
        &headers,
    )
    .await?;
    if !(200..300).contains(&status) {
        return Err(format!("Kimi device authorization HTTP {status}"));
    }
    let resp: KimiDeviceResp = serde_json::from_value(body).map_err(|e| e.to_string())?;
    if resp.user_code.is_empty() || resp.device_code.is_empty() {
        return Err("invalid device authorization response".into());
    }
    let verification_uri = resp.verification_uri.clone().unwrap_or_default();
    let verification_uri_complete = resp.verification_uri_complete.clone().unwrap_or_default();
    if !is_trusted_kimi_uri(&verification_uri) || !is_trusted_kimi_uri(&verification_uri_complete) {
        return Err("untrusted verification URL".into());
    }
    let url_to_open = if !verification_uri_complete.is_empty() {
        verification_uri_complete.clone()
    } else {
        verification_uri.clone()
    };
    if let Ok(mut map) = state.pending_auth.lock() {
        map.insert(
            ProviderId::Kimi,
            PendingAuth {
                verifier: None,
                state: None,
                device_code: Some(resp.device_code),
                status: "pending".into(),
            },
        );
    }
    // Background polling (independent of any window staying open): survives
    // the user closing Settings after approving in the browser.
    {
        let device_code = state
            .pending_auth
            .lock()
            .ok()
            .and_then(|m| m.get(&ProviderId::Kimi).and_then(|p| p.device_code.clone()));
        if let Some(device_code) = device_code {
            let st = state.inner().clone();
            let app_c = app.clone();
            let mut interval_secs = resp.interval.filter(|v| *v > 0).unwrap_or(5);
            tauri::async_runtime::spawn(async move {
                use tauri::Emitter as _;
                let deadline = tokio::time::Instant::now() + Duration::from_secs(15 * 60);
                loop {
                    if tokio::time::Instant::now() >= deadline {
                        set_pending_status(&st, ProviderId::Kimi, "failed:expired");
                        break;
                    }
                    let owned_headers = kimi_identity_headers();
                    let headers: Vec<(&str, &str)> = owned_headers
                        .iter()
                        .map(|(k, v)| (*k, v.as_str()))
                        .collect();
                    let client = auth_http_client();
                    match post_form(
                        &client,
                        "https://auth.kimi.com/api/oauth/token",
                        &form_pairs(&kimi_device_token_payload(&device_code)),
                        &headers,
                    )
                    .await
                    {
                        Ok((status, body)) if (200..300).contains(&status) => {
                            match parse_token_response(&body) {
                                Ok(tokens) => {
                                    let _ = store_tokens(&st, ProviderId::Kimi, &tokens);
                                    set_pending_status(&st, ProviderId::Kimi, "complete");
                                    let snaps = compute_snapshots(&st).await;
                                    let _ = app_c.emit("snapshots-updated", &snaps);
                                }
                                Err(_) => set_pending_status(&st, ProviderId::Kimi, "failed:api"),
                            }
                            break;
                        }
                        Ok((_, body)) => {
                            let error = body.get("error").and_then(|v| v.as_str()).unwrap_or("");
                            match error {
                                "authorization_pending" => {}
                                "slow_down" => interval_secs += 5,
                                "expired_token" => {
                                    set_pending_status(&st, ProviderId::Kimi, "failed:expired");
                                    break;
                                }
                                "access_denied" => {
                                    set_pending_status(&st, ProviderId::Kimi, "failed:denied");
                                    break;
                                }
                                _ => {
                                    set_pending_status(&st, ProviderId::Kimi, "failed:api");
                                    break;
                                }
                            }
                        }
                        Err(_) => {
                            set_pending_status(&st, ProviderId::Kimi, "failed:network");
                            break;
                        }
                    }
                    tokio::time::sleep(Duration::from_secs(interval_secs)).await;
                }
            });
        }
    }
    if !url_to_open.is_empty() {
        open_url(&url_to_open);
    }
    Ok(KimiStartInfo {
        user_code: resp.user_code,
        verification_url: url_to_open,
    })
}

#[tauri::command]
fn auth_login_status(
    state: tauri::State<'_, Arc<AppState>>,
    provider: String,
) -> Result<String, String> {
    let provider = parse_provider(&provider)?;
    let map = state.pending_auth.lock().map_err(|e| e.to_string())?;
    Ok(map
        .get(&provider)
        .map(|p| p.status.clone())
        .unwrap_or_else(|| "none".to_string()))
}

#[tauri::command]
fn cancel_login(state: tauri::State<'_, Arc<AppState>>, provider: String) -> Result<(), String> {
    let provider = parse_provider(&provider)?;
    if let Ok(mut map) = state.pending_auth.lock() {
        map.remove(&provider);
    }
    Ok(())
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
