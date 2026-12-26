//! Always runs on the tempo worker, never in the platform's audio callback.
//! The dry path is bit-exact. Delays and filters are reset on each seek.
use super::{Frame, Player};
use std::collections::VecDeque;

pub(crate) const PRESETS: [(&str, &str, &str); 14] = [
    ("original", "原声", "保留原始录音"),
    ("bass", "超重低音", "增强低频的力度"),
    ("clear", "清澈人声", "减少浑浊，突出咬字"),
    ("level", "音量均衡", "缩小对白和配乐的音量差"),
    ("quiet", "底噪抑制", "柔和减弱讲话间隙的噪声"),
    ("sleep", "助眠音效", "柔化高音和突发响声"),
    ("focus", "人声聚焦", "增强中央对白，减少两侧伴奏"),
    ("bright", "高频提亮", "改善偏闷的录音"),
    ("warm", "深沉抒情", "增加中低频，柔化齿音"),
    ("wide", "宽广声场", "加宽声场，增强空间感"),
    ("live", "现场环境", "加入短促的剧场反射声"),
    ("theater", "剧院混响", "模拟大厅中逐渐消散的余音"),
    ("valley", "山谷混响", "加入较长的反射与回声"),
    ("suspense", "恐怖悬疑", "压暗音色并加入低沉回响"),
];

#[derive(Clone, Copy, Default)]
pub(crate) struct Sound {
    pub choice: usize,
    pub fast: bool,
}
impl Player {
    pub fn set_sound(&self, mode: Sound) {
        self.control.flow.lock().unwrap().sound = mode;
    }
}

// Two-channel transposed biquad with one set of coefficients. Calculate in
// f64 so even a 70 Hz high-pass on a high-rate device stays well conditioned.
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [[f64; 2]; 2],
}
impl Biquad {
    fn new(b: [f64; 3], a: [f64; 3]) -> Self {
        Self {
            b: b.map(|v| v / a[0]),
            a: [a[1] / a[0], a[2] / a[0]],
            z: [[0.; 2]; 2],
        }
    }
    fn high_pass(rate: u32, hz: f64) -> Self {
        let (s, c) = omega(rate, hz);
        let a = s / std::f64::consts::SQRT_2;
        Self::new(
            [(1. + c) / 2., -1. - c, (1. + c) / 2.],
            [1. + a, -2. * c, 1. - a],
        )
    }
    fn peak(rate: u32, hz: f64, db: f64) -> Self {
        let (s, c) = omega(rate, hz);
        let a = s / 1.6;
        let g = 10_f64.powf(db / 40.);
        Self::new(
            [1. + a * g, -2. * c, 1. - a * g],
            [1. + a / g, -2. * c, 1. - a / g],
        )
    }
    fn shelf(rate: u32, hz: f64, db: f64, high: bool) -> Self {
        let (s, c) = omega(rate, hz);
        let gain = 10_f64.powf(db / 40.);
        let p = gain + 1.;
        let m = gain - 1.;
        let x = (2. * gain).sqrt() * s;
        let sign = if high { 1. } else { -1. };
        Self::new(
            [
                gain * (p + sign * m * c + x),
                -2. * gain * (sign * m + p * c),
                gain * (p + sign * m * c - x),
            ],
            [
                p - sign * m * c + x,
                2. * (sign * m - p * c),
                p - sign * m * c - x,
            ],
        )
    }
    fn apply(&mut self, frame: &mut [f64; 2]) {
        for (x, state) in frame.iter_mut().zip(&mut self.z) {
            let sample = *x;
            *x = sample * self.b[0] + state[0];
            state[0] = sample * self.b[1] - *x * self.a[0] + state[1];
            state[1] = sample * self.b[2] - *x * self.a[1];
        }
    }
}
fn omega(rate: u32, hz: f64) -> (f64, f64) {
    (std::f64::consts::TAU * (hz / rate as f64).min(0.44)).sin_cos()
}

struct Reverb {
    delays: [Vec<f32>; 2],
    cursor: [usize; 2],
    wet: f64,
    feedback: f64,
}
impl Reverb {
    fn new(rate: u32, left: u32, right: u32, wet: f64, feedback: f64) -> Self {
        let buffer = |ms| vec![0.; (u64::from(rate) * u64::from(ms) / 1000) as usize];
        Self {
            delays: [buffer(left), buffer(right)],
            cursor: [0; 2],
            wet,
            feedback,
        }
    }
    fn apply(&mut self, stereo: &mut [f64; 2]) {
        let echo = [
            self.delays[0][self.cursor[0]] as f64,
            self.delays[1][self.cursor[1]] as f64,
        ];
        for i in 0..2 {
            let reflected = echo[i] * 0.78 + echo[1 - i] * 0.22;
            let buf = &mut self.delays[i];
            let pos = &mut self.cursor[i];
            buf[*pos] = (stereo[i] + self.feedback * reflected) as f32;
            *pos += 1;
            if *pos == buf.len() {
                *pos = 0;
            }
            stereo[i] = stereo[i] * (1. - self.wet) + echo[i] * self.wet;
        }
    }
}
struct Effect {
    id: usize,
    eq: Vec<Biquad>,
    delay: Vec<Reverb>,
    width: f64,
    mix: f64,
    envelope: f64,
    level: f64,
    release: f64,
    attack: f64,
    recover: f64,
}
impl Effect {
    fn new(id: usize, rate: u32) -> Self {
        let shelf = |hz, db| Biquad::shelf(rate, hz, db, true);
        let peak = |hz, db| Biquad::peak(rate, hz, db);
        let hp = |hz| Biquad::high_pass(rate, hz);
        let eq = match id {
            1 => vec![Biquad::shelf(rate, 145., 7., false)],
            2 => vec![hp(85.), peak(290., -2.4), peak(2550., 3.6)],
            4 => vec![hp(70.)],
            5 => vec![shelf(2400., -9.)],
            6 => vec![hp(125.), peak(1800., 2.6), shelf(5200., -5.)],
            7 => vec![shelf(3700., 5.)],
            8 => vec![peak(205., 3.2), shelf(3100., -3.5)],
            13 => vec![Biquad::shelf(rate, 680., 2., false), shelf(680., -4.)],
            _ => vec![],
        };
        let room = |l, r, wet, back| Reverb::new(rate, l, r, wet, back);
        let delay = match id {
            9 => vec![room(13, 19, 0.13, 0.)],
            10 => vec![room(11, 17, 0.14, 0.27), room(23, 31, 0.13, 0.28)],
            11 => vec![room(37, 43, 0.19, 0.64), room(53, 61, 0.16, 0.61)],
            12 => vec![room(163, 241, 0.35, 0.42)],
            13 => vec![room(73, 127, 0.19, 0.55), room(181, 153, 0.12, 0.53)],
            _ => vec![],
        };
        let coeff = |seconds: f64| (-1. / (rate as f64 * seconds)).exp();
        Self {
            id,
            eq,
            delay,
            width: match id {
                6 => 0.26,
                9 => 1.5,
                _ => 1.,
            },
            mix: 0.,
            envelope: 0.,
            level: 1.,
            release: coeff(0.12),
            attack: 1. - coeff(0.002),
            recover: 1. - coeff(0.07),
        }
    }
    fn process(&mut self, frame: &mut Frame) {
        let [left, right] = frame.samples.map(f64::from);
        let side = (left - right) * (self.width - 1.) * 0.5;
        let mut channels = [left + side, right - side];
        for f in &mut self.eq {
            f.apply(&mut channels);
        }
        for r in &mut self.delay {
            r.apply(&mut channels);
        }
        if matches!(self.id, 3..=5) {
            let peak = channels[0].abs().max(channels[1].abs());
            self.envelope = peak.max(self.envelope * self.release);
            let target = match self.id {
                4 => 0.2 + 0.8 * ((self.envelope - 0.002) / 0.011).clamp(0., 1.),
                5 => (0.45 / (0.29 + self.envelope)).min(0.83),
                _ => (0.7 / (0.3 + self.envelope)).min(1.8),
            };
            let fast = (target > self.level) == (self.id == 4);
            self.level += (target - self.level) * if fast { self.attack } else { self.recover };
        }
        for (sample, wet) in frame.samples.iter_mut().zip(channels) {
            let value = wet * self.level;
            let excess = value.abs() - 0.84;
            let safe = if excess <= 0. {
                value
            } else {
                value.signum() * (0.84 + 0.16 * excess / (excess + 0.16))
            };
            *sample = (*sample as f64 * (1. - self.mix) + safe * self.mix) as f32;
        }
    }
}

pub(super) struct Processor {
    rate: u32,
    effect: Option<Effect>,
    quiet_at: Option<i64>,
    tail: VecDeque<Frame>,
}
impl Processor {
    pub fn new(rate: u32) -> Self {
        Self {
            rate,
            effect: None,
            quiet_at: None,
            tail: VecDeque::new(),
        }
    }
    pub fn reset(&mut self) {
        self.quiet_at = None;
        self.tail.clear();
        self.effect = None;
    }
    pub fn pending(&self) -> bool {
        !self.tail.is_empty()
    }
    pub fn process(
        &mut self,
        input: &mut Vec<Frame>,
        out: &mut Vec<Frame>,
        sound: Sound,
        drain: bool,
    ) {
        // Detect very quiet spans on the uncolored signal, in source time.
        // Keep both edges of every pause and limit prefetch through long rests.
        if !sound.fast {
            self.quiet_at = None;
            out.extend(self.tail.drain(..));
            out.append(input);
        } else {
            for f in input.drain(..) {
                if f.samples.iter().any(|v| v.abs() > 0.0018) {
                    self.quiet_at = None;
                    out.extend(self.tail.drain(..));
                    out.push(f);
                    continue;
                }
                let elapsed = f.at - *self.quiet_at.get_or_insert(f.at);
                if elapsed < 340 {
                    out.push(f);
                    continue;
                }
                if elapsed >= 3000 {
                    self.quiet_at = None;
                }
                let cutoff = f.at - 90;
                let mut skipped = false;
                while self.tail.front().is_some_and(|x| x.at < cutoff) {
                    self.tail.pop_front();
                    skipped = true;
                }
                self.tail.push_back(f);
                if skipped && let Some(first) = self.tail.front_mut() {
                    first.after_silence = true;
                }
                if self.quiet_at.is_none() {
                    out.extend(self.tail.drain(..));
                }
            }
            if drain {
                out.extend(self.tail.drain(..));
                self.quiet_at = None;
            }
        }
        let step = 100. / self.rate as f64;
        for f in out {
            if self.effect.is_none() {
                if sound.choice == 0 {
                    break;
                }
                self.effect = Some(Effect::new(sound.choice, self.rate));
            }
            if let Some(effect) = self.effect.as_mut() {
                if effect.id == sound.choice {
                    effect.mix = (effect.mix + step).min(1.);
                } else {
                    effect.mix = (effect.mix - step).max(0.);
                }
                effect.process(f);
                if effect.mix == 0. {
                    self.effect = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_stay_bounded_and_quiet_spans_keep_both_edges() {
        let mut dsp = Processor::new(24000);
        for choice in 0..PRESETS.len() {
            let mut frames = (0..6000)
                .map(|i| Frame {
                    samples: [0.91, -0.73],
                    percent: 100,
                    at: i / 24,
                    after_silence: false,
                })
                .collect();
            let mut out = Vec::new();
            dsp.process(
                &mut frames,
                &mut out,
                Sound {
                    choice,
                    fast: false,
                },
                true,
            );
            assert_eq!(out.len(), 6000);
            assert!(
                out.iter()
                    .all(|v| v.samples.iter().all(|s| s.is_finite() && s.abs() <= 1.))
            );
        }
        for ms in [350, 1000] {
            dsp.reset();
            let mut frames = (0..ms * 24)
                .map(|i| Frame {
                    samples: [0., 0.],
                    percent: 100,
                    at: i / 24,
                    after_silence: false,
                })
                .collect();
            let mut out = Vec::new();
            dsp.process(
                &mut frames,
                &mut out,
                Sound {
                    choice: 0,
                    fast: true,
                },
                true,
            );
            assert_eq!(out.first().unwrap().at, 0);
            assert_eq!(out.last().unwrap().at, ms - 1);
            if ms < 430 {
                assert_eq!(out.len(), ms as usize * 24)
            } else {
                assert!(out.len() <= 432 * 24);
                assert_eq!(out.iter().filter(|f| f.after_silence).count(), 1)
            }
        }
    }
}
