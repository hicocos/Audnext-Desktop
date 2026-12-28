//! A pocket edition and a glass download seal. The landscape is generated
//! once. The moving lens only samples the small area it actually covers.
use super::{
    Image,
    optics::{mix, over, shoulder, smooth},
};
use std::f32::consts::TAU;
use std::sync::OnceLock;

const WIDTH: usize = 240;
const HEIGHT: usize = 192;
const S: f32 = 2.;
type Ink = [f32; 3];
const WHITE: Ink = [251., 255., 250.];
const GOLD: Ink = [159., 225., 255.];
const INK: Ink = [68., 43., 9.];

fn gleam(d: f32, w: f32) -> f32 {
    (1. - (d / w).powi(2)).max(0.).powi(2)
}
fn landscape(u: f32, v: f32) -> Ink {
    let mut color = mix([94., 60., 10.], [210., 198., 86.], smooth((v + 32.) / 51.));
    let r = ((u - 4.).powi(2) + (v + 11.).powi(2)).sqrt();
    color = mix(color, GOLD, 0.34 * gleam(r, 23.));
    color = mix(color, [194., 237., 255.], smooth((9.2 - r) * 2.));
    for &(x, y) in &[(-9., -21.), (-14., -5.), (15., -24.), (17., -5.)] {
        color = mix(color, WHITE, gleam(u - x, 1.12) * gleam(v - y, 1.12));
    }
    let hill = |center: f32| (u - center).abs();
    for (height, ink) in [
        (0.55 * hill(15.) - 5., [176., 173., 80.]),
        (0.61 * hill(-10.) - 2., [158., 138., 18.]),
        (0.43 * hill(5.) + 5., [138., 97., 9.]),
        (0.35 * hill(-17.) + 4., [100., 70., 5.]),
    ] {
        color = mix(color, ink, smooth((v - height) * 1.5));
    }
    color = mix(color, [145., 151., 51.], smooth(v - 11.));
    for &(x, y, len) in &[
        (3., 13., 8.),
        (3., 14.7, 5.),
        (1., 17., 7.),
        (2., 20., 4.),
        (4., 21.5, 8.),
    ] {
        color = mix(color, GOLD, gleam(v - y, 0.78) * gleam(u - x, len) * 0.8)
    }
    for (x, base, h) in [
        (-15., 24., 26.),
        (-7., 26., 19.),
        (-1., 28., 14.),
        (20., 20., 27.),
    ] {
        let top = base - h;
        for f in [0.33, 0.66, 1.] {
            let b = top + h * f;
            let edge = ((v - top - h * (f - 0.44).max(0_f32)) * 0.39 - hill(x)).min(b - v);
            color = mix(color, INK, smooth(edge * 2.));
        }
    }
    if v > 23. && v > 23. + 0.18 * u {
        color = INK;
    }
    color
}
fn print() -> &'static [u8] {
    static SCENE: OnceLock<Vec<u8>> = OnceLock::new();
    SCENE.get_or_init(|| {
        let mut data = vec![0; WIDTH * HEIGHT * 4];
        for (j, line) in data.chunks_exact_mut(WIDTH * 4).enumerate() {
            let y = (j as f32 + 0.5) / S - 48.;
            for (i, p) in line.chunks_exact_mut(4).enumerate() {
                let x = (i as f32 + 0.5) / S - 60.;
                over(p, INK, 0.31 * gleam(y - 37., 7.) * gleam(x + 2., 54.));
                // Tilted rear binding, page edges and the painted front board.
                for (index, tilt) in [0.13_f32, -0.13].into_iter().enumerate() {
                    let dx = x + 12. - index as f32 * 5.;
                    let u = dx * 0.991 + y * tilt;
                    let v = y * 0.991 - dx * tilt + 3.;
                    let (d, nx, ny) = shoulder(u, v, 27., 34., 5.);
                    if d < -6. {
                        continue;
                    }
                    over(p, INK, 0.43 * smooth(1. + d / 5.) * (0.8 + 0.2 * ny));
                    if d < -0.4 {
                        continue;
                    }
                    let paper = if index == 0 {
                        [83., 150., 225.]
                    } else {
                        [91., 91., 8.]
                    };
                    let mut c = if index == 0 { paper } else { landscape(u, v) };
                    if v > 27. && u > -25. {
                        let page = (v - 30.).abs();
                        c = mix(
                            c,
                            mix([176., 209., 231.], WHITE, gleam(page, 1.8)),
                            smooth(2.65 - page),
                        );
                    }
                    c = mix(c, INK, 0.42 * gleam(u + 20., 1.8));
                    c = mix(c, WHITE, 0.22 * gleam(u + 22., 1.6));
                    c = mix(c, INK, gleam(d, 2.5) * 0.56);
                    let bright = 0.5 - 0.25 * nx - 0.25 * ny;
                    c = mix(c, WHITE, 0.77 * gleam(d - 0.6, 1.15) * bright);
                    over(p, c, (d * S + 0.5).clamp(0., 1.));
                }
            }
        }
        data
    })
}

fn stroke(x: f32, y: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (u, v) = (x - a.0, y - a.1);
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = ((u * dx + v * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
    ((u - t * dx).powi(2) + (v - t * dy).powi(2)).sqrt()
}
fn mark(x: f32, y: f32, state: i32) -> f32 {
    match state {
        4 => stroke(x, y, (-10., 0.), (-3., 7.)).min(stroke(x, y, (-3., 7.), (10., -7.))),
        3 => stroke(x.abs(), y, (5., -8.), (5., 8.)),
        5..=7 => stroke(x, y, (0., -9.), (0., 2.)).min(stroke(x, y, (0., 8.), (0., 8.25))),
        _ => stroke(x, y, (0., -10.), (0., 5.))
            .min(stroke(x.abs(), y, (0., 5.), (7., -2.)))
            .min(stroke(x, y, (-9., 11.), (9., 11.))),
    }
}

#[unsafe(no_mangle)]
extern "C" fn aud_glass_transfer(state: i32, progress: i32, lift: f32, dark: u32) -> *mut Image {
    if !lift.is_finite() || !(0..=7).contains(&state) {
        return std::ptr::null_mut();
    }
    let lift = lift.clamp(-0.1, 1.1);
    let source = print();
    let mut pixels = source.to_vec();
    let (cx, cy) = (22. + 3. * lift, 12. - 6. * lift);
    let (sky, water) = match state {
        5..=7 => ([80., 171., 255.], [36., 75., 167.]),
        3 => ([229., 161., 130.], [171., 80., 75.]),
        _ => ([200., 221., 29.], [126., 109., 0.]),
    };
    let matte = if dark == 0 {
        [250., 245., 215.]
    } else {
        [84., 55., 16.]
    };
    for (j, line) in pixels.chunks_exact_mut(WIDTH * 4).enumerate() {
        let y = (j as f32 + 0.5) / S - 48. - cy;
        if y.abs() > 33. {
            continue;
        }
        for (i, p) in line.chunks_exact_mut(4).enumerate() {
            let x = (i as f32 + 0.5) / S - 60. - cx;
            let r = (x * x + y * y).sqrt();
            if r > 33. {
                continue;
            }
            over(p, INK, 0.43 * gleam(r - 25., 8.) * (0.75 + 0.25 * y / 33.));
            if r > 26.3 {
                continue;
            }
            let k = r / 26.;
            let bend = 0.74 + 0.11 * k * k + 0.29 * k.powi(12);
            let col = ((60. + cx + x * bend) * S) as usize;
            let row = ((48. + cy + y * bend) * S) as usize;
            let sample = &source[(row * WIDTH + col) * 4..];
            let surface = std::array::from_fn(|c| {
                sample[c] as f32 + matte[c] * (1. - sample[3] as f32 / 255.)
            });
            let mut c = mix(sky, water, smooth(0.68 + y / 45. + x / 110.));
            c = mix(c, surface, 0.18 + 0.37 * k.powi(5));
            let glint = (x * (-0.73 + lift * 0.43) - y * 0.82) / r.max(0.01);
            let arc = gleam(y + 18. - x * x * 0.016, 3.) * gleam(x + 7. - lift * 10., 17.);
            c = mix(c, INK, 0.51 * gleam(r - 22., 2.8));
            let spec = gleam(r - 25., 1.5) * (0.39 + 0.8 * glint.abs().powi(8))
                + 0.35 * arc
                + 0.18 * gleam(x + y * 0.55 - 19. + lift * 17., 6.);
            c = mix(c, WHITE, spec.min(1.));
            if (1..=3).contains(&state) && progress >= 0 {
                let angle = x.atan2(-y).rem_euclid(TAU) / TAU;
                let filled = angle < progress.clamp(0, 10000) as f32 / 10000.;
                c = mix(
                    c,
                    WHITE,
                    gleam(r - 20.8, 1.8) * if filled { 1. } else { 0.16 },
                );
            }
            c = mix(c, INK, 0.5 * smooth((2.5 - mark(x, y - 1., state)) * S));
            c = mix(c, WHITE, smooth((2.7 - mark(x, y, state)) * S));
            over(p, c, (0.5 + (26. - r) * S).clamp(0., 1.));
        }
    }
    Box::into_raw(Box::new(Image(pixels)))
}
