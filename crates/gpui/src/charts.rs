//! History charts for the GPUI shell: 24h trend lines and daily
//! bars, painted as canvas paths.
//!
//! Semantics mirror the React components: the trend picks the short
//! (5h/session) and long (7d/week) windows of a provider, plots
//! used-percent over the last 24h, and breaks a line when consecutive
//! samples are more than 30 minutes apart (`GAP_SECS`).

use gpui::{
    canvas, point, px, quad, rgb, size, transparent_black, Bounds, Canvas, PathBuilder, Pixels,
    Point, Styled, Window,
};

pub const GAP_SECS: i64 = 1800;
pub const DAY_SECS: i64 = 86_400;

/// One plotted series: (unix ts, used_percent) points, pre-sorted.
pub struct Series {
    pub points: Vec<(i64, f64)>,
}

fn strip(window: &mut Window, x: Pixels, y: Pixels, w: Pixels, h: Pixels, color: u32, alpha: f32) {
    let mut c = rgb(color);
    c.a = alpha;
    let bounds: Bounds<Pixels> = Bounds {
        origin: point(x, y),
        size: size(w, h),
    };
    window.paint_quad(quad(
        bounds,
        px(0.),
        c,
        px(0.),
        transparent_black(),
        Default::default(),
    ));
}

/// Map a sample to a canvas point inside `bounds` for a time window.
fn map_point(bounds: Bounds<Pixels>, ts: i64, used: f64, start: i64, span: i64) -> Point<Pixels> {
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    let fx = ((ts - start) as f32 / span as f32).clamp(0.0, 1.0);
    let fy = ((used.clamp(0.0, 100.0) / 100.0) as f32).clamp(0.0, 1.0);
    point(
        bounds.origin.x + px(w * fx),
        bounds.origin.y + px(h * (1.0 - fy)),
    )
}

/// Round a token count up to a clean chart ceiling (1/2/5 × 10^n).
pub fn nice_token_ceiling(max_tokens: u64) -> f64 {
    if max_tokens == 0 {
        return 1.0;
    }
    let mag = 10f64.powi(max_tokens.ilog10() as i32);
    let norm = max_tokens as f64 / mag;
    let nice = if norm <= 1.0 {
        1.0
    } else if norm <= 2.0 {
        2.0
    } else if norm <= 5.0 {
        5.0
    } else {
        10.0
    };
    nice * mag
}

/// Auto-scaled 24h token trend (values are token counts, not 0..100%),
/// with hourly gap tolerance so consecutive hourly buckets connect.
pub fn token_trend_chart(points: Vec<(i64, f64)>, max_value: f64, color: u32) -> Canvas<f32> {
    let ceiling = max_value.max(1.0);
    canvas(
        move |_, _, _| 0f32,
        move |bounds: Bounds<Pixels>, _, window: &mut Window, _| {
            let now = points.iter().map(|p| p.0).max().unwrap_or(0);
            let start = now - DAY_SECS;
            let h = f32::from(bounds.size.height);
            for frac in [0.25f32, 0.5, 0.75] {
                strip(
                    window,
                    bounds.origin.x,
                    bounds.origin.y + px(h * (1.0 - frac)),
                    bounds.size.width,
                    px(1.0),
                    0xffffff,
                    0.07,
                );
            }
            let map = |ts: i64, val: f64| -> Point<Pixels> {
                let w = f32::from(bounds.size.width);
                let fx = ((ts - start) as f32 / DAY_SECS as f32).clamp(0.0, 1.0);
                let fy = (val / ceiling).clamp(0.0, 1.0) as f32;
                point(
                    bounds.origin.x + px(w * fx),
                    bounds.origin.y + px(h * (1.0 - fy)),
                )
            };
            let mut builder = PathBuilder::stroke(px(1.5));
            let mut prev_ts: Option<i64> = None;
            let mut any = false;
            for (ts, val) in &points {
                let pt = map(*ts, *val);
                match prev_ts {
                    None => {
                        builder.move_to(pt);
                        any = true;
                    }
                    Some(prev) if ts - prev > 5_400 => {
                        if any {
                            if let Ok(path) = builder.build() {
                                window.paint_path(path, rgb(color));
                            }
                        }
                        builder = PathBuilder::stroke(px(1.5));
                        builder.move_to(pt);
                        any = true;
                    }
                    Some(_) => builder.line_to(pt),
                }
                prev_ts = Some(*ts);
            }
            if any {
                if let Ok(path) = builder.build() {
                    window.paint_path(path, rgb(color));
                }
            }
        },
    )
    .size_full()
}

/// Dual-series 24h trend. Colors cycle from `colors`.
pub fn trend_chart(series: Vec<Series>, colors: &[u32]) -> Canvas<f32> {
    let colors: Vec<u32> = colors.to_vec();
    canvas(
        move |_, _, _| 0f32,
        move |bounds: Bounds<Pixels>, _, window: &mut Window, _| {
            let now = series
                .iter()
                .flat_map(|s| s.points.iter().map(|p| p.0))
                .max()
                .unwrap_or(0);
            let start = now - DAY_SECS;
            // Horizontal gridlines at 25/50/75% used.
            let h = f32::from(bounds.size.height);
            for frac in [0.25f32, 0.5, 0.75] {
                strip(
                    window,
                    bounds.origin.x,
                    bounds.origin.y + px(h * (1.0 - frac)),
                    bounds.size.width,
                    px(1.0),
                    0xffffff,
                    0.07,
                );
            }
            for (i, s) in series.iter().enumerate() {
                let color = colors[i % colors.len()];
                let mut builder = PathBuilder::stroke(px(1.5));
                let mut prev_ts: Option<i64> = None;
                let mut any = false;
                for (ts, used) in &s.points {
                    let pt = map_point(bounds, *ts, *used, start, DAY_SECS);
                    match prev_ts {
                        None => {
                            builder.move_to(pt);
                            any = true;
                        }
                        Some(prev) if ts - prev > GAP_SECS => {
                            if any {
                                if let Ok(path) = builder.build() {
                                    window.paint_path(path, rgb(color));
                                }
                            }
                            builder = PathBuilder::stroke(px(1.5));
                            builder.move_to(pt);
                            any = true;
                        }
                        Some(_) => builder.line_to(pt),
                    }
                    prev_ts = Some(*ts);
                }
                if any {
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, rgb(color));
                    }
                }
            }
        },
    )
    .size_full()
}

/// `"<weekday-short> <day-of-month>"` for a day-start timestamp (UTC),
/// e.g. `Mon 9` / `lun 9`. Civil-date conversion (Hinnant's algorithm).
/// Weekday + day-of-month label in the host's local Windows timezone.
pub fn weekday_label_in_tz(day_start_unix: i64, lang: &str, utc_offset_secs: i32) -> String {
    let days = (day_start_unix + i64::from(utc_offset_secs)).div_euclid(86_400);
    let weekday = (days + 4).rem_euclid(7); // 0=Sun .. 6=Sat (1970-01-01 = Thu)
    let z = days + 719_468;
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let names: [&str; 7] = if lang == "es" {
        ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"]
    } else {
        ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
    };
    format!("{} {}", names[weekday as usize], day)
}

#[cfg(test)]
mod tests {
    use super::{nice_token_ceiling, weekday_label_in_tz};

    #[test]
    fn nice_token_ceiling_rounds_to_1_2_5_decades() {
        assert_eq!(nice_token_ceiling(0), 1.0);
        assert_eq!(nice_token_ceiling(1), 1.0);
        assert_eq!(nice_token_ceiling(1_200), 2_000.0);
        assert_eq!(nice_token_ceiling(3_400), 5_000.0);
        assert_eq!(nice_token_ceiling(73_074), 100_000.0);
        assert_eq!(nice_token_ceiling(481_773), 500_000.0);
    }

    #[test]
    fn weekday_label_uses_windows_local_date_not_utc_date() {
        // 2026-12-14T23:00:00Z is Tuesday 2026-12-15 00:00 in UTC+1.
        let local_midnight_utc1 = 1_797_289_200i64;
        assert_eq!(
            weekday_label_in_tz(local_midnight_utc1, "es", 3_600),
            "mar 15"
        );
        assert_eq!(
            weekday_label_in_tz(local_midnight_utc1, "en", 3_600),
            "Tue 15"
        );
        // 2026-12-14T05:00:00Z is Monday 2026-12-14 00:00 in UTC-5.
        let local_midnight_utc5 = 1_797_224_400i64;
        assert_eq!(
            weekday_label_in_tz(local_midnight_utc5, "es", -18_000),
            "lun 14"
        );
    }
}
