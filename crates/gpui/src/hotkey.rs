//! Global hotkey thread (ROADMAP §3): a dedicated poll thread owns the
//! Win32 `RegisterHotKey` registrations (thread-queue messages), mirroring
//! the tray poll thread. It re-reads settings every 250 ms and diffs the
//! desired registrations, so combo/enable changes apply live without a
//! restart; a combo already taken by another app is logged once per change
//! and simply stays unregistered. Actions drain onto the GPUI main loop
//! through an mpsc channel, like tray events.

use crate::shell::{dispatch_tray_action, Shell, TrayAction};
use service::AppState;
#[cfg(windows)]
use service::{current_settings, settings_version};
use std::sync::{mpsc, Arc};
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
pub(crate) enum HotkeyAction {
    TogglePanel,
    CycleProvider,
}

#[cfg(windows)]
const PANEL_ID: i32 = 0xC001;
#[cfg(windows)]
const CYCLE_ID: i32 = 0xC002;

/// Spawn the hotkey thread and the GPUI drain task (same pattern as tray).
pub(crate) fn init(shell: Arc<Shell>, cx: &mut gpui::App) {
    let (sender, receiver) = mpsc::channel::<HotkeyAction>();
    let state = shell.service.clone();
    std::thread::spawn(move || hotkey_thread(state, sender));
    cx.spawn(async move |cx| loop {
        while let Ok(action) = receiver.try_recv() {
            let shell_ref = &shell;
            let _ = cx.update(|app| match action {
                HotkeyAction::TogglePanel => {
                    dispatch_tray_action(app, shell_ref, TrayAction::TogglePanel, None)
                }
                HotkeyAction::CycleProvider => crate::shell::cycle_panel_provider(app, shell_ref),
            });
        }
        cx.background_executor()
            .timer(Duration::from_millis(120))
            .await;
    })
    .detach();
}

/// Win32 HOT_KEY_MODIFIERS bits (MOD_ALT/MOD_CONTROL/MOD_SHIFT/MOD_NOREPEAT),
/// kept platform-free so combo parsing is unit-testable off Windows.
const MOD_ALT_BITS: u32 = 0x0001;
const MOD_CONTROL_BITS: u32 = 0x0002;
const MOD_SHIFT_BITS: u32 = 0x0004;
const MOD_NOREPEAT_BITS: u32 = 0x4000;

/// Map a canonical combo key part ("k", "5", "f5") to a Windows VK code.
fn vk_for_key(key: &str) -> Option<u32> {
    if key.len() == 1 {
        return match key.chars().next()? {
            'a'..='z' => Some(key.chars().next().unwrap().to_ascii_uppercase() as u32),
            '0'..='9' => Some(key.chars().next().unwrap() as u32),
            _ => None,
        };
    }
    if let Some(rest) = key.strip_prefix('f') {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(n) = rest.parse::<u32>() {
                if (1..=12).contains(&n) {
                    return Some(0x70 + n - 1);
                }
            }
        }
    }
    None
}

/// Parse a canonical combo ("ctrl+shift+k") into (modifier bits incl.
/// MOD_NOREPEAT, vk). Requires at least one modifier and exactly one key
/// part; duplicated modifiers or keys are rejected. Stored combos are
/// already canonicalized service-side, so this is a defensive second gate.
fn parse_combo(combo: &str) -> Option<(u32, u32)> {
    let mut mods: u32 = 0;
    let mut vk: Option<u32> = None;
    for part in combo.split('+') {
        match part {
            "ctrl" if mods & MOD_CONTROL_BITS == 0 => mods |= MOD_CONTROL_BITS,
            "alt" if mods & MOD_ALT_BITS == 0 => mods |= MOD_ALT_BITS,
            "shift" if mods & MOD_SHIFT_BITS == 0 => mods |= MOD_SHIFT_BITS,
            "ctrl" | "alt" | "shift" => return None,
            _ => {
                if vk.is_some() {
                    return None;
                }
                vk = vk_for_key(part);
                if vk.is_none() {
                    return None;
                }
            }
        }
    }
    if mods == 0 {
        return None;
    }
    Some((mods | MOD_NOREPEAT_BITS, vk?))
}

#[cfg(windows)]
fn hotkey_thread(state: Arc<AppState>, tx: mpsc::Sender<HotkeyAction>) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
    use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE, WM_HOTKEY};

    // Currently registered (mods, vk) per slot: [panel, cycle]. Failed
    // attempts are remembered so a taken combo warns once per desired
    // change instead of retrying (and logging) every poll cycle.
    let mut registered: [Option<(u32, u32)>; 2] = [None, None];
    let mut failed: [Option<(u32, u32)>; 2] = [None, None];
    // Settings version last diffed: unchanged settings skip the full
    // clone+parse diff below entirely (the common case, 4x/s forever).
    let mut diffed_version: Option<u64> = None;
    loop {
        std::thread::sleep(Duration::from_millis(250));
        // Drain pending WM_HOTKEY messages for this thread queue.
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE).as_bool() } {
            match msg.wParam.0 as i32 {
                PANEL_ID => {
                    let _ = tx.send(HotkeyAction::TogglePanel);
                }
                CYCLE_ID => {
                    let _ = tx.send(HotkeyAction::CycleProvider);
                }
                _ => {}
            }
        }
        // Diff desired registrations from current settings — only when
        // settings actually changed since the last diff.
        let version = settings_version(&state);
        if diffed_version == Some(version) {
            continue;
        }
        diffed_version = Some(version);
        let settings = current_settings(&state);
        let desired = [
            (
                settings.hotkey_panel_enabled,
                settings.hotkey_panel_combo.as_str(),
                PANEL_ID,
            ),
            (
                settings.hotkey_cycle_enabled,
                settings.hotkey_cycle_combo.as_str(),
                CYCLE_ID,
            ),
        ];
        for (slot, (enabled, combo, id)) in desired.iter().enumerate() {
            let want = if *enabled { parse_combo(combo) } else { None };
            if want.is_none() {
                // Disabled (or unparsable): forget any failed attempt so
                // re-enabling the same combo retries registration.
                failed[slot] = None;
            }
            if want.is_some() && (want == registered[slot] || want == failed[slot]) {
                continue;
            }
            if registered[slot].is_some() {
                let _ = unsafe { UnregisterHotKey(None, *id) };
                registered[slot] = None;
            }
            failed[slot] = None;
            if let Some((mods, vk)) = want {
                match unsafe {
                    RegisterHotKey(
                        None,
                        *id,
                        windows::Win32::UI::Input::KeyboardAndMouse::HOT_KEY_MODIFIERS(mods),
                        vk,
                    )
                } {
                    Ok(()) => registered[slot] = Some((mods, vk)),
                    Err(e) => {
                        failed[slot] = Some((mods, vk));
                        tracing::warn!(combo = %combo, error = %e, "global hotkey registration failed")
                    }
                }
            }
        }
    }
}

#[cfg(not(windows))]
fn hotkey_thread(_state: Arc<AppState>, _tx: mpsc::Sender<HotkeyAction>) {
    // Global hotkeys are a Windows shell feature; elsewhere the drain task
    // simply never receives actions.
    std::thread::park();
}

#[cfg(test)]
mod tests {
    use super::{parse_combo, vk_for_key};

    #[test]
    fn vk_mapping() {
        assert_eq!(vk_for_key("k"), Some(0x4B));
        assert_eq!(vk_for_key("5"), Some(0x35));
        assert_eq!(vk_for_key("f5"), Some(0x74));
        assert_eq!(vk_for_key("f12"), Some(0x7B));
        assert_eq!(vk_for_key("f13"), None);
        assert_eq!(vk_for_key("kk"), None);
        assert_eq!(vk_for_key(""), None);
    }

    #[test]
    fn parse_combo_validation() {
        assert_eq!(
            parse_combo("ctrl+shift+k"),
            Some((0x4000 | 0x0002 | 0x0004, 0x4B))
        );
        assert_eq!(parse_combo("alt+f5"), Some((0x4000 | 0x0001, 0x74)));
        assert_eq!(parse_combo("k"), None); // no modifier
        assert_eq!(parse_combo("ctrl+ctrl+k"), None); // duplicate modifier
        assert_eq!(parse_combo("ctrl+k+j"), None); // two keys
        assert_eq!(parse_combo("ctrl+banana"), None);
        assert_eq!(parse_combo(""), None);
        assert_eq!(parse_combo("ctrl+f13"), None);
    }
}
