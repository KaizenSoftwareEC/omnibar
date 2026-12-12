//! Shell coordination: shared `Shell` state, window operations
//! (panel/widget/settings create, toggle, activate), the single-instance
//! guard, and snapshot publishing to open surfaces + tray.

use crate::panel::{panel_entity, PanelView};
use crate::settings::{settings_entity, SettingsView};
use crate::tokio_runtime;
use crate::widget::{widget_entity, WidgetView};
use gpui::{
    point, px, size, AnyWindowHandle, App, AsyncApp, Bounds, SharedString, TitlebarOptions,
    WindowBackgroundAppearance, WindowBounds, WindowOptions,
};
use service::{compute_snapshots, current_settings, AppState};
use std::sync::{Arc, Mutex};

/// Shared shell state: the backend service plus live window handles.
/// Every surface (panel/widget/settings) is created through these ops so
/// tray, widget clicks and startup toggles agree on identity.
pub(crate) struct Shell {
    pub service: Arc<AppState>,
    pub(crate) panel: Mutex<Option<AnyWindowHandle>>,
    pub(crate) widget: Mutex<Option<AnyWindowHandle>>,
    pub(crate) settings: Mutex<Option<AnyWindowHandle>>,
    panel_opening: Mutex<bool>,
    widget_opening: Mutex<bool>,
    settings_opening: Mutex<bool>,
}

impl Shell {
    pub(crate) fn new(service: Arc<AppState>) -> Self {
        Self {
            service,
            panel: Mutex::new(None),
            widget: Mutex::new(None),
            settings: Mutex::new(None),
            panel_opening: Mutex::new(false),
            widget_opening: Mutex::new(false),
            settings_opening: Mutex::new(false),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum TrayAction {
    TogglePanel,
    ToggleWidget,
    OpenSettings,
    Refresh,
    ToggleAutostart,
    Quit,
}

pub(crate) fn dispatch_tray_action(
    cx: &mut App,
    shell: &Arc<Shell>,
    action: TrayAction,
    rect: Option<(i32, i32)>,
) {
    match action {
        TrayAction::TogglePanel => toggle_panel(cx, shell, rect),
        TrayAction::ToggleWidget => toggle_widget(cx, shell),
        TrayAction::OpenSettings => open_settings_window(cx, shell),
        TrayAction::Refresh => refresh_now(cx, shell),
        TrayAction::ToggleAutostart => {
            let _ = crate::autostart::set_enabled(!crate::autostart::is_enabled());
            crate::tray::refresh_tray();
        }
        TrayAction::Quit => cx.quit(),
    }
}

/// Corner for a spawn. On Windows: monitor of the tray icon rect (else
/// primary), work-area insets decide the taskbar side, and the window
/// lands flush at the tray end.
#[cfg(windows)]
fn spawn_position(rect: Option<(i32, i32)>, w: i32, h: i32) -> Option<(i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
    };
    unsafe {
        let origin = rect
            .map(|(x, y)| POINT { x, y })
            .unwrap_or(POINT { x: 0, y: 0 });
        let monitor = MonitorFromPoint(origin, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO::default();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let wa = info.rcWork;
        let mo = info.rcMonitor;
        let left = wa.left - mo.left;
        let top = wa.top - mo.top;
        let right = mo.right - wa.right;
        let bottom = mo.bottom - wa.bottom;
        Some(
            if left > 0 && left >= top && left >= right && left >= bottom {
                (wa.left, wa.bottom - h)
            } else if top > 0 && top >= right && top >= bottom {
                (wa.right - w, wa.top)
            } else {
                (wa.right - w, wa.bottom - h)
            },
        )
    }
}

#[cfg(not(windows))]
fn spawn_position(_rect: Option<(i32, i32)>, _w: i32, _h: i32) -> Option<(i32, i32)> {
    None
}

/// Second launch exits (the tray instance owns the UI). Windows: named
/// mutex kept alive for the process; elsewhere an flock-like lock file.
pub(crate) fn claim_single_instance() {
    #[cfg(windows)]
    {
        use windows::core::{HSTRING, PCWSTR};
        use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
        use windows::Win32::System::Threading::CreateMutexW;
        static MUTEX_RAW: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        let name = HSTRING::from("Local\\OmniBarSingleInstance");
        match unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) } {
            Ok(handle) => {
                if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                    std::process::exit(0);
                }
                let _ = MUTEX_RAW.set(handle.0 as usize);
            }
            Err(_) => {}
        }
    }
    #[cfg(not(windows))]
    {
        static LOCK: std::sync::OnceLock<std::fs::File> = std::sync::OnceLock::new();
        if let Some(dir) = config_dir() {
            let _ = std::fs::create_dir_all(&dir);
            if let Ok(file) = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .open(dir.join(".instance.lock"))
            {
                if file.try_lock().is_err() {
                    std::process::exit(0);
                }
                let _ = LOCK.set(file);
            }
        }
    }
}

fn frameless(title: &'static str) -> TitlebarOptions {
    TitlebarOptions {
        title: Some(SharedString::from(title)),
        appears_transparent: true,
        traffic_light_position: None,
    }
}

pub(crate) fn open_panel_at(cx: &mut App, shell: &Arc<Shell>, rect: Option<(i32, i32)>) {
    if shell.panel.lock().map(|g| g.is_some()).unwrap_or(false)
        || shell.panel_opening.lock().map(|g| *g).unwrap_or(false)
    {
        return;
    }
    if let Ok(mut opening) = shell.panel_opening.lock() {
        *opening = true;
    }
    let bounds = match spawn_position(rect, 320, 520) {
        Some((x, y)) => WindowBounds::Windowed(Bounds {
            origin: point(px(x as f32), px(y as f32)),
            size: size(px(320.0), px(520.0)),
        }),
        None => WindowBounds::Windowed(Bounds::centered(None, size(px(320.0), px(520.0)), cx)),
    };
    let shell_c = shell.clone();
    cx.spawn(async move |cx| {
        let builder_shell = shell_c.clone();
        let opened = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(bounds),
                    titlebar: Some(frameless("OmniBar")),
                    window_background: WindowBackgroundAppearance::Transparent,
                    is_resizable: false,
                    is_movable: false,
                    ..Default::default()
                },
                move |_, cx| panel_entity(cx, &builder_shell),
            )
            .await;
        match opened {
            Ok(handle) => {
                if let Ok(mut slot) = shell_c.panel.lock() {
                    *slot = Some(AnyWindowHandle::from(handle));
                }
            }
            Err(error) => eprintln!("OmniBar: panel window failed to open: {error:?}"),
        }
        if let Ok(mut opening) = shell_c.panel_opening.lock() {
            *opening = false;
        }
    })
    .detach();
}

pub(crate) fn toggle_panel(cx: &mut App, shell: &Arc<Shell>, rect: Option<(i32, i32)>) {
    let existing = shell.panel.lock().ok().and_then(|mut g| g.take());
    match existing {
        Some(any) => {
            if let Some(handle) = any.downcast::<PanelView>() {
                let _ = handle.update(cx, |_view, window, _cx| window.remove_window());
            }
            crate::tray::refresh_tray();
        }
        None => open_panel_at(cx, shell, rect),
    }
}

pub(crate) fn open_widget(cx: &mut App, shell: &Arc<Shell>) {
    if shell.widget.lock().map(|g| g.is_some()).unwrap_or(false)
        || shell.widget_opening.lock().map(|g| *g).unwrap_or(false)
    {
        return;
    }
    if let Ok(mut opening) = shell.widget_opening.lock() {
        *opening = true;
    }
    let bounds = match spawn_position(None, 288, 72) {
        Some((x, y)) => WindowBounds::Windowed(Bounds {
            origin: point(px(x as f32), px(y as f32)),
            size: size(px(288.0), px(72.0)),
        }),
        None => WindowBounds::Windowed(Bounds::centered(None, size(px(288.0), px(72.0)), cx)),
    };
    let shell_c = shell.clone();
    cx.spawn(async move |cx| {
        let builder_shell = shell_c.clone();
        let opened = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(bounds),
                    titlebar: Some(frameless("OmniBar")),
                    window_background: WindowBackgroundAppearance::Transparent,
                    is_resizable: false,
                    is_movable: true,
                    ..Default::default()
                },
                move |_, cx| widget_entity(cx, &builder_shell),
            )
            .await;
        match opened {
            Ok(handle) => {
                if let Ok(mut slot) = shell_c.widget.lock() {
                    *slot = Some(AnyWindowHandle::from(handle));
                }
            }
            Err(error) => eprintln!("OmniBar: widget window failed to open: {error:?}"),
        }
        if let Ok(mut opening) = shell_c.widget_opening.lock() {
            *opening = false;
        }
        crate::tray::refresh_tray();
    })
    .detach();
}

pub(crate) fn toggle_widget(cx: &mut App, shell: &Arc<Shell>) {
    let existing = shell.widget.lock().ok().and_then(|mut g| g.take());
    match existing {
        Some(any) => {
            if let Some(handle) = any.downcast::<WidgetView>() {
                let _ = handle.update(cx, |_view, window, _cx| window.remove_window());
            }
            crate::tray::refresh_tray();
        }
        None => open_widget(cx, shell),
    }
}

pub(crate) fn open_settings_window(cx: &mut App, shell: &Arc<Shell>) {
    if let Some(any) = shell.settings.lock().ok().and_then(|g| *g) {
        if let Some(handle) = any.downcast::<SettingsView>() {
            if handle
                .update(cx, |_view, window, _cx| window.activate_window())
                .is_ok()
            {
                return;
            }
        }
        // Stale handle (closed natively): clear and fall through to create.
        if let Ok(mut slot) = shell.settings.lock() {
            *slot = None;
        }
    }
    if shell.settings_opening.lock().map(|g| *g).unwrap_or(false) {
        return;
    }
    if let Ok(mut opening) = shell.settings_opening.lock() {
        *opening = true;
    }
    let bounds = Bounds::centered(None, size(px(1280.0), px(860.0)), cx);
    let shell_c = shell.clone();
    cx.spawn(async move |cx| {
        let builder_shell = shell_c.clone();
        let opened = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(frameless("OmniBar")),
                    window_background: WindowBackgroundAppearance::Transparent,
                    is_resizable: true,
                    ..Default::default()
                },
                move |_, cx| settings_entity(cx, &builder_shell),
            )
            .await;
        match opened {
            Ok(handle) => {
                if let Ok(mut slot) = shell_c.settings.lock() {
                    *slot = Some(AnyWindowHandle::from(handle));
                }
            }
            Err(error) => eprintln!("OmniBar: settings window failed to open: {error:?}"),
        }
        if let Ok(mut opening) = shell_c.settings_opening.lock() {
            *opening = false;
        }
    })
    .detach();
}

/// Fetch fresh snapshots and push them to every open surface + tray.
pub(crate) async fn fetch_and_publish(cx: &mut AsyncApp, shell: &Arc<Shell>) {
    let state = shell.service.clone();
    let snaps = cx
        .background_executor()
        .spawn(async move { tokio_runtime().block_on(compute_snapshots(&state)) })
        .await;
    let lang = current_settings(&shell.service).language;
    if let Some(any) = shell.panel.lock().ok().and_then(|g| *g) {
        if let Some(handle) = any.downcast::<PanelView>() {
            let s = snaps.clone();
            let l = lang.clone();
            if handle
                .update(cx, |view, _w, cx| {
                    view.snapshots = s;
                    view.lang = l;
                    cx.notify();
                })
                .is_err()
            {
                if let Ok(mut slot) = shell.panel.lock() {
                    *slot = None;
                }
            }
        }
    }
    if let Some(any) = shell.widget.lock().ok().and_then(|g| *g) {
        if let Some(handle) = any.downcast::<WidgetView>() {
            let s = snaps.clone();
            let l = lang.clone();
            if handle
                .update(cx, |view, _w, cx| {
                    view.snapshots = s;
                    view.lang = l;
                    cx.notify();
                })
                .is_err()
            {
                if let Ok(mut slot) = shell.widget.lock() {
                    *slot = None;
                }
            }
        }
    }
    crate::tray::refresh_tray();
}

pub(crate) fn refresh_now(cx: &mut App, shell: &Arc<Shell>) {
    let shell_c = shell.clone();
    cx.spawn(async move |cx| fetch_and_publish(cx, &shell_c).await)
        .detach();
}
