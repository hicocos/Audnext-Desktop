//! The same glass is drawn behind AppKit and WinUI controls. A scene is a
//! read-only background, never the control itself. Prepare its blur pyramid
//! once, then sample in scene coordinates for every lens on that surface.
mod alarm;
mod album;
mod badge;
mod bookplate;
mod catalog;
mod finder;
mod motion;
mod mount;
mod optics;
mod reading;
mod stationery;
mod switch;
mod track;
mod transfer;
mod transport;
mod trim;
use super::Image;
use image::ImageFormat;
use std::ptr::{null, null_mut};

struct Level {
    width: usize,
    height: usize,
    pixels: Image,
}

impl Level {
    fn new(width: usize, height: usize, pixels: Vec<u8>) -> Self {
        Self {
            width,
            height,
            pixels: Image(pixels),
        }
    }

    fn half(&self) -> Self {
        let width = (self.width / 2).max(1);
        let height = (self.height / 2).max(1);
        let input = &self.pixels.0;
        let mut data = vec![0; width * height * 4];
        let dx = if self.width > 1 { 4 } else { 0 };
        let dy = if self.height > 1 { 4 * self.width } else { 0 };
        for y in 0..height {
            for x in 0..width {
                let from = (y * self.width + x) * 8;
                let to = (y * width + x) * 4;
                for c in 0..3 {
                    let p = from + c;
                    let sum = u16::from(input[p])
                        + u16::from(input[p + dx])
                        + u16::from(input[p + dy])
                        + u16::from(input[p + dx + dy]);
                    data[to + c] = ((sum + 2) / 4) as u8;
                }
                data[to + 3] = 255;
            }
        }
        Self::new(width, height, data)
    }

    // Three separable box passes approximate a Gaussian. Transpose after
    // each axis to keep reads contiguous. Clamp at the window's edges.
    fn blur_axis(&self, target: &mut [u8], r: usize) {
        let stride = self.width * 4;
        let count = (r * 2 + 1) as u32;
        for (y, line) in self.pixels.0.chunks_exact(stride).enumerate() {
            let mut sum = [0u32; 3];
            for x in 0..(2 * r + 1) {
                let from = x.saturating_sub(r).min(self.width - 1) * 4;
                for c in 0..3 {
                    sum[c] += u32::from(line[from + c]);
                }
            }
            for x in 0..self.width {
                let to = (x * self.height + y) * 4;
                let drop = x.saturating_sub(r) * 4;
                let add = (x + r + 1).min(self.width - 1) * 4;
                for c in 0..3 {
                    target[to + c] = ((sum[c] + count / 2) / count) as u8;
                    sum[c] = sum[c] - u32::from(line[drop + c]) + u32::from(line[add + c]);
                }
                target[to + 3] = 255;
            }
        }
    }

    fn blur(mut self, radius: usize) -> Self {
        let mut temp = Self::new(self.height, self.width, vec![0; self.pixels.0.len()]);
        for _ in 0..3 {
            self.blur_axis(&mut temp.pixels.0, radius);
            temp.blur_axis(&mut self.pixels.0, radius);
        }
        self
    }
}

struct Scene {
    base: Level,
    soft: Level,
    frost: Level,
}

impl Scene {
    fn new(base: Level) -> Self {
        let soft = base.half().half().blur(2);
        let frost = soft.half().blur(4);
        Scene { base, soft, frost }
    }

    // A settings sheet needs the colours of the covered page. Keep only
    // the blur pyramid for its entire lifetime. A primary action or any
    // future child lens cannot bring the underlying text back into focus.
    fn window(level: Level) -> Self {
        let base = level.half().half().blur(2);
        let soft = base.half().blur(1);
        let frost = base.half().blur(4);
        Self { base, soft, frost }
    }

    fn photo(bytes: &[u8], format: ImageFormat) -> Option<Self> {
        let (w, h) = image::ImageReader::with_format(std::io::Cursor::new(bytes), format)
            .into_dimensions()
            .ok()?;
        length(w, h)?;
        let mut pixels = image::load_from_memory_with_format(bytes, format)
            .ok()?
            .into_rgba8()
            .into_raw();
        for p in pixels.chunks_exact_mut(4) {
            p.swap(0, 2);
            // Fully transparent artwork can contain unrelated RGB values.
            // Composite against a neutral backing before sampling its hue.
            if p[3] != 255 {
                let alpha = u16::from(p[3]);
                for channel in &mut p[..3] {
                    *channel =
                        ((alpha * u16::from(*channel) + (255 - alpha) * 156 + 127) / 255) as u8;
                }
                p[3] = 255;
            }
        }
        Some(Self::new(Level::new(w as usize, h as usize, pixels)))
    }
}

fn length(w: u32, h: u32) -> Option<usize> {
    let n = u64::from(w) * u64::from(h);
    (w <= 8192 && h <= 8192 && (1..=8_388_608).contains(&n)).then_some((n * 4) as usize)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_glass_scene(
    source: u32,
    bytes: *const u8,
    size: u32,
    width: u32,
    height: u32,
) -> *mut Scene {
    let scene = match source {
        0 => Scene::photo(
            include_bytes!("../../../../../apps/assets/Glass/Day.jpg"),
            ImageFormat::Jpeg,
        ),
        1 => Scene::photo(
            include_bytes!("../../../../../apps/assets/Glass/Night.jpg"),
            ImageFormat::Jpeg,
        ),
        2 => Scene::photo(
            include_bytes!("../../../../../apps/assets/Glass/Harbor.jpg"),
            ImageFormat::Jpeg,
        ),
        3 => Scene::photo(
            include_bytes!("../../../../../apps/assets/Bay.jpg"),
            ImageFormat::Jpeg,
        ),
        7 => Scene::photo(
            include_bytes!("../../../../../apps/assets/Glass/LiquidDay.png"),
            ImageFormat::Png,
        ),
        8 => Scene::photo(
            include_bytes!("../../../../../apps/assets/Glass/LiquidNight.png"),
            ImageFormat::Png,
        ),
        4..=6 if !bytes.is_null() && (1..=33_554_432).contains(&size) => {
            let data = unsafe { std::slice::from_raw_parts(bytes, size as usize) };
            if source == 5 {
                Scene::photo(data, ImageFormat::Png)
            } else if length(width, height) == Some(data.len()) {
                let level = Level::new(width as usize, height as usize, data.to_vec());
                Some(if source == 6 {
                    Scene::window(level)
                } else {
                    Scene::new(level)
                })
            } else {
                None
            }
        }
        _ => None,
    };
    scene.map_or(null_mut(), |s| Box::into_raw(Box::new(s)))
}

#[unsafe(no_mangle)]
extern "C" fn aud_glass_pixels(
    scene: Option<&Scene>,
    width: Option<&mut u32>,
    height: Option<&mut u32>,
) -> *const Image {
    let (Some(s), Some(w), Some(h)) = (scene, width, height) else {
        return null();
    };
    *w = s.base.width as u32;
    *h = s.base.height as u32;
    &s.base.pixels
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_glass_free(scene: *mut Scene) {
    if !scene.is_null() {
        drop(unsafe { Box::from_raw(scene) });
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Lens {
    width: u32,
    height: u32,
    scale: f32,
    left: f32,
    top: f32,
    scene_width: f32,
    scene_height: f32,
    radius: f32,
    inset: f32,
    role: u32,
    dark: u32,
}

#[unsafe(no_mangle)]
extern "C" fn aud_glass_render(scene: Option<&Scene>, lens: Lens) -> *mut Image {
    scene
        .and_then(|scene| optics::render(scene, lens))
        .map_or(null_mut(), |image| Box::into_raw(Box::new(image)))
}

/// At the centre of the native thumb the two track colours meet. Rebuild
/// that small patch at 2x and refract it with the same optics as the page.
/// Its local geometry is invariant along a linear track, so clients only
/// need one texture per colour scheme, never a bitmap for every audio tick.
#[unsafe(no_mangle)]
extern "C" fn aud_glass_thumb(dark: u32) -> *mut Image {
    let (paper, accent, line) = if dark == 1 {
        ([107, 96, 74], [188, 217, 95], [141, 124, 89])
    } else {
        ([248, 250, 248], [107, 120, 8], [218, 202, 161])
    };
    let mut data = Vec::with_capacity(72 * 44 * 4);
    for y in 0..44 {
        for x in 0..72 {
            let color = if (18..26).contains(&y) {
                if x < 36 { accent } else { line }
            } else {
                paper
            };
            data.extend_from_slice(&color);
            data.push(255);
        }
    }
    let scene = Scene::new(Level::new(72, 44, data));
    let spec = Lens {
        width: 72,
        height: 44,
        scale: 2.,
        scene_width: 36.,
        scene_height: 22.,
        radius: 9.,
        inset: 2.,
        role: 9,
        dark,
        ..Lens::default()
    };
    optics::render(&scene, spec).map_or(null_mut(), |mut image| {
        optics::mark_thumb(&mut image, dark != 0);
        Box::into_raw(Box::new(image))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip(w: usize, h: usize) -> Scene {
        let data = (0..w * h)
            .flat_map(|i| [if i % 12 < 6 { 235 } else { 15 }, 82, 43, 255])
            .collect();
        Scene::new(Level::new(w, h, data))
    }

    #[test]
    fn a_window_retains_colour_but_no_full_resolution_layer() {
        // Inverting one-pixel bars leaves the same filtered signal. This
        // must hold for the primary key as well as the sheet's steep rim.
        let capture = |phase| {
            let pixels: Vec<u8> = (0..256 * 120)
                .flat_map(|i| [if i % 2 == phase { 245 } else { 11 }, 83, 57, 255])
                .collect();
            let scene =
                unsafe { aud_glass_scene(6, pixels.as_ptr(), pixels.len() as u32, 256, 120) };
            assert!(!scene.is_null());
            unsafe { Box::from_raw(scene) }
        };
        let a = capture(0);
        let b = capture(1);
        assert_eq!((a.base.width, a.base.height), (64, 30));
        assert_eq!(&a.base.pixels.0[..4], &[128, 83, 57, 255]);
        for role in [3, 6, 21, 33, 34] {
            let lens = Lens {
                width: 256,
                height: 120,
                scale: 1.,
                scene_width: 256.,
                scene_height: 120.,
                radius: 19.,
                role,
                ..Lens::default()
            };
            let image = optics::render(&a, lens).unwrap();
            assert!(image.0 == optics::render(&b, lens).unwrap().0);
        }
        assert!(unsafe { aud_glass_scene(6, [0; 4].as_ptr(), 4, 2, 1) }.is_null());
    }

    #[test]
    fn a_lens_refracts_the_backdrop_and_leaves_the_foreground_clear() {
        let scene = strip(192, 100);
        let spec = Lens {
            width: 96,
            height: 68,
            left: 32.,
            top: 14.,
            scale: 1.,
            scene_width: 192.,
            scene_height: 100.,
            radius: 27.,
            inset: 4.,
            role: 9,
            dark: 0,
        };
        let jacket = optics::render(&scene, Lens { role: 12, ..spec }).unwrap();
        assert_eq!(jacket.0[(32 * 96 + 48) * 4 + 3], 0);
        assert!(jacket.0[(32 * 96 + 6) * 4 + 3] > 200);
        let clear = optics::render(&scene, spec).unwrap();
        let frost = optics::render(&scene, Lens { role: 3, ..spec }).unwrap();
        let at = |image: &Image, x: usize, y: usize| image.0[(y * 96 + x) * 4];
        let range = |image: &Image| {
            let row = (28..66).map(|x| at(image, x, 32));
            row.clone().max().unwrap() - row.min().unwrap()
        };
        assert!(range(&clear) > 120);
        assert!(range(&frost) < 6);
        assert_eq!(clear.0[3], 0);
        assert!(
            clear
                .0
                .chunks_exact(4)
                .all(|p| p[..3].iter().all(|v| *v <= p[3]))
        );
        // On a straight horizontal rim, a vertical stripe moves along
        // its own axis. At a round corner the normal also has an x
        // component. Compare with the unrefracted, equally magnified ray.
        let bent = (13..25).filter(|&x| {
            let at_x = 80. + (x as f32 + 0.5 - 48.) * (1. - 0.18);
            let straight = scene.base.pixels.0[(50 * 192 + at_x as usize) * 4] as f32;
            let corner = at(&clear, x, 13) as f32;
            clear.0[(13 * 96 + x) * 4 + 3] == 255 && (straight - corner).abs() > 125.
        });
        assert!(bent.count() >= 2);
    }

    #[test]
    fn cover_light_stays_behind_the_visible_crop_and_fades_before_the_title() {
        let scene = strip(240, 120);
        for role in [24, 25, 29] {
            let spec = Lens {
                width: 164,
                height: 200,
                scale: 1.,
                left: -34.,
                top: -36.,
                scene_width: 96.,
                scene_height: 120.,
                radius: 11.,
                role,
                ..Lens::default()
            };
            let layer = optics::render(&scene, spec).unwrap();
            let alpha = |x, y| layer.0[(y * 164usize + x) * 4 + 3];
            assert_eq!(alpha(82, 92), 0);
            assert!(alpha(33, 92) > if role == 29 { 50 } else { 100 });
            assert!(alpha(82, 157) > alpha(82, 168));
            assert_eq!(alpha(82, 180), 0);
            assert_eq!(alpha(0, 0), 0);
            assert!(
                layer
                    .0
                    .chunks_exact(4)
                    .all(|p| p[..3].iter().all(|v| *v <= p[3]))
            );
            for bad in [
                Lens { scale: 0., ..spec },
                Lens {
                    left: f32::NAN,
                    ..spec
                },
                Lens {
                    scene_height: 0.,
                    ..spec
                },
                Lens {
                    width: u32::MAX,
                    ..spec
                },
            ] {
                assert!(optics::render(&scene, bad).is_none());
            }
        }
    }

    #[test]
    fn moving_band_is_reversible_and_clear_at_either_end() {
        let art = strip(240, 300);
        let lens = Lens {
            role: 28,
            width: 192,
            height: 240,
            scale: 1.,
            ..Lens::default()
        };
        let band = |inset| optics::render(&art, Lens { inset, ..lens });
        for t in [0., 1.] {
            assert!(band(t).unwrap().0.iter().all(|c| *c == 0));
        }
        let centre = band(0.5).unwrap();
        assert!(centre.0[(120 * 192 + 96) * 4 + 3] > 150);
        assert_eq!(centre.0[(120 * 192 + 3) * 4 + 3], 0);
        assert!(
            centre
                .0
                .chunks_exact(4)
                .all(|p| p[..3].iter().all(|v| *v <= p[3]))
        );
        assert!(band(f32::NAN).is_none());
    }

    #[test]
    fn moving_cover_highlight_never_repaints_or_displaces_the_print() {
        let scene = strip(144, 144);
        let spec = Lens {
            width: 96,
            height: 96,
            scale: 1.,
            scene_width: 144.,
            scene_height: 144.,
            top: 24.,
            left: 24.,
            radius: 40.,
            role: 23,
            ..Lens::default()
        };
        let patch = optics::render(&scene, spec).unwrap();
        let at = |x: usize| &patch.0[(48 * 96 + x) * 4..][..4];
        assert_eq!(at(7), [0; 4]);
        assert!(at(48)[3] > 0);
        assert!(patch.0.chunks_exact(4).all(|p| p[3] <= 23));
        // A different image, aspect fill and pointer origin give exactly
        // the same transparent overlay. No displaced letters can appear.
        let other = strip(55, 181);
        let moved = optics::render(
            &other,
            Lens {
                left: -31.5,
                top: 78.25,
                scene_width: 112.,
                scene_height: 368.,
                ..spec
            },
        )
        .unwrap();
        assert_eq!(patch.0, moved.0);
        assert_eq!(at(88), [0; 4]);
        assert!(
            patch
                .0
                .chunks_exact(4)
                .all(|p| p[..3].iter().all(|v| *v <= p[3]))
        );
        for lens in [
            Lens { height: 77, ..spec },
            Lens {
                top: f32::NAN,
                ..spec
            },
            Lens {
                radius: f32::INFINITY,
                ..spec
            },
        ] {
            assert!(optics::render(&scene, lens).is_none());
        }
    }

    #[test]
    fn shelf_bevel_respects_aspect_fill_and_does_not_cover_the_print() {
        let landscape = Scene::new(Level::new(
            300,
            100,
            (0..30000)
                .flat_map(|i| {
                    if (100..200).contains(&(i % 300)) {
                        [25, 52, 204, 255]
                    } else {
                        [204, 52, 25, 255]
                    }
                })
                .collect(),
        ));
        let spec = Lens {
            width: 124,
            height: 148,
            scale: 2.,
            radius: 6.,
            inset: 7.,
            role: 19,
            ..Lens::default()
        };
        let cover = optics::render(&landscape, spec).unwrap();
        let at = |x: usize, y: usize| &cover.0[(y * 124 + x) * 4..][..4];
        assert_eq!(at(62, 74), [0; 4]);
        assert_eq!(at(0, 0), [0; 4]);
        assert!(at(16, 74)[2] > at(16, 74)[0]);
        assert!(at(16, 74)[3] > 200);
        assert!(at(62, 139)[3] > at(62, 8)[3]);
        assert!(
            cover
                .0
                .chunks_exact(4)
                .all(|p| p[..3].iter().all(|v| *v <= p[3]))
        );
        assert!(optics::render(&landscape, Lens { width: 18, ..spec }).is_none());
    }

    #[test]
    fn transport_keeps_icons_and_text_legible_on_white_and_dark_artwork() {
        let linear = |v: u8| {
            let x = v as f32 / 255.;
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        let luminance = |bgr: &[u8]| {
            0.0722 * linear(bgr[0]) + 0.7152 * linear(bgr[1]) + 0.2126 * linear(bgr[2])
        };
        let text = luminance(&[215, 235, 151]); // #97EBD7
        for ink in [0, 255] {
            let scene = Scene::new(Level::new(1, 1, vec![ink, ink, ink, 255]));
            let lens = Lens {
                width: 296,
                height: 80,
                scale: 1.,
                scene_width: 296.,
                scene_height: 80.,
                radius: 18.,
                inset: 5.,
                role: 11,
                ..Lens::default()
            };
            let card = optics::render(&scene, lens).unwrap();
            for row in card.0.chunks_exact(296 * 4).skip(14).take(49) {
                for pixel in row.chunks_exact(4).skip(20).take(256) {
                    assert!((text + 0.05) / (luminance(pixel) + 0.05) >= 4.5);
                }
            }
            for (role, dark, letters) in [
                (20, 0, [72, 60, 16]),
                (21, 0, [95, 80, 49]),
                (21, 1, [217, 209, 192]),
                (22, 0, [83, 91, 6]),
                (22, 1, [199, 225, 105]),
            ] {
                let material = optics::render(
                    &scene,
                    Lens {
                        role,
                        dark,
                        inset: 0.,
                        ..lens
                    },
                )
                .unwrap();
                let foreground = luminance(&letters);
                for row in material.0.chunks_exact(296 * 4).skip(19).take(42) {
                    for pixel in row.chunks_exact(4).skip(20).take(256) {
                        let paper = luminance(pixel);
                        let contrast =
                            (paper.max(foreground) + 0.05) / (paper.min(foreground) + 0.05);
                        assert!(
                            contrast >= 4.5,
                            "role {role}, dark {dark}, contrast {contrast}"
                        );
                    }
                }
            }
            for role in [15, 26] {
                let key = optics::render(
                    &scene,
                    Lens {
                        width: 96,
                        height: 96,
                        radius: 24.,
                        inset: 0.,
                        scale: 2.,
                        role,
                        ..lens
                    },
                )
                .unwrap();
                assert_eq!(key.0[3], 0);
                for row in key.0.chunks_exact(96 * 4).skip(29).take(38) {
                    for pixel in row.chunks_exact(4).skip(29).take(38) {
                        assert!(1.05 / (luminance(pixel) + 0.05) >= 3.);
                    }
                }
            }
        }
    }

    #[test]
    fn reject_invalid_dimensions_or_missing_pixel_data() {
        let scene = strip(1, 1);
        let spec = Lens {
            width: 32,
            height: 12,
            scene_width: 15.,
            scene_height: 15.,
            scale: 1.,
            radius: 6.,
            ..Lens::default()
        };
        for lens in [
            Lens {
                scale: f32::NAN,
                ..spec
            },
            Lens {
                width: u32::MAX,
                ..spec
            },
            Lens { role: 90, ..spec },
            Lens { inset: 6., ..spec },
        ] {
            assert!(optics::render(&scene, lens).is_none());
        }
        assert!(optics::render(&scene, spec).is_some());
        assert!(unsafe { aud_glass_scene(4, null(), 4, 1, 1) }.is_null());
        assert!(unsafe { aud_glass_scene(4, [0u8; 4].as_ptr(), 4, 2, 1) }.is_null());
    }
}
