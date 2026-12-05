//! The application crest: one geometry and one colour set shared by the sidebar logo
//! (`ui::theme::paint_brand_crest`), the window/taskbar icon (`main.rs`) and the `.exe` icon
//! resource (`build.rs`, which includes this file by path, so it must stay dependency-free).
//!
//! Colours are the Ice-Azure Light palette (the default theme) with the "live" status dot; a
//! test in `ui::theme` checks they still equal the palette constants.

/// Edge length of the crest in logical points (the sidebar draws it at this size).
pub const CREST_SIZE: f32 = 34.0;
/// Corner radius of the outer card.
pub const CREST_CORNER: f32 = 10.0;
/// Width of the outer border, drawn inside the card.
pub const CREST_BORDER: f32 = 1.4;
/// Inset of the tinted inner square from the card edge, and its corner radius.
pub const CREST_INSET: f32 = 3.8;
pub const CREST_INSET_CORNER: f32 = 7.0;
/// Half-diagonal of the centre diamond, and the width of its rim (centred on the edge).
pub const CREST_DIAMOND_R: f32 = 7.2;
pub const CREST_DIAMOND_RIM: f32 = 1.2;
/// Radius of the pinhole in the diamond centre.
pub const CREST_PIN_R: f32 = 2.2;
/// Status dot: distance of its centre from the bottom-right corner, halo radius, dot radius.
pub const CREST_DOT_OFFSET: f32 = 4.2;
pub const CREST_DOT_HALO_R: f32 = 4.4;
pub const CREST_DOT_R: f32 = 2.9;

/// Card fill (`BG_CARD`).
pub const CREST_CARD_RGB: [u8; 3] = [242, 248, 255];
/// Outer border (`BORDER_STRONG`).
pub const CREST_BORDER_RGB: [u8; 3] = [56, 114, 204];
/// Inner tint colour and its alpha in the light theme.
pub const CREST_INSET_RGB: [u8; 3] = [56, 128, 246];
pub const CREST_INSET_ALPHA_LIGHT: u8 = 38;
pub const CREST_INSET_ALPHA_DARK: u8 = 52;
/// Diamond fill (`ACCENT_GOLD_METALLIC`) and rim (`ACCENT_GOLD`).
pub const CREST_DIAMOND_RGB: [u8; 3] = [56, 128, 246];
pub const CREST_DIAMOND_RIM_RGB: [u8; 3] = [24, 90, 219];
/// Status dot when the live feed is connected (`ACCENT_EMERALD`).
pub const CREST_STATUS_RGB: [u8; 3] = [10, 135, 100];

/// Renders the crest into a `side x side` RGBA8 buffer with 4x4 supersampling.
pub fn render_crest_rgba(side: u32) -> Vec<u8> {
    let n = side.max(16) as usize;
    let mut out = vec![0u8; n * n * 4];
    let inv = CREST_SIZE / n as f32;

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
                    if let Some([r, g, b]) = sample_crest(ux, uy) {
                        r_acc += r as f32;
                        g_acc += g as f32;
                        b_acc += b as f32;
                        a_acc += 1.0;
                    }
                }
            }

            let idx = (py * n + px) * 4;
            if a_acc > 0.0 {
                out[idx] = (r_acc / a_acc).round() as u8;
                out[idx + 1] = (g_acc / a_acc).round() as u8;
                out[idx + 2] = (b_acc / a_acc).round() as u8;
                out[idx + 3] = ((a_acc / 16.0) * 255.0).round() as u8;
            }
        }
    }

    out
}

/// Colour at one point of the crest in `CREST_SIZE` coordinates; `None` outside the card.
/// Layer order and geometry follow `ui::theme::paint_brand_crest`.
fn sample_crest(x: f32, y: f32) -> Option<[u8; 3]> {
    let half = CREST_SIZE / 2.0;
    let (dx, dy) = (x - half, y - half);

    // The status dot and its halo are painted last and may overhang the rounded corner.
    let dot_c = CREST_SIZE - CREST_DOT_OFFSET;
    let dot_r = (x - dot_c).hypot(y - dot_c);
    if dot_r <= CREST_DOT_R {
        return Some(CREST_STATUS_RGB);
    }
    if dot_r <= CREST_DOT_HALO_R {
        return Some(CREST_CARD_RGB);
    }

    let outer_d = sd_rounded_box(dx, dy, half, half, CREST_CORNER);
    if outer_d > 0.0 {
        return None;
    }
    let mut rgb = CREST_CARD_RGB;

    let inset_half = half - CREST_INSET;
    if sd_rounded_box(dx, dy, inset_half, inset_half, CREST_INSET_CORNER) <= 0.0 {
        rgb = egui_blend_over(rgb, CREST_INSET_RGB, CREST_INSET_ALPHA_LIGHT);
    }

    // Border is painted after the fills, inside the card edge.
    if outer_d > -CREST_BORDER {
        rgb = CREST_BORDER_RGB;
    }

    // Diamond |dx| + |dy| <= r; the rim straddles the edge (perpendicular half-width rim/2).
    let edge_dist = ((dx.abs() + dy.abs()) - CREST_DIAMOND_R) / std::f32::consts::SQRT_2;
    if edge_dist.abs() <= CREST_DIAMOND_RIM / 2.0 {
        rgb = CREST_DIAMOND_RIM_RGB;
    } else if edge_dist < 0.0 {
        rgb = CREST_DIAMOND_RGB;
    }

    if dx.hypot(dy) <= CREST_PIN_R {
        rgb = CREST_CARD_RGB;
    }

    Some(rgb)
}

fn sd_rounded_box(px: f32, py: f32, bx: f32, by: f32, r: f32) -> f32 {
    let qx = px.abs() - (bx - r);
    let qy = py.abs() - (by - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

/// Paints `src` with unmultiplied `alpha` over opaque `dst` the way egui does it:
/// `Color32::from_rgba_unmultiplied` premultiplies in linear light, and the painter then adds
/// `src_premultiplied + dst * (1 - a)` in sRGB space. For the light-theme inset this gives
/// (224, 255, 255), which is what the sidebar crest shows on screen.
fn egui_blend_over(dst: [u8; 3], src: [u8; 3], alpha: u8) -> [u8; 3] {
    let a = alpha as f32 / 255.0;
    let mut out = [0u8; 3];
    for i in 0..3 {
        let premul = linear_to_srgb(srgb_to_linear(src[i] as f32 / 255.0) * a) * 255.0;
        out[i] = (premul.round() + dst[i] as f32 * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
    }
    out
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(l: f32) -> f32 {
    if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(buf: &[u8], side: usize, x: usize, y: usize) -> [u8; 4] {
        let i = (y * side + x) * 4;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    }

    #[test]
    fn test_rendered_crest_layers_match_sidebar_layout() {
        let side = 340; // 10 px per crest point
        let buf = render_crest_rgba(side as u32);
        let at = |x: f32, y: f32| px(&buf, side, (x * 10.0) as usize, (y * 10.0) as usize);
        let rgba = |c: [u8; 3]| [c[0], c[1], c[2], 255];
        assert_eq!(at(0.3, 0.3)[3], 0, "rounded corner is transparent");
        assert_eq!(at(17.0, 17.0), rgba(CREST_CARD_RGB), "pinhole");
        assert_eq!(at(17.0, 13.0), rgba(CREST_DIAMOND_RGB), "diamond fill");
        assert_eq!(at(17.0, 0.5), rgba(CREST_BORDER_RGB), "outer border");
        assert_eq!(at(29.8, 29.8), rgba(CREST_STATUS_RGB), "live status dot");
        // Measured on the running app's sidebar crest (Ice-Azure Light), 2026-12-05.
        assert_eq!(at(6.0, 17.0), [224, 255, 255, 255], "tinted inset as egui draws it");
    }
}
