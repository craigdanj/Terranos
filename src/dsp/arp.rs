//! Arpeggiator and 16-step pattern.
//!
//! The arp keeps its own list of held keys and a clock measured in beats. Steps
//! fall on a grid of the chosen division; swing lengthens even steps and shortens
//! odd ones in pairs. Each step can be switched off (a rest), scaled in velocity
//! and transposed. Everything is fixed-size: no allocation on the audio thread.

use crate::params::{ArpParams, DIVS};

const MAX_KEYS: usize = 32;
const MAX_OUT: usize = 16;

#[derive(Clone, Copy, Default)]
pub struct ArpCfg {
    pub on: bool,
    pub mode: usize,
    pub div: f64,
    pub octaves: usize,
    pub gate: f64,
    pub swing: f64,
    pub latch: bool,
    pub length: usize,
    pub step_on: [bool; 16],
    pub step_vel: [f32; 16],
    pub step_trans: [i8; 16],
}

impl ArpCfg {
    pub fn read(p: &ArpParams) -> Self {
        let mut c = ArpCfg {
            on: p.on.get() > 0.5,
            mode: p.mode.get().round().clamp(0.0, 5.0) as usize,
            div: DIVS[p.rate.get().round().clamp(0.0, 15.0) as usize].1,
            octaves: p.octaves.get().round().clamp(1.0, 4.0) as usize,
            gate: p.gate.get().clamp(0.05, 1.0) as f64,
            swing: p.swing.get().clamp(0.0, 1.0) as f64 * 0.5,
            latch: p.latch.get() > 0.5,
            length: p.length.get().round().clamp(1.0, 16.0) as usize,
            ..Default::default()
        };
        for (i, s) in p.steps.iter().enumerate().take(16) {
            c.step_on[i] = s.on.get() > 0.5;
            c.step_vel[i] = s.vel.get().clamp(0.0, 1.0);
            c.step_trans[i] = s.trans.get().round().clamp(-12.0, 12.0) as i8;
        }
        c
    }
}

/// A note change the arp wants the voice engine to make.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ArpEvent {
    On(u8, u8),
    Off(u8),
}

pub struct Arp {
    /// Keys in the order they were pressed (note, velocity).
    keys: [(u8, u8); MAX_KEYS],
    n_keys: usize,
    /// How many physical keys are down (for latch).
    physical: usize,
    /// Beats since the arp started (or the host's song position).
    pub beat: f64,
    /// Global index of the next step to fire.
    next_step: i64,
    /// Notes sounding from the current step.
    sounding: [u8; MAX_OUT],
    n_sounding: usize,
    /// Beat at which the sounding notes end.
    off_at: f64,
    /// How many notes have been played (drives the note order).
    counter: u64,
    rng: u32,
    running: bool,
    /// Step index last played, for the display.
    pub shown_step: i32,
}

impl Default for Arp {
    fn default() -> Self {
        Self {
            keys: [(0, 0); MAX_KEYS],
            n_keys: 0,
            physical: 0,
            beat: 0.0,
            next_step: 0,
            sounding: [0; MAX_OUT],
            n_sounding: 0,
            off_at: f64::MAX,
            counter: 0,
            rng: 0x2545_F491,
            running: false,
            shown_step: -1,
        }
    }
}

/// Start beat and length of global step `k` (swing works in pairs).
fn step_span(k: i64, div: f64, swing: f64) -> (f64, f64) {
    let pair = k.div_euclid(2) as f64 * div * 2.0;
    if k.rem_euclid(2) == 0 {
        (pair, div * (1.0 + swing))
    } else {
        (pair + div * (1.0 + swing), div * (1.0 - swing))
    }
}

/// First global step whose start is at or after `beat`.
fn step_at_or_after(beat: f64, div: f64, swing: f64) -> i64 {
    let mut k = (beat / div).floor() as i64 - 1;
    while step_span(k, div, swing).0 < beat - 1e-9 {
        k += 1;
    }
    k
}

impl Arp {
    pub fn is_idle(&self) -> bool {
        self.n_keys == 0 && self.n_sounding == 0
    }

    /// A key went down. `host_running` means the clock follows the host, so the
    /// first step waits for the grid instead of starting at once.
    pub fn key_on(&mut self, note: u8, vel: u8, cfg: &ArpCfg, host_running: bool) {
        if cfg.latch && self.physical == 0 {
            // a fresh chord replaces the latched one
            self.n_keys = 0;
        }
        self.physical += 1;
        if self.keys[..self.n_keys].iter().any(|k| k.0 == note) {
            return;
        }
        if self.n_keys < MAX_KEYS {
            self.keys[self.n_keys] = (note, vel);
            self.n_keys += 1;
        }
        if !self.running {
            self.running = true;
            self.counter = 0;
            if host_running {
                self.next_step = step_at_or_after(self.beat, cfg.div, cfg.swing);
            } else {
                self.beat = 0.0;
                self.next_step = 0;
            }
        }
    }

    pub fn key_off(&mut self, note: u8, cfg: &ArpCfg) {
        self.physical = self.physical.saturating_sub(1);
        if cfg.latch {
            return;
        }
        self.remove(note);
    }

    fn remove(&mut self, note: u8) {
        if let Some(i) = self.keys[..self.n_keys].iter().position(|k| k.0 == note) {
            self.keys.copy_within(i + 1..self.n_keys, i);
            self.n_keys -= 1;
        }
    }

    /// Latch was switched off: forget keys that are no longer physically held.
    /// (We can't tell which ones, so if nothing is held, clear them all.)
    pub fn unlatch(&mut self) {
        if self.physical == 0 {
            self.n_keys = 0;
        }
    }

    /// Stop everything (arp switched off, panic, preset change).
    pub fn clear(&mut self, out: &mut impl FnMut(ArpEvent)) {
        self.release(out);
        self.n_keys = 0;
        self.physical = 0;
        self.running = false;
        self.shown_step = -1;
    }

    fn release(&mut self, out: &mut impl FnMut(ArpEvent)) {
        for &n in &self.sounding[..self.n_sounding] {
            out(ArpEvent::Off(n));
        }
        self.n_sounding = 0;
        self.off_at = f64::MAX;
    }

    /// Keep the step grid sane: follow the host position (`Some(beat)`) and
    /// re-align after a jump, loop, or a change of rate or swing.
    pub fn retime(&mut self, host_beat: Option<f64>, cfg: &ArpCfg) {
        if let Some(b) = host_beat {
            self.beat = b;
        }
        if !self.running {
            return;
        }
        let start = step_span(self.next_step, cfg.div, cfg.swing).0;
        if start < self.beat - cfg.div * 1.01 || start > self.beat + cfg.div * 2.01 {
            self.next_step = step_at_or_after(self.beat, cfg.div, cfg.swing);
            if self.off_at < f64::MAX && self.off_at > self.beat + cfg.div * 4.0 {
                self.off_at = self.beat;
            }
        }
    }

    /// Beats until the next thing the arp must do.
    pub fn beats_to_event(&self, cfg: &ArpCfg) -> f64 {
        if !self.running {
            return f64::MAX;
        }
        let next = step_span(self.next_step, cfg.div, cfg.swing).0;
        (next.min(self.off_at) - self.beat).max(0.0)
    }

    /// Fire everything due at the current beat.
    pub fn fire(&mut self, cfg: &ArpCfg, out: &mut impl FnMut(ArpEvent)) {
        if !self.running {
            return;
        }
        const EPS: f64 = 1e-7;
        if self.n_sounding > 0 && self.off_at <= self.beat + EPS {
            self.release(out);
        }
        let (start, len) = step_span(self.next_step, cfg.div, cfg.swing);
        if start > self.beat + EPS {
            return;
        }
        // a new step: end the previous notes first (legato gate)
        self.release(out);
        let k = self.next_step;
        self.next_step += 1;
        if self.n_keys == 0 {
            // nothing held: stop the clock
            self.running = false;
            self.shown_step = -1;
            return;
        }
        let step = (k.rem_euclid(cfg.length as i64)) as usize;
        self.shown_step = step as i32;
        if !cfg.step_on[step] {
            return;
        }
        let trans = cfg.step_trans[step] as i32;
        let vscale = cfg.step_vel[step];
        let mut emit = |note: i32, vel: u8, s: &mut Self| {
            let n = (note + trans).clamp(0, 127) as u8;
            let v = ((vel as f32 * vscale).round() as u8).max(1);
            if s.n_sounding < MAX_OUT && !s.sounding[..s.n_sounding].contains(&n) {
                s.sounding[s.n_sounding] = n;
                s.n_sounding += 1;
                out(ArpEvent::On(n, v));
            }
        };
        if cfg.mode == 5 {
            // CHORD: every held key, one octave per step
            let oct = (self.counter % cfg.octaves as u64) as i32 * 12;
            for i in 0..self.n_keys {
                let (n, v) = self.keys[i];
                emit(n as i32 + oct, v, self);
            }
        } else if let Some((n, v)) = self.pick(cfg) {
            emit(n, v, self);
        }
        self.counter += 1;
        self.off_at = if cfg.gate >= 0.999 {
            f64::MAX
        } else {
            start + len * cfg.gate
        };
    }

    /// The note for the current counter value, by mode.
    fn pick(&mut self, cfg: &ArpCfg) -> Option<(i32, u8)> {
        let n = self.n_keys;
        if n == 0 {
            return None;
        }
        let total = n * cfg.octaves;
        // sorted by pitch (ORDER keeps press order)
        let mut sorted = [(0u8, 0u8); MAX_KEYS];
        sorted[..n].copy_from_slice(&self.keys[..n]);
        if cfg.mode != 4 {
            sorted[..n].sort_unstable_by_key(|k| k.0);
        }
        let i = match cfg.mode {
            1 => total - 1 - (self.counter as usize % total),
            2 => {
                if total == 1 {
                    0
                } else {
                    let period = 2 * total - 2;
                    let c = self.counter as usize % period;
                    if c < total {
                        c
                    } else {
                        period - c
                    }
                }
            }
            3 => {
                self.rng ^= self.rng << 13;
                self.rng ^= self.rng >> 17;
                self.rng ^= self.rng << 5;
                self.rng as usize % total
            }
            _ => self.counter as usize % total,
        };
        let (note, vel) = sorted[i % n];
        Some((note as i32 + (i / n) as i32 * 12, vel))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(mode: usize) -> ArpCfg {
        ArpCfg {
            on: true,
            mode,
            div: 0.25,
            octaves: 1,
            gate: 0.5,
            swing: 0.0,
            latch: false,
            length: 16,
            step_on: [true; 16],
            step_vel: [1.0; 16],
            step_trans: [0; 16],
        }
    }

    /// Run the arp for `beats`, returning (beat, event) pairs.
    fn run(arp: &mut Arp, c: &ArpCfg, beats: f64) -> Vec<(f64, ArpEvent)> {
        let mut out = vec![];
        let end = arp.beat + beats;
        loop {
            let b = arp.beat;
            arp.fire(c, &mut |e| out.push((b, e)));
            let d = arp.beats_to_event(c);
            if arp.beat + d >= end || d == f64::MAX {
                break;
            }
            arp.beat += d.max(1e-6);
        }
        out
    }

    fn ons(ev: &[(f64, ArpEvent)]) -> Vec<u8> {
        ev.iter()
            .filter_map(|(_, e)| {
                if let ArpEvent::On(n, _) = e {
                    Some(*n)
                } else {
                    None
                }
            })
            .collect()
    }

    #[test]
    fn up_down_and_octaves() {
        let mut c = cfg(0);
        let mut a = Arp::default();
        for n in [64, 60, 67] {
            a.key_on(n, 100, &c, false);
        }
        assert_eq!(ons(&run(&mut a, &c, 1.49)), vec![60, 64, 67, 60, 64, 67]);
        c.mode = 2;
        c.octaves = 2;
        let mut a = Arp::default();
        for n in [60, 64] {
            a.key_on(n, 100, &c, false);
        }
        assert_eq!(
            ons(&run(&mut a, &c, 1.99)),
            vec![60, 64, 72, 76, 72, 64, 60, 64]
        );
    }

    #[test]
    fn gate_rests_transpose_and_timing() {
        let mut c = cfg(0);
        c.step_on[1] = false;
        c.step_trans[2] = 12;
        let mut a = Arp::default();
        a.key_on(60, 100, &c, false);
        let ev = run(&mut a, &c, 0.99);
        // steps at 0, (rest), 0.5, 0.75 with half-length gates
        let on_times: Vec<f64> = ev
            .iter()
            .filter(|e| matches!(e.1, ArpEvent::On(..)))
            .map(|e| e.0)
            .collect();
        assert_eq!(on_times, vec![0.0, 0.5, 0.75]);
        assert_eq!(ons(&ev), vec![60, 72, 60]);
        let off = ev
            .iter()
            .find(|e| matches!(e.1, ArpEvent::Off(60)))
            .unwrap()
            .0;
        assert!((off - 0.125).abs() < 1e-6);
    }

    #[test]
    fn swing_and_release() {
        let mut c = cfg(0);
        c.swing = 0.25;
        c.gate = 1.0;
        let mut a = Arp::default();
        a.key_on(60, 100, &c, false);
        let ev = run(&mut a, &c, 0.99);
        let on_times: Vec<f64> = ev
            .iter()
            .filter(|e| matches!(e.1, ArpEvent::On(..)))
            .map(|e| e.0)
            .collect();
        assert!((on_times[1] - 0.3125).abs() < 1e-9 && (on_times[2] - 0.5).abs() < 1e-9);
        a.key_off(60, &c);
        let mut n = 0;
        let mut offs = 0;
        a.beat += a.beats_to_event(&c);
        a.fire(&c, &mut |e| {
            n += 1;
            offs += matches!(e, ArpEvent::Off(_)) as usize
        });
        assert_eq!((n, offs), (1, 1));
        assert!(a.is_idle());
    }

    #[test]
    fn latch_holds_until_new_chord() {
        let mut c = cfg(0);
        c.latch = true;
        let mut a = Arp::default();
        a.key_on(60, 100, &c, false);
        a.key_off(60, &c);
        assert_eq!(ons(&run(&mut a, &c, 0.49)), vec![60, 60]);
        a.key_on(62, 100, &c, false);
        assert_eq!(ons(&run(&mut a, &c, 0.24)), vec![62]);
    }
}
