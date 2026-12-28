//! The list jacket and the notebook share an inset glass front. Only its
//! light, refraction and lift change on hover. Both backing prints are static.
use super::{
    Image,
    optics::{mix, over, shoulder, smooth},
};
use std::sync::OnceLock;

type Ink = [f32; 3];
const W: usize = 240;
const H: usize = 192;
const FROST: Ink = [255., 254., 249.];
const PAPER: Ink = [211., 244., 255.];
const DEEP: Ink = [59., 38., 9.];

fn shine(x: f32, r: f32) -> f32 {
    (1. - (x / r).powi(2)).max(0.).powi(2)
}
fn print(notebook: bool) -> &'static [u8] {
    static PRINTS: [OnceLock<Vec<u8>>; 2] = [OnceLock::new(), OnceLock::new()];
    PRINTS[notebook as usize].get_or_init(|| {
        let mut data = vec![0; W * H * 4];
        for (j, line) in data.chunks_exact_mut(W * 4).enumerate() {
            let y = (j as f32 + 0.5) * 0.5 - 48.;
            for (i, p) in line.chunks_exact_mut(4).enumerate() {
                let x = (i as f32 + 0.5) * 0.5 - 60.;
                over(p, DEEP, 0.41 * shine(x, 54.) * shine(y - 37., 8.));
                if notebook {
                    // Bound pages, slightly turned, with a linen spine.
                    let u = x * 0.992 - y * 0.126 + 5.;
                    let v = y * 0.992 + x * 0.126;
                    for (k, (dx, dy, width, height, col)) in [
                        (0., 0., 33., 36., [99., 91., 2.]),
                        (1., -0.4, 30., 33., PAPER),
                        (0., -3.8, 33., 32., [153., 151., 11.]),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let (d, nx, ny) = shoulder(u - dx, v - dy, width, height, 5.);
                        if d < -6. {
                            continue;
                        }
                        over(p, DEEP, 0.52 * smooth(1. + d / 6.));
                        let mut ink = mix(col, DEEP, 0.35 * smooth((u + 2. * v + 52.) / 122.));
                        if k == 1 {
                            ink = mix(ink, PAPER, 0.84 * shine((v * 3.4).sin(), 0.70));
                        }
                        if k == 2 {
                            ink = mix(
                                ink,
                                DEEP,
                                0.53 * shine(u + 23., 2.3) + 0.32 * shine(u + 31., 2.),
                            );
                            ink = mix(
                                ink,
                                FROST,
                                0.24 * shine(u + 26., 3.) + 0.33 * shine(u + 21., 1.),
                            );
                            ink = mix(
                                ink,
                                PAPER,
                                0.86 * shine(d - 4., 0.84) * smooth((u + 21.) / 6.),
                            );
                            let r = ((u + 5.).powi(2) + (v + 13.).powi(2)).sqrt();
                            ink = mix(ink, PAPER, 0.92 * smooth(5. - r));
                            ink = mix(ink, PAPER, 0.65 * shine(r - 7., 0.75));
                            for (a, b) in [(0., 13.), (6., 10.), (12., 8.)] {
                                ink = mix(
                                    ink,
                                    PAPER,
                                    0.78 * shine(v - a, 1.6) * smooth(b + 1. - u.abs()),
                                );
                            }
                        }
                        ink = mix(
                            ink,
                            FROST,
                            (0.36 - 0.24 * nx - 0.29 * ny) * shine(d - 0.5, 1.15),
                        );
                        over(p, ink, 0.5 + 2. * d);
                    }
                } else {
                    // Three lacquered bindings, each with gilt bands at the head.
                    for (x0, top, lean, base, light) in [
                        (-28., -26., 0.07, [123., 59., 38.], [246., 179., 138.]),
                        (-7., -36., 0., [87., 75., 13.], [195., 231., 104.]),
                        (17., -30., -0.34, [55., 71., 179.], [144., 196., 255.]),
                    ] {
                        let u = (x - x0 + y * lean) * (1. - 0.45 * lean * lean);
                        let v = (y - (x - x0) * lean) * (1. - 0.45 * lean * lean);
                        let (d, nx, ny) =
                            shoulder(u, v - (top + 33.) / 2., 10.5, (33. - top) / 2., 3.6);
                        if d < -5. {
                            continue;
                        }
                        over(p, DEEP, 0.54 * smooth(1. + d / 5.));
                        let mut ink =
                            mix(base, light, 0.26 + 0.53 * shine(u + 1., 11.) - 0.17 * ny);
                        ink = mix(ink, DEEP, 0.22 * shine(u - 6., 2.));
                        ink = mix(ink, FROST, 0.21 * shine(u + 6., 2.5));
                        let band = (v - top - 9.)
                            .abs()
                            .min((v - top - 12.).abs())
                            .min((v - 25.).abs());
                        ink = mix(ink, PAPER, 0.9 * shine(band, 1.24));
                        ink = mix(
                            ink,
                            PAPER,
                            0.78 * shine(u.abs() + (v - top - 24.).abs() - 4., 1.4),
                        );
                        ink = mix(
                            ink,
                            FROST,
                            (0.39 - 0.23 * nx - 0.32 * ny) * shine(d - 0.65, 1.),
                        );
                        over(p, ink, 0.5 + 2. * d);
                    }
                }
            }
        }
        data
    })
}

fn face(x: f32, y: f32, notes: bool) -> (f32, f32, f32) {
    if notes {
        let rim = shoulder(x, y, 14., 29., 4.);
        let fold = 19. + 0.68 * x.abs() - y;
        if fold < rim.0 {
            (fold * 0.82, -0.56 * x.signum(), 0.83)
        } else {
            rim
        }
    } else {
        shoulder(x, y, 44., 19., 8.)
    }
}

#[unsafe(no_mangle)]
extern "C" fn aud_glass_stationery(kind: u32, lift: f32, dark: u32) -> *mut Image {
    if kind > 1 || !lift.is_finite() {
        return std::ptr::null_mut();
    }
    let notes = kind == 1;
    let print = print(notes);
    let mut pixels = print.to_vec();
    let k = lift.clamp(-0.1, 1.1);
    let (cx, cy) = if notes {
        (17. + k * 2., -6. - k * 6.)
    } else {
        (0., 18. - k * 6.)
    };
    let (sky, water) = if notes {
        ([123., 155., 255.], [42., 59., 203.])
    } else {
        ([213., 244., 97.], [134., 109., 0.])
    };
    let matte = if dark == 0 {
        [241., 248., 219.]
    } else {
        [74., 50., 16.]
    };
    for (j, line) in pixels.chunks_exact_mut(W * 4).enumerate() {
        let y = (j as f32 + 0.5) * 0.5 - 48. - cy;
        if y.abs() > 39. {
            continue;
        }
        for (i, p) in line.chunks_exact_mut(4).enumerate() {
            let x = (i as f32 + 0.5) * 0.5 - 60. - cx;
            if x.abs() > 54. {
                continue;
            }
            let (d, nx, ny) = face(x, y, notes);
            if d < -8. {
                continue;
            }
            over(p, DEEP, 0.48 * smooth(1. + d / 7.) * (0.87 + 0.25 * ny));
            if d < -0.25 {
                continue;
            }
            let rim = shine(d, 7.5);
            let dx = x * 0.91 + nx * (4.7 + 1.5 * k) * rim;
            let dy = y * 0.93 + ny * (4.7 + 1.5 * k) * rim;
            let sx = (((60. + cx + dx) * 2.) as usize).min(W - 1);
            let sy = (((48. + cy + dy) * 2.) as usize).min(H - 1);
            let sample = &print[(sy * W + sx) * 4..];
            let under = std::array::from_fn(|i| {
                sample[i] as f32 + matte[i] * (1. - sample[3] as f32 / 255.)
            });
            let mut ink = mix(sky, water, smooth(0.55 + 0.55 * y / 27. + x / 110.));
            ink = mix(ink, under, 0.13 + 0.38 * rim);
            ink = mix(ink, DEEP, 0.49 * shine(d - 3.1, 2.5));
            let light = 0.17 * shine(x + y * 0.59 + 17. - 32. * k, 10.)
                + 0.39 * shine(d - 1., 1.25)
                + 0.42 * shine(d - 0.7, 1.) * (nx * 0.57 + ny * 0.82).abs()
                + 0.27 * shine(d - 4.2, 1.1) * smooth((-ny - nx) * 0.65);
            ink = mix(ink, FROST, light.min(1.));
            if notes {
                let star = (x.abs().sqrt() + (y + 8.).abs().sqrt()).powi(2);
                ink = mix(ink, PAPER, 0.97 * smooth(9. - star));
            } else {
                let mut mark = (x - 12.).min(30. - x - 1.65 * y.abs());
                for (yy, len) in [(-8., 25.), (0., 32.), (8., 20.)] {
                    let dx = (x + 28. - len * 0.5).abs() - len * 0.5;
                    mark = mark.max(2. - (dx.max(0.).powi(2) + (y - yy).powi(2)).sqrt());
                }
                ink = mix(ink, DEEP, 0.43 * smooth(mark + 1.7));
                ink = mix(ink, FROST, smooth(mark + 0.45));
            }
            over(p, ink, d * 2. + 0.5);
        }
    }
    Box::into_raw(Box::new(Image(pixels)))
}
