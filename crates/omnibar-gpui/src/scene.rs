//! Animated painted scenes for the GPUI shell (T11 slice).
//!
//! Ported from the Gentle Shell Canvas2D scenes (`src/scenes/`) to GPUI
//! canvas quads. `aurora` is the first ported scene: sky gradient bands
//! plus two sine curtains in the theme accent colors, animated by a
//! phase the owning view advances ~30×/s while the scene is active.
//! Other scenes keep their static sky fallback (see themes.json `sky`)
//! until ported one by one.

use gpui::{
    canvas, point, px, quad, rgb, size, transparent_black, Bounds, Canvas, Pixels, Point, Rgba,
    Styled, Window,
};

fn lerp_hex(a: u32, b: u32, t: f32) -> Rgba {
    let channel = |shift: u32| -> f32 {
        let av = ((a >> shift) & 0xff) as f32;
        let bv = ((b >> shift) & 0xff) as f32;
        av + (bv - av) * t
    };
    let pack = |r: f32, g: f32, b: f32| -> u32 {
        ((r.round() as u32) << 16) | ((g.round() as u32) << 8) | (b.round() as u32)
    };
    rgb(pack(channel(16), channel(8), channel(0)))
}

fn strip(window: &mut Window, x: Pixels, y: Pixels, w: Pixels, h: Pixels, color: Rgba) {
    let bounds: Bounds<Pixels> = Bounds {
        origin: point(x, y),
        size: size(w, h),
    };
    window.paint_quad(quad(
        bounds,
        px(0.),
        color,
        px(0.),
        transparent_black(),
        Default::default(),
    ));
}

/// Aurora borealis over a vertical sky gradient (Gentle Shell `aurora`).
pub fn aurora(phase: f32, sky: &[u32], accent: u32, accent_2: u32) -> Canvas<f32> {
    let sky: Vec<u32> = sky.to_vec();
    canvas(
        move |_, _, _| phase,
        move |bounds: Bounds<Pixels>, phase: f32, window: &mut Window, _| {
            let width = f32::from(bounds.size.width);
            let height = f32::from(bounds.size.height);
            let origin: Point<Pixels> = bounds.origin;
            let sky_at = |t: f32| -> Rgba {
                let top = sky.first().copied().unwrap_or(0x070a14);
                let mid = sky.get(1).copied().unwrap_or(top);
                let bot = sky.get(2).copied().unwrap_or(mid);
                if t < 0.5 {
                    lerp_hex(top, mid, t * 2.0)
                } else {
                    lerp_hex(mid, bot, (t - 0.5) * 2.0)
                }
            };
            // Sky gradient bands.
            let bands = 24;
            for i in 0..bands {
                let t = i as f32 / bands as f32;
                strip(
                    window,
                    origin.x,
                    origin.y + px(height * t),
                    px(width),
                    px(height / bands as f32 + 1.0),
                    sky_at(t),
                );
            }
            // Curtains: vertical strips whose top edge waves with phase.
            let step = 6.0;
            let mut x = 0.0f32;
            while x < width {
                let fx = x / width.max(1.0);
                let wave = (fx * 9.0 + phase).sin() * height * 0.05
                    + (fx * 23.0 - phase * 0.7).sin() * height * 0.03;
                let top = origin.y + px(height * 0.16 + wave);
                let curtain = height * 0.38;
                let glow = 0.55 + 0.45 * (fx * 12.0 + phase * 1.3).sin();
                for s in 0..5 {
                    let frac = s as f32 / 5.0;
                    let mut color = lerp_hex(accent, accent_2, frac);
                    color.a = (0.32 * (1.0 - frac) * glow).clamp(0.0, 1.0);
                    strip(
                        window,
                        origin.x + px(x),
                        top + px(curtain * frac),
                        px(step + 1.0),
                        px(curtain / 5.0 + 1.0),
                        color,
                    );
                }
                x += step;
            }
        },
    )
    .absolute()
    .inset_0()
}
