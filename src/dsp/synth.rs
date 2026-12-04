//! The Terranos voice engine: 16 voices × 2 wavetable engines (up to 7 unison
//! oscillators each) + noise → 2 filters → amp, with a 13 × 14 modulation matrix.
//!
//! Real-time rules: nothing here allocates, locks or does I/O in `process`.
//! Parameters are read once per block; modulation is evaluated every 32 frames.

use super::arp::{Arp, ArpCfg, ArpEvent};
use super::parts::*;
use super::shared::Shared;
use crate::params::*;
use crate::wavetables::Bank;
use soniclaw::core::{
    AudioBuffer, AudioProcessor, Error, MidiMessage, ProcessContext, ProcessSpec,
};
use std::sync::Arc;

pub const VOICES: usize = 16;
/// Peak FM index (radians) at full FM amount.
const FM_DEPTH: f32 = 8.0;
const UNISON: usize = 7;
const SUB: usize = 32;

/// Everything read from the parameters once per block.
#[derive(Clone, Copy, Default)]
struct Cfg {
    eng_on: [bool; 2],
    table: [usize; 2],
    pos: [f32; 2],
    coarse: [f32; 2],
    fine: [f32; 2],
    level: [f32; 2],
    pan: [f32; 2],
    unison: [usize; 2],
    detune: [f32; 2],
    spread: [f32; 2],
    warp_mode: [usize; 2],
    warp: [f32; 2],
    kind: [usize; 2],
    ratio: [f32; 2],
    noise: f32,
    f_kind: [usize; 2],
    f_cut: [f32; 2],
    f_res: [f32; 2],
    f_drive: [f32; 2],
    f_key: [f32; 2],
    routing: usize,
    amp: [f32; 4],
    velocity: f32,
    env: [[f32; 4]; 2],
    lfo_shape: [usize; 2],
    lfo_rate: [f32; 2],
    lfo_retrig: [bool; 2],
    macros: [f32; 4],
    matrix: [[f32; ND]; NS],
    mode: usize,
    glide: f32,
    bend_range: f32,
    arp: ArpCfg,
}

#[derive(Clone, Copy)]
struct Voice {
    active: bool,
    gate: bool,
    sustained: bool,
    note: u8,
    velocity: f32,
    age: u64,
    pitch: f32,
    target: f32,
    amp: Env,
    env: [Env; 2],
    lfo_phase: [f32; 2],
    lfo_held: [f32; 2],
    random: f32,
    phases: [[f32; UNISON]; 2],
    /// FM modulator phases.
    mphases: [[f32; UNISON]; 2],
    filters: [[Filter; 2]; 2],
    rng: Rng,
    mods: [f32; ND],
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            active: false,
            gate: false,
            sustained: false,
            note: 60,
            velocity: 0.0,
            age: 0,
            pitch: 60.0,
            target: 60.0,
            amp: Env::default(),
            env: [Env::default(); 2],
            lfo_phase: [0.0; 2],
            lfo_held: [0.0; 2],
            random: 0.0,
            phases: [[0.0; UNISON]; 2],
            mphases: [[0.0; UNISON]; 2],
            filters: [[Filter::default(); 2]; 2],
            rng: Rng(0x1234_5678),
            mods: [0.0; ND],
        }
    }
}

/// Per-oscillator control computed per sub-block.
#[derive(Clone, Copy, Default)]
struct Osc {
    inc: f32,
    minc: f32,
    sync: f32,
    level: usize,
    gl: f32,
    gr: f32,
}

pub struct TerranosSynth {
    params: Arc<Params>,
    bank: Arc<Bank>,
    shared: Arc<Shared>,
    voices: [Voice; VOICES],
    cfg: Cfg,
    sr: f32,
    clock: u64,
    bend: f32,
    wheel: f32,
    after: f32,
    sustain: bool,
    held: [u8; 16],
    held_n: usize,
    free_lfo: [f32; 2],
    last_voice: usize,
    seed: u32,
    arp: Arp,
    arp_was_on: bool,
    latch_was_on: bool,
    /// Tempo for this block, and whether the host's transport is rolling.
    bpm: f32,
    host_running: bool,
}

impl TerranosSynth {
    pub fn new(params: Arc<Params>, bank: Arc<Bank>, shared: Arc<Shared>) -> Self {
        Self {
            params,
            bank,
            shared,
            voices: [Voice::default(); VOICES],
            cfg: Cfg::default(),
            sr: 48_000.0,
            clock: 0,
            bend: 0.0,
            wheel: 0.0,
            after: 0.0,
            sustain: false,
            held: [0; 16],
            held_n: 0,
            free_lfo: [0.0; 2],
            last_voice: 0,
            seed: 0x9E37_79B9,
            arp: Arp::default(),
            arp_was_on: false,
            latch_was_on: false,
            bpm: 120.0,
            host_running: false,
        }
    }

    /// Pick up a bank queued by the UI (wavetable import). `try_lock` only: never blocks.
    fn swap_bank(&mut self) {
        let Ok(mut out) = self.shared.bank_out.try_lock() else {
            return;
        };
        if out.is_some() {
            // the UI hasn't collected the last one yet; try next block
            return;
        }
        let Ok(mut inbox) = self.shared.bank_in.try_lock() else {
            return;
        };
        if let Some(b) = inbox.take() {
            // the old bank goes back to the UI thread to be freed there
            *out = Some(std::mem::replace(&mut self.bank, b));
        }
    }

    fn read_cfg(&mut self) {
        let p = &*self.params;
        let c = &mut self.cfg;
        let tables = self.bank.tables.len();
        for e in 0..2 {
            let ep = &p.eng[e];
            c.eng_on[e] = ep.on.get() > 0.5;
            c.table[e] = idx(&ep.table).min(tables - 1);
            c.pos[e] = ep.pos.get();
            c.coarse[e] = ep.coarse.get().round();
            c.fine[e] = ep.fine.get();
            c.level[e] = ep.level.get();
            c.pan[e] = ep.pan.get();
            c.unison[e] = idx(&ep.unison).clamp(1, UNISON);
            c.detune[e] = ep.detune.get();
            c.spread[e] = ep.spread.get();
            c.warp_mode[e] = idx(&ep.warp_mode).min(3);
            c.warp[e] = ep.warp.get();
            c.kind[e] = idx(&ep.kind).min(2);
            c.ratio[e] = FM_RATIOS[idx(&ep.ratio).min(FM_RATIOS.len() - 1)];
            let fp = &p.filt[e];
            c.f_kind[e] = idx(&fp.kind).min(4);
            c.f_cut[e] = fp.cutoff.get();
            c.f_res[e] = fp.res.get();
            c.f_drive[e] = fp.drive.get();
            c.f_key[e] = fp.key.get();
            let ev = &p.env[e];
            c.env[e] = [ev.a.get(), ev.d.get(), ev.s.get(), ev.r.get()];
            let l = &p.lfo[e];
            c.lfo_shape[e] = idx(&l.shape).min(5);
            c.lfo_rate[e] = if l.sync.get() > 0.5 {
                1.0 / div_seconds(idx(&l.div), self.bpm)
            } else {
                l.rate.get()
            };
            c.lfo_retrig[e] = l.retrig.get() > 0.5;
        }
        c.noise = p.noise.get();
        c.routing = idx(&p.routing).min(2);
        c.amp = [p.amp.a.get(), p.amp.d.get(), p.amp.s.get(), p.amp.r.get()];
        c.velocity = p.velocity.get();
        for (i, m) in p.macros.iter().enumerate() {
            c.macros[i] = m.get();
        }
        for s in 0..NS {
            for d in 0..ND {
                c.matrix[s][d] = p.matrix[s * ND + d].get();
            }
        }
        c.mode = idx(&p.mode).min(2);
        c.glide = p.glide.get();
        c.bend_range = p.bend.get();
        c.arp = ArpCfg::read(&p.arp);
        // UI wheel and hardware CC1 share one value; the UI wins when it moves
        let w = p.wheel.get();
        if (w - self.wheel).abs() > 1e-4 {
            self.wheel = w;
        }
    }

    fn start_voice(&mut self, v: usize, note: u8, velocity: f32, legato: bool) {
        self.clock += 1;
        self.seed = self
            .seed
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        let retrig = self.cfg.lfo_retrig;
        let free = self.free_lfo;
        let voice = &mut self.voices[v];
        let was_active = voice.active;
        voice.active = true;
        voice.gate = true;
        voice.sustained = false;
        voice.note = note;
        voice.target = note as f32;
        if !was_active || self.cfg.glide <= 0.0 {
            voice.pitch = note as f32;
        }
        voice.age = self.clock;
        if !legato {
            voice.velocity = velocity;
            voice.random = (self.seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0;
            voice.rng = Rng(self.seed | 1);
            voice.amp.gate_on(false);
            for e in &mut voice.env {
                e.gate_on(false);
            }
            for i in 0..2 {
                voice.lfo_phase[i] = if retrig[i] { 0.0 } else { free[i] };
            }
            if !was_active {
                // spread unison start phases so stacks don't start in a phase-locked spike
                for e in 0..2 {
                    for u in 0..UNISON {
                        voice.phases[e][u] = ((self.seed >> (u * 3)) & 0xFF) as f32 / 256.0;
                    }
                }
                voice.filters = [[Filter::default(); 2]; 2];
            }
        }
        self.last_voice = v;
    }

    fn note_on(&mut self, note: u8, vel: u8) {
        let velocity = vel as f32 / 127.0;
        if self.cfg.mode == 0 {
            // poly: free voice, else steal the oldest (released voices first)
            let v = (0..VOICES)
                .find(|&i| !self.voices[i].active)
                .or_else(|| {
                    (0..VOICES)
                        .filter(|&i| !self.voices[i].gate)
                        .min_by_key(|&i| self.voices[i].age)
                })
                .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
            self.start_voice(v, note, velocity, false);
        } else {
            if self.held_n < self.held.len() {
                self.held[self.held_n] = note;
                self.held_n += 1;
            }
            let legato = self.cfg.mode == 2 && self.voices[0].active && self.voices[0].gate;
            self.start_voice(0, note, velocity, legato);
        }
    }

    fn note_off(&mut self, note: u8) {
        if self.cfg.mode != 0 {
            if let Some(i) = self.held[..self.held_n].iter().position(|n| *n == note) {
                self.held.copy_within(i + 1..self.held_n, i);
                self.held_n -= 1;
            }
            if self.held_n > 0 {
                let back = self.held[self.held_n - 1];
                let vel = (self.voices[0].velocity * 127.0) as u8;
                if self.voices[0].note == note {
                    // return to the previous held note; mono retriggers, legato glides
                    self.start_voice(0, back, vel as f32 / 127.0, self.cfg.mode == 2);
                }
                return;
            }
        }
        for v in &mut self.voices {
            if v.active && v.gate && v.note == note {
                if self.sustain {
                    v.sustained = true;
                } else {
                    v.gate = false;
                    v.amp.gate_off();
                    for e in &mut v.env {
                        e.gate_off();
                    }
                }
            }
        }
    }

    fn release_all(&mut self) {
        self.held_n = 0;
        for v in &mut self.voices {
            v.gate = false;
            v.sustained = false;
            v.amp.gate_off();
            for e in &mut v.env {
                e.gate_off();
            }
        }
    }

    fn key_on(&mut self, note: u8, vel: u8) {
        if self.cfg.arp.on {
            let cfg = self.cfg.arp;
            self.arp.key_on(note, vel, &cfg, self.host_running);
        } else {
            self.note_on(note, vel);
        }
    }

    fn key_off(&mut self, note: u8) {
        if self.cfg.arp.on {
            let cfg = self.cfg.arp;
            self.arp.key_off(note, &cfg);
        } else {
            self.note_off(note);
        }
    }

    /// MIDI learn: complete a pending learn and apply a learned controller.
    /// Returns true if `cc` is linked to a parameter.
    fn learned_cc(&mut self, cc: u8, value: u8) -> bool {
        let Some(m) = self.shared.take_cc(cc) else { return false };
        let Some(p) = self.params.all.get(m.param) else { return false };
        let info = p.info();
        let x = value as f32 / 127.0;
        let v = if m.log && info.min > 0.0 {
            info.min * (info.max / info.min).powf(x)
        } else {
            info.min + (info.max - info.min) * x
        };
        let _ = p.set(v);
        true
    }

    fn arp_event(&mut self, e: ArpEvent) {
        match e {
            ArpEvent::On(n, v) => self.note_on(n, v),
            ArpEvent::Off(n) => self.note_off(n),
        }
    }

    /// Run every arp event due now.
    fn arp_fire(&mut self) {
        let cfg = self.cfg.arp;
        let mut buf = [ArpEvent::Off(0); 48];
        let mut n = 0;
        self.arp.fire(&cfg, &mut |e| {
            if n < buf.len() {
                buf[n] = e;
                n += 1;
            }
        });
        for e in &buf[..n] {
            self.arp_event(*e);
        }
    }

    fn arp_clear(&mut self) {
        let mut buf = [ArpEvent::Off(0); 16];
        let mut n = 0;
        self.arp.clear(&mut |e| {
            if n < buf.len() {
                buf[n] = e;
                n += 1;
            }
        });
        for e in &buf[..n] {
            self.arp_event(*e);
        }
    }

    fn handle(&mut self, m: MidiMessage) {
        match m {
            MidiMessage::NoteOn { note, velocity, .. } if velocity > 0 => {
                self.key_on(note, velocity)
            }
            MidiMessage::NoteOn { note, .. } | MidiMessage::NoteOff { note, .. } => {
                self.key_off(note)
            }
            MidiMessage::NoteOnId { note, velocity, .. } => {
                self.key_on(note, (velocity * 127.0).round().clamp(1.0, 127.0) as u8)
            }
            MidiMessage::PitchBend { value, .. } => self.bend = (value as f32 - 8192.0) / 8192.0,
            MidiMessage::ChannelPressure { value, .. } => self.after = value as f32 / 127.0,
            // a learned controller drives its parameter (and nothing else)
            MidiMessage::ControlChange { controller, value, .. } if self.learned_cc(controller, value) => {}
            MidiMessage::ControlChange {
                controller: 1,
                value,
                ..
            } => {
                self.wheel = value as f32 / 127.0;
                let _ = self.params.wheel.set(self.wheel);
            }
            MidiMessage::ControlChange {
                controller: 64,
                value,
                ..
            } => {
                self.sustain = value >= 64;
                if !self.sustain {
                    for v in &mut self.voices {
                        if v.sustained {
                            v.sustained = false;
                            v.gate = false;
                            v.amp.gate_off();
                            for e in &mut v.env {
                                e.gate_off();
                            }
                        }
                    }
                }
            }
            MidiMessage::ControlChange {
                controller: 123, ..
            }
            | MidiMessage::AllNotesOff => {
                self.arp_clear();
                self.release_all();
            }
            _ => {}
        }
    }

    /// Render `out` (interleaved, `ch` channels, ≤ SUB frames) — adds into it.
    fn render(&mut self, out: &mut [f32], ch: usize) {
        let n = out.len() / ch;
        if n == 0 {
            return;
        }
        let sr = self.sr;
        let c = self.cfg;
        let bank = &*self.bank;
        let amp_c = EnvCoefs::new(c.amp[0], c.amp[1], c.amp[2], c.amp[3], sr);
        let env_c = [
            EnvCoefs::new(c.env[0][0], c.env[0][1], c.env[0][2], c.env[0][3], sr),
            EnvCoefs::new(c.env[1][0], c.env[1][1], c.env[1][2], c.env[1][3], sr),
        ];
        let dt = n as f32 / sr;
        for i in 0..2 {
            self.free_lfo[i] = (self.free_lfo[i] + c.lfo_rate[i] * dt).fract();
        }
        let bend = self.bend * c.bend_range;
        let globals = [self.wheel, self.after];
        for vi in 0..VOICES {
            let v = &mut self.voices[vi];
            if !v.active {
                continue;
            }
            // --- control rate: sources -> matrix -> destinations
            let mut src = [0.0f32; NS];
            src[SRC_ENV2] = v.env[0].level;
            src[SRC_ENV3] = v.env[1].level;
            for i in 0..2 {
                let ph = v.lfo_phase[i] + c.lfo_rate[i] * dt;
                if ph >= 1.0 {
                    v.lfo_held[i] = v.rng.next_f32();
                }
                v.lfo_phase[i] = ph.fract();
                src[SRC_LFO1 + i] = lfo_value(c.lfo_shape[i], v.lfo_phase[i], v.lfo_held[i]);
            }
            src[SRC_VEL] = v.velocity;
            src[SRC_KEY] = (v.note as f32 - 60.0) / 48.0;
            src[SRC_WHEEL] = globals[0];
            src[SRC_AFTER] = globals[1];
            src[SRC_RAND] = v.random;
            src[SRC_MACRO..SRC_MACRO + 4].copy_from_slice(&c.macros);
            let mut m = [0.0f32; ND];
            for (s, row) in c.matrix.iter().enumerate() {
                let x = src[s];
                if x != 0.0 {
                    for d in 0..ND {
                        m[d] += x * row[d];
                    }
                }
            }
            for d in 0..ND {
                m[d] *= DEST_SCALE[d];
            }
            v.mods = m;
            if vi == self.last_voice {
                self.shared.publish(&src, &m);
            }
            // glide
            if c.glide > 0.0 {
                let k = 1.0 - (-dt / (c.glide * 0.4)).exp();
                v.pitch += (v.target - v.pitch) * k;
            } else {
                v.pitch = v.target;
            }
            // oscillators
            let mut osc = [[Osc::default(); UNISON]; 2];
            let mut pos = [0.0f32; 2];
            let mut lvl = [0.0f32; 2];
            let mut warp = [0.0f32; 2];
            let detune = (c.detune[0] + m[D_DETUNE]).clamp(0.0, 1.0);
            for e in 0..2 {
                if !c.eng_on[e] {
                    continue;
                }
                pos[e] = (c.pos[e] + m[D_POS[e]]).clamp(0.0, 1.0);
                lvl[e] = (c.level[e] + m[D_LEVEL[e]]).clamp(0.0, 1.0);
                warp[e] = (c.warp[e] + m[D_WARP[e]]).clamp(0.0, 1.0);
                let det = if e == 0 {
                    detune
                } else {
                    (c.detune[1] + m[D_DETUNE]).clamp(0.0, 1.0)
                };
                let base = v.pitch + c.coarse[e] + c.fine[e] * 0.01 + m[D_PITCH[e]] + bend;
                let nu = c.unison[e];
                let sync = if c.kind[e] == ENG_WAVE && c.warp_mode[e] == 2 {
                    1.0 + warp[e] * 7.0
                } else {
                    1.0
                };
                // FM: the modulator's sidebands widen the spectrum; pick a mip level that covers them
                let fm_bw = if c.kind[e] == ENG_FM {
                    1.0 + c.ratio[e] * (1.0 + warp[e] * FM_DEPTH)
                } else {
                    1.0
                };
                for u in 0..nu {
                    let spread = if nu > 1 {
                        u as f32 / (nu - 1) as f32 * 2.0 - 1.0
                    } else {
                        0.0
                    };
                    let hz = 440.0 * ((base + spread * det * 0.6 - 69.0) / 12.0).exp2();
                    let pan = (c.pan[e] + spread * c.spread[e]).clamp(-1.0, 1.0);
                    let a = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
                    let g = lvl[e] / (nu as f32).sqrt();
                    let inc = hz / sr;
                    osc[e][u] = Osc {
                        inc,
                        minc: inc * c.ratio[e],
                        sync,
                        level: bank.level_for(hz * sync * fm_bw, sr),
                        gl: a.cos() * g,
                        gr: a.sin() * g,
                    };
                }
            }
            // filters
            let key = v.pitch - 60.0;
            let fc = |f: usize, d: usize| {
                let oct = m[D_CUT[d]] + c.f_key[f] * key / 12.0;
                (c.f_cut[f] * oct.exp2()).clamp(20.0, 20_000.0)
            };
            let f1 = FilterCoef::new(
                c.f_kind[0],
                fc(0, 0),
                (c.f_res[0] + m[D_RES]).clamp(0.0, 1.0),
                c.f_drive[0],
                sr,
            );
            let f2 = FilterCoef::new(c.f_kind[1], fc(1, 1), c.f_res[1], c.f_drive[1], sr);
            let vel_gain = 1.0 - c.velocity + c.velocity * v.velocity;
            let amp_mod = (1.0 + m[D_AMP]).clamp(0.0, 2.0);
            let pan = m[D_PAN].clamp(-1.0, 1.0);
            let (pl, pr) = {
                let a = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
                (
                    a.cos() * std::f32::consts::SQRT_2,
                    a.sin() * std::f32::consts::SQRT_2,
                )
            };
            // --- audio rate
            for frame in out.chunks_exact_mut(ch) {
                let (mut l, mut r) = (0.0f32, 0.0f32);
                for e in 0..2 {
                    if !c.eng_on[e] || lvl[e] <= 0.0 {
                        continue;
                    }
                    let mode = c.warp_mode[e];
                    let w = warp[e];
                    let kind = c.kind[e];
                    for u in 0..c.unison[e] {
                        let o = &osc[e][u];
                        let mut ph = v.phases[e][u] + o.inc;
                        if ph >= 1.0 {
                            ph -= 1.0;
                        }
                        v.phases[e][u] = ph;
                        let s = match kind {
                            ENG_ANALOG => analog(ph, o.inc, pos[e], 0.5 - w * 0.45),
                            ENG_FM => {
                                let mut mp = v.mphases[e][u] + o.minc;
                                if mp >= 1.0 {
                                    mp -= mp.floor();
                                }
                                v.mphases[e][u] = mp;
                                let pm =
                                    fast_sin(mp) * w * FM_DEPTH * (1.0 / std::f32::consts::TAU);
                                let x = ph + pm;
                                bank.read(c.table[e], x - x.floor(), pos[e], o.level)
                            }
                            _ => {
                                let x = match mode {
                                    1 => ph.powf(1.0 + w * 3.0),
                                    2 => (ph * o.sync).fract(),
                                    3 => {
                                        let mir = if ph < 0.5 { ph * 2.0 } else { 2.0 - ph * 2.0 };
                                        ph + (mir * 0.5 - ph) * w
                                    }
                                    _ => ph,
                                };
                                bank.read(c.table[e], x, pos[e], o.level)
                            }
                        };
                        l += s * o.gl;
                        r += s * o.gr;
                    }
                }
                if c.noise > 0.0 {
                    let nz = v.rng.next_f32() * c.noise * 0.5;
                    l += nz;
                    r += nz;
                }
                let mut ys = [l, r];
                for (k, y) in ys.iter_mut().enumerate() {
                    let x = *y;
                    *y = match c.routing {
                        0 => {
                            let a = v.filters[0][k].process(&f1, x);
                            v.filters[1][k].process(&f2, a)
                        }
                        1 => {
                            0.5 * (v.filters[0][k].process(&f1, x)
                                + v.filters[1][k].process(&f2, x))
                        }
                        _ => v.filters[0][k].process(&f1, x),
                    };
                }
                let a = v.amp.next(&amp_c) * vel_gain * amp_mod * 0.55;
                v.env[0].next(&env_c[0]);
                v.env[1].next(&env_c[1]);
                if ch == 1 {
                    frame[0] += (ys[0] + ys[1]) * 0.5 * a;
                } else {
                    frame[0] += ys[0] * a * pl;
                    frame[1] += ys[1] * a * pr;
                }
            }
            if v.amp.is_idle() {
                v.active = false;
            }
        }
    }
}

impl AudioProcessor for TerranosSynth {
    fn prepare(&mut self, spec: ProcessSpec) -> Result<(), Error> {
        // any rate a host might use; filters clamp their cutoff below Nyquist and
        // the wavetables pick band-limited levels for the rate
        let spec = spec.validate()?;
        if spec.sample_rate < 1_000.0 {
            return Err(Error::InvalidSpec);
        }
        self.sr = spec.sample_rate as f32;
        self.reset();
        Ok(())
    }

    fn reset(&mut self) {
        for v in &mut self.voices {
            *v = Voice::default();
        }
        self.held_n = 0;
        self.sustain = false;
        self.arp = Arp::default();
    }

    fn process(&mut self, buffer: &mut AudioBuffer<'_>, context: &ProcessContext<'_>) {
        let ch = buffer.channels();
        let frames = buffer.frames();
        self.swap_bank();
        // --- clock: the host's tempo when hosted, else the BPM parameter
        let t = context.transport;
        let hosted = self
            .shared
            .host_clock
            .load(std::sync::atomic::Ordering::Relaxed);
        self.bpm = if hosted && t.tempo.is_finite() && t.tempo > 0.0 {
            t.tempo as f32
        } else {
            self.params.bpm.get()
        };
        self.bpm = self.bpm.clamp(20.0, 999.0);
        self.shared.set_tempo(self.bpm);
        self.host_running = hosted && t.playing;
        self.read_cfg();
        let beats_per_frame = self.bpm as f64 / 60.0 / self.sr as f64;
        // arp switched on/off or latch released
        if self.cfg.arp.on != self.arp_was_on {
            self.arp_clear();
            self.release_all();
            self.arp_was_on = self.cfg.arp.on;
        }
        if self.latch_was_on && !self.cfg.arp.latch {
            self.arp.unlatch();
        }
        self.latch_was_on = self.cfg.arp.latch;
        // follow the host's song position when it is rolling; re-align after jumps,
        // loops and rate changes either way
        let host_beat = self
            .host_running
            .then_some(t.sample_position as f64 * beats_per_frame);
        let acfg = self.cfg.arp;
        self.arp.retime(host_beat, &acfg);
        let data = buffer.samples_mut();
        data.fill(0.0);
        let events = context.events;
        let mut ei = 0;
        let mut pos = 0;
        while pos < frames {
            while ei < events.len() && events[ei].frame <= pos {
                self.handle(events[ei].message);
                ei += 1;
            }
            let next = events.get(ei).map_or(frames, |e| e.frame.max(pos + 1));
            let mut end = (pos + SUB).min(next).min(frames);
            if self.cfg.arp.on {
                let cfg = self.cfg.arp;
                if self.arp.beats_to_event(&cfg) * 1.0 < 0.5 * beats_per_frame {
                    self.arp_fire();
                }
                let d = self.arp.beats_to_event(&cfg);
                if d < f64::MAX {
                    let f = (d / beats_per_frame).ceil().max(1.0);
                    if f < (end - pos) as f64 {
                        end = pos + f as usize;
                    }
                }
            }
            self.render(&mut data[pos * ch..end * ch], ch);
            self.arp.beat += (end - pos) as f64 * beats_per_frame;
            pos = end;
        }
        self.shared.set_arp_step(if self.cfg.arp.on {
            self.arp.shown_step
        } else {
            -1
        });
        while ei < events.len() {
            self.handle(events[ei].message);
            ei += 1;
        }
        let mut notes = [0u64; 2];
        let mut count = 0;
        for v in &self.voices {
            if v.active {
                count += 1;
                if v.gate || v.sustained {
                    notes[(v.note >> 6) as usize & 1] |= 1 << (v.note & 63);
                }
            }
        }
        let lv = &self.voices[self.last_voice];
        let live_pos = [
            (self.cfg.pos[0] + lv.mods[D_POS[0]]).clamp(0.0, 1.0),
            (self.cfg.pos[1] + lv.mods[D_POS[1]]).clamp(0.0, 1.0),
        ];
        self.shared.publish_voices(
            count,
            notes,
            if lv.active { Some(live_pos) } else { None },
            lv.amp.level,
        );
    }
}
