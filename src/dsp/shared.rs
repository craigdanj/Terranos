//! Lock-free audio → UI telemetry. The audio thread stores, the UI loads.

use crate::params::{ND, NS};
use crate::wavetables::Bank;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct Shared {
    voices: AtomicU32,
    notes: [AtomicU64; 2],
    /// Last-played voice's modulation sources and scaled destination offsets.
    src: [AtomicU32; NS],
    dest: [AtomicU32; ND],
    /// CPU: when the current block started (ns since `clock_base`), the
    /// smoothed load and the recent peak (fractions of real time).
    block_start: AtomicU64,
    cpu: AtomicU32,
    cpu_peak: AtomicU32,
    /// Chord memory is waiting for a chord to be played.
    chord_learn: AtomicBool,
    /// Compressor gain reduction (dB) over the last block.
    comp_gr: AtomicU32,
    /// Last-played voice's MSEG playheads (0..1).
    mseg_pos: [AtomicU32; 2],
    live_pos: [AtomicU32; 2],
    live: AtomicU32,
    amp: AtomicU32,
    peak: [AtomicU32; 2],
    /// Tempo in use this block (host clock or the BPM parameter).
    tempo: AtomicU32,
    /// Set by a plugin host wrapper: follow the host's tempo instead of `clock.bpm`.
    pub host_clock: AtomicBool,
    /// Arp step that last played (−1 = idle), for the step display.
    arp_step: AtomicI32,
    /// UI → audio: a new wavetable bank to switch to.
    /// The audio thread only ever `try_lock`s these, so it can never block.
    pub bank_in: Mutex<Option<Arc<Bank>>>,
    /// Audio → UI: the bank that was replaced, dropped on the UI thread.
    pub bank_out: Mutex<Option<Arc<Bank>>>,
    /// MIDI learn: index + 1 of the parameter waiting for a controller (0 = none)…
    learn_target: AtomicI32,
    /// …and whether that knob is logarithmic (cutoff, rates, times).
    learn_log: AtomicBool,
    /// Controller number → learned parameter.
    cc_map: CcMap,
}

/// One entry per MIDI controller number: 0 = not mapped, otherwise
/// `param index + 1`, with `LOG_FLAG` set for logarithmic knobs.
pub struct CcMap([AtomicU32; 128]);

const LOG_FLAG: u32 = 1 << 24;

impl Default for CcMap {
    fn default() -> Self {
        Self(std::array::from_fn(|_| AtomicU32::new(0)))
    }
}

/// A learned controller: CC number, parameter index, logarithmic response.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CcMapping {
    pub cc: u8,
    pub param: usize,
    pub log: bool,
}

/// Controllers that can't be learned: MIDI channel-mode messages.
pub fn learnable(cc: u8) -> bool {
    cc < 120
}

fn st(a: &AtomicU32, v: f32) {
    a.store(v.to_bits(), Relaxed)
}
fn ld(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Relaxed))
}

impl Shared {
    pub fn publish(&self, src: &[f32; NS], dest: &[f32; ND]) {
        for (a, v) in self.src.iter().zip(src) {
            st(a, *v);
        }
        for (a, v) in self.dest.iter().zip(dest) {
            st(a, *v);
        }
    }

    /// Called as the audio thread starts a block.
    pub fn block_started(&self) {
        self.block_start.store(clock_ns(), Relaxed);
    }

    /// Called when the block is done: `frames` at `sample_rate` took this long.
    pub fn block_finished(&self, frames: usize, sample_rate: f32) {
        let start = self.block_start.load(Relaxed);
        if start == 0 || frames == 0 {
            return;
        }
        let took = clock_ns().saturating_sub(start) as f32 * 1e-9;
        let load = took / (frames as f32 / sample_rate.max(1.0));
        let dur = frames as f32 / sample_rate.max(1.0);
        // ~0.3 s average; the peak falls by half a second at a time
        let k = 1.0 - (-dur / 0.3).exp();
        let avg = ld(&self.cpu);
        st(&self.cpu, avg + (load - avg) * k);
        let peak = ld(&self.cpu_peak);
        st(&self.cpu_peak, load.max(peak * (-dur / 0.5).exp()));
    }

    /// Average and peak processing load as fractions of real time (1.0 = the
    /// audio thread has no time to spare).
    pub fn cpu(&self) -> (f32, f32) {
        (ld(&self.cpu), ld(&self.cpu_peak))
    }

    pub fn start_chord_learn(&self, on: bool) {
        self.chord_learn.store(on, Relaxed);
    }

    pub fn chord_learning(&self) -> bool {
        self.chord_learn.load(Relaxed)
    }

    pub fn set_comp_gr(&self, db: f32) {
        st(&self.comp_gr, db);
    }

    pub fn comp_gr(&self) -> f32 {
        ld(&self.comp_gr)
    }

    pub fn set_mseg_pos(&self, p: [f32; 2]) {
        st(&self.mseg_pos[0], p[0]);
        st(&self.mseg_pos[1], p[1]);
    }

    pub fn mseg_pos(&self, i: usize) -> f32 {
        ld(&self.mseg_pos[i.min(1)])
    }

    pub fn publish_voices(
        &self,
        count: u32,
        notes: [u64; 2],
        live_pos: Option<[f32; 2]>,
        amp: f32,
    ) {
        self.voices.store(count, Relaxed);
        self.notes[0].store(notes[0], Relaxed);
        self.notes[1].store(notes[1], Relaxed);
        self.live.store(live_pos.is_some() as u32, Relaxed);
        if let Some(p) = live_pos {
            st(&self.live_pos[0], p[0]);
            st(&self.live_pos[1], p[1]);
        }
        st(&self.amp, amp);
    }

    pub fn add_peak(&self, l: f32, r: f32) {
        for (a, v) in self.peak.iter().zip([l, r]) {
            if v > ld(a) {
                st(a, v);
            }
        }
    }

    pub fn set_tempo(&self, bpm: f32) {
        st(&self.tempo, bpm)
    }
    pub fn tempo(&self) -> f32 {
        let t = ld(&self.tempo);
        if t > 0.0 {
            t
        } else {
            120.0
        }
    }
    pub fn set_arp_step(&self, s: i32) {
        self.arp_step.store(s, Relaxed)
    }
    pub fn arp_step(&self) -> i32 {
        self.arp_step.load(Relaxed)
    }

    /// Queue a new bank for the audio thread (UI side). Returns false if one is still pending.
    pub fn offer_bank(&self, bank: Arc<Bank>) -> bool {
        // drop whatever the audio thread handed back first
        if let Ok(mut out) = self.bank_out.lock() {
            out.take();
        }
        match self.bank_in.lock() {
            Ok(mut slot) => {
                *slot = Some(bank);
                true
            }
            Err(_) => false,
        }
    }

    /// Release banks the audio thread has finished with (UI side, call regularly).
    pub fn collect_garbage(&self) {
        if let Ok(mut out) = self.bank_out.try_lock() {
            out.take();
        }
    }

    // --- MIDI learn

    /// Start learning: the next controller that moves is linked to `param`.
    pub fn start_learn(&self, param: usize, log: bool) {
        self.learn_log.store(log, Relaxed);
        self.learn_target.store(param as i32 + 1, Relaxed);
    }

    pub fn cancel_learn(&self) {
        self.learn_target.store(0, Relaxed);
    }

    /// The parameter waiting for a controller, if any.
    pub fn learning(&self) -> Option<usize> {
        let t = self.learn_target.load(Relaxed);
        (t > 0).then(|| t as usize - 1)
    }

    /// Link `cc` to `param` (replacing any controller already linked to it).
    pub fn set_cc(&self, cc: u8, param: usize, log: bool) {
        if !learnable(cc) {
            return;
        }
        self.forget_param(param);
        self.cc_map.0[cc as usize].store((param as u32 + 1) | if log { LOG_FLAG } else { 0 }, Relaxed);
    }

    pub fn clear_cc(&self, cc: u8) {
        if let Some(a) = self.cc_map.0.get(cc as usize) {
            a.store(0, Relaxed);
        }
    }

    /// Remove whatever controller is linked to `param`.
    pub fn forget_param(&self, param: usize) {
        for a in &self.cc_map.0 {
            let v = a.load(Relaxed);
            if v != 0 && ((v & !LOG_FLAG) - 1) as usize == param {
                a.store(0, Relaxed);
            }
        }
    }

    pub fn cc_mapping(&self, cc: u8) -> Option<CcMapping> {
        let v = self.cc_map.0.get(cc as usize)?.load(Relaxed);
        (v != 0).then(|| CcMapping { cc, param: ((v & !LOG_FLAG) - 1) as usize, log: v & LOG_FLAG != 0 })
    }

    /// The controller linked to `param`, if any.
    pub fn cc_for_param(&self, param: usize) -> Option<u8> {
        (0..128u8).find(|&cc| self.cc_mapping(cc).is_some_and(|m| m.param == param))
    }

    pub fn cc_mappings(&self) -> Vec<CcMapping> {
        (0..128u8).filter_map(|cc| self.cc_mapping(cc)).collect()
    }

    pub fn clear_all_cc(&self) {
        for a in &self.cc_map.0 {
            a.store(0, Relaxed);
        }
    }

    /// Audio thread: a controller moved. Completes a pending learn, then
    /// returns the mapping to apply (if the controller is learned).
    pub fn take_cc(&self, cc: u8) -> Option<CcMapping> {
        if !learnable(cc) {
            return None;
        }
        let t = self.learn_target.load(Relaxed);
        if t > 0 && self.learn_target.compare_exchange(t, 0, Relaxed, Relaxed).is_ok() {
            self.set_cc(cc, t as usize - 1, self.learn_log.load(Relaxed));
        }
        self.cc_mapping(cc)
    }

    // --- UI side
    pub fn voices(&self) -> u32 {
        self.voices.load(Relaxed)
    }
    /// MIDI notes currently held by any voice.
    pub fn held_notes(&self) -> Vec<u8> {
        let mut out = vec![];
        for (w, a) in self.notes.iter().enumerate() {
            let bits = a.load(Relaxed);
            for b in 0..64 {
                if bits & (1 << b) != 0 {
                    out.push((w * 64 + b) as u8);
                }
            }
        }
        out
    }
    pub fn source(&self, s: usize) -> f32 {
        ld(&self.src[s])
    }
    pub fn dest(&self, d: usize) -> f32 {
        ld(&self.dest[d])
    }
    /// Is a voice sounding (so live modulation values mean something)?
    pub fn is_live(&self) -> bool {
        self.live.load(Relaxed) != 0 && self.voices() > 0
    }
    pub fn live_pos(&self, e: usize) -> f32 {
        ld(&self.live_pos[e])
    }
    pub fn amp_level(&self) -> f32 {
        ld(&self.amp)
    }
    pub fn take_peaks(&self) -> (f32, f32) {
        (
            f32::from_bits(self.peak[0].swap(0, Relaxed)),
            f32::from_bits(self.peak[1].swap(0, Relaxed)),
        )
    }
}

/// Nanoseconds on a monotonic clock (never 0). Doesn't allocate.
fn clock_ns() -> u64 {
    static BASE: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let base = *BASE.get_or_init(std::time::Instant::now);
    base.elapsed().as_nanos() as u64 + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_load_is_time_taken_over_block_length() {
        let s = Shared::default();
        assert_eq!(s.cpu(), (0.0, 0.0));
        // a 1 ms block that took at least 3 ms: over 300 % at the peak
        s.block_started();
        std::thread::sleep(std::time::Duration::from_millis(3));
        s.block_finished(48, 48_000.0);
        let (avg, peak) = s.cpu();
        assert!(peak >= 3.0, "{peak}");
        assert!(avg > 0.0 && avg < peak);
        // quick blocks pull the average down and let the peak fall
        for _ in 0..2_000 {
            s.block_started();
            s.block_finished(480, 48_000.0);
        }
        let (avg2, peak2) = s.cpu();
        assert!(avg2 < 0.05 && peak2 < 0.5, "{avg2} {peak2}");
    }
}
