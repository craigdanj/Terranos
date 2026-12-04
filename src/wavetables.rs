//! Factory wavetables.
//!
//! Each table is a sequence of single-cycle frames. Every frame is stored as a
//! set of band-limited "mip" levels — level *k* keeps at most `1023 >> k`
//! harmonics and is resampled to the smallest power-of-two length that still
//! holds them. At play time the oscillator picks the level whose highest
//! harmonic stays below 0.45 × the sample rate, so tables never alias on
//! static playback. Spectra are computed with Soniclaw's FFT.

use soniclaw::core::Error;
use soniclaw::dsp::advanced::spectral::{Complex32, FftProcessor};
use std::f32::consts::{PI, TAU};

/// Generation resolution of one frame.
pub const FRAME_LEN: usize = 2048;
/// Frames per factory table.
pub const FRAMES: usize = 32;
/// Points per frame kept for the UI's 3-D view.
pub const DISPLAY_LEN: usize = 128;
const TOP_HARMONIC: usize = FRAME_LEN / 2 - 1;

struct Level {
    data: Vec<f32>,
    mask: usize,
}

struct Frame {
    levels: Vec<Level>,
}

pub struct Table {
    pub name: &'static str,
    frames: Vec<Frame>,
    /// Down-sampled frames for drawing.
    pub display: Vec<Vec<f32>>,
}

pub struct Bank {
    pub tables: Vec<Table>,
    /// `levels[k]` = highest harmonic kept at mip level k.
    harmonics: Vec<usize>,
}

impl Bank {
    pub fn names(&self) -> Vec<&'static str> {
        self.tables.iter().map(|t| t.name).collect()
    }

    /// Mip level to use for a fundamental of `hz` at `sr`.
    #[inline]
    pub fn level_for(&self, hz: f32, sr: f32) -> usize {
        let max = (sr * 0.45 / hz.max(1.0)) as usize;
        self.harmonics.iter().position(|h| *h <= max).unwrap_or(self.harmonics.len() - 1)
    }

    /// Read table `t` at `phase` (0..1), `pos` (0..1 across frames), mip `level`.
    #[inline]
    pub fn read(&self, t: usize, phase: f32, pos: f32, level: usize) -> f32 {
        let table = &self.tables[t];
        let n = table.frames.len();
        let fp = pos.clamp(0.0, 1.0) * (n - 1) as f32;
        let a = fp as usize;
        let b = (a + 1).min(n - 1);
        let frac = fp - a as f32;
        let la = &table.frames[a].levels[level];
        let x = read_level(la, phase);
        if frac <= 1e-6 {
            return x;
        }
        x + (read_level(&table.frames[b].levels[level], phase) - x) * frac
    }
}

#[inline]
fn read_level(l: &Level, phase: f32) -> f32 {
    let len = l.data.len();
    let pos = phase * len as f32;
    let i = pos as usize & l.mask;
    let j = (i + 1) & l.mask;
    let f = pos - pos.floor();
    l.data[i] + (l.data[j] - l.data[i]) * f
}

/// A frame generator: `(frame position 0..1, phase 0..1) -> sample`.
type Gen = fn(f32, f32) -> f32;

/// Additive helper: sum of `amp(k)` × sin(2πkx) for k in 1..=n.
fn additive(x: f32, n: usize, amp: impl Fn(usize) -> f32) -> f32 {
    (1..=n).map(|k| amp(k) * (TAU * k as f32 * x).sin()).sum()
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn hash(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFFFF) as f32 / 65535.0
}

fn basic_shapes(t: f32, x: f32) -> f32 {
    let sine = (TAU * x).sin();
    let tri = if x < 0.25 { 4.0 * x } else if x < 0.75 { 2.0 - 4.0 * x } else { 4.0 * x - 4.0 };
    let saw = 1.0 - 2.0 * ((x + 0.5) % 1.0);
    let sq = if x < 0.5 { 1.0 } else { -1.0 };
    let s = t * 3.0;
    match s as usize {
        0 => lerp(sine, tri, s),
        1 => lerp(tri, saw, s - 1.0),
        _ => lerp(saw, sq, (s - 2.0).min(1.0)),
    }
}

fn harmonic_sweep(t: f32, x: f32) -> f32 {
    let n = 1.0 + t * 63.0;
    additive(x, n.ceil() as usize, |k| {
        let w = if (k as f32) > n.floor() { n.fract() } else { 1.0 };
        w / k as f32
    })
}

fn pwm(t: f32, x: f32) -> f32 {
    let w = lerp(0.5, 0.04, t);
    if x < w { 1.0 } else { -1.0 }
}

fn vowels(t: f32, x: f32) -> f32 {
    // (F1, F2, F3) for A E I O U, relative to a 110 Hz fundamental
    const V: [[f32; 3]; 5] = [[800.0, 1150.0, 2900.0], [400.0, 1700.0, 2600.0], [300.0, 2200.0, 3000.0], [450.0, 800.0, 2830.0], [325.0, 700.0, 2530.0]];
    let s = t * 4.0;
    let i = (s as usize).min(3);
    let f = s - i as f32;
    let fm: Vec<f32> = (0..3).map(|j| lerp(V[i][j], V[i + 1][j], f)).collect();
    additive(x, 60, |k| {
        let hz = 110.0 * k as f32;
        let g = |c: f32, bw: f32| (-((hz - c) / bw).powi(2)).exp();
        (g(fm[0], 90.0) + 0.6 * g(fm[1], 130.0) + 0.3 * g(fm[2], 200.0)) * (1.0 / (k as f32).sqrt())
    })
}

fn fm_bells(t: f32, x: f32) -> f32 {
    let index = t * 7.0;
    (TAU * x + index * (TAU * 3.5 * x).sin() * (TAU * x).sin()).sin()
}

fn hard_sync(t: f32, x: f32) -> f32 {
    let ratio = 1.0 + t * 7.0;
    let s = (x * ratio).fract();
    (1.0 - 2.0 * s) * (0.5 - 0.5 * (TAU * x).cos()).sqrt().max(0.05)
}

fn wavefold(t: f32, x: f32) -> f32 {
    let g = 1.0 + t * 7.0;
    ((TAU * x).sin() * g * PI * 0.5).sin()
}

fn phase_distortion(t: f32, x: f32) -> f32 {
    let d = lerp(0.5, 0.02, t);
    let xp = if x < d { x * 0.5 / d } else { 0.5 + (x - d) * 0.5 / (1.0 - d) };
    -(TAU * xp).cos()
}

fn digital(t: f32, x: f32) -> f32 {
    let bits = lerp(16.0, 1.5, t);
    let steps = 2f32.powf(bits);
    let held = (x * lerp(256.0, 12.0, t)).floor() / lerp(256.0, 12.0, t);
    ((TAU * held).sin() * steps).round() / steps
}

fn drawbars(t: f32, x: f32) -> f32 {
    // Hammond footages 16', 5⅓', 8', 4', 2⅔', 2', 1⅗', 1⅓', 1' as harmonic multiples of 16'
    const H: [f32; 9] = [0.5, 1.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0];
    const REG: [[f32; 9]; 4] = [[8.0, 8.0, 8.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], [8.0, 6.0, 8.0, 6.0, 4.0, 0.0, 0.0, 0.0, 0.0], [8.0, 8.0, 8.0, 8.0, 8.0, 8.0, 8.0, 8.0, 8.0], [0.0, 0.0, 8.0, 0.0, 0.0, 6.0, 0.0, 6.0, 8.0]];
    let s = t * 3.0;
    let i = (s as usize).min(2);
    let f = s - i as f32;
    (0..9)
        .map(|k| {
            let lvl = lerp(REG[i][k], REG[i + 1][k], f) / 8.0;
            lvl * (TAU * H[k] * 2.0 * x).sin()
        })
        .sum()
}

fn comb(t: f32, x: f32) -> f32 {
    let spacing = 0.04 + t * 0.35;
    additive(x, 96, |k| (0.5 + 0.5 * (TAU * k as f32 * spacing).cos()).powi(2) / (k as f32).powf(0.6))
}

fn chaos(t: f32, x: f32) -> f32 {
    let s = t * 6.0;
    let a = s as u32;
    let f = s.fract();
    additive(x, 48, |k| {
        let r = lerp(hash(a * 131 + k as u32), hash((a + 1) * 131 + k as u32), f);
        r * r / (k as f32).powf(0.8)
    })
}

const FACTORY: [(&str, Gen); 12] = [
    ("Basic Shapes", basic_shapes),
    ("Harmonic Sweep", harmonic_sweep),
    ("Pulse Width", pwm),
    ("Vowels", vowels),
    ("FM Bells", fm_bells),
    ("Hard Sync", hard_sync),
    ("Wavefold", wavefold),
    ("Phase Distortion", phase_distortion),
    ("Digital", digital),
    ("Drawbars", drawbars),
    ("Spectral Comb", comb),
    ("Chaos", chaos),
];

/// Build every factory table. Takes a fraction of a second in release builds.
pub fn factory_bank() -> Result<Bank, Error> {
    let mut harmonics = vec![];
    let mut h = TOP_HARMONIC;
    while h >= 1 {
        harmonics.push(h);
        h /= 2;
    }
    let mut ffts: Vec<(usize, FftProcessor)> = vec![];
    let mut fft_for = |n: usize| -> Result<usize, Error> {
        if let Some(i) = ffts.iter().position(|(s, _)| *s == n) {
            return Ok(i);
        }
        ffts.push((n, FftProcessor::new(n)?));
        Ok(ffts.len() - 1)
    };
    // Pre-create the processors we need.
    let full = fft_for(FRAME_LEN)?;
    let sizes: Vec<usize> = harmonics.iter().map(|h| (h * 4).next_power_of_two().clamp(64, FRAME_LEN)).collect();
    let size_idx: Vec<usize> = sizes.iter().map(|s| fft_for(*s)).collect::<Result<_, _>>()?;

    let mut tables = vec![];
    for (name, gen) in FACTORY {
        let mut frames = vec![];
        let mut display = vec![];
        for f in 0..FRAMES {
            let t = f as f32 / (FRAMES - 1) as f32;
            let mut spec: Vec<Complex32> = (0..FRAME_LEN).map(|i| Complex32::new(gen(t, i as f32 / FRAME_LEN as f32), 0.0)).collect();
            ffts[full].1.forward(&mut spec)?;
            spec[0] = Complex32::default(); // remove DC
            let mut levels = vec![];
            for (li, &hmax) in harmonics.iter().enumerate() {
                let n = sizes[li];
                let mut bins = vec![Complex32::default(); n];
                for k in 1..=hmax.min(n / 2 - 1) {
                    // scale keeps amplitude when the inverse length changes
                    let s = n as f32 / FRAME_LEN as f32;
                    bins[k] = spec[k] * s;
                    bins[n - k] = spec[FRAME_LEN - k] * s;
                }
                ffts[size_idx[li]].1.inverse(&mut bins)?;
                levels.push(Level { data: bins.iter().map(|c| c.re).collect(), mask: n - 1 });
            }
            // normalise every level by the full-band peak so morphing keeps loudness steady
            let peak = levels[0].data.iter().fold(1e-6f32, |m, x| m.max(x.abs()));
            for l in &mut levels {
                for x in &mut l.data {
                    *x /= peak;
                }
            }
            let step = FRAME_LEN / DISPLAY_LEN;
            display.push((0..DISPLAY_LEN).map(|i| levels[0].data[i * step]).collect());
            frames.push(Frame { levels });
        }
        tables.push(Table { name, frames, display });
    }
    Ok(Bank { tables, harmonics })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bank_is_finite_and_normalised() {
        let bank = factory_bank().unwrap();
        assert_eq!(bank.tables.len(), 12);
        for t in 0..bank.tables.len() {
            for &pos in &[0.0, 0.37, 1.0] {
                let mut peak = 0.0f32;
                for i in 0..512 {
                    let v = bank.read(t, i as f32 / 512.0, pos, 0);
                    assert!(v.is_finite());
                    peak = peak.max(v.abs());
                }
                assert!(peak > 0.2 && peak <= 1.01, "table {t} pos {pos} peak {peak}");
            }
        }
    }

    #[test]
    fn high_notes_use_band_limited_levels() {
        let bank = factory_bank().unwrap();
        assert_eq!(bank.level_for(20.0, 48_000.0), 0);
        let l = bank.level_for(5_000.0, 48_000.0);
        assert!(bank.harmonics[l] as f32 * 5_000.0 <= 48_000.0 * 0.45);
    }
}
