// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! The Fishcord icon, drawn in code so the tray, the window and the app bundle all match.
//!
//! A coloured disc with a white flame. The flame is a triangle from the apex down to the widest
//! point of a circle, closed by that circle's lower half; the SVG and the pixmap draw the same shape.

/// The disc colour while the proxy is up.
pub const ACTIVE: [u8; 3] = [0xF2, 0x6B, 0x3A];
/// The disc colour while it isn't.
pub const INACTIVE: [u8; 3] = [0x80, 0x84, 0x8E];

const FLAME_APEX: f32 = -0.58;
const FLAME_CY: f32 = 0.16;
const FLAME_R: f32 = 0.34;

fn in_flame(x: f32, y: f32) -> bool {
    if y >= FLAME_CY {
        return x * x + (y - FLAME_CY) * (y - FLAME_CY) <= FLAME_R * FLAME_R;
    }
    y >= FLAME_APEX && x.abs() <= FLAME_R * (y - FLAME_APEX) / (FLAME_CY - FLAME_APEX)
}

pub fn icon_svg() -> String {
    let [r, g, b] = ACTIVE;
    // Shape coordinates are in [-1, 1]; the viewBox maps that onto 0..128.
    let s = |v: f32| 64.0 + v * 64.0;
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 128 128\">\n\
         <circle cx=\"64\" cy=\"64\" r=\"60\" fill=\"#{r:02x}{g:02x}{b:02x}\"/>\n\
         <path fill=\"#fff\" d=\"M {ax} {ay} L {rx} {cy} A {rr} {rr} 0 0 1 {lx} {cy} Z\"/>\n\
         </svg>\n",
        ax = s(0.0),
        ay = s(FLAME_APEX),
        rx = s(FLAME_R),
        lx = s(-FLAME_R),
        cy = s(FLAME_CY),
        rr = FLAME_R * 64.0,
    )
}

/// ARGB32 (network byte order) square icon of `size` pixels, 4×4 supersampled.
pub fn icon_argb(size: u32, disc: [u8; 3]) -> Vec<u8> {
    const SS: u32 = 4;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    let disc_r = 60.0 / 64.0;
    for py in 0..size {
        for px in 0..size {
            let (mut in_disc, mut in_fl) = (0u32, 0u32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let x = ((px * SS + sx) as f32 + 0.5) / (size * SS) as f32 * 2.0 - 1.0;
                    let y = ((py * SS + sy) as f32 + 0.5) / (size * SS) as f32 * 2.0 - 1.0;
                    if x * x + y * y <= disc_r * disc_r {
                        in_disc += 1;
                        if in_flame(x, y) {
                            in_fl += 1;
                        }
                    }
                }
            }
            let n = (SS * SS) as f32;
            let a = in_disc as f32 / n;
            // Within the disc, blend the flame's white over the disc colour.
            let f = if in_disc == 0 {
                0.0
            } else {
                in_fl as f32 / in_disc as f32
            };
            // Straight (non-premultiplied) alpha, which is what SNI hosts expect.
            let ch = |c: u8| (c as f32 * (1.0 - f) + 255.0 * f).round() as u8;
            out.extend_from_slice(&[
                (a * 255.0).round() as u8,
                ch(disc[0]),
                ch(disc[1]),
                ch(disc[2]),
            ]);
        }
    }
    out
}

/// The same icon as RGBA, for window and menu bar icons.
pub fn icon_rgba(size: u32, disc: [u8; 3]) -> Vec<u8> {
    let mut px = icon_argb(size, disc);
    for p in px.as_chunks_mut::<4>().0 {
        p.rotate_left(1);
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_has_the_right_size_and_a_transparent_corner() {
        let px = icon_argb(22, ACTIVE);
        assert_eq!(px.len(), 22 * 22 * 4);
        assert_eq!(px[0], 0, "corner is transparent");
        let mid = ((11 * 22 + 11) * 4) as usize;
        assert_eq!(
            &px[mid..mid + 4],
            &[255, 255, 255, 255],
            "flame centre is white"
        );
    }

    #[test]
    fn rgba_moves_alpha_last() {
        let px = icon_rgba(22, ACTIVE);
        let left = ((11 * 22 + 2) * 4) as usize;
        assert_eq!(&px[left..left + 4], &[0xF2, 0x6B, 0x3A, 255]);
    }
}
