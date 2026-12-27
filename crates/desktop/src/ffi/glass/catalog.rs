//! A small glass reading lens for the empty catalog. The background contains
//! only the illustrated bindings below. Never use a private cover or a typed
//! query as an empty-state image.
use super::Image;
use super::optics::{mix, over, shoulder, smooth};
use std::sync::OnceLock;

const WIDTH: usize = 480;
const HEIGHT: usize = 288;
const SCALE: f32 = 3.;
type Ink = [f32; 3];
const PEARL: Ink = [249., 255., 244.];
const INK: Ink = [66., 47., 12.];

fn ridge(d: f32, width: f32) -> f32 {
    (1. - (d / width).powi(2)).max(0.).powi(2)
}

fn binding(pixel: &mut [u8], x: f32, y: f32, w: f32, h: f32, tint: Ink, scene: bool) {
    let (d, nx, ny) = shoulder(x, y, w, h, 2.5);
    if d < -2. {
        return;
    }
    let alpha = (d * SCALE + 0.5).clamp(0., 1.);
    if alpha < 1. {
        over(pixel, INK, 0.35 * smooth(1. + d / 2.) * (0.62 + ny * 0.34));
    }
    if alpha <= 0. {
        return;
    }
    let u = x / w;
    let v = y / h;
    let base = mix(tint, INK, 0.13 + 0.12 * v + 0.14 * u.max(0.));
    let mut color = mix(
        base,
        PEARL,
        0.07 + 0.18 * ridge(u + 0.53, 0.68) + 0.12 * (-v).max(0.),
    );
    if scene {
        // A landscape on the central board. The lens bends the horizon
        // and enlarges the sun and hillside as it passes over them.
        color = mix(
            [145., 86., 30.],
            [235., 201., 128.],
            smooth((v + 0.9) * 1.4),
        );
        let sun = ((x - 3.5).powi(2) + (y + 6.5).powi(2)).sqrt();
        color = mix(color, [154., 230., 255.], 0.25 * ridge(sun, 14.));
        color = mix(color, [196., 242., 255.], smooth((5.45 - sun) * 2.2));
        for (level, hue) in [[177., 158., 78.], [156., 118., 36.], [112., 71., 16.]]
            .into_iter()
            .enumerate()
        {
            let k = level as f32;
            let hill = 6.1 * k + 4. * (x * 0.172 + k * 2.2).sin() + 1.7 * (x * 0.31).cos();
            color = mix(color, hue, smooth(y - hill + 0.4));
        }
        let water = ridge(y - 17., 0.5) + ridge(y - 21., 0.45) + ridge(y - 23., 0.36);
        color = mix(color, [183., 219., 242.], 0.77 * water * ridge(x - 6., 11.));
        color = mix(color, INK, 0.22 * ridge(u + 0.86, 0.09));
    } else {
        let line = ridge(y.abs() - h + 6., 0.85) + 0.67 * ridge(y.abs() - h + 8.8, 0.62);
        color = mix(color, [151., 213., 250.], line * 0.85);
        let plate = shoulder(x, y + 4., w * 0.5, h * 0.33, 1.).0;
        if plate > 0. {
            color = mix(color, PEARL, 0.13 + 0.32 * ridge(plate, 0.5));
        }
    }
    let facing = (-0.58 * nx - 0.8 * ny + 1.) * 0.5;
    let bevel = (1. - d / 2.5).clamp(0., 1.);
    color = mix(color, INK, 0.44 * bevel * (1. - facing));
    color = mix(color, PEARL, (0.29 + 0.5 * facing) * bevel.powi(3));
    over(pixel, color, alpha);
}

fn stacks() -> &'static [u8] {
    static BACK: OnceLock<Vec<u8>> = OnceLock::new();
    BACK.get_or_init(|| {
        let mut data = vec![0; WIDTH * HEIGHT * 4];
        for (j, line) in data.chunks_exact_mut(WIDTH * 4).enumerate() {
            let y = (j as f32 + 0.5) / SCALE - 48.;
            for (i, p) in line.chunks_exact_mut(4).enumerate() {
                let x = (i as f32 + 0.5) / SCALE - 80.;
                over(
                    p,
                    [94., 58., 5.],
                    0.48 * ridge(x, 74.) * ridge(y - 32., 11.),
                );
                // The bottom of each book rests on the same shelf.
                for (left, w, h, slope, colour) in [
                    (-45., 6.8, 27., 0.22, [157., 105., 80.]),
                    (-31., 6.9, 32., 0.025, [139., 153., 0.]),
                    (-19., 5., 23.5, 0., [56., 151., 247.]),
                    (35., 6., 27., -0.22, [196., 123., 120.]),
                    (23., 6.4, 30., 0., [153., 155., 54.]),
                ] {
                    let z = y - 27.5;
                    let u = (x - left - z * slope) / (1. + slope * slope).sqrt();
                    let v = z * (1. + slope * slope).sqrt()
                        + u * slope.abs() * slope.signum()
                        + w * slope.abs()
                        + h;
                    binding(p, u, v, w, h, colour, false);
                }
                binding(p, x - 1., y + 2.5, 17.2, 30., [0.; 3], true);
                let (d, _, ny) = shoulder(x, y - 30.3, 63., 3., 3.);
                if d > -0.5 {
                    let edge = ridge(d, 1.4);
                    let ink = mix([147., 124., 35.], PEARL, 0.26 + 0.51 * edge - 0.21 * ny);
                    over(p, ink, (0.5 + d * SCALE).clamp(0., 1.) * 0.96);
                }
            }
        }
        data
    })
}

// A rounded, brushed-metal handle, including a short collar at the rim.
fn handle(pixel: &mut [u8], x: f32, y: f32, dark: bool) {
    let u = x * 0.735 + y * 0.678;
    let v = y * 0.735 - x * 0.678;
    let (d, _, _) = shoulder(u - 40., v, 15., 4.8, 4.65);
    if d < -3. {
        return;
    }
    let shine = ridge(v + 2.4, 1.6);
    let edge = ridge(d - 0.4, 0.93);
    let foot = if dark {
        [165., 219., 142.]
    } else {
        [113., 104., 4.]
    };
    let color = if u < 34. {
        mix([104., 85., 39.], PEARL, 0.75 * ridge(v + 1.2, 2.9))
    } else {
        mix(foot, INK, 0.67 * smooth((v + 1.) * 0.37))
    };
    let color = mix(
        color,
        PEARL,
        (0.56 * shine + 0.47 * edge + 0.43 * ridge(u - 35., 0.8)).min(1.),
    );
    over(pixel, INK, 0.23 * ridge(d, 3.));
    over(pixel, color, (0.5 + d * SCALE).clamp(0., 1.));
}

/// Follow a shallow figure eight across the spines. A full cycle starts
/// and ends at the resting pose so the native view can stop on that frame.
#[unsafe(no_mangle)]
extern "C" fn aud_glass_searching(elapsed: f32, dark: u32) -> *mut Image {
    if !elapsed.is_finite() {
        return std::ptr::null_mut();
    }
    let t = elapsed.rem_euclid(2.6) * (std::f32::consts::TAU / 2.6);
    aud_glass_catalog(-t.sin() * 0.96, (2. * t).sin() * 0.64, dark)
}

#[unsafe(no_mangle)]
extern "C" fn aud_glass_catalog(x: f32, y: f32, dark: u32) -> *mut Image {
    if !x.is_finite() || !y.is_finite() {
        return std::ptr::null_mut();
    }
    let night = dark != 0;
    let source = stacks();
    let mut pixels = source.to_vec();
    let cx = 11. + x.clamp(-1., 1.) * 18.;
    let cy = -6. + y.clamp(-1., 1.) * 8.;
    let paper = if night {
        [86., 61., 19.]
    } else {
        [249., 249., 207.]
    };
    for (j, line) in pixels.chunks_exact_mut(WIDTH * 4).enumerate() {
        let y = (j as f32 + 0.5) / SCALE - 48. - cy;
        for (i, p) in line.chunks_exact_mut(4).enumerate() {
            let x = (i as f32 + 0.5) / SCALE - 80. - cx;
            if !(-37.0..=46.).contains(&x) || !(-34.0..=43.).contains(&y) {
                continue;
            }
            handle(p, x, y, night);
            let r = (x * x + y * y).sqrt();
            if r > 36. {
                continue;
            }
            if r > 28.9 {
                let shadow = 0.35 * ridge(r - 29., 6.) * (0.6 + 0.4 * y / r);
                over(p, INK, shadow);
                if r > 29.3 {
                    continue;
                }
            }
            let angle = x * 0.028 - y * 0.019;
            let side = (-0.45 * x - 0.89 * y) / r.max(0.01);
            let rr = r / 25.;
            let sample = 0.64 + 0.16 * rr.powi(2) + 0.11 * rr.powi(8);
            let dx = sample * x + cx;
            let dy = sample * y + cy;
            let col = ((80. + dx) * SCALE).clamp(0., (WIDTH - 1) as f32) as usize;
            let row = ((48. + dy) * SCALE).clamp(0., (HEIGHT - 1) as f32) as usize;
            let src = &source[(row * WIDTH + col) * 4..];
            let a = src[3] as f32 / 255.;
            let refracted = std::array::from_fn(|k| src[k] as f32 + paper[k] * (1. - a));
            let glaze = ridge(y + 17. - x * x * 0.018, 4.) * ridge(x + 9., 14.);
            let color = mix(
                refracted,
                PEARL,
                (0.055 + glaze * 0.46 + 0.20 * ridge(angle - 0.63, 0.25)).min(1.),
            );
            let color = mix(color, INK, 0.41 * ridge(r - 24., 3.5));
            let steel = if night {
                [185., 235., 127.]
            } else {
                [126., 120., 5.]
            };
            let rim = mix(
                steel,
                INK,
                (0.29 - 0.23 * side + 0.37 * ridge(r - 26., 0.82)).min(1.),
            );
            let sheen = 0.89 * ridge(r - 28.6, 0.74)
                + 0.83 * ridge(r - 25., 0.68)
                + 0.84 * side.abs().powi(12) * ridge(r - 27., 2.);
            let rim = mix(rim, PEARL, sheen.min(1.));
            let color = mix(color, rim, smooth((r - 24.4) * 2.7));
            over(p, color, (0.5 + (29. - r) * SCALE).clamp(0., 1.));
        }
    }
    Box::into_raw(Box::new(Image(pixels)))
}

// A translucent pool cast by the selected cover into the shelf controls.
// The parent draws the clear glass below this, keeping the rim and text
// independent of artwork. The right edge fades out before the page keys.
#[unsafe(no_mangle)]
extern "C" fn aud_glass_catalog_reflection(cover: Option<&super::Scene>, dark: u32) -> *mut Image {
    const W: usize = 640;
    const H: usize = 120;
    let Some(cover) = cover else {
        return std::ptr::null_mut();
    };
    let night = dark != 0;
    let mut pixels = vec![0; W * H * 4];
    for (j, line) in pixels.chunks_exact_mut(W * 4).enumerate() {
        let y = (j as f32 + 0.5) * 0.5;
        let v = y / 60.;
        for (i, p) in line.chunks_exact_mut(4).enumerate() {
            let x = (i as f32 + 0.5) * 0.5;
            let u = x / 320.;
            let (d, _, _) = shoulder(x - 160., y - 30., 160., 30., 20.);
            if d < 0.5 {
                continue;
            }
            let fold = v - 0.61 + 2.4 * (u - 0.28).powi(2);
            let band = ridge(fold, 0.39);
            let caustic = ridge(fold - 0.13, 0.04) + 0.6 * ridge(fold + 0.32, 0.016);
            let t = cover
                .frost
                .sample(0.06 + 0.91 * u, 0.12 + 0.69 * v + 0.2 * band);
            let brightness = t[0] * 0.072 + t[1] * 0.715 + t[2] * 0.213;
            // Map coloured light into the contrast range of this window.
            let pure = t.map(|c| (c - brightness) * 1.45 + if night { 55. } else { 204. });
            let field = pure.map(|c| c.clamp(0., 255.));
            let ink = mix(
                field,
                PEARL,
                (0.09 * band + 0.53 * caustic) * if night { 0.40 } else { 1. },
            );
            let edge = smooth((d - 0.4) * 0.45);
            let reach = (1. - u).powi(2);
            let alpha = edge * reach * (0.52 + 0.34 * band + 0.09 * v);
            over(p, ink, alpha);
        }
    }
    Box::into_raw(Box::new(Image(pixels)))
}
