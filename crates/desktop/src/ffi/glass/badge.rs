//! Coloured glass underneath an existing, monochrome settings icon.
//! The native icon and the accessibility label are never rasterized here.
use super::Image;
use super::optics::{mix, over, shoulder};

const SIDE: usize = 120;

// Top and bottom colours, in BGRA channel order. Keep a dark enough centre
// for a white, single-stroke glyph in either appearance.
const INKS: [[[f32; 3]; 2]; 7] = [
    [[156., 174., 10.], [120., 111., 0.]],  // lagoon
    [[245., 124., 131.], [188., 72., 98.]], // iris
    [[245., 166., 27.], [206., 92., 9.]],   // blue
    [[57., 144., 246.], [56., 82., 211.]],  // orange
    [[156., 95., 232.], [112., 49., 191.]], // rose
    [[133., 166., 70.], [89., 113., 6.]],   // leaf
    [[172., 136., 99.], [123., 81., 52.]],  // slate
];

#[unsafe(no_mangle)]
extern "C" fn aud_glass_badge(index: u32) -> *mut Image {
    let Some(&[upper, lower]) = INKS.get(index as usize) else {
        return std::ptr::null_mut();
    };
    let mut pixels = vec![0; SIDE * SIDE * 4];
    for (j, line) in pixels.chunks_exact_mut(SIDE * 4).enumerate() {
        let y = (j as f32 + 0.5) / 3. - 19.;
        for (i, out) in line.chunks_exact_mut(4).enumerate() {
            let x = (i as f32 + 0.5) / 3. - 20.;
            let (d, nx, ny) = shoulder(x, y, 17.75, 17.75, 10.3);
            let margin = (0.5 + 3. * d).clamp(0., 1.);
            if margin < 1. {
                let k = (1. + d / (2. + ny)).clamp(0., 1.);
                over(out, lower, k * k * (0.21 + 0.16 * ny));
            }
            if margin == 0. {
                continue;
            }
            let height = (0.52 + (y + 0.22 * x) / 31.).clamp(0., 1.);
            let ink = mix(upper, lower, height);
            let bevel = (1. - d * 0.24).clamp(0., 1.);
            let side = (-0.59 * nx - 0.81 * ny).abs();
            let top = ((-y - 7.) / 11.).clamp(0., 1.);
            let arc = (1. - 0.66 * (y + 13. - 0.018 * x * x).abs()).max(0.);
            let gleam = 0.19 * top.powi(2)
                + 0.13 * top * arc
                + bevel.powi(6) * (0.17 + 0.65 * side.powi(5));
            let internal = bevel.powi(2) * (1. - bevel) * (1.2 + 0.5 * ny);
            let body = mix(ink, [44., 23., 8.], internal);
            let foot = (1. - ((y - 14.) + x * x * 0.009).abs() * 0.6).max(0.);
            let face = mix(body, [255.; 3], (gleam + 0.16 * foot.powi(2)).min(0.9));
            over(out, face, margin);
        }
    }
    Box::into_raw(Box::new(Image(pixels)))
}

// Small, stationary pictograms for the sound picker. Each profile suggests
// the preset's purpose (low end, voice, room, echo). They are deliberately
// independent of the transport's live output meter and of the audio worker.
#[unsafe(no_mangle)]
extern "C" fn aud_glass_sound_mark(index: u32, dark: u32) -> *mut Image {
    const SHAPES: [[u8; 7]; crate::audio::sound::PRESETS.len()] = [
        [5, 5, 5, 5, 5, 5, 5],
        [12, 16, 13, 9, 7, 5, 4],
        [4, 6, 11, 16, 13, 7, 5],
        [8, 10, 9, 10, 9, 10, 8],
        [2, 3, 12, 14, 7, 3, 2],
        [8, 12, 10, 6, 5, 4, 3],
        [3, 5, 9, 17, 9, 5, 3],
        [4, 5, 7, 8, 12, 16, 13],
        [7, 10, 16, 12, 8, 5, 5],
        [14, 10, 6, 4, 6, 10, 14],
        [6, 11, 6, 16, 11, 7, 4],
        [3, 15, 8, 4, 11, 6, 3],
        [16, 4, 11, 3, 7, 2, 4],
        [14, 6, 4, 9, 16, 7, 3],
    ];
    let Some(levels) = SHAPES.get(index as usize) else {
        return std::ptr::null_mut();
    };
    let palette = match index {
        1 | 8 | 13 => 3,
        5 | 10..=12 => 1,
        3 | 4 | 7 | 9 => 2,
        _ => 0,
    };
    let [upper, lower] = INKS[palette];
    let mut data = vec![0; 96 * 60 * 4];
    for (j, row) in data.chunks_exact_mut(96 * 4).enumerate() {
        let y = (j as f32 + 0.5) / 3. - 10.;
        let pigment = mix(upper, lower, (0.5 + 0.065 * y).clamp(0., 1.));
        let colour = if dark == 0 {
            pigment
        } else {
            mix(pigment, [254., 255., 235.], 0.46)
        };
        for (i, p) in row.chunks_exact_mut(4).enumerate() {
            let x = (i as f32 + 0.5) / 3.;
            let k = ((x - 2.) / 4.).floor().clamp(0., 6.) as usize;
            let local = x - 4. - 4. * k as f32;
            let d = local.hypot((y.abs() - levels[k] as f32 / 2. + 1.21).max(0.));
            over(p, colour, ((1.24 - d) * 3. + 0.5).clamp(0., 1.));
        }
    }
    Box::into_raw(Box::new(Image(data)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badges_are_bounded_and_leave_a_quiet_centre_for_the_glyph() {
        for ink in 0..INKS.len() as u32 {
            let raw = aud_glass_badge(ink);
            assert!(!raw.is_null());
            let badge = unsafe { Box::from_raw(raw) };
            assert_eq!(badge.0.len(), SIDE * SIDE * 4);
            assert_eq!(badge.0[3], 0);
            assert!(
                badge
                    .0
                    .chunks_exact(4)
                    .all(|p| p[..3].iter().all(|v| *v <= p[3]))
            );
            let start = (SIDE / 2 * SIDE + SIDE / 2) * 4;
            let p = &badge.0[start..start + 4];
            assert_eq!(p[3], 255);
            assert!(
                0.072 * f32::from(p[0]) + 0.715 * f32::from(p[1]) + 0.213 * f32::from(p[2]) < 144.
            );
        }
        assert!(aud_glass_badge(u32::MAX).is_null());
    }
}
