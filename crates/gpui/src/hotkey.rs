//! Global hotkey thread (ROADMAP §3): a dedicated poll thread owns the
//! Win32 `RegisterHotKey` registrations (thread-queue messages), mirroring
//! the tray poll thread. It re-reads settings every 250 ms and diffs the
//! desired registrations, so combo/enable changes apply live without a
//! restart; a combo already taken by another app is logged once per change
//! and simply stays unregistered. Actions drain onto the GPUI main loop
//! through an mpsc channel, like tray events.

use crate::shell::{dispatch_tray_action, Shell, TrayAction};
use service::{current_settings, AppState};
use std::sync::{mpsc, Arc};
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
pub(crate) enum HotkeyAction {
    TogglePanel,
    CycleProvider,
}

const PANEL_ID: i32 = 0xC001;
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

/// Map a canonical combo key part ("k", "5", "f5") to a Windows VK code.
#[cfg(windows)]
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

/// Parse a canonical combo ("ctrl+shift+k") into (HOT_KEY_MODIFIERS, vk).
#[cfg(windows)]
fn parse_combo(
    combo: &str,
) -> Option<(
    windows::Win32::UI::Input::KeyboardAndMouse::HOT_KEY_MODIFIERS,
    u32,
)> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
    };
    let mut mods = HOT_KEY_MODIFIERS(0);
    let mut vk: Option<u32> = None;
    for part in combo.split('+') {
        match part {
            "ctrl" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            _ => vk = vk_for_key(part),
        }
    }
    // MOD_NOREPEAT: holding the combo down fires once, not per repeat.
    Some((mods | MOD_NOREPEAT, vk?))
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
        // Diff desired registrations from current settings.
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
            let want = if *enabled {
                parse_combo(combo).map(|(m, vk)| (m.0, vk))
            } else {
                None
            };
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
