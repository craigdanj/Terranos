//! Factory and user presets. A preset is a set of parameter-ID → value pairs
//! applied on top of the defaults, so presets stay valid when parameters are added.

use crate::params::*;
use crate::wavetables::Bank;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Preset {
    pub name: String,
    #[serde(default)]
    pub category: String,
    pub values: BTreeMap<String, f32>,
    /// Imported wavetables by name (`"eng1"` → table name), so a preset finds
    /// its table even if the imported tables were added in a different order.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tables: BTreeMap<String, String>,
}

/// Macro routes shared by every factory sound so the four macros always do something.
fn macro_routes(v: &mut Vec<(String, f32)>) {
    let r = |s: usize, d: usize| format!("mod.{s}.{d}");
    v.push((r(SRC_MACRO, D_CUT[0]), 0.5)); // M1 TONE
    v.push((r(SRC_MACRO + 1, D_POS[0]), 0.6)); // M2 MORPH
    v.push((r(SRC_MACRO + 1, D_POS[1]), 0.6));
    v.push((r(SRC_MACRO + 2, D_WARP[0]), 0.8)); // M3 WARP
    v.push((r(SRC_MACRO + 3, D_DETUNE), 0.8)); // M4 WIDTH
}

fn route(s: usize, d: usize, a: f32) -> (String, f32) {
    (format!("mod.{s}.{d}"), a)
}

fn kv(id: &str, v: f32) -> (String, f32) {
    (id.to_string(), v)
}

fn make(name: &str, category: &str, mut v: Vec<(String, f32)>) -> Preset {
    if name != "Init" {
        macro_routes(&mut v);
    }
    Preset {
        name: name.into(),
        category: category.into(),
        values: v.into_iter().collect(),
        tables: BTreeMap::new(),
    }
}

/// Table indices (see `wavetables::FACTORY`).
mod t {
    pub const BASIC: f32 = 0.0;
    pub const HARM: f32 = 1.0;
    pub const PULSE: f32 = 2.0;
    pub const VOWELS: f32 = 3.0;
    pub const FM: f32 = 4.0;
    pub const SYNC: f32 = 5.0;
    pub const FOLD: f32 = 6.0;
    pub const PD: f32 = 7.0;
    pub const DIGITAL: f32 = 8.0;
    pub const DRAWBARS: f32 = 9.0;
    pub const COMB: f32 = 10.0;
    pub const CHAOS: f32 = 11.0;
}

pub fn factory() -> Vec<Preset> {
    vec![
        make("Init", "Init", vec![]),
        make(
            "Prism Pad",
            "Pad",
            vec![
                kv("eng1.table", t::HARM),
                kv("eng1.pos", 0.3),
                kv("eng1.unison", 5.0),
                kv("eng1.detune", 0.35),
                kv("eng1.spread", 0.8),
                kv("eng2.on", 1.0),
                kv("eng2.table", t::VOWELS),
                kv("eng2.pos", 0.45),
                kv("eng2.level", 0.5),
                kv("eng2.unison", 3.0),
                kv("eng2.coarse", 12.0),
                kv("amp.a", 0.9),
                kv("amp.d", 1.0),
                kv("amp.s", 0.85),
                kv("amp.r", 2.2),
                kv("f1.type", 0.0),
                kv("f1.cutoff", 1900.0),
                kv("f1.res", 0.25),
                kv("env3.a", 2.5),
                kv("env3.d", 3.0),
                kv("env3.s", 0.6),
                route(SRC_ENV3, D_POS[0], 0.5),
                route(SRC_LFO1, D_POS[1], 0.35),
                route(SRC_LFO2, D_PAN, 0.3),
                route(SRC_ENV3, D_CUT[0], 0.25),
                kv("lfo1.rate", 0.18),
                kv("lfo1.retrig", 0.0),
                kv("lfo2.rate", 0.4),
                kv("lfo2.shape", 0.0),
                kv("fx.chorus.on", 1.0),
                kv("fx.reverb.on", 1.0),
                kv("fx.reverb.mix", 0.4),
                kv("fx.reverb.rt60", 5.0),
                kv("fx.delay.on", 0.0),
            ],
        ),
        make(
            "Hyper Lead",
            "Lead",
            vec![
                kv("eng1.table", t::BASIC),
                kv("eng1.pos", 0.67),
                kv("eng1.unison", 7.0),
                kv("eng1.detune", 0.42),
                kv("eng1.spread", 0.85),
                kv("eng2.on", 1.0),
                kv("eng2.table", t::BASIC),
                kv("eng2.pos", 0.67),
                kv("eng2.coarse", 12.0),
                kv("eng2.level", 0.35),
                kv("f1.type", 0.0),
                kv("f1.cutoff", 4200.0),
                kv("f1.res", 0.2),
                kv("f1.key", 0.4),
                kv("env2.a", 0.005),
                kv("env2.d", 0.35),
                kv("env2.s", 0.25),
                route(SRC_ENV2, D_CUT[0], 0.3),
                route(SRC_WHEEL, D_POS[0], -0.4),
                route(SRC_LFO1, D_PITCH[0], 0.012),
                route(SRC_LFO1, D_PITCH[1], 0.012),
                kv("lfo1.rate", 5.5),
                kv("lfo1.retrig", 0.0),
                kv("voice.mode", 2.0),
                kv("voice.glide", 0.08),
                kv("fx.delay.on", 1.0),
                kv("fx.delay.time_ms", 375.0),
                kv("fx.delay.mix", 0.25),
                kv("fx.reverb.mix", 0.18),
            ],
        ),
        make(
            "Vox Morph",
            "Pad",
            vec![
                kv("eng1.table", t::VOWELS),
                kv("eng1.unison", 3.0),
                kv("eng1.detune", 0.2),
                kv("f1.type", 1.0),
                kv("f1.cutoff", 5200.0),
                kv("f1.res", 0.15),
                route(SRC_LFO1, D_POS[0], 0.8),
                route(SRC_WHEEL, D_POS[0], 0.5),
                kv("eng1.pos", 0.1),
                kv("lfo1.shape", 1.0),
                kv("lfo1.rate", 0.35),
                kv("lfo1.retrig", 0.0),
                kv("amp.a", 0.3),
                kv("amp.r", 1.2),
                kv("fx.chorus.on", 1.0),
                kv("fx.reverb.mix", 0.35),
            ],
        ),
        make(
            "FM Glass Keys",
            "Keys",
            vec![
                kv("eng1.table", t::FM),
                kv("eng1.pos", 0.25),
                kv("eng2.on", 1.0),
                kv("eng2.table", t::HARM),
                kv("eng2.pos", 0.05),
                kv("eng2.level", 0.45),
                kv("env2.a", 0.001),
                kv("env2.d", 0.9),
                kv("env2.s", 0.0),
                kv("env2.r", 0.5),
                route(SRC_ENV2, D_POS[0], 0.5),
                route(SRC_VEL, D_POS[0], 0.2),
                kv("amp.a", 0.002),
                kv("amp.d", 1.6),
                kv("amp.s", 0.0),
                kv("amp.r", 1.4),
                kv("amp.velocity", 0.8),
                kv("f1.cutoff", 9000.0),
                kv("f1.type", 1.0),
                kv("fx.reverb.mix", 0.32),
                kv("fx.reverb.rt60", 3.0),
                kv("fx.delay.on", 0.0),
                kv("fx.chorus.on", 1.0),
            ],
        ),
        make(
            "Sync Growl",
            "Bass",
            vec![
                kv("eng1.table", t::SYNC),
                kv("eng1.pos", 0.25),
                kv("eng1.warp_mode", 2.0),
                kv("eng1.warp", 0.15),
                kv("eng1.coarse", -12.0),
                kv("eng2.on", 1.0),
                kv("eng2.table", t::BASIC),
                kv("eng2.pos", 0.0),
                kv("eng2.coarse", -24.0),
                kv("eng2.level", 0.6),
                kv("f1.type", 0.0),
                kv("f1.cutoff", 700.0),
                kv("f1.res", 0.45),
                kv("f1.drive", 0.45),
                kv("env2.a", 0.002),
                kv("env2.d", 0.4),
                kv("env2.s", 0.15),
                route(SRC_ENV2, D_CUT[0], 0.5),
                route(SRC_ENV2, D_WARP[0], 0.55),
                kv("voice.mode", 1.0),
                kv("voice.glide", 0.04),
                kv("amp.r", 0.15),
                kv("fx.drive.on", 1.0),
                kv("fx.drive.drive", 3.0),
                kv("fx.drive.mix", 0.35),
                kv("fx.delay.on", 0.0),
                kv("fx.reverb.on", 0.0),
            ],
        ),
        make(
            "Digital Pluck",
            "Pluck",
            vec![
                kv("eng1.table", t::DIGITAL),
                kv("eng1.pos", 0.35),
                kv("eng1.unison", 2.0),
                kv("eng1.detune", 0.15),
                kv("amp.a", 0.001),
                kv("amp.d", 0.45),
                kv("amp.s", 0.0),
                kv("amp.r", 0.35),
                kv("f1.type", 0.0),
                kv("f1.cutoff", 500.0),
                kv("f1.res", 0.5),
                kv("env2.a", 0.001),
                kv("env2.d", 0.25),
                kv("env2.s", 0.0),
                route(SRC_ENV2, D_CUT[0], 0.6),
                route(SRC_RAND, D_POS[0], 0.15),
                kv("fx.delay.on", 1.0),
                kv("fx.delay.time_ms", 280.0),
                kv("fx.delay.feedback", 0.45),
                kv("fx.delay.mix", 0.3),
            ],
        ),
        make(
            "Drawbar Drift",
            "Keys",
            vec![
                kv("eng1.table", t::DRAWBARS),
                kv("eng1.pos", 0.35),
                route(SRC_LFO1, D_PITCH[0], 0.006),
                kv("lfo1.rate", 6.2),
                kv("lfo1.retrig", 0.0),
                route(SRC_WHEEL, D_POS[0], 0.6),
                kv("amp.a", 0.01),
                kv("amp.r", 0.12),
                kv("f1.cutoff", 12000.0),
                kv("f1.type", 1.0),
                kv("fx.chorus.on", 1.0),
                kv("fx.chorus.depth_ms", 4.0),
                kv("fx.drive.on", 1.0),
                kv("fx.drive.drive", 1.5),
                kv("fx.drive.mix", 0.3),
            ],
        ),
        make(
            "Fold Bass",
            "Bass",
            vec![
                kv("eng1.table", t::FOLD),
                kv("eng1.pos", 0.1),
                kv("eng1.coarse", -12.0),
                kv("voice.mode", 1.0),
                kv("f1.type", 0.0),
                kv("f1.cutoff", 1200.0),
                kv("f1.res", 0.3),
                kv("env2.d", 0.3),
                kv("env2.s", 0.2),
                route(SRC_ENV2, D_POS[0], 0.45),
                route(SRC_VEL, D_POS[0], 0.2),
                kv("amp.r", 0.12),
                kv("fx.reverb.on", 0.0),
                kv("fx.delay.on", 0.0),
            ],
        ),
        make(
            "Chaos Atmos",
            "Atmos",
            vec![
                kv("eng1.table", t::CHAOS),
                kv("eng1.unison", 4.0),
                kv("eng1.detune", 0.3),
                kv("eng2.on", 1.0),
                kv("eng2.table", t::COMB),
                kv("eng2.level", 0.4),
                kv("eng2.coarse", 7.0),
                route(SRC_LFO1, D_POS[0], 0.7),
                kv("lfo1.shape", 5.0),
                kv("lfo1.rate", 1.5),
                kv("lfo1.retrig", 0.0),
                route(SRC_LFO2, D_POS[1], 0.5),
                kv("lfo2.rate", 0.07),
                kv("lfo2.retrig", 0.0),
                kv("noise.level", 0.08),
                kv("amp.a", 1.8),
                kv("amp.r", 4.0),
                kv("filter.routing", 0.0),
                kv("f1.type", 0.0),
                kv("f1.cutoff", 3000.0),
                kv("f2.type", 3.0),
                kv("f2.cutoff", 180.0),
                route(SRC_ENV3, D_CUT[0], 0.35),
                kv("env3.a", 4.0),
                kv("env3.d", 4.0),
                kv("fx.reverb.mix", 0.5),
                kv("fx.reverb.rt60", 9.0),
                kv("fx.phaser.on", 1.0),
                kv("fx.delay.mix", 0.2),
            ],
        ),
        make(
            "Comb Strings",
            "Pad",
            vec![
                kv("eng1.table", t::COMB),
                kv("eng1.pos", 0.2),
                kv("eng1.unison", 4.0),
                kv("eng1.detune", 0.25),
                kv("eng2.on", 1.0),
                kv("eng2.table", t::PD),
                kv("eng2.pos", 0.4),
                kv("eng2.level", 0.35),
                kv("amp.a", 0.45),
                kv("amp.r", 1.4),
                route(SRC_LFO2, D_POS[0], 0.2),
                kv("lfo2.rate", 0.3),
                kv("f1.cutoff", 4000.0),
                kv("f1.type", 1.0),
                kv("fx.chorus.on", 1.0),
                kv("fx.reverb.mix", 0.3),
            ],
        ),
        make(
            "Pulse Arp Bass",
            "Bass",
            vec![
                kv("eng1.table", t::PULSE),
                kv("eng1.pos", 0.2),
                kv("eng1.coarse", -12.0),
                route(SRC_LFO1, D_POS[0], 0.5),
                kv("lfo1.rate", 0.5),
                kv("lfo1.retrig", 0.0),
                kv("amp.a", 0.001),
                kv("amp.d", 0.3),
                kv("amp.s", 0.5),
                kv("amp.r", 0.1),
                kv("f1.cutoff", 1500.0),
                kv("f1.res", 0.35),
                route(SRC_ENV2, D_CUT[0], 0.35),
                kv("env2.d", 0.2),
                kv("env2.s", 0.0),
                kv("fx.delay.time_ms", 187.5),
                kv("fx.delay.mix", 0.2),
            ],
        ),
        make(
            "Analog Brass",
            "Lead",
            vec![
                kv("eng1.type", ENG_ANALOG as f32),
                kv("eng1.pos", 0.5),
                kv("eng1.unison", 3.0),
                kv("eng1.detune", 0.25),
                kv("eng1.spread", 0.7),
                kv("eng2.on", 1.0),
                kv("eng2.type", ENG_ANALOG as f32),
                kv("eng2.pos", 0.85),
                kv("eng2.warp", 0.3),
                kv("eng2.coarse", -12.0),
                kv("eng2.level", 0.4),
                kv("f1.type", 0.0),
                kv("f1.cutoff", 700.0),
                kv("f1.res", 0.15),
                kv("f1.key", 0.5),
                kv("env2.a", 0.06),
                kv("env2.d", 0.5),
                kv("env2.s", 0.45),
                route(SRC_ENV2, D_CUT[0], 0.42),
                route(SRC_VEL, D_CUT[0], 0.15),
                kv("amp.a", 0.03),
                kv("amp.d", 0.6),
                kv("amp.s", 0.85),
                kv("amp.r", 0.3),
                route(SRC_LFO1, D_PITCH[0], 0.008),
                kv("lfo1.rate", 5.0),
                kv("lfo1.retrig", 0.0),
                route(SRC_WHEEL, D_LEVEL[0], 0.0),
                kv("fx.chorus.on", 1.0),
                kv("fx.chorus.mix", 0.2),
                kv("fx.delay.on", 0.0),
                kv("fx.reverb.mix", 0.22),
            ],
        ),
        make(
            "FM Tine Piano",
            "Keys",
            vec![
                kv("eng1.type", ENG_FM as f32),
                kv("eng1.table", t::BASIC),
                kv("eng1.pos", 0.0),
                kv("eng1.fm_ratio", 2.0),
                kv("eng1.warp", 0.12),
                kv("eng2.on", 1.0),
                kv("eng2.type", ENG_FM as f32),
                kv("eng2.table", t::BASIC),
                kv("eng2.pos", 0.0),
                kv("eng2.fm_ratio", 15.0),
                kv("eng2.warp", 0.05),
                kv("eng2.level", 0.25),
                kv("env2.a", 0.001),
                kv("env2.d", 0.9),
                kv("env2.s", 0.05),
                kv("env2.r", 0.4),
                route(SRC_ENV2, D_WARP[0], 0.35),
                route(SRC_ENV2, D_WARP[1], 0.3),
                route(SRC_VEL, D_WARP[0], 0.25),
                route(SRC_ENV2, D_LEVEL[1], 0.6),
                kv("amp.a", 0.001),
                kv("amp.d", 2.5),
                kv("amp.s", 0.25),
                kv("amp.r", 0.5),
                kv("amp.velocity", 0.75),
                kv("f1.cutoff", 9000.0),
                kv("f1.res", 0.0),
                route(SRC_LFO2, D_PAN, 0.25),
                kv("lfo2.shape", 0.0),
                kv("lfo2.rate", 4.5),
                kv("lfo2.retrig", 0.0),
                kv("fx.chorus.on", 1.0),
                kv("fx.chorus.mix", 0.25),
                kv("fx.delay.on", 0.0),
                kv("fx.reverb.mix", 0.2),
            ],
        ),
        make(
            "Synced Wobble",
            "Bass",
            vec![
                kv("eng1.type", ENG_ANALOG as f32),
                kv("eng1.pos", 0.5),
                kv("eng1.coarse", -12.0),
                kv("eng1.unison", 2.0),
                kv("eng1.detune", 0.15),
                kv("eng2.on", 1.0),
                kv("eng2.type", ENG_ANALOG as f32),
                kv("eng2.pos", 1.0),
                kv("eng2.coarse", -24.0),
                kv("eng2.level", 0.5),
                kv("f1.type", 0.0),
                kv("f1.cutoff", 260.0),
                kv("f1.res", 0.55),
                kv("f1.drive", 0.4),
                kv("lfo1.sync", 1.0),
                kv("lfo1.div", 9.0),
                kv("lfo1.shape", 0.0),
                kv("lfo1.retrig", 1.0),
                route(SRC_LFO1, D_CUT[0], 0.45),
                kv("voice.mode", 2.0),
                kv("voice.glide", 0.05),
                kv("amp.a", 0.002),
                kv("amp.s", 1.0),
                kv("amp.r", 0.08),
                kv("fx.drive.on", 1.0),
                kv("fx.drive.drive", 3.0),
                kv("fx.delay.on", 0.0),
                kv("fx.reverb.on", 0.0),
            ],
        ),
        make(
            "Arp Sequence",
            "Sequence",
            vec![
                kv("arp.on", 1.0),
                kv("arp.mode", 2.0),
                kv("arp.rate", 12.0),
                kv("arp.octaves", 2.0),
                kv("arp.gate", 0.45),
                kv("arp.swing", 0.2),
                kv("arp.step3.on", 0.0),
                kv("arp.step7.on", 0.0),
                kv("arp.step11.on", 0.0),
                kv("arp.step14.on", 0.0),
                kv("arp.step2.vel", 0.55),
                kv("arp.step4.vel", 0.6),
                kv("arp.step6.vel", 0.5),
                kv("arp.step8.vel", 0.7),
                kv("arp.step10.vel", 0.55),
                kv("arp.step12.vel", 0.6),
                kv("arp.step16.vel", 0.5),
                kv("arp.step13.trans", 12.0),
                kv("arp.step15.trans", 7.0),
                kv("eng1.type", ENG_ANALOG as f32),
                kv("eng1.pos", 0.7),
                kv("eng1.warp", 0.4),
                kv("eng1.unison", 2.0),
                kv("eng1.detune", 0.12),
                kv("eng2.on", 1.0),
                kv("eng2.table", t::DIGITAL),
                kv("eng2.pos", 0.3),
                kv("eng2.coarse", 12.0),
                kv("eng2.level", 0.3),
                kv("amp.a", 0.001),
                kv("amp.d", 0.28),
                kv("amp.s", 0.0),
                kv("amp.r", 0.18),
                kv("amp.velocity", 0.8),
                kv("f1.cutoff", 900.0),
                kv("f1.res", 0.45),
                kv("env2.a", 0.001),
                kv("env2.d", 0.22),
                kv("env2.s", 0.0),
                route(SRC_ENV2, D_CUT[0], 0.45),
                route(SRC_VEL, D_CUT[0], 0.2),
                kv("fx.delay.on", 1.0),
                kv("fx.delay.sync", 1.0),
                kv("fx.delay.div", 10.0),
                kv("fx.delay.mix", 0.25),
                kv("fx.delay.feedback", 0.4),
                kv("fx.reverb.mix", 0.2),
            ],
        ),
        make(
            "Granular Choir",
            "Pad",
            vec![
                kv("eng1.type", ENG_SAMPLE as f32),
                kv("eng1.sample", 0.0),
                kv("eng1.smp_mode", 1.0),
                kv("eng1.root", 48.0),
                kv("eng1.pos", 0.25),
                kv("eng1.warp", 0.62),
                kv("eng1.density", 40.0),
                kv("eng1.spray", 0.15),
                kv("eng1.scan", 0.15),
                kv("eng1.jitter", 0.15),
                kv("eng1.spread", 0.8),
                kv("eng2.on", 1.0),
                kv("eng2.table", t::VOWELS),
                kv("eng2.level", 0.25),
                kv("eng2.unison", 3.0),
                kv("amp.a", 0.6),
                kv("amp.s", 1.0),
                kv("amp.r", 1.6),
                kv("f1.cutoff", 5200.0),
                kv("f1.res", 0.15),
                kv("lfo1.rate", 0.15),
                route(SRC_LFO1, D_POS[0], 0.2),
                route(SRC_MSEG + 1, D_CUT[0], 0.15),
                kv("mseg2.time", 6.0),
                kv("fx.chorus.on", 1.0),
                kv("fx.reverb.mix", 0.4),
            ],
        ),
        make(
            "Bell Sampler",
            "Keys",
            vec![
                kv("eng1.type", ENG_SAMPLE as f32),
                kv("eng1.sample", 1.0),
                kv("eng1.smp_mode", 0.0),
                kv("eng1.root", 60.0),
                kv("eng2.on", 1.0),
                kv("eng2.type", ENG_SAMPLE as f32),
                kv("eng2.sample", 2.0),
                kv("eng2.smp_mode", 0.0),
                kv("eng2.root", 45.0),
                kv("eng2.coarse", -12.0),
                kv("eng2.level", 0.45),
                kv("amp.a", 0.001),
                kv("amp.d", 2.5),
                kv("amp.s", 0.0),
                kv("amp.r", 0.6),
                kv("amp.velocity", 0.7),
                kv("f1.cutoff", 9000.0),
                kv("f1.key", 0.5),
                kv("fx.reverb.mix", 0.3),
            ],
        ),
    ]
}

pub fn apply(params: &Params, preset: &Preset) {
    params.reset();
    for (id, v) in &preset.values {
        if let Some(p) = params.by_id(id) {
            let info = p.info();
            let _ = p.set(v.clamp(info.min, info.max));
        }
    }
}

/// Apply a preset, resolving imported tables by name in `bank`.
pub fn apply_with_bank(params: &Params, bank: &Bank, preset: &Preset) {
    apply(params, preset);
    for e in 0..2 {
        if let Some(name) = preset.tables.get(&format!("eng{}", e + 1)) {
            // a missing imported table falls back to the first factory table
            let i = bank.find(name).unwrap_or(0);
            let _ = params.eng[e].table.set(i as f32);
        }
        if let Some(name) = preset.tables.get(&format!("eng{}.sample", e + 1)) {
            let i = bank.find_sample(name).unwrap_or(0);
            let _ = params.eng[e].sample.set(i as f32);
        }
    }
}

pub fn capture(params: &Params, bank: &Bank, name: &str) -> Preset {
    let values = params
        .all
        .iter()
        .filter(|p| (p.get() - p.info().default).abs() > 1e-6)
        .map(|p| (p.info().id.to_string(), p.get()))
        .collect();
    let mut tables = BTreeMap::new();
    for e in 0..2 {
        if let Some(t) = bank.tables.get(idx(&params.eng[e].table)) {
            if t.user {
                tables.insert(format!("eng{}", e + 1), t.name.clone());
            }
        }
        if let Some(smp) = bank.samples.get(idx(&params.eng[e].sample)) {
            if smp.user {
                tables.insert(format!("eng{}.sample", e + 1), smp.name.clone());
            }
        }
    }
    Preset {
        name: name.into(),
        category: "User".into(),
        values,
        tables,
    }
}

/// `~/.terranos/presets` (or `./presets` if HOME is unset).
pub fn user_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join(".terranos").join("presets"))
        .unwrap_or_else(|| PathBuf::from("presets"))
}

pub fn save(dir: &Path, preset: &Preset) -> Result<PathBuf, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let safe: String = preset
        .name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let path = dir.join(format!("{}.json", safe.trim()));
    std::fs::write(&path, serde_json::to_string_pretty(preset)?)?;
    Ok(path)
}

pub fn load_dir(dir: &Path) -> Vec<Preset> {
    let mut out = vec![];
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "json")
                && e.metadata().is_ok_and(|m| m.len() < 1 << 20)
            {
                if let Ok(s) = std::fs::read_to_string(&p) {
                    if let Ok(pr) = serde_json::from_str::<Preset>(&s) {
                        out.push(pr);
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn factory_ids_all_exist() {
        let p = Params::new(12).unwrap();
        for pr in factory() {
            for id in pr.values.keys() {
                assert!(p.by_id(id).is_some(), "{}: unknown id {id}", pr.name);
            }
        }
    }

    #[test]
    fn capture_apply_round_trip() {
        let p = Params::new(12).unwrap();
        let bank = crate::wavetables::factory_bank().unwrap();
        apply(&p, &factory()[2]);
        let snap = capture(&p, &bank, "x");
        let json = serde_json::to_string(&snap).unwrap();
        assert!(!json.contains("tables"));
        let back: Preset = serde_json::from_str(&json).unwrap();
        p.reset();
        apply_with_bank(&p, &bank, &back);
        assert_eq!(capture(&p, &bank, "x").values, snap.values);
    }
}

/// A saved MIDI-learn link: controller number → parameter ID (stable across versions).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MidiMapEntry {
    pub cc: u8,
    pub param: String,
    #[serde(default)]
    pub log: bool,
}

/// The current MIDI-learn links, by parameter ID.
pub fn export_midi_map(params: &Params, shared: &crate::dsp::shared::Shared) -> Vec<MidiMapEntry> {
    shared
        .cc_mappings()
        .into_iter()
        .filter_map(|m| params.all.get(m.param).map(|p| MidiMapEntry { cc: m.cc, param: p.info().id.to_string(), log: m.log }))
        .collect()
}

/// Replace the MIDI-learn links with `map` (unknown parameter IDs are skipped).
pub fn import_midi_map(params: &Params, shared: &crate::dsp::shared::Shared, map: &[MidiMapEntry]) {
    shared.clear_all_cc();
    for e in map {
        if let Some(i) = params.all.iter().position(|p| p.info().id == e.param) {
            shared.set_cc(e.cc, i, e.log);
        }
    }
}
