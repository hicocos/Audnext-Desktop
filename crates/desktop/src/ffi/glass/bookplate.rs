//! A publisher-neutral binding used while a cover is unavailable. The twelve
//! prints carry no account data or lettering. The native label stays sharp
//! under screen scaling and occupies the dark central field.
use super::Image;
use super::optics::{mix, smooth};

const W: usize = 256;
const H: usize = 312;
type Bgr = [f32; 3];
const PAPER: Bgr = [223., 250., 255.];
const BASE: Bgr = [28., 17., 12.];
const STOCK: [(Bgr, Bgr); 6] = [
    ([85., 79., 15.], [178., 217., 78.]),
    ([119., 61., 64.], [190., 160., 226.]),
    ([117., 69., 35.], [235., 182., 97.]),
    ([52., 63., 122.], [122., 174., 251.]),
    ([66., 89., 44.], [131., 210., 182.]),
    ([93., 49., 112.], [192., 146., 246.]),
];

fn sheen(x: f32, radius: f32) -> f32 {
    (1. - (x / radius).powi(2)).max(0.).powi(2)
}

#[unsafe(no_mangle)]
pub(super) extern "C" fn aud_glass_bookplate(index: u32) -> *mut Image {
    let (paper, highlight) = STOCK[index as usize % STOCK.len()];
    let reverse = index % 12 >= 6;
    let mut data = vec![0; W * H * 4];
    // Work in print coordinates. The wave crests are independent of y.
    for i in 0..W {
        let x = (i as f32 + 0.5) / 2.;
        let u = if reverse { 128. - x } else { x };
        let wave = |a: f32| {
            let long = (u * 0.041 + 0.71 * a).sin();
            let short = (u * 0.088 + 1.3 * a).cos();
            116. + 14. * a + 8.5 * long + 4. * short
        };
        let ridges = [wave(0.), wave(1.), wave(2.)];
        let spine_dark = 0.39 * sheen(x - 7.4, 2.2) + 0.33 * sheen(x, 2.4);
        let spine_light = 0.31 * sheen(x - 3., 4.2) + 0.21 * sheen(x - 9.5, 0.84);
        for j in 0..H {
            let y = (j as f32 + 0.5) / 2.;
            let mut ink = mix(paper, BASE, 0.21 * y / 156. + 0.13 * x / 128.);
            let sun = ((u - 78.).powi(2) + (y - 112.).powi(2)).sqrt();
            ink = mix(ink, highlight, 0.34 * sheen(sun, 43.));
            ink = mix(ink, PAPER, 0.91 * smooth((15.6 - sun) * 1.6));
            ink = mix(ink, PAPER, 0.32 * sheen(sun - 19., 0.6));
            ink = mix(ink, PAPER, 0.23 * sheen(sun - 22., 0.6));
            // Three overlapping translucent sheets below the type.
            for (layer, crest) in ridges.into_iter().enumerate() {
                let d = y - crest;
                if d < -1. {
                    continue;
                }
                let dyed = mix(
                    highlight,
                    paper,
                    layer as f32 * 0.27 + 0.19 * smooth(d / 15.),
                );
                ink = mix(ink, dyed, smooth(d + 0.65) * 0.77);
                ink = mix(ink, PAPER, 0.5 * sheen(d, 0.69));
                ink = mix(ink, PAPER, 0.32 * sheen(d - 2.5, 0.49));
            }
            // A fine gilded rule and a small diamond above the title.
            let diamond = ((x - 67.).abs() + (y - 17.).abs() - 3.7).abs();
            let rule = sheen(y - 17., 0.64)
                * smooth((x - 23.) / 10.)
                * smooth((111. - x) / 10.)
                * smooth((x - 67.).abs() - 7.);
            ink = mix(ink, PAPER, 0.73 * sheen(diamond, 0.89) + 0.61 * rule);
            ink = mix(ink, BASE, spine_dark);
            ink = mix(ink, PAPER, spine_light);
            let edge = x.min(128. - x).min(y.min(156. - y));
            ink = mix(ink, PAPER, 0.47 * sheen(edge - 0.88, 0.74));
            ink = mix(ink, BASE, 0.23 * sheen(edge - 2., 1.1));
            let at = (j * W + i) * 4;
            for (k, v) in ink.into_iter().enumerate() {
                data[at + k] = (v + 0.5) as u8;
            }
            data[at + 3] = 255;
        }
    }
    Box::into_raw(Box::new(Image(data)))
}
