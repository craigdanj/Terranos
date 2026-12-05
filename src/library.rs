//! The preset library: playable, mix-ready sounds across every category.
//!
//! Conventions every sound here follows, so they feel consistent to play:
//! * **Velocity** always does something (level, brightness or both).
//! * The **mod wheel** adds an expressive change suited to the sound
//!   (brightness, vibrato, growl, movement), so it's worth reaching for.
//! * **Aftertouch** swells or brightens the sustaining sounds.
//! * The four **macros** keep their standard jobs (TONE, MORPH, WARP, WIDTH).
//! * Levels are balanced against each other (see the render test).

use crate::params::*;
use crate::presets::{kv, make_tagged, mseg, route, t, Preset};

type V = Vec<(String, f32)>;

fn join(parts: Vec<V>) -> V {
    parts.into_iter().flatten().collect()
}

// --- effect chunks ----------------------------------------------------------

fn verb(mix: f32, decay: f32) -> V {
    vec![
        kv("fx.reverb.on", 1.0),
        kv("fx.reverb.mix", mix),
        kv("fx.reverb.rt60", decay),
        kv("fx.reverb.damping_hz", 5500.0),
        kv("fx.reverb.predelay_ms", 25.0),
    ]
}

fn dry() -> V {
    vec![kv("fx.reverb.on", 0.0), kv("fx.delay.on", 0.0)]
}

/// Tempo-synced delay: `div` indexes DIV_NAMES (9 = 1/8, 10 = 1/8 D, 6 = 1/4).
fn echo(div: f32, feedback: f32, mix: f32) -> V {
    vec![
        kv("fx.delay.on", 1.0),
        kv("fx.delay.sync", 1.0),
        kv("fx.delay.div", div),
        kv("fx.delay.feedback", feedback),
        kv("fx.delay.tone", 0.45),
        kv("fx.delay.mix", mix),
    ]
}

fn no_echo() -> V {
    vec![kv("fx.delay.on", 0.0)]
}

fn chorus(mix: f32) -> V {
    vec![kv("fx.chorus.on", 1.0), kv("fx.chorus.mix", mix)]
}

fn comp(threshold: f32, ratio: f32, makeup: f32) -> V {
    vec![
        kv("fx.comp.on", 1.0),
        kv("fx.comp.threshold_db", threshold),
        kv("fx.comp.ratio", ratio),
        kv("fx.comp.attack_ms", 8.0),
        kv("fx.comp.release_ms", 120.0),
        kv("fx.comp.makeup_db", makeup),
    ]
}

/// Output level trim: the compressor at 1:1 is a clean gain stage.
fn trim(db: f32) -> V {
    vec![
        kv("fx.comp.on", 1.0),
        kv("fx.comp.threshold_db", 0.0),
        kv("fx.comp.ratio", 1.0),
        kv("fx.comp.makeup_db", db),
    ]
}

fn eq(low: f32, mid: f32, mid_hz: f32, high: f32) -> V {
    vec![
        kv("fx.eq.on", 1.0),
        kv("fx.eq.low_db", low),
        kv("fx.eq.mid_db", mid),
        kv("fx.eq.mid_hz", mid_hz),
        kv("fx.eq.high_db", high),
    ]
}

fn drive(kind: f32, amount: f32, mix: f32, tone: f32) -> V {
    vec![
        kv("fx.drive.on", 1.0),
        kv("fx.drive.type", kind),
        kv("fx.drive.drive", amount),
        kv("fx.drive.mix", mix),
        kv("fx.drive.tone", tone),
    ]
}

// --- voice chunks -----------------------------------------------------------

fn amp(a: f32, d: f32, s: f32, r: f32, vel: f32) -> V {
    vec![kv("amp.a", a), kv("amp.d", d), kv("amp.s", s), kv("amp.r", r), kv("amp.velocity", vel)]
}

/// ENV 2 (the filter envelope by convention) and its amount on filter 1.
fn fenv(a: f32, d: f32, s: f32, r: f32, amount: f32) -> V {
    vec![kv("env2.a", a), kv("env2.d", d), kv("env2.s", s), kv("env2.r", r), route(SRC_ENV2, D_CUT[0], amount)]
}

fn filter(kind: f32, cutoff: f32, res: f32, key: f32) -> V {
    vec![kv("f1.type", kind), kv("f1.cutoff", cutoff), kv("f1.res", res), kv("f1.key", key)]
}

fn mono(legato: bool, glide: f32) -> V {
    vec![kv("voice.mode", if legato { 2.0 } else { 1.0 }), kv("voice.glide", glide)]
}

/// LFO 1 as a gentle vibrato on both engines.
fn vibrato(rate: f32, depth_st: f32) -> V {
    let a = depth_st / 24.0;
    vec![
        kv("lfo1.rate", rate),
        kv("lfo1.retrig", 0.0),
        route(SRC_LFO1, D_PITCH[0], a),
        route(SRC_LFO1, D_PITCH[1], a),
    ]
}

/// Engine settings: `e` is 1 or 2.
fn wave(e: usize, table: f32, pos: f32, unison: f32, detune: f32) -> V {
    let k = |s: &str| format!("eng{e}.{s}");
    let mut v = vec![kv(&k("on"), 1.0), kv(&k("table"), table), kv(&k("pos"), pos), kv(&k("unison"), unison), kv(&k("detune"), detune)];
    if unison > 1.0 {
        v.push(kv(&k("spread"), 0.85));
    }
    v
}

fn analog(e: usize, shape: f32, unison: f32, detune: f32) -> V {
    let mut v = wave(e, t::BASIC, shape, unison, detune);
    v.push(kv(&format!("eng{e}.type"), ENG_ANALOG as f32));
    v
}

fn fm(e: usize, carrier: f32, ratio: f32, depth: f32) -> V {
    let k = |s: &str| format!("eng{e}.{s}");
    vec![
        kv(&k("on"), 1.0),
        kv(&k("type"), ENG_FM as f32),
        kv(&k("table"), t::BASIC),
        kv(&k("pos"), carrier),
        kv(&k("fm_ratio"), ratio),
        kv(&k("warp"), depth),
    ]
}

fn level(e: usize, l: f32) -> V {
    vec![kv(&format!("eng{e}.level"), l)]
}

fn coarse(e: usize, st: f32) -> V {
    vec![kv(&format!("eng{e}.coarse"), st)]
}

fn arp(mode: f32, rate: f32, octaves: f32, gate: f32) -> V {
    vec![kv("arp.on", 1.0), kv("arp.mode", mode), kv("arp.rate", rate), kv("arp.octaves", octaves), kv("arp.gate", gate)]
}

/// The library, in browsing order.
pub fn library() -> Vec<Preset> {
    vec![
        // ==== BASS ===========================================================
        make_tagged(
            "Sub Foundation",
            "Bass",
            &["sub", "clean", "mono", "analog", "essential"],
            join(vec![
                analog(1, 0.0, 1.0, 0.0),
                analog(2, 0.33, 1.0, 0.0),
                coarse(2, 12.0),
                level(2, 0.25),
                filter(0.0, 420.0, 0.05, 0.3),
                amp(0.004, 0.3, 1.0, 0.12, 0.35),
                mono(true, 0.03),
                vec![route(SRC_WHEEL, D_LEVEL[1], 0.5), route(SRC_VEL, D_CUT[0], 0.15)],
                comp(-18.0, 3.0, 4.0),
                dry(),
            ]),
        ),
        make_tagged(
            "Reese Rumble",
            "Bass",
            &["dnb", "dark", "detuned", "movement", "analog"],
            join(vec![
                analog(1, 0.66, 3.0, 0.22),
                analog(2, 0.0, 1.0, 0.0),
                coarse(2, -12.0),
                level(2, 0.45),
                filter(5.0, 520.0, 0.3, 0.2),
                amp(0.005, 0.4, 1.0, 0.15, 0.3),
                mono(false, 0.0),
                vec![
                    kv("lfo2.rate", 0.35),
                    kv("lfo2.retrig", 0.0),
                    route(SRC_LFO2, D_DETUNE, 0.25),
                    route(SRC_LFO2, D_CUT[0], 0.12),
                    route(SRC_WHEEL, D_CUT[0], 0.35),
                    route(SRC_VEL, D_CUT[0], 0.1),
                ],
                drive(0.0, 3.0, 0.35, 0.6),
                comp(-20.0, 3.0, 3.0),
                dry(),
            ]),
        ),
        make_tagged(
            "Acid Squelch",
            "Bass",
            &["acid", "resonant", "squelchy", "analog", "mono"],
            join(vec![
                analog(1, 0.66, 1.0, 0.0),
                filter(5.0, 260.0, 0.78, 0.3),
                fenv(0.001, 0.22, 0.0, 0.12, 0.55),
                amp(0.002, 0.3, 0.75, 0.08, 0.5),
                mono(true, 0.07),
                vec![route(SRC_VEL, D_CUT[0], 0.25), route(SRC_WHEEL, D_RES, 0.15), route(SRC_AFTER, D_CUT[0], 0.2)],
                drive(1.0, 2.5, 0.3, 0.7),
                echo(10.0, 0.35, 0.15),
                verb(0.1, 1.5),
                trim(9.5),
            ]),
        ),
        make_tagged(
            "Growl Machine",
            "Bass",
            &["dubstep", "aggressive", "warp", "tempo sync", "lfo"],
            join(vec![
                wave(1, t::SYNC, 0.35, 2.0, 0.08),
                vec![kv("eng1.warp_mode", 2.0), kv("eng1.warp", 0.2)],
                wave(2, t::FOLD, 0.2, 1.0, 0.0),
                coarse(2, -12.0),
                level(2, 0.5),
                filter(0.0, 700.0, 0.35, 0.0),
                amp(0.003, 0.4, 1.0, 0.1, 0.3),
                mono(false, 0.0),
                vec![
                    kv("lfo1.sync", 1.0),
                    kv("lfo1.div", 8.0),
                    kv("lfo1.shape", 1.0),
                    kv("lfo1.retrig", 1.0),
                    route(SRC_LFO1, D_WARP[0], 0.45),
                    route(SRC_LFO1, D_CUT[0], 0.35),
                    route(SRC_LFO1, D_POS[1], 0.4),
                    route(SRC_WHEEL, D_WARP[1], 0.5),
                ],
                drive(3.0, 4.0, 0.35, 0.6),
                comp(-18.0, 4.0, 3.0),
                dry(),
            ]),
        ),
        make_tagged(
            "FM Punch Bass",
            "Bass",
            &["fm", "punchy", "tight", "funk"],
            join(vec![
                fm(1, 0.0, 2.0, 0.1),
                analog(2, 0.0, 1.0, 0.0),
                coarse(2, -12.0),
                level(2, 0.45),
                filter(0.0, 2400.0, 0.1, 0.4),
                amp(0.001, 0.35, 0.6, 0.1, 0.55),
                vec![
                    kv("env3.a", 0.001),
                    kv("env3.d", 0.12),
                    kv("env3.s", 0.0),
                    route(SRC_ENV3, D_WARP[0], 0.45),
                    route(SRC_VEL, D_WARP[0], 0.15),
                    route(SRC_WHEEL, D_WARP[0], 0.3),
                ],
                mono(false, 0.0),
                comp(-16.0, 4.0, 3.0),
                dry(),
            ]),
        ),
        make_tagged(
            "Rubber Bass",
            "Bass",
            &["bouncy", "pulse", "pitch envelope", "funk"],
            join(vec![
                wave(1, t::PULSE, 0.55, 1.0, 0.0),
                filter(1.0, 900.0, 0.35, 0.3),
                fenv(0.001, 0.18, 0.15, 0.1, 0.35),
                amp(0.001, 0.25, 0.7, 0.09, 0.5),
                vec![
                    kv("env3.a", 0.001),
                    kv("env3.d", 0.06),
                    kv("env3.s", 0.0),
                    route(SRC_ENV3, D_PITCH[0], 0.25),
                    route(SRC_WHEEL, D_POS[0], 0.4),
                    route(SRC_VEL, D_CUT[0], 0.2),
                ],
                mono(false, 0.0),
                comp(-18.0, 3.0, 3.0),
                dry(),
            ]),
        ),
        // ==== LEAD ===========================================================
        make_tagged(
            "Silk Lead",
            "Lead",
            &["smooth", "expressive", "legato", "solo"],
            join(vec![
                wave(1, t::HARM, 0.25, 2.0, 0.06),
                wave(2, t::BASIC, 0.33, 1.0, 0.0),
                coarse(2, 12.0),
                level(2, 0.2),
                filter(1.0, 2200.0, 0.15, 0.5),
                amp(0.03, 0.5, 0.85, 0.35, 0.4),
                mono(true, 0.08),
                vibrato(5.2, 0.18),
                vec![route(SRC_WHEEL, D_POS[0], 0.45), route(SRC_AFTER, D_CUT[0], 0.3), route(SRC_VEL, D_CUT[0], 0.12)],
                echo(10.0, 0.35, 0.2),
                verb(0.22, 2.8),
            ]),
        ),
        make_tagged(
            "Neon Saw Lead",
            "Lead",
            &["supersaw", "bright", "trance", "wide"],
            join(vec![
                analog(1, 0.66, 7.0, 0.32),
                analog(2, 0.66, 3.0, 0.15),
                coarse(2, 12.0),
                level(2, 0.3),
                filter(0.0, 5200.0, 0.15, 0.3),
                fenv(0.001, 0.4, 0.6, 0.3, 0.2),
                amp(0.005, 0.4, 0.9, 0.3, 0.35),
                mono(true, 0.04),
                vec![route(SRC_WHEEL, D_DETUNE, 0.4), route(SRC_AFTER, D_CUT[0], 0.2)],
                echo(10.0, 0.4, 0.22),
                verb(0.25, 3.0),
                eq(-2.0, 0.0, 1000.0, 2.0),
                trim(6.5),
            ]),
        ),
        make_tagged(
            "Vintage Mono Lead",
            "Lead",
            &["analog", "vintage", "fat", "mono", "solo"],
            join(vec![
                analog(1, 0.66, 1.0, 0.0),
                analog(2, 1.0, 1.0, 0.0),
                vec![kv("eng2.fine", 7.0)],
                level(2, 0.55),
                filter(5.0, 1300.0, 0.35, 0.5),
                fenv(0.005, 0.5, 0.35, 0.3, 0.3),
                amp(0.004, 0.3, 0.9, 0.2, 0.4),
                mono(false, 0.06),
                vibrato(5.5, 0.12),
                vec![route(SRC_WHEEL, D_CUT[0], 0.35), route(SRC_VEL, D_CUT[0], 0.15)],
                drive(2.0, 2.0, 0.35, 0.7),
                echo(9.0, 0.3, 0.12),
                verb(0.15, 2.0),
            ]),
        ),
        make_tagged(
            "Whistler",
            "Lead",
            &["sine", "airy", "pure", "legato"],
            join(vec![
                analog(1, 0.0, 1.0, 0.0),
                vec![kv("noise.level", 0.06)],
                filter(0.0, 4500.0, 0.0, 0.6),
                amp(0.06, 0.5, 0.9, 0.3, 0.3),
                mono(true, 0.12),
                vibrato(5.8, 0.25),
                vec![route(SRC_WHEEL, D_POS[0], 0.33), route(SRC_AFTER, D_AMP, 0.2)],
                echo(10.0, 0.4, 0.22),
                verb(0.35, 4.0),
            ]),
        ),
        make_tagged(
            "Screamer",
            "Lead",
            &["aggressive", "distorted", "warp", "rock"],
            join(vec![
                wave(1, t::FOLD, 0.3, 3.0, 0.1),
                vec![kv("eng1.warp_mode", 1.0), kv("eng1.warp", 0.25)],
                analog(2, 1.0, 1.0, 0.0),
                coarse(2, -12.0),
                level(2, 0.35),
                filter(0.0, 3500.0, 0.25, 0.3),
                amp(0.004, 0.3, 0.95, 0.2, 0.3),
                mono(true, 0.05),
                vibrato(6.0, 0.2),
                vec![route(SRC_WHEEL, D_WARP[0], 0.5), route(SRC_AFTER, D_POS[0], 0.3), route(SRC_VEL, D_WARP[0], 0.15)],
                drive(1.0, 6.0, 0.45, 0.55),
                echo(10.0, 0.3, 0.15),
                verb(0.18, 2.2),
                level(1, 0.45),
            ]),
        ),
        // ==== KEYS ===========================================================
        make_tagged(
            "Dream Electric",
            "Keys",
            &["electric piano", "fm", "tremolo", "warm", "soft"],
            join(vec![
                fm(1, 0.0, 2.0, 0.18),
                fm(2, 0.0, 8.0, 0.08),
                level(2, 0.18),
                filter(0.0, 6000.0, 0.0, 0.3),
                amp(0.002, 2.2, 0.3, 0.5, 0.6),
                vec![
                    kv("env3.a", 0.001),
                    kv("env3.d", 0.9),
                    kv("env3.s", 0.1),
                    route(SRC_ENV3, D_WARP[0], 0.25),
                    route(SRC_VEL, D_WARP[0], 0.2),
                    route(SRC_ENV3, D_LEVEL[1], 0.5),
                    kv("lfo2.rate", 4.2),
                    kv("lfo2.retrig", 0.0),
                    route(SRC_WHEEL, D_WARP[0], 0.25),
                    route(SRC_LFO2, D_PAN, 0.35),
                ],
                chorus(0.3),
                vec![kv("fx.phaser.on", 1.0), kv("fx.phaser.rate_hz", 0.4), kv("fx.phaser.mix", 0.25)],
                verb(0.2, 2.2),
                no_echo(),
            ]),
        ),
        make_tagged(
            "Felt Keys",
            "Keys",
            &["soft", "intimate", "mellow", "piano-like"],
            join(vec![
                analog(1, 0.33, 2.0, 0.04),
                analog(2, 0.0, 1.0, 0.0),
                coarse(2, 12.0),
                level(2, 0.3),
                filter(0.0, 900.0, 0.05, 0.6),
                fenv(0.001, 0.8, 0.1, 0.4, 0.35),
                amp(0.003, 2.5, 0.0, 0.45, 0.7),
                vec![route(SRC_VEL, D_CUT[0], 0.3), route(SRC_WHEEL, D_CUT[0], 0.25)],
                eq(1.0, -2.0, 400.0, -1.0),
                verb(0.25, 2.5),
                no_echo(),
            ]),
        ),
        make_tagged(
            "Funk Clav",
            "Keys",
            &["funk", "percussive", "bright", "pulse"],
            join(vec![
                wave(1, t::PULSE, 0.85, 1.0, 0.0),
                filter(1.0, 2600.0, 0.25, 0.5),
                fenv(0.001, 0.15, 0.2, 0.08, 0.35),
                amp(0.001, 0.5, 0.0, 0.06, 0.7),
                vec![route(SRC_VEL, D_CUT[0], 0.3), route(SRC_WHEEL, D_POS[0], -0.4)],
                vec![kv("fx.phaser.on", 1.0), kv("fx.phaser.rate_hz", 0.6), kv("fx.phaser.mix", 0.2)],
                comp(-20.0, 3.0, 5.0),
                verb(0.1, 1.2),
                no_echo(),
            ]),
        ),
        make_tagged(
            "Music Box",
            "Keys",
            &["bell", "fm", "delicate", "glassy", "lullaby"],
            join(vec![
                fm(1, 0.0, 11.0, 0.12),
                analog(2, 0.0, 1.0, 0.0),
                coarse(2, 12.0),
                level(2, 0.4),
                filter(0.0, 9000.0, 0.0, 0.0),
                amp(0.001, 1.6, 0.0, 1.2, 0.5),
                vec![
                    kv("env3.a", 0.001),
                    kv("env3.d", 0.3),
                    kv("env3.s", 0.0),
                    route(SRC_ENV3, D_WARP[0], 0.3),
                    route(SRC_WHEEL, D_WARP[0], 0.25),
                ],
                echo(10.0, 0.35, 0.18),
                verb(0.35, 3.5),
            ]),
        ),
        make_tagged(
            "Gospel Drawbars",
            "Keys",
            &["organ", "rotary", "vintage", "warm"],
            join(vec![
                wave(1, t::DRAWBARS, 0.65, 1.0, 0.0),
                wave(2, t::DRAWBARS, 0.3, 1.0, 0.0),
                coarse(2, 12.0),
                level(2, 0.35),
                filter(0.0, 18_000.0, 0.0, 0.0),
                amp(0.004, 0.2, 1.0, 0.08, 0.2),
                vec![
                    // the rotary speaker: a fast pan and pitch wobble; the wheel speeds it up
                    kv("lfo1.rate", 0.9),
                    kv("lfo1.retrig", 0.0),
                    route(SRC_LFO1, D_PAN, 0.4),
                    route(SRC_LFO1, D_PITCH[0], 0.0015),
                    route(SRC_WHEEL, D_POS[0], 0.3),
                ],
                chorus(0.4),
                drive(2.0, 1.5, 0.25, 0.6),
                verb(0.15, 1.8),
                no_echo(),
            ]),
        ),
        // ==== PLUCK ==========================================================
        make_tagged(
            "Crystal Pluck",
            "Pluck",
            &["bright", "glassy", "pop", "wavetable"],
            join(vec![
                wave(1, t::DIGITAL, 0.55, 3.0, 0.12),
                wave(2, t::FM, 0.3, 1.0, 0.0),
                coarse(2, 12.0),
                level(2, 0.3),
                filter(0.0, 1200.0, 0.2, 0.5),
                fenv(0.001, 0.3, 0.0, 0.2, 0.5),
                amp(0.001, 0.6, 0.0, 0.4, 0.5),
                vec![route(SRC_VEL, D_CUT[0], 0.2), route(SRC_WHEEL, D_POS[0], 0.4)],
                echo(10.0, 0.4, 0.25),
                verb(0.3, 3.0),
            ]),
        ),
        make_tagged(
            "Kalimba",
            "Pluck",
            &["fm", "percussive", "acoustic", "warm"],
            join(vec![
                fm(1, 0.0, 7.0, 0.1),
                filter(0.0, 6000.0, 0.0, 0.3),
                amp(0.001, 0.7, 0.0, 0.5, 0.6),
                vec![
                    kv("env3.a", 0.001),
                    kv("env3.d", 0.05),
                    kv("env3.s", 0.0),
                    route(SRC_ENV3, D_WARP[0], 0.35),
                    route(SRC_VEL, D_WARP[0], 0.15),
                    route(SRC_WHEEL, D_WARP[0], 0.2),
                ],
                eq(-3.0, 2.0, 900.0, 0.0),
                verb(0.25, 2.0),
                no_echo(),
            ]),
        ),
        make_tagged(
            "Harp Glimmer",
            "Pluck",
            &["sampler", "string", "acoustic", "shimmer"],
            join(vec![
                vec![
                    kv("eng1.type", ENG_SAMPLE as f32),
                    kv("eng1.sample", 2.0),
                    kv("eng1.root", 45.0),
                    kv("eng1.smp_mode", 0.0),
                ],
                wave(2, t::HARM, 0.7, 3.0, 0.1),
                coarse(2, 12.0),
                level(2, 0.12),
                filter(0.0, 7000.0, 0.0, 0.0),
                amp(0.001, 2.5, 0.0, 1.5, 0.6),
                vec![route(SRC_VEL, D_CUT[0], 0.15), route(SRC_WHEEL, D_LEVEL[1], 0.5)],
                echo(9.0, 0.3, 0.15),
                verb(0.35, 4.0),
                trim(7.5),
            ]),
        ),
        make_tagged(
            "Marimba Wood",
            "Pluck",
            &["percussive", "wooden", "mallet", "warm"],
            join(vec![
                analog(1, 0.0, 1.0, 0.0),
                analog(2, 0.0, 1.0, 0.0),
                vec![kv("eng2.coarse", 24.0), kv("eng2.fine", 0.0)],
                level(2, 0.25),
                filter(0.0, 4000.0, 0.0, 0.3),
                amp(0.001, 0.45, 0.0, 0.35, 0.6),
                vec![
                    kv("env3.a", 0.001),
                    kv("env3.d", 0.04),
                    kv("env3.s", 0.0),
                    route(SRC_ENV3, D_LEVEL[1], 0.8),
                    route(SRC_VEL, D_LEVEL[1], 0.3),
                    route(SRC_WHEEL, D_CUT[0], -0.3),
                ],
                verb(0.2, 1.6),
                no_echo(),
            ]),
        ),
        make_tagged(
            "Dew Drops",
            "Pluck",
            &["water", "pitch envelope", "playful", "sine"],
            join(vec![
                analog(1, 0.0, 1.0, 0.0),
                filter(0.0, 8000.0, 0.0, 0.0),
                amp(0.001, 0.3, 0.0, 0.25, 0.5),
                vec![
                    kv("env3.a", 0.001),
                    kv("env3.d", 0.07),
                    kv("env3.s", 0.0),
                    route(SRC_ENV3, D_PITCH[0], 0.5),
                    route(SRC_WHEEL, D_CUT[0], -0.4),
                ],
                echo(10.0, 0.5, 0.3),
                verb(0.35, 3.0),
            ]),
        ),
        // ==== PAD ============================================================
        make_tagged(
            "Hollow Strings",
            "Pad",
            &["strings", "comb", "airy", "slow"],
            join(vec![
                wave(1, t::COMB, 0.35, 5.0, 0.2),
                wave(2, t::HARM, 0.5, 3.0, 0.15),
                level(2, 0.35),
                filter(0.0, 2600.0, 0.15, 0.3),
                amp(0.7, 1.0, 0.9, 1.6, 0.3),
                vec![
                    kv("lfo1.rate", 0.15),
                    kv("lfo1.retrig", 0.0),
                    route(SRC_LFO1, D_POS[0], 0.25),
                    route(SRC_WHEEL, D_POS[1], 0.4),
                    route(SRC_AFTER, D_CUT[0], 0.25),
                ],
                chorus(0.3),
                verb(0.35, 4.0),
                no_echo(),
            ]),
        ),
        make_tagged(
            "Warm Blanket",
            "Pad",
            &["warm", "analog", "soft", "lush"],
            join(vec![
                analog(1, 0.66, 5.0, 0.2),
                analog(2, 0.33, 3.0, 0.1),
                coarse(2, -12.0),
                level(2, 0.4),
                filter(5.0, 900.0, 0.15, 0.4),
                fenv(1.2, 2.0, 0.5, 1.5, 0.2),
                amp(0.8, 1.0, 0.9, 2.0, 0.3),
                vec![route(SRC_WHEEL, D_CUT[0], 0.3), route(SRC_AFTER, D_CUT[0], 0.2), route(SRC_VEL, D_CUT[0], 0.08)],
                chorus(0.35),
                verb(0.3, 4.0),
                no_echo(),
                trim(6.0),
            ]),
        ),
        make_tagged(
            "Vocal Ensemble",
            "Pad",
            &["vocal", "choir", "wide", "lush"],
            join(vec![
                wave(1, t::VOWELS, 0.4, 7.0, 0.22),
                wave(2, t::VOWELS, 0.7, 3.0, 0.15),
                coarse(2, 12.0),
                level(2, 0.3),
                filter(0.0, 3500.0, 0.1, 0.2),
                amp(0.5, 1.0, 0.9, 1.8, 0.3),
                vibrato(4.8, 0.08),
                vec![
                    kv("lfo2.rate", 0.1),
                    kv("lfo2.retrig", 0.0),
                    route(SRC_LFO2, D_POS[0], 0.2),
                    route(SRC_WHEEL, D_POS[0], 0.45),
                    route(SRC_AFTER, D_AMP, 0.15),
                ],
                chorus(0.3),
                verb(0.4, 5.0),
                no_echo(),
            ]),
        ),
        make_tagged(
            "Pulse Motion Pad",
            "Pad",
            &["rhythmic", "tempo sync", "movement", "mseg"],
            join(vec![
                wave(1, t::HARM, 0.4, 5.0, 0.2),
                wave(2, t::DIGITAL, 0.3, 3.0, 0.1),
                level(2, 0.35),
                filter(0.0, 1500.0, 0.25, 0.3),
                amp(0.3, 1.0, 0.9, 1.2, 0.3),
                // a 1/16 gate pattern drawn in MSEG 1, looping each bar
                mseg(1, 1.0, 2.0, &[(0.0, 1.0, 0.0), (0.12, 0.2, 0.0), (0.25, 1.0, 0.0), (0.37, 0.2, 0.0), (0.5, 0.8, 0.0), (0.56, 0.2, 0.0), (0.62, 1.0, 0.0), (0.87, 0.3, 0.0), (1.0, 1.0, 0.0)]),
                vec![
                    kv("mseg1.sync", 1.0),
                    kv("mseg1.div", 2.0),
                    route(SRC_MSEG, D_CUT[0], 0.35),
                    route(SRC_WHEEL, D_CUT[0], 0.3),
                ],
                echo(10.0, 0.35, 0.18),
                verb(0.3, 3.5),
            ]),
        ),
        // ==== BRASS & STRINGS ================================================
        make_tagged(
            "Synth Brass Stab",
            "Brass",
            &["brass", "stab", "punchy", "analog", "80s"],
            join(vec![
                analog(1, 0.66, 3.0, 0.15),
                analog(2, 0.66, 1.0, 0.0),
                vec![kv("eng2.fine", -6.0)],
                level(2, 0.5),
                filter(5.0, 700.0, 0.15, 0.5),
                fenv(0.02, 0.35, 0.3, 0.2, 0.4),
                amp(0.01, 0.4, 0.75, 0.2, 0.5),
                vec![route(SRC_VEL, D_CUT[0], 0.25), route(SRC_WHEEL, D_CUT[0], 0.25), route(SRC_AFTER, D_CUT[0], 0.2)],
                chorus(0.2),
                comp(-18.0, 3.0, 9.5),
                verb(0.2, 2.0),
                no_echo(),
            ]),
        ),
        make_tagged(
            "String Section",
            "Strings",
            &["strings", "orchestral", "lush", "ensemble"],
            join(vec![
                analog(1, 0.66, 7.0, 0.18),
                analog(2, 0.66, 5.0, 0.12),
                coarse(2, 12.0),
                level(2, 0.25),
                filter(0.0, 3200.0, 0.05, 0.4),
                amp(0.35, 0.8, 0.9, 0.9, 0.5),
                vibrato(5.0, 0.06),
                vec![route(SRC_VEL, D_CUT[0], 0.2), route(SRC_AFTER, D_CUT[0], 0.25), route(SRC_WHEEL, D_DETUNE, 0.3)],
                eq(-2.0, -3.0, 500.0, 2.0),
                chorus(0.25),
                verb(0.35, 3.5),
                no_echo(),
                trim(8.5),
            ]),
        ),
        make_tagged(
            "Legato Cello",
            "Strings",
            &["strings", "solo", "legato", "expressive", "warm"],
            join(vec![
                analog(1, 0.66, 2.0, 0.05),
                filter(5.0, 1100.0, 0.2, 0.6),
                amp(0.15, 0.6, 0.9, 0.5, 0.5),
                mono(true, 0.1),
                vec![
                    // vibrato that the wheel deepens
                    kv("lfo1.rate", 5.3),
                    kv("lfo1.retrig", 0.0),
                    route(SRC_LFO1, D_PITCH[0], 0.004),
                    route(SRC_WHEEL, D_CUT[0], 0.3),
                    route(SRC_AFTER, D_CUT[0], 0.3),
                    route(SRC_VEL, D_CUT[0], 0.2),
                ],
                eq(1.0, -2.0, 700.0, -1.0),
                verb(0.3, 3.0),
                no_echo(),
                trim(13.0),
            ]),
        ),
        // ==== SEQUENCE / ARP =================================================
        make_tagged(
            "Berlin School",
            "Sequence",
            &["arpeggio", "sequence", "analog", "tempo sync", "classic"],
            join(vec![
                analog(1, 0.66, 1.0, 0.0),
                analog(2, 1.0, 1.0, 0.0),
                coarse(2, -12.0),
                level(2, 0.4),
                filter(5.0, 600.0, 0.55, 0.4),
                fenv(0.001, 0.15, 0.0, 0.1, 0.4),
                amp(0.001, 0.2, 0.0, 0.12, 0.6),
                arp(0.0, 12.0, 2.0, 0.5),
                vec![
                    kv("lfo2.rate", 0.08),
                    kv("lfo2.retrig", 0.0),
                    route(SRC_LFO2, D_CUT[0], 0.3),
                    route(SRC_WHEEL, D_RES, 0.2),
                    route(SRC_VEL, D_CUT[0], 0.2),
                ],
                echo(10.0, 0.45, 0.25),
                verb(0.2, 2.5),
                trim(12.0),
            ]),
        ),
        make_tagged(
            "Trance Gate",
            "Sequence",
            &["gated", "trance", "chord", "tempo sync"],
            join(vec![
                analog(1, 0.66, 7.0, 0.3),
                analog(2, 0.66, 3.0, 0.15),
                coarse(2, 12.0),
                level(2, 0.3),
                filter(0.0, 3800.0, 0.15, 0.3),
                amp(0.001, 0.15, 0.0, 0.08, 0.3),
                arp(5.0, 12.0, 1.0, 0.55),
                vec![
                    kv("arp.step4.on", 0.0),
                    kv("arp.step7.on", 0.0),
                    kv("arp.step12.on", 0.0),
                    kv("arp.step15.on", 0.0),
                    kv("arp.step1.vel", 1.0),
                    kv("arp.step5.vel", 1.0),
                    kv("arp.step9.vel", 1.0),
                    kv("arp.step13.vel", 1.0),
                    route(SRC_WHEEL, D_CUT[0], 0.3),
                ],
                echo(10.0, 0.3, 0.18),
                verb(0.25, 3.0),
                trim(12.0),
            ]),
        ),
        make_tagged(
            "Pentatonic Rain",
            "Sequence",
            &["arpeggio", "random", "scale", "chord memory", "ambient"],
            join(vec![
                analog(1, 0.0, 1.0, 0.0),
                fm(2, 0.0, 8.0, 0.06),
                level(2, 0.25),
                filter(0.0, 5000.0, 0.0, 0.3),
                amp(0.001, 0.6, 0.0, 0.6, 0.5),
                arp(3.0, 12.0, 3.0, 0.4),
                vec![
                    kv("arp.scale", 9.0),
                    kv("arp.root", 9.0),
                    kv("arp.chord_mem", 1.0),
                    kv("arp.chord", ((1 << 0) | (1 << 7) | (1 << 12) | (1 << 16)) as f32),
                    route(SRC_WHEEL, D_LEVEL[1], 0.5),
                ],
                echo(10.0, 0.55, 0.3),
                verb(0.45, 5.0),
            ]),
        ),
        make_tagged(
            "Synthwave Arp",
            "Sequence",
            &["arpeggio", "80s", "synthwave", "bright"],
            join(vec![
                wave(1, t::PULSE, 0.5, 2.0, 0.08),
                analog(2, 0.66, 1.0, 0.0),
                coarse(2, 12.0),
                level(2, 0.25),
                filter(0.0, 1800.0, 0.3, 0.4),
                fenv(0.001, 0.2, 0.1, 0.1, 0.35),
                amp(0.001, 0.25, 0.2, 0.15, 0.5),
                arp(2.0, 12.0, 2.0, 0.5),
                vec![
                    kv("lfo2.rate", 0.2),
                    kv("lfo2.retrig", 0.0),
                    route(SRC_LFO2, D_POS[0], 0.3),
                    route(SRC_WHEEL, D_CUT[0], 0.3),
                    route(SRC_VEL, D_CUT[0], 0.2),
                ],
                chorus(0.3),
                echo(10.0, 0.45, 0.28),
                verb(0.3, 3.0),
            ]),
        ),
        // ==== FX ============================================================
        make_tagged(
            "Riser",
            "FX",
            &["riser", "build-up", "noise", "transition", "mseg"],
            join(vec![
                analog(1, 0.66, 7.0, 0.35),
                vec![kv("noise.level", 0.35)],
                filter(0.0, 300.0, 0.4, 0.0),
                amp(0.5, 0.1, 1.0, 1.5, 0.2),
                // one 8-second rise of pitch and brightness
                mseg(1, 0.0, 8.0, &[(0.0, 0.0, 0.5), (1.0, 1.0, 0.0)]),
                vec![
                    route(SRC_MSEG, D_PITCH[0], 0.5),
                    route(SRC_MSEG, D_CUT[0], 0.9),
                    route(SRC_MSEG, D_DETUNE, 0.4),
                    route(SRC_WHEEL, D_RES, 0.3),
                ],
                echo(9.0, 0.5, 0.25),
                verb(0.45, 6.0),
                trim(7.5),
            ]),
        ),
        make_tagged(
            "Impact Drop",
            "FX",
            &["impact", "downlifter", "transition", "cinematic"],
            join(vec![
                analog(1, 0.0, 3.0, 0.1),
                analog(2, 0.66, 1.0, 0.0),
                level(2, 0.35),
                vec![kv("noise.level", 0.2)],
                filter(0.0, 6000.0, 0.1, 0.0),
                amp(0.001, 3.0, 0.0, 3.0, 0.3),
                mseg(1, 0.0, 3.0, &[(0.0, 1.0, -0.8), (1.0, 0.0, 0.0)]),
                vec![
                    kv("eng1.coarse", -12.0),
                    route(SRC_MSEG, D_PITCH[0], 0.5),
                    route(SRC_MSEG, D_PITCH[1], 1.0),
                    route(SRC_MSEG, D_CUT[0], 0.5),
                    route(SRC_WHEEL, D_CUT[0], -0.3),
                ],
                drive(0.0, 3.0, 0.3, 0.5),
                verb(0.5, 7.0),
                no_echo(),
            ]),
        ),
        make_tagged(
            "Laser Zap",
            "FX",
            &["laser", "retro", "pitch envelope", "game"],
            join(vec![
                wave(1, t::SYNC, 0.6, 1.0, 0.0),
                vec![kv("eng1.warp_mode", 2.0), kv("eng1.warp", 0.5)],
                filter(0.0, 9000.0, 0.2, 0.0),
                amp(0.001, 0.35, 0.0, 0.2, 0.4),
                vec![
                    kv("env3.a", 0.001),
                    kv("env3.d", 0.25),
                    kv("env3.s", 0.0),
                    route(SRC_ENV3, D_PITCH[0], 1.0),
                    route(SRC_ENV3, D_WARP[0], 0.5),
                    route(SRC_WHEEL, D_WARP[0], 0.3),
                ],
                echo(11.0, 0.4, 0.25),
                verb(0.2, 1.5),
                trim(14.0),
            ]),
        ),
        make_tagged(
            "Radio Static",
            "FX",
            &["noise", "lo-fi", "texture", "crushed"],
            join(vec![
                wave(1, t::CHAOS, 0.5, 1.0, 0.0),
                vec![kv("noise.level", 0.3)],
                filter(2.0, 1500.0, 0.5, 0.0),
                amp(0.05, 0.5, 0.9, 0.5, 0.3),
                vec![
                    kv("lfo1.shape", 5.0),
                    kv("lfo1.rate", 7.0),
                    kv("lfo1.retrig", 0.0),
                    route(SRC_LFO1, D_CUT[0], 0.35),
                    route(SRC_LFO1, D_POS[0], 0.4),
                    route(SRC_WHEEL, D_CUT[0], 0.4),
                ],
                drive(4.0, 10.0, 0.6, 0.5),
                comp(-22.0, 3.0, 6.0),
                verb(0.25, 2.0),
                no_echo(),
            ]),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_is_well_formed() {
        let lib = library();
        assert!(lib.len() >= 36, "{}", lib.len());
        let p = Params::new(12).unwrap();
        let mut names = std::collections::BTreeSet::new();
        for pr in &lib {
            assert!(names.insert(pr.name.clone()), "duplicate {}", pr.name);
            assert!(pr.tags.len() >= 3, "{} needs tags", pr.name);
            for (id, v) in &pr.values {
                let q = p.by_id(id).unwrap_or_else(|| panic!("{}: unknown id {id}", pr.name));
                let i = q.info();
                assert!((i.min..=i.max).contains(v), "{}: {id} = {v} outside {}..{}", pr.name, i.min, i.max);
            }
            // every library sound responds to the mod wheel
            assert!(pr.values.iter().any(|(k, v)| k.starts_with(&format!("mod.{SRC_WHEEL}.")) && *v != 0.0), "{}: no mod wheel", pr.name);
        }
        // names don't clash with the older factory presets
        let all = crate::presets::factory();
        let mut seen = std::collections::BTreeSet::new();
        for pr in &all {
            assert!(seen.insert(pr.name.clone()), "{} appears twice", pr.name);
        }
    }
}
