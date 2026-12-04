//! Lock-free audio → UI telemetry. The audio thread stores, the UI loads.

use crate::params::{ND, NS};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

#[derive(Default)]
pub struct Shared {
    voices: AtomicU32,
    notes: [AtomicU64; 2],
    /// Last-played voice's modulation sources and scaled destination offsets.
    src: [AtomicU32; NS],
    dest: [AtomicU32; ND],
    live_pos: [AtomicU32; 2],
    live: AtomicU32,
    amp: AtomicU32,
    peak: [AtomicU32; 2],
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

    pub fn publish_voices(&self, count: u32, notes: [u64; 2], live_pos: Option<[f32; 2]>, amp: f32) {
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
        (f32::from_bits(self.peak[0].swap(0, Relaxed)), f32::from_bits(self.peak[1].swap(0, Relaxed)))
    }
}
