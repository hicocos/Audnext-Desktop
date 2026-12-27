//! A white resting knob opens into a lens when held or crossing the switch.
//! The lens refracts the tinted track painted in this very frame.
use super::optics::{self, mix, over};
use super::{Image, Lens, Level};
use std::f32::consts::PI;

const SCALE: f32 = 3.;
const WIDTH: usize = 156;
const HEIGHT: usize = 96;

fn draw(value: f32, press: f32, hover: f32, dark: bool) -> Option<Image> {
    if ![value, press, hover].iter().all(|f| f.is_finite()) {
        return None;
    }
    let position = value.clamp(-0.045, 1.045);
    let value = position.clamp(0., 1.);
    let contact = press.clamp(0., 1.);
    let hover = hover.clamp(0., 1.);
    let phase = (PI * value).sin().max(0.);
    let open = 1. - (1. - phase) * (1. - contact * 0.8);
    let paper = if dark { [56., 39., 20.] } else { [250.; 3] };
    let idle = if dark {
        [109., 92., 69.]
    } else {
        [198., 192., 174.]
    };
    let active = if dark {
        [148., 166., 24.]
    } else {
        [109., 124., 4.]
    };
    let tint = mix(idle, active, value);
    let mut pixels = vec![0; WIDTH * HEIGHT * 4];
    let mut source = Vec::with_capacity(pixels.len());
    for (j, row) in pixels.chunks_exact_mut(WIDTH * 4).enumerate() {
        let y = (j as f32 + 0.5) / SCALE - 16.;
        for (i, pixel) in row.chunks_exact_mut(4).enumerate() {
            let x = (i as f32 + 0.5) / SCALE - 26.;
            let (d, nx, ny) = optics::shoulder(x, y, 24., 13.25, 13.25);
            let cover = (0.5 + d * SCALE).clamp(0., 1.);
            let edge = 1. - (d * 0.83).clamp(0., 1.);
            let cavity = (1. - d * 0.27).clamp(0., 1.);
            let side = nx * (value * 1.4 - 0.70) - ny * 0.78;
            let shade = 0.08 * cavity + edge * (0.12 + 0.08 * ny);
            let light = 0.11 * (0.5 - y / 27.).max(0.).powi(3)
                + (edge * 0.30 + hover * 0.06) * side.max(0.).powi(3);
            let ink = mix(mix(tint, [45., 33., 0.], shade), [255.; 3], light);
            over(pixel, ink, cover);
            source.extend(mix(paper, ink, cover).map(|v| (v + 0.5) as u8));
            source.push(255);
        }
    }
    let source = Level::new(WIDTH, HEIGHT, source);
    let stretch = contact * (1. - phase);
    let center = 15.25 + 21.5 * position + (1. - 2. * value) * 2.25 * stretch;
    let w = 22. + 8.6 * phase + 4.5 * stretch + 0.55 * hover;
    let h = 22. + 2.4 * phase - stretch + 0.55 * hover;
    let inset = 2.5;
    let width = ((w + 2. * inset) * SCALE).round() as usize;
    let height = ((h + 2. * inset) * SCALE).round() as usize;
    let start = ((center * SCALE - width as f32 / 2.).round() as usize).min(WIDTH - width);
    let top = (HEIGHT - height) / 2;
    let lens = Lens {
        width: width as u32,
        height: height as u32,
        scale: SCALE,
        scene_width: 52.,
        scene_height: 32.,
        left: start as f32 / SCALE,
        top: top as f32 / SCALE,
        radius: h * 0.5,
        inset,
        role: 9,
        dark: 0,
    };
    let image = optics::grip(&source, lens)?;
    for (j, row) in image.0.chunks_exact(width * 4).enumerate() {
        let y = (j as f32 + 0.5 - height as f32 * 0.5) / SCALE;
        for (i, p) in row.chunks_exact(4).enumerate() {
            let alpha = p[3] as f32 / 255.;
            if alpha == 0. {
                continue;
            }
            let x = (i as f32 + 0.5 - width as f32 * 0.5) / SCALE;
            let (d, nx, ny) = optics::shoulder(x, y, w * 0.5, h * 0.5, h * 0.5);
            let mut ink = std::array::from_fn(|k| p[k] as f32 / alpha);
            if d >= 0. {
                let edge = (1. - d * 0.52).clamp(0., 1.);
                let highlight = (nx * (1.3 * value - 0.65) - ny).clamp(0., 1.);
                let body = (0.963 - open * 0.78 - hover * 0.035) * (1. - edge * 0.62);
                ink = mix(ink, [255.; 3], body);
                ink = mix(ink, [255.; 3], edge * (0.26 + highlight * 0.7));
            }
            let at = ((top + j) * WIDTH + start + i) * 4;
            over(&mut pixels[at..at + 4], ink, alpha);
        }
    }
    Some(Image(pixels))
}

#[unsafe(no_mangle)]
extern "C" fn aud_glass_switch(phase: f32, press: f32, hover: f32, dark: u32) -> *mut Image {
    draw(phase, press, hover, dark != 0)
        .map_or(std::ptr::null_mut(), |image| Box::into_raw(Box::new(image)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn on_and_off_are_distinct_and_the_travelling_lens_is_clear() {
        let red = |image: &Image, x| image.0[(48 * WIDTH + x) * 4 + 2];
        for dark in [false, true] {
            let off = draw(0., 0., 0., dark).unwrap();
            let on = draw(1., 0., 0., dark).unwrap();
            let halfway = draw(0.5, 1., 1., dark).unwrap();
            assert!(red(&off, 45) > 242 && red(&on, 45) < 70);
            assert!(red(&off, 111) < 192 && red(&on, 111) > 242);
            assert!(red(&halfway, 78) < 210);
            for phase in [-10., 0.25, 0.5, 0.75, 10.] {
                let image = draw(phase, 1., 1., dark).unwrap();
                assert_eq!(image.0.len(), WIDTH * HEIGHT * 4);
                assert_eq!(image.0[3], 0);
                assert!(
                    image
                        .0
                        .chunks_exact(4)
                        .all(|p| p[0..3].iter().all(|v| *v <= p[3]))
                );
            }
        }
        assert!(aud_glass_switch(f32::NAN, 0., 0., 0).is_null());
    }
}
