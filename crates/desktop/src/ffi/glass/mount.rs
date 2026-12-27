//! Light behind an album cover. The lens frame is in points relative to the
//! visible artwork, with a centred aspect-fill crop of the original image.
//! This is one cached, transparent layer. Neither title nor controls are
//! baked in, so moving between pages never requires a screenshot.
use super::optics::{mix, over, shoulder};
use super::{Image, Lens, Scene, length};

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn bell(x: f32) -> f32 {
    (1. - x * x).max(0.).powi(3)
}

pub(super) fn render(art: &Scene, lens: Lens) -> Option<Image> {
    let w = lens.scene_width;
    let h = lens.scene_height;
    if !(0.25..=4.).contains(&lens.scale)
        || !(10.0..=2048.).contains(&w)
        || !(10.0..=2048.).contains(&h)
        || !(-4096.0..=4096.).contains(&lens.left)
        || !(-4096.0..=4096.).contains(&lens.top)
        || !(0.0..=128.).contains(&lens.radius)
    {
        return None;
    }
    let mut pixels = vec![0; length(lens.width, lens.height)?];
    let reflected = lens.role == 29;
    let focus = lens.role == 25 || (reflected && lens.inset == 1.);
    let dark = focus || lens.dark != 0;
    let scale = lens.scale;
    let hw = w * 0.5;
    let hh = h * 0.5;
    let radius = lens.radius.min(hw.min(hh));
    let frame_w = lens.width as f32 / scale;
    let frame_h = lens.height as f32 / scale;
    let zoom = (w / art.base.width as f32).max(h / art.base.height as f32);
    let sx = 1. / (art.base.width as f32 * zoom);
    let sy = 1. / (art.base.height as f32 * zoom);
    let depth = (w * 0.018).clamp(2.4, 5.5);
    let spread = w * if focus { 0.52 } else { 0.44 };
    let ink = if dark {
        [20., 12., 3.]
    } else {
        [64., 43., 22.]
    };

    for (j, line) in pixels.chunks_exact_mut(4 * lens.width as usize).enumerate() {
        let py = (j as f32 + 0.5) / scale;
        let y = lens.top + py - hh;
        let edge_y = ease(py.min(frame_h - py) / if focus { 36. } else { 16. });
        let foot = y - hh;
        // Light can travel farther sideways than down into the text.
        let fall = ease(1. - foot / (0.15 * h).clamp(20., 54.));
        if fall == 0. {
            continue;
        }
        for (i, px) in line.chunks_exact_mut(4).enumerate() {
            let x0 = (i as f32 + 0.5) / scale;
            let x = lens.left + x0 - hw;
            let (inside, nx, ny) = shoulder(x, y, hw, hh, radius);
            if inside > 1. || inside < -spread {
                continue;
            }
            let outer = (-inside).max(0.);
            let edge = edge_y * ease(x0.min(frame_w - x0) / if focus { 46. } else { 16. });
            let side = x / hw;
            let along = y / hh;
            let spot = ease(1.21 - 0.34 * (side * side + 0.82 * along * along));
            let diffuse = bell(outer / spread) * edge * fall * spot;
            if diffuse < 0.001 {
                continue;
            }
            // Sample the blurred print inside the rim. Reflected rays
            // reverse direction below the bottom of the jacket.
            let u = 0.5 + (x - outer * nx * 0.9) * sx * 0.92;
            let v = 0.5 + (y - outer * ny * 0.9) * sy * 0.90;
            let light = art.frost.sample(u, v);
            let luma = light[0] * 0.072 + light[1] * 0.715 + light[2] * 0.213;
            if reflected {
                // This second, cached layer contains *only* the grazing light.
                // Output energy must never modulate the print or its shadow.
                let grazing = bell((along + side * 0.52 + 0.08) * 0.83);
                let near_edge = bell((outer - depth * 0.68) / (depth * 0.89));
                let pigment = light.map(|c| {
                    let source = 0.63 * c + 0.66 * (c - luma);
                    (source + if dark { 129. } else { 93. }).clamp(40., 255.)
                });
                let pool = (0.16 + 0.84 * grazing) * if dark { 0.39 } else { 0.23 };
                over(px, pigment, diffuse * pool);
                let specular = bell((along * 0.78 - side * 0.58 + 0.11) * 1.8);
                over(
                    px,
                    [255., 255., 245.],
                    near_edge * (0.22 + 0.47 * specular) * edge,
                );
                continue;
            }
            let lamp = light.map(|c| (c + (c - luma) * 0.46 + 31.).clamp(0., 255.));
            let beam = (0.88 - 0.19 * along - 0.16 * side).min(1.);
            over(px, lamp, diffuse * beam * if dark { 0.33 } else { 0.34 });
            let shadow = (outer - ny * depth * 1.40).max(0.);
            over(
                px,
                ink,
                edge * fall * bell(shadow / (depth * 6.8)) * if dark { 0.48 } else { 0.21 },
            );
            if foot > 0. && x.abs() < hw {
                let k = ease((hw - x.abs()) / (radius + foot));
                let colour = art.soft.sample(0.5 + x * sx, 0.5 + (hh - foot) * sy);
                over(px, colour, 0.17 * edge * fall.powi(2) * k);
            }
            // A narrow clear flange catches two grazing lights. Its curved
            // side returns adjacent artwork, leaving the print untouched.
            if outer > depth + 1. {
                continue;
            }
            let shape = (outer / depth).clamp(0., 1.);
            let contour = (0.5 + (depth - outer) * scale).clamp(0., 1.);
            let facing = nx * (-0.60) - ny * 0.8;
            let light = (0.18 + 0.82 * facing.abs().powi(4)) * (0.85 + 0.15 * facing);
            let bend = depth * (1.2 + (shape - 0.4).powi(2) * 5.);
            let lookup = art.soft.sample(
                0.5 + (x - nx * (outer + bend)) * sx,
                0.5 + (y - ny * (outer + bend)) * sy,
            );
            let reflected = mix(lookup, ink, 0.09 + 0.48 * (1. - shape).powi(2));
            over(px, reflected, 0.44 * contour);
            let rim = bell((depth - outer - 0.53) / 1.06);
            let caustic = bell((shape - 0.56) / 0.39);
            let flash = bell((nx * 0.8 - ny * 0.6) * 3.);
            over(
                px,
                [255., 255., 249.],
                (rim * (0.35 + 0.56 * light) + caustic * (0.06 + 0.23 * light + 0.29 * flash))
                    * contour,
            );
        }
    }
    Some(Image(pixels))
}

/// Eight 25 ms post-gain windows, newest byte first. Blend a short peak
/// into the weighted mean so a single click cannot flash the entire edge.
#[unsafe(no_mangle)]
extern "C" fn aud_glass_light_level(history: u64) -> f64 {
    let levels = history.to_le_bytes();
    let mean = levels
        .iter()
        .enumerate()
        .map(|(index, &v)| (8 - index) as f64 * f64::from(v))
        .sum::<f64>()
        / (36. * 255.);
    let peak = f64::from(*levels.iter().max().unwrap_or(&0)) / 255.;
    let normalized = ((0.82 * mean + 0.18 * peak - 0.04) / 0.84).clamp(0., 1.);
    normalized * (1.24 - 0.24 * normalized)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn illumination_is_bounded_and_has_no_silent_animation() {
        assert_eq!(aud_glass_light_level(0), 0.);
        assert_eq!(aud_glass_light_level(u64::MAX), 1.);
        assert!(aud_glass_light_level(255) > aud_glass_light_level(255 << 56));
        assert!(aud_glass_light_level(255) < 0.5);
        let uniform = |v| aud_glass_light_level(u64::from_le_bytes([v; 8]));
        assert!(uniform(127) > uniform(62));
        assert!(uniform(1) < 0.01);
    }
}
