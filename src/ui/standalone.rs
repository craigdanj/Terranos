//! The desktop app: an eframe window around [`App`], with audio devices and MIDI.

use super::settings::{self, Settings};
use super::{install_theme, App, Host};
use crate::audio::Audio;
use crate::dsp::shared::Shared;
use crate::dsp::TapConsumer;
use crate::params::Params;
use crate::wavetables::Bank;
use std::sync::Arc;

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
    /// Problems loading imported wavetables, shown once at start-up.
    pub notes: Vec<String>,
}

/// Device-backed host with the Audio & MIDI settings window.
struct DeviceHost {
    audio: Audio,
    devices: Vec<String>,
    midi_ports: Vec<String>,
    /// The output and MIDI input the user chose, by name. Kept even while that
    /// device is unplugged, so it's used again next time it's there.
    wanted_output: Option<String>,
    wanted_midi: Option<String>,
}

impl Host for DeviceHost {
    fn note_on(&mut self, note: u8, velocity: u8) {
        self.audio.note_on(note, velocity);
    }
    fn note_off(&mut self, note: u8) {
        self.audio.note_off(note);
    }
    fn pitch_bend(&mut self, value: f32) {
        self.audio.pitch_bend(value);
    }
    fn panic(&mut self) {
        self.audio.panic();
    }
    fn tap(&mut self) -> Option<&mut TapConsumer> {
        self.audio.tap.as_mut()
    }
    fn sample_rate(&self) -> f64 {
        self.audio.sample_rate
    }
    fn set_bank(&mut self, bank: Arc<Bank>) {
        self.audio.set_bank(bank);
    }
    fn has_settings(&self) -> bool {
        true
    }
    fn device_names(&self) -> (Option<String>, Option<String>) {
        (self.wanted_output.clone(), self.wanted_midi.clone())
    }
    fn settings_ui(&mut self, ui: &mut egui::Ui) -> Option<String> {
        let mut message = None;
        let audio = &mut self.audio;
        ui.label(egui::RichText::new(&audio.status).weak());
        ui.add_space(6.0);
        let current = audio
            .device
            .and_then(|i| self.devices.get(i).cloned())
            .unwrap_or_else(|| "System default".into());
        let mut pick: Option<Option<usize>> = None;
        egui::ComboBox::from_label("Output")
            .selected_text(current)
            .width(260.0)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(audio.device.is_none(), "System default")
                    .clicked()
                {
                    pick = Some(None);
                }
                for (i, d) in self.devices.iter().enumerate() {
                    if ui.selectable_label(audio.device == Some(i), d).clicked() {
                        pick = Some(Some(i));
                    }
                }
            });
        if let Some(d) = pick {
            self.wanted_output = d.and_then(|i| self.devices.get(i).cloned());
            audio.start(d, true);
        }
        let midi_name = audio
            .midi_port
            .and_then(|i| self.midi_ports.get(i).cloned())
            .unwrap_or_else(|| "None".into());
        let mut mpick: Option<Option<usize>> = None;
        egui::ComboBox::from_label("MIDI input")
            .selected_text(midi_name)
            .width(260.0)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(audio.midi_port.is_none(), "None")
                    .clicked()
                {
                    mpick = Some(None);
                }
                for (i, d) in self.midi_ports.iter().enumerate() {
                    if ui.selectable_label(audio.midi_port == Some(i), d).clicked() {
                        mpick = Some(Some(i));
                    }
                }
            });
        if let Some(m) = mpick {
            self.wanted_midi = m.and_then(|i| self.midi_ports.get(i).cloned());
            message = Some(match audio.connect_midi(m) {
                Ok(()) => "MIDI connected".into(),
                Err(e) => format!("MIDI: {e}"),
            });
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Restart audio").clicked() {
                audio.start(audio.device, true);
            }
            if ui.button("Refresh devices").clicked() {
                self.devices = Audio::output_devices();
                self.midi_ports = Audio::midi_ports();
            }
            if ui.button("Panic (all notes off)").clicked() {
                audio.panic();
            }
        });
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(
                "Computer keys: A W S E D F T G Y H U J K O L P ;   ·   Z / X = octave",
            )
            .weak(),
        );
        message
    }
}

struct Window {
    app: App,
    screenshot: Option<String>,
    /// Remember settings (off for screenshot runs, so they don't touch yours).
    remember: bool,
    /// Settings as last written.
    saved: Settings,
    /// When the settings started differing from `saved` (seconds).
    dirty_since: Option<f64>,
    /// For saving on exit.
    ctx: Option<egui::Context>,
}

pub fn run(o: Options) -> Result<(), Box<dyn std::error::Error>> {
    let remember = o.screenshot.is_none();
    let saved = if remember { Settings::load_from(&settings::path()) } else { Settings::default() };
    let shared = Arc::new(Shared::default());
    crate::presets::import_midi_map(&o.params, &shared, &saved.midi_map);
    let devices = Audio::output_devices();
    let midi_ports = Audio::midi_ports();
    let mut notes = o.notes.clone();
    // command-line choices win; otherwise use the saved devices if they're still there
    let device = o.device.or_else(|| settings::find(&devices, &saved.output));
    if o.device.is_none() && saved.output.is_some() && device.is_none() {
        notes.push(format!("Saved output \"{}\" isn't connected; using the system default", saved.output.as_deref().unwrap_or("")));
    }
    let midi = o.midi.or_else(|| settings::find(&midi_ports, &saved.midi_input));
    if o.midi.is_none() && saved.midi_input.is_some() && midi.is_none() {
        notes.push(format!("Saved MIDI input \"{}\" isn't connected", saved.midi_input.as_deref().unwrap_or("")));
    }
    let preset = o.preset.clone().or_else(|| saved.preset.clone());
    let mut audio = Audio::new(o.params.clone(), o.bank.clone(), shared.clone());
    audio.start(device, !o.no_audio);
    if midi.is_some() {
        if let Err(e) = audio.connect_midi(midi) {
            notes.push(format!("MIDI: {e}"));
        }
    }
    // remember what was asked for: a command-line choice, else the saved name
    let wanted_output = match o.device {
        Some(i) => devices.get(i).cloned(),
        None => saved.output.clone(),
    };
    let wanted_midi = match o.midi {
        Some(i) => midi_ports.get(i).cloned(),
        None => saved.midi_input.clone(),
    };
    let host = DeviceHost { audio, devices, midi_ports, wanted_output, wanted_midi };
    let mut app = App::new(o.params, o.bank, shared, Box::new(host), preset.as_deref(), true, o.page.as_deref());
    app.message = notes.join("; ");
    app.demo = o.demo;
    let size = saved.window.filter(|_| remember).map(|[w, h]| [w.max(1280.0), h.max(860.0)]).unwrap_or([super::WIDTH, super::HEIGHT]);
    let win = Window { app, screenshot: o.screenshot, remember, saved, dirty_since: None, ctx: None };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(size)
            .with_min_inner_size([1280.0, 860.0])
            .with_title("Terranos")
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "Terranos",
        options,
        Box::new(|cc| {
            install_theme(&cc.egui_ctx);
            Ok(Box::new(win))
        }),
    )?;
    Ok(())
}

impl Window {
    /// The settings as they are right now.
    fn current(&self, ctx: &egui::Context) -> Settings {
        let (output, midi_input) = self.app.host.device_names();
        let window = ctx.input(|i| i.viewport().inner_rect).map(|r| [r.width().round(), r.height().round()]).or(self.saved.window);
        Settings {
            output,
            midi_input,
            preset: Some(self.app.preset_name().to_string()).filter(|p| !p.is_empty()),
            window,
            midi_map: crate::presets::export_midi_map(&self.app.params, &self.app.shared),
        }
    }

    /// Save once changes have been stable for a second (or right away with `now`).
    fn remember(&mut self, ctx: &egui::Context, now: bool) {
        if !self.remember {
            return;
        }
        let cur = self.current(ctx);
        if cur == self.saved {
            self.dirty_since = None;
            return;
        }
        let t = ctx.input(|i| i.time);
        let since = *self.dirty_since.get_or_insert(t);
        if now || t - since > 1.0 {
            match cur.save_to(&settings::path()) {
                Ok(()) => self.saved = cur,
                Err(e) => self.app.message = format!("Couldn't save settings: {e}"),
            }
            self.dirty_since = None;
        }
    }
}

impl eframe::App for Window {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(ctx) = self.ctx.clone() {
            self.remember(&ctx, true);
        }
    }

    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.app.show(root);
        let ctx = root.ctx().clone();
        self.remember(&ctx, false);
        self.ctx = Some(ctx);
        if let Some(path) = &self.screenshot {
            if self.app.frame == 45 {
                let path = path.clone();
                root.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Screenshot(
                        egui::ScreenshotCallback::new(move |img| {
                            let [w, h] = img.resolution();
                            let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
                            for px in img.pixels() {
                                out.extend_from_slice(&[px.r(), px.g(), px.b()]);
                            }
                            let _ = std::fs::write(&path, out);
                            std::process::exit(0);
                        }),
                    ));
            }
        }
    }
}
