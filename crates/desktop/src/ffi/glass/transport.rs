//! Playback feedback occupies the face of a 48 pt disc. Its two halves
//! share a sloping edge at rest, then separate into the two pause strokes.
//! Neither the pointer nor an animation is allowed to change playback.
use super::Image;
use std::f32::consts::{PI, TAU};

const SIDE: usize = 96;
const TRAVEL: f32 = 225.;
const FLASH: f32 = 480.;
const LOADING: f32 = 1220.;

fn lerp(a: f32, b: f32, ratio: f32) -> f32 {
    a + (b - a) * ratio
}

#[derive(Clone, Copy)]
struct Pose {
    pause: f32,
    energy: f32,
    shine: (f32, f32),
    waiting: Option<(f32, f32)>,
}

impl Pose {
    fn new(state: i32, from: f32, elapsed_ms: i32) -> Option<Self> {
        if !(0..=4).contains(&state) || !from.is_finite() {
            return None;
        }
        let still = elapsed_ms < 0;
        let ms = if still { FLASH } else { elapsed_ms as f32 };
        let t = (ms / TRAVEL).min(1.);
        let goal = if matches!(state, 1 | 2) { 1. } else { 0. };
        let pause = lerp(from.clamp(0., 1.), goal, t * t * (3. - 2. * t));
        let f = (ms / FLASH).min(1.);
        let energy = if f < 1. { (PI * f).sin() } else { 0. };
        let angle = -2.6 + 5.65 * (1. - (1. - f).powi(2));
        let waiting = (state == 1).then(|| {
            let phase = if still { 0. } else { (ms % LOADING) / LOADING };
            (TAU * phase - 0.8).sin_cos()
        });
        Some(Self {
            pause,
            energy,
            shine: angle.sin_cos(),
            waiting,
        })
    }
}

// A rounded trapezoid is the union of a convex core and its edge discs.
// Mirror on the horizontal axis. Only the top and two upright edges can
// be nearest. Squared distances avoid per-pixel trigonometry.
struct Stroke {
    left: f32,
    right: f32,
    top_left: f32,
    top_right: f32,
    radius: f32,
    inv_len_sq: f32,
}

impl Stroke {
    fn new(right: bool, p: f32) -> Self {
        let a = 7.15;
        let b = 0.02;
        let split = lerp(a, b, 5.9 / 12.85);
        let (x0, x1, y0, y1, center) = if right {
            (0.55, 7.50, split, b, 5.03)
        } else {
            (-5.35, 0.55, a, split, -5.03)
        };
        let left = lerp(x0, center - 0.48, p);
        let right = lerp(x1, center + 0.48, p);
        let top_left = lerp(y0, 6.35, p);
        let top_right = lerp(y1, 6.35, p);
        let inv_len_sq = 1. / ((right - left).powi(2) + (top_right - top_left).powi(2));
        Self {
            left,
            right,
            top_left,
            top_right,
            radius: lerp(1.86, 2.46, p),
            inv_len_sq,
        }
    }

    fn alpha(&self, x: f32, y: f32) -> f32 {
        let y = y.abs();
        let a = x - self.left;
        let b = y - self.top_left;
        let w = self.right - self.left;
        let h = self.top_right - self.top_left;
        if a >= 0. && a <= w && b * w <= h * a {
            return 1.;
        }
        let t = ((a * w + b * h) * self.inv_len_sq).clamp(0., 1.);
        let edge = (a - t * w).powi(2) + (b - t * h).powi(2);
        let left = a * a + b.max(0.).powi(2);
        let right = (x - self.right).powi(2) + (y - self.top_right).max(0.).powi(2);
        let d = left.min(right).min(edge).sqrt();
        (0.5 + 2. * (self.radius - d)).clamp(0., 1.)
    }
}

fn render(pose: Pose) -> Image {
    let p = pose.pause;
    let left = Stroke::new(false, p);
    let right = Stroke::new(true, p);
    let scale = 1. - 0.106 * (4. * p * (1. - p));
    let mut data = vec![0; SIDE * SIDE * 4];
    for (index, pixel) in data.chunks_exact_mut(4).enumerate() {
        let x = (index % SIDE) as f32 * 0.5 - 23.75;
        let y = (index / SIDE) as f32 * 0.5 - 23.75;
        let radius = x.hypot(y);
        let alpha = if radius < 13. {
            left.alpha(x / scale, y / scale)
                .max(right.alpha(x / scale, y / scale))
        } else if let Some((sin, cos)) = pose.waiting
            && (14.5..18.).contains(&radius)
        {
            let dot = (x * cos + y * sin) / radius;
            let arc = ((dot - 0.26) * 8.5 + 0.5).clamp(0., 1.);
            (0.21 + arc * 0.74) * (2.2 - 2. * (radius - 16.25).abs()).clamp(0., 1.)
        } else if pose.energy > 0. && radius > 18. {
            let (sin, cos) = pose.shine;
            let facing = ((x * cos + y * sin) / radius).max(0.);
            let glint = (1.97 - 2. * (radius - 22.54).abs()).clamp(0., 1.);
            let haze = (1. - (radius - 21.6).abs() / 3.25).max(0.);
            pose.energy * (0.86 * glint * facing.powi(14) + 0.13 * haze * facing.powi(4))
        } else {
            0.
        };
        pixel.fill((alpha * 255. + 0.5) as u8);
    }
    Image(data)
}

#[unsafe(no_mangle)]
extern "C" fn aud_glass_play(
    state: i32,
    from: f32,
    elapsed_ms: i32,
    current: Option<&mut f32>,
) -> *mut Image {
    let Some(pose) = Pose::new(state, from, elapsed_ms) else {
        return std::ptr::null_mut();
    };
    if let Some(mix) = current {
        *mix = pose.pause;
    }
    Box::into_raw(Box::new(render(pose)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transitions_start_at_the_visible_shape_and_settle() {
        let start = Pose::new(2, 0., 104).unwrap();
        let reversed = Pose::new(3, start.pause, 0).unwrap();
        assert!((0.3..0.6).contains(&start.pause));
        assert_eq!(start.pause, reversed.pause);
        let still = Pose::new(3, start.pause, -1).unwrap();
        let done = Pose::new(3, start.pause, 480).unwrap();
        assert_eq!(render(done).0, render(still).0);
        let play = render(still);
        let pause = render(Pose::new(2, 0., -1).unwrap());
        let center = (SIDE * 48 + 48) * 4;
        assert_eq!(play.0[center], 255);
        assert_eq!(pause.0[center], 0);
        assert!(Pose::new(-1, 0., 0).is_none());
        assert!(Pose::new(2, f32::NAN, 0).is_none());
    }
}
