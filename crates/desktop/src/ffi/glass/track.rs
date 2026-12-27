//! One composited native slider. The lens samples this exact track, including
//! the transition at the playhead, nearby chapter starts and graduations.
//! A wider lens at either end moves inwards without moving the value marker.
use super::{Image, Lens, Level, length, optics};

use optics::{mix as blend, over};

type Ink = [f32; 3];

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Track {
    width: u32,
    height: u32,
    scale: f32,
    padding: f32,
    value: f32,
    preview: f32,
    hover: f32,
    press: f32,
    velocity: f32,
    dark: u32,
    steps: u32,
}

struct Colours {
    paper: Ink,
    ink: Ink,
    accent: Ink,
    empty: Ink,
    glass: Ink,
}

impl Colours {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                paper: [70., 47., 25.],
                ink: [255., 238., 209.],
                accent: [188., 217., 95.],
                empty: [255., 242., 222.],
                glass: [122., 97., 65.],
            }
        } else {
            Self {
                paper: [250., 248., 238.],
                ink: [70., 68., 3.],
                accent: [107., 120., 8.],
                empty: [98., 72., 24.],
                glass: [255.; 3],
            }
        }
    }
}

impl Track {
    fn draw(self, marks: &[f32]) -> Option<Image> {
        self.draw_range(marks, &[], 0., 1.)
    }

    fn draw_range(self, marks: &[f32], pins: &[f32], from: f32, until: f32) -> Option<Image> {
        self.draw_surface(marks, pins, from, until, false)
    }

    fn draw_surface(
        self,
        marks: &[f32],
        pins: &[f32],
        from: f32,
        until: f32,
        cue: bool,
    ) -> Option<Image> {
        if !(0.0..until).contains(&from) || until > 1. {
            return None;
        }
        let n = length(self.width, self.height)?;
        let scale = self.scale;
        if self.height > 96
            || !(0.5..=4.).contains(&scale)
            || !(0.0..=32.).contains(&self.padding)
            || ![
                self.value,
                self.preview,
                self.hover,
                self.press,
                self.velocity,
            ]
            .iter()
            .all(|x| x.is_finite())
        {
            return None;
        }
        let w = self.width as f32 / scale;
        let h = self.height as f32 / scale;
        if w < 44. || h < 12. || self.padding * 2. + 12. > w {
            return None;
        }
        let pad = self.padding.clamp(5., w * 0.4);
        let travel = w - 2. * pad;
        let left = pad + from * travel;
        let right = pad + until * travel;
        let value = pad + self.value.clamp(0., 1.) * travel;
        let preview = pad + self.preview.clamp(0., 1.) * travel;
        let contact = self.press.clamp(0., 1.12);
        let hover = self.hover.clamp(0., 1.).max(contact.min(1.));
        let velocity = self.velocity.clamp(-1., 1.) * contact;
        let dark = self.dark != 0;
        let palette = if cue {
            Colours {
                paper: [63., 52., 14.],
                ink: [248., 255., 244.],
                accent: [215., 235., 151.],
                empty: [221., 248., 192.],
                glass: [128., 137., 38.],
            }
        } else {
            Colours::new(dark)
        };
        let mut pixels = vec![0; n];
        let stride = self.width as usize * 4;
        let height = if cue {
            2. + 1.35 * hover + 1.45 * contact
        } else {
            (if self.steps == 0 { 3.65 } else { 4.35 }) + 1.35 * hover + 2.45 * contact
        };
        let half = height * 0.5;
        let intervals = if self.steps == 0 {
            (travel / 10.5).round().clamp(8., 140.)
        } else {
            let mut count = self.steps.min(200) as f32;
            while count > 1. && travel / count < 5.15 {
                count *= 0.5;
            }
            count.round().max(1.)
        };
        // Only touch the few rows spanned by the rail. Alpha remains
        // premultiplied so native composition shows through the unused part.
        for (row, line) in pixels.chunks_exact_mut(stride).enumerate() {
            let y = (row as f32 + 0.5) / scale - h * 0.5;
            if y.abs() > half + 1. / scale {
                continue;
            }
            for (col, p) in line.chunks_exact_mut(4).enumerate() {
                let x = (col as f32 + 0.5) / scale;
                let dx = (x - w * 0.5).abs() - (travel * 0.5 - half);
                let distance = if dx > 0. { dx.hypot(y) } else { y.abs() };
                let edge = (0.5 + (half - distance) * scale).clamp(0., 1.);
                if edge == 0. {
                    continue;
                }
                let played = x < value;
                let mut ink = if played {
                    palette.accent
                } else {
                    palette.empty
                };
                let mut opacity = if played { 1. } else { 0.22 + 0.04 * hover };
                if self.preview >= 0. && (x - preview) * (x - value) < 0. {
                    ink = blend(
                        palette.accent,
                        palette.paper,
                        if played { 0.39 } else { 0.12 },
                    );
                    opacity = if played { 1. } else { 0.55 };
                }
                // A warm etched band marks audio skipped on normal playback.
                // Keep the time axis unchanged for manual seeks into the cut.
                if x < left || x > right {
                    let tint = if dark {
                        [117., 179., 240.]
                    } else {
                        [19., 99., 172.]
                    };
                    let hatch = ((x - y * 0.66) * 1.12).cos();
                    ink = blend(ink, tint, if played { 0.74 } else { 0.95 });
                    opacity = (if played { 0.82 } else { 0.57 }) + (0.14 + 0.13 * hover) * hatch;
                }
                over(p, ink, opacity * edge);
                if contact > 0. {
                    let index = (x - pad) * intervals / travel;
                    let tick = index.round();
                    if tick > 0. && tick < intervals {
                        let reach = if (tick as u32).is_multiple_of(5) {
                            2.75
                        } else {
                            1.45
                        };
                        let dx = (index - tick).abs() * travel / intervals;
                        let coverage = (0.5 + (0.56 - dx.hypot((y.abs() - reach).max(0.))) * scale)
                            .clamp(0., 1.);
                        over(
                            p,
                            if played {
                                palette.paper
                            } else {
                                palette.accent
                            },
                            coverage * contact * 0.53 * edge,
                        );
                    }
                }
            }
        }
        // The rims live beneath the lens and use different lengths from
        // the circular chapter markers. Keep them inside very short rails.
        for x in [left, right] {
            if x > pad + 1. && x < w - pad - 1. {
                let radius = (half + 2.1 + hover).min(h * 0.5 - 0.5);
                let start = ((x - 2.) * scale) as usize;
                let stop = (((x + 2.) * scale).ceil() as usize).min(self.width as usize);
                for (row, line) in pixels.chunks_exact_mut(stride).enumerate() {
                    let y = ((row as f32 + 0.5) / scale - h * 0.5).abs();
                    for col in start..stop {
                        let dx = (col as f32 + 0.5) / scale - x;
                        let d = dx.hypot((y - radius + 1.).max(0.));
                        let p = &mut line[col * 4..][..4];
                        over(p, palette.paper, (0.5 + (1.65 - d) * scale).clamp(0., 1.));
                        over(p, palette.ink, (0.5 + (0.87 - d) * scale).clamp(0., 1.));
                    }
                }
            }
        }
        let mut prior = pad;
        for &mark in marks {
            if !(0.0..1.0).contains(&mark) {
                continue;
            }
            let x = pad + mark * travel;
            if x - prior < 8. || w - pad - x < 8. {
                continue;
            }
            prior = x;
            let r = 1.25 + 0.35 * hover + 0.88 * contact;
            draw_dot(&mut pixels, self, x, r + 0.72, palette.paper, 0.93);
            draw_dot(&mut pixels, self, x, r, palette.ink, 0.90);
        }
        // Cluster only the drawing on a dense rail. The full sorted set
        // is still available to the pointer readout and to chapter zoom.
        let mut prior = -12.;
        for &pin in pins {
            if !(0.0..=1.0).contains(&pin) {
                continue;
            }
            let x = pad + pin * travel;
            if x - prior < 9. {
                continue;
            }
            prior = x;
            let distance = if self.preview >= 0. {
                (preview - x).abs()
            } else if contact > 0. {
                (value - x).abs()
            } else {
                24.
            };
            let lift = (1. - distance / 24.).clamp(0., 1.);
            draw_pin(&mut pixels, self, x, hover, lift, &palette);
        }
        if self.preview >= 0. && (preview - value).abs() > 6. {
            draw_dot(&mut pixels, self, preview, 3.85, palette.paper, 1.);
            draw_dot(&mut pixels, self, preview, 2.6, palette.accent, 1.);
        }
        // At rest the cue lens is a pearl. It expands inside the existing
        // native hit region and never displaces the surrounding type.
        if cue {
            draw_dot(
                &mut pixels,
                self,
                value,
                6. + hover * 2.,
                palette.accent,
                0.2,
            );
        }
        self.draw_grip(
            &mut pixels,
            value,
            [hover, contact, velocity],
            &palette,
            cue,
        )?;
        Some(Image(pixels))
    }

    fn draw_grip(
        &self,
        pixels: &mut [u8],
        position: f32,
        [hover, press, velocity]: [f32; 3],
        colours: &Colours,
        cue: bool,
    ) -> Option<()> {
        let scale = self.scale;
        let stride = self.width as usize * 4;
        let stretch = velocity.abs();
        let (w, h) = if cue {
            (
                11. + 7. * hover + 10. * press + 4. * stretch,
                11. + 4. * hover + 3. * press - 1.2 * stretch,
            )
        } else {
            (
                23. + 4. * hover + 14. * press + 9. * stretch,
                18. + 2.7 * hover + 3. * press - 1.9 * stretch,
            )
        };
        let w = (w * scale).round() as u32;
        let h = (h * scale).round() as u32;
        let width = w.min(self.width) as usize;
        let height = h.min(self.height) as usize;
        let x0 = (position * scale - width as f32 * 0.5)
            .round()
            .clamp(0., (self.width as usize - width) as f32) as usize;
        let y0 = (self.height as usize - height) / 2;
        let mut sample = Vec::with_capacity(width * height * 4);
        for y in y0..y0 + height {
            let left = y * stride + x0 * 4;
            for p in pixels[left..left + width * 4].chunks_exact(4) {
                let white = 1. - p[3] as f32 / 255.;
                for (channel, base) in p.iter().zip(colours.paper) {
                    sample.push((*channel as f32 + base * white + 0.5) as u8);
                }
                sample.push(255);
            }
        }
        let base = Level::new(width, height, sample);
        let sw = width as f32 / scale;
        let sh = height as f32 / scale;
        let radius = sh * 0.5 - 2.;
        let patch = optics::grip(
            &base,
            Lens {
                width: width as u32,
                height: height as u32,
                scale,
                scene_width: sw,
                scene_height: sh,
                radius,
                inset: 2.,
                role: 9,
                dark: self.dark,
                ..Default::default()
            },
        )?;
        let marker = (position - x0 as f32 / scale).clamp(4., sw - 4.);
        let tint = 0.76 - 0.17 * hover - 0.49 * press;
        for (j, line) in patch.0.chunks_exact(width * 4).enumerate() {
            let top = (y0 + j) * stride + x0 * 4;
            let y = (j as f32 + 0.5) / scale - sh * 0.5;
            for (i, src) in line.chunks_exact(4).enumerate() {
                let alpha = src[3] as f32 / 255.;
                if alpha == 0. {
                    continue;
                }
                let x = (i as f32 + 0.5) / scale;
                let (d, nx, ny) = optics::shoulder(x - sw * 0.5, y, sw * 0.5 - 2., radius, radius);
                let mut ink = std::array::from_fn(|k| src[k] as f32 / alpha);
                if d >= 0. {
                    let edge = (1.25 - d).clamp(0., 1.);
                    let gleam = (nx * (0.50 * velocity - 0.26) - ny * 0.85).clamp(0., 1.);
                    ink = blend(ink, colours.glass, tint * (1. - edge));
                    ink = blend(
                        ink,
                        colours.ink,
                        edge * (if self.dark == 0 { 0.38 } else { 0.18 }),
                    );
                    ink = blend(ink, [255.; 3], gleam * gleam * edge * 0.7);
                    let length = if cue {
                        1.3 * hover + press
                    } else {
                        2.4 + 0.5 * hover + press
                    };
                    let dist = (x - marker).hypot((y.abs() - length).max(0.));
                    let halo = (0.5 + (2.1 - dist) * scale).clamp(0., 1.);
                    let core = if cue { 1.18 + 1.53 * (1. - hover) } else { 1.1 };
                    let slit = (0.5 + (core - dist) * scale).clamp(0., 1.);
                    ink = blend(ink, colours.paper, halo * 0.94);
                    ink = blend(ink, colours.ink, slit);
                }
                let start = top + i * 4;
                over(&mut pixels[start..start + 4], ink, alpha);
            }
        }
        Some(())
    }
}

// A small folded bookmark with a notched tail. It sits above the chapter
// dots and shares the same refraction sample as the rail beneath the thumb.
fn draw_pin(pixels: &mut [u8], track: Track, x: f32, hover: f32, lift: f32, colours: &Colours) {
    let s = track.scale;
    let stride = track.width as usize * 4;
    let half = 2.55 + hover * 0.48 + lift * 0.7;
    let height = 6.85 + hover * 1.15 + lift * 1.25;
    let cx = x * s;
    let cy = track.height as f32 * 0.5;
    let left = (cx - (half + 1.5) * s).max(0.) as usize;
    let right = ((cx + (half + 1.5) * s).ceil() as usize).min(track.width as usize);
    let ink = if track.dark != 0 {
        [165., 195., 255.]
    } else {
        [91., 50., 174.]
    };
    let top = (cy - height * s - 1.5 * s).max(0.) as usize;
    for j in top..((cy + 3. * s).ceil() as usize).min(track.height as usize) {
        let y = (j as f32 + 0.5 - cy) / s;
        for i in left..right {
            let dx = ((i as f32 + 0.5 - cx) / s).abs();
            let corner = (dx - half + 1.25)
                .max(0.)
                .hypot((1.25 - height - y).max(0.))
                - 1.25;
            let d = corner.max(y + 0.65 - 0.72 * dx);
            let start = j * stride + 4 * i;
            let p = &mut pixels[start..][..4];
            over(p, colours.paper, (0.5 + (0.93 - d) * s).clamp(0., 1.));
            let light = (1. - (y + height - 0.75).abs()).clamp(0., 1.);
            over(
                p,
                blend(ink, [255.; 3], light * 0.28),
                (0.5 - d * s).clamp(0., 1.),
            );
        }
    }
}

fn draw_dot(pixels: &mut [u8], track: Track, x: f32, r: f32, colour: Ink, alpha: f32) {
    let stride = track.width as usize * 4;
    let s = track.scale;
    let cx = x * s;
    let cy = track.height as f32 * 0.5;
    let span = r * s + 1.;
    let left = (cx - span).max(0.) as usize;
    let right = ((cx + span).ceil() as usize).min(track.width as usize);
    for row in
        (cy - span).max(0.) as usize..((cy + span).ceil() as usize).min(track.height as usize)
    {
        for col in left..right {
            let dist = (col as f32 + 0.5 - cx).hypot(row as f32 + 0.5 - cy);
            let i = row * stride + 4 * col;
            over(
                &mut pixels[i..i + 4],
                colour,
                alpha * (0.5 + r * s - dist).clamp(0., 1.),
            );
        }
    }
}

#[unsafe(no_mangle)]
extern "C" fn aud_glass_cue_track(spec: Track) -> *mut Image {
    spec.draw_surface(&[], &[], 0., 1., true)
        .map_or(std::ptr::null_mut(), |image| Box::into_raw(Box::new(image)))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_glass_track(spec: Track, marks: *const f32, count: u32) -> *mut Image {
    if count > 512 || (count > 0 && marks.is_null()) {
        return std::ptr::null_mut();
    }
    let marks = if count > 0 {
        unsafe { std::slice::from_raw_parts(marks, count as usize) }
    } else {
        &[]
    };
    spec.draw(marks)
        .map_or(std::ptr::null_mut(), |image| Box::into_raw(Box::new(image)))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_glass_timeline(
    spec: Track,
    marks: *const f32,
    count: u32,
    pins: *const f32,
    pin_count: u32,
    from: f32,
    until: f32,
) -> *mut Image {
    if count > 512
        || pin_count > 512
        || (count > 0 && marks.is_null())
        || (pin_count > 0 && pins.is_null())
    {
        return std::ptr::null_mut();
    }
    let marks = if count > 0 {
        unsafe { std::slice::from_raw_parts(marks, count as usize) }
    } else {
        &[]
    };
    let pins = if pin_count > 0 {
        unsafe { std::slice::from_raw_parts(pins, pin_count as usize) }
    } else {
        &[]
    };
    spec.draw_range(marks, pins, from, until)
        .map_or(std::ptr::null_mut(), |image| Box::into_raw(Box::new(image)))
}

// One ruler division is twenty logical points. Use a finer unit for
// short clips, where ordinary dragging is already quite precise.
fn fine_step(duration: i64) -> i64 {
    match duration {
        ..30_000 => 1,
        30_000..300_000 => 5,
        _ => 50,
    }
}

#[unsafe(no_mangle)]
extern "C" fn aud_fine_position(duration: i64, anchor: i64, dx: f64) -> i64 {
    if duration <= 0 {
        return 0;
    }
    let origin = anchor.clamp(0, duration - 1);
    if !dx.is_finite() {
        return origin;
    }
    let delta = (dx * fine_step(duration) as f64).round() as i64;
    origin.saturating_add(delta).clamp(0, duration - 1)
}

/// The ticks move under a stationary magnifying glass, so even a tiny
/// adjustment on a hundred-hour book has visible, unambiguous feedback.
fn ruler(duration: i64, at: i64, anchor: i64, glass: bool) -> Option<Image> {
    if !(0..duration).contains(&at) || !(0..duration).contains(&anchor) {
        return None;
    }
    let track = Track {
        width: 512,
        height: 48,
        scale: 2.,
        dark: 1,
        ..Default::default()
    };
    let mut pixels = vec![0; 512 * 48 * 4];
    let colours = Colours::new(true);
    let step = fine_step(duration);
    let phase = (at % (20 * step)) as f32 / step as f32;
    let start = -((at / step).min(1000) as f32) - (at % step) as f32 / step as f32;
    let end = ((duration - 1 - at).min(1_000_000)) as f32 / step as f32;
    let origin = (anchor - at) as f32 / step as f32;
    for col in 0..512 {
        let x = (col as f32 + 0.5) * 0.5 - 128.;
        let fade = ((128. - x.abs()) / 16.).clamp(0., 1.);
        let nearest = ((x + phase) / 4.).round();
        let tick = 4. * nearest - phase;
        let major = (nearest as i32) % 5 == 0;
        let distance = (x - tick).abs();
        let from = (x - origin).abs();
        let ink = if x < 0. { colours.accent } else { colours.ink };
        for row in 0..48 {
            let y = ((row as f32 + 0.5) * 0.5 - 12.).abs();
            let pos = (row * 512 + col) * 4;
            let p = &mut pixels[pos..pos + 4];
            if x >= start && x <= end && y <= 0.5 {
                over(p, ink, fade * 0.21);
            }
            if tick >= start && tick <= end && distance < 1. {
                let h = if major { 6.75 } else { 2.75 };
                let cover = (1.6 - 2. * distance.hypot((y - h).max(0.))).clamp(0., 1.);
                over(p, ink, fade * cover * if major { 0.98 } else { 0.53 });
            }
            if from < 1. && y < 9. {
                over(
                    p,
                    [135., 218., 255.],
                    fade * (1.5 - 2. * from).clamp(0., 1.),
                );
            }
            if !glass && x.abs() < 1. && y < 9. {
                over(p, [255.; 3], 1.);
            }
        }
    }
    if glass {
        track.draw_grip(&mut pixels, 128., [1., 1., 0.], &colours, false)?;
    }
    Some(Image(pixels))
}

#[unsafe(no_mangle)]
extern "C" fn aud_glass_ruler(duration: i64, at: i64, anchor: i64, glass: u32) -> *mut Image {
    ruler(duration, at, anchor, glass != 0)
        .map_or(std::ptr::null_mut(), |v| Box::into_raw(Box::new(v)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fine_drag_is_local_to_the_current_playback_window() {
        assert_eq!(aud_fine_position(360_000_000, 1_000, 20.), 2_000);
        assert_eq!(aud_fine_position(60_000, 1_200, -20.), 1_100);
        assert_eq!(aud_fine_position(16_000, 9_000, 20.), 9_020);
        assert_eq!(aud_fine_position(9_000, 0, -200.), 0);
        assert_eq!(aud_fine_position(9_000, 8_990, 200.), 8_999);
        assert_eq!(aud_fine_position(i64::MAX, 8_990, f64::MAX), i64::MAX - 1);
        assert_eq!(aud_fine_position(0, 5_000, 200.), 0);
        assert_eq!(aud_fine_position(90, 75, f64::NAN), 75);
        let a = ruler(360_000_000, 20_000, 20_000, true).unwrap();
        let b = ruler(360_000_000, 20_220, 20_000, true).unwrap();
        assert_eq!(a.0.len(), 512 * 48 * 4);
        assert_ne!(a.0, b.0);
        assert!(ruler(10, 10, 1, false).is_none());
        assert!(
            a.0.chunks_exact(4)
                .all(|p| p[..3].iter().all(|v| *v <= p[3]))
        );
    }

    #[test]
    fn chapter_cuts_stay_beneath_the_grip_without_rescaling_time() {
        let track = Track {
            width: 600,
            height: 48,
            scale: 2.,
            padding: 9.,
            value: 0.5,
            preview: -1.,
            ..Default::default()
        };
        let full = track.draw(&[]).unwrap();
        let pins = track.draw_range(&[], &[0., 0.5, 1.], 0., 1.).unwrap();
        let dense = track
            .draw_range(&[], &[0., 0.0001, 0.5, 0.501, 1.], 0., 1.)
            .unwrap();
        assert_eq!(dense.0, pins.0);
        assert_ne!(pins.0, full.0);
        assert!(
            pins.0
                .chunks_exact(4)
                .all(|p| p[..3].iter().all(|v| *v <= p[3]))
        );
        let null = std::ptr::null();
        assert!(unsafe { aud_glass_timeline(track, null, 0, null, 1, 0., 1.) }.is_null());
        assert!(unsafe { aud_glass_timeline(track, null, 513, null, 0, 0., 1.) }.is_null());
        let cuts = track.draw_range(&[], &[], 0.125, 0.875).unwrap();
        let section = |x: usize| (24 * 600 + x) * 4..(24 * 600 + x + 20) * 4;
        for x in [42, 540] {
            assert_ne!(full.0[section(x)], cuts.0[section(x)]);
        }
        assert_eq!(full.0[section(290)], cuts.0[section(290)]);
        assert_eq!(full.0, track.draw_range(&[], &[], 0., 1.).unwrap().0);
        for (from, until) in [
            (0.5, 0.5),
            (f32::NAN, 1.),
            (0., f32::NAN),
            (-0.1, 1.),
            (0., 1.1),
        ] {
            assert!(track.draw_range(&[], &[], from, until).is_none());
        }
    }

    #[test]
    fn cue_grip_expands_without_losing_the_marker() {
        for scale in [0.5, 1., 1.25, 2., 3.] {
            for value in [0., 0.5, 1.] {
                let mut heights = Vec::new();
                for contact in [0., 1.] {
                    let width = (212. * scale) as u32;
                    let height = (24. * scale) as u32;
                    let rail = Track {
                        width,
                        height,
                        scale,
                        padding: 9.,
                        value,
                        hover: contact,
                        press: contact,
                        preview: -1.,
                        dark: 1,
                        ..Track::default()
                    };
                    let im = rail.draw_surface(&[], &[], 0., 1., true).unwrap();
                    let x = ((9. + 194. * value) * scale).floor() as usize;
                    let stride = width as usize * 4;
                    let point = height as usize / 2 * stride + x * 4;
                    assert!(im.0[point + 3] > 115);
                    heights.push(
                        im.0.chunks_exact(stride)
                            .filter(|line| line[x * 4 + 3] > 80)
                            .count(),
                    );
                }
                assert!(heights[1] >= heights[0]);
            }
        }
    }

    #[test]
    fn grip_stays_on_rail_and_marks_refract_under_it() {
        let mut track = Track {
            width: 600,
            height: 48,
            scale: 2.,
            padding: 9.,
            value: 0.5,
            press: 1.,
            preview: -1.,
            ..Default::default()
        };
        let normal = track.draw(&[]).unwrap();
        let tick = track.draw(&[0.46]).unwrap();
        assert_ne!(
            &normal.0[(24 * 600 + 260) * 4..(24 * 600 + 300) * 4],
            &tick.0[(24 * 600 + 260) * 4..(24 * 600 + 300) * 4]
        );
        for value in [0., 0.01, 0.5, 0.99, 1.] {
            track.value = value;
            for velocity in [-1., 0., 1.] {
                let im = Track { velocity, ..track }
                    .draw(&[0., 0.25, 0.75, 1.])
                    .unwrap();
                let at = 2. * (9. + value * 282.);
                let i = (24 * 600 + at.round() as usize) * 4;
                assert!(im.0[i + 2] < 35 && im.0[i + 3] == 255);
                assert!(
                    im.0.chunks_exact(4)
                        .all(|p| p[..3].iter().all(|v| v <= &p[3]))
                );
            }
        }
        assert!(
            Track {
                scale: f32::NAN,
                ..track
            }
            .draw(&[])
            .is_none()
        );
        assert!(Track { width: 6, ..track }.draw(&[]).is_none());
        assert!(unsafe { aud_glass_track(track, std::ptr::null(), 2) }.is_null());
    }
}
