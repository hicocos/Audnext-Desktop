//! An original print for books without supplied art. Its binding uses
//! the same six inks as the shelf. Only the palette, moon and folds vary.
//! No text, identifiers, or site data are written into the PNG.
use std::io::Cursor;

type Ink = [f32; 3];
const PAPER: Ink = [255., 244., 218.];
const NIGHT: Ink = [6., 16., 34.];
const INKS: [Ink; 6] = [
    [27., 96., 101.],
    [82., 74., 123.],
    [48., 83., 124.],
    [133., 75., 65.],
    [53., 94., 85.],
    [116., 71., 99.],
];

fn mix(a: Ink, b: Ink, t: f32) -> Ink {
    let k = t.clamp(0., 1.);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k)
}

pub(super) fn print(key: &str) -> Option<Vec<u8>> {
    // Audio editions share the same illustration.
    let item = key.split('/').next()?;
    let seed = item.bytes().fold(2166136261u32, |n, c| {
        (n ^ u32::from(c)).wrapping_mul(16777619)
    });
    let ink = INKS[seed as usize % INKS.len()];
    let point = |shift: u32| ((seed >> shift) & 255) as f32 / 255.;
    let cx = 0.34 + 0.32 * point(8);
    let cy = 0.32 + 0.11 * point(16);
    let radius = 0.115 + 0.04 * point(24);
    let phase = point(0) * 3.;
    let shadow = mix(ink, NIGHT, 0.7);
    let blue = mix(ink, [99., 229., 239.], 0.46);
    let rings = [1.24, 1.84, 2.75].map(|scale| radius * scale);
    let lights = [1, 2].map(|idx| {
        let angle = if idx == 1 {
            -2.54 + phase * 0.24
        } else {
            -1.25 + phase * 0.38
        };
        (cx + rings[idx] * angle.cos(), cy + rings[idx] * angle.sin())
    });
    let mut page = image::RgbImage::new(384, 480);
    for x in 0..384 {
        let u = (x as f32 + 0.5) / 384.;
        // Heights are in page widths, so the moon stays circular.
        let folds: [f32; 5] = std::array::from_fn(|i| {
            let j = i as f32;
            0.61 + j * 0.098
                + 0.091 * (u * (3.25 + j * 0.45) + phase + 2.2 * j).sin()
                + 0.036 * (u * 7.2 + phase * 0.8 - j).sin()
        });
        for y in 0..480 {
            let v = (y as f32 + 0.5) / 384.;
            let dx = u - cx;
            let dy = v - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let sky = mix(shadow, ink, v * 1.94 + 0.085);
            let mut c = mix(sky, PAPER, 0.86 * (1. - dist * 1.72).max(0.).powi(2));
            let orb = mix(
                [255., 254., 234.],
                [255., 188., 128.],
                0.55 + dy * 3.2 + dx * 0.94,
            );
            c = mix(c, orb, 0.5 + (radius - dist) * 384.);
            for (n, ring) in rings.into_iter().enumerate() {
                c = mix(
                    c,
                    PAPER,
                    (1. - (dist - ring).abs() * 384.).max(0.) * (0.39 - 0.1 * n as f32),
                );
            }
            for (n, (px, py)) in lights.iter().enumerate() {
                let led = (u - px).powi(2) + (v - py).powi(2);
                let k = if n == 0 { 0.011 } else { 0.006 };
                c = mix(c, PAPER, 0.5 + (k - led.sqrt()) * 384.);
            }
            for (i, &edge) in folds.iter().enumerate() {
                let depth = v - edge;
                if depth < -0.003 {
                    continue;
                }
                let slope = (depth * 4.5).clamp(0., 1.);
                let base = mix(
                    [blue, ink, blue, shadow, ink][i],
                    NIGHT,
                    0.12 * i as f32 + 0.24 * slope,
                );
                let gleam = (1. - depth * 22.).max(0.).powi(2);
                let body = mix(base, c, 0.18 + 0.24 * gleam);
                let stripe = mix(
                    body,
                    PAPER,
                    0.24 * gleam + 0.58 * (1. - depth.abs() * 265.).max(0.),
                );
                c = mix(c, stripe, 0.5 + depth * 384.);
            }
            let spine = (1. - (u - 0.042).abs() * 120.).max(0.);
            c = mix(c, NIGHT, 0.27 * spine + (0.045 - u).max(0.) * 6.);
            page.put_pixel(x, y, image::Rgb(c.map(|n| n.round() as u8)));
        }
    }
    let mut bytes = Cursor::new(Vec::new());
    page.write_to(&mut bytes, image::ImageFormat::Png).ok()?;
    Some(bytes.into_inner())
}

#[cfg(test)]
mod tests {
    use super::super::{aud_album_cover, aud_album_free, aud_album_jacket, export_album};

    #[test]
    fn a_missing_cover_has_a_stable_display_print_but_no_source_image() {
        let detail = crate::album::Detail {
            title: "Example".into(),
            credits: String::new(),
            description: String::new(),
            tracks: vec![],
            key: "tree/a".into(),
            target: -1,
            duration: 0,
            unavailable: "",
        };
        let ptr = export_album((detail, None));
        let album = unsafe { ptr.as_ref() };
        assert!(aud_album_cover(album).is_null());
        let print = unsafe { aud_album_jacket(album).as_ref() }.unwrap();
        assert_eq!(print.0, super::print("tree/b").unwrap());
        let page = image::load_from_memory(&print.0).unwrap();
        assert_eq!((page.width(), page.height()), (384, 480));
        unsafe { aud_album_free(ptr) };
    }
}
