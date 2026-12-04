//! Small DSP building blocks used per voice. All `Copy`, no allocation.

use std::f32::consts::{PI, TAU};

// ---------------------------------------------------------------------------
// Envelope
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

/// Per-block envelope coefficients derived from A/D/S/R parameters.
#[derive(Clone, Copy, Debug)]
pub struct EnvCoefs {
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
}

impl EnvCoefs {
    /// Times in seconds; each segment reaches ~99% of its target in the given time.
    pub fn new(a: f32, d: f32, s: f32, r: f32, sr: f32) -> Self {
        let rate = |t: f32, target_ratio: f32| 1.0 - target_ratio.powf(1.0 / (t.max(0.0005) * sr));
        Self {
            // analogue-style attack overshoots towards 1.3 so the curve is convex and lands on 1
            attack: rate(a, 0.3 / 1.3),
            decay: rate(d, 0.01),
            sustain: s.clamp(0.0, 1.0),
            release: rate(r, 0.001),
        }
    }
}

/// Exponential ADSR with click-free retriggering (attacks start from the current level).
#[derive(Clone, Copy, Debug, Default)]
pub struct Env {
    stage: Stage,
    pub level: f32,
}

impl Env {
    pub fn gate_on(&mut self, legato: bool) {
        if !(legato && self.stage != Stage::Idle && self.stage != Stage::Release) {
            self.stage = Stage::Attack;
        }
    }
    pub fn gate_off(&mut self) {
        if self.stage != Stage::Idle {
            self.stage = Stage::Release;
        }
    }
    pub fn is_idle(&self) -> bool {
        self.stage == Stage::Idle
    }
    pub fn kill(&mut self) {
        self.stage = Stage::Idle;
        self.level = 0.0;
    }
    #[inline]
    pub fn next(&mut self, c: &EnvCoefs) -> f32 {
        match self.stage {
            Stage::Idle => {}
            Stage::Attack => {
                self.level += (1.3 - self.level) * c.attack;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => {
                self.level += (c.sustain - self.level) * c.decay;
                if (self.level - c.sustain).abs() < 1e-4 {
                    self.stage = Stage::Sustain;
                }
            }
            Stage::Sustain => self.level += (c.sustain - self.level) * 0.002,
            Stage::Release => {
                self.level -= self.level * c.release;
                if self.level < 1e-5 {
                    self.kill();
                }
            }
        }
        self.level
    }
}

// ---------------------------------------------------------------------------
// LFO
// ---------------------------------------------------------------------------

/// Shapes in the same order as `params::LFO_SHAPES` and crug's `LfoShape::ALL`.
#[inline]
pub fn lfo_value(shape: usize, phase: f32, held: f32) -> f32 {
    let t = phase - phase.floor();
    match shape {
        0 => (TAU * t).sin(),
        1 => {
            if t < 0.25 {
                4.0 * t
            } else if t < 0.75 {
                2.0 - 4.0 * t
            } else {
                4.0 * t - 4.0
            }
        }
        2 => 1.0 - 2.0 * t,
        3 => 2.0 * t - 1.0,
        4 => {
            if t < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        _ => held,
    }
}

/// Cheap deterministic noise / random source.
#[derive(Clone, Copy, Debug)]
pub struct Rng(pub u32);

impl Rng {
    #[inline]
    pub fn next_f32(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

// ---------------------------------------------------------------------------
// Filter: TPT state-variable (Simper/Zavalishin), stable under fast modulation
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default)]
pub struct SvfCoef {
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
}

/// The bilinear-transform frequency warp: `g = tan(π·fc/sr)`.
#[inline]
pub fn prewarp(cutoff: f32, sr: f32) -> f32 {
    (PI * cutoff.clamp(10.0, sr * 0.48) / sr).tan()
}

impl SvfCoef {
    /// `res` 0..=1 (1 = near self-oscillation).
    pub fn new(cutoff: f32, res: f32, sr: f32) -> Self {
        Self::from_g(prewarp(cutoff, sr), res)
    }

    /// From a pre-warped `g` (see [`prewarp`]): cheap enough to run every sample.
    #[inline]
    pub fn from_g(g: f32, res: f32) -> Self {
        let k = 2.0 - 1.96 * res.clamp(0.0, 1.0);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        Self {
            a1,
            a2,
            a3: g * a2,
            k,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    /// Returns (low, band, high).
    #[inline]
    fn tick(&mut self, c: &SvfCoef, v0: f32) -> (f32, f32, f32) {
        let v3 = v0 - self.ic2;
        let v1 = c.a1 * self.ic1 + c.a2 * v3;
        let v2 = self.ic2 + c.a2 * self.ic1 + c.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, v1, v0 - c.k * v1 - v2)
    }
}

/// One filter slot for one channel: two SVF stages (so LP24 is available) and
/// a 4-pole ladder.
#[derive(Clone, Copy, Debug, Default)]
pub struct Filter {
    a: Svf,
    b: Svf,
    ladder: [f32; 4],
}

/// Filter type index of the ladder in `params::FILTER_TYPES`.
pub const LADDER: usize = 5;

/// Coefficients for both stages of a [`Filter`].
#[derive(Clone, Copy, Debug, Default)]
pub struct FilterCoef {
    pub main: SvfCoef,
    pub second: SvfCoef,
    pub kind: usize,
    pub drive: f32,
    /// Ladder: one-pole gain G = g/(1+g), 1/(1+g), feedback k.
    lg: f32,
    linv: f32,
    lk: f32,
}

impl FilterCoef {
    pub fn new(kind: usize, cutoff: f32, res: f32, drive: f32, sr: f32) -> Self {
        Self::from_g(kind, prewarp(cutoff, sr), res, drive)
    }

    /// From a pre-warped `g`; the voice engine interpolates `g` per sample.
    #[inline]
    pub fn from_g(kind: usize, g: f32, res: f32, drive: f32) -> Self {
        let res = res.clamp(0.0, 1.0);
        if kind == LADDER {
            let linv = 1.0 / (1.0 + g);
            return Self { main: SvfCoef::default(), second: SvfCoef::default(), kind, drive, lg: g * linv, linv, lk: res * 4.1 };
        }
        Self {
            main: SvfCoef::from_g(g, res),
            // second LP24 stage is gently resonant so the peak doesn't double up
            second: if kind == 0 { SvfCoef::from_g(g, res * 0.35) } else { SvfCoef::default() },
            kind,
            drive,
            lg: 0.0,
            linv: 0.0,
            lk: 0.0,
        }
    }
}

/// tanh-like soft clip: exact at 0, smooth, ±1 beyond ±3. Cheap enough per sample.
#[inline]
pub fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

impl Filter {
    #[inline]
    pub fn process(&mut self, c: &FilterCoef, x: f32) -> f32 {
        let x = if c.drive > 0.001 {
            let g = 1.0 + c.drive * 8.0;
            (x * g).tanh() / g.sqrt()
        } else {
            x
        };
        if c.kind == LADDER {
            return self.ladder(c, x);
        }
        let (lp, bp, hp) = self.a.tick(&c.main, x);
        let y = match c.kind {
            0 => self.b.tick(&c.second, lp).0,
            1 => lp,
            2 => bp,
            3 => hp,
            _ => x - c.main.k * bp,
        };
        // keep the integrators bounded if fed garbage
        if !y.is_finite() {
            *self = Self::default();
            return 0.0;
        }
        y
    }

    /// Zero-delay-feedback 4-pole ladder (TPT one-poles, after Zavalishin), with
    /// the feedback path solved exactly and then saturated, so resonance stays
    /// bounded and self-oscillates near full RESO.
    #[inline]
    fn ladder(&mut self, c: &FilterCoef, x: f32) -> f32 {
        let (g, k, s) = (c.lg, c.lk, &mut self.ladder);
        // y4 = G⁴·u + Σ, where Σ collects the stage states
        let g2 = g * g;
        let sigma = (g2 * g * s[0] + g2 * s[1] + g * s[2] + s[3]) * c.linv;
        let u = soft_clip((x - k * sigma) / (1.0 + k * g2 * g2));
        let mut y = u;
        for st in s.iter_mut() {
            let v = (y - *st) * g;
            y = v + *st;
            *st = y + v;
        }
        // resonance thins the low end of a ladder; give some of it back
        let out = y * (1.0 + 0.3 * k);
        if !out.is_finite() {
            *s = [0.0; 4];
            return 0.0;
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Oversampling: half-band FIR decimators (2:1), designed at start-up
// ---------------------------------------------------------------------------

/// Kaiser-windowed half-band low-pass, `taps` = 4m + 3. Only the centre tap and
/// odd offsets are non-zero; returns (centre, [tap at offset ±1, ±3, …]).
fn halfband(taps: usize, beta: f64) -> (f32, Vec<f32>) {
    fn i0(x: f64) -> f64 {
        let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
        while term > 1e-12 * sum {
            term *= (x / (2.0 * k)).powi(2);
            sum += term;
            k += 1.0;
        }
        sum
    }
    let m = (taps - 1) as f64 / 2.0;
    let h = |n: f64| {
        let t = n - m;
        let sinc = if t == 0.0 { 1.0 } else { (std::f64::consts::PI * t / 2.0).sin() / (std::f64::consts::PI * t / 2.0) };
        let w = i0(beta * (1.0 - (t / m).powi(2)).max(0.0).sqrt()) / i0(beta);
        0.5 * sinc * w
    };
    let side: Vec<f64> = (0..(taps / 4 + 1)).map(|j| h(m + 1.0 + 2.0 * j as f64)).filter(|v| v.abs() > 1e-12).collect();
    // normalise for unity gain at DC
    let total = 0.5 + 2.0 * side.iter().sum::<f64>();
    ((0.5 / total) as f32, side.iter().map(|v| (v / total) as f32).collect())
}

/// Number of non-zero side pairs in each stage.
const HB_MAIN: usize = 16; // 63 taps: 2× → 1×, flat to ~20 kHz at 48 kHz
const HB_FIRST: usize = 6; // 23 taps: 4× → 2× (its transition band is far above audio)

pub struct HalfbandCoefs {
    main: (f32, [f32; HB_MAIN]),
    first: (f32, [f32; HB_FIRST]),
}

impl HalfbandCoefs {
    pub fn new() -> Self {
        let (c1, s1) = halfband(4 * HB_MAIN - 1, 8.0);
        let (c2, s2) = halfband(4 * HB_FIRST - 1, 8.6);
        let mut a = [0.0; HB_MAIN];
        a.copy_from_slice(&s1[..HB_MAIN]);
        let mut b = [0.0; HB_FIRST];
        b.copy_from_slice(&s2[..HB_FIRST]);
        Self { main: (c1, a), first: (c2, b) }
    }
}

impl Default for HalfbandCoefs {
    fn default() -> Self {
        Self::new()
    }
}

/// History for one 2:1 stage with `P` side pairs (ring of 4P samples, doubled
/// so the newest window is always contiguous).
#[derive(Clone, Copy)]
struct HbState<const N: usize> {
    buf: [f32; N],
    pos: usize,
}

impl<const N: usize> Default for HbState<N> {
    fn default() -> Self {
        Self { buf: [0.0; N], pos: 0 }
    }
}

impl<const N: usize> HbState<N> {
    #[inline]
    fn push(&mut self, x: f32) {
        let half = N / 2;
        self.buf[self.pos] = x;
        self.buf[self.pos + half] = x;
        self.pos = (self.pos + 1) % half;
    }

    /// Filter output for the current window (`side` = taps at odd offsets).
    #[inline]
    fn out(&self, centre: f32, side: &[f32]) -> f32 {
        let half = N / 2; // window length = 4P - 1 (+1 spare)
        let w = &self.buf[self.pos..self.pos + half];
        let mid = (half - 2) / 2; // centre index of a (4P-1)-tap window
        let mut y = centre * w[mid];
        for (j, h) in side.iter().enumerate() {
            let d = 2 * j + 1;
            y += h * (w[mid - d] + w[mid + d]);
        }
        y
    }
}

/// Decimates one channel from 2× or 4× back to the base rate.
#[derive(Clone, Copy, Default)]
pub struct Decimator {
    main: HbState<{ 2 * 4 * HB_MAIN }>,
    first: HbState<{ 2 * 4 * HB_FIRST }>,
    /// 2× samples waiting for the main stage.
    pair: [f32; 2],
    count: usize,
}

impl Decimator {
    /// Feed `factor` (2 or 4) oversampled inputs, get one base-rate output.
    #[inline]
    pub fn process(&mut self, c: &HalfbandCoefs, xs: &[f32]) -> f32 {
        match xs.len() {
            4 => {
                // 4× → 2×: two outputs of the short stage, then 2× → 1×
                self.first.push(xs[0]);
                self.first.push(xs[1]);
                let a = self.first.out(c.first.0, &c.first.1);
                self.first.push(xs[2]);
                self.first.push(xs[3]);
                let b = self.first.out(c.first.0, &c.first.1);
                self.main.push(a);
                self.main.push(b);
            }
            2 => {
                self.main.push(xs[0]);
                self.main.push(xs[1]);
            }
            _ => return xs.first().copied().unwrap_or(0.0),
        }
        let _ = (&self.pair, self.count);
        self.main.out(c.main.0, &c.main.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_runs_full_cycle() {
        let sr = 48_000.0;
        let c = EnvCoefs::new(0.01, 0.1, 0.5, 0.1, sr);
        let mut e = Env::default();
        e.gate_on(false);
        let mut peak: f32 = 0.0;
        for _ in 0..(sr * 0.5) as usize {
            peak = peak.max(e.next(&c));
        }
        assert!((peak - 1.0).abs() < 1e-3);
        assert!((e.level - 0.5).abs() < 0.01);
        e.gate_off();
        for _ in 0..(sr * 0.5) as usize {
            e.next(&c);
        }
        assert!(e.is_idle());
    }

    #[test]
    fn ladder_is_a_resonant_lowpass_that_stays_bounded() {
        let sr = 48_000.0;
        let tone = |hz: f32, res: f32| {
            let c = FilterCoef::new(LADDER, 1000.0, res, 0.0, sr);
            let mut f = Filter::default();
            let mut e = 0.0;
            for i in 0..9600 {
                let y = f.process(&c, 0.1 * (TAU * hz * i as f32 / sr).sin());
                if i > 4800 {
                    e += y * y;
                }
            }
            (e / 4800.0 * 2.0).sqrt() / 0.1
        };
        assert!((tone(100.0, 0.0) - 1.0).abs() < 0.1, "passes lows");
        assert!(tone(8000.0, 0.0) < 0.002, "~24 dB/oct: three octaves up is below −54 dB, got {}", tone(8000.0, 0.0));
        assert!(tone(1000.0, 0.8) > 2.0 * tone(1000.0, 0.0), "resonance peaks at the cutoff");
        // full resonance with an impulse: rings, but stays bounded
        let c = FilterCoef::new(LADDER, 800.0, 1.0, 0.0, sr);
        let mut f = Filter::default();
        let mut peak = 0.0f32;
        let mut late = 0.0f32;
        for i in 0..48_000 {
            let y = f.process(&c, if i == 0 { 1.0 } else { 0.0 });
            assert!(y.is_finite());
            peak = peak.max(y.abs());
            if i > 40_000 {
                late = late.max(y.abs());
            }
        }
        assert!(peak < 4.0, "bounded, got {peak}");
        assert!(late > 0.05, "self-oscillates at full RESO, got {late}");
    }

    #[test]
    fn halfband_decimators_pass_audio_and_reject_images() {
        let c = HalfbandCoefs::new();
        // (rate factor, tone as a fraction of the base sample rate) → gain
        let gain = |factor: usize, f: f32| {
            let mut d = Decimator::default();
            let mut e = 0.0;
            let n = 8192;
            for i in 0..n {
                // phase in f64: f32 loses precision at large arguments and adds noise
                let xs: Vec<f32> = (0..factor).map(|k| (std::f64::consts::TAU * f as f64 * (i * factor + k) as f64 / factor as f64).sin() as f32).collect();
                let y = d.process(&c, &xs);
                if i > 200 {
                    e += y * y;
                }
            }
            (e / (n - 201) as f32 * 2.0).sqrt()
        };
        for factor in [2, 4] {
            assert!((gain(factor, 0.1) - 1.0).abs() < 0.01, "flat at 4.8 kHz");
            assert!((gain(factor, 0.4) - 1.0).abs() < 0.03, "flat at 19.2 kHz: {}", gain(factor, 0.4));
            // a tone above the base Nyquist (it would alias without oversampling)
            assert!(gain(factor, 0.7) < 3e-4, "rejects 33.6 kHz (> 70 dB): {}", gain(factor, 0.7));
        }
        assert!(gain(4, 1.6) < 3e-4, "4×: rejects 77 kHz too: {}", gain(4, 1.6));
    }

    #[test]
    fn lowpass_attenuates_highs() {
        let sr = 48_000.0;
        let c = FilterCoef::new(0, 500.0, 0.0, 0.0, sr);
        let mut f = Filter::default();
        let mut e = 0.0;
        for i in 0..4800 {
            let x = (TAU * 8000.0 * i as f32 / sr).sin();
            let y = f.process(&c, x);
            if i > 2400 {
                e += y * y;
            }
        }
        assert!(e / 2400.0 < 1e-4, "{e}");
    }
}

/// PolyBLEP residual for a discontinuity at phase 0 (`dt` = phase increment).
#[inline]
fn poly_blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// Virtual-analog oscillator. `shape` morphs triangle → saw (0..0.5) → pulse
/// (0.5..1); `pw` is the pulse width (0.05..0.5). Saw and pulse edges are
/// smoothed with PolyBLEP; the pulse's DC offset is removed.
#[inline]
pub fn analog(ph: f32, dt: f32, shape: f32, pw: f32) -> f32 {
    let dt = dt.clamp(1e-6, 0.45);
    let saw = 2.0 * ph - 1.0 - poly_blep(ph, dt);
    let shape = shape.clamp(0.0, 1.0);
    if shape < 0.5 {
        let tri = 1.0 - 4.0 * (ph - 0.5).abs();
        let k = shape * 2.0;
        tri + (saw - tri) * k
    } else {
        let pw = pw.clamp(0.02, 0.5);
        let mut pulse = if ph < pw { 1.0 } else { -1.0 };
        pulse += poly_blep(ph, dt);
        let t2 = ph - pw;
        pulse -= poly_blep(t2 - t2.floor(), dt);
        pulse -= 2.0 * pw - 1.0;
        let k = (shape - 0.5) * 2.0;
        saw + (pulse - saw) * k
    }
}

/// sin(2π·x) for x in 0..1, accurate to ~1e-3 — plenty for an FM modulator.
#[inline]
pub fn fast_sin(x: f32) -> f32 {
    // parabolic approximation with one refinement step
    let t = x - x.floor();
    let y = if t < 0.5 {
        16.0 * t * (0.5 - t)
    } else {
        -16.0 * (t - 0.5) * (1.0 - t)
    };
    0.225 * (y * y.abs() - y) + y
}

#[cfg(test)]
mod osc_tests {
    use super::*;

    #[test]
    fn fast_sin_is_close() {
        for i in 0..1000 {
            let x = i as f32 / 1000.0;
            assert!(
                (fast_sin(x) - (x * std::f32::consts::TAU).sin()).abs() < 2e-3,
                "{x}"
            );
        }
    }

    #[test]
    fn analog_shapes_are_bounded_and_dc_free() {
        for &shape in &[0.0, 0.25, 0.5, 0.75, 1.0] {
            for &pw in &[0.5, 0.2, 0.05] {
                let n = 4800;
                let dt = 1.0 / 480.0;
                let mut sum = 0.0;
                for i in 0..n {
                    let v = analog((i as f32 * dt).fract(), dt, shape, pw);
                    assert!(v.abs() <= 2.0);
                    sum += v;
                }
                assert!(
                    (sum / n as f32).abs() < 0.02,
                    "shape {shape} pw {pw} dc {}",
                    sum / n as f32
                );
            }
        }
    }
}
