//! Alert dispatch: turn core `AlertEvent`s into user-facing channels
//! (Windows toast + sound today; the on-screen overlay joins from the
//! shell). Copy comes only from locale keys (`alerts.*`).
//!
//! The toast is best-effort: unpackaged Win32 apps need an AppUserModelID
//! with a Start-menu shortcut for WinRT toasts to display, so failures are
//! logged and never block the remaining channels (overlay still alerts).

use core::alerts::AlertEvent;
use core::ProviderSnapshot;
use gpui::AsyncApp;
use service::AppSettings;
use std::sync::Arc;

const APP_ID: &str = "dev.omnibar.app";

/// Dispatch evaluated alert events through the enabled channels.
pub(crate) fn dispatch(
    events: &[AlertEvent],
    settings: &AppSettings,
    snaps: &[ProviderSnapshot],
    now_unix: i64,
    cx: &mut AsyncApp,
    shell: &Arc<crate::shell::Shell>,
) {
    if events.is_empty() {
        return;
    }
    let locales = crate::i18n::Locales::load();
    let lang = &settings.language;
    // One overlay per batch (the first event); toast/sound still cover all.
    let mut overlay_shown = false;
    for event in events {
        tracing::info!(event = ?event, "alert event");
        let (title, body, sound_worthy) = copy_of(event, &locales, lang, snaps, now_unix);
        if settings.alerts_toast_enabled {
            toast(&title, &body);
        }
        if settings.alerts_sound_enabled && sound_worthy {
            sound();
        }
        if settings.alerts_overlay_enabled && !overlay_shown {
            crate::shell::show_alert_overlay(cx, shell, &title, &body);
            overlay_shown = true;
        }
    }
}

fn window_label(snaps: &[ProviderSnapshot], provider: core::ProviderId, window_id: &str) -> String {
    snaps
        .iter()
        .filter(|s| s.provider == provider)
        .find_map(|s| s.windows.iter().find(|w| w.id == window_id))
        .map(|w| w.label.clone())
        .unwrap_or_else(|| window_id.to_string())
}

/// Localized (title, body, worth a sound) for one event.
fn copy_of(
    event: &AlertEvent,
    locales: &crate::i18n::Locales,
    lang: &str,
    snaps: &[ProviderSnapshot],
    now_unix: i64,
) -> (String, String, bool) {
    let pct = |v: f64| format!("{v:.0}");
    match event {
        AlertEvent::ThresholdBreach {
            provider,
            window_id,
            remaining_percent,
        } => (
            locales.t_repl(
                lang,
                "alerts.breachTitle",
                &[("provider", provider.display_name())],
            ),
            locales.t_repl(
                lang,
                "alerts.breachBody",
                &[
                    ("percent", &pct(*remaining_percent)),
                    ("window", &window_label(snaps, *provider, window_id)),
                ],
            ),
            true,
        ),
        AlertEvent::Exhausted {
            provider,
            window_id,
        } => (
            locales.t_repl(
                lang,
                "alerts.exhaustedTitle",
                &[("provider", provider.display_name())],
            ),
            locales.t_repl(
                lang,
                "alerts.exhaustedBody",
                &[("window", &window_label(snaps, *provider, window_id))],
            ),
            true,
        ),
        AlertEvent::Restored {
            provider,
            window_id,
            remaining_percent,
        } => (
            locales.t_repl(
                lang,
                "alerts.restoredTitle",
                &[("provider", provider.display_name())],
            ),
            locales.t_repl(
                lang,
                "alerts.restoredBody",
                &[
                    ("percent", &pct(*remaining_percent)),
                    ("window", &window_label(snaps, *provider, window_id)),
                ],
            ),
            false,
        ),
        AlertEvent::ResetSoon {
            provider,
            window_id,
            resets_at_unix,
        } => {
            let minutes = ((resets_at_unix - now_unix).max(0) / 60).to_string();
            (
                locales.t_repl(
                    lang,
                    "alerts.resetSoonTitle",
                    &[("provider", provider.display_name())],
                ),
                locales.t_repl(
                    lang,
                    "alerts.resetSoonBody",
                    &[
                        ("window", &window_label(snaps, *provider, window_id)),
                        ("minutes", &minutes),
                    ],
                ),
                false,
            )
        }
        AlertEvent::PaceRunningOut {
            provider,
            window_id,
            projected_exhaustion_unix,
        } => {
            let when = crate::panel::countdown_text((projected_exhaustion_unix - now_unix).max(0));
            (
                locales.t_repl(
                    lang,
                    "alerts.paceTitle",
                    &[("provider", provider.display_name())],
                ),
                locales.t_repl(
                    lang,
                    "alerts.paceBody",
                    &[
                        ("window", &window_label(snaps, *provider, window_id)),
                        ("when", &when),
                    ],
                ),
                false,
            )
        }
        AlertEvent::CredentialExpiring { provider, .. } => (
            locales.t_repl(
                lang,
                "alerts.credentialTitle",
                &[("provider", provider.display_name())],
            ),
            locales.t(lang, "alerts.credentialBody"),
            true,
        ),
    }
}

#[cfg(windows)]
fn toast(title: &str, body: &str) {
    if let Err(e) = toast_attempt(title, body) {
        tracing::warn!(error = %e, "alert toast failed");
    }
}

#[cfg(not(windows))]
fn toast(title: &str, body: &str) {
    tracing::debug!(%title, %body, "alert toast (non-windows: log only)");
}

#[cfg(windows)]
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(windows)]
fn toast_attempt(title: &str, body: &str) -> windows::core::Result<()> {
    use std::sync::Once;
    use windows::core::HSTRING;
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    static INIT: Once = Once::new();
    INIT.call_once(|| unsafe {
        let _ = windows::Win32::System::WinRT::RoInitialize(
            windows::Win32::System::WinRT::RO_INIT_SINGLETHREADED,
        );
        let app_id = HSTRING::from(APP_ID);
        let pwstr = windows::core::PCWSTR(app_id.as_ptr());
        let _ = windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(pwstr);
    });
    {
        let xml = format!(
            "<toast><visual><binding template=\"ToastText02\"><text id=\"1\">{}</text><text id=\"2\">{}</text></binding></visual></toast>",
            xml_escape(title),
            xml_escape(body)
        );
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(xml))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?
            .Show(&toast)?;
        Ok(())
    }
}

#[cfg(windows)]
fn sound() {
    use windows::Win32::System::Diagnostics::Debug::MessageBeep;
    use windows::Win32::UI::WindowsAndMessaging::MB_ICONEXCLAMATION;
    unsafe {
        let _ = MessageBeep(MB_ICONEXCLAMATION);
    }
}

#[cfg(not(windows))]
fn sound() {}
