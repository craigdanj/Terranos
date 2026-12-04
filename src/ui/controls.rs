//! crug widgets bound to Soniclaw parameters.
//!
//! crug controls edit plain `f32`s; these helpers read the atomic parameter,
//! show the widget and write back only when the user changed it.

use crate::dsp::shared::Shared;
use crate::params::*;
use crug::prelude::*;
use eframe::egui::{self, Color32, Response, Ui};

/// Sources whose output is 0..=1 (the rest are bipolar −1..=1).
fn unipolar(src: usize) -> bool {
    !matches!(src, SRC_LFO1 | SRC_LFO2 | SRC_KEY | SRC_RAND)
}

/// Builder for a parameter knob.
pub struct PKnob<'a> {
    p: &'a P,
    label: &'a str,
    d: f32,
    accent: Color32,
    log: bool,
    bipolar: bool,
    dest: Option<usize>,
    ticks: u16,
    step: Option<f32>,
    fmt: Option<Box<dyn Fn(f32) -> String + 'a>>,
}

pub fn knob<'a>(p: &'a P, label: &'a str, d: f32, accent: Color32) -> PKnob<'a> {
    PKnob { p, label, d, accent, log: false, bipolar: false, dest: None, ticks: 0, step: None, fmt: None }
}

impl<'a> PKnob<'a> {
    pub fn log(mut self) -> Self {
        self.log = true;
        self
    }
    pub fn bipolar(mut self) -> Self {
        self.bipolar = true;
        self
    }
    /// Show modulation for this matrix destination and offer the modulation menu.
    pub fn dest(mut self, d: usize) -> Self {
        self.dest = Some(d);
        self
    }
    pub fn ticks(mut self, n: u16) -> Self {
        self.ticks = n;
        self
    }
    pub fn step(mut self, s: f32) -> Self {
        self.step = Some(s);
        self
    }
    pub fn fmt(mut self, f: impl Fn(f32) -> String + 'a) -> Self {
        self.fmt = Some(Box::new(f));
        self
    }

    pub fn show(self, ui: &mut Ui, params: &Params, shared: &Shared) -> Response {
        let info = self.p.info();
        let (min, max) = (info.min, info.max);
        let mut v = self.p.get();
        let v0 = v;
        let mut k = Knob::new(&mut v, min..=max).diameter(self.d).label(self.label).accent(self.accent).default_value(info.default);
        if self.log {
            k = k.logarithmic();
        }
        if self.bipolar {
            k = k.bipolar().arc(true);
        }
        if self.ticks > 0 {
            k = k.ticks(self.ticks);
        }
        if let Some(s) = self.step {
            k = k.step(s);
        }
        let unit = info.unit;
        k = match self.fmt {
            Some(f) => k.formatter(f),
            None => k.formatter(move |x| fmt_value(x, unit)),
        };
        if let Some(d) = self.dest {
            // normalised knob units per unit of the destination's scaled offset
            let per = if self.log { 1.0 / (max / min).log2() } else { 1.0 / (max - min) };
            let (mut lo, mut hi) = (0.0f32, 0.0f32);
            for s in 0..NS {
                let a = params.amount(s, d).get() * DEST_SCALE[d] * per;
                if a == 0.0 {
                    continue;
                }
                if unipolar(s) {
                    lo += a.min(0.0);
                    hi += a.max(0.0);
                } else {
                    lo -= a.abs();
                    hi += a.abs();
                }
            }
            if lo != 0.0 || hi != 0.0 {
                k = k.modulation(lo, hi);
                if shared.is_live() {
                    let base = if self.log { (v0 / min).ln() / (max / min).ln() } else { (v0 - min) / (max - min) };
                    k = k.mod_live((base + shared.dest(d) * per).clamp(0.0, 1.0));
                }
            }
        }
        let r = ui.add(k);
        if r.changed() {
            let _ = self.p.set(v);
        }
        if let Some(d) = self.dest {
            mod_menu(&r, params, d, self.label);
            r.on_hover_text("Right-click to modulate")
        } else {
            r
        }
    }
}

/// Right-click menu: a slider per modulation source for destination `d`.
pub fn mod_menu(r: &Response, params: &Params, d: usize, name: &str) {
    r.context_menu(|ui| {
        ui.set_min_width(240.0);
        ui.label(egui::RichText::new(format!("Modulate {name}  ({})", DESTS[d])).strong());
        ui.separator();
        for (s, src) in SOURCES.iter().enumerate() {
            let p = params.amount(s, d);
            let mut a = p.get();
            ui.horizontal(|ui| {
                ui.add_sized([48.0, 18.0], egui::Label::new(*src));
                if ui.add(egui::Slider::new(&mut a, -1.0..=1.0).show_value(true).fixed_decimals(2)).changed() {
                    let _ = p.set(a);
                }
            });
        }
        if ui.button("Clear all").clicked() {
            for s in 0..NS {
                let _ = params.amount(s, d).set(0.0);
            }
        }
    });
}

pub fn fmt_value(x: f32, unit: &str) -> String {
    match unit {
        "Hz" => crug::format_hz(x),
        "s" => {
            if x < 1.0 {
                format!("{:.0} ms", x * 1000.0)
            } else {
                format!("{x:.2} s")
            }
        }
        "ms" => format!("{x:.0} ms"),
        "st" => format!("{x:+.0} st"),
        "ct" => format!("{x:+.0} ct"),
        _ => format!("{:.0}%", x * 100.0),
    }
}

/// Segmented switch bound to an enum parameter.
pub fn segmented(ui: &mut Ui, p: &P, options: &[&str], accent: Color32, seg_w: f32) -> Response {
    let mut i = idx(p).min(options.len() - 1);
    let r = ui.add(Segmented::new(&mut i, options).accent(accent).segment_width(seg_w).height(28.0));
    if r.changed() {
        let _ = p.set(i as f32);
    }
    r
}

/// Round power-style toggle bound to a 0/1 parameter.
pub fn power(ui: &mut Ui, p: &P, accent: Color32) -> Response {
    let mut on = p.get() > 0.5;
    let r = ui.add(IconButton::toggle(&mut on, Icon::Power).accent(accent).diameter(28.0));
    if r.changed() {
        let _ = p.set(on as u8 as f32);
    }
    r
}

/// Slide switch bound to a 0/1 parameter.
pub fn switch(ui: &mut Ui, p: &P, accent: Color32) -> Response {
    let mut on = p.get() > 0.5;
    let r = ui.add(Switch::new(&mut on).accent(accent));
    if r.changed() {
        let _ = p.set(on as u8 as f32);
    }
    r
}

/// crug envelope editor bound to four parameters.
pub fn envelope(ui: &mut Ui, e: &EnvParams, size: eframe::egui::Vec2, accent: Color32) -> Response {
    let mut adsr = crug::Adsr { attack: e.a.get(), decay: e.d.get(), sustain: e.s.get(), release: e.r.get() };
    let r = ui.add(EnvelopeEditor::new(&mut adsr).max_time(8.0).size(size).accent(accent));
    if r.changed() {
        let _ = e.a.set(adsr.attack.clamp(0.001, 8.0));
        let _ = e.d.set(adsr.decay.clamp(0.001, 8.0));
        let _ = e.s.set(adsr.sustain.clamp(0.0, 1.0));
        let _ = e.r.set(adsr.release.clamp(0.001, 8.0));
    }
    r
}
