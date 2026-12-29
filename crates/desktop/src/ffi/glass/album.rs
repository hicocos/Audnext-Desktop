//! Diffuse the current cover into the tide illustration. The background,
//! control lenses and moving readouts all sample this immutable colour field.
//! Artwork stays local to the open player, with no process-wide artwork cache.
use super::optics::mix;
use super::{Level, Scene};

type Bgr = [f32; 3];

fn luma(p: Bgr) -> f32 {
    0.072 * p[0] + 0.715 * p[1] + 0.213 * p[2]
}

// Pastel light and bounded dark versions of the same pigment. A paper
// cover tends to neutral glass, a coloured one retains its hue.
fn pigment(p: Bgr) -> Bgr {
    let y = luma(p);
    let gain = 1.72 * 148. / y.max(70.);
    p.map(|v| (0.48 * y + 72. + (v - y) * gain).clamp(0., 255.))
}

fn falloff(x: f32, y: f32) -> f32 {
    (1. - x * x - y * y).max(0.).powi(2)
}

/// Average broad regions of the jacket, not individual bright pixels. Avoid
/// promoting a white title to the dominant light on a dark illustration.
struct JacketLight {
    upper: Bgr,
    lower: Bgr,
    accent: Bgr,
}

impl JacketLight {
    fn collect(cover: &Scene) -> Self {
        let mut lamps = [[0.; 4]; 3];
        for y in 0..9 {
            let v = (y as f32 + 0.5) / 9.;
            for x in 0..7 {
                let u = (x as f32 + 0.5) / 7.;
                let ink = cover.soft.sample(0.05 + 0.90 * u, 0.05 + 0.90 * v);
                let [b, g, r] = ink;
                let chroma = (b.max(g).max(r) - b.min(g).min(r)) / 255.;
                let y = luma(ink) / 255.;
                let weight = 0.13 + chroma * 1.9 + y * (1. - y);
                let weights = [
                    weight * (1. - v).powi(3),
                    weight * v.powi(3),
                    (0.01 + chroma) * y.powi(4),
                ];
                for (lamp, k) in lamps.iter_mut().zip(weights) {
                    for c in 0..3 {
                        lamp[c] += ink[c] * k;
                    }
                    lamp[3] += k;
                }
            }
        }
        let [upper, lower, accent] =
            lamps.map(|[b, g, r, k]| pigment([b, g, r].map(|p| p / k.max(0.0001))));
        Self {
            upper,
            lower,
            accent,
        }
    }
}

/// The dock shares the library's coordinate space. Mix the playing jacket
/// into the actual tide behind it, including in a separate mini window.
/// A smaller field is enough for these already blurred controls.
fn transport(tide: &Scene, lamp: &JacketLight, dark: bool) -> Scene {
    let mut frame = tide.base.half().half();
    let width = frame.width;
    let height = frame.height;
    super::rows(&mut frame.pixels.0, width, |j, row| {
        let v = (j as f32 + 0.5) / height as f32;
        for (i, pixel) in row.chunks_exact_mut(4).enumerate() {
            let u = (i as f32 + 0.5) / width as f32;
            let paper = [pixel[0] as f32, pixel[1] as f32, pixel[2] as f32];
            let spill = falloff(u * 1.57, (v - 0.56) * 0.89);
            let bounce = falloff((u - 0.96) * 2., (v - 0.79) * 1.43);
            let ink = mix(
                lamp.upper,
                lamp.lower,
                (0.63 * v + 0.84 * u - 0.13).clamp(0., 1.),
            );
            let tint = mix(ink, lamp.accent, (1. - v) * 0.34 * spill + 0.46 * bounce);
            let dye = if dark {
                tint.map(|c| 5. + 0.32 * c)
            } else {
                tint.map(|c| 157. + 0.39 * c)
            };
            let wash = mix(paper, dye, 0.29 + 0.54 * spill + 0.34 * bounce);
            let y = luma(wash);
            let balanced = if dark && y > 66. {
                wash.map(|c| c * 66. / y)
            } else if !dark && y < 195. {
                mix(wash, [255.; 3], (195. - y) / (255. - y))
            } else {
                wash
            };
            for c in 0..3 {
                pixel[c] = (balanced[c] + 0.5) as u8;
            }
        }
    });
    Scene::new(frame)
}

// The small window has no page behind it. Give it its own wide crop. Three
// broad folds in the tide scatter the cover's colours behind the controls.
// There is no title, waveform or seek position in this image. Even if the
// book is very dark a light window still carries dark, readable labels.
fn miniature(tide: &Scene, lamp: &JacketLight, dark: bool) -> Scene {
    let (width, height) = (672, 264);
    let mut pixels = vec![255; 4 * width * height];
    let columns: Vec<_> = (0..width)
        .map(|x| {
            let u = (x as f32 + 0.5) / width as f32;
            let bow = (u * 4.7 - 1.1).sin();
            let curl = (u * 5.6 + 1.7).cos();
            let fold = 0.82 - 0.76 * u + 0.21 * bow;
            let next = 1.19 - 0.84 * u - 0.17 * curl;
            let top = 0.20 - 0.33 * u - 0.22 * curl;
            let sky = mix(lamp.upper, lamp.accent, 0.83 * u);
            let deep = mix(lamp.lower, lamp.upper, 0.54 * u);
            (u, bow, fold, next, top, sky, deep)
        })
        .collect();
    super::rows(&mut pixels, width, |y, line| {
        let v = (y as f32 + 0.5) / height as f32;
        for (pixel, &(u, bow, fold, next, top, sky, deep)) in line.chunks_exact_mut(4).zip(&columns)
        {
            let cloud = falloff((u - 0.22) * 2.1, (v - 0.22) * 1.45);
            let pool = falloff((u - 0.98) * 2.8, (v - 0.72) * 1.6);
            let paper = tide.base.sample(u, 0.08 + 0.83 * v);
            let slope = (v - fold) * 7.3;
            let wave = (1. - slope.abs()).max(0.);
            let back = (1. - ((v - next) * 6.).abs()).max(0.);
            let pulse = (1. - ((v - top) * 9.).abs()).max(0.);
            let ridge = (1. - (slope * 5.).abs()).max(0.).powi(3);
            let shine = 0.34 * wave.powi(2) + 0.48 * ridge + 0.22 * pulse + 0.3 * back;
            let shade = falloff(slope - 1.06, 0.) + 0.61 * falloff((v - next - 0.11) * 8., 0.);
            let ink = mix(sky, deep, (v + 0.14 * bow).clamp(0., 1.));
            let pigment = mix(ink, lamp.accent, 0.36 * cloud + 0.23 * pool);
            let colour = if dark {
                let glow = 0.085 + 0.14 * cloud + 0.16 * pool + 0.19 * shine;
                std::array::from_fn(|i| {
                    let base = [13., 9., 5.][i] + paper[i] * 0.35;
                    base + glow * pigment[i] + 52. * shine - 9. * shade
                })
            } else {
                let tint = pigment.map(|p| 98. + p * 0.57);
                let mist = mix(paper, tint, 0.36 + 0.31 * pool + 0.29 * cloud);
                mist.map(|p| p + 72. * shine + 12. * cloud - 23. * shade)
            };
            for c in 0..3 {
                pixel[c] = (colour[c].clamp(0., 255.) + 0.5) as u8;
            }
        }
    });
    Scene::new(Level::new(width, height, pixels))
}

fn colour(tide: &Scene, cover: &Scene, style: u32) -> Option<Scene> {
    if style > 6 || cover.base.width > 480 || cover.base.height > 480 {
        return None;
    }
    let lamp = JacketLight::collect(cover);
    if style >= 5 {
        return Some(miniature(tide, &lamp, style == 6));
    }
    if style >= 3 {
        return Some(transport(tide, &lamp, style == 4));
    }
    let light = style == 0;
    let focus = style == 2;
    let mut frame = tide.base.half();
    let width = frame.width;
    let height = frame.height;
    // Sample a coarsely blurred layer so no printed lines can reappear
    // behind the chapter list. The left pool follows the cover's aspect;
    // the right only picks up a small amount of reflected colour.
    super::rows(&mut frame.pixels.0, width, |j, row| {
        let v = (j as f32 + 0.5) / height as f32;
        for (i, px) in row.chunks_exact_mut(4).enumerate() {
            let u = (i as f32 + 0.5) / width as f32;
            let paper = [px[0] as f32, px[1] as f32, px[2] as f32];
            let local = pigment(
                cover
                    .frost
                    .sample(0.08 + u * 0.74 + v * 0.19, 0.05 + v * 0.87),
            );
            let sky = falloff((u - 0.09) * 1.74, (v - 0.14) * 1.40);
            let glow = falloff((u - 0.23) * 2.36, (v - 0.39) * 2.05);
            let foot = falloff((u - 0.27) * 1.96, (v - 0.80) * 2.21);
            let rim = falloff((u - 0.95) * 1.93, (v - 0.76) * 1.98);
            let top = falloff((u - 0.75) * 1.7, (v + 0.02) * 2.56);
            let line = mix(
                lamp.upper,
                lamp.lower,
                ((v - 0.16 + u * 0.21) * 1.26).clamp(0., 1.),
            );
            let tint = mix(
                mix(line, local, 0.31),
                lamp.accent,
                0.63 * top + 0.27 * glow,
            );
            let level = luma(paper);
            let result = if light {
                let dye = tint.map(|c| 171. + 0.32 * c);
                let wash = mix(
                    paper,
                    dye,
                    (0.28 + 0.44 * sky + 0.29 * glow + 0.28 * foot + 0.23 * rim + 0.37 * top)
                        .min(0.89),
                );
                std::array::from_fn(|c| {
                    let highlight = glow * (6. + 0.047 * lamp.accent[c]) + 3. * top;
                    (wash[c] + (level - 215.) * 0.34 + highlight).clamp(146., 255.)
                })
            } else if focus {
                // The focused room has a dark reading plane and broad
                // light just behind the art, with a faint reflection below.
                let reflection = falloff(
                    (u - 0.24) * 2.1,
                    (v - 0.71 - (u - 0.24).powi(2) * 0.22) * 9.,
                );
                // Spread the reflected colour across the lower wall, with
                // the quietest portion beneath the current line of type.
                let arc = falloff(
                    (u - 0.70) * 1.48,
                    (v - 0.86 + (u - 0.48) * 0.20 - 0.41 * (u - 0.48).powi(2)) * 4.4,
                );
                let sky_light = 0.23 * sky + 0.085 * top;
                let side_light = 0.34 * glow + 0.116 * rim;
                let under = 0.18 * foot + 0.055 * reflection + 0.081 * arc;
                std::array::from_fn(|c| {
                    let hue = tint[c] * (0.061 + side_light)
                        + local[c] * (0.085 * sky + 0.054 * arc)
                        + lamp.upper[c] * sky_light
                        + lamp.lower[c] * under;
                    let ripple =
                        (paper[c] - [51., 31., 12.][c]) * (0.157 + 0.32 * foot + 0.31 * rim);
                    let gleam =
                        (lamp.accent[c] + 28.) * (0.043 * reflection + 0.098 * glow + 0.024 * arc);
                    ([20., 13., 8.][c] + hue + ripple + gleam).clamp(4., 162.)
                })
            } else {
                let dye = tint.map(|c| 5. + 0.29 * c);
                let washed = mix(
                    paper,
                    dye,
                    (0.30 + 0.31 * sky + 0.25 * glow + 0.29 * foot + 0.13 * rim + 0.18 * top)
                        .min(0.87),
                );
                std::array::from_fn(|c| {
                    let halo = glow * (7. + 0.09 * lamp.accent[c]) + foot * 0.03 * lamp.lower[c];
                    (washed[c] + (level - 34.) * 0.32 + halo).clamp(4., 139.)
                })
            };
            // Compress only the bright end in dark mode. On light paper
            // use a white veil if necessary to protect muted text.
            let y = luma(result);
            let balanced = if !light && y > 53. {
                let gain = (53. + 18. * (y - 53.) / (18. + y - 53.)) / y;
                result.map(|c| c * gain)
            } else if light && y < 191. {
                mix(result, [255.; 3], (191. - y) / (255. - y))
            } else {
                result
            };
            for c in 0..3 {
                px[c] = (balanced[c] + 0.5) as u8;
            }
        }
    });
    Some(Scene::new(frame))
}

#[unsafe(no_mangle)]
extern "C" fn aud_glass_album(
    tide: Option<&Scene>,
    cover: Option<&Scene>,
    style: u32,
) -> *mut Scene {
    tide.zip(cover)
        .and_then(|(tide, cover)| colour(tide, cover, style))
        .map_or(std::ptr::null_mut(), |scene| Box::into_raw(Box::new(scene)))
}

// Composite the full banner, including the quiet area under the title.
// Both paging controls sample this plane at their real positions even in a
// narrow window where the illustration is cropped at the sides.
fn banner(bay: &Scene, jacket: Option<&Scene>, ratio: f32, dark: bool) -> Option<Scene> {
    if !(1.0..=64.).contains(&ratio) {
        return None;
    }
    let height = (2560. / ratio).min(336.).round() as usize;
    let width = (height as f32 * ratio).round() as usize;
    let mut pixels = vec![0; width * height * 4];
    let aspect = bay.base.width as f32 / bay.base.height as f32;
    let shown = (aspect / ratio).min(0.67);
    let margin = 0.35f32.max(1. - shown);
    let fade_width = (shown * 0.5).min(0.32);
    let default = [72., 60., 16.];
    let colour = |v| {
        let Some(cover) = jacket else {
            return default;
        };
        let tint = pigment(cover.frost.sample(0.48, v));
        mix(default, tint.map(|c| 10. + 0.28 * c), 0.81)
    };
    let high = colour(0.25);
    let low = colour(0.78);
    let night = if dark { 0.84 } else { 1. };
    super::rows(&mut pixels, width, |j, line| {
        let v = (j as f32 + 0.5) / height as f32;
        let tint = mix(high, low, v);
        let bias = tint.map(|c| (c - luma(tint)) * 0.46);
        for (i, pixel) in line.chunks_exact_mut(4).enumerate() {
            let u = (i as f32 + 0.5) / width as f32;
            let glow = falloff((u - 0.18) * 2.15, (v - 0.18) * 0.96);
            let ink = tint.map(|c| c * (0.85 + 0.22 * glow) + 3.);
            let x = 0.5 + (u - 1. + shown * 0.5) * ratio / aspect;
            let mix_x = ((u - margin) / fade_width).clamp(0., 1.);
            let blend = mix_x * mix_x * (3. - 2. * mix_x);
            let sky = if blend > 0. {
                let image = bay.base.sample(x, v);
                let fade = (1. - luma(image) / 255.).max(0.);
                std::array::from_fn(|k| image[k] + bias[k] * fade)
            } else {
                ink
            };
            let linear = mix(ink, sky, blend);
            for k in 0..3 {
                pixel[k] = (linear[k] * night + 0.5) as u8;
            }
            pixel[3] = 255;
        }
    });
    Some(Scene::new(Level::new(width, height, pixels)))
}

#[unsafe(no_mangle)]
extern "C" fn aud_glass_banner(
    bay: Option<&Scene>,
    cover: Option<&Scene>,
    ratio: f32,
    dark: u32,
) -> *mut Scene {
    bay.and_then(|bay| banner(bay, cover, ratio, dark != 0))
        .map_or(std::ptr::null_mut(), |image| Box::into_raw(Box::new(image)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(bgr: [u8; 3]) -> Scene {
        let data = [bgr[0], bgr[1], bgr[2], 255].repeat(96 * 72);
        Scene::new(Level::new(96, 72, data))
    }

    #[test]
    fn banner_title_zone_remains_dark_and_the_crop_follows_the_viewport() {
        let photo = solid([235, 236, 255]);
        let cover = solid([22, 100, 244]);
        assert!(banner(&photo, None, f32::INFINITY, false).is_none());
        for ratio in [2.6, 4.0, 6.2, 12.0] {
            let result = banner(&photo, Some(&cover), ratio, false).unwrap();
            assert!((result.base.width as f32 / result.base.height as f32 - ratio).abs() < 0.01);
            assert!(result.base.width <= 2560 && result.base.height <= 336);
            assert!(luma(result.base.sample(0.28, 0.5)) < 86.);
            let aspect = photo.base.width as f32 / photo.base.height as f32;
            let centre = 1. - 0.5 * (aspect / ratio).min(0.67);
            assert!(luma(result.base.sample(centre, 0.5)) > 211.);
        }
    }

    #[test]
    fn mini_controls_sample_a_wide_jacket_field_without_losing_the_text_plane() {
        use super::super::{Lens, optics};
        for dark in [0, 1] {
            let paper = solid(if dark == 1 {
                [62, 38, 25]
            } else {
                [238, 231, 210]
            });
            let mut warm = None;
            for jacket in [[0, 32, 255], [255, 40, 2], [255; 3], [0; 3]] {
                let page = colour(&paper, &solid(jacket), 5 + dark).unwrap();
                let panel = optics::render(
                    &page,
                    Lens {
                        width: 240,
                        height: 96,
                        scale: 0.5,
                        scene_width: 480.,
                        scene_height: 192.,
                        radius: 26.,
                        inset: 6.,
                        role: 30,
                        dark,
                        ..Lens::default()
                    },
                )
                .unwrap();
                let ink = |x: usize, y: usize| {
                    let i = (y * 240 + x) * 4;
                    assert_eq!(panel.0[i + 3], 255);
                    [
                        panel.0[i] as f32,
                        panel.0[i + 1] as f32,
                        panel.0[i + 2] as f32,
                    ]
                };
                for y in 12..44 {
                    for x in 45..190 {
                        let level = luma(ink(x, y));
                        assert!(if dark == 1 { level < 67. } else { level > 194. });
                    }
                }
                let colour = ink(49, 24);
                let red_shift = colour[2] - colour[0];
                if jacket[0] == 0 && jacket[2] == 255 {
                    warm = Some(red_shift);
                } else if jacket[0] == 255 && jacket[2] == 2 {
                    assert!(warm.unwrap() - red_shift > 21.);
                }
            }
        }
    }

    #[test]
    fn album_colour_is_moderated_and_never_replaces_the_source() {
        let night = solid([62, 38, 25]);
        let day = solid([238, 231, 210]);
        let warm = solid([5, 53, 255]);
        let cool = solid([255, 71, 5]);
        for style in 0..=4 {
            let light = style == 0 || style == 3;
            let page = if light { &day } else { &night };
            let red = colour(page, &warm, style).unwrap();
            let blue = colour(page, &cool, style).unwrap();
            assert_ne!(red.base.pixels.0, blue.base.pixels.0);
            for art in [solid([255; 3]), solid([0; 3]), solid([35, 165, 255])] {
                let field = colour(page, &art, style).unwrap();
                for p in field.base.pixels.0.chunks_exact(4) {
                    assert_eq!(p[3], 255);
                    let y = luma([p[0] as f32, p[1] as f32, p[2] as f32]);
                    if light {
                        assert!(y > 178.)
                    } else {
                        assert!(y < 73.)
                    }
                }
            }
        }
        assert_eq!(&day.base.pixels.0[..4], &[238, 231, 210, 255]);
        assert!(aud_glass_album(None, Some(&warm), 0).is_null());
        assert!(aud_glass_album(Some(&night), Some(&warm), 99).is_null());
    }
}
