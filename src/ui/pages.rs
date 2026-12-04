//! The SYNTH, MOD and FX pages.

use super::controls::{envelope, knob, power, segmented, switch};
use super::{col, App};
use crate::params::*;
use crug::prelude::*;

use eframe::egui::{self, Color32, Ui, Vec2};

const ROW_GAP: f32 = 12.0;

/// (parameter key, label, logarithmic)
type FxKnobs<'a> = &'a [(&'a str, &'a str, bool)];

/// A row of knobs whose labels share a baseline.
fn knob_row(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui)) {
    let w = ui.available_width();
    ui.allocate_ui_with_layout(Vec2::new(w, height), egui::Layout::left_to_right(egui::Align::Max), |ui| {
        ui.set_max_height(height);
        add(ui);
    });
}

// ===========================================================================
// SYNTH
// ===========================================================================

pub fn synth_page(app: &mut App, ui: &mut Ui) {
    ui.spacing_mut().item_spacing = Vec2::new(12.0, ROW_GAP);
    ui.horizontal_top(|ui| {
        engine_module(app, ui, 0);
        engine_module(app, ui, 1);
        filter_module(app, ui);
    });
    ui.horizontal_top(|ui| {
        amp_module(app, ui);
        modulators_module(app, ui);
        macros_module(app, ui);
        voice_module(app, ui);
    });
    keys_module(app, ui);
}

fn engine_module(app: &mut App, ui: &mut Ui, e: usize) {
    let accent = if e == 0 { col::E1 } else { col::E2 };
    let (params, shared, bank) = (app.params.clone(), app.shared.clone(), app.bank.clone());
    let ep = &params.eng[e];
    Module::new(if e == 0 { "ENGINE 1" } else { "ENGINE 2" })
        .id_salt(("engine", e))
        .header(|ui| {
            power(ui, &ep.on, accent);
            crug::caption(ui, "WAVETABLE");
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(10.0, 8.0);
            let on = ep.on.get() > 0.5;
            ui.add_enabled_ui(true, |ui| {
                ui.horizontal_top(|ui| {
                    let t = idx(&ep.table).min(bank.tables.len() - 1);
                    let mut pos = ep.pos.get();
                    let mut view = WavetableView::new(&bank.tables[t].display, &mut pos).size(Vec2::new(246.0, 152.0)).accent(if on { accent } else { Color32::from_gray(110) }).label(bank.tables[t].name);
                    if shared.is_live() && on {
                        view = view.live(shared.live_pos(e));
                    }
                    let r = ui.add(view);
                    if r.changed() {
                        let _ = ep.pos.set(pos);
                    }
                    super::controls::mod_menu(&r, &params, D_POS[e], "Position");
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 8.0;
                        let mut ti = t;
                        if ui.add(Selector::new(&mut ti, &app.table_names).caption("TABLE").tint(accent).size(Vec2::new(172.0, 74.0))).changed() {
                            let _ = ep.table.set(ti as f32);
                        }
                        crug::caption(ui, "WARP MODE");
                        segmented(ui, &ep.warp_mode, &WARP_MODES, accent, 42.0);
                    });
                });
                knob_row(ui, 100.0, |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    knob(&ep.pos, "POSITION", 58.0, accent).dest(D_POS[e]).show(ui, &params, &shared);
                    knob(&ep.warp, "WARP", 44.0, accent).dest(D_WARP[e]).show(ui, &params, &shared);
                    knob(&ep.coarse, "COARSE", 44.0, accent).bipolar().step(1.0).dest(D_PITCH[e]).show(ui, &params, &shared);
                    knob(&ep.fine, "FINE", 44.0, accent).bipolar().show(ui, &params, &shared);
                    knob(&ep.level, "LEVEL", 44.0, accent).dest(D_LEVEL[e]).show(ui, &params, &shared);
                    knob(&ep.pan, "PAN", 44.0, accent).bipolar().show(ui, &params, &shared);
                });
                knob_row(ui, 74.0, |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    knob(&ep.unison, "UNISON", 36.0, accent).step(1.0).ticks(7).fmt(|v| format!("{} voice{}", v as u32, if v as u32 == 1 { "" } else { "s" })).show(ui, &params, &shared);
                    knob(&ep.detune, "DETUNE", 36.0, accent).dest(D_DETUNE).show(ui, &params, &shared);
                    knob(&ep.spread, "SPREAD", 36.0, accent).show(ui, &params, &shared);
                    if e == 1 {
                        ui.add_space(8.0);
                        knob(&params.noise, "NOISE", 36.0, Color32::from_gray(200)).show(ui, &params, &shared);
                    }
                });
            });
        });
}

fn filter_module(app: &mut App, ui: &mut Ui) {
    let (params, shared) = (app.params.clone(), app.shared.clone());
    let accent = col::FILTER;
    let f2c = Color32::from_rgb(240, 130, 200);
    Module::new("FILTERS")
        .header(|ui| {
            segmented(ui, &params.routing, &ROUTINGS, accent, 74.0);
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(10.0, 8.0);
            // response display: drag a node to set cutoff, scroll to set resonance
            let routing = idx(&params.routing);
            let mut bands: Vec<EqBand> = (0..2)
                .map(|i| {
                    let f = &params.filt[i];
                    let res = f.res.get();
                    let (kind, gain, q) = match idx(&f.kind) {
                        0 | 1 => (FilterKind::HighCut, 0.0, 0.5 + res * 6.0),
                        2 => (FilterKind::Bell, 12.0, 0.6 + res * 6.0),
                        3 => (FilterKind::LowCut, 0.0, 0.5 + res * 6.0),
                        _ => (FilterKind::Notch, 0.0, 0.4 + res * 4.0),
                    };
                    let mut b = EqBand::new(kind, f.cutoff.get(), gain, q, if i == 0 { accent } else { f2c });
                    b.enabled = i == 0 || routing != 2;
                    b
                })
                .collect();
            let before = bands.clone();
            ui.add(EqEditor::new(&mut bands).size(Vec2::new(410.0, 124.0)).db_range(24.0).accent(Color32::from_gray(235)));
            for i in 0..2 {
                let f = &params.filt[i];
                if (bands[i].freq - before[i].freq).abs() > 1e-3 {
                    let _ = f.cutoff.set(bands[i].freq.clamp(20.0, 20_000.0));
                }
                if (bands[i].q - before[i].q).abs() > 1e-4 {
                    let base = if matches!(bands[i].kind, FilterKind::Notch) { 0.4 } else { 0.5 };
                    let span = if matches!(bands[i].kind, FilterKind::Notch) { 4.0 } else { 6.0 };
                    let _ = f.res.set(((bands[i].q - base) / span).clamp(0.0, 1.0));
                }
            }
            for i in 0..2 {
                let f = &params.filt[i];
                let c = if i == 0 { accent } else { f2c };
                ui.horizontal(|ui| {
                    crug::caption(ui, if i == 0 { "FILTER 1" } else { "FILTER 2" });
                    ui.add_space(4.0);
                    segmented(ui, &f.kind, &FILTER_TYPES, c, 52.0);
                });
                knob_row(ui, 92.0, |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    knob(&f.cutoff, "CUTOFF", 54.0, c).log().dest(D_CUT[i]).show(ui, &params, &shared);
                    let r = knob(&f.res, "RESO", 44.0, c);
                    if i == 0 {
                        r.dest(D_RES).show(ui, &params, &shared);
                    } else {
                        r.show(ui, &params, &shared);
                    }
                    knob(&f.drive, "DRIVE", 44.0, c).show(ui, &params, &shared);
                    knob(&f.key, "KEYTRACK", 44.0, c).show(ui, &params, &shared);
                });
            }
        });
}

fn amp_module(app: &mut App, ui: &mut Ui) {
    let (params, shared) = (app.params.clone(), app.shared.clone());
    Module::new("AMP").header(|ui| {
        ui.add(Led::new(shared.amp_level()).color(col::AMP).radius(4.5));
    })
    .show(ui, |ui| {
        ui.horizontal_top(|ui| {
            envelope(ui, &params.amp, Vec2::new(250.0, 132.0), col::AMP);
            knob(&params.velocity, "VELOCITY", 40.0, col::AMP).show(ui, &params, &shared);
        });
    });
}

fn modulators_module(app: &mut App, ui: &mut Ui) {
    let (params, shared) = (app.params.clone(), app.shared.clone());
    let tab_cell = std::cell::Cell::new(app.mod_tab);
    let time = app.time;
    Module::new("MODULATORS")
        .show(ui, |ui| {
            let mut t = tab_cell.get();
            ui.add(Segmented::new(&mut t, &["ENV 2", "ENV 3", "LFO 1", "LFO 2"]).accent(col::MOD).segment_width(82.0).height(28.0));
            tab_cell.set(t);
            let tab = t;
            ui.set_min_width(356.0);
            ui.spacing_mut().item_spacing = Vec2::new(10.0, 8.0);
            let live = shared.is_live();
            match tab {
                0 | 1 => {
                    ui.horizontal_top(|ui| {
                        envelope(ui, &params.env[tab], Vec2::new(320.0, 96.0), col::MOD);
                        let v = if live { shared.source(SRC_ENV2 + tab) } else { 0.0 };
                        ui.add(Meter::new(v).size(Vec2::new(10.0, 96.0)).colors([(0.0, col::MOD), (0.7, col::MOD), (1.0, Color32::WHITE)]));
                    });
                }
                _ => {
                    let l = tab - 2;
                    let lp = &params.lfo[l];
                    ui.horizontal_top(|ui| {
                        let shape = idx(&lp.shape).min(5);
                        let phase = time * lp.rate.get();
                        ui.add(LfoDisplay::new(LfoShape::ALL[shape], phase).cycles(2.0).size(Vec2::new(250.0, 96.0)).accent(col::MOD));
                        ui.vertical(|ui| {
                            knob(&lp.rate, "RATE", 40.0, col::MOD).log().show(ui, &params, &shared);
                            ui.horizontal(|ui| {
                                switch(ui, &lp.retrig, col::MOD);
                                crug::caption(ui, "SYNC");
                            });
                        });
                    });
                    ui.horizontal(|ui| {
                        segmented(ui, &lp.shape, &LFO_SHAPES, col::MOD, 46.0);
                    });
                }
            }
        });
    app.mod_tab = tab_cell.get();
}

fn macros_module(app: &mut App, ui: &mut Ui) {
    let (params, shared) = (app.params.clone(), app.shared.clone());
    Module::new("MACROS").show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (i, name) in ["TONE", "MORPH", "WARP", "WIDTH"].iter().enumerate() {
                knob(&params.macros[i], name, 50.0, col::MACRO).show(ui, &params, &shared);
            }
        });
        ui.label(egui::RichText::new("Assign on the MOD page or by right-clicking any knob").small().weak());
    });
}

fn voice_module(app: &mut App, ui: &mut Ui) {
    let (params, shared) = (app.params.clone(), app.shared.clone());
    Module::new("VOICE").show(ui, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
        segmented(ui, &params.mode, &VOICE_MODES, col::E2, 62.0);
        ui.horizontal_top(|ui| {
            knob(&params.glide, "GLIDE", 42.0, col::E2).fmt(|v| if v <= 0.0005 { "Off".into() } else { format!("{:.0} ms", v * 1000.0) }).show(ui, &params, &shared);
            knob(&params.bend, "BEND", 42.0, col::E2).step(1.0).fmt(|v| format!("±{v:.0} st")).show(ui, &params, &shared);
        });
    });
}

fn keys_module(app: &mut App, ui: &mut Ui) {
    let held = app.shared.held_notes();
    let params = app.params.clone();
    let mut events = vec![];
    let mut bend = app.pitch_wheel;
    let mut wheel = params.wheel.get();
    let scope = app.analysis.scope(400);
    Module::new("").margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.add(Wheel::pitch(&mut bend).size(Vec2::new(28.0, 116.0)).accent(col::E1));
            if ui.add(Wheel::modulation(&mut wheel).size(Vec2::new(28.0, 116.0)).accent(col::MOD)).changed() {
                let _ = params.wheel.set(wheel);
            }
            ui.add_space(4.0);
            let (_, ev) = Keyboard::new(36..=96).held(&held).key_width(24.0).height(134.0).highlight_color(col::E1).show(ui);
            events = ev;
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.add(Scope::new(&scope).bars(false).tint(col::E2).size(Vec2::new(ui.available_width().min(230.0), 104.0)));
                crug::caption(ui, "OUTPUT");
            });
        });
    });
    for e in events {
        match e {
            NoteEvent::On { note, velocity } => app.audio.note_on(note, (velocity * 127.0) as u8),
            NoteEvent::Off { note } => app.audio.note_off(note),
        }
    }
    if (bend - app.pitch_wheel).abs() > 1e-4 {
        app.pitch_wheel = bend;
        app.audio.pitch_bend(bend);
    }
}

// ===========================================================================
// MOD
// ===========================================================================

pub fn mod_page(app: &mut App, ui: &mut Ui) {
    let (params, shared) = (app.params.clone(), app.shared.clone());
    ui.spacing_mut().item_spacing = Vec2::new(12.0, ROW_GAP);
    ui.horizontal_top(|ui| {
        Module::new("MODULATION MATRIX").show(ui, |ui| {
            let mut m: Vec<Vec<f32>> = (0..NS).map(|s| (0..ND).map(|d| params.amount(s, d).get()).collect()).collect();
            let before = m.clone();
            ui.add(ModMatrix::new(&mut m, &SOURCES, &DESTS).cell_size(Vec2::new(62.0, 24.0)).accent(col::MOD));
            for s in 0..NS {
                for d in 0..ND {
                    if m[s][d] != before[s][d] {
                        let _ = params.amount(s, d).set(m[s][d]);
                    }
                }
            }
            ui.label(egui::RichText::new("Drag a cell up/down to set the amount · Shift for fine · double-click to clear · right-click any knob on the SYNTH page to modulate it").small().weak());
        });
        ui.vertical(|ui| {
            Module::new("SOURCES").show(ui, |ui| {
                ui.set_min_width(250.0);
                let live = shared.is_live();
                ui.spacing_mut().item_spacing.y = 9.0;
                for (s, name) in SOURCES.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add_sized([46.0, 16.0], egui::Label::new(egui::RichText::new(*name).small()));
                        let v = if live { shared.source(s) } else { 0.0 };
                        let bip = matches!(s, SRC_LFO1 | SRC_LFO2 | SRC_KEY | SRC_RAND);
                        let level = if bip { (v + 1.0) * 0.5 } else { v };
                        let c = if s >= SRC_MACRO { col::MACRO } else { col::MOD };
                        ui.add(Meter::new(level).horizontal().size(Vec2::new(170.0, 9.0)).colors([(0.0, c), (0.8, c), (1.0, Color32::WHITE)]));
                    });
                }
            });
        });
    });
    ui.horizontal_top(|ui| {
        for e in 0..2 {
            Module::new(if e == 0 { "ENV 2" } else { "ENV 3" }).id_salt(("menv", e)).show(ui, |ui| {
                envelope(ui, &params.env[e], Vec2::new(280.0, 104.0), col::MOD);
            });
        }
        for l in 0..2 {
            let lp = &params.lfo[l];
            Module::new(if l == 0 { "LFO 1" } else { "LFO 2" }).id_salt(("mlfo", l)).show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    let shape = idx(&lp.shape).min(5);
                    ui.add(LfoDisplay::new(LfoShape::ALL[shape], app.time * lp.rate.get()).size(Vec2::new(170.0, 72.0)).accent(col::MOD));
                    knob(&lp.rate, "RATE", 42.0, col::MOD).log().show(ui, &params, &shared);
                });
                segmented(ui, &lp.shape, &LFO_SHAPES, col::MOD, 37.0);
            });
        }
    });
    keys_module(app, ui);
}

// ===========================================================================
// FX
// ===========================================================================

pub fn fx_page(app: &mut App, ui: &mut Ui) {
    let (params, shared) = (app.params.clone(), app.shared.clone());
    ui.spacing_mut().item_spacing = Vec2::new(12.0, ROW_GAP);
    let fxk = |slot: usize, key: &str| params.fx_param(slot, key).cloned();
    ui.horizontal_top(|ui| {
        let spec: [(usize, FxKnobs); 5] = [
            (0, &[("drive", "DRIVE", false), ("mix", "MIX", false)]),
            (1, &[("rate_hz", "RATE", true), ("depth_ms", "DEPTH", false), ("mix", "MIX", false)]),
            (2, &[("rate_hz", "RATE", true), ("depth", "DEPTH", false), ("feedback", "FEEDBACK", false), ("mix", "MIX", false)]),
            (3, &[("time_ms", "TIME", true), ("feedback", "FEEDBACK", false), ("tone", "TONE", false), ("spread", "PING-PONG", false), ("mix", "MIX", false)]),
            (4, &[("rt60", "DECAY", true), ("damping_hz", "DAMPING", true), ("predelay_ms", "PREDELAY", false), ("diffusion", "DIFFUSION", false), ("modulation", "MOD", false), ("mix", "MIX", false)]),
        ];
        for (slot, knobs) in spec {
            Module::new(FX_NAMES[slot]).id_salt(("fx", slot)).min_size(Vec2::new(269.0, 236.0)).header(|ui| {
                power(ui, &params.fx_on[slot], col::FX);
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 6.0);
                let on = params.fx_on[slot].get() > 0.5;
                let accent = if on { col::FX } else { Color32::from_gray(120) };
                let cols = 3;
                egui::Grid::new(("fxgrid", slot)).spacing([10.0, 6.0]).show(ui, |ui| {
                    for (i, (key, label, log)) in knobs.iter().enumerate() {
                        if let Some(p) = fxk(slot, key) {
                            let mut k = knob(&p, label, 52.0, accent);
                            if *log {
                                k = k.log();
                            }
                            if *key == "drive" {
                                k = k.fmt(|v| format!("{v:.1}x"));
                            }
                            if *key == "rt60" {
                                k = k.fmt(|v| format!("{v:.1} s"));
                            }
                            k.show(ui, &params, &shared);
                        }
                        if (i + 1) % cols == 0 {
                            ui.end_row();
                        }
                    }
                });
            });
        }
    });
    let pairs = app.analysis.pairs(1024);
    ui.horizontal_top(|ui| {
        Module::new("OUTPUT").show(ui, |ui| {
            ui.horizontal_top(|ui| {
                let spec = app.analysis.spectrum.clone();
                ui.add(crug::Analyzer::new().size(Vec2::new(870.0, 280.0)).freq_range(20.0, 20_000.0).grid(&[50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10_000.0]).spectrum(&spec).title("TERRANOS").radius(16.0));
                ui.add(Goniometer::new(&pairs).size(280.0).tint(col::E2));
                ui.vertical(|ui| {
                    let a = &app.analysis;
                    ui.horizontal(|ui| {
                        ui.add(Meter::new(a.peak[0]).peak(a.hold[0]).size(Vec2::new(12.0, 252.0)).segments(46));
                        ui.add(Meter::new(a.peak[1]).peak(a.hold[1]).size(Vec2::new(12.0, 252.0)).segments(46));
                    });
                    crug::caption(ui, "L    R");
                });
                knob(&params.volume, "VOLUME", 64.0, Color32::from_gray(230)).show(ui, &params, &shared);
            });
        });
    });
    keys_module(app, ui);
}
