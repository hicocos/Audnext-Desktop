//! Two grips on the interval which will actually play. The numeric fields
//! may describe a cut longer than the displayed chapter, in which case
//! playback keeps the full chapter and the grips temporarily disappear.
use super::optics::{grip, mix, over};
use super::{Image, Lens, Level, length};

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Trim {
    width: u32,
    height: u32,
    scale: f32,
    start: f32,
    end: f32,
    pin: f32,
    left: f32,
    right: f32,
    dark: u32,
    state: i32,
}

/// Clamp only a direct manipulation to the chapter being previewed.
/// The rule itself can still be set up to 180 seconds for longer chapters.
#[unsafe(no_mangle)]
extern "C" fn aud_skip_drag(duration: i64, other: u32, fraction: f64) -> i32 {
    if duration < 1 || other > 180 || !fraction.is_finite() {
        return -1;
    }
    let max = (duration - 1) / 1000 - i64::from(other);
    if max < 0 {
        return -1;
    }
    let seconds = (fraction.clamp(0., 1.) * duration as f64 / 1000.).round() as i64;
    seconds.min(max).min(180) as i32
}

impl Trim {
    fn draw(self) -> Option<Image> {
        let scale = self.scale;
        if !(0.5..=4.).contains(&scale)
            || self.height > 128
            || self.width > 4096
            || ![self.start, self.end, self.pin, self.left, self.right]
                .iter()
                .all(|n| n.is_finite())
            || !(-1..=2).contains(&self.state)
        {
            return None;
        }
        let w = self.width as f32 / scale;
        let h = self.height as f32 / scale;
        if w < 96. || h < 24. {
            return None;
        }
        let mut pixels = vec![0; length(self.width, self.height)?];
        let dark = self.dark != 0;
        let track = if dark {
            [238., 229., 216.]
        } else {
            [109., 76., 25.]
        };
        let accent = if dark {
            [188., 219., 94.]
        } else {
            [105., 121., 4.]
        };
        let hi = if dark {
            [222., 251., 160.]
        } else {
            [142., 157., 26.]
        };
        let marker = if dark { [255.; 3] } else { [62., 44., 17.] };
        let margin = 20.;
        let length = w - 2. * margin;
        let a = margin + self.start.clamp(0., 1.) * length;
        let b = (margin + self.end.clamp(0., 1.) * length).max(a);
        let pin = margin + self.pin.clamp(0., 1.) * length;
        let stride = self.width as usize * 4;
        for (row, line) in pixels.chunks_exact_mut(stride).enumerate() {
            let y = ((row as f32 + 0.5) / scale - h * 0.5).abs();
            if y > 10.5 {
                continue;
            }
            for (col, p) in line.chunks_exact_mut(4).enumerate() {
                let x = (col as f32 + 0.5) / scale;
                let dx = (x - margin).min(w - margin - x);
                let alpha = (0.5 + (5. - y.hypot((5. - dx).max(0.))) * scale).clamp(0., 1.);
                if alpha > 0. {
                    let active = x >= a && x <= b && self.state >= 0;
                    if active {
                        let tint = mix(accent, hi, (x - a) / (b - a).max(1.));
                        over(p, tint, alpha);
                        let phase = (x - margin) / 6.;
                        let tick = (phase - phase.round()).abs() * 6.;
                        let edge = (1.4 - tick * scale).clamp(0., 1.) * (2.45 - y).clamp(0., 1.);
                        over(
                            p,
                            if dark { [45., 65., 12.] } else { [255.; 3] },
                            edge * 0.29,
                        );
                    } else {
                        over(p, track, alpha * 0.20);
                    }
                }
                if self.pin >= 0. && self.state >= 0 {
                    let d = (x - pin).hypot((y - 7.5).max(0.));
                    over(
                        p,
                        if dark { [41., 27., 12.] } else { [255.; 3] },
                        0.92 * (0.5 + (2.2 - d) * scale).clamp(0., 1.),
                    );
                    over(p, marker, (0.5 + (0.93 - d) * scale).clamp(0., 1.));
                }
            }
        }
        if matches!(self.state, 0 | 1) {
            // Separate the grips when little time is retained. The actual
            // interval, and the mark for the original position, stay exact.
            let extra = (10. - (b - a) * 0.5).max(0.);
            self.handle(&mut pixels, a - extra, self.left)?;
            self.handle(&mut pixels, b + extra, self.right)?;
        }
        Some(Image(pixels))
    }

    fn handle(self, pixels: &mut [u8], centre: f32, hot: f32) -> Option<()> {
        let amount = hot.clamp(0., 1.1);
        let scale = self.scale;
        let width = ((18.5 + amount * 2.5) * scale).round() as usize;
        let height = (((26. + amount * 4.) * scale).round() as usize).min(self.height as usize);
        let x0 = (centre * scale - width as f32 / 2.)
            .round()
            .clamp(0., self.width as f32 - width as f32) as usize;
        let y0 = (self.height as usize - height) / 2;
        let stride = self.width as usize * 4;
        let dark = self.dark != 0;
        let paper = if dark {
            [56., 37., 22.]
        } else {
            [251., 251., 236.]
        };
        let mut surface = Vec::with_capacity(width * height * 4);
        for row in y0..y0 + height {
            let pos = row * stride + x0 * 4;
            for p in pixels[pos..pos + width * 4].chunks_exact(4) {
                let clear = 1. - p[3] as f32 / 255.;
                for c in 0..3 {
                    surface.push((p[c] as f32 + paper[c] * clear + 0.5) as u8);
                }
                surface.push(255);
            }
        }
        let w = width as f32 / scale;
        let h = height as f32 / scale;
        let patch = grip(
            &Level::new(width, height, surface),
            Lens {
                width: width as u32,
                height: height as u32,
                scale,
                scene_width: w,
                scene_height: h,
                inset: 1.5,
                radius: 7.,
                role: 9,
                dark: self.dark,
                ..Lens::default()
            },
        )?;
        let fill = if dark { [97., 74., 47.] } else { [255.; 3] };
        let ink = if dark {
            [217., 251., 150.]
        } else {
            [90., 94., 0.]
        };
        for (j, line) in patch.0.chunks_exact(width * 4).enumerate() {
            let top = (j + y0) * stride + x0 * 4;
            let y = ((j as f32 + 0.5) / scale - h / 2.).abs();
            for (i, src) in line.chunks_exact(4).enumerate() {
                let a = src[3] as f32 / 255.;
                if a == 0. {
                    continue;
                }
                let x = ((i as f32 + 0.5) / scale - w / 2.).abs();
                let ray = std::array::from_fn(|c| src[c] as f32 / a);
                let tint =
                    (0.82 - 0.25 * amount) * ((w / 2. - 2. - x).min(h / 2. - 2. - y)).clamp(0., 1.);
                let colour = mix(ray, fill, tint);
                let d = (x - 1.7).hypot((y - 3.5 - amount).max(0.));
                let line = (0.5 + (0.76 - d) * scale).clamp(0., 1.);
                let pixel = top + i * 4;
                over(&mut pixels[pixel..pixel + 4], mix(colour, ink, line), a);
            }
        }
        Some(())
    }
}

#[unsafe(no_mangle)]
extern "C" fn aud_glass_trim(spec: Trim) -> *mut Image {
    spec.draw()
        .map_or(std::ptr::null_mut(), |v| Box::into_raw(Box::new(v)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moving_either_edge_retains_a_playable_interior() {
        assert_eq!(aud_skip_drag(8000, 1, 0.25), 2);
        assert_eq!(aud_skip_drag(8000, 1, 1.), 6);
        assert_eq!(aud_skip_drag(8001, 1, 1.), 7);
        assert_eq!(aud_skip_drag(3000000, 15, 0.5), 180);
        assert_eq!(aud_skip_drag(8000, 8, 0.), -1);
        assert_eq!(aud_skip_drag(8000, 0, f64::NAN), -1);
        let range = Trim {
            width: 580,
            height: 64,
            scale: 2.,
            start: 0.46,
            end: 0.47,
            pin: 0.36,
            left: 1.,
            ..Default::default()
        };
        let img = range.draw().unwrap();
        assert_eq!(img.0.len(), 580 * 64 * 4);
        assert!(
            img.0
                .chunks_exact(4)
                .all(|p| p[..3].iter().all(|v| *v <= p[3]))
        );
        assert!(Trim { width: 1, ..range }.draw().is_none());
    }
}
