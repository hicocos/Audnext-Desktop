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

fn colour(tide: &Scene, cover: &Scene, style: u32) -> Option<Scene> {
    if style > 2 || cover.base.width > 480 || cover.base.height > 480 {
        return None;
    }
    let light = style == 0;
    let focus = style == 2;
    let mut frame = tide.base.half();
    let width = frame.width;
    let height = frame.height;
    // Sampling the coarsest blur layer also suppresses small printing
    // on the cover. No characters or lines are projected behind the text.
    let art = &cover.frost;
    let crown = pigment(art.sample(0.48, 0.25));
    let base = pigment(art.sample(0.51, 0.76));
    for (j, row) in frame.pixels.0.chunks_exact_mut(4 * width).enumerate() {
        let v = (j as f32 + 0.5) / height as f32;
        for (i, px) in row.chunks_exact_mut(4).enumerate() {
            let u = (i as f32 + 0.5) / width as f32;
            let paper = [px[0] as f32, px[1] as f32, px[2] as f32];
            let middle = falloff((u - 0.18) * 1.62, (v - 0.41) * 1.32);
            let top = falloff((u - 0.83) * 1.67, (v + 0.02) * 1.85);
            let bottom = falloff((u - 0.75) * 1.37, (v - 0.95) * 1.7);
            let paint = pigment(art.sample(0.08 + u * 0.71 + v * 0.18, 0.1 + v * 0.8));
            let tint = mix(mix(paint, crown, top * 0.82), base, bottom * 0.89);
            let level = luma(paper);
            let result = if light {
                let dye = tint.map(|c| 185. + 0.27 * c);
                let washed = mix(
                    paper,
                    dye,
                    0.29 + 0.38 * middle + 0.19 * top + 0.14 * bottom,
                );
                // Preserve the narrow caustics, with the strongest variation
                // around the jacket and a quieter reading area on the right.
                washed.map(|c| (c + (level - 215.) * 0.26).clamp(155., 255.))
            } else if focus {
                let ink = mix(tint, base, (v * 0.47).min(1.));
                let light = 0.067 + middle * 0.255 + top * 0.10 + bottom * 0.05;
                let wash = ink.map(|c| c * light);
                let y = luma(wash);
                let shade = (1. - 0.5 * v * v) * (62. / y.max(62.));
                let path = 0.15 + 0.43 * middle + 0.28 * bottom;
                std::array::from_fn(|c| {
                    let ink = [25., 15., 8.][c] + wash[c] * shade;
                    (ink + (paper[c] - [51., 31., 12.][c]) * path).clamp(5., 111.)
                })
            } else {
                let dye = tint.map(|c| 4. + 0.275 * c);
                let washed = mix(
                    paper,
                    dye,
                    0.34 + 0.33 * middle + 0.21 * top + 0.12 * bottom,
                );
                washed.map(|c| (c + (level - 34.) * 0.26).clamp(4., 105.))
            };
            // Roll the highlights off before white text loses contrast.
            // Scale the channels together so this does not shift the hue.
            let y = luma(result);
            let gain = if !light && y > 56. {
                (56. + 16. * (y - 56.) / (16. + y - 56.)) / y
            } else {
                1.
            };
            for c in 0..3 {
                px[c] = (gain * result[c] + 0.5) as u8;
            }
        }
    }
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
    for (j, line) in pixels.chunks_exact_mut(width * 4).enumerate() {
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
    }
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
    fn album_colour_is_moderated_and_never_replaces_the_source() {
        let night = solid([62, 38, 25]);
        let day = solid([238, 231, 210]);
        let warm = solid([5, 53, 255]);
        let cool = solid([255, 71, 5]);
        for style in 0..=2 {
            let page = if style == 0 { &day } else { &night };
            let red = colour(page, &warm, style).unwrap();
            let blue = colour(page, &cool, style).unwrap();
            assert_ne!(red.base.pixels.0, blue.base.pixels.0);
            for art in [solid([255; 3]), solid([0; 3]), solid([35, 165, 255])] {
                let field = colour(page, &art, style).unwrap();
                for p in field.base.pixels.0.chunks_exact(4) {
                    assert_eq!(p[3], 255);
                    let y = luma([p[0] as f32, p[1] as f32, p[2] as f32]);
                    if style == 0 {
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
