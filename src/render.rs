//! Offline rendering (no audio hardware): `terranos --render out.wav [preset]`.

use crate::dsp::{build_engine, shared::Shared};
use crate::params::Params;
use crate::presets;
use crate::wavetables::Bank;
use soniclaw::core::{Event, MidiMessage, ProcessSpec};
use std::sync::Arc;

/// Render a short phrase with the given preset; returns interleaved stereo.
pub fn render_phrase(params: &Arc<Params>, bank: &Arc<Bank>, seconds: f32) -> Result<Vec<f32>, Box<dyn std::error::Error>> {
    let shared = Arc::new(Shared::default());
    let mut engine = build_engine(params, bank, &shared, None)?;
    let sr = 48_000.0;
    engine.prepare(ProcessSpec { sample_rate: sr, max_block_frames: 256, channels: 2 })?;
    let total = (seconds * sr as f32) as usize;
    // a i-vi-IV-V style phrase: chord + melody notes, (start s, len s, note)
    let mut notes: Vec<(f32, f32, u8)> = vec![];
    let chords: [[u8; 3]; 4] = [[57, 60, 64], [53, 57, 60], [48, 52, 55], [55, 59, 62]];
    let bar = seconds / 4.5;
    for (i, c) in chords.iter().enumerate() {
        for n in c {
            notes.push((i as f32 * bar, bar * 0.9, *n));
        }
        notes.push((i as f32 * bar + bar * 0.5, bar * 0.4, c[2] + 12));
    }
    let mut events: Vec<(usize, MidiMessage)> = vec![];
    for (s, l, n) in notes {
        let a = (s * sr as f32) as usize;
        let b = ((s + l) * sr as f32) as usize;
        events.push((a, MidiMessage::NoteOn { channel: 0, note: n, velocity: 100 }));
        events.push((b.min(total - 1), MidiMessage::NoteOff { channel: 0, note: n, velocity: 0 }));
    }
    events.sort_by_key(|e| e.0);
    let mut out = vec![0.0f32; total * 2];
    let mut ei = 0;
    let mut pos = 0;
    let mut evs = Vec::with_capacity(64);
    while pos < total {
        let n = 256.min(total - pos);
        evs.clear();
        while ei < events.len() && events[ei].0 < pos + n {
            evs.push(Event { frame: events[ei].0.saturating_sub(pos), message: events[ei].1 });
            ei += 1;
        }
        engine.process(&mut out[pos * 2..(pos + n) * 2], &evs)?;
        pos += n;
    }
    Ok(out)
}

pub fn render_to_file(path: &str, preset_name: Option<&str>, params: &Arc<Params>, bank: &Arc<Bank>) -> Result<(), Box<dyn std::error::Error>> {
    let all = presets::factory();
    let preset = match preset_name {
        Some(n) => all.iter().find(|p| p.name.eq_ignore_ascii_case(n)).ok_or_else(|| format!("unknown preset {n:?}"))?,
        None => &all[1],
    };
    presets::apply(params, preset);
    let audio = render_phrase(params, bank, 9.0)?;
    soniclaw::io::write_wav(path, 48_000, 2, &audio)?;
    let peak = audio.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    println!("Rendered {:?} to {path} ({:.1} s, peak {:.2})", preset.name, audio.len() as f32 / 96_000.0, peak);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wavetables::factory_bank;

    #[test]
    fn every_factory_preset_renders_cleanly() {
        let bank = Arc::new(factory_bank().unwrap());
        let params = Arc::new(Params::new(bank.tables.len()).unwrap());
        for p in presets::factory() {
            presets::apply(&params, &p);
            let audio = render_phrase(&params, &bank, 2.5).unwrap();
            assert!(audio.iter().all(|x| x.is_finite()), "{} produced non-finite audio", p.name);
            let peak = audio.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            let rms = (audio.iter().map(|x| x * x).sum::<f32>() / audio.len() as f32).sqrt();
            assert!(peak > 0.02, "{} is silent (peak {peak})", p.name);
            assert!(peak <= 1.0, "{} exceeds full scale (peak {peak})", p.name);
            assert!(rms > 0.003, "{} too quiet (rms {rms})", p.name);
        }
    }

    #[test]
    fn modulation_matrix_changes_output() {
        let bank = Arc::new(factory_bank().unwrap());
        let params = Arc::new(Params::new(bank.tables.len()).unwrap());
        params.eng[0].table.set(1.0).unwrap();
        let a = render_phrase(&params, &bank, 1.0).unwrap();
        params.amount(crate::params::SRC_LFO1, crate::params::D_POS[0]).set(1.0).unwrap();
        params.lfo[0].rate.set(3.0).unwrap();
        let b = render_phrase(&params, &bank, 1.0).unwrap();
        let diff: f32 = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).sum();
        assert!(diff > 1.0);
    }
}
