//! Painting recorded kit frames (`kit.js` documents the commands):
//! op 1 rect, 2 ellipse, 3 glyph, 4 glow, 5 gradient rect, 6 line,
//! 7 path, 8 gradient path — 10 f64 numbers per command (`STRIDE`),
//! path points in a shared x, y buffer (runs end with a NaN pair).

use super::engine::STRIDE;
use gpui::{
    black, point, px, quad, rgb, size, transparent_black, Background, BorderStyle, Bounds, Corners,
    Font, FontFeatures, FontId, FontStyle, FontWeight, GlyphId, Hsla, PaintQuad, PathBuilder,
    Pixels, Point, RenderImage, SharedString, TextRun, Window,
};
use std::collections::HashMap;
use std::sync::Arc;

fn color(hex: f64, alpha: f64) -> Hsla {
    let c: Hsla = rgb(hex as u32 & 0xffffff).into();
    c.opacity(alpha.clamp(0., 1.) as f32)
}

fn fill(bounds: Bounds<Pixels>, background: impl Into<Background>) -> PaintQuad {
    quad(
        bounds,
        px(0.),
        background,
        px(0.),
        transparent_black(),
        BorderStyle::default(),
    )
}

/// The sky: a vertical gradient through its colors, one band per pair.
pub(crate) fn paint_sky(colors: &[u32], bounds: Bounds<Pixels>, window: &mut Window) {
    if colors.is_empty() {
        return;
    }
    if colors.len() == 1 {
        window.paint_quad(fill(bounds, color(colors[0] as f64, 1.)));
        return;
    }
    let bands = colors.len() - 1;
    let height = bounds.size.height / bands as f32;
    for (i, pair) in colors.windows(2).enumerate() {
        let band = Bounds::new(
            point(bounds.origin.x, bounds.origin.y + height * i as f32),
            size(bounds.size.width, height + px(1.)),
        );
        let gradient = gpui::linear_gradient(
            180.,
            gpui::linear_color_stop(color(pair[0] as f64, 1.), 0.),
            gpui::linear_color_stop(color(pair[1] as f64, 1.), 1.),
        );
        window.paint_quad(fill(band, gradient));
    }
}

/// A glyph shaped once: its font, id, advance and vertical metrics.
#[derive(Clone, Copy)]
struct Glyph {
    font: FontId,
    id: GlyphId,
    emoji: bool,
    width: f32,
    ascent: f32,
    descent: f32,
}

thread_local! {
    static GLYPH_CACHE: std::cell::RefCell<HashMap<(char, u32, bool), Option<Glyph>>> =
        Default::default();
    /// The family the cached glyphs were shaped with; a new code font
    /// empties the cache.
    static GLYPH_FAMILY: std::cell::RefCell<SharedString> = Default::default();
}

fn glyph(
    ch: char,
    size: f32,
    bold: bool,
    family: &SharedString,
    window: &mut Window,
) -> Option<Glyph> {
    let key = (ch, (size * 4.).round() as u32, bold);
    if let Some(hit) = GLYPH_CACHE.with(|c| c.borrow().get(&key).copied()) {
        return hit;
    }
    let mut text = [0u8; 4];
    let text = ch.encode_utf8(&mut text);
    let font = Font {
        family: family.clone(),
        weight: if bold {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        },
        style: FontStyle::Normal,
        features: FontFeatures::default(),
        fallbacks: None,
    };
    let run = TextRun {
        len: text.len(),
        font,
        color: black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let layout = window
        .text_system()
        .layout_line(text, px(size), &[run], None);
    let shaped = layout.runs.first().and_then(|run| {
        let g = run.glyphs.first()?;
        Some(Glyph {
            font: run.font_id,
            id: g.id,
            emoji: g.is_emoji,
            width: f32::from(layout.width),
            ascent: f32::from(layout.ascent),
            descent: f32::from(layout.descent),
        })
    });
    GLYPH_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        // Scenes draw a handful of characters; this only guards a runaway one.
        if cache.len() > 4096 {
            cache.clear();
        }
        cache.insert(key, shaped);
    });
    shaped
}

/// Side of a glow's picture, in pixels: scaled to any radius, the falloff
/// stays smooth.
const GLOW_SIZE: u32 = 64;
/// Steps of a glow's alpha: each has its own picture, as GPUI can't fade
/// an image; finer than the eye tells apart.
const GLOW_LEVELS: f64 = 64.;

thread_local! {
    /// Glow pictures by color and alpha step, kept in GPUI's atlas.
    static GLOW_CACHE: std::cell::RefCell<HashMap<(u32, u8), Arc<RenderImage>>> =
        Default::default();
}

/// The picture of a glow of `rgb` at `alpha`, or `None` when it's too faint
/// to show.
fn glow_image(rgb: u32, alpha: f64, window: &mut Window) -> Option<Arc<RenderImage>> {
    let level = (alpha.clamp(0., 1.) * GLOW_LEVELS).round() as u8;
    if level == 0 {
        return None;
    }
    GLOW_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(hit) = cache.get(&(rgb, level)) {
            return Some(hit.clone());
        }
        // Only guards a scene that animates its glows' colors.
        if cache.len() >= 512 {
            for (_, old) in cache.drain() {
                let _ = window.drop_image(old);
            }
        }
        let image = Arc::new(glow_picture(rgb, f64::from(level) / GLOW_LEVELS)?);
        cache.insert((rgb, level), image.clone());
        Some(image)
    })
}

/// A glow's falloff as straight-alpha BGRA pixels: stacked discs of
/// `alpha` × 0.085, each 1/28 smaller, summed per distance.
fn glow_picture(rgb: u32, alpha: f64) -> Option<RenderImage> {
    const RINGS: f64 = 28.;
    let each = alpha * 0.085;
    let half = f64::from(GLOW_SIZE) / 2.;
    let [_, r, g, b] = rgb.to_be_bytes();
    let mut bgra = Vec::with_capacity((GLOW_SIZE * GLOW_SIZE * 4) as usize);
    for y in 0..GLOW_SIZE {
        for x in 0..GLOW_SIZE {
            let d = (f64::from(x) + 0.5 - half).hypot(f64::from(y) + 0.5 - half) / half;
            let discs = if d <= 1. {
                (RINGS * (1. - d) + 1.).min(RINGS)
            } else {
                0.
            };
            let a = 1. - (1. - each).powf(discs);
            bgra.extend([b, g, r, (a * 255.).round() as u8]);
        }
    }
    let buffer = image::RgbaImage::from_raw(GLOW_SIZE, GLOW_SIZE, bgra)?;
    Some(RenderImage::new(vec![image::Frame::new(buffer)]))
}

/// The subpaths of a path command's `count` points from `start` (each run
/// of x, y pairs ends with a NaN pair, `1` when it closes), or nothing
/// when the command points outside `points`.
fn subpaths(points: &[f64], start: f64, count: f64) -> impl Iterator<Item = (&[[f64; 2]], bool)> {
    let pairs = points.as_chunks::<2>().0;
    let (start, count) = (start as usize, count as usize);
    let run = pairs.get(start..start.saturating_add(count)).unwrap_or(&[]);
    run.split_inclusive(|p| p[0].is_nan())
        .map(|run| match run.split_last() {
            Some((last, body)) if last[0].is_nan() => (body, last[1] != 0.),
            _ => (run, false),
        })
}

/// Paint one recorded frame at `origin` (the canvas bounds' origin).
pub(crate) fn paint_frame(
    commands: &[f64],
    points: &[f64],
    origin: Point<Pixels>,
    scale: f32,
    window: &mut Window,
    family: &SharedString,
) {
    GLYPH_FAMILY.with(|current| {
        if *current.borrow() != *family {
            GLYPH_CACHE.with(|c| c.borrow_mut().clear());
            *current.borrow_mut() = family.clone();
        }
    });
    let (ox, oy) = (f32::from(origin.x), f32::from(origin.y));
    let at = |x: f64, y: f64| point(px(ox + x as f32 * scale), px(oy + y as f32 * scale));
    for c in commands.as_chunks::<STRIDE>().0 {
        match c[0] as u32 {
            // rect: x, y, w, h, radius, color, alpha
            1 => {
                if c[7] < 0.005 {
                    continue;
                }
                let bounds = Bounds::new(
                    at(c[1], c[2]),
                    size(px(c[3] as f32 * scale), px(c[4] as f32 * scale)),
                );
                window.paint_quad(
                    fill(bounds, color(c[6], c[7])).corner_radii(px(c[5] as f32 * scale)),
                );
            }
            // ellipse: x, y, rx, ry, color, alpha
            2 => {
                if c[6] < 0.005 {
                    continue;
                }
                let (rx, ry) = (c[3] as f32, c[4] as f32);
                let bounds = Bounds::new(
                    at(c[1] - c[3], c[2] - c[4]),
                    size(px(rx * 2. * scale), px(ry * 2. * scale)),
                );
                window.paint_quad(
                    fill(bounds, color(c[5], c[6])).corner_radii(px(rx.min(ry) * scale)),
                );
            }
            // glyph: x (center), y (middle), size, code point, color, alpha, bold
            3 => {
                if c[6] < 0.01 {
                    continue;
                }
                let Some(ch) = char::from_u32(c[4] as u32) else {
                    continue;
                };
                let size = (c[3] as f32).clamp(4., 200.) * scale;
                let Some(g) = glyph(ch, size, c[7] != 0., family, window) else {
                    continue;
                };
                // Glyph was laid out at the scaled size, so its metrics
                // are already in screen space: center it directly.
                let baseline = point(
                    px(ox + c[1] as f32 * scale - f32::from(g.width) / 2.),
                    px(oy + c[2] as f32 * scale + f32::from(g.ascent - g.descent) / 2.),
                );
                let _ = if g.emoji {
                    window.paint_emoji(baseline, g.font, g.id, px(size))
                } else {
                    window.paint_glyph(baseline, g.font, g.id, px(size), color(c[5], c[6]))
                };
            }
            // glow: x, y, r, color, alpha (no radial gradient in GPUI: a
            // picture of the falloff, scaled to the radius)
            4 => {
                let r = c[3];
                let Some(image) = glow_image(c[4] as u32, c[5], window) else {
                    continue;
                };
                let bounds = Bounds::new(
                    at(c[1] - r, c[2] - r),
                    size(px(r as f32 * scale * 2.), px(r as f32 * scale * 2.)),
                );
                let _ = window.paint_image(bounds, bounds, Corners::default(), image, 0, false);
            }
            // gradient: x, y, w, h, angle, from, to, from alpha, to alpha
            5 => {
                let bounds = Bounds::new(
                    at(c[1], c[2]),
                    size(px(c[3] as f32 * scale), px(c[4] as f32 * scale)),
                );
                let gradient = gpui::linear_gradient(
                    c[5] as f32,
                    gpui::linear_color_stop(color(c[6], c[8]), 0.),
                    gpui::linear_color_stop(color(c[7], c[9]), 1.),
                );
                window.paint_quad(fill(bounds, gradient));
            }
            // line: x1, y1, x2, y2, width, color, alpha
            6 => {
                let mut path = PathBuilder::stroke(px((c[5] as f32 * scale).max(0.5)));
                path.move_to(at(c[1], c[2]));
                path.line_to(at(c[3], c[4]));
                if let Ok(path) = path.build() {
                    window.paint_path(path, color(c[6], c[7]));
                }
            }
            // path: start, count, stroke width (0 fills), color, alpha
            // path gradient: start, count, angle, from, to, from alpha, to alpha
            7 | 8 => {
                let gradient = c[0] as u32 == 8;
                let width = if gradient { 0. } else { c[3] as f32 * scale };
                if !gradient && c[5] < 0.005 {
                    continue;
                }
                let mut path = if width > 0. {
                    PathBuilder::stroke(px(width))
                } else {
                    PathBuilder::fill()
                };
                for (run, closed) in subpaths(points, c[1], c[2]) {
                    let [first, rest @ ..] = run else { continue };
                    if rest.is_empty() {
                        continue;
                    }
                    path.move_to(at(first[0], first[1]));
                    for p in rest {
                        path.line_to(at(p[0], p[1]));
                    }
                    if closed || width == 0. {
                        path.close();
                    }
                }
                let Ok(path) = path.build() else { continue };
                if gradient {
                    window.paint_path(
                        path,
                        gpui::linear_gradient(
                            c[3] as f32,
                            gpui::linear_color_stop(color(c[4], c[6]), 0.),
                            gpui::linear_color_stop(color(c[5], c[7]), 1.),
                        ),
                    );
                } else {
                    window.paint_path(path, color(c[4], c[5]));
                }
            }
            _ => {}
        }
    }
}
