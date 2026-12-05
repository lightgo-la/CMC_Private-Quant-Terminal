//! Shared vector rasterizer for the application crest icon (used by both the runtime window
//! viewport and `build.rs` when embedding the Windows `.exe` icon resource).

/// Renders the terminal crest icon into a `side x side` RGBA8 buffer with 4x4 supersampling.
/// Matches the in-window sidebar crest (`ui::theme::paint_app_crest`): rounded sapphire frame,
/// inner azure inset, faceted center diamond with pinhole, and bottom-right live status dot.
pub fn render_crest_rgba(side: u32) -> Vec<u8> {
    let n = side.max(16) as usize;
    let mut out = vec![0u8; n * n * 4];
    let inv = 34.0_f32 / n as f32;

    for py in 0..n {
        for px in 0..n {
            let mut r_acc = 0.0_f32;
            let mut g_acc = 0.0_f32;
            let mut b_acc = 0.0_f32;
            let mut a_acc = 0.0_f32;

            for sy in 0..4 {
                for sx in 0..4 {
                    let ux = (px as f32 + (sx as f32 + 0.5) * 0.25) * inv;
                    let uy = (py as f32 + (sy as f32 + 0.5) * 0.25) * inv;
                    let [r, g, b, a] = sample_crest_34(ux, uy);
                    let af = a as f32 / 255.0;
                    r_acc += r as f32 * af;
                    g_acc += g as f32 * af;
                    b_acc += b as f32 * af;
                    a_acc += af;
                }
            }

            let idx = (py * n + px) * 4;
            if a_acc > 1e-4 {
                let inv_a = 1.0 / a_acc;
                out[idx] = (r_acc * inv_a).round().clamp(0.0, 255.0) as u8;
                out[idx + 1] = (g_acc * inv_a).round().clamp(0.0, 255.0) as u8;
                out[idx + 2] = (b_acc * inv_a).round().clamp(0.0, 255.0) as u8;
                out[idx + 3] = ((a_acc / 16.0) * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    out
}

/// Evaluates one point in the `34x34` canonical crest coordinate space.
fn sample_crest_34(x: f32, y: f32) -> [u8; 4] {
    let cx = 17.0_f32;
    let cy = 17.0_f32;

    // Outer rounded square `[0.8 .. 33.2]`, corner radius `9.6`
    let outer_d = sd_rounded_box(x - cx, y - cy, 16.2, 16.2, 9.6);
    if outer_d > 0.0 {
        return [0, 0, 0, 0];
    }

    // Subtle vertical card gradient + crisp sapphire border (`1.45` units thick)
    let t_y = (y / 34.0).clamp(0.0, 1.0);
    let card_bg = lerp_rgb([23, 43, 78], [13, 25, 47], t_y);
    let mut rgb = if outer_d > -1.45 {
        [62, 134, 242]
    } else {
        card_bg
    };

    // Inner rounded square inset (`shrink 4.0`, corner radius `6.8`)
    let inner_d = sd_rounded_box(x - cx, y - cy, 12.2, 12.2, 6.8);
    if inner_d <= 0.0 {
        rgb = if inner_d > -0.9 {
            lerp_rgb(rgb, [58, 128, 238], 0.55)
        } else {
            lerp_rgb(rgb, [46, 114, 232], 0.34)
        };
    }

    // Center rotated diamond (`|dx| + |dy| <= 7.6`) with bright rim and center pinhole
    let manhattan = (x - cx).abs() + (y - cy).abs();
    if manhattan <= 7.6 {
        let facet = (((x - cx) + (y - cy)) / 15.2 + 0.5).clamp(0.0, 1.0);
        let fill = lerp_rgb([126, 196, 255], [42, 122, 246], facet);
        rgb = if manhattan >= 6.45 {
            [188, 226, 255]
        } else {
            fill
        };
    }

    let center_r = (x - cx).hypot(y - cy);
    if center_r <= 2.25 {
        rgb = card_bg;
    }

    // Live status dot at bottom-right (`29.2, 29.2`) with dark halo ring
    let dot_r = (x - 29.2).hypot(y - 29.2);
    if dot_r <= 3.1 {
        rgb = [18, 198, 130];
    } else if dot_r <= 4.55 {
        rgb = [14, 27, 50];
    }

    [rgb[0], rgb[1], rgb[2], 255]
}

fn sd_rounded_box(px: f32, py: f32, bx: f32, by: f32, r: f32) -> f32 {
    let qx = px.abs() - (bx - r);
    let qy = py.abs() - (by - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

fn lerp_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    [
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t).round() as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t).round() as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t).round() as u8,
    ]
}
