//! GPUI widget bar: fixed 288×72 surface with per-provider mini
//! segments (brand code + tightest-window bar) and the worst-provider
//! line. Draggable by the surface itself (clicks after a >6px drag are
//! suppressed); a plain click opens the panel. Sparkline/chart detail is
//! T12; the bar itself is the at-a-glance surface.

use crate::i18n::Locales;
use crate::shell::Shell;
use gpui::{
    div, px, rgb, App, AppContext, Context, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, WindowControlArea,
};
use omnibar_core::{configured_panel_snapshots, ProviderId, ProviderSnapshot};
use omnibar_service::{compute_snapshots, current_settings, AppState};
use std::sync::Arc;

fn provider_code(id: ProviderId) -> &'static str {
    match id {
        ProviderId::Antigravity => "AN",
        ProviderId::Claude => "CL",
        ProviderId::Codex => "CO",
        ProviderId::Kimi => "KI",
    }
}

pub struct WidgetView {
    shell: Arc<Shell>,
    pub lang: String,
    locales: Locales,
    pub snapshots: Vec<ProviderSnapshot>,
    down_pos: Option<Point<Pixels>>,
    dragged: bool,
}

impl WidgetView {
    pub fn new(shell: Arc<Shell>, lang: String, locales: Locales) -> Self {
        Self {
            shell,
            lang,
            locales,
            snapshots: Vec::new(),
            down_pos: None,
            dragged: false,
        }
    }

    pub fn spawn_refresh(state: Arc<AppState>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let snaps = cx
                .background_executor()
                .spawn(async move { crate::tokio_runtime().block_on(compute_snapshots(&state)) })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.snapshots = snaps;
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for WidgetView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme_info = crate::themes::theme(&current_settings(&self.shell.service).theme);
        let t = theme_info.tokens;
        let scene_active = theme_info.scene.is_some();
        let configured = configured_panel_snapshots(&self.snapshots);
        let mut segments = div().flex().gap_2();
        let mut worst: Option<(String, String, f64)> = None;
        let mut worst_win: Option<(ProviderId, String)> = None;
        for snap in &configured {
            let tightest = snap.windows.iter().min_by(|a, b| {
                a.remaining_percent()
                    .partial_cmp(&b.remaining_percent())
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let remaining = match tightest {
                Some(w) => w.remaining_percent(),
                None => 100.0,
            };
            if let Some(w) = tightest {
                let better = match &worst {
                    None => true,
                    Some((_, _, pct)) => remaining < *pct,
                };
                if better {
                    worst = Some((
                        snap.provider.display_name().to_string(),
                        w.label.clone(),
                        remaining,
                    ));
                    worst_win = Some((snap.provider, w.id.clone()));
                }
            }
            let fill = if remaining < 20.0 {
                t.critical
            } else {
                t.accent
            };
            segments = segments.child(
                div()
                    .w(px(52.0))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(t.text))
                            .child(provider_code(snap.provider).to_string()),
                    )
                    .child(
                        div()
                            .w(px(44.0))
                            .h(px(6.0))
                            .rounded_full()
                            .bg(rgb(t.bar_track))
                            .child(
                                div()
                                    .h_full()
                                    .w(px(44.0 * (remaining / 100.0) as f32))
                                    .rounded_full()
                                    .bg(rgb(fill)),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(t.text_dim))
                            .child(format!("{remaining:.0}%")),
                    ),
            );
        }
        if configured.is_empty() {
            segments = segments.child(
                div()
                    .text_sm()
                    .text_color(rgb(t.text_dim))
                    .child(self.locales.t(&self.lang, "app.title")),
            );
        }
        let worst_line = match &worst {
            Some((name, window, pct)) => format!("{name} {window} {pct:.0}%"),
            None => String::new(),
        };
        let spark_points: Vec<(i64, f64)> = match &worst_win {
            Some((provider, window_id)) => {
                let now = omnibar_service::now_unix();
                let mut pts: Vec<(i64, f64)> = self
                    .shell
                    .service
                    .history
                    .lock()
                    .map(|h| {
                        h.iter()
                            .filter(|s| {
                                s.provider == *provider
                                    && &s.window_id == window_id
                                    && s.sampled_at_unix >= now - 86_400
                            })
                            .map(|s| (s.sampled_at_unix, s.used_percent))
                            .collect()
                    })
                    .unwrap_or_default();
                pts.sort_by_key(|p| p.0);
                pts
            }
            None => Vec::new(),
        };

        let mut root = div()
            .id(SharedString::from("widget-root"))
            .size_full()
            .flex()
            .flex_col()
            .relative()
            .gap_1()
            .px_2()
            .py_1()
            .rounded(px(8.0))
            .overflow_hidden()
            .bg(if scene_active {
                gpui::transparent_black()
            } else {
                rgb(t.bg).into()
            })
            .font_family(SharedString::from(crate::themes::resolve_font_family(
                &current_settings(&self.shell.service).font,
                false,
            )));
        if scene_active {
            root = root.child(crate::backdrop::backdrop_canvas(
                "widget",
                theme_info.clone(),
                SharedString::from(crate::themes::resolve_font_family(
                    &current_settings(&self.shell.service).mono_font,
                    true,
                )),
            ));
        }
        root.border_1()
            .border_color(rgb(t.surface_edge))
            .text_color(rgb(t.text))
            .cursor_pointer()
            .window_control_area(WindowControlArea::Drag)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _window, _cx| {
                    this.down_pos = Some(event.position);
                    this.dragged = false;
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, _window, _cx| {
                    if let Some(down) = this.down_pos {
                        let dx = (event.position.x - down.x).abs();
                        let dy = (event.position.y - down.y).abs();
                        if dx > px(6.0) || dy > px(6.0) {
                            this.dragged = true;
                        }
                    }
                    this.down_pos = None;
                }),
            )
            .on_click(cx.listener(|this, _event, _window, cx| {
                if this.dragged {
                    this.dragged = false;
                    return;
                }
                crate::shell::toggle_panel(cx, &this.shell, None);
            }))
            .child(segments)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(t.text_dim))
                            .child(worst_line),
                    )
                    .child(if spark_points.len() >= 2 {
                        div()
                            .w(px(72.0))
                            .h(px(18.0))
                            .child(crate::charts::sparkline(spark_points, t.accent))
                    } else {
                        div()
                    }),
            )
    }
}

pub(crate) fn widget_entity(
    cx: &mut App,
    shell: &Arc<crate::shell::Shell>,
) -> gpui::Entity<WidgetView> {
    let lang = current_settings(&shell.service).language;
    let view = cx.new(|_| WidgetView::new(shell.clone(), lang, Locales::load()));
    let task_state = shell.service.clone();
    view.update(cx, |_, cx| WidgetView::spawn_refresh(task_state, cx));
    view
}
