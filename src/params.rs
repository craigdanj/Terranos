//! Every user-facing control is a Soniclaw [`Parameter`]: an atomic value the UI
//! writes and the audio thread reads once per block, with no locks.

use soniclaw::core::{Error, Parameter, ParameterInfo};
use soniclaw::dsp::{AutomatedEffect, EffectKind};
use std::sync::Arc;

pub type P = Arc<Parameter>;

/// Modulation sources, in matrix-row order.
pub const SOURCES: [&str; 13] = ["ENV 2", "ENV 3", "LFO 1", "LFO 2", "VELO", "KEY", "WHEEL", "AFTER", "RAND", "M1", "M2", "M3", "M4"];
pub const SRC_ENV2: usize = 0;
pub const SRC_ENV3: usize = 1;
pub const SRC_LFO1: usize = 2;
pub const SRC_LFO2: usize = 3;
pub const SRC_VEL: usize = 4;
pub const SRC_KEY: usize = 5;
pub const SRC_WHEEL: usize = 6;
pub const SRC_AFTER: usize = 7;
pub const SRC_RAND: usize = 8;
pub const SRC_MACRO: usize = 9;

/// Modulation destinations, in matrix-column order.
pub const DESTS: [&str; 14] = ["E1 POS", "E1 PITCH", "E1 LEVEL", "E1 WARP", "E2 POS", "E2 PITCH", "E2 LEVEL", "E2 WARP", "DETUNE", "F1 CUT", "F1 RES", "F2 CUT", "AMP", "PAN"];
pub const D_POS: [usize; 2] = [0, 4];
pub const D_PITCH: [usize; 2] = [1, 5];
pub const D_LEVEL: [usize; 2] = [2, 6];
pub const D_WARP: [usize; 2] = [3, 7];
pub const D_DETUNE: usize = 8;
pub const D_CUT: [usize; 2] = [9, 11];
pub const D_RES: usize = 10;
pub const D_AMP: usize = 12;
pub const D_PAN: usize = 13;
pub const NS: usize = SOURCES.len();
pub const ND: usize = DESTS.len();

/// How far a full-scale (amount = 1) route moves each destination.
pub const DEST_SCALE: [f32; ND] = [
    1.0,  // position, normalised
    24.0, // pitch, semitones
    1.0,  // level
    1.0,  // warp amount
    1.0, 24.0, 1.0, 1.0, // engine 2
    1.0, // detune, normalised
    6.0, // cutoff, octaves
    1.0, // resonance
    6.0, // filter 2 cutoff, octaves
    1.0, // amp
    1.0, // pan
];

pub const WARP_MODES: [&str; 4] = ["OFF", "BEND", "SYNC", "MIRR"];
pub const FILTER_TYPES: [&str; 5] = ["LP24", "LP12", "BP", "HP", "NOTCH"];
pub const ROUTINGS: [&str; 3] = ["SERIAL", "PARALLEL", "F1 ONLY"];
pub const LFO_SHAPES: [&str; 6] = ["SIN", "TRI", "SAW", "RMP", "SQR", "S&H"];
pub const VOICE_MODES: [&str; 3] = ["POLY", "MONO", "LEGATO"];

pub const FX_NAMES: [&str; 5] = ["DRIVE", "CHORUS", "PHASER", "DELAY", "REVERB"];
pub const FX_KINDS: [EffectKind; 5] = [EffectKind::Drive, EffectKind::Chorus, EffectKind::Phaser, EffectKind::Delay, EffectKind::FdnReverb];
pub const FX_DELAY: usize = 3;
pub const FX_PREFIX: [&str; 5] = ["fx.drive", "fx.chorus", "fx.phaser", "fx.delay", "fx.reverb"];

pub struct EngineParams {
    pub on: P,
    pub table: P,
    pub pos: P,
    pub coarse: P,
    pub fine: P,
    pub level: P,
    pub pan: P,
    pub unison: P,
    pub detune: P,
    pub spread: P,
    pub warp_mode: P,
    pub warp: P,
}

pub struct FilterParams {
    pub kind: P,
    pub cutoff: P,
    pub res: P,
    pub drive: P,
    pub key: P,
}

pub struct EnvParams {
    pub a: P,
    pub d: P,
    pub s: P,
    pub r: P,
}

pub struct LfoParams {
    pub shape: P,
    pub rate: P,
    pub retrig: P,
}

pub struct Params {
    pub eng: [EngineParams; 2],
    pub noise: P,
    pub filt: [FilterParams; 2],
    pub routing: P,
    pub amp: EnvParams,
    pub velocity: P,
    pub env: [EnvParams; 2],
    pub lfo: [LfoParams; 2],
    pub macros: [P; 4],
    /// `matrix[src * ND + dst]`, −1..=1.
    pub matrix: Vec<P>,
    pub mode: P,
    pub glide: P,
    pub bend: P,
    pub volume: P,
    pub wheel: P,
    pub fx_on: [P; 5],
    /// Parameters owned by Soniclaw's `AutomatedEffect`s, one list per FX slot.
    pub fx: [Vec<P>; 5],
    /// Every parameter, for presets.
    pub all: Vec<P>,
}

fn p(all: &mut Vec<P>, id: &str, name: &str, min: f32, max: f32, default: f32, unit: &str) -> Result<P, Error> {
    let p = Arc::new(Parameter::new(ParameterInfo { id, name, min, max, default, unit })?);
    all.push(p.clone());
    Ok(p)
}

impl Params {
    pub fn new(table_count: usize) -> Result<Self, Error> {
        let mut all = vec![];
        let a = &mut all;
        let engine = |a: &mut Vec<P>, i: usize, table: f32, on: f32| -> Result<EngineParams, Error> {
            let k = |s: &str| format!("eng{}.{s}", i + 1);
            Ok(EngineParams {
                on: p(a, &k("on"), "On", 0.0, 1.0, on, "")?,
                table: p(a, &k("table"), "Table", 0.0, (table_count - 1) as f32, table, "")?,
                pos: p(a, &k("pos"), "Position", 0.0, 1.0, 0.0, "")?,
                coarse: p(a, &k("coarse"), "Coarse", -24.0, 24.0, 0.0, "st")?,
                fine: p(a, &k("fine"), "Fine", -100.0, 100.0, 0.0, "ct")?,
                level: p(a, &k("level"), "Level", 0.0, 1.0, 0.8, "")?,
                pan: p(a, &k("pan"), "Pan", -1.0, 1.0, 0.0, "")?,
                unison: p(a, &k("unison"), "Unison", 1.0, 7.0, 1.0, "")?,
                detune: p(a, &k("detune"), "Detune", 0.0, 1.0, 0.2, "")?,
                spread: p(a, &k("spread"), "Spread", 0.0, 1.0, 0.6, "")?,
                warp_mode: p(a, &k("warp_mode"), "Warp mode", 0.0, 3.0, 0.0, "")?,
                warp: p(a, &k("warp"), "Warp", 0.0, 1.0, 0.0, "")?,
            })
        };
        let eng = [engine(a, 0, 0.0, 1.0)?, engine(a, 1, 1.0, 0.0)?];
        let noise = p(a, "noise.level", "Noise", 0.0, 1.0, 0.0, "")?;
        let filter = |a: &mut Vec<P>, i: usize, kind: f32, cutoff: f32| -> Result<FilterParams, Error> {
            let k = |s: &str| format!("f{}.{s}", i + 1);
            Ok(FilterParams {
                kind: p(a, &k("type"), "Type", 0.0, 4.0, kind, "")?,
                cutoff: p(a, &k("cutoff"), "Cutoff", 20.0, 20_000.0, cutoff, "Hz")?,
                res: p(a, &k("res"), "Resonance", 0.0, 1.0, 0.2, "")?,
                drive: p(a, &k("drive"), "Drive", 0.0, 1.0, 0.0, "")?,
                key: p(a, &k("key"), "Key track", 0.0, 1.0, 0.0, "")?,
            })
        };
        let filt = [filter(a, 0, 0.0, 2400.0)?, filter(a, 1, 3.0, 40.0)?];
        let routing = p(a, "filter.routing", "Routing", 0.0, 2.0, 2.0, "")?;
        let env = |a: &mut Vec<P>, pre: &str, at: f32, d: f32, s: f32, r: f32| -> Result<EnvParams, Error> {
            Ok(EnvParams {
                a: p(a, &format!("{pre}.a"), "Attack", 0.001, 8.0, at, "s")?,
                d: p(a, &format!("{pre}.d"), "Decay", 0.001, 8.0, d, "s")?,
                s: p(a, &format!("{pre}.s"), "Sustain", 0.0, 1.0, s, "")?,
                r: p(a, &format!("{pre}.r"), "Release", 0.001, 8.0, r, "s")?,
            })
        };
        let amp = env(a, "amp", 0.005, 0.4, 0.8, 0.35)?;
        let velocity = p(a, "amp.velocity", "Velocity", 0.0, 1.0, 0.5, "")?;
        let envs = [env(a, "env2", 0.01, 0.6, 0.2, 0.5)?, env(a, "env3", 0.8, 1.5, 0.5, 1.2)?];
        let lfo = |a: &mut Vec<P>, i: usize, shape: f32, rate: f32| -> Result<LfoParams, Error> {
            Ok(LfoParams {
                shape: p(a, &format!("lfo{}.shape", i + 1), "Shape", 0.0, 5.0, shape, "")?,
                rate: p(a, &format!("lfo{}.rate", i + 1), "Rate", 0.02, 20.0, rate, "Hz")?,
                retrig: p(a, &format!("lfo{}.retrig", i + 1), "Retrigger", 0.0, 1.0, 1.0, "")?,
            })
        };
        let lfos = [lfo(a, 0, 0.0, 0.8)?, lfo(a, 1, 1.0, 5.0)?];
        let macros = [
            p(a, "macro1", "Macro 1", 0.0, 1.0, 0.0, "")?,
            p(a, "macro2", "Macro 2", 0.0, 1.0, 0.0, "")?,
            p(a, "macro3", "Macro 3", 0.0, 1.0, 0.0, "")?,
            p(a, "macro4", "Macro 4", 0.0, 1.0, 0.0, "")?,
        ];
        let mut matrix = Vec::with_capacity(NS * ND);
        for s in 0..NS {
            for d in 0..ND {
                matrix.push(p(a, &format!("mod.{s}.{d}"), "Amount", -1.0, 1.0, 0.0, "")?);
            }
        }
        let mode = p(a, "voice.mode", "Voice mode", 0.0, 2.0, 0.0, "")?;
        let glide = p(a, "voice.glide", "Glide", 0.0, 2.0, 0.0, "s")?;
        let bend = p(a, "voice.bend", "Bend range", 0.0, 24.0, 2.0, "st")?;
        let volume = p(a, "master.volume", "Volume", 0.0, 1.0, 0.8, "")?;
        let wheel = p(a, "perf.wheel", "Mod wheel", 0.0, 1.0, 0.0, "")?;
        let fx_on = [
            p(a, "fx.drive.on", "Drive", 0.0, 1.0, 0.0, "")?,
            p(a, "fx.chorus.on", "Chorus", 0.0, 1.0, 0.0, "")?,
            p(a, "fx.phaser.on", "Phaser", 0.0, 1.0, 0.0, "")?,
            p(a, "fx.delay.on", "Delay", 0.0, 1.0, 1.0, "")?,
            p(a, "fx.reverb.on", "Reverb", 0.0, 1.0, 1.0, "")?,
        ];
        let mut fx: [Vec<P>; 5] = Default::default();
        for (i, slot) in fx.iter_mut().enumerate() {
            if i == FX_DELAY {
                // Terranos's own ping-pong delay (see dsp::delay)
                *slot = vec![
                    p(a, "fx.delay.time_ms", "Time", 10.0, 2000.0, 375.0, "ms")?,
                    p(a, "fx.delay.feedback", "Feedback", 0.0, 0.95, 0.35, "")?,
                    p(a, "fx.delay.mix", "Mix", 0.0, 1.0, 0.22, "")?,
                    p(a, "fx.delay.tone", "Tone", 0.0, 1.0, 0.6, "")?,
                    p(a, "fx.delay.spread", "Ping-pong", 0.0, 1.0, 1.0, "")?,
                ];
                continue;
            }
            let e = AutomatedEffect::new(FX_KINDS[i], FX_PREFIX[i])?;
            *slot = e.parameters().to_vec();
            a.extend(slot.iter().cloned());
        }
        Ok(Self { eng, noise, filt, routing, amp, velocity, env: envs, lfo: lfos, macros, matrix, mode, glide, bend, volume, wheel, fx_on, fx, all })
    }

    pub fn amount(&self, src: usize, dst: usize) -> &P {
        &self.matrix[src * ND + dst]
    }

    /// Find a parameter by persistent ID.
    pub fn by_id(&self, id: &str) -> Option<&P> {
        self.all.iter().find(|p| p.info().id == id)
    }

    /// An FX parameter by its key inside the slot (e.g. `"mix"`).
    pub fn fx_param(&self, slot: usize, key: &str) -> Option<&P> {
        let id = format!("{}.{key}", FX_PREFIX[slot]);
        self.fx[slot].iter().find(|p| p.info().id == id)
    }

    /// Reset everything to defaults.
    pub fn reset(&self) {
        for p in &self.all {
            let _ = p.set(p.info().default);
        }
    }
}

/// Read an enum/stepped parameter as an index.
pub fn idx(p: &P) -> usize {
    p.get().round().max(0.0) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_fx_found() {
        let p = Params::new(12).unwrap();
        let mut ids: Vec<_> = p.all.iter().map(|p| p.info().id.to_string()).collect();
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n);
        for (slot, keys) in [(0, &["drive", "mix"][..]), (1, &["rate_hz", "mix"]), (2, &["rate_hz", "feedback", "mix"]), (3, &["time_ms", "feedback", "mix", "tone", "spread"]), (4, &["rt60", "mix"])] {
            for k in keys {
                assert!(p.fx_param(slot, k).is_some(), "missing fx {slot} {k}");
            }
        }
    }
}
