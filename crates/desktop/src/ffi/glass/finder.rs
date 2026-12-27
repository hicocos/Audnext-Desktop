//! The editor and its caret stay native. Only this shallow meniscus moves.
//! Pointer and keyboard have separate light sources, so focus stays visible
//! when the pointer leaves the field.
use super::optics::{mix, offset, over, shoulder, smooth};
use super::{Image, Lens, Scene, length};

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Light {
    focus: f32,
    pointer: f32,
    hover: f32,
    wave: f32,
}

#[unsafe(no_mangle)]
extern "C" fn aud_glass_finder(scene: Option<&Scene>, lens: Lens, light: Light) -> *mut Image {
    scene
        .and_then(|scene| field(scene, lens, light))
        .map_or(std::ptr::null_mut(), |v| Box::into_raw(Box::new(v)))
}

fn field(scene: &Scene, lens: Lens, light: Light) -> Option<Image> {
    let n = length(lens.width, lens.height)?;
    if lens.height > 240
        || lens.width > 3072
        || !(0.25..=4.).contains(&lens.scale)
        || !(1.0..=65536.).contains(&lens.scene_width)
        || !(1.0..=65536.).contains(&lens.scene_height)
        || ![
            lens.left,
            lens.top,
            light.focus,
            light.pointer,
            light.hover,
            light.wave,
        ]
        .iter()
        .all(|f| f.is_finite())
    {
        return None;
    }
    let mut pixels = vec![0; n];
    let w = lens.width as f32 / (2. * lens.scale);
    let h = lens.height as f32 / (2. * lens.scale);
    if h < 5. || w < h {
        return None;
    }
    let night = lens.dark != 0;
    let focus = light.focus.clamp(0., 1.);
    let hover = light.hover.clamp(0., 1.);
    let hot = w * (2. * light.pointer.clamp(0., 1.) - 1.);
    let beam = (w + 80.) * (2. * light.wave.clamp(0., 1.) - 1.);
    let ink = if night {
        [186., 225., 75.]
    } else {
        [92., 113., 0.]
    };
    let milk = if night {
        [55., 37., 15.]
    } else {
        [255., 255., 244.]
    };
    let dx = 1. / lens.scene_width;
    let dy = 1. / lens.scene_height;
    let r = h - 1.;
    let bevel = r * 0.55;
    for (row, line) in pixels.chunks_exact_mut(lens.width as usize * 4).enumerate() {
        let y = (row as f32 + 0.5) / lens.scale - h;
        let v = y / r;
        for (col, px) in line.chunks_exact_mut(4).enumerate() {
            let x = (col as f32 + 0.5) / lens.scale - w;
            let (d, nx, ny) = shoulder(x, y, w - 1., r, r);
            let mask = (d * lens.scale + 0.5).clamp(0., 1.);
            if mask <= 0. {
                continue;
            }
            let slope = (1. - d / bevel).clamp(0., 0.998);
            let near = (x - hot) / 68.;
            let travel = (x - beam + 0.34 * y) / 58.;
            let glow = bell(near) * hover;
            let flash = bell(travel);
            let lift = glow * 0.95 + flash * 0.88;
            let bend = offset(slope, 13. + 4. * focus + 6. * lift);
            // Refract into the moving shoulder. The same local slope that
            // shifts the sampled backdrop controls the specular return.
            let u =
                (lens.left + w + 0.974 * x - nx * bend - 14. * (near * glow + travel * flash)) * dx;
            let z = (lens.top + h + 0.95 * y - ny * bend - 3.5 * v * lift) * dy;
            let blurred = scene.soft.sample(u, z);
            let raw = scene.base.sample(u, z);
            let field = mix(blurred, raw, 0.16 + 0.64 * slope * slope);
            let tint = if night {
                0.48 + 0.12 * focus
            } else {
                0.54 + 0.19 * focus
            };
            let face = mix(field, milk, tint * (1. - 0.56 * slope.powi(2)));
            let edge = ny * -0.87 + nx * -0.49;
            let inner = bell((d - 2.) / 1.8);
            let shade = 0.13 * inner * (1. - 0.49 * edge);
            let face = mix(face, [66., 45., 12.], shade);
            let rim = 1. - smooth((d - 0.2) / 1.15);
            let outline = 1. - smooth((d - 0.65) / 1.3);
            let focus_ink = (outline * 0.94 + inner * 0.09) * focus;
            let base = mix(face, ink, focus_ink.min(1.));
            let return_ray = bell((d - 3.8) / 1.6);
            let skim = 0.12 + 0.61 * rim + 0.32 * return_ray;
            let light = (0.26 + 0.73 * edge.powi(2)) * rim * (1. - focus * 0.94)
                + return_ray * (0.07 + 0.1 * focus) * edge.abs()
                + skim * (0.61 * glow + 0.84 * flash);
            let color = mix(
                base,
                [255.; 3],
                (light * if night { 0.57 } else { 1. }).clamp(0., 1.),
            );
            over(px, color, mask);
        }
    }
    Some(Image(pixels))
}

// The native row supplies the actual name in its own font. The colour seed
// comes from the stable contributor ID, even for two people with one name.
#[unsafe(no_mangle)]
extern "C" fn aud_glass_portrait(seed: u32) -> *mut Image {
    const INK: [[[f32; 3]; 2]; 8] = [
        [[166., 151., 25.], [103., 78., 7.]],
        [[206., 118., 91.], [104., 47., 96.]],
        [[174., 130., 50.], [143., 64., 25.]],
        [[106., 130., 215.], [80., 58., 137.]],
        [[97., 141., 67.], [80., 70., 9.]],
        [[148., 101., 197.], [97., 47., 125.]],
        [[142., 124., 82.], [92., 70., 49.]],
        [[176., 132., 89.], [102., 73., 19.]],
    ];
    let [high, low] = INK[seed as usize % INK.len()];
    let skew = (seed >> 9 & 7) as f32 * 0.11 - 0.37;
    let mut pixels = vec![0; 144 * 144 * 4];
    for (j, line) in pixels.chunks_exact_mut(144 * 4).enumerate() {
        let y = (j as f32 - 68.5) / 65.;
        for (i, px) in line.chunks_exact_mut(4).enumerate() {
            let x = (i as f32 - 71.5) / 65.;
            let r = (x * x + y * y).sqrt();
            let d = 1. - r;
            let mask = (0.5 + d * 65.).clamp(0., 1.);
            if mask < 1. {
                let a = (1. + (d + 0.035 * y) * 12.).clamp(0., 1.);
                over(px, low, 0.30 * a * a);
            }
            if mask == 0. {
                continue;
            }
            let face = mix(high, low, (0.53 + 0.60 * y + 0.18 * x).clamp(0., 1.));
            let slope = (1. - 4.2 * d).max(0.);
            let left = -0.67 * x - 0.74 * y;
            let flash = smooth((left.abs() - 0.50) * 2.);
            let turn = bell((y - 0.81 + skew * x + 0.55 * x * x) * 7.2);
            let shine = bell((y + 0.74 - 0.48 * x * x) * 20.) * bell((x + 0.27) * 1.9);
            let glaze = (0.5 * turn + shine * 0.7) * r.powi(2);
            let base = mix(face, [43., 27., 13.], (1. - slope) * slope * 1.2);
            let color = mix(
                base,
                [255.; 3],
                (0.15 * left.max(0.).powi(3) + glaze + slope.powi(6) * (0.35 + 0.61 * flash))
                    .min(1.),
            );
            over(px, color, mask);
        }
    }
    Box::into_raw(Box::new(Image(pixels)))
}

fn bell(v: f32) -> f32 {
    (1. - v * v).max(0.).powi(3)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ffi::glass::Level;
    #[test]
    fn search_light_bends_the_background_locally_and_keeps_a_stable_focus() {
        let mut data = vec![255; 500 * 80 * 4];
        for (i, p) in data.chunks_exact_mut(4).enumerate() {
            if i % 20 < 10 {
                p[..3].fill(32);
            }
        }
        let image = Scene::new(Level::new(500, 80, data));
        let spec = Lens {
            width: 320,
            height: 42,
            left: 70.,
            top: 10.,
            scale: 1.,
            scene_width: 500.,
            scene_height: 80.,
            ..Default::default()
        };
        let light = Light {
            focus: 1.,
            pointer: 0.25,
            ..Default::default()
        };
        let rest = field(&image, spec, light).unwrap();
        let moved = field(&image, spec, Light { hover: 1., ..light }).unwrap();
        assert_ne!(rest.0, moved.0);
        for (a, b) in rest
            .0
            .chunks_exact(320 * 4)
            .zip(moved.0.chunks_exact(320 * 4))
        {
            assert_eq!(a[160 * 4..], b[160 * 4..]);
        }
        assert_eq!(rest.0[3], 0);
        assert!(
            field(
                &image,
                spec,
                Light {
                    pointer: f32::NAN,
                    ..light
                }
            )
            .is_none()
        );
        assert!(field(&image, Lens { width: 1, ..spec }, light).is_none());
    }
}
