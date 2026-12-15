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

#[cfg(windows)]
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
    let locales = crate::i18n::Locales::shared();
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
            play_alert_sound_named(settings.alert_sound_name.as_deref());
        }
        if settings.alerts_overlay_enabled && !overlay_shown {
            crate::shell::show_alert_overlay(cx, shell, &title, &body);
            overlay_shown = true;
        }
    }
}

/// App-update notification: same toast/overlay channels and toggles as
/// quota alerts, never sound. Dedupe/dismiss policy lives in the shell.
pub(crate) fn dispatch_update_available(
    info: &service::UpdateInfo,
    settings: &AppSettings,
    cx: &mut AsyncApp,
    shell: &Arc<crate::shell::Shell>,
) {
    let locales = crate::i18n::Locales::shared();
    let lang = &settings.language;
    let title = locales.t(lang, "updates.notifyTitle");
    let body = locales.t_repl(lang, "updates.notifyBody", &[("version", &info.version)]);
    tracing::info!(version = %info.version, "update available");
    if settings.alerts_toast_enabled {
        toast(&title, &body);
    }
    if settings.alerts_overlay_enabled {
        crate::shell::show_alert_overlay(cx, shell, &title, &body);
    }
}

fn window_label(
    snaps: &[ProviderSnapshot],
    provider: core::ProviderId,
    account_id: &str,
    window_id: &str,
    locales: &crate::i18n::Locales,
    lang: &str,
) -> String {
    let label = snaps
        .iter()
        .filter(|s| s.provider == provider && s.account_id == account_id)
        .find_map(|s| s.windows.iter().find(|w| w.id == window_id))
        .or_else(|| {
            snaps
                .iter()
                .filter(|s| s.provider == provider)
                .find_map(|s| s.windows.iter().find(|w| w.id == window_id))
        })
        .map(|w| w.label.clone())
        .unwrap_or_else(|| window_id.to_string());
    // Parser labels may be i18n keys ("window.claudeWeekly"); translate
    // dotted keys like the panel does, pass raw names through untouched.
    if label.contains('.') {
        locales.t(lang, &label)
    } else {
        label
    }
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
            account_id,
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
                    (
                        "window",
                        &window_label(snaps, *provider, account_id, window_id, locales, lang),
                    ),
                ],
            ),
            true,
        ),
        AlertEvent::Exhausted {
            provider,
            account_id,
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
                &[(
                    "window",
                    &window_label(snaps, *provider, account_id, window_id, locales, lang),
                )],
            ),
            true,
        ),
        AlertEvent::Restored {
            provider,
            account_id,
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
                    (
                        "window",
                        &window_label(snaps, *provider, account_id, window_id, locales, lang),
                    ),
                ],
            ),
            false,
        ),
        AlertEvent::ResetSoon {
            provider,
            account_id,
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
                        (
                            "window",
                            &window_label(snaps, *provider, account_id, window_id, locales, lang),
                        ),
                        ("minutes", &minutes),
                    ],
                ),
                false,
            )
        }
        AlertEvent::PaceRunningOut {
            provider,
            account_id,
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
                        (
                            "window",
                            &window_label(snaps, *provider, account_id, window_id, locales, lang),
                        ),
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

/// Bundled notification sounds (generated WAVs, embedded).
pub(crate) const BUILTIN_SOUNDS: &[(&str, &[u8])] = &[
    ("chime", include_bytes!("../assets/sounds/chime.wav")),
    ("ding", include_bytes!("../assets/sounds/ding.wav")),
    ("alert", include_bytes!("../assets/sounds/alert.wav")),
    ("pop", include_bytes!("../assets/sounds/pop.wav")),
    ("chord", include_bytes!("../assets/sounds/chord.wav")),
];

/// User-supplied custom sounds: .wav files in `<config_dir>/sounds/`.
pub(crate) fn custom_sound_files() -> Vec<String> {
    let Some(dir) = crate::config_dir() else {
        return Vec::new();
    };
    let sounds_dir = dir.join("sounds");
    let Ok(entries) = std::fs::read_dir(&sounds_dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("wav")) {
                p.file_name().map(|n| n.to_string_lossy().into_owned())
            } else {
                None
            }
        })
        .collect();
    names.sort();
    names
}

/// Play the selected alert sound: None = system beep (default),
/// Some("chime"|"ding"|...) = bundled WAV, Some("custom:<file.wav>") =
/// user file from the sounds folder (falls back to the beep). Also
/// used as the preview from Settings.
pub(crate) fn play_alert_sound_named(name: Option<&str>) {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt as _;
        use windows::core::{PCSTR, PCWSTR};
        use windows::Win32::Media::Audio::{
            PlaySoundA, PlaySoundW, SND_ASYNC, SND_FILENAME, SND_MEMORY,
        };
        match name {
            None => sound(),
            Some(n) => {
                if let Some(file) = n.strip_prefix("custom:") {
                    let safe = std::path::Path::new(file)
                        .file_name()
                        .map(|f| f.to_string_lossy().into_owned());
                    let played = safe.and_then(|safe| {
                        let dir = crate::config_dir()?;
                        let path = dir.join("sounds").join(safe);
                        if !path.exists() {
                            return None;
                        }
                        let wide: Vec<u16> = path
                            .as_os_str()
                            .encode_wide()
                            .chain(std::iter::once(0))
                            .collect();
                        let ok = unsafe {
                            PlaySoundW(PCWSTR(wide.as_ptr()), None, SND_FILENAME | SND_ASYNC)
                                .as_bool()
                        };
                        ok.then_some(())
                    });
                    if played.is_none() {
                        sound();
                    }
                } else if let Some((_, bytes)) = BUILTIN_SOUNDS.iter().find(|(n2, _)| *n2 == n) {
                    unsafe {
                        let _ = PlaySoundA(
                            PCSTR::from_raw(bytes.as_ptr()),
                            None,
                            SND_MEMORY | SND_ASYNC,
                        );
                    }
                } else {
                    sound();
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = name;
    }
}

#[cfg(test)]
mod tests {
    use super::copy_of;
    use crate::i18n::Locales;
    use core::alerts::AlertEvent;
    use core::{ProviderId, ProviderSnapshot, QuotaWindow, SnapshotStatus};

    fn snap_with_window() -> Vec<ProviderSnapshot> {
        vec![ProviderSnapshot {
            provider: ProviderId::Claude,
            account_id: "default".to_string(),
            account_label: None,
            auth_method: None,
            plan: None,
            windows: vec![QuotaWindow {
                id: "5h".into(),
                label: "5 hours".into(),
                used_percent: 95.0,
                resets_at_unix: None,
                window_seconds: Some(18_000),
            }],
            balances: vec![],
            status: SnapshotStatus::Ok,
            fetched_at_unix: 0,
            stale: false,
            detail: None,
            detail_value: None,
        }]
    }

    #[test]
    fn pace_copy_and_silent_flag() {
        let locales = Locales::load();
        let snaps = snap_with_window();
        let event = AlertEvent::PaceRunningOut {
            provider: ProviderId::Claude,
            account_id: "default".to_string(),
            window_id: "5h".into(),
            projected_exhaustion_unix: 1_700_003_600,
        };
        let (title, body, sound) = copy_of(&event, &locales, "en", &snaps, 1_700_000_000);
        assert!(title.contains("Claude"), "{title}");
        assert!(body.contains("5 hours"), "{body}");
        assert!(body.contains("1h 0m"), "{body}");
        assert!(!sound, "pace alerts must stay silent");

        // Past projection clamps the countdown to 0m, never negative.
        let past = AlertEvent::PaceRunningOut {
            provider: ProviderId::Claude,
            account_id: "default".to_string(),
            window_id: "5h".into(),
            projected_exhaustion_unix: 1_699_999_000,
        };
        let (_t, body, _s) = copy_of(&past, &locales, "en", &snaps, 1_700_000_000);
        assert!(body.contains("0m"), "{body}");
        assert!(!body.contains('-'), "{body}");
    }
}
