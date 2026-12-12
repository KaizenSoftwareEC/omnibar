//! Animated theme backdrops, following the Gentle Shell architecture:
//! the original JavaScript scenes (`assets/scenes/`, MIT — see
//! `assets/scenes/LICENSE`) run in a sandboxed embedded QuickJS on a
//! worker thread; the kit records draw commands per frame and `paint`
//! replays them with GPUI. One player per surface (panel/settings/
//! widget), each generating frames at its own size; surfaces without a
//! ready frame (or without a scene) fall back to the theme's sky
//! gradient.

mod engine;
mod paint;

use crate::themes::ThemeInfo;
use gpui::{canvas, Bounds, Canvas, Pixels, SharedString, Styled};
use std::collections::HashMap;
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// One computed frame: `STRIDE` numbers per command plus the shared
/// path-point buffer, generated for a specific surface size.
struct FrameData {
    commands: Vec<f64>,
    points: Vec<f64>,
    size: (f32, f32),
}

enum Cmd {
    SetScene { code: String, colors: String },
}

/// A scene worker: owns the QuickJS engine on its thread and publishes
/// the newest frame for the UI to paint.
struct Player {
    tx: mpsc::Sender<Cmd>,
    latest: Arc<Mutex<Option<Arc<FrameData>>>>,
    size: Arc<Mutex<(f32, f32)>>,
    current_key: Mutex<String>,
}

static PLAYERS: OnceLock<Mutex<HashMap<&'static str, &'static Player>>> = OnceLock::new();

fn player_for(surface: &'static str) -> &'static Player {
    let players = PLAYERS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = players.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(player) = guard.get(surface) {
        return player;
    }
    let (tx, rx) = mpsc::channel::<Cmd>();
    let latest: Arc<Mutex<Option<Arc<FrameData>>>> = Arc::new(Mutex::new(None));
    let size: Arc<Mutex<(f32, f32)>> = Arc::new(Mutex::new((0.0, 0.0)));
    let thread_latest = latest.clone();
    let thread_size = size.clone();
    std::thread::spawn(move || {
        let mut engine: Option<engine::Engine> = None;
        let mut frame_ready_logged = false;
        let epoch = Instant::now();
        loop {
            loop {
                match rx.try_recv() {
                    Ok(Cmd::SetScene { code, colors }) => {
                        match engine::Engine::new(&code, &colors, 22.0) {
                            Ok(fresh) => engine = Some(fresh),
                            Err(error) => {
                                tracing::warn!(?error, "backdrop scene failed to start")
                            }
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => return,
                }
            }
            if let Some(engine) = &engine {
                let (w, h) = *thread_size.lock().unwrap_or_else(|p| p.into_inner());
                if w > 0.0 && h > 0.0 {
                    let t = epoch.elapsed().as_secs_f64();
                    if let Ok((commands, points)) = engine.frame((w, h), t) {
                        if !frame_ready_logged {
                            frame_ready_logged = true;
                            tracing::debug!(w, h, "backdrop first frame ready");
                        }
                        if let Ok(mut slot) = thread_latest.lock() {
                            *slot = Some(Arc::new(FrameData {
                                commands,
                                points,
                                size: (w, h),
                            }));
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(33));
        }
    });
    let player: &'static Player = Box::leak(Box::new(Player {
        tx,
        latest,
        size,
        current_key: Mutex::new(String::new()),
    }));
    guard.insert(surface, player);
    player
}

/// The embedded JavaScript source for a scene id, if we ship it.
fn scene_code(id: &str) -> Option<&'static str> {
    Some(match id {
        "aurora" => include_str!("../../assets/scenes/aurora.js"),
        "cloud-drift" => include_str!("../../assets/scenes/cloud-drift.js"),
        "context-rain" => include_str!("../../assets/scenes/context-rain.js"),
        "egdev-pulso" => include_str!("../../assets/scenes/egdev-pulso.js"),
        "fireflies" => include_str!("../../assets/scenes/fireflies.js"),
        "heavy-rain-forest" => include_str!("../../assets/scenes/heavy-rain-forest.js"),
        "honu-lagoon" => include_str!("../../assets/scenes/honu-lagoon.js"),
        "jellyfish" => include_str!("../../assets/scenes/jellyfish.js"),
        "koi-pond" => include_str!("../../assets/scenes/koi-pond.js"),
        "lantern-night" => include_str!("../../assets/scenes/lantern-night.js"),
        "moonlit" => include_str!("../../assets/scenes/moonlit.js"),
        "neon-rain" => include_str!("../../assets/scenes/neon-rain.js"),
        "panda" => include_str!("../../assets/scenes/panda.js"),
        "petals" => include_str!("../../assets/scenes/petals.js"),
        "rosefall" => include_str!("../../assets/scenes/rosefall.js"),
        "sakura-dusk" => include_str!("../../assets/scenes/sakura-dusk.js"),
        "snow-cabin" => include_str!("../../assets/scenes/snow-cabin.js"),
        "star-voyage" => include_str!("../../assets/scenes/star-voyage.js"),
        "tube-amp" => include_str!("../../assets/scenes/tube-amp.js"),
        _ => return None,
    })
}

/// Theme colors in the shape the kit expects (`g.theme.*` hex strings).
fn colors_json(info: &ThemeInfo) -> String {
    let t = info.tokens;
    let hex = |c: u32| format!("#{c:06x}");
    format!(
        r#"{{"bg":"{}","text":"{}","accent":"{}","muted":"{}","success":"{}","danger":"{}","warning":"{}","info":"{}"}}"#,
        hex(t.bg),
        hex(t.text),
        hex(t.accent),
        hex(t.text_dim),
        hex(t.ok),
        hex(t.critical),
        hex(t.warn),
        hex(t.accent_2),
    )
}

/// Point this surface's player at the theme's scene (rebuilds on change).
/// Returns false when the theme has no shipped scene.
fn ensure_scene(player: &Player, info: &ThemeInfo) -> bool {
    let Some(scene_id) = info.scene.as_deref() else {
        return false;
    };
    let Some(code) = scene_code(scene_id) else {
        return false;
    };
    let colors = colors_json(info);
    let key = format!("{scene_id}|{colors}");
    if let Ok(mut current) = player.current_key.lock() {
        if *current != key {
            tracing::debug!(scene = scene_id, "backdrop scene set");
            *current = key;
            let _ = player.tx.send(Cmd::SetScene {
                code: code.to_string(),
                colors,
            });
        }
    }
    true
}

/// Scene generation size for a surface: the surface size scaled up
/// (aspect preserved) to at least 720x480. Scenes are composed for
/// full-screen canvases — generating at the panel's tiny size crops
/// their compositions (fixed cell art, diagonal pile surfaces);
/// generating at a design size and scaling at paint time keeps the
/// whole composition visible in small surfaces. Large surfaces
/// (Settings) generate at native size (scale 1).
fn generation_size(w: f32, h: f32) -> (f32, f32) {
    let up = (720.0 / w).max(480.0 / h).max(1.0);
    (w * up, h * up)
}

fn set_size(player: &Player, bounds: Bounds<Pixels>) {
    let (w, h) = generation_size(f32::from(bounds.size.width), f32::from(bounds.size.height));
    if let Ok(mut size) = player.size.lock() {
        if (size.0 - w).abs() > 0.5 || (size.1 - h).abs() > 0.5 {
            *size = (w, h);
        }
    }
}

/// A full-bounds canvas painting the theme's animated scene (or its
/// static sky gradient until the first frame lands). `surface` selects
/// the per-surface worker ("panel" | "settings" | "widget").
pub fn backdrop_canvas(
    surface: &'static str,
    info: ThemeInfo,
    mono_family: SharedString,
) -> Canvas<()> {
    let paint_info = info.clone();
    canvas(
        move |bounds, _window, _cx| {
            let player = player_for(surface);
            ensure_scene(player, &info);
            set_size(player, bounds);
        },
        move |bounds: Bounds<Pixels>, _state: (), window: &mut gpui::Window, _cx| {
            let info = &paint_info;
            let player = player_for(surface);
            let (gen_w, gen_h) =
                generation_size(f32::from(bounds.size.width), f32::from(bounds.size.height));
            let frame = player
                .latest
                .lock()
                .ok()
                .and_then(|g| g.clone())
                .filter(|f| (f.size.0 - gen_w).abs() < 2.0 && (f.size.1 - gen_h).abs() < 2.0);
            // Scenes paint only their effects (stars, curtains, glow) over
            // an implied sky: always lay the sky first, or the transparent
            // window shows the desktop through the gaps.
            paint::paint_sky(&info.sky, bounds, window);
            if let Some(frame) = frame {
                let scale = f32::from(bounds.size.width) / gen_w;
                paint::paint_frame(
                    &frame.commands,
                    &frame.points,
                    bounds.origin,
                    scale,
                    window,
                    &mono_family,
                );
            }
        },
    )
    .absolute()
    .inset_0()
}
