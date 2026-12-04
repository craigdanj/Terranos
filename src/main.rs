//! Terranos — a polyphonic wavetable synthesizer.
//! Audio: Soniclaw. UI: crug.

// Index loops over fixed voice/oscillator arrays read more clearly in DSP code.
#![allow(clippy::needless_range_loop)]

mod audio;
mod dsp;
mod params;
mod presets;
mod render;
mod ui;
mod wavetables;

use std::sync::Arc;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1).cloned());
    if args.iter().any(|a| a == "--list-devices") {
        for (i, n) in audio::Audio::output_devices().iter().enumerate() {
            println!("Audio {i}: {n}");
        }
        for (i, n) in audio::Audio::midi_ports().iter().enumerate() {
            println!("MIDI {i}: {n}");
        }
        return Ok(());
    }
    let bank = Arc::new(wavetables::factory_bank()?);
    let params = Arc::new(params::Params::new(bank.tables.len())?);
    if let Some(path) = arg("--render") {
        return render::render_to_file(&path, arg("--preset").as_deref(), &params, &bank);
    }
    ui::run(ui::Options {
        params,
        bank,
        device: arg("--device").and_then(|s| s.parse().ok()),
        midi: arg("--midi").and_then(|s| s.parse().ok()),
        no_audio: args.iter().any(|a| a == "--no-audio"),
        screenshot: arg("--screenshot"),
        page: arg("--page"),
        preset: arg("--preset"),
        demo: args.iter().any(|a| a == "--demo"),
    })
}
