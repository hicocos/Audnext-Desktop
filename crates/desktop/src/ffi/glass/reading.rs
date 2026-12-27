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
    let edge = visible * visible * (3. - 2. * visible);
    let ink = 1. - 0.24 * distance.abs().min(1.) - 0.19 * (distance.abs() - 1.).clamp(0., 1.);
    Line {
        top,
        height,
        weight,
        opacity: ink * edge,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
