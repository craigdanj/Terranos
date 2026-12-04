//! Terranos's interface, built with crug on eframe/egui.

mod analysis;
mod controls;
mod pages;

use crate::audio::Audio;
use crate::dsp::shared::Shared;
use crate::params::Params;
use crate::presets::{self, Preset};
use crate::wavetables::Bank;
use analysis::Analysis;
use crug::prelude::*;
use eframe::egui::{self, Align, Key, Layout, Vec2};
use std::sync::Arc;
use std::time::Instant;

pub struct Options {
    pub params: Arc<Params>,
    pub bank: Arc<Bank>,
    pub device: Option<usize>,
    pub midi: Option<usize>,
    pub no_audio: bool,
    pub screenshot: Option<String>,
    pub page: Option<String>,
    pub preset: Option<String>,
    pub demo: bool,
}

/// Section colours.
pub mod col {
    use eframe::egui::Color32;
    pub const E1: Color32 = Color32::from_rgb(255, 150, 70);
    pub const E2: Color32 = Color32::from_rgb(70, 205, 210);
    pub const FILTER: Color32 = Color32::from_rgb(170, 120, 255);
    pub const MOD: Color32 = Color32::from_rgb(240, 110, 190);
    pub const AMP: Color32 = Color32::from_rgb(110, 220, 140);
    pub const FX: Color32 = Color32::from_rgb(110, 150, 255);
    pub const MACRO: Color32 = Color32::from_rgb(255, 205, 90);
}

const PAGES: [&str; 3] = ["SYNTH", "MOD", "FX"];

/// Computer-keyboard piano: two rows, starting at C.
const KEYMAP: [(Key, i32); 17] = [
    (Key::A, 0),
    (Key::W, 1),
    (Key::S, 2),
    (Key::E, 3),
    (Key::D, 4),
    (Key::F, 5),
    (Key::T, 6),
    (Key::G, 7),
    (Key::Y, 8),
    (Key::H, 9),
    (Key::U, 10),
    (Key::J, 11),
    (Key::K, 12),
    (Key::O, 13),
    (Key::L, 14),
    (Key::P, 15),
    (Key::Semicolon, 16),
];

pub struct App {
    pub params: Arc<Params>,
    pub bank: Arc<Bank>,
    pub shared: Arc<Shared>,
    pub audio: Audio,
    pub analysis: Analysis,
    pub table_names: Vec<&'static str>,
    pub page: usize,
    pub mod_tab: usize,
    presets: Vec<Preset>,
    preset: usize,
    show_settings: bool,
    show_save: bool,
    show_browser: bool,
    save_name: String,
    message: String,
    devices: Vec<String>,
    midi_ports: Vec<String>,
    keys_down: [bool; KEYMAP.len()],
    octave: i32,
    pub pitch_wheel: f32,
    screenshot: Option<String>,
    frame: u64,
    demo: bool,
    started: Instant,
    pub time: f32,
}

pub fn run(o: Options) -> Result<(), Box<dyn std::error::Error>> {
    let shared = Arc::new(Shared::default());
    let mut audio = Audio::new(o.params.clone(), o.bank.clone(), shared.clone());
    audio.start(o.device, !o.no_audio);
    let mut message = String::new();
    if o.midi.is_some() {
        if let Err(e) = audio.connect_midi(o.midi) {
            message = format!("MIDI: {e}");
        }
    }
    let mut presets = presets::factory();
    presets.extend(presets::load_dir(&presets::user_dir()));
    let mut preset = 0;
    if let Some(name) = &o.preset {
        if let Some(i) = presets.iter().position(|p| p.name.eq_ignore_ascii_case(name)) {
            preset = i;
        }
    }
    presets::apply(&o.params, &presets[preset]);
    let page = match o.page.as_deref() {
        Some("mod") => 1,
        Some("fx") => 2,
        _ => 0,
    };
    let app = App {
        table_names: o.bank.names(),
        params: o.params,
        bank: o.bank,
        shared,
        audio,
        analysis: Analysis::default(),
        page,
        mod_tab: 0,
        presets,
        preset,
        show_settings: false,
        show_save: false,
        show_browser: false,
        save_name: String::new(),
        message,
        devices: Audio::output_devices(),
        midi_ports: Audio::midi_ports(),
        keys_down: [false; KEYMAP.len()],
        octave: 4,
        pitch_wheel: 0.0,
        screenshot: o.screenshot,
        frame: 0,
        demo: o.demo,
        started: Instant::now(),
        time: 0.0,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1440.0, 960.0]).with_min_inner_size([1280.0, 860.0]).with_title("Terranos"),
        ..Default::default()
    };
    eframe::run_native(
        "Terranos",
        options,
        Box::new(|cc| {
            let theme = Theme::skeuomorphic().with_palette(Palette::graphite());
            theme.apply_to_egui(&cc.egui_ctx);
            crug::set_theme(&cc.egui_ctx, theme);
            Ok(Box::new(app))
        }),
    )?;
    Ok(())
}

impl App {
    fn load_preset(&mut self, i: usize) {
        if let Some(p) = self.presets.get(i) {
            self.audio.panic();
            presets::apply(&self.params, p);
            self.preset = i;
            self.message = format!("Loaded {}", p.name);
        }
    }

    fn computer_keys(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let (down, oct_dn, oct_up): (Vec<bool>, bool, bool) =
            ctx.input(|i| (KEYMAP.iter().map(|(k, _)| i.key_down(*k)).collect(), i.key_pressed(Key::Z), i.key_pressed(Key::X)));
        if oct_dn || oct_up {
            self.all_keys_up();
            self.octave = (self.octave + if oct_up { 1 } else { -1 }).clamp(0, 8);
        }
        for (i, d) in down.into_iter().enumerate() {
            if d != self.keys_down[i] {
                let note = ((self.octave + 1) * 12 + KEYMAP[i].1).clamp(0, 127) as u8;
                if d {
                    self.audio.note_on(note, 100);
                } else {
                    self.audio.note_off(note);
                }
                self.keys_down[i] = d;
            }
        }
    }

    fn all_keys_up(&mut self) {
        for i in 0..KEYMAP.len() {
            if self.keys_down[i] {
                let note = ((self.octave + 1) * 12 + KEYMAP[i].1).clamp(0, 127) as u8;
                self.audio.note_off(note);
                self.keys_down[i] = false;
            }
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let theme = crug::theme(ui.ctx());
        ui.horizontal(|ui| {
            ui.set_height(40.0);
            // wordmark: TERRAN, an orange O, S
            let font = egui::FontId::proportional(28.0);
            let mut x = ui.cursor().left();
            let y = ui.cursor().center().y + 2.0;
            for (txt, c) in [("TERRAN", theme.palette.text), ("O", col::E1), ("S", theme.palette.text)] {
                let r = crug::paint::engraved_text(ui.painter(), egui::pos2(x, y), egui::Align2::LEFT_CENTER, txt, font.clone(), c, true);
                x = r.right() + 1.0;
            }
            ui.add_space(x - ui.cursor().left() + 22.0);
            let mut page = self.page;
            if ui.add(Segmented::new(&mut page, &PAGES).accent(col::E1).segment_width(84.0).height(32.0)).changed() {
                self.page = page;
            }
            ui.add_space(26.0);
            let name = self.presets.get(self.preset).map(|p| format!("{}   ·   {}", p.name, p.category)).unwrap_or_default();
            match PresetBar::new(&name).width(380.0).show(ui) {
                Some(PresetAction::Next) => self.load_preset((self.preset + 1) % self.presets.len()),
                Some(PresetAction::Previous) => self.load_preset((self.preset + self.presets.len() - 1) % self.presets.len()),
                Some(PresetAction::Save) => {
                    self.save_name = self.presets.get(self.preset).map(|p| p.name.clone()).unwrap_or_default();
                    self.show_save = true;
                }
                Some(PresetAction::Load) | Some(PresetAction::Browse) => self.show_browser = true,
                None => {}
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if ui.add(IconButton::new(Icon::Gear).ghost().diameter(30.0).tooltip("Audio & MIDI settings")).clicked() {
                    self.devices = Audio::output_devices();
                    self.midi_ports = Audio::midi_ports();
                    self.show_settings = !self.show_settings;
                }
                ui.allocate_ui_with_layout(Vec2::new(120.0, 30.0), Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.add_space(6.0);
                    let a = &self.analysis;
                    ui.add(Meter::new(a.peak[0]).peak(a.hold[0]).horizontal().size(Vec2::new(120.0, 7.0)));
                    ui.add(Meter::new(a.peak[1]).peak(a.hold[1]).horizontal().size(Vec2::new(120.0, 7.0)));
                });
                let mut v = self.params.volume.get();
                if ui.add(Knob::new(&mut v, 0.0..=1.0).diameter(30.0).accent(theme.palette.text).default_value(0.8).show_value(false)).changed() {
                    let _ = self.params.volume.set(v);
                }
                crug::caption(ui, "VOLUME");
                ui.add_space(10.0);
                let voices = self.shared.voices();
                ui.add(Led::new(if voices > 0 { 1.0 } else { 0.0 }).color(col::AMP).radius(4.0));
                crug::caption(ui, &format!("{voices:>2} / 16"));
            });
        });
    }

    fn windows(&mut self, ctx: &egui::Context) {
        if self.show_settings {
            let mut open = true;
            egui::Window::new("Audio & MIDI").open(&mut open).resizable(false).collapsible(false).show(ctx, |ui| {
                ui.label(egui::RichText::new(&self.audio.status).weak());
                ui.add_space(6.0);
                let current = self.audio.device.and_then(|i| self.devices.get(i).cloned()).unwrap_or_else(|| "System default".into());
                let mut pick: Option<Option<usize>> = None;
                egui::ComboBox::from_label("Output").selected_text(current).width(260.0).show_ui(ui, |ui| {
                    if ui.selectable_label(self.audio.device.is_none(), "System default").clicked() {
                        pick = Some(None);
                    }
                    for (i, d) in self.devices.iter().enumerate() {
                        if ui.selectable_label(self.audio.device == Some(i), d).clicked() {
                            pick = Some(Some(i));
                        }
                    }
                });
                if let Some(d) = pick {
                    self.audio.start(d, true);
                }
                let midi_name = self.audio.midi_port.and_then(|i| self.midi_ports.get(i).cloned()).unwrap_or_else(|| "None".into());
                let mut mpick: Option<Option<usize>> = None;
                egui::ComboBox::from_label("MIDI input").selected_text(midi_name).width(260.0).show_ui(ui, |ui| {
                    if ui.selectable_label(self.audio.midi_port.is_none(), "None").clicked() {
                        mpick = Some(None);
                    }
                    for (i, d) in self.midi_ports.iter().enumerate() {
                        if ui.selectable_label(self.audio.midi_port == Some(i), d).clicked() {
                            mpick = Some(Some(i));
                        }
                    }
                });
                if let Some(m) = mpick {
                    self.message = match self.audio.connect_midi(m) {
                        Ok(()) => "MIDI connected".into(),
                        Err(e) => format!("MIDI: {e}"),
                    };
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Restart audio").clicked() {
                        self.audio.start(self.audio.device, true);
                    }
                    if ui.button("Refresh devices").clicked() {
                        self.devices = Audio::output_devices();
                        self.midi_ports = Audio::midi_ports();
                    }
                    if ui.button("Panic (all notes off)").clicked() {
                        self.audio.panic();
                    }
                });
                ui.add_space(4.0);
                ui.label(egui::RichText::new("Computer keys: A W S E D F T G Y H U J K O L P ;   ·   Z / X = octave").weak());
            });
            self.show_settings &= open;
        }
        if self.show_save {
            let mut open = true;
            let mut save = false;
            egui::Window::new("Save preset").open(&mut open).resizable(false).collapsible(false).show(ctx, |ui| {
                let r = ui.text_edit_singleline(&mut self.save_name);
                r.request_focus();
                save = ui.button("Save").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
                ui.label(egui::RichText::new(presets::user_dir().display().to_string()).weak().small());
            });
            if save && !self.save_name.trim().is_empty() {
                let p = presets::capture(&self.params, self.save_name.trim());
                match presets::save(&presets::user_dir(), &p) {
                    Ok(path) => {
                        self.message = format!("Saved {}", path.display());
                        self.presets.retain(|x| !(x.category == "User" && x.name == p.name));
                        self.presets.push(p);
                        self.preset = self.presets.len() - 1;
                    }
                    Err(e) => self.message = format!("Save failed: {e}"),
                }
                open = false;
            }
            self.show_save &= open;
        }
        if self.show_browser {
            let mut open = true;
            let mut load = None;
            egui::Window::new("Presets").open(&mut open).default_width(320.0).collapsible(false).show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                    let mut cats: Vec<&str> = self.presets.iter().map(|p| p.category.as_str()).collect();
                    cats.dedup();
                    cats.sort();
                    cats.dedup();
                    for c in cats {
                        ui.label(egui::RichText::new(c.to_uppercase()).color(col::E1).small());
                        for (i, p) in self.presets.iter().enumerate().filter(|(_, p)| p.category == c) {
                            if ui.selectable_label(i == self.preset, &p.name).clicked() {
                                load = Some(i);
                            }
                        }
                        ui.add_space(6.0);
                    }
                });
            });
            if let Some(i) = load {
                self.load_preset(i);
            }
            self.show_browser &= open;
        }
    }

    fn demo_notes(&mut self) {
        // used by --demo / screenshots: hold a chord so modulation and scopes are live
        if self.frame == 2 {
            for n in [57u8, 60, 64, 69] {
                self.audio.note_on(n, 100);
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        self.frame += 1;
        self.time = self.started.elapsed().as_secs_f32();
        let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.1);
        if self.demo {
            self.demo_notes();
        }
        self.analysis.update(self.audio.tap.as_mut(), &self.shared, self.audio.sample_rate, dt);
        self.computer_keys(&ctx);
        let theme = crug::theme(&ctx);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme.palette.background).inner_margin(egui::Margin { left: 22, right: 22, top: 14, bottom: 12 }))
            .show(root, |ui| {
                self.top_bar(ui);
                ui.add_space(10.0);
                match self.page {
                    1 => pages::mod_page(self, ui),
                    2 => pages::fx_page(self, ui),
                    _ => pages::synth_page(self, ui),
                }
                if !self.message.is_empty() {
                    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                        ui.label(egui::RichText::new(&self.message).weak().small());
                    });
                }
            });
        self.windows(&ctx);
        ctx.request_repaint();
        if let Some(path) = &self.screenshot {
            if self.frame == 45 {
                let path = path.clone();
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                    let [w, h] = img.resolution();
                    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
                    for px in img.pixels() {
                        out.extend_from_slice(&[px.r(), px.g(), px.b()]);
                    }
                    let _ = std::fs::write(&path, out);
                    std::process::exit(0);
                })));
            }
        }
    }
}
