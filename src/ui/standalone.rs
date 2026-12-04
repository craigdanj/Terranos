//! The desktop app: an eframe window around [`App`], with audio devices and MIDI.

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
}

pub fn run(o: Options) -> Result<(), Box<dyn std::error::Error>> {
    let shared = Arc::new(Shared::default());
    let mut audio = Audio::new(o.params.clone(), o.bank.clone(), shared.clone());
    audio.start(o.device, !o.no_audio);
    let mut message = o.notes.join("; ");
    if o.midi.is_some() {
        if let Err(e) = audio.connect_midi(o.midi) {
            message = format!("MIDI: {e}");
        }
    }
    let host = DeviceHost {
        audio,
        devices: Audio::output_devices(),
        midi_ports: Audio::midi_ports(),
    };
    let mut app = App::new(
        o.params,
        o.bank,
        shared,
        Box::new(host),
        o.preset.as_deref(),
        true,
        o.page.as_deref(),
    );
    app.message = message;
    app.demo = o.demo;
    let win = Window {
        app,
        screenshot: o.screenshot,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([super::WIDTH, super::HEIGHT])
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

impl eframe::App for Window {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.app.show(root);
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
