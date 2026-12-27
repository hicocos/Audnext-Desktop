//! A virtual transcript window shared by the native listening rooms.
//! Row identity stays with the underlying cue. Only the viewport origin
//! and the centre of emphasis need springs, even during a quick reversal.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
struct Lines {
    first: i32,
    visible: i32,
    stride: f64,
    extra: f64,
    headline: f64,
    body: f64,
    foot: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
struct Line {
    top: f64,
    height: f64,
    weight: f64,
    opacity: f64,
}

/// A short breath between two subtitle cues should not momentarily
/// replace the glass progress control with a blue seek prompt. Hold
/// the finished line at 100% in that gap, never extend its seek range.
#[unsafe(no_mangle)]
extern "C" fn aud_glass_cue_fraction(at: i64, start: i64, end: i64, next: i64) -> f64 {
    if at < start || end <= start || (next >= 0 && at >= next) {
        return -1.;
    }
    if at < end {
        return at.saturating_sub(start) as f64 / end.saturating_sub(start) as f64;
    }
    if next > end && next.saturating_sub(end) <= 750 {
        return 1.;
    }
    -1.
}

#[unsafe(no_mangle)]
extern "C" fn aud_glass_lines(
    width: f64,
    height: f64,
    percent: u32,
    count: i32,
    focus: i32,
) -> Lines {
    if !width.is_finite() || !height.is_finite() || width < 1. || height < 1. {
        return Lines::default();
    }
    let factor = f64::from(percent.clamp(80, 150)) / 100.;
    let small = width < 428. || height < 295.;
    let scale = if small { 0.88 } else { 1. };
    let rows = if height >= 318. * factor.sqrt() { 5 } else { 3 };
    // The empty transcript has one inert title row.
    let total = count.max(1);
    let visible = rows.min(total);
    let first = focus.saturating_sub(visible / 2).clamp(0, total - visible);
    let extra = (46. * factor.sqrt()).min(height * 0.24);
    let stride = ((height - extra) / f64::from(visible)).min(88. * factor.sqrt());
    let foot = if stride + extra < 70. { 0. } else { 24. };
    let headline = (28. * factor * scale).min(((stride + extra - foot - 8.) / 2.65).max(14.));
    let body = (20. * factor * scale).min(((stride - 7.) / 2.65).max(14.));
    Lines {
        first,
        visible,
        stride,
        extra,
        headline,
        body,
        foot,
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Pull {
    index: i32,
    origin: f64,
    emphasis: f64,
}

/// Vertical movement in viewport points. Between rows the light and text
/// can occupy fractional positions, but navigation always has a real cue.
/// Resist overscroll at both ends without ever selecting a phantom line.
#[unsafe(no_mangle)]
extern "C" fn aud_glass_pull(
    layout: Lines,
    count: i32,
    anchor: i32,
    dy: f64,
    animate: i32,
) -> Pull {
    if !(1..=5).contains(&layout.visible)
        || !(1.0..=160.).contains(&layout.stride)
        || count < layout.visible
        || !(0..count).contains(&anchor)
        || !dy.is_finite()
    {
        return Pull {
            index: -1,
            origin: 0.,
            emphasis: 0.,
        };
    }
    let to = f64::from(anchor) - dy / layout.stride;
    let at = to.clamp(0., f64::from(count - 1));
    let index = at.round() as i32;
    let emphasis = if animate != 0 { at } else { f64::from(index) };
    let spill = if animate != 0 {
        (to - at).clamp(-20., 20.)
    } else {
        0.
    };
    let first =
        (emphasis - f64::from(layout.visible / 2)).clamp(0., f64::from(count - layout.visible));
    let origin = first + spill / (1. + 3.5 * spill.abs());
    Pull {
        index,
        origin,
        emphasis,
    }
}

#[unsafe(no_mangle)]
extern "C" fn aud_glass_line(layout: Lines, index: i32, origin: f64, focus: f64) -> Line {
    if !origin.is_finite()
        || !focus.is_finite()
        || !(1..=5).contains(&layout.visible)
        || !(0.0..=160.).contains(&layout.stride)
        || !(0.0..=96.).contains(&layout.extra)
        || layout.stride == 0.
    {
        return Line::default();
    }
    // The extra space of the reading line passes continuously from one
    // neighbour to the next. Adjacent hit regions always share a boundary.
    let distance = f64::from(index) - focus;
    let weight = (1. - distance.abs()).max(0.);
    let top = (f64::from(index) - origin) * layout.stride + layout.extra * distance.clamp(0., 1.);
    let height = layout.stride + weight * layout.extra;
    let extent = f64::from(layout.visible) * layout.stride + layout.extra;
    let visible = ((top + height).min(extent - top) / height).clamp(0., 1.);
    // A half-visible row cuts through the centre of a glyph. Fade its
    // ink before that point, preserving geometry and the next full row.
    let coverage = ((visible - 0.54) / 0.46).clamp(0., 1.);
    let edge = coverage * coverage * (3. - 2. * coverage);
    let ink = 1. - 0.24 * distance.abs().min(1.) - 0.19 * (distance.abs() - 1.).clamp(0., 1.);
    Line {
        top,
        height,
        weight,
        opacity: ink * edge,
    }
}

/// A thin strip of caustic light, mirrored on the opposite edge of
/// the reading lens. Generate once, ahead of any scrolling. The native
/// compositor controls position and opacity without resampling text.
#[unsafe(no_mangle)]
extern "C" fn aud_glass_reading_rim() -> *mut super::Image {
    use super::optics::over;
    let mut bytes = vec![0; 384 * 36 * 4];
    for (y, row) in bytes.chunks_exact_mut(384 * 4).enumerate() {
        let v = (y as f32 + 0.5) * 0.5;
        for (x, px) in row.chunks_exact_mut(4).enumerate() {
            let u = (x as f32 + 0.5) / 192. - 1.;
            let band = (1. - u * u).powi(3);
            let light = (1. - v / 18.).powi(3);
            let curve = 1.7 + (u + 0.12).powi(2) * 5.1;
            let crest = (1. - (v - curve).abs() * 0.84).max(0.);
            let rim = (1. - (v - 0.68).abs() * 0.93).max(0.);
            over(px, [241., 240., 107.], 0.29 * light * band);
            over(px, [255., 252., 195.], 0.26 * crest * band);
            over(px, [255., 255., 250.], 0.94 * rim * band);
        }
    }
    Box::into_raw(Box::new(super::Image(bytes)))
}

#[repr(C)]
#[derive(Debug, Default)]
struct Rim {
    x: f64,
    width: f64,
    opacity: f64,
    above: f64,
    below: f64,
}

/// Use line velocity even if the marker stays centred. A fast page
/// gesture produces one pass across the glass, not one flash per row.
#[unsafe(no_mangle)]
extern "C" fn aud_glass_rim_pose(
    width: f64,
    velocity: f64,
    remaining: f64,
    focus: f64,
    stride: f64,
) -> Rim {
    if !(96.0..=8192.).contains(&width)
        || !velocity.is_finite()
        || !remaining.is_finite()
        || !focus.is_finite()
        || !(0.0..=160.).contains(&stride)
    {
        return Rim::default();
    }
    // When two lines cross the marker, the text straddles both edges.
    // Open the trailing and leading shoulders separately. At page speed
    // keep one broader silhouette rather than pulsing at each boundary.
    let fraction = focus - focus.floor();
    let k = (fraction.min(1. - fraction) / 0.31).min(1.);
    let crossing = k * k * (3. - 2. * k);
    let fast = ((velocity.abs() - 8.) / 10.).clamp(0., 1.);
    let shoulder =
        |side: f64| stride * ((0.80 * side).min(0.52) * crossing * (1. - fast) + 0.34 * fast);
    let amount = (velocity.abs() / 7.5).min(1.);
    let length = (width * 0.46).clamp(48., 192.);
    let free = width - length - 44.;
    let phase = 0.35 / (0.35 + remaining.abs());
    let t = if velocity >= 0. { phase } else { 1. - phase };
    Rim {
        x: 22. + free * t,
        width: length,
        opacity: 0.91 * amount * (2. - amount),
        above: shoulder(fraction),
        below: shoulder(1. - fraction),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_rim_light_has_a_clear_centre_and_stops_on_the_glass() {
        let strip = unsafe { Box::from_raw(aud_glass_reading_rim()) };
        assert_eq!(strip.0.len(), 384 * 36 * 4);
        let column = |y: usize| &strip.0[4 * (384 * y + 192)..4 * (384 * y + 193)];
        assert!(column(1)[3] > 200);
        assert_eq!(column(35)[3], 0);
        for width in [96., 205., 420., 736., 1440.] {
            let settled = aud_glass_rim_pose(width, 0., 0., 2., 76.);
            assert_eq!(settled.opacity + settled.above + settled.below, 0.);
            let half = aud_glass_rim_pose(width, 0., 0.5, 2.5, 76.);
            assert!(half.above > 25. && half.below == half.above);
            let a = aud_glass_rim_pose(width, 4., 0.8, 2.35, 76.);
            let b = aud_glass_rim_pose(width, -4., 0.8, 2.65, 76.);
            assert!((a.above - b.below).abs() < 1e-6);
            assert!(a.x >= 22. && b.x + b.width <= width - 22.);
            assert!((a.x + b.x + a.width - width).abs() < 1e-5);
        }
    }

    #[test]
    fn short_caption_gaps_hold_the_finished_line_until_the_next_cue() {
        let cue = |at, next| aud_glass_cue_fraction(at, 1_000, 3_000, next);
        assert_eq!(cue(999, 3_200), -1.);
        assert_eq!(cue(1_000, 3_200), 0.);
        assert_eq!(cue(2_000, 3_200), 0.5);
        assert_eq!(cue(3_000, 3_200), 1.);
        assert_eq!(cue(3_749, 3_750), 1.);
        assert_eq!(cue(3_750, 3_750), -1.);
        assert_eq!(cue(3_000, 3_751), -1.);
        assert_eq!(cue(3_000, -1), -1.);
        assert_eq!(cue(2_800, 2_800), -1.);
        assert_eq!(aud_glass_cue_fraction(6, 6, 6, 7), -1.);
    }

    #[test]
    fn a_pull_tracks_the_pointer_then_resists_the_ends_without_changing_identity() {
        let l = aud_glass_lines(440., 390., 100, 8000, 25);
        let half = aud_glass_pull(l, 8000, 25, -0.6 * l.stride, 1);
        assert_eq!(half.index, 26);
        assert!((half.emphasis - 25.6).abs() < 1e-6);
        assert_eq!(half.emphasis - half.origin, 2.);
        for count in [5, 7, 8000] {
            for anchor in [0, 2, count - 1] {
                for dy in [-1e6, -314., 0., 8., 245., 1e6] {
                    let p = aud_glass_pull(l, count, anchor, dy, 1);
                    let still = aud_glass_pull(l, count, anchor, dy, 0);
                    assert_eq!(p.index, still.index);
                    assert!((0..count).contains(&p.index));
                    assert!(p.origin >= -0.29 && p.origin <= f64::from(count - l.visible) + 0.29);
                    assert_eq!(still.emphasis, f64::from(still.index));
                    assert_eq!(
                        still.origin,
                        f64::from(aud_glass_lines(440., 390., 100, count, still.index).first)
                    );
                }
            }
        }
        assert_eq!(aud_glass_pull(l, 0, 0, 0., 1).index, -1);
        assert_eq!(aud_glass_pull(l, 8, 0, f64::NAN, 1).index, -1);
    }

    #[test]
    fn partial_rows_fade_before_the_clip_crosses_their_text() {
        let plan = aud_glass_lines(520., 420., 100, 30, 14);
        for (index, origin) in [(12, 12.5), (17, 12.5)] {
            assert_eq!(aud_glass_line(plan, index, origin, 14.5).opacity, 0.);
        }
        assert!(aud_glass_line(plan, 12, 12., 14.).opacity > 0.5);
        assert!(
            aud_glass_line(plan, 12, 12.1, 14.1).opacity
                > aud_glass_line(plan, 12, 12.3, 14.3).opacity
        );
    }

    #[test]
    fn lines_remain_contiguous_during_scroll_and_when_paging_to_either_end() {
        for height in [205., 294., 358., 454., 739.] {
            for percent in [80, 100, 125, 150] {
                for count in [0, 1, 2, 4, 5, 8000] {
                    for focus in [0, 1, 3, 7, count - 1] {
                        let chosen = focus.clamp(0, (count - 1).max(0));
                        let l = aud_glass_lines(480., height, percent, count, chosen);
                        assert!((l.first..l.first + l.visible).contains(&chosen));
                        assert!(l.visible <= 5);
                        let end = l.stride * f64::from(l.visible) + l.extra;
                        assert!(end <= height + 0.001);
                        for step in [0., 0.25, 0.76, 1.] {
                            let row = |n| {
                                aud_glass_line(
                                    l,
                                    n,
                                    f64::from(l.first) - step,
                                    f64::from(chosen) - step,
                                )
                            };
                            for i in l.first - 1..l.first + l.visible {
                                let r = row(i);
                                assert!((r.top + r.height - row(i + 1).top).abs() < 0.0001);
                                assert!((0.0..=1.).contains(&r.opacity));
                            }
                            if step == 0. {
                                assert_eq!(row(chosen).weight, 1.);
                                assert!(row(l.first - 1).opacity < 0.001);
                                assert!(row(l.first + l.visible).opacity < 0.001);
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(aud_glass_lines(f64::NAN, 400., 100, 6, 2).visible, 0);
    }
}
