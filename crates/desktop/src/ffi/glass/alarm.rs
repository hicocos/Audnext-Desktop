//! The timer's glass medallion mirrors its adjacent local-time label. The
//! player keeps the monotonic deadline. The face has no timer of its own.
use super::Image;
use super::optics::{mix, over};
use std::f32::consts::TAU;

const SIDE: usize = 144;

fn hand(angle: f32, length: f32, radius: f32) -> impl Fn(f32, f32) -> f32 {
    let (dx, c) = angle.sin_cos();
    move |x, y| {
        let t = (x * dx - y * c).clamp(-0.11, length);
        let d = (x - t * dx).hypot(y + t * c);
        (0.5 + (radius - d) * 60.).clamp(0., 1.)
    }
}

fn draw(minutes: Option<u32>) -> Image {
    let time = (minutes.unwrap_or_default() % 720) as f32;
    let hour = hand(time * TAU / 720., 0.39, 0.062);
    let minute = hand(time * TAU / 60., 0.60, 0.045);
    let mut data = vec![0; 4 * SIDE * SIDE];
    let dusk = minutes.is_none();
    let light = if dusk {
        [185., 109., 87.]
    } else {
        [158., 164., 8.]
    };
    let dark = if dusk {
        [102., 49., 32.]
    } else {
        [86., 60., 2.]
    };
    let points: [_; 12] = std::array::from_fn(|i| (TAU / 12. * i as f32).sin_cos());
    for (j, line) in data.chunks_exact_mut(SIDE * 4).enumerate() {
        let y = (j as f32 - 68.5) / 63.;
        for (i, out) in line.chunks_exact_mut(4).enumerate() {
            let x = (i as f32 - 71.5) / 63.;
            let r = x.hypot(y);
            let edge = (0.5 + (1. - r) * 63.).clamp(0., 1.);
            if edge < 1. {
                let drop = ((1.13 - x.hypot(y - 0.043)) * 6.3).clamp(0., 1.);
                over(out, dark, 0.45 * drop * drop);
            }
            if edge == 0. {
                continue;
            }
            let rise = (0.52 - 0.57 * y - 0.24 * x).clamp(0., 1.);
            let face = mix(dark, light, rise);
            let border = ((r - 0.9) * 10.).clamp(0., 1.);
            let side = (0.47 * x + 0.88 * y).abs();
            let gleam = (1. - ((y + 0.79 - x * x * 0.51) * 6.).abs()).max(0.);
            let foot = (1. - ((y - 0.86 + x * x * 0.62) * 7.2).abs()).max(0.);
            let dot = (1. - 25. * ((x + 0.45).powi(2) + (y + 0.68).powi(2))).max(0.);
            let flash = 0.17 * gleam.powi(2) * rise
                + 0.21 * foot.powi(2)
                + 0.36 * dot.powi(2)
                + border.powi(3) * (0.2 + 0.57 * side.powi(2));
            let shaded = mix(face, [32., 20., 5.], border * (1. - border) * 0.83);
            let body = mix(shaded, [253., 255., 244.], flash.min(1.));
            over(out, body, edge);
            if dusk {
                let moon = ((0.55 - (x + 0.09).hypot(y - 0.04)) * 63.).clamp(0., 1.)
                    * (((x - 0.16).hypot(y + 0.18) - 0.48) * 63.).clamp(0., 1.);
                let star =
                    ((0.18 - (x - 0.29).abs() - (y + 0.25).abs() * 0.79) * 63.).clamp(0., 1.);
                over(out, [222., 245., 255.], moon.max(star));
            } else if r > 0.64 && r < 0.9 {
                for (k, &(dx, dy)) in points.iter().enumerate() {
                    let major = k % 3 == 0;
                    let gap = (x - 0.773 * dx).hypot(y + 0.773 * dy);
                    let size = if major { 0.048 } else { 0.03 };
                    let tick = ((size - gap) * 63. + 0.5).clamp(0., 1.);
                    over(
                        out,
                        [248., 255., 221.],
                        tick * if major { 0.95 } else { 0.67 },
                    );
                }
            } else {
                over(out, [255.; 3], hour(x, y).max(minute(x, y)));
            }
        }
    }
    Image(data)
}

#[unsafe(no_mangle)]
extern "C" fn aud_glass_alarm(minutes: i32) -> *mut Image {
    let time = match minutes {
        -1 => None,
        0..1440 => Some(minutes as u32),
        _ => return std::ptr::null_mut(),
    };
    Box::into_raw(Box::new(draw(time)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wall_clock_is_twelve_hour_and_the_moon_has_no_deadline() {
        let morning = draw(Some(495));
        let evening = draw(Some(1215));
        let moon = draw(None);
        assert_eq!(moon.0.len(), SIDE * SIDE * 4);
        assert_ne!(moon.0, morning.0);
        assert!(
            morning
                .0
                .iter()
                .zip(evening.0)
                .all(|(a, b)| a.abs_diff(b) <= 1)
        );
        assert!(aud_glass_alarm(-2).is_null());
        assert!(aud_glass_alarm(1440).is_null());
        assert!(
            moon.0
                .chunks_exact(4)
                .all(|p| p[..3].iter().all(|v| *v <= p[3]))
        );
    }
}
