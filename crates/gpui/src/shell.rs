//! Shell coordination: shared `Shell` state, window operations
//! (panel/widget/settings create, toggle, activate), the single-instance
//! guard, and snapshot publishing to open surfaces + tray.

use crate::panel::{panel_entity, PanelView};
use crate::settings::{settings_entity, SettingsView};
use crate::tokio_runtime;
use crate::widget::{widget_entity, WidgetView};
use core::alerts::{evaluate_credential, AlertState};
use core::SecretStore as _;
use gpui::{
    point, px, size, AnyWindowHandle, App, AppContext, AsyncApp, Bounds, SharedString,
    TitlebarOptions, WindowBackgroundAppearance, WindowBounds, WindowOptions,
};
use service::{
    compute_snapshots, credential_expiries, current_settings, AppSettings, AppState, SettingsPatch,
    StoredUpdate, UpdateInfo,
};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Shared shell state: the backend service plus live window handles.
/// Every surface (panel/widget/settings) is created through these ops so
/// tray, widget clicks and startup toggles agree on identity.
pub(crate) struct Shell {
    pub service: Arc<AppState>,
    /// Last published snapshots: surfaces opened later seed themselves
    /// from this instead of staring empty until a fresh network fetch.
    pub(crate) last_snapshots: Mutex<Vec<core::ProviderSnapshot>>,
    /// Edge-triggered alert transition memory across refreshes (ROADMAP §1).
    pub(crate) alerts: Mutex<AlertState>,
    /// Latest known newer app version from the update checker; None when
    /// up to date (or never checked). Read by Settings + banner surfaces.
    pub(crate) app_update: Mutex<Option<UpdateInfo>>,
    /// Published version found by the most recent successful check (for
    /// the Settings "Latest version" row, even when up to date).
    /// Notification dedupe itself is persisted in settings.
    pub(crate) update_latest_known_version: Mutex<Option<String>>,
    pub(crate) update_checking: Mutex<bool>,
    /// True when the most recent check attempt failed (offline etc.), so
    /// surfaces can say "couldn't check" instead of "up to date".
    pub(crate) update_check_failed: Mutex<bool>,
    pub(crate) update_downloading: Mutex<bool>,
    /// Last user activity (surface open / tray action) for adaptive refresh.
    pub(crate) last_activity: Mutex<Option<Instant>>,
    pub(crate) overlay: Mutex<Option<AnyWindowHandle>>,
    /// Bumped on every overlay show so stale auto-dismiss timers no-op.
    pub(crate) overlay_gen: Mutex<u64>,
    pub(crate) panel: Mutex<Option<AnyWindowHandle>>,
    pub(crate) widget: Mutex<Option<AnyWindowHandle>>,
    pub(crate) settings: Mutex<Option<AnyWindowHandle>>,
    // Widget exact-fit sizing is owned by the auto-fit watcher in
    // widget_entity (measures rendered content, resizes live).
    /// Last desired CLIENT size applied by the auto-fit watcher
    /// (shared across recreations). Seeding the watcher from this
    /// breaks the loop when the OS clamps the window to a minimum
    /// size above the desired one (inner stays 120px while desired
    /// is 75px for the empty/title state): after one correction the
    /// new watcher sees "already applied" and settles.
    pub(crate) widget_applied_size: Mutex<Option<(f32, f32)>>,
    /// True while a panel pager/grab drag is in flight. The widget
    /// auto-fit watcher defers recreations during panel drags:
    /// closing/reopening windows mid-move collides with GPUI's move
    /// handling (RefCell borrow errors in omnibar.log, and a
    /// fail-fast crash on 2026-12-13 during panel drag testing).
    pub(crate) panel_dragging: Mutex<bool>,
    panel_opening: Mutex<bool>,
    widget_opening: Mutex<bool>,
    settings_opening: Mutex<bool>,
}

impl Shell {
    pub(crate) fn new(service: Arc<AppState>) -> Self {
        // Seed a persisted pending update so the banner/download action
        // survives a restart inside the 24 h check throttle.
        let pending = pending_update_info(&current_settings(&service), env!("CARGO_PKG_VERSION"));
        let pending_version = pending.as_ref().map(|i| i.version.clone());
        Self {
            service,
            last_snapshots: Mutex::new(Vec::new()),
            alerts: Mutex::new(AlertState::default()),
            app_update: Mutex::new(pending),
            update_latest_known_version: Mutex::new(pending_version),
            update_checking: Mutex::new(false),
            update_check_failed: Mutex::new(false),
            update_downloading: Mutex::new(false),
            last_activity: Mutex::new(None),
            overlay: Mutex::new(None),
            overlay_gen: Mutex::new(0),
            panel: Mutex::new(None),
            widget: Mutex::new(None),
            settings: Mutex::new(None),
            // (see auto-fit watcher note on the Shell struct)
            widget_applied_size: Mutex::new(None),
            panel_dragging: Mutex::new(false),
            panel_opening: Mutex::new(false),
            widget_opening: Mutex::new(false),
            settings_opening: Mutex::new(false),
        }
    }
}

/// Window within which user activity counts as "recent" for adaptive
/// refresh (ROADMAP §5): surface opens and tray actions stamp it.
const RECENT_ACTIVITY_WINDOW: Duration = Duration::from_secs(10 * 60);

pub(crate) fn stamp_activity(shell: &Arc<Shell>) {
    if let Ok(mut slot) = shell.last_activity.lock() {
        *slot = Some(Instant::now());
    }
}

pub(crate) fn activity_recent(shell: &Arc<Shell>) -> bool {
    let last = shell.last_activity.lock().ok().and_then(|g| *g);
    activity_recent_at(last, Instant::now())
}

/// Pure recency check (testable without the shell): activity counts as
/// recent only strictly inside the window.
fn activity_recent_at(last: Option<Instant>, now: Instant) -> bool {
    last.is_some_and(|t| now.saturating_duration_since(t) < RECENT_ACTIVITY_WINDOW)
}

#[derive(Clone, Copy, Debug)]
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
    tracing::debug!(action = ?action, ?rect, "tray action");
    stamp_activity(shell);
    match action {
        TrayAction::TogglePanel => toggle_panel(cx, shell, rect),
        TrayAction::ToggleWidget => toggle_widget(cx, shell),
        TrayAction::OpenSettings => open_settings_window(cx, shell),
        TrayAction::Refresh => refresh_now(cx, shell),
        TrayAction::ToggleAutostart => {
            if let Err(err) = crate::autostart::set_enabled(!crate::autostart::is_enabled()) {
                tracing::warn!(%err, "failed to toggle start-with-Windows");
            }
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
        if let Some(dir) = crate::config_dir() {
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

/// Native HWND of a GPUI window (Windows only).
#[cfg(windows)]
fn hwnd_of(window: &gpui::Window) -> Option<windows::Win32::Foundation::HWND> {
    use raw_window_handle::HasWindowHandle;
    use windows::Win32::Foundation::HWND;
    // UFCS: `Window::window_handle` (inherent) returns GPUI's own handle
    // type and shadows the raw-window-handle trait method.
    if let Ok(handle) = <gpui::Window as HasWindowHandle>::window_handle(window) {
        if let raw_window_handle::RawWindowHandle::Win32(handle) = handle.as_raw() {
            return Some(HWND(handle.hwnd.get() as *mut std::ffi::c_void));
        }
    }
    None
}

/// Clear the native Windows border DWM draws around overlapped windows.
/// GPUI only does this for popup windows; our `Normal` windows keep the
/// grey system border. The views draw their own themed 1px contour, so
/// the native one must go (mirrors GPUI's popup fix).
#[cfg(windows)]
fn hide_native_border(window: &gpui::Window) {
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE,
    };
    if let Some(hwnd) = hwnd_of(window) {
        let color = DWMWA_COLOR_NONE;
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                &color as *const _ as *const _,
                std::mem::size_of_val(&color) as u32,
            );
        }
    }
}

#[cfg(not(windows))]
fn hide_native_border(_window: &gpui::Window) {}

/// Keep panel/widget out of the Windows taskbar and Alt-Tab: they are tray
/// surfaces, only Settings earns a taskbar button while open.
#[cfg(windows)]
fn exclude_from_taskbar(window: &gpui::Window) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    };
    if let Some(hwnd) = hwnd_of(window) {
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let ex = (ex | WS_EX_TOOLWINDOW.0 as isize) & !(WS_EX_APPWINDOW.0 as isize);
            let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

#[cfg(not(windows))]
fn exclude_from_taskbar(_window: &gpui::Window) {}

/// "Desktop only" layer: park the widget at the bottom of the z-order
/// without activation, so normal windows cover it and it only shows
/// where the desktop is uncovered. NOACTIVATE windows still receive
/// mouse input, so click-to-open-panel keeps working.
#[cfg(windows)]
fn send_to_desktop_back(window: &gpui::Window, shell: &Shell) {
    if current_settings(&shell.service).widget_layer() != service::WidgetLayer::DesktopOnly {
        return;
    }
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, HWND_BOTTOM,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, WS_EX_NOACTIVATE,
    };
    if let Some(hwnd) = hwnd_of(window) {
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let ex = ex | WS_EX_NOACTIVATE.0 as isize;
            let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_BOTTOM),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

#[cfg(not(windows))]
fn send_to_desktop_back(_window: &gpui::Window, _shell: &Shell) {}

/// "Always on top" layer is a ghost layer: clicks pass straight
/// through the widget (WS_EX_TRANSPARENT) so whatever is behind it
/// stays clickable. The widget also cannot be dragged or clicked to
/// open the panel in this layer (by design); switch layer to move it.
#[cfg(windows)]
fn make_click_through(window: &gpui::Window) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, WS_EX_LAYERED, WS_EX_TRANSPARENT,
    };
    if let Some(hwnd) = hwnd_of(window) {
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let ex = ex | WS_EX_LAYERED.0 as isize | WS_EX_TRANSPARENT.0 as isize;
            let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

#[cfg(not(windows))]
fn make_click_through(_window: &gpui::Window) {}

/// Snap a freshly placed window flush against the nearest work-area edge
/// (taskbar side). GPUI's placement math goes through its internal frame
/// offsets, which can leave a visible gap (or overlap) at the taskbar;
/// aligning the physical window rect removes the discrepancy at any DPI.
#[cfg(windows)]
fn snap_to_workarea(window: &gpui::Window) {
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    };
    let Some(hwnd) = hwnd_of(window) else {
        return;
    };
    unsafe {
        let mut rect = windows::Win32::Foundation::RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO::default();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return;
        }
        let wa = info.rcWork;
        let mut dx = 0;
        let mut dy = 0;
        let gap_r = wa.right - rect.right;
        if (-50..=50).contains(&gap_r) {
            dx = gap_r;
        }
        let gap_b = wa.bottom - rect.bottom;
        if (-50..=50).contains(&gap_b) {
            dy = gap_b;
        }
        let gap_l = rect.left - wa.left;
        if dx == 0 && (-50..=50).contains(&gap_l) {
            dx = -gap_l;
        }
        let gap_t = rect.top - wa.top;
        if dy == 0 && (-50..=50).contains(&gap_t) {
            dy = -gap_t;
        }
        tracing::debug!(?rect, ?wa, dx, dy, "snap_to_workarea");
        if dx != 0 || dy != 0 {
            let _ = SetWindowPos(
                hwnd,
                None,
                rect.left + dx,
                rect.top + dy,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

#[cfg(not(windows))]
fn snap_to_workarea(_window: &gpui::Window) {}

/// Corner radius shared by every surface (widget, panel, settings,
/// overlay): the Windows 11 DWM window corner radius, 8px at 100%
/// DPI (logical px here; the Win32 region scales it by DPI).
pub(crate) const WINDOW_RADIUS_PX: f32 = 8.0;

/// Clip a fixed-size window to a rounded rect region (the same
/// radius the roots paint). GPUI's D3D11 clear color is opaque in the
/// corners outside the painted radius, so instead of relying on window
/// transparency the HWND itself is shaped — corners outside the region
/// simply don't exist and the desktop shows through. Like native
/// Windows windows, maximized windows get square corners: the region
/// is cleared while maximized (the painted root radius likewise goes
/// to 0 in SettingsView::render).
#[cfg(windows)]
pub(crate) fn apply_rounded_region(window: &gpui::Window) {
    use windows::Win32::Graphics::Gdi::{ClientToScreen, CreateRoundRectRgn, SetWindowRgn};
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowRect};
    let Some(hwnd) = hwnd_of(window) else {
        return;
    };
    if window.is_maximized() {
        unsafe {
            let _ = SetWindowRgn(hwnd, None, true.into());
        }
        return;
    }
    unsafe {
        let mut rect = windows::Win32::Foundation::RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return;
        }
        let mut client = windows::Win32::Foundation::RECT::default();
        if GetClientRect(hwnd, &mut client).is_err() {
            return;
        }
        let mut origin = windows::Win32::Foundation::POINT::default();
        if !ClientToScreen(hwnd, &mut origin).as_bool() {
            return;
        }
        let off_x = origin.x - rect.left;
        let off_y = origin.y - rect.top;
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        let ellipse = (2.0 * WINDOW_RADIUS_PX * scale).round() as i32;
        let rgn = CreateRoundRectRgn(
            off_x,
            off_y,
            off_x + (client.right - client.left) + 1,
            off_y + (client.bottom - client.top) + 1,
            ellipse,
            ellipse,
        );
        if SetWindowRgn(hwnd, Some(rgn), true.into()) == 0 {
            tracing::warn!("apply_rounded_region: SetWindowRgn failed");
            let _ = windows::Win32::Graphics::Gdi::DeleteObject(rgn.into());
        }
    }
}

#[cfg(not(windows))]
pub(crate) fn apply_rounded_region(_window: &gpui::Window) {}

/// Maximize/restore toggle. GPUI's Windows `zoom_window` always maximizes
/// and never restores, so un-maximize goes through Win32 directly.
pub(crate) fn toggle_zoom(window: &mut gpui::Window) {
    #[cfg(windows)]
    if let Some(hwnd) = hwnd_of(window) {
        use windows::Win32::UI::WindowsAndMessaging::{IsZoomed, ShowWindowAsync, SW_RESTORE};
        if unsafe { IsZoomed(hwnd) }.as_bool() {
            tracing::debug!("toggle_zoom: restoring");
            unsafe {
                let _ = ShowWindowAsync(hwnd, SW_RESTORE);
            }
            return;
        }
    }
    tracing::debug!("toggle_zoom: maximizing");
    window.zoom_window();
}

/// Log the first presented frame (diagnostic probe for the open flash:
/// the gap between "window shown" and this line is any remaining blink).
fn log_first_frame(window: &mut gpui::Window, surface: &'static str) {
    window.on_next_frame(move |_window, _cx| {
        tracing::debug!(surface, "first frame presented");
    });
}

pub(crate) fn open_panel_at(cx: &mut App, shell: &Arc<Shell>, rect: Option<(i32, i32)>) {
    tracing::debug!(?rect, "open_panel_at");
    stamp_activity(shell);
    if shell.panel.lock().map(|g| g.is_some()).unwrap_or(false)
        || shell.panel_opening.lock().map(|g| *g).unwrap_or(false)
    {
        tracing::debug!("open_panel_at ignored: already open or opening");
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
                    // Topmost like a tray flyout: must stay above
                    // fullscreen/borderless apps while open.
                    kind: gpui::WindowKind::PopUp,
                    is_resizable: false,
                    is_movable: false,
                    ..Default::default()
                },
                move |window, cx| {
                    let started = std::time::Instant::now();
                    tracing::debug!(surface = "panel", "builder enter");
                    exclude_from_taskbar(window);
                    snap_to_workarea(window);
                    apply_rounded_region(window);
                    // Last: setting the region/frame may make DWM redraw
                    // its border, so the border-color clear must win last.
                    hide_native_border(window);
                    log_first_frame(window, "panel");
                    let view = panel_entity(window, cx, &builder_shell);
                    let root = cx.new(|cx| gpui_component::Root::new(view, window, cx));
                    tracing::debug!(
                        surface = "panel",
                        ms = started.elapsed().as_millis() as u64,
                        "builder exit"
                    );
                    root
                },
            )
            .await;
        match opened {
            Ok(handle) => {
                if let Ok(mut slot) = shell_c.panel.lock() {
                    *slot = Some(AnyWindowHandle::from(handle));
                }
                // Refresh-on-open (ROADMAP §5): fresh data instead of the
                // seeded cache whenever the panel appears.
                if current_settings(&shell_c.service).refresh_on_panel_open {
                    fetch_and_publish(cx, &shell_c).await;
                }
            }
            Err(error) => tracing::error!(?error, "panel window failed to open"),
        }
        if let Ok(mut opening) = shell_c.panel_opening.lock() {
            *opening = false;
        }
    })
    .detach();
}

/// Every surface window's root entity is the kit `Root` wrapper; the
/// concrete view (panel/widget/settings) lives inside it.
fn root_handle(any: AnyWindowHandle) -> Option<gpui::WindowHandle<gpui_component::Root>> {
    any.downcast()
}

/// Update the concrete view inside a surface's kit Root wrapper.
/// Returns false when the window is gone (stale handle).
fn with_inner<V, C, F>(any: AnyWindowHandle, cx: &mut C, f: F) -> bool
where
    V: 'static + gpui::Render,
    C: AppContext,
    F: FnOnce(&mut V, &mut gpui::Context<V>),
{
    if let Some(handle) = root_handle(any) {
        return handle
            .update(cx, |root, _w, cx| {
                if let Ok(view) = root.view().clone().downcast::<V>() {
                    view.update(cx, |view, cx| f(view, cx));
                }
            })
            .is_ok();
    }
    false
}

pub(crate) fn toggle_panel(cx: &mut App, shell: &Arc<Shell>, rect: Option<(i32, i32)>) {
    tracing::debug!("toggle_panel");
    let existing = shell.panel.lock().ok().and_then(|mut g| g.take());
    tracing::debug!(had_handle = existing.is_some(), "toggle_panel slot");
    match existing {
        Some(any) => {
            if let Some(handle) = root_handle(any) {
                // Deferred: toggle_panel is often called from inside the
                // panel's own update (its close button, auto-dismiss tick);
                // GPUI cannot update a window nested inside its own update
                // ("window not found"), so removal runs after this update.
                cx.defer(move |cx| {
                    let result = handle.update(cx, |_root, window, _cx| window.remove_window());
                    tracing::debug!(?result, "toggle_panel: deferred remove_window result");
                });
            } else {
                tracing::warn!("toggle_panel: stored handle did not downcast to Root");
            }
            crate::tray::refresh_tray();
        }
        None => open_panel_at(cx, shell, rect),
    }
}

/// Cycle-provider global hotkey (ROADMAP §3): open the panel if closed,
/// otherwise advance the visible provider detail page (wrapping to the
/// overview after the last provider).
pub(crate) fn cycle_panel_provider(cx: &mut App, shell: &Arc<Shell>) {
    stamp_activity(shell);
    let open = shell.panel.lock().map(|g| g.is_some()).unwrap_or(false);
    if !open {
        open_panel_at(cx, shell, None);
        return;
    }
    let existing = shell.panel.lock().ok().and_then(|g| *g);
    let advanced = match existing {
        Some(any) => with_inner::<PanelView, _, _>(any, cx, |view, cx| view.cycle_next(cx)),
        None => false,
    };
    if !advanced {
        // Stale handle: toggle closes (taking the slot), toggle again reopens.
        toggle_panel(cx, shell, None);
        toggle_panel(cx, shell, None);
    }
}

pub(crate) fn open_widget(cx: &mut App, shell: &Arc<Shell>) {
    open_widget_at(cx, shell, None, None, None);
}

/// Open the widget, optionally pinning the spawn origin. The spawn
/// size is only an initial estimate (used for corner placement
/// before the first frame); the auto-fit watcher in `widget_entity`
/// measures the rendered content and resizes the window to fit.
fn open_widget_at(
    cx: &mut App,
    shell: &Arc<Shell>,
    position: Option<(i32, i32)>,
    physical_origin: Option<(i32, i32)>,
    size_override: Option<(f32, f32)>,
) {
    stamp_activity(shell);
    if !current_settings(&shell.service).widget_enabled {
        return;
    }
    if shell.widget.lock().map(|g| g.is_some()).unwrap_or(false)
        || shell.widget_opening.lock().map(|g| *g).unwrap_or(false)
    {
        return;
    }
    if let Ok(mut opening) = shell.widget_opening.lock() {
        *opening = true;
    }
    // Exact-fit size: width from the displayed segment count, height
    // from the tallest window stack — no empty space around the bars.
    let last_snaps = shell
        .last_snapshots
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    let configured_now = widget_visible(&last_snaps, &current_settings(&shell.service));
    let (width, height) =
        crate::widget::widget_size(&configured_now, &current_settings(&shell.service));
    let (width, height) = size_override.unwrap_or((width, height));
    // (Auto-fit owns the exact size after spawn; no slots to sync.)
    let bounds = match position.or_else(|| current_settings(&shell.service).widget_position) {
        Some((x, y)) => WindowBounds::Windowed(Bounds {
            origin: point(px(x as f32), px(y as f32)),
            size: size(px(width), px(height)),
        }),
        None => match spawn_position(None, width.round() as i32, height.round() as i32) {
            Some((x, y)) => WindowBounds::Windowed(Bounds {
                origin: point(px(x as f32), px(y as f32)),
                size: size(px(width), px(height)),
            }),
            None => WindowBounds::Windowed(Bounds::centered(None, size(px(width), px(height)), cx)),
        },
    };
    // Respawning at a captured live origin must not re-snap: the
    // window is already where the user put it (snap only applies to
    // fresh spawns at the persisted/default position).
    let snap_on_spawn = position.is_none();
    let shell_c = shell.clone();
    cx.spawn(async move |cx| {
        let builder_shell = shell_c.clone();
        let opened = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(bounds),
                    titlebar: Some(frameless("OmniBar")),
                    window_background: WindowBackgroundAppearance::Transparent,
                    kind: match current_settings(&builder_shell.service).widget_layer() {
                        service::WidgetLayer::AlwaysOnTop => gpui::WindowKind::PopUp,
                        _ => gpui::WindowKind::Normal,
                    },
                    is_resizable: false,
                    // Always movable at creation: the position lock is
                    // enforced live (no drag area + watcher does not
                    // persist while locked), so locking/unlocking never
                    // recreates — and thereby never moves — the window.
                    is_movable: true,
                    ..Default::default()
                },
                move |window, cx| {
                    let started = std::time::Instant::now();
                    tracing::debug!(surface = "widget", "builder enter");
                    exclude_from_taskbar(window);
                    if snap_on_spawn {
                        snap_to_workarea(window);
                    }
                    if let Some(physical) = physical_origin {
                        align_physical_origin(window, physical);
                    }
                    apply_rounded_region(window);
                    hide_native_border(window);
                    send_to_desktop_back(window, &builder_shell);
                    if current_settings(&builder_shell.service).widget_layer()
                        == service::WidgetLayer::AlwaysOnTop
                    {
                        make_click_through(window);
                    }
                    log_first_frame(window, "widget");
                    let view = widget_entity(window, cx, &builder_shell);
                    let root = cx.new(|cx| gpui_component::Root::new(view, window, cx));
                    tracing::debug!(
                        surface = "widget",
                        ms = started.elapsed().as_millis() as u64,
                        "builder exit"
                    );
                    root
                },
            )
            .await;
        match opened {
            Ok(handle) => {
                if let Ok(mut slot) = shell_c.widget.lock() {
                    *slot = Some(AnyWindowHandle::from(handle));
                }
            }
            Err(error) => tracing::error!(?error, "widget window failed to open"),
        }
        if let Ok(mut opening) = shell_c.widget_opening.lock() {
            *opening = false;
        }
        crate::tray::refresh_tray();
    })
    .detach();
}

/// Close the widget surface if open (shared by the tray toggle and
/// the Settings master switch / layer changes).
pub(crate) fn close_widget(cx: &mut App, shell: &Arc<Shell>) {
    let existing = shell.widget.lock().ok().and_then(|mut g| g.take());
    if let Some(any) = existing {
        if let Some(handle) = root_handle(any) {
            let _ = handle.update(cx, |_root, window, _cx| window.remove_window());
        }
        crate::tray::refresh_tray();
    }
}

/// Physical top-left of the widget HWND (screen pixels), if readable.
#[cfg(windows)]
fn physical_origin_of(window: &gpui::Window) -> Option<(i32, i32)> {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let hwnd = hwnd_of(window)?;
    let mut rect = windows::Win32::Foundation::RECT::default();
    unsafe {
        GetWindowRect(hwnd, &mut rect).ok()?;
    }
    Some((rect.left, rect.top))
}

/// Move the widget HWND to an exact physical origin (screen pixels).
/// Used after a captured respawn: GPUI spawn math (frame insets) can
/// land the window a few pixels off from where it was captured at,
/// so we put the physical rect back exactly (size untouched), then
/// clamp into the monitor work area so a grown window never spills
/// off-screen (only moves on overflow).
#[cfg(windows)]
fn align_physical_origin(window: &gpui::Window, origin: (i32, i32)) {
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE,
    };
    let Some(hwnd) = hwnd_of(window) else {
        return;
    };
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            origin.0,
            origin.1,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE,
        );
        let mut rect = windows::Win32::Foundation::RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_ok() {
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO::default();
            info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                let wa = &info.rcWork;
                let mut x = rect.left;
                let mut y = rect.top;
                if rect.right > wa.right {
                    x -= rect.right - wa.right;
                }
                if rect.bottom > wa.bottom {
                    y -= rect.bottom - wa.bottom;
                }
                if x < wa.left {
                    x = wa.left;
                }
                if y < wa.top {
                    y = wa.top;
                }
                if (x, y) != (rect.left, rect.top) {
                    let _ = SetWindowPos(hwnd, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
                }
            }
        }
    }
}

#[cfg(not(windows))]
fn align_physical_origin(_window: &gpui::Window, _origin: (i32, i32)) {}

/// Live placement of the widget window, if open: (logical GPUI
/// bounds origin for persistence/spawn, physical HWND origin for
/// exact respawn alignment).
fn current_widget_origin(
    cx: &mut App,
    shell: &Arc<Shell>,
) -> Option<((i32, i32), (i32, i32), (f32, f32))> {
    let any = shell.widget.lock().ok().and_then(|g| *g)?;
    let handle = root_handle(any)?;
    handle
        .update(cx, |_root, window, _cx| {
            let outer = window.bounds();
            let logical = (
                f32::from(outer.origin.x) as i32,
                f32::from(outer.origin.y) as i32,
            );
            #[cfg(windows)]
            let physical = physical_origin_of(window).unwrap_or(logical);
            #[cfg(not(windows))]
            let physical = logical;
            let inner = match window.inner_window_bounds() {
                WindowBounds::Windowed(bounds) => bounds.size,
                _ => outer.size,
            };
            let frame_delta = (
                f32::from(outer.size.width) - f32::from(inner.width),
                f32::from(outer.size.height) - f32::from(inner.height),
            );
            (logical, physical, frame_delta)
        })
        .ok()
}

/// Recreate the widget at its current on-screen top-left with an
/// exact measured size. Driven by the auto-fit watcher when the
/// measured content size changes: `window.resize()` does not resize
/// the painted surface on Windows (gpui-pre), so recreation at the
/// measured size is the reliable path — anchored physically so the
/// top-left never jumps. Does not reopen when disabled.
pub(crate) fn recreate_widget_sized(cx: &mut App, shell: &Arc<Shell>, desired_client: (f32, f32)) {
    if let Ok(mut slot) = shell.widget_applied_size.lock() {
        *slot = Some(desired_client);
    }
    let placement = current_widget_origin(cx, shell);
    if let Some((logical, _physical, _delta)) = placement {
        let _ = service::settings_update(
            &shell.service,
            service::SettingsPatch {
                widget_position: Some(Some(logical)),
                ..Default::default()
            },
        );
    }
    close_widget(cx, shell);
    if current_settings(&shell.service).widget_enabled {
        // Spawn bounds are CLIENT bounds in GPUI (the platform
        // expands by the frame inset itself via
        // calculate_window_rect), so spawn at the desired client
        // size directly. Adding the frame delta would overshoot by
        // it every cycle and recreate forever (see omnibar.log).
        let spawn_size = desired_client;
        open_widget_at(
            cx,
            shell,
            placement.map(|p| p.0),
            placement.map(|p| p.1),
            Some(spawn_size),
        );
    }
}

/// Recreate the widget at the estimated size for the current
/// settings/layout. Used when the layout changes in Settings: the
/// old window keeps rendering the old layout until it is replaced
/// (WidgetView.shown_layout), and the new window spawns at the
/// estimate for the new layout; the auto-fit watcher then corrects
/// any residual difference against the measured content.
pub(crate) fn recreate_widget_estimate(cx: &mut App, shell: &Arc<Shell>) {
    let settings = current_settings(&shell.service);
    let last_snaps = shell
        .last_snapshots
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    let configured_now = widget_visible(&last_snaps, &settings);
    let size = crate::widget::widget_size(&configured_now, &settings);
    recreate_widget_sized(cx, shell, size);
}

/// Apply the widget layer live on the existing window (no recreation):
/// Win32 z-order band + NOACTIVATE for desktop-only, topmost for
/// always-on-top, neither for normal.
pub(crate) fn apply_widget_layer(cx: &mut App, shell: &Arc<Shell>) {
    let layer = current_settings(&shell.service).widget_layer();
    let Some(any) = shell.widget.lock().ok().and_then(|g| *g) else {
        return;
    };
    let Some(handle) = root_handle(any) else {
        return;
    };
    let _ = handle.update(cx, |_root, window, _cx| {
        apply_widget_layer_window(window, layer);
    });
}

#[cfg(windows)]
fn apply_widget_layer_window(window: &gpui::Window, layer: service::WidgetLayer) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, HWND_BOTTOM,
        HWND_NOTOPMOST, HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT,
    };
    let Some(hwnd) = hwnd_of(window) else {
        return;
    };
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        // AlwaysOnTop is the ghost layer: WS_EX_TRANSPARENT lets
        // clicks fall through to whatever is behind the widget. The
        // other layers clear the ghost bits so it is interactive again.
        let ghost_bits = WS_EX_LAYERED.0 as isize | WS_EX_TRANSPARENT.0 as isize;
        let (next_ex, insert_after) = match layer {
            service::WidgetLayer::DesktopOnly => (
                (ex | WS_EX_NOACTIVATE.0 as isize) & !ghost_bits,
                Some(HWND_BOTTOM),
            ),
            service::WidgetLayer::AlwaysOnTop => (
                (ex & !(WS_EX_NOACTIVATE.0 as isize)) | ghost_bits,
                Some(HWND_TOPMOST),
            ),
            service::WidgetLayer::Normal => (
                ex & !(WS_EX_NOACTIVATE.0 as isize) & !ghost_bits,
                Some(HWND_NOTOPMOST),
            ),
        };
        let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_ex);
        let _ = SetWindowPos(
            hwnd,
            insert_after,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

#[cfg(not(windows))]
fn apply_widget_layer_window(_window: &gpui::Window, _layer: service::WidgetLayer) {}

pub(crate) fn toggle_widget(cx: &mut App, shell: &Arc<Shell>) {
    let is_open = shell.widget.lock().map(|g| g.is_some()).unwrap_or(false);
    if is_open {
        close_widget(cx, shell);
        return;
    }
    // An explicit tray action to show the widget also re-enables a
    // widget disabled in Settings, keeping the master switch in sync.
    if !current_settings(&shell.service).widget_enabled {
        let _ = service::settings_update(
            &shell.service,
            service::SettingsPatch {
                widget_enabled: Some(true),
                ..Default::default()
            },
        );
    }
    open_widget(cx, shell);
}

/// Panel gear button: open Settings, or close it when already open.
pub(crate) fn toggle_settings_window(cx: &mut App, shell: &Arc<Shell>) {
    tracing::debug!("toggle_settings_window");
    if let Some(any) = shell.settings.lock().ok().and_then(|g| *g) {
        if let Some(handle) = root_handle(any) {
            if handle
                .update(cx, |_root, window, _cx| window.remove_window())
                .is_ok()
            {
                tracing::debug!("toggle_settings_window: closing settings");
                if let Ok(mut slot) = shell.settings.lock() {
                    *slot = None;
                }
                return;
            }
        }
        if let Ok(mut slot) = shell.settings.lock() {
            *slot = None;
        }
    }
    open_settings_window(cx, shell);
}

/// Initial Settings window size (logical px): compact on spawn, still
/// resizable and scrollable. Reduced from 1280x860 at user request.
fn settings_initial_size() -> (f32, f32) {
    (960.0, 640.0)
}

pub(crate) fn open_settings_window(cx: &mut App, shell: &Arc<Shell>) {
    open_settings_window_inner(cx, shell, false);
}

/// Open Settings on the add-account form (panel pager "+" deep-link):
/// creates the window with the intent, or activates the existing one
/// and expands the picker in place.
pub(crate) fn open_settings_add_account(cx: &mut App, shell: &Arc<Shell>) {
    open_settings_window_inner(cx, shell, true);
}

fn open_settings_window_inner(cx: &mut App, shell: &Arc<Shell>, open_add_account: bool) {
    stamp_activity(shell);
    tracing::debug!("open_settings_window");
    if let Some(any) = shell.settings.lock().ok().and_then(|g| *g) {
        tracing::debug!("open_settings_window: activating existing window");
        if let Some(handle) = root_handle(any) {
            if handle
                .update(cx, |_root, window, _cx| window.activate_window())
                .is_ok()
            {
                if open_add_account {
                    with_inner::<SettingsView, _, _>(any, cx, |view, cx| {
                        view.open_add_account(cx);
                    });
                }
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
    let (settings_w, settings_h) = settings_initial_size();
    let bounds = Bounds::centered(None, size(px(settings_w), px(settings_h)), cx);
    let shell_c = shell.clone();
    cx.spawn(async move |cx| {
        let builder_shell = shell_c.clone();
        let add_account = open_add_account;
        let opened = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(frameless("OmniBar")),
                    window_background: WindowBackgroundAppearance::Transparent,
                    is_resizable: true,
                    ..Default::default()
                },
                move |window, cx| {
                    let started = std::time::Instant::now();
                    tracing::debug!(surface = "settings", "builder enter");
                    hide_native_border(window);
                    log_first_frame(window, "settings");
                    let view = settings_entity(window, cx, &builder_shell, add_account);
                    let root = cx.new(|cx| gpui_component::Root::new(view, window, cx));
                    tracing::debug!(
                        surface = "settings",
                        ms = started.elapsed().as_millis() as u64,
                        "builder exit"
                    );
                    root
                },
            )
            .await;
        match opened {
            Ok(handle) => {
                if let Ok(mut slot) = shell_c.settings.lock() {
                    *slot = Some(AnyWindowHandle::from(handle));
                }
            }
            Err(error) => tracing::error!(?error, "settings window failed to open"),
        }
        if let Ok(mut opening) = shell_c.settings_opening.lock() {
            *opening = false;
        }
    })
    .detach();
}

/// Repaint the panel and widget after a settings change (theme, language,
/// font). Surfaces render from shared settings but nothing else notifies
/// them: the widget has no tick/canvas, so without this it stays on the old
/// theme until hover or the next snapshot refresh. Settings repaints itself.
/// Reorder snapshots in place to the current registry (user) order.
/// Used so a settings reorder reflects in already-open surfaces
/// immediately, without waiting for the next network fetch.
pub(crate) fn order_snapshots_by_registry(shell: &Shell, snaps: &mut Vec<core::ProviderSnapshot>) {
    let settings = current_settings(&shell.service);
    let global = settings.resolved_accounts_global(&|p| {
        shell
            .service
            .store
            .get(p, "default")
            .ok()
            .flatten()
            .is_some_and(|v| !v.trim().is_empty())
    });
    let order: Vec<(core::ProviderId, String)> =
        global.into_iter().map(|(p, id, _)| (p, id)).collect();
    core::sort_snapshots_by_order(snaps, &order);
}

/// Configured snapshots visible in the floating widget (per-account
/// widget visibility switches applied), in display order.
fn widget_visible(
    snaps: &[core::ProviderSnapshot],
    settings: &service::AppSettings,
) -> Vec<core::ProviderSnapshot> {
    core::configured_panel_snapshots(snaps)
        .into_iter()
        .filter(|snap| !settings.is_widget_hidden(snap.provider, &snap.account_id))
        .collect()
}

pub(crate) fn repaint_surfaces<C: AppContext>(cx: &mut C, shell: &Shell) {
    let lang = current_settings(&shell.service).language;
    // Push the current snapshots (re-sorted to the latest registry
    // order) so reorder/theme/language changes reflect instantly;
    // skip when nothing has been fetched yet (views keep their own).
    let ordered_snaps = shell
        .last_snapshots
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    let ordered_snaps = if ordered_snaps.is_empty() {
        None
    } else {
        let mut sorted = ordered_snaps;
        order_snapshots_by_registry(shell, &mut sorted);
        if let Ok(mut slot) = shell.last_snapshots.lock() {
            *slot = sorted.clone();
        }
        Some(sorted)
    };
    if let Some(any) = shell.panel.lock().ok().and_then(|g| *g) {
        let lang = lang.clone();
        let snaps = ordered_snaps.clone();
        with_inner::<PanelView, _, _>(any, cx, |view, cx| {
            if let Some(snaps) = &snaps {
                view.snapshots = snaps.clone();
            }
            view.lang = lang;
            cx.notify();
        });
    }
    if let Some(any) = shell.widget.lock().ok().and_then(|g| *g) {
        with_inner::<WidgetView, _, _>(any, cx, |view, cx| {
            if let Some(snaps) = &ordered_snaps {
                view.snapshots = snaps.clone();
            }
            view.lang = lang;
            cx.notify();
        });
    }
}

/// Fetch fresh snapshots and push them to every open surface + tray.
pub(crate) async fn fetch_and_publish(cx: &mut AsyncApp, shell: &Arc<Shell>) {
    let started = std::time::Instant::now();
    tracing::debug!("fetch_and_publish: start");
    let state = shell.service.clone();
    let snaps = cx
        .background_executor()
        .spawn(async move { tokio_runtime().block_on(compute_snapshots(&state)) })
        .await;
    for snap in &snaps {
        tracing::debug!(
            provider = ?snap.provider,
            status = ?snap.status,
            windows = snap.windows.len(),
            stale = snap.stale,
            "snapshot ready"
        );
    }
    tracing::debug!(
        ms = started.elapsed().as_millis() as u64,
        "fetch_and_publish: done"
    );
    let lang = current_settings(&shell.service).language;
    if let Ok(mut slot) = shell.last_snapshots.lock() {
        *slot = snaps.clone();
    }
    // Exact-fit sizing is native now: the auto-fit watcher in
    // widget_entity measures the rendered content and resizes the
    // window live. The fetch only enforces the master switch.
    {
        let widget_open = shell.widget.lock().map(|g| g.is_some()).unwrap_or(false);
        if widget_open && !current_settings(&shell.service).widget_enabled {
            let shell_c = shell.clone();
            cx.update(|cx| close_widget(cx, &shell_c));
        }
    }
    // Alert transitions (threshold/exhausted/restored/reset-soon/credential)
    // evaluate against the freshly stored snapshots, before tray refresh
    // picks up the new critical state.
    evaluate_and_dispatch_alerts(cx, shell, &snaps);
    if let Some(any) = shell.panel.lock().ok().and_then(|g| *g) {
        let s = snaps.clone();
        let l = lang.clone();
        if !with_inner::<PanelView, _, _>(any, cx, |view, cx| {
            view.snapshots = s;
            view.lang = l;
            cx.notify();
        }) {
            // Keep the handle: a failed update here is usually transient
            // (window still being created). Clearing the slot made the
            // next toggle_panel miss the live window and open a duplicate
            // instead of closing it. Stale handles are cleared on toggle.
            tracing::warn!("fetch_and_publish: panel update failed, handle kept");
        }
    }
    if let Some(any) = shell.widget.lock().ok().and_then(|g| *g) {
        let s = snaps.clone();
        let l = lang.clone();
        if !with_inner::<WidgetView, _, _>(any, cx, |view, cx| {
            view.snapshots = s;
            view.lang = l;
            cx.notify();
        }) {
            tracing::warn!("fetch_and_publish: widget update failed, handle kept");
        }
    }
    crate::tray::refresh_tray();
}

/// Credential-expiry warning horizon: 7 days (ROADMAP §1 assumption).
const CREDENTIAL_WARN_SECS: i64 = 7 * 86_400;

/// Evaluate quota + credential alerts for one snapshot set and dispatch any
/// transition events through the enabled channels. Runs on the main thread
/// (fetch publish and the 60 s alert tick both end up here).
pub(crate) fn evaluate_and_dispatch_alerts(
    cx: &mut AsyncApp,
    shell: &Arc<Shell>,
    snaps: &[core::ProviderSnapshot],
) {
    let settings = current_settings(&shell.service);
    let now = service::now_unix();
    // Pace reports derive from the app's own sampled history (ROADMAP §7).
    // Borrow the history under its lock instead of cloning the whole
    // 30-day vec every minute (and on every fetch publish).
    let pace_reports: Vec<core::pace::PaceReport> = {
        let empty: Vec<core::history::UsageSample> = Vec::new();
        let guard = shell.service.history.lock();
        let samples: &[core::history::UsageSample] = match &guard {
            Ok(h) => h,
            Err(_) => &empty,
        };
        snaps
            .iter()
            .flat_map(|s| {
                core::pace::compute_pace_in_tz(s, samples, now, service::local_utc_offset_secs(now))
            })
            .collect()
    };
    let mut events = Vec::new();
    if let Ok(mut state) = shell.alerts.lock() {
        events.extend(state.evaluate(snaps, &settings.alert_config(), now));
        events.extend(state.evaluate_pace(&pace_reports));
        for ((provider, account), exp) in credential_expiries(&shell.service) {
            events.extend(evaluate_credential(
                &mut state,
                provider,
                &account,
                exp,
                now,
                CREDENTIAL_WARN_SECS,
            ));
        }
    }
    if !events.is_empty() {
        tracing::debug!(count = events.len(), "dispatching alert events");
        crate::notify::dispatch(&events, &settings, snaps, now, cx, shell);
    }
}

/// Minute tick: reset-soon and credential warnings must fire on time even
/// when the refresh interval is far longer than 15 minutes.
pub(crate) fn alert_tick(cx: &mut AsyncApp, shell: &Arc<Shell>) {
    seed_pending_update(shell);
    // App-update check rides the minute tick (throttled to 24 h inside)
    // so it also runs when refresh is manual / nothing is configured.
    {
        let settings = current_settings(&shell.service);
        if update_check_due(&settings, service::now_unix()) {
            let shell_c = shell.clone();
            cx.spawn(async move |cx| {
                let _ = check_for_update(cx, &shell_c, false).await;
            })
            .detach();
        }
    }
    let snaps = shell
        .last_snapshots
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    if !snaps.is_empty() {
        evaluate_and_dispatch_alerts(cx, shell, &snaps);
    }
}

/// Minimum gap between automatic update checks (persisted across restarts).
const UPDATE_CHECK_INTERVAL_SECS: i64 = 24 * 60 * 60;

/// Whether an automatic (non-forced) update check is due right now.
pub(crate) fn update_check_due(settings: &AppSettings, now_unix: i64) -> bool {
    settings.update_checks_enabled
        && (settings.update_last_checked_at <= 0
            || settings.update_last_checked_at > now_unix
            || now_unix - settings.update_last_checked_at >= UPDATE_CHECK_INTERVAL_SECS)
}

fn update_persist_dismissed(settings: &AppSettings, info: &UpdateInfo) -> bool {
    settings.update_dismissed_version.as_deref() == Some(info.version.as_str())
}

/// Whether discovering `info` should fire a notification: never for a
/// dismissed version; automatic checks only once per version (persisted
/// across restarts), while a manual (`force`) re-check may re-notify.
pub(crate) fn should_notify_update(settings: &AppSettings, info: &UpdateInfo, force: bool) -> bool {
    if update_persist_dismissed(settings, info) {
        return false;
    }
    force || settings.update_notified_version.as_deref() != Some(info.version.as_str())
}

/// Convert the persisted pending update back into an `UpdateInfo`,
/// only when it is still newer than the running app.
pub(crate) fn pending_update_info(
    settings: &AppSettings,
    current_version: &str,
) -> Option<UpdateInfo> {
    let p = settings.update_pending.as_ref()?;
    if !core::updates::is_newer_version(&p.version, current_version) {
        return None;
    }
    Some(UpdateInfo {
        version: p.version.clone(),
        tag: p.tag.clone(),
        html_url: p.html_url.clone(),
        asset_url: p.asset_url.clone(),
        asset_name: p.asset_name.clone(),
        asset_size: p.asset_size,
        asset_sha256: p.asset_sha256.clone(),
    })
}

/// Seed in-memory update state from persisted settings when a check
/// has not run yet this session (restart inside the throttle window).
fn seed_pending_update(shell: &Arc<Shell>) {
    let already = shell
        .app_update
        .lock()
        .map(|g| g.is_some())
        .unwrap_or(false);
    if already {
        return;
    }
    let settings = current_settings(&shell.service);
    if let Some(info) = pending_update_info(&settings, env!("CARGO_PKG_VERSION")) {
        if let Ok(mut slot) = shell.update_latest_known_version.lock() {
            *slot = Some(info.version.clone());
        }
        if let Ok(mut slot) = shell.app_update.lock() {
            *slot = Some(info);
        }
    }
}

fn notify_settings_view(cx: &mut AsyncApp, shell: &Arc<Shell>) {
    if let Some(any) = shell.settings.lock().ok().and_then(|g| *g) {
        let _ = with_inner::<SettingsView, _, _>(any, cx, |_view, cx| {
            cx.notify();
        });
    }
}

/// Check GitHub Releases for a version newer than the running app.
/// `force` bypasses the 24 h throttle (manual "Check now"). Failures
/// only log; the attempt still stamps the throttle clock so an offline
/// machine does not retry every minute.
pub(crate) async fn check_for_update(
    cx: &mut AsyncApp,
    shell: &Arc<Shell>,
    force: bool,
) -> Result<Option<UpdateInfo>, String> {
    {
        let Ok(mut checking) = shell.update_checking.lock() else {
            return Err("update check failed".to_string());
        };
        if *checking {
            return Err("update check in progress".to_string());
        }
        *checking = true;
    }
    let run = async {
        let settings = current_settings(&shell.service);
        if !force && !update_check_due(&settings, service::now_unix()) {
            return Ok(shell
                .app_update
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default());
        }
        let current = env!("CARGO_PKG_VERSION").to_string();
        let result = cx
            .background_executor()
            .spawn(async move {
                tokio_runtime().block_on(service::fetch_latest_release_state(&current))
            })
            .await;
        let _ = service::settings_update(
            &shell.service,
            SettingsPatch {
                update_last_checked_at: Some(service::now_unix()),
                ..Default::default()
            },
        );
        match result {
            Ok(state) => {
                if let Ok(mut failed) = shell.update_check_failed.lock() {
                    *failed = false;
                }
                if let Ok(mut known) = shell.update_latest_known_version.lock() {
                    *known = Some(state.version.clone());
                }
                // Persist (or clear) the pending update so it survives
                // a restart inside the 24 h throttle window.
                let stored = state.update.as_ref().map(|info| StoredUpdate {
                    version: info.version.clone(),
                    tag: info.tag.clone(),
                    html_url: info.html_url.clone(),
                    asset_url: info.asset_url.clone(),
                    asset_name: info.asset_name.clone(),
                    asset_size: info.asset_size,
                    asset_sha256: info.asset_sha256.clone(),
                });
                let _ = service::settings_update(
                    &shell.service,
                    SettingsPatch {
                        update_pending: Some(stored),
                        ..Default::default()
                    },
                );
                match state.update {
                    Some(info) => {
                        let settings = current_settings(&shell.service);
                        let notify_now = should_notify_update(&settings, &info, force);
                        if notify_now {
                            // Persist before dispatching so a restart
                            // mid-notification cannot duplicate it.
                            let _ = service::settings_update(
                                &shell.service,
                                SettingsPatch {
                                    update_notified_version: Some(Some(info.version.clone())),
                                    ..Default::default()
                                },
                            );
                        }
                        if let Ok(mut slot) = shell.app_update.lock() {
                            *slot = Some(info.clone());
                        }
                        if notify_now {
                            crate::notify::dispatch_update_available(&info, &settings, cx, shell);
                        }
                        Ok(Some(info))
                    }
                    None => {
                        if let Ok(mut slot) = shell.app_update.lock() {
                            *slot = None;
                        }
                        Ok(None)
                    }
                }
            }
            Err(e) => {
                if let Ok(mut failed) = shell.update_check_failed.lock() {
                    *failed = true;
                }
                tracing::warn!(error = %e, "update check failed");
                Err(e)
            }
        }
    };
    let result = run.await;
    if let Ok(mut checking) = shell.update_checking.lock() {
        *checking = false;
    }
    notify_settings_view(cx, shell);
    result
}

/// Download the pending update's installer (verified in service) and
/// launch it with its normal visible flow. The installer itself closes
/// the running app while replacing the exe (CloseApplications).
/// Err strings are internal tokens the Settings view maps to locales.
pub(crate) async fn download_and_install_update(
    cx: &mut AsyncApp,
    shell: &Arc<Shell>,
) -> Result<(), String> {
    let info = {
        let slot = shell.app_update.lock().map_err(|_| "download failed")?;
        slot.clone().ok_or_else(|| "no update".to_string())?
    };
    {
        let mut downloading = shell
            .update_downloading
            .lock()
            .map_err(|_| "download failed".to_string())?;
        if *downloading {
            return Err("download in progress".to_string());
        }
        *downloading = true;
    }
    let dir = crate::config_dir().map(|d| d.join("updates"));
    let result = match dir {
        None => Err("download failed".to_string()),
        Some(dir) => {
            let info_c = info.clone();
            let path = cx
                .background_executor()
                .spawn(async move {
                    tokio_runtime().block_on(service::download_update_installer(&info_c, &dir))
                })
                .await;
            path.and_then(|p| service::launch_installer(&p))
        }
    };
    if let Ok(mut downloading) = shell.update_downloading.lock() {
        *downloading = false;
    }
    notify_settings_view(cx, shell);
    result
}

/// Dismiss the alert overlay if one is showing. Deferred removal: callers
/// include the overlay's own click update, where a nested window update
/// would fail ("window not found").
pub(crate) fn close_alert_overlay(cx: &mut App, shell: &Arc<Shell>) {
    let existing = shell.overlay.lock().ok().and_then(|mut g| g.take());
    if let Some(any) = existing {
        if let Some(handle) = root_handle(any) {
            cx.defer(move |app| {
                let _ = handle.update(app, |_root, window, _cx| window.remove_window());
            });
        }
    }
}

/// Show the transient on-screen alert overlay (frameless card flush at the
/// taskbar corner, auto-dismiss after 8 s). Replaces any visible overlay.
pub(crate) fn show_alert_overlay(cx: &mut AsyncApp, shell: &Arc<Shell>, title: &str, body: &str) {
    cx.update(|app| close_alert_overlay(app, shell));
    let gen = match shell.overlay_gen.lock() {
        Ok(mut g) => {
            *g += 1;
            *g
        }
        Err(_) => 0,
    };
    let bounds = match spawn_position(None, 320, 112) {
        Some((x, y)) => WindowBounds::Windowed(Bounds {
            origin: point(px(x as f32), px(y as f32)),
            size: size(px(320.0), px(112.0)),
        }),
        None => WindowBounds::Windowed(
            cx.update(|app| Bounds::centered(None, size(px(320.0), px(112.0)), app)),
        ),
    };
    let shell_c = shell.clone();
    let title = title.to_string();
    let body = body.to_string();
    cx.spawn(async move |cx| {
        let builder_shell = shell_c.clone();
        let opened = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(bounds),
                    titlebar: Some(frameless("OmniBar")),
                    window_background: WindowBackgroundAppearance::Transparent,
                    // Topmost like a tray flyout: must stay above
                    // fullscreen/borderless apps while open.
                    kind: gpui::WindowKind::PopUp,
                    is_resizable: false,
                    is_movable: false,
                    ..Default::default()
                },
                move |window, cx| {
                    exclude_from_taskbar(window);
                    snap_to_workarea(window);
                    apply_rounded_region(window);
                    hide_native_border(window);
                    log_first_frame(window, "overlay");
                    let view =
                        crate::overlay::overlay_entity(window, cx, &builder_shell, title, body);
                    cx.new(|cx| gpui_component::Root::new(view, window, cx))
                },
            )
            .await;
        match opened {
            Ok(handle) => {
                if let Ok(mut slot) = shell_c.overlay.lock() {
                    *slot = Some(AnyWindowHandle::from(handle));
                }
            }
            Err(error) => tracing::error!(?error, "alert overlay window failed to open"),
        }
        // Auto-dismiss, unless a newer alert replaced this overlay meanwhile.
        cx.background_executor()
            .timer(std::time::Duration::from_secs(8))
            .await;
        let current = shell_c.overlay_gen.lock().map(|g| *g).unwrap_or(0);
        if current == gen {
            cx.update(|app| close_alert_overlay(app, &shell_c));
        }
    })
    .detach();
}

pub(crate) fn refresh_now(cx: &mut App, shell: &Arc<Shell>) {
    let shell_c = shell.clone();
    cx.spawn(async move |cx| fetch_and_publish(cx, &shell_c).await)
        .detach();
}

#[cfg(test)]
mod tests {
    use super::{
        activity_recent_at, pending_update_info, settings_initial_size, should_notify_update,
        update_check_due,
    };
    use service::AppSettings;
    use service::UpdateInfo;
    use std::time::{Duration, Instant};

    #[test]
    fn settings_initial_size_is_compact() {
        // Reduced from the old 1280x860 spawn size at user request,
        // while still fitting sidebar (208) + content comfortably.
        let (w, h) = settings_initial_size();
        assert_eq!((w, h), (960.0, 640.0));
        assert!(w > 208.0 + 150.0 + 64.0);
        assert!(h >= 480.0);
    }

    #[test]
    fn update_check_due_throttles_to_a_day() {
        let now = 2_000_000_000;
        let mut s = AppSettings::default();
        // Never checked: due.
        assert!(update_check_due(&s, now));
        // Checked just now / 23 h ago: not due.
        s.update_last_checked_at = now;
        assert!(!update_check_due(&s, now));
        s.update_last_checked_at = now - 23 * 3600;
        assert!(!update_check_due(&s, now));
        // 24 h ago: due again.
        s.update_last_checked_at = now - 24 * 3600;
        assert!(update_check_due(&s, now));
        // Disabled: never due.
        s.update_checks_enabled = false;
        s.update_last_checked_at = 0;
        assert!(!update_check_due(&s, now));
        // Future/hand-edited timestamp: due, not suppressed forever.
        s.update_checks_enabled = true;
        s.update_last_checked_at = now + 86_400;
        assert!(update_check_due(&s, now));
    }

    fn update_info(version: &str) -> UpdateInfo {
        UpdateInfo {
            version: version.to_string(),
            tag: format!("v{version}"),
            html_url: String::new(),
            asset_url: "https://example.invalid/OmniBar-Setup.exe".to_string(),
            asset_name: "OmniBar-Setup.exe".to_string(),
            asset_size: 1,
            asset_sha256: None,
        }
    }

    #[test]
    fn should_notify_update_dedupes_persisted_and_respects_dismiss() {
        let info = update_info("2.0.0");
        let mut s = AppSettings::default();
        // Never notified: automatic check notifies.
        assert!(should_notify_update(&s, &info, false));
        // Already notified (persisted): automatic check stays quiet…
        s.update_notified_version = Some("2.0.0".to_string());
        assert!(!should_notify_update(&s, &info, false));
        // …but a manual re-check may notify again.
        assert!(should_notify_update(&s, &info, true));
        // A different version notifies either way.
        assert!(should_notify_update(&s, &update_info("2.1.0"), false));
        // Dismissed: never, even manually.
        s.update_dismissed_version = Some("2.0.0".to_string());
        assert!(!should_notify_update(&s, &info, true));
        assert!(!should_notify_update(&s, &info, false));
    }

    #[test]
    fn pending_update_info_only_when_newer_than_current() {
        use service::StoredUpdate;
        let mut s = AppSettings::default();
        assert!(pending_update_info(&s, "1.0.0").is_none());
        s.update_pending = Some(StoredUpdate {
            version: "2.0.0".to_string(),
            tag: "v2.0.0".to_string(),
            html_url: "https://example.invalid/r".to_string(),
            asset_url: "https://github.com/KaizenSoftwareEC/omnibar/releases/download/v2.0.0/OmniBar-Setup.exe".to_string(),
            asset_name: "OmniBar-Setup.exe".to_string(),
            asset_size: 42,
            asset_sha256: Some("ab".to_string()),
        });
        let info = pending_update_info(&s, "1.0.0").expect("newer pending converts");
        assert_eq!(info.version, "2.0.0");
        assert_eq!(info.asset_size, 42);
        assert_eq!(info.asset_sha256.as_deref(), Some("ab"));
        // No longer newer than the running app: not offered again.
        assert!(pending_update_info(&s, "2.0.0").is_none());
        assert!(pending_update_info(&s, "3.0.0").is_none());
    }

    #[test]
    fn activity_window_boundaries() {
        let now = Instant::now();
        assert!(!activity_recent_at(None, now));
        assert!(activity_recent_at(Some(now), now));
        assert!(activity_recent_at(
            Some(now - Duration::from_secs(599)),
            now
        ));
        // Exactly at the 10-minute edge: no longer recent.
        assert!(!activity_recent_at(
            Some(now - Duration::from_secs(600)),
            now
        ));
        assert!(!activity_recent_at(
            Some(now - Duration::from_secs(3600)),
            now
        ));
        // Future timestamps (clock skew) saturate to zero elapsed: recent,
        // never panics.
        assert!(activity_recent_at(Some(now + Duration::from_secs(10)), now));
    }
}
