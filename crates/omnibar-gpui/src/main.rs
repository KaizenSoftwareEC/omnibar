//! OmniBar GPUI shell — panel + Settings surfaces (S6/T7–T9).
//!
//! Native Rust UI over the shared `omnibar-service` backend: no WebView,
//! no renderer IPC, secrets never leave this process (same invariant as
//! the Tauri shell). The panel is visual-only (provider cards, quota
//! bars, honest empty state); configuration lives in the Settings
//! window. Tray/widget surfaces land in T10; full themes/scenes in T11.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod i18n;
mod scene;
mod settings;
mod text_input;
mod themes;
mod tray;
mod widget;

use gpui::{
    div, point, px, rgb, size, AnyWindowHandle, App, AppContext, AsyncApp, Bounds, Context,
    InteractiveElement, IntoElement, ParentElement, QuitMode, Render, SharedString,
    StatefulInteractiveElement, Styled, TitlebarOptions, Window, WindowBackgroundAppearance,
    WindowBounds, WindowOptions,
};
use gpui_platform::application;
use i18n::Locales;
use omnibar_core::{
    configured_panel_snapshots, ProviderSnapshot, SnapshotStatus, CRITICAL_REMAINING_PERCENT,
};
use omnibar_service::{compute_snapshots, current_settings, AppState};
use settings::SettingsView;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use widget::WidgetView;

/// Tauri `app_config_dir` equivalent (`src-tauri/tauri.conf.json` identifier),
/// so the GPUI shell reads the same settings.json/history.jsonl the Tauri
/// shell wrote. Secrets are shared too (same vault service + ids).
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

/// Shared shell state: the backend service plus live window handles.
/// Every surface (panel/widget/settings) is created through these ops so
/// tray, widget clicks and startup toggles agree on identity.
pub(crate) struct Shell {
    pub service: Arc<AppState>,
    panel: Mutex<Option<AnyWindowHandle>>,
    widget: Mutex<Option<AnyWindowHandle>>,
    settings: Mutex<Option<AnyWindowHandle>>,
    panel_opening: Mutex<bool>,
    widget_opening: Mutex<bool>,
    settings_opening: Mutex<bool>,
}

impl Shell {
    fn new(service: Arc<AppState>) -> Self {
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
            let _ = autostart::set_enabled(!autostart::is_enabled());
            tray::refresh_tray();
        }
        TrayAction::Quit => cx.quit(),
    }
}

/// Corner for a spawn. On Windows this mirrors the Tauri shell exactly:
/// monitor of the tray icon rect (else primary), work-area insets decide
/// the taskbar side, and the window lands flush at the tray end.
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
fn claim_single_instance() {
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

fn panel_entity(cx: &mut App, shell: &Arc<Shell>) -> gpui::Entity<PanelView> {
    let lang = current_settings(&shell.service).language;
    let view = cx.new(|_| PanelView {
        snapshots: Vec::new(),
        shell: shell.clone(),
        lang,
        locales: Locales::load(),
        anim_phase: 0.0,
    });
    let task_state = shell.service.clone();
    let anim_shell = shell.clone();
    view.update(cx, |_, cx| {
        cx.spawn(async move |this, cx| {
            let snaps = cx
                .background_executor()
                .spawn(async move { tokio_runtime().block_on(compute_snapshots(&task_state)) })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.snapshots = snaps;
                cx.notify();
            });
        })
        .detach();
        // Animation tick for painted scenes (aurora): no-op cost when the
        // active theme has no animated scene (checked per tick, cheap).
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(33))
                .await;
            let _ = this.update(cx, |view, cx| {
                if themes::theme(&current_settings(&anim_shell.service).theme)
                    .scene
                    .as_deref()
                    == Some("aurora")
                {
                    view.anim_phase += 0.016;
                    cx.notify();
                }
            });
        })
        .detach();
    });
    view
}

fn widget_entity(cx: &mut App, shell: &Arc<Shell>) -> gpui::Entity<WidgetView> {
    let lang = current_settings(&shell.service).language;
    let view = cx.new(|_| WidgetView::new(shell.clone(), lang, Locales::load()));
    let task_state = shell.service.clone();
    view.update(cx, |_, cx| WidgetView::spawn_refresh(task_state, cx));
    view
}

fn settings_entity(cx: &mut App, shell: &Arc<Shell>) -> gpui::Entity<SettingsView> {
    let view = cx.new(|cx| SettingsView::new(shell.service.clone(), cx));
    let task_state = shell.service.clone();
    view.update(cx, |_, cx| SettingsView::spawn_refresh(task_state, cx));
    view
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
            tray::refresh_tray();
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
        tray::refresh_tray();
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
            tray::refresh_tray();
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
    let bounds = Bounds::centered(None, size(px(760.0), px(560.0)), cx);
    let shell_c = shell.clone();
    cx.spawn(async move |cx| {
        let builder_shell = shell_c.clone();
        let opened = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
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
async fn fetch_and_publish(cx: &mut AsyncApp, shell: &Arc<Shell>) {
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
    tray::refresh_tray();
}

pub(crate) fn refresh_now(cx: &mut App, shell: &Arc<Shell>) {
    let shell_c = shell.clone();
    cx.spawn(async move |cx| fetch_and_publish(cx, &shell_c).await)
        .detach();
}

/// Panel inner width: 320px window − content padding − card padding.
const BAR_TRACK_PX: f32 = 320.0 - 24.0 - 24.0;

struct PanelView {
    /// Raw snapshots; the canonical configured-only + alphabetical rule
    /// (`configured_panel_snapshots`, core) is applied at render time.
    snapshots: Vec<ProviderSnapshot>,
    shell: Arc<Shell>,
    lang: String,
    locales: Locales,
    anim_phase: f32,
}

impl PanelView {
    fn card(&self, snap: &ProviderSnapshot) -> impl IntoElement {
        let t = crate::themes::theme_tokens(&current_settings(&self.shell.service).theme);
        let critical = snap.is_critical(CRITICAL_REMAINING_PERCENT);
        let mut card = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(rgb(t.surface))
            .border_1()
            .border_color(rgb(if critical { t.critical } else { t.surface_edge }))
            .rounded_md()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(
                        div()
                            .text_base()
                            .child(snap.provider.display_name().to_string()),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(t.text_dim))
                            .child(snap.plan.clone().unwrap_or_default()),
                    ),
            );

        for window in &snap.windows {
            let remaining = window.remaining_percent();
            let fill = if remaining < CRITICAL_REMAINING_PERCENT {
                t.critical
            } else {
                t.accent
            };
            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_sm()
                            .child(div().child(window.label.clone()))
                            .child(div().child(format!("{remaining:.0}%"))),
                    )
                    .child(
                        div()
                            .w(px(BAR_TRACK_PX))
                            .h(px(12.0))
                            .rounded_full()
                            .bg(rgb(t.bar_track))
                            .child(
                                div()
                                    .h_full()
                                    .w(px(BAR_TRACK_PX * (remaining / 100.0) as f32))
                                    .rounded_full()
                                    .bg(rgb(fill)),
                            ),
                    ),
            );
        }

        for balance in &snap.balances {
            card = card.child(div().text_sm().text_color(rgb(t.text_dim)).child(format!(
                "{}: {} {}",
                balance.label, balance.amount, balance.currency
            )));
        }

        // `detail` may carry an i18n key (translated via the shared
        // locales); expired-session copy is user-facing, never a secret.
        if !matches!(snap.status, SnapshotStatus::Ok) {
            if let Some(detail) = &snap.detail {
                let text = if detail.starts_with("detail.") {
                    self.locales.t(&self.lang, detail)
                } else {
                    detail.clone()
                };
                card = card.child(div().text_sm().text_color(rgb(t.text_dim)).child(text));
            }
        }
        card
    }
}

impl Render for PanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme_info = crate::themes::theme(&current_settings(&self.shell.service).theme);
        let t = theme_info.tokens;
        let aurora_active = theme_info.scene.as_deref() == Some("aurora");
        let panel = configured_panel_snapshots(&self.snapshots);

        let mut content = div().flex().flex_col().gap_3().p_3();
        if panel.is_empty() {
            // Honest empty state (locale key `app.empty`, ES/EN shared JSON).
            content = content.child(
                div()
                    .text_sm()
                    .text_color(rgb(t.text_dim))
                    .child(self.locales.t(&self.lang, "app.empty")),
            );
        } else {
            for snap in &panel {
                content = content.child(self.card(snap));
            }
        }

        let mut root = div()
            .size_full()
            .flex()
            .flex_col()
            .relative()
            .bg(if aurora_active {
                gpui::transparent_black()
            } else {
                rgb(t.bg).into()
            })
            .text_color(rgb(t.text))
            .rounded(px(8.0))
            .overflow_hidden()
            .border_1()
            .border_color(rgb(t.surface_edge));
        if aurora_active {
            root = root.child(crate::scene::aurora(
                self.anim_phase,
                &theme_info.sky,
                t.accent,
                t.accent_2,
            ));
        }
        root.child(
            div()
                .h(px(36.0))
                .flex()
                .items_center()
                .justify_between()
                .px_3()
                .border_b_1()
                .border_color(rgb(t.surface_edge))
                .child(
                    div()
                        .text_sm()
                        .child(self.locales.t(&self.lang, "app.title")),
                )
                .child(
                    div()
                        .id(SharedString::from("open-settings"))
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(t.surface_edge)))
                        .on_click(cx.listener(|this, _event, _window, cx| {
                            open_settings_window(cx, &this.shell);
                        }))
                        .child(
                            div()
                                .text_sm()
                                .child(self.locales.t(&self.lang, "settings.title")),
                        ),
                ),
        )
        .child(content)
    }
}

fn main() {
    application()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            // One instance only (a second launch exits; the tray owns the UI).
            claim_single_instance();
            // Shared backend service: same settings/history/vault as the
            // Tauri shell. The app lives tray-only until a surface opens.
            let state = Arc::new(AppState::new());
            if let Some(dir) = config_dir() {
                state.load_from_config_dir(&dir);
            }
            let shell = Arc::new(Shell::new(state));
            tray::init(shell.clone(), cx);
            // Periodic refresh (interval re-read each cycle, as the Tauri
            // shell): warms the cache, updates open surfaces + tray.
            let loop_shell = shell.clone();
            cx.spawn(async move |cx| loop {
                let mins = current_settings(&loop_shell.service)
                    .refresh_interval_minutes
                    .max(1);
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(mins * 60))
                    .await;
                fetch_and_publish(cx, &loop_shell).await;
            })
            .detach();
            // Per-surface startup visibility (Settings toggles, as Tauri).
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
