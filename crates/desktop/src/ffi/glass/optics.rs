//! Orthographic rays through a rounded slab of optical glass. Only the
//! refracted background is rasterized here. The platform draws controls,
//! text and moving light separately, so the lens is idle between layouts.
use super::{Image, Lens, Level, Scene, length};

type Bgr = [f32; 3];

pub(super) fn mix(a: Bgr, b: Bgr, t: f32) -> Bgr {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}
pub(super) fn over(out: &mut [u8], ink: Bgr, amount: f32) {
    let amount = amount.clamp(0., 1.);
    if amount == 0. {
        return;
    }
    for c in 0..4 {
        let v = if c == 3 { 255. } else { ink[c] };
        out[c] = (v * amount + out[c] as f32 * (1. - amount) + 0.5) as u8;
    }
}

pub(super) fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// Bilinear sampling on a flat surface reuses the same two source
// columns for an entire output column, and likewise for rows.
#[derive(Clone, Copy)]
struct Axis {
    low: usize,
    high: usize,
    weight: f32,
}
impl Axis {
    #[inline]
    fn new(length: usize, at: f32, step: usize) -> Self {
        let pos = (length as f32 * at - 0.5).clamp(0., (length - 1) as f32);
        let low = pos as usize;
        Self {
            low: low * step,
            high: (low + 1).min(length - 1) * step,
            weight: pos - low as f32,
        }
    }
}

impl Level {
    #[inline]
    fn across(&self, u: f32) -> Axis {
        Axis::new(self.width, u, 4)
    }

    #[inline]
    fn down(&self, v: f32) -> Axis {
        Axis::new(self.height, v, self.width * 4)
    }

    #[inline]
    fn interpolate(&self, x: Axis, y: Axis) -> Bgr {
        let at = |start: usize| {
            let p = &self.pixels.0[start..start + 3];
            [p[0] as f32, p[1] as f32, p[2] as f32]
        };
        let row = |offset| mix(at(offset + x.low), at(offset + x.high), x.weight);
        mix(row(y.low), row(y.high), y.weight)
    }

    #[inline]
    pub(super) fn sample(&self, u: f32, v: f32) -> Bgr {
        self.interpolate(self.across(u), self.down(v))
    }
}

struct Finish {
    tint: Bgr,
    dye: f32,
    depth: f32,
    blur: f32,
    zoom: f32,
    dark: bool,
}

impl Finish {
    fn new(lens: Lens) -> Option<Self> {
        let dark = lens.dark != 0 || matches!(lens.role, 7 | 11 | 13 | 26 | 27);
        let paper = if dark {
            [48., 35., 22.]
        } else {
            [255., 254., 248.]
        };
        let (tint, dye, depth, blur, zoom) = match lens.role {
            0 => (paper, if dark { 0.28 } else { 0.48 }, 16., 0.18, 0.055),
            1 => (paper, if dark { 0.32 } else { 0.38 }, 25., 0.80, 0.016),
            2 => (paper, if dark { 0.39 } else { 0.42 }, 39., 0.59, 0.028),
            3 => (
                if dark {
                    [53., 36., 16.]
                } else {
                    [255., 254., 236.]
                },
                if dark { 0.68 } else { 0.63 },
                43.,
                1.,
                0.031,
            ),
            4 => (paper, if dark { 0.71 } else { 0.79 }, 38., 1., 0.023),
            5 => (
                if dark {
                    [74., 96., 13.]
                } else {
                    [202., 244., 153.]
                },
                if dark { 0.58 } else { 0.50 },
                15.,
                0.2,
                0.062,
            ),
            6 => ([99., 113., 2.], 0.94, 14., 0.25, 0.06),
            7 => ([55., 38., 15.], 0.49, 14., 0.3, 0.048),
            8 => (paper, if dark { 0.35 } else { 0.44 }, 26., 0.90, 0.018),
            9 => (paper, if dark { 0.18 } else { 0.24 }, 28., -1., 0.18),
            10 => (paper, if dark { 0.42 } else { 0.6 }, 14., 0.55, 0.04),
            // Scrubbing and skip confirmations cross both pale paper and
            // dark artwork. Keep the reading plane deep under white text.
            11 => ([57., 39., 8.], 0.79, 20., 0.55, 0.09),
            // A narrow clear bevel over the native jacket. The centre
            // remains transparent, retaining every printed pixel.
            12 | 19 => ([255.; 3], 0.02, 8., -1., 0.),
            // The reading highlight glides beneath text. Its rim is
            // deliberately quieter than one around a clickable chip.
            13 => ([94., 103., 18.], 0.32, 24., 0.62, 0.041),
            // A single convex control group inside the broader player bar.
            14 => (
                if dark { [78., 60., 39.] } else { paper },
                if dark { 0.46 } else { 0.69 },
                21.,
                0.18,
                0.072,
            ),
            15 => ([97., 110., 0.], 0.93, 19., 0.12, 0.12),
            // The travelling highlight bends the same field as the group.
            16 => (
                if dark {
                    [107., 108., 8.]
                } else {
                    [219., 253., 168.]
                },
                if dark { 0.48 } else { 0.54 },
                17.,
                0.13,
                0.11,
            ),
            // Selection should remain distinct from both a hovered row
            // and the clear shelf, with no change to text colour.
            17 => (
                if dark {
                    [75., 102., 7.]
                } else {
                    [220., 255., 165.]
                },
                if dark { 0.62 } else { 0.68 },
                23.,
                0.42,
                0.045,
            ),
            18 => (paper, if dark { 0.14 } else { 0.36 }, 15., 0.28, 0.033),
            // A light, translucent face for dark lettering over the
            // illustration. Keep its contrast independent of window theme.
            20 => ([254., 255., 242.], 0.87, 18., 0.24, 0.065),
            // A tool tray over an already composited page. The reading
            // plane is fully blurred, with a small return at the rim.
            21 => (paper, if dark { 0.69 } else { 0.58 }, 32., 1., 0.032),
            22 => (
                if dark {
                    [81., 105., 9.]
                } else {
                    [218., 255., 153.]
                },
                if dark { 0.79 } else { 0.73 },
                14.,
                1.,
                0.10,
            ),
            // Smoke over the printed cover. The centre is luminance
            // limited for a white symbol even against a paper-white sky.
            26 => ([59., 47., 11.], 0.53, 17., 0.42, 0.13),
            // A preview line is a seek destination, never the playhead.
            27 => ([136., 84., 57.], 0.38, 22., 0.68, 0.045),
            // The separate mini window has a wide local backdrop. Refract
            // more of the curved tide here, then protect the text plane.
            30 => (paper, if dark { 0.29 } else { 0.32 }, 44., 0.12, 0.037),
            31 => (paper, if dark { 0.4 } else { 0.61 }, 18., 0.14, 0.066),
            // A second frosted optical plane holds the settings rail and
            // its controls. Both sample the same colour field as the page.
            32 => (
                if dark {
                    [39., 31., 13.]
                } else {
                    [251., 249., 230.]
                },
                if dark { 0.68 } else { 0.66 },
                35.,
                1.,
                0.043,
            ),
            33 => (paper, if dark { 0.84 } else { 0.86 }, 16., 1., 0.02),
            34 => (
                if dark {
                    [99., 106., 5.]
                } else {
                    [211., 251., 157.]
                },
                if dark { 0.81 } else { 0.76 },
                21.,
                1.,
                0.086,
            ),
            // A small clear lens over the bundled material sample. The
            // waveform stays sharp even where the rim bends its strokes.
            35 => (paper, 0.046, 14., -1., 0.30),
            // Keep the directory controls shallow. The history sheet may
            // overlay text and artwork so sample only softened levels there.
            36 => (paper, if dark { 0.25 } else { 0.37 }, 17., 0.28, 0.07),
            37 => (paper, if dark { 0.61 } else { 0.64 }, 35., 1., 0.03),
            38 => (
                if dark {
                    [99., 109., 6.]
                } else {
                    [217., 249., 150.]
                },
                if dark { 0.67 } else { 0.75 },
                19.,
                0.32,
                0.11,
            ),
            39 => (paper, if dark { 0.45 } else { 0.58 }, 27., 0.58, 0.024),
            _ => return None,
        };
        Some(Self {
            tint,
            dye,
            depth,
            blur,
            zoom,
            dark,
        })
    }
}

// Signed distance inward from the rounded rectangle, and its outward normal.
// Flat sections have a constant axis-aligned normal, even on long toolbars.
pub(super) fn shoulder(x: f32, y: f32, width: f32, height: f32, r: f32) -> (f32, f32, f32) {
    let u = x.abs() - (width - r);
    let v = y.abs() - (height - r);
    if u > 0. && v > 0. {
        let len = (u * u + v * v).sqrt();
        (r - len, x.signum() * u / len, y.signum() * v / len)
    } else if u > v {
        (r - u, x.signum(), 0.)
    } else {
        (r - v, 0., y.signum())
    }
}

// Snell's law with air outside and n = 1.48 inside. The surface profile
// transitions continuously from a flat centre to a circular edge.
pub(super) fn offset(sine: f32, depth: f32) -> f32 {
    let cosine = (1. - sine * sine).sqrt();
    let transmitted = sine / 1.48;
    let through = (1. - transmitted * transmitted).sqrt();
    depth * (sine * through - cosine * transmitted) / (cosine * through + sine * transmitted)
        * (0.80 + 0.20 * cosine)
}

fn pack(px: &mut [u8], bgr: Bgr, alpha: f32) {
    px[3] = (alpha * 255. + 0.5) as u8;
    for i in 0..3 {
        px[i] = (bgr[i].clamp(0., 255.) * alpha + 0.5) as u8;
    }
}

// A domed play key with a dark centre under the white symbol. The facets
// share the same refracted image as the surrounding playback controls.
fn play_key(light: Bgr, x: f32, y: f32) -> Bgr {
    let r2 = x * x + y * y;
    let top = (0.45 - 0.72 * y - 0.28 * x).clamp(0., 1.);
    let arc = (1. - (y + 0.72 - 0.48 * x * x).abs() * 3.2).max(0.);
    let bounce = (1. - ((y - 0.8) + x * x * 0.6).abs() * 3.7).max(0.);
    let edge = smooth((r2 - 0.36) * 1.6);
    let tint = mix([70., 73., 0.], [130., 148., 3.], top);
    let glass = mix(tint, light, 0.045 + 0.16 * edge);
    let gleam = (1. - ((x + 0.39).powi(2) + (y + 0.65).powi(2)) * 11.).max(0.);
    let colour = mix(glass, [215., 250., 103.], bounce * bounce * 0.50 * edge);
    mix(
        colour,
        [255.; 3],
        0.16 * arc * top * edge + 0.22 * gleam.powi(2),
    )
}

/// A shallow fold in a large sheet receives light from two sides. Resolve
/// its normal in display points so a short popover and a full sheet bend
/// the blurred page by the same distance. All texture comes from the
/// already filtered levels, including on the far side of a window.
struct Fold {
    dx: f32,
    dy: f32,
    glint: f32,
    pool: f32,
}

impl Fold {
    fn under(x: f32, y: f32, w: f32, h: f32) -> Option<Self> {
        let u = (x / w + 1.) * 0.5;
        let v = (y / h + 1.) * 0.5;
        // Keep the middle quiet. The lower sweep meets the near edge at
        // a grazing angle, the smaller upper sweep lifts into the corner.
        let top = v < 0.43;
        let (distance, slope, weight) = if top {
            let a = u - 0.45;
            (v + 0.071 - 0.63 * a * a, 1.26 * a * h / w, 0.52)
        } else {
            let a = u - 0.20;
            (v - 0.89 + 0.48 * a * a, -0.96 * a * h / w, 0.93)
        };
        let ny = 1. / (1. + slope * slope).sqrt();
        let span = h.min(w).clamp(70., 315.);
        let d = distance * 2. * h * ny;
        if d.abs() >= 0.32 * span {
            return None;
        }
        let fade = smooth((v - 0.43).abs() * 6.);
        let z = d / (0.29 * span);
        let inner = (1. - z * z).max(0.);
        let rise = z * inner * inner;
        let bend = offset(rise.abs() * 1.86, span * 0.23) * rise.signum() * ny;
        let band = |at: f32, width: f32| (1. - ((d - at) / width).powi(2)).max(0.).powi(3);
        let glaze = 0.29 * band(-0.028 * span, 0.19 * span)
            + 0.27 * band(0., 0.069 * span)
            + 0.39 * band(0., 0.014 * span + 0.75)
            + 0.18 * band(-0.16 * span, 0.026 * span + 1.);
        let pool = band(0.088 * span, 0.149 * span) + 0.35 * band(-0.10 * span, 0.22 * span);
        Some(Self {
            dx: slope * bend * fade,
            dy: -bend * fade,
            glint: weight * glaze * fade,
            pool: weight * pool * fade,
        })
    }
    fn shine(&self, base: Bgr, dark: bool, amount: f32) -> Bgr {
        let ink = if dark {
            [102., 80., 12.]
        } else {
            [209., 169., 72.]
        };
        let shade = mix(
            base,
            ink,
            amount * self.pool * if dark { 0.30 } else { 0.23 },
        );
        let pearl = if dark {
            [235., 223., 120.]
        } else {
            [255., 255., 247.]
        };
        mix(
            shade,
            pearl,
            amount * self.glint * if dark { 0.18 } else { 0.69 },
        )
    }
}

pub(super) fn render(scene: &Scene, lens: Lens) -> Option<Image> {
    if lens.role == 28 {
        return crossing(&scene.base, lens);
    }
    if matches!(lens.role, 24 | 25 | 29) {
        return super::mount::render(scene, lens);
    }
    if lens.role == 23 {
        return highlight(lens);
    }
    if lens.role == 19 {
        return sleeve(scene, lens);
    }
    // A sheet or a popover can cross text in a small window. Its edge
    // rays must come from blurred pixels even where the slope is steep.
    if matches!(lens.role, 3 | 21 | 37) {
        return raster(&scene.soft, &scene.soft, &scene.frost, lens);
    }
    if matches!(lens.role, 22 | 32..=34) {
        // A moving selection inside a frosted panel must not reveal
        // sharp fragments of an underlying cover, label, or chapter.
        return raster(&scene.frost, &scene.frost, &scene.frost, lens);
    }
    raster(&scene.base, &scene.soft, &scene.frost, lens)
}

/// A grazing light travels across the shared cover only while it is in
/// flight. Refract a narrow band of the real print. At both the front and
/// back of the band rays return to the undisturbed image before fading out.
fn crossing(cover: &Level, lens: Lens) -> Option<Image> {
    if !(8..=512).contains(&lens.width)
        || !(8..=512).contains(&lens.height)
        || !(0.0..=1.).contains(&lens.inset)
    {
        return None;
    }
    let w = lens.width as f32;
    let h = lens.height as f32;
    let mut pixels = vec![0; length(lens.width, lens.height)?];
    let zoom = (w / cover.width as f32).max(h / cover.height as f32);
    let x_scale = 1. / (cover.width as f32 * zoom);
    let y_scale = 1. / (cover.height as f32 * zoom);
    let angle = 0.46 * w / h;
    let nx = 1. / (1. + angle * angle).sqrt();
    let ny = angle * nx;
    let centre = (-0.26 + 1.98 * lens.inset) * w;
    let width = w * 0.235;
    let depth = width * 0.32;
    for (j, line) in pixels.chunks_exact_mut(4 * lens.width as usize).enumerate() {
        let y = j as f32 + 0.5;
        let mid = centre - y * angle;
        let a = (mid - width).max(0.) as usize;
        let b = (mid + width).ceil().clamp(0., w) as usize;
        if a >= b {
            continue;
        }
        for (k, pixel) in line[a * 4..b * 4].chunks_exact_mut(4).enumerate() {
            let x = (a + k) as f32 + 0.5;
            let t = (x - mid) / width;
            let shape = (1. - t * t).max(0.);
            let sine = t * shape * shape * 1.32;
            let travel = offset(sine, depth);
            let u = 0.5 + (x - 0.5 * w - nx * travel) * x_scale;
            let v = 0.5 + (y - 0.5 * h - ny * travel) * y_scale;
            let ink = cover.sample(u, v);
            let bar = (1. - ((t + 0.21) * 4.2).abs()).max(0.);
            let line = (1. - ((t - 0.32) * 23.).abs()).max(0.);
            let gleam = 0.115 * bar * bar + 0.085 * line + 0.058 * shape;
            let bent = mix(ink, [255., 255., 242.], gleam);
            pack(pixel, bent, 0.76 * smooth(shape * 1.46));
        }
    }
    Some(Image(pixels))
}

/// A clear film can reflect light without moving the print underneath it.
/// Do not redraw the artwork here. The native image is the only source of
/// text and detail, including during a DPI change or a thumbnail upgrade.
fn highlight(lens: Lens) -> Option<Image> {
    if lens.width != lens.height
        || !(8..=384).contains(&lens.width)
        || !(0.0..=384.).contains(&lens.radius)
        || !(0.5..=3.).contains(&lens.scale)
        || !lens.left.is_finite()
        || !lens.top.is_finite()
        || !(1.0..=65536.).contains(&lens.scene_width)
        || !(1.0..=65536.).contains(&lens.scene_height)
    {
        return None;
    }
    let half = lens.width as f32 / (2. * lens.scale);
    let radius = if lens.radius > 0. {
        lens.radius.clamp(0.5, half)
    } else {
        half
    };
    let mut pixels = vec![0; length(lens.width, lens.height)?];
    for (j, line) in pixels.chunks_exact_mut(lens.width as usize * 4).enumerate() {
        let y = (j as f32 + 0.5) / lens.scale;
        let b = (y - half) / radius;
        for (i, pixel) in line.chunks_exact_mut(4).enumerate() {
            let x = (i as f32 + 0.5) / lens.scale;
            let a = (x - half) / radius;
            let r2 = a * a + b * b;
            if r2 >= 1. {
                continue;
            }
            let band = (1. - (a * 0.78 + b * 0.63 + 0.27).abs() * 3.2).max(0.);
            let glint = band * band * 0.072 + (1. - r2) * 0.018;
            pack(pixel, [255., 252., 239.], glint * smooth((1. - r2) / 0.36));
        }
    }
    Some(Image(pixels))
}

/// A transparent overlay around a native aspect-filled thumbnail. Sample
/// the jacket's own colours, leaving all central pixels entirely untouched.
fn sleeve(scene: &Scene, mut lens: Lens) -> Option<Image> {
    if !(0.25..=4.).contains(&lens.scale) || !(1.0..=16.).contains(&lens.inset) {
        return None;
    }
    let total = [
        lens.width as f32 / lens.scale,
        lens.height as f32 / lens.scale,
    ];
    let [width, height] = total.map(|d| d - 2. * lens.inset);
    if !(12.0..=512.).contains(&width) || !(12.0..=512.).contains(&height) {
        return None;
    }
    let (sw, sh) = (scene.base.width as f32, scene.base.height as f32);
    let scale = (width / sw).max(height / sh);
    lens.scene_width = sw * scale;
    lens.scene_height = sh * scale;
    lens.left = (lens.scene_width - total[0]) * 0.5;
    lens.top = (lens.scene_height - total[1]) * 0.5;
    raster(&scene.base, &scene.soft, &scene.frost, lens)
}

/// A moving grip only needs the thin strip of track directly underneath it.
/// No blur pyramid is necessary for clear glass.
pub(super) fn grip(track: &Level, lens: Lens) -> Option<Image> {
    raster(track, track, track, lens)
}

fn raster(base: &Level, soft: &Level, frost: &Level, lens: Lens) -> Option<Image> {
    let n = length(lens.width, lens.height)?;
    let material = Finish::new(lens)?;
    if !(0.25..=4.).contains(&lens.scale)
        || !(0.5..=65536.).contains(&lens.scene_width)
        || !(0.5..=65536.).contains(&lens.scene_height)
        || !lens.left.is_finite()
        || !lens.top.is_finite()
        || !(0.0..=1024.).contains(&lens.radius)
        || !(0.0..=128.).contains(&lens.inset)
    {
        return None;
    }
    let w = lens.width as f32 / (2. * lens.scale);
    let h = lens.height as f32 / (2. * lens.scale);
    let half = w.min(h) - lens.inset;
    if half < 1. {
        return None;
    }
    let radius = lens.radius.min(half);
    let book = lens.role == 19;
    let jacket = lens.role == 12 || book;
    let disc = lens.role == 15;
    let console = matches!(
        lens.role,
        2 | 3 | 8 | 13 | 14 | 16..=18 | 21 | 22 | 26 | 27 | 30..=39
    );
    let max_bevel = match lens.role {
        33 => 4.5,
        32 => 10.,
        12 | 19 => 9.,
        _ => 17.,
    };
    let bevel = radius.min(half * 0.57).clamp(1., max_bevel);
    let depth = material.depth.min(half * 0.62);
    let dx = 1. / lens.scene_width;
    let dy = 1. / lens.scene_height;
    let mut pixels = vec![0; n];
    let tint = material.tint;
    let strength = if lens.role == 20 {
        0.98
    } else if disc {
        0.91
    } else if lens.role == 26 {
        0.68
    } else if lens.role == 33 {
        if material.dark { 0.27 } else { 0.76 }
    } else if lens.role == 18 {
        if material.dark { 0.29 } else { 0.61 }
    } else if matches!(lens.role, 13 | 27) {
        0.37
    } else if book {
        0.72
    } else if jacket {
        0.56
    } else if material.dark {
        0.48
    } else {
        0.96
    };
    let (sharp, soft) = if material.blur < 0. {
        (base, base)
    } else {
        (soft, frost)
    };
    let (near, far, blur) = if lens.role == 30 {
        // A miniature mixes its soft background with the original scene.
        (sharp, base, 0.48)
    } else if material.blur == 1. {
        (soft, soft, 0.)
    } else {
        (sharp, soft, material.blur.max(0.))
    };
    let sample = |u, v| {
        let light = near.sample(u, v);
        if blur == 0. {
            light
        } else {
            mix(light, far.sample(u, v), blur)
        }
    };
    let tint_sample = |light: Bgr, amount: f32| {
        let luma = 0.072 * light[0] + 0.715 * light[1] + 0.213 * light[2];
        let saturated = mix([luma; 3], light, 1.19);
        let wash = mix(saturated, tint, amount);
        if !matches!(lens.role, 3 | 21 | 22 | 26 | 30..=34 | 36..=39) {
            return wash;
        }
        // A pale sky and a dark jacket must both support the same label.
        let y = wash[0] * 0.072 + wash[1] * 0.715 + wash[2] * 0.213;
        let limit = if lens.role == 26 { 77. } else { 58. };
        let floor = if lens.role == 3 { 206. } else { 197. };
        if material.dark && y > limit {
            wash.map(|c| c * limit / y)
        } else if !material.dark && y < floor {
            mix(wash, [255.; 3], (floor - y) / (255. - y))
        } else {
            wash
        }
    };
    let sheet = if w.min(h) < 48. || w.max(h) < 110. {
        0.
    } else {
        match lens.role {
            3 => 1.,
            21 => 0.63,
            37 => 0.75,
            _ => 0.,
        }
    };
    let columns: Vec<_> = (0..lens.width)
        .map(|i| {
            let x = (i as f32 + 0.5) / lens.scale - w;
            let sx = (lens.left + w + x * (1. - material.zoom)) * dx;
            let dye = if lens.role == 3 {
                material.dye + (0.5 - (x / (2. * w))) * 0.07
            } else if lens.role == 17 {
                material.dye * (0.66 + 0.34 * (0.5 - x / (2. * w)).powi(2))
            } else {
                material.dye
            };
            (x, sx, dye, near.across(sx), far.across(sx))
        })
        .collect();
    super::rows(&mut pixels, lens.width as usize, |j, line| {
        let y = (j as f32 + 0.5) / lens.scale - h;
        let sy = (lens.top + h + y * (1. - material.zoom)) * dy;
        let wash = (0.5 - y / (2. * h)).powi(3);
        let ambient = 0.016
            + wash
                * if lens.role == 6 {
                    0.134
                } else if console {
                    0.106
                } else {
                    0.059
                };
        let row = near.down(sy);
        let distant = far.down(sy);
        for (px, &(x, sx, dye, column, other)) in
            line.as_chunks_mut::<4>().0.iter_mut().zip(&columns)
        {
            let (d, nx, ny) = shoulder(x, y, w - lens.inset, h - lens.inset, radius);
            if jacket && d >= bevel {
                continue;
            }
            let fold = if sheet > 0. {
                Fold::under(x, y, w, h)
            } else {
                None
            };
            let (sx, sy) = fold
                .as_ref()
                .map_or((sx, sy), |ray| (sx + ray.dx * dx, sy + ray.dy * dy));
            let finish = |color| {
                fold.as_ref()
                    .map_or(color, |ray| ray.shine(color, material.dark, sheet))
            };
            // Most of a large panel is flat. It still refracts through
            // the centre magnification, but has no shoulder or edge lighting.
            if d >= bevel.max(2.) && d * lens.scale >= 0.5 {
                let light = if fold.is_some() {
                    sample(sx, sy)
                } else {
                    let first = near.interpolate(column, row);
                    if blur == 0. {
                        first
                    } else {
                        mix(first, far.interpolate(other, distant), blur)
                    }
                };
                let colour = if disc {
                    play_key(light, x / half, y / half)
                } else {
                    tint_sample(light, dye)
                };
                let [b, g, r] = finish(mix(colour, [255.; 3], ambient * strength));
                *px = [(b + 0.5) as u8, (g + 0.5) as u8, (r + 0.5) as u8, 255];
                continue;
            }
            let mut coverage = (d * lens.scale + 0.5).clamp(0., 1.);
            if jacket {
                coverage *= smooth((bevel - d) * 0.22);
            }
            let shadow = if lens.inset > 0. && coverage < 1. && (!book || d < 0.5) {
                let k = (1. + d / lens.inset).clamp(0., 1.);
                let alpha = if lens.role == 33 {
                    0.11
                } else if material.dark {
                    0.39
                } else if console {
                    0.27
                } else {
                    0.18
                };
                if book {
                    k * k * (0.24 + 0.15 * ny)
                } else {
                    k * k * k * alpha * (0.62 + 0.38 * ny)
                }
            } else {
                0.
            };
            let shade = if book && shadow > 0. {
                let colour = frost.sample(sx, sy);
                mix(
                    [36., 22., 8.],
                    colour,
                    if material.dark { 0.22 } else { 0.53 },
                )
            } else {
                [56., 42., 9.]
            };
            if coverage == 0. {
                pack(px, shade, shadow);
                continue;
            }
            let slope = (1. - d / bevel).clamp(0., 0.999);
            let bend = offset(slope, depth);
            let rx = nx * bend * dx;
            let ry = ny * bend * dy;
            let u = sx - rx;
            let v = sy - ry;
            let mut light = sample(u, v);
            // The steepest part reveals a sharper slice of the background,
            // including a subtle wavelength-dependent displacement.
            if slope > 0.2 {
                let mut edge = base.sample(u, v);
                edge[2] = base.sample(u + rx * 0.043, v + ry * 0.043)[2];
                edge[0] = base.sample(u - rx * 0.043, v - ry * 0.043)[0];
                let clear = if matches!(lens.role, 3 | 21 | 37) {
                    0.29
                } else {
                    0.77
                };
                light = mix(light, edge, clear * smooth((slope - 0.2) * 1.55));
            }
            let mut surface = if disc {
                play_key(light, x / half, y / half)
            } else {
                tint_sample(light, dye * (1. - 0.45 * slope.powi(3)))
            };
            // A thin caustic, a recessed inner band and two lights grazing
            // opposite shoulders. Keep the reading plane calm at the centre.
            surface = finish(surface);
            let side = nx * -0.51 + ny * -0.86;
            if console || disc {
                // Reflection from a broad softbox breaks up the straight
                // edge. Two small caustics follow opposite curved corners.
                let along = x / w * 0.78 + y / h * 0.22;
                let softbox = (1. - (along + 0.36 * side).abs() * 1.36).max(0.);
                let flash = (1. - (nx * 0.77 - ny * 0.64).abs() * 3.6).max(0.);
                let glimmer = 0.26 * softbox * softbox + 0.55 * flash * flash;
                let band = (1. - (slope - 0.67).abs() * 4.5).max(0.);
                let sink = (1. - (slope - 0.83).abs() * 8.).max(0.);
                surface = mix(surface, [54., 37., 8.], sink * (0.09 - 0.04 * side));
                surface = mix(surface, [250., 255., 239.], glimmer * band * band);
            }
            let rim = 1. - smooth((d - 0.4) / 1.1);
            let ring = smooth((slope - 0.15) * 2.25) * (1. - smooth((slope - 0.62) * 3.4));
            let shade_factor = ring * (0.014 + 0.044 * (1. - side) * 0.5);
            surface = mix(surface, [42., 33., 6.], shade_factor);
            let light = ambient
                + slope.powi(4) * (0.048 + 0.31 * side.abs().powi(3))
                + rim * (0.23 + 0.62 * side.abs() + 0.10 * side);
            surface = mix(surface, [255.; 3], (strength * light).min(0.96));
            if book {
                // The bright return on the left is paired with a much
                // thinner dark seam. Both fade before reaching the type.
                let seam = (1. - (d - 2.3).abs() * 0.8).max(0.);
                let pearl = (1. - (d - 3.9).abs()).max(0.);
                let binding = (-nx).max(0.);
                surface = mix(surface, [22., 11., 3.], 0.22 * binding * seam);
                surface = mix(surface, [255.; 3], 0.21 * binding * pearl);
            }
            if matches!(lens.role, 17 | 22 | 34 | 38) {
                let rule = 1. - smooth((d * lens.scale - 0.18) / 1.05);
                surface = mix(
                    surface,
                    if material.dark {
                        [202., 255., 115.]
                    } else {
                        [100., 115., 0.]
                    },
                    rule * (0.44 - 0.18 * side),
                );
            }
            let alpha = coverage + shadow * (1. - coverage);
            pack(px, mix(shade, surface, coverage / alpha), alpha);
        }
    });
    Some(Image(pixels))
}

/// A position marker at the optical axis keeps the current value readable
/// on both bright paper and a dark listening room. It stays put as the sides
/// of the thumb stretch horizontally.
pub(super) fn mark_thumb(image: &mut Image, dark: bool) {
    let ink = if dark {
        [219., 244., 176.]
    } else {
        [89., 94., 4.]
    };
    for (i, pixel) in image.0.chunks_exact_mut(4).enumerate() {
        if pixel[3] != 255 {
            continue;
        }
        let x = (i % 72) as f32 * 0.5 + 0.25 - 18.;
        let y = (i / 72) as f32 * 0.5 + 0.25 - 11.;
        let (d, _, _) = shoulder(x, y, 16., 9., 9.);
        let mark = (x * x + (y.abs() - 3.2).max(0.).powi(2)).sqrt();
        let border = smooth((1.25 - d) * 1.45) * if dark { 0.65 } else { 0.44 };
        let line = smooth((2.2 - mark) * 1.7);
        let base = [pixel[0] as f32, pixel[1] as f32, pixel[2] as f32];
        let fill = mix(
            base,
            if dark { [46., 42., 6.] } else { [255.; 3] },
            smooth((2.95 - mark) * 1.6),
        );
        pack(pixel, mix(fill, ink, line.max(border)), 1.);
    }
}
