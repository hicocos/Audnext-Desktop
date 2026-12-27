//! One composited native slider. The lens samples this exact track, including
//! the transition at the playhead, nearby chapter starts and graduations.
//! A wider lens at either end moves inwards without moving the value marker.
use super::{Image, Lens, Level, length, optics};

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

fn blend(a: Ink, b: Ink, t: f32) -> Ink {
    std::array::from_fn(|c| a[c] + (b[c] - a[c]) * t)
}

fn over(out: &mut [u8], ink: Ink, amount: f32) {
    let amount = amount.clamp(0., 1.);
    if amount == 0. {
        return;
    }
    for c in 0..4 {
        let v = if c == 3 { 255. } else { ink[c] };
        out[c] = (v * amount + out[c] as f32 * (1. - amount) + 0.5) as u8;
    }
}

impl Track {
    fn draw(self, marks: &[f32]) -> Option<Image> {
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
        let value = pad + self.value.clamp(0., 1.) * travel;
        let preview = pad + self.preview.clamp(0., 1.) * travel;
        let contact = self.press.clamp(0., 1.12);
        let hover = self.hover.clamp(0., 1.).max(contact.min(1.));
        let velocity = self.velocity.clamp(-1., 1.) * contact;
        let dark = self.dark != 0;
        let palette = Colours::new(dark);
        let mut pixels = vec![0; n];
        let stride = self.width as usize * 4;
        let height = if self.steps == 0 { 3.65 } else { 4.35 } + 1.35 * hover + 2.45 * contact;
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
        if self.preview >= 0. && (preview - value).abs() > 6. {
            draw_dot(&mut pixels, self, preview, 3.85, palette.paper, 1.);
            draw_dot(&mut pixels, self, preview, 2.6, palette.accent, 1.);
        }
        self.draw_grip(&mut pixels, value, hover, contact, velocity, &palette)?;
        Some(Image(pixels))
    }

    fn draw_grip(
        &self,
        pixels: &mut [u8],
        position: f32,
        hover: f32,
        press: f32,
        velocity: f32,
        colours: &Colours,
    ) -> Option<()> {
        let scale = self.scale;
        let stride = self.width as usize * 4;
        let stretch = velocity.abs();
        let w = ((23. + 4. * hover + 14. * press + 9. * stretch) * scale).round() as u32;
        let h = ((18. + 2.7 * hover + 3. * press - 1.9 * stretch) * scale).round() as u32;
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
                    let dist = (x - marker).hypot((y.abs() - (2.4 + 0.5 * hover + press)).max(0.));
                    let halo = (0.5 + (2.1 - dist) * scale).clamp(0., 1.);
                    let slit = (0.5 + (1.10 - dist) * scale).clamp(0., 1.);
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

#[cfg(test)]
mod tests {
    use super::*;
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
