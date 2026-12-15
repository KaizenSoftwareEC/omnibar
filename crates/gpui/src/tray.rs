//! System tray for the GPUI shell, via the `tray-icon` crate
//! (Shell_NotifyIcon on Windows; GPUI core has no tray of its own).
//!
//! Tray/menu events arrive on tray-icon's global channels; a poll thread
//! forwards them over an mpsc channel drained by a GPUI task. The tray icon and
//! a handle to the shell live in statics so any surface (Settings
//! language change, autostart toggle, periodic refresh) can rebuild the
//! menu / tooltip with [`refresh_tray`].

use crate::shell::{Shell, TrayAction};
use core::configured_panel_snapshots;
use gpui::App;
use service::current_settings;
use std::cell::{Cell, RefCell};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};

// TrayIcon is !Send (platform Rc inside) and owned by the GPUI main
// thread; refreshes requested from other threads simply no-op here.
thread_local! {
    static TRAY: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
    /// Whether the red alert variant is currently shown (swap only on change).
    static TRAY_CRITICAL: Cell<bool> = const { Cell::new(false) };
}
static SHELL: OnceLock<Arc<Shell>> = OnceLock::new();

fn load_icon(red: bool) -> Icon {
    const PNG: &[u8] = include_bytes!("../assets/icon.png");
    if let Ok(img) = image::load_from_memory(PNG) {
        let img = img.resize_exact(32, 32, image::imageops::FilterType::Lanczos3);
        let mut rgba = img.to_rgba8();
        if red {
            // Alert variant: remap the glyph to red by luminance, alpha kept.
            for px in rgba.pixels_mut() {
                let [r, g, b, a] = px.0;
                let lum = (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32) / 255.0;
                px.0 = [
                    (255.0 * lum) as u8,
                    (36.0 * lum) as u8,
                    (36.0 * lum) as u8,
                    a,
                ];
            }
        }
        let (width, height) = rgba.dimensions();
        if let Ok(icon) = Icon::from_rgba(rgba.into_raw(), width, height) {
            return icon;
        }
    }
    // Fallback: solid accent block (better than no tray at all).
    let rgb = if red {
        vec![0xd8, 0x3a, 0x2e, 0xff]
    } else {
        vec![0x7f, 0xb4, 0xca, 0xff]
    };
    Icon::from_rgba(rgb.repeat(32 * 32), 32, 32).expect("static-size tray icon")
}

fn tooltip(shell: &Shell) -> String {
    let lang = current_settings(&shell.service).language;
    let locales = crate::i18n::Locales::shared();
    let title = locales.t(&lang, "app.title");
    let cached: Vec<_> = shell
        .service
        .cache
        .lock()
        .map(|m| m.values().cloned().collect())
        .unwrap_or_default();
    tooltip_text(&title, &configured_panel_snapshots(&cached))
}

/// Tray tooltip text: app title plus each configured account's worst
/// remaining percent. Collapsing every account/window to one minimum
/// let a single exhausted model-group bucket (e.g. Antigravity's
/// Claude/GPT weekly at 0% remaining) pin the tooltip at 0% forever
/// and hide the rest of the user's plans; per-account values keep the
/// exhausted one visible without masking the others.
fn tooltip_text(title: &str, snaps: &[core::ProviderSnapshot]) -> String {
    let mut parts: Vec<String> = Vec::new();
    for snap in snaps {
        if let Some(pct) = snap.worst_remaining_percent() {
            let name = match &snap.account_label {
                Some(label) => format!("{} ({label})", snap.provider.display_name()),
                None => snap.provider.display_name().to_string(),
            };
            parts.push(format!("{name} {pct:.0}%"));
        }
    }
    if parts.is_empty() {
        return title.to_string();
    }
    // Windows tray tooltips cap at 128 chars: stop adding accounts
    // once the next one would blow the budget.
    let mut text = format!("{title} — ");
    for part in &parts {
        let extra = part.len() + if text.ends_with("— ") { 0 } else { 3 };
        if text.len() + extra > 120 {
            break;
        }
        if !text.ends_with("— ") {
            text.push_str(" · ");
        }
        text.push_str(part);
    }
    if text == format!("{title} — ") {
        title.to_string()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::{ProviderId, ProviderSnapshot, QuotaWindow, SnapshotStatus};

    fn snap(provider: ProviderId, label: Option<&str>, used: &[f64]) -> ProviderSnapshot {
        ProviderSnapshot {
            provider,
            account_id: "default".to_string(),
            account_label: label.map(str::to_string),
            auth_method: None,
            plan: None,
            windows: used
                .iter()
                .enumerate()
                .map(|(i, u)| QuotaWindow {
                    id: format!("w{i}"),
                    label: format!("w{i}"),
                    used_percent: *u,
                    resets_at_unix: None,
                    window_seconds: None,
                })
                .collect(),
            balances: vec![],
            status: SnapshotStatus::Ok,
            fetched_at_unix: 0,
            stale: false,
            detail: None,
            detail_value: None,
        }
    }

    #[test]
    fn tooltip_lists_each_account_worst_instead_of_single_minimum() {
        // Antigravity's exhausted Claude/GPT weekly bucket reports 0%
        // remaining; Kimi still has 29% on its 5h window. The tooltip
        // must show both, not collapse to a lone "0%".
        let snaps = vec![
            snap(ProviderId::Kimi, None, &[71.0, 28.0]),
            snap(ProviderId::Antigravity, Some("Hitsu"), &[10.0, 100.0]),
        ];
        let text = tooltip_text("OmniBar", &snaps);
        assert!(text.contains("Kimi 29%"), "{text}");
        assert!(text.contains("Antigravity (Hitsu) 0%"), "{text}");
    }

    #[test]
    fn tooltip_without_windows_is_title_only() {
        let snaps = vec![snap(ProviderId::Claude, None, &[])];
        assert_eq!(tooltip_text("OmniBar", &snaps), "OmniBar");
    }
}

fn build_menu(shell: &Shell) -> Menu {
    let lang = current_settings(&shell.service).language;
    let locales = crate::i18n::Locales::shared();
    let menu = Menu::new();
    let widget_open = shell.widget.lock().map(|g| g.is_some()).unwrap_or(false);
    let _ = menu.append(&menu_item("panel", locales.t(&lang, "tray.panel")));
    let _ = menu.append(&CheckMenuItem::with_id(
        "widget",
        locales.t(&lang, "tray.widget"),
        true,
        widget_open,
        None,
    ));
    let _ = menu.append(&menu_item("refresh", locales.t(&lang, "tray.refresh")));
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&CheckMenuItem::with_id(
        "autostart",
        locales.t(&lang, "settings.autostart"),
        true,
        crate::autostart::is_enabled(),
        None,
    ));
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&menu_item("settings", locales.t(&lang, "tray.settings")));
    let _ = menu.append(&menu_item("quit", locales.t(&lang, "tray.quit")));
    menu
}

fn menu_item(id: &str, text: String) -> MenuItem {
    MenuItem::with_id(id, text, true, None)
}

/// Rebuild menu + tooltip from current state (main thread; no-op off it
/// or before init).
pub fn refresh_tray() {
    let Some(shell) = SHELL.get() else {
        return;
    };
    // Red tray variant while any provider is below its alert threshold (S1).
    let critical = shell
        .alerts
        .lock()
        .map(|s| s.any_breached())
        .unwrap_or(false);
    TRAY.with(|slot| {
        if let Some(tray) = slot.borrow().as_ref() {
            let was = TRAY_CRITICAL.with(|c| c.get());
            if was != critical {
                let _ = tray.set_icon(Some(load_icon(critical)));
                TRAY_CRITICAL.with(|c| c.set(critical));
            }
            let _ = tray.set_menu(Some(Box::new(build_menu(shell))));
            let _ = tray.set_tooltip(Some(tooltip(shell)));
        }
    });
}

/// Create the tray icon (must run on the GPUI main thread), spawn a
/// poll thread forwarding tray/menu events over an mpsc channel, and a
/// GPUI task draining that channel onto the main loop (AsyncApp itself
/// is main-thread bound, so events never jump threads directly).
pub fn init(shell: Arc<Shell>, cx: &mut App) {
    let _ = SHELL.set(shell.clone());
    match TrayIconBuilder::new()
        .with_menu_on_left_click(false)
        .with_menu(Box::new(build_menu(&shell)))
        .with_tooltip(tooltip(&shell))
        .with_icon(load_icon(false))
        .build()
    {
        Ok(tray) => {
            TRAY.with(|slot| *slot.borrow_mut() = Some(tray));
        }
        Err(error) => {
            eprintln!("OmniBar: tray init failed: {error}");
            return;
        }
    }

    let (sender, receiver) = std::sync::mpsc::channel::<(TrayAction, Option<(i32, i32)>)>();
    std::thread::spawn(move || loop {
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            use tray_icon::{MouseButton, MouseButtonState};
            if let TrayIconEvent::Click {
                rect,
                button,
                button_state,
                ..
            } = event
            {
                if button == MouseButton::Left && button_state == MouseButtonState::Up {
                    let center = (
                        (rect.position.x + rect.size.width as f64 / 2.0) as i32,
                        (rect.position.y + rect.size.height as f64 / 2.0) as i32,
                    );
                    let _ = sender.send((TrayAction::TogglePanel, Some(center)));
                }
            }
        }
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            let action = match event.id.as_ref() {
                "panel" => Some(TrayAction::TogglePanel),
                "widget" => Some(TrayAction::ToggleWidget),
                "refresh" => Some(TrayAction::Refresh),
                "settings" => Some(TrayAction::OpenSettings),
                "autostart" => Some(TrayAction::ToggleAutostart),
                "quit" => Some(TrayAction::Quit),
                _ => None,
            };
            if let Some(action) = action {
                let _ = sender.send((action, None));
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    });

    cx.spawn(async move |cx| loop {
        while let Ok((action, rect)) = receiver.try_recv() {
            let shell_ref = &shell;
            let _ =
                cx.update(|app| crate::shell::dispatch_tray_action(app, shell_ref, action, rect));
        }
        cx.background_executor()
            .timer(Duration::from_millis(120))
            .await;
    })
    .detach();
}
