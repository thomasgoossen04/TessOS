//! Fast single-pass CPU-rasterized time-series graphs for Performance charts and thumbnails.

use g1::ui::{Color, Image};

/// Visual parameters for a time-series chart, taken from the active `UicTheme`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ChartStyle {
    pub width: u32,
    pub height: u32,
    pub background: Color,
    pub grid: Color,
    pub primary: Color,
    pub secondary: Option<Color>,
    /// Number of horizontal and vertical grid divisions (0 hides grid lines).
    pub grid_rows: u32,
    pub grid_cols: u32,
    /// Stroke thickness in pixels.
    pub stroke: f32,
}

/// Renders one or two time-series (`0.0..=max_val`) into an RGBA8 [`Image`] with a translucent
/// area fill, antialiased stroke and optional grid lines.
pub(crate) fn render_chart(
    primary: &[f32],
    secondary: Option<&[f32]>,
    max_val: f32,
    style: ChartStyle,
) -> Image {
    let w = style.width.max(4) as usize;
    let h = style.height.max(4) as usize;
    let mut buf = vec![0u8; w * h * 4];
    let bg = to_rgba8(style.background);
    for px in buf.as_chunks_mut::<4>().0 {
        px.copy_from_slice(&bg);
    }

    if style.grid_rows > 1 {
        let grid = style.grid.with_alpha(style.grid.a * 0.55);
        for r in 1..style.grid_rows {
            let y = ((r as f32 / style.grid_rows as f32) * (h - 1) as f32).round() as usize;
            if y < h {
                for x in 0..w {
                    blend_pixel(&mut buf, w, x, y, grid, 1.0);
                }
            }
        }
    }
    if style.grid_cols > 1 {
        let grid = style.grid.with_alpha(style.grid.a * 0.45);
        for c in 1..style.grid_cols {
            let x = ((c as f32 / style.grid_cols as f32) * (w - 1) as f32).round() as usize;
            if x < w {
                for y in 0..h {
                    blend_pixel(&mut buf, w, x, y, grid, 1.0);
                }
            }
        }
    }

    let ceiling = max_val.max(1e-4);

    if let (Some(sec), Some(sec_color)) = (secondary, style.secondary) {
        draw_series_fast(
            &mut buf,
            w,
            h,
            sec,
            ceiling,
            sec_color,
            style.stroke * 0.85,
            0.14,
        );
    }

    draw_series_fast(
        &mut buf,
        w,
        h,
        primary,
        ceiling,
        style.primary,
        style.stroke,
        0.24,
    );

    Image::from_rgba(w as u32, h as u32, buf)
}

#[allow(clippy::too_many_arguments)]
fn draw_series_fast(
    buf: &mut [u8],
    w: usize,
    h: usize,
    values: &[f32],
    ceiling: f32,
    color: Color,
    stroke: f32,
    fill_alpha: f32,
) {
    if values.len() < 2 {
        return;
    }
    let pad_top = 3.0_f32;
    let pad_bottom = 2.0_f32;
    let usable_h = (h as f32 - pad_top - pad_bottom).max(1.0);
    let last_idx = (values.len() - 1) as f32;
    let inv_w = 1.0 / (w - 1).max(1) as f32;

    // Sample Y per column once.
    let mut col_y = vec![0.0_f32; w];
    for (x, slot) in col_y.iter_mut().enumerate() {
        let f_idx = (x as f32 * inv_w) * last_idx;
        let i0 = (f_idx.floor() as usize).min(values.len() - 1);
        let i1 = (i0 + 1).min(values.len() - 1);
        let frac = f_idx - i0 as f32;
        let v = (values[i0] * (1.0 - frac) + values[i1] * frac).clamp(0.0, ceiling);
        *slot = pad_top + (1.0 - v / ceiling) * usable_h;
    }

    // Single-pass column renderer: translucent gradient fill + slope-compensated AA stroke.
    let half_w = (stroke * 0.5).max(0.6);
    for x in 0..w {
        let yf = col_y[x];
        let prev_y = if x > 0 { col_y[x - 1] } else { yf };
        let next_y = if x + 1 < w { col_y[x + 1] } else { yf };
        let dy = (next_y - prev_y) * 0.5;
        let slope_scale = (1.0 + dy * dy).sqrt().min(6.0);
        let band = half_w * slope_scale;

        let y_min = (yf - band - 1.0).floor().max(0.0) as usize;
        let y_stroke_max = (yf + band + 1.0).ceil().min((h - 1) as f32) as usize;

        for y in y_min..h {
            let fy = y as f32;
            // Area fill below the curve.
            if fy >= yf - 0.5 {
                let depth = ((fy - yf).max(0.0) / usable_h).clamp(0.0, 1.0);
                let alpha = fill_alpha * (1.0 - depth * 0.65);
                let cov = (fy - yf + 0.5).clamp(0.0, 1.0);
                blend_pixel(buf, w, x, y, color.with_alpha(alpha), cov);
            }
            // Antialiased stroke near the curve.
            if y <= y_stroke_max {
                let dist = (fy - yf).abs() / slope_scale;
                let cov = (half_w + 0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    blend_pixel(buf, w, x, y, color, cov);
                }
            }
        }
    }
}

fn to_rgba8(c: Color) -> [u8; 4] {
    [
        (c.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.b.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.a.clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

fn blend_pixel(buf: &mut [u8], w: usize, x: usize, y: usize, color: Color, coverage: f32) {
    let sa = (color.a * coverage).clamp(0.0, 1.0);
    if sa <= 0.001 {
        return;
    }
    let idx = (y * w + x) * 4;
    let dr = buf[idx] as f32 / 255.0;
    let dg = buf[idx + 1] as f32 / 255.0;
    let db = buf[idx + 2] as f32 / 255.0;
    let da = buf[idx + 3] as f32 / 255.0;

    let out_a = sa + da * (1.0 - sa);
    if out_a <= 1e-5 {
        return;
    }
    let inv = 1.0 - sa;
    let out_r = (color.r * sa + dr * da * inv) / out_a;
    let out_g = (color.g * sa + dg * da * inv) / out_a;
    let out_b = (color.b * sa + db * da * inv) / out_a;

    buf[idx] = (out_r.clamp(0.0, 1.0) * 255.0).round() as u8;
    buf[idx + 1] = (out_g.clamp(0.0, 1.0) * 255.0).round() as u8;
    buf[idx + 2] = (out_b.clamp(0.0, 1.0) * 255.0).round() as u8;
    buf[idx + 3] = (out_a.clamp(0.0, 1.0) * 255.0).round() as u8;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_chart_with_expected_dimensions_and_lit_stroke() {
        let style = ChartStyle {
            width: 120,
            height: 60,
            background: Color::rgba(0.0, 0.0, 0.0, 1.0),
            grid: Color::rgba(0.3, 0.3, 0.3, 0.5),
            primary: Color::rgba(0.2, 0.6, 1.0, 1.0),
            secondary: Some(Color::rgba(1.0, 0.5, 0.2, 1.0)),
            grid_rows: 4,
            grid_cols: 6,
            stroke: 1.8,
        };
        let img = render_chart(
            &[10.0, 30.0, 50.0, 80.0, 60.0],
            Some(&[5.0, 15.0, 25.0, 40.0, 30.0]),
            100.0,
            style,
        );
        assert_eq!(img.width(), 120);
        assert_eq!(img.height(), 60);
        let non_black = img
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] > 0 || px[1] > 0 || px[2] > 0)
            .count();
        assert!(non_black > 100, "expected chart pixels to be drawn");
    }
}
