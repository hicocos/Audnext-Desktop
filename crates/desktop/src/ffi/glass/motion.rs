//! Exact response of a damped spring while the target stays fixed. Timers
//! supply elapsed seconds, not frame numbers. A new target keeps the current
//! velocity so an early release or reversal needs no special animation.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Spring {
    value: f64,
    velocity: f64,
}

#[unsafe(no_mangle)]
extern "C" fn aud_glass_step(s: Spring, goal: f64, dt: f64, curve: u32) -> Spring {
    if !goal.is_finite() {
        return Spring::default();
    }
    let rest = Spring {
        value: goal,
        velocity: 0.,
    };
    if !s.value.is_finite() || !s.velocity.is_finite() || !(0.0..0.25).contains(&dt) {
        return rest;
    }
    let (decay, frequency, epsilon) = match curve {
        1 => (16., 12., 0.001),  // Soft arrival of a reflection.
        2 => (22., 25., 0.001),  // Quick compression under the finger.
        3 => (17., 15., 0.025),  // Navigation, in logical points.
        4 => (23., 18., 0.001),  // Leaving a surface.
        5 => (15., 8., 0.001),   // Reading, in line units.
        _ => (17., 17., 0.0001), // Grip, selection or readout.
    };
    let distance = s.value - goal;
    let atten = (-decay * dt).exp();
    let (sin, cos) = (frequency * dt).sin_cos();
    let phase = (s.velocity + decay * distance) / frequency;
    let offset = atten * (distance * cos + phase * sin);
    let velocity = atten * (s.velocity * cos - (frequency * distance + decay * phase) * sin);
    if !offset.is_finite()
        || !velocity.is_finite()
        || offset.abs() + velocity.abs() / frequency < epsilon
    {
        return rest;
    }
    Spring {
        value: goal + offset,
        velocity,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elapsed_time_controls_travel_on_slow_fast_and_irregular_displays() {
        for curve in 0..=5 {
            let start = Spring {
                value: -8.,
                velocity: 12.,
            };
            let reference = aud_glass_step(start, 24., 0.2, curve);
            for frames in [6, 12, 24, 33] {
                let mut sample = start;
                for _ in 0..frames {
                    sample = aud_glass_step(sample, 24., 0.2 / frames as f64, curve);
                }
                assert!((reference.value - sample.value).abs() < 1e-10);
                assert!((reference.velocity - sample.velocity).abs() < 1e-10);
            }
            let mut sample = start;
            for dt in [0.009, 0.022, 0.040, 0.011, 0.118] {
                sample = aud_glass_step(sample, 24., dt, curve);
            }
            assert!((reference.value - sample.value).abs() < 1e-10);
            let reverse = aud_glass_step(sample, -8., 0., curve);
            assert!((sample.value - reverse.value).abs() < 1e-10);
            assert!((sample.velocity - reverse.velocity).abs() < 1e-10);
            for _ in 0..100 {
                sample = aud_glass_step(sample, -8., 1. / 60., curve);
            }
            assert_eq!(sample.value, -8.);
            assert_eq!(sample.velocity, 0.);
            for dt in [0.4, -2., f64::NAN, f64::INFINITY] {
                assert_eq!(aud_glass_step(start, 24., dt, curve).value, 24.);
            }
        }
    }
}
