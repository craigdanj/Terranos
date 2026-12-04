//! Offline rendering (no audio hardware): `terranos --render out.wav [preset]`.

use crate::dsp::{build_engine, shared::Shared};
use crate::params::Params;
use crate::presets;
use crate::wavetables::Bank;
use soniclaw::core::{Event, MidiMessage, ProcessSpec};
use std::sync::Arc;

/// Render a short phrase with the given preset; returns interleaved stereo.
pub fn render_phrase(
    params: &Arc<Params>,
    bank: &Arc<Bank>,
    seconds: f32,
) -> Result<Vec<f32>, Box<dyn std::error::Error>> {
    let sr = 48_000.0;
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
        events.push((
            a,
            MidiMessage::NoteOn {
                channel: 0,
                note: n,
                velocity: 100,
            },
        ));
        events.push((
            b.min(total - 1),
            MidiMessage::NoteOff {
                channel: 0,
                note: n,
                velocity: 0,
            },
        ));
    }
    events.sort_by_key(|e| e.0);
    render_events(params, bank, &events, total)
}

/// Render `total` frames at 48 kHz with sample-positioned MIDI `events`.
pub fn render_events(
    params: &Arc<Params>,
    bank: &Arc<Bank>,
    events: &[(usize, MidiMessage)],
    total: usize,
) -> Result<Vec<f32>, Box<dyn std::error::Error>> {
    let shared = Arc::new(Shared::default());
    let mut engine = build_engine(params, bank, &shared, None)?;
    engine.prepare(ProcessSpec {
        sample_rate: 48_000.0,
        max_block_frames: 256,
        channels: 2,
    })?;
    let mut out = vec![0.0f32; total * 2];
    let mut ei = 0;
    let mut pos = 0;
    let mut evs = Vec::with_capacity(64);
    while pos < total {
        let n = 256.min(total - pos);
        evs.clear();
        while ei < events.len() && events[ei].0 < pos + n {
            evs.push(Event {
                frame: events[ei].0.saturating_sub(pos),
                message: events[ei].1,
            });
            ei += 1;
        }
        engine.process(&mut out[pos * 2..(pos + n) * 2], &evs)?;
        pos += n;
    }
    Ok(out)
}

pub fn render_to_file(
    path: &str,
    preset_name: Option<&str>,
    params: &Arc<Params>,
    bank: &Arc<Bank>,
) -> Result<(), Box<dyn std::error::Error>> {
    let all = presets::factory();
    let preset = match preset_name {
        Some(n) => all
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(n))
            .ok_or_else(|| format!("unknown preset {n:?}"))?,
        None => &all[1],
    };
    presets::apply(params, preset);
    let audio = render_phrase(params, bank, 9.0)?;
    soniclaw::io::write_wav(path, 48_000, 2, &audio)?;
    let peak = audio.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    println!(
        "Rendered {:?} to {path} ({:.1} s, peak {:.2})",
        preset.name,
        audio.len() as f32 / 96_000.0,
        peak
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::*;
    use crate::wavetables::factory_bank;

    #[test]
    fn every_factory_preset_renders_cleanly() {
        let bank = Arc::new(factory_bank().unwrap());
        let params = Arc::new(Params::new(bank.tables.len()).unwrap());
        for p in presets::factory() {
            presets::apply(&params, &p);
            let audio = render_phrase(&params, &bank, 2.5).unwrap();
            assert!(
                audio.iter().all(|x| x.is_finite()),
                "{} produced non-finite audio",
                p.name
            );
            let peak = audio.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            let rms = (audio.iter().map(|x| x * x).sum::<f32>() / audio.len() as f32).sqrt();
            assert!(peak > 0.02, "{} is silent (peak {peak})", p.name);
            assert!(peak <= 1.0, "{} exceeds full scale (peak {peak})", p.name);
            assert!(rms > 0.003, "{} too quiet (rms {rms})", p.name);
        }
    }

    fn onsets(audio: &[f32]) -> Vec<f32> {
        // 5 ms RMS windows; an onset is a jump from quiet to loud
        let win = 240;
        let env: Vec<f32> = audio
            .chunks(win * 2)
            .map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt())
            .collect();
        let peak = env.iter().cloned().fold(0.0, f32::max);
        let mut out = vec![];
        let mut armed = true;
        for (i, e) in env.iter().enumerate() {
            if armed && *e > peak * 0.5 {
                out.push(i as f32 * win as f32 / 48_000.0);
                armed = false;
            } else if *e < peak * 0.15 {
                armed = true;
            }
        }
        out
    }

    #[test]
    fn arp_plays_sixteenths_in_time() {
        let bank = Arc::new(factory_bank().unwrap());
        let params = Arc::new(Params::new(bank.tables.len()).unwrap());
        for (id, v) in [
            ("arp.on", 1.0),
            ("arp.rate", 12.0),
            ("arp.gate", 0.4),
            ("clock.bpm", 120.0),
            ("amp.a", 0.001),
            ("amp.d", 0.03),
            ("amp.s", 0.0),
            ("amp.r", 0.01),
            ("fx.delay.on", 0.0),
            ("fx.reverb.on", 0.0),
        ] {
            params.by_id(id).unwrap().set(v).unwrap();
        }
        let ev = [
            (
                0,
                MidiMessage::NoteOn {
                    channel: 0,
                    note: 60,
                    velocity: 100,
                },
            ),
            (
                0,
                MidiMessage::NoteOn {
                    channel: 0,
                    note: 64,
                    velocity: 100,
                },
            ),
            (
                47_000,
                MidiMessage::NoteOff {
                    channel: 0,
                    note: 60,
                    velocity: 0,
                },
            ),
            (
                47_000,
                MidiMessage::NoteOff {
                    channel: 0,
                    note: 64,
                    velocity: 0,
                },
            ),
        ];
        let audio = render_events(&params, &bank, &ev, 72_000).unwrap();
        let on = onsets(&audio);
        // 1/16 at 120 BPM = 125 ms; keys held for ~0.98 s -> 8 steps, then silence
        assert_eq!(on.len(), 8, "{on:?}");
        for (i, t) in on.iter().enumerate() {
            assert!((t - i as f32 * 0.125).abs() < 0.008, "step {i} at {t}");
        }
    }

    #[test]
    fn analog_and_fm_engines_sound_different() {
        let bank = Arc::new(factory_bank().unwrap());
        let params = Arc::new(Params::new(bank.tables.len()).unwrap());
        params.fx_on[3].set(0.0).unwrap();
        params.fx_on[4].set(0.0).unwrap();
        params.filt[0].cutoff.set(20_000.0).unwrap();
        let ev = [(
            0,
            MidiMessage::NoteOn {
                channel: 0,
                note: 57,
                velocity: 110,
            },
        )];
        let mut renders = vec![];
        for kind in [ENG_WAVE, ENG_ANALOG, ENG_FM] {
            params.eng[0].kind.set(kind as f32).unwrap();
            params.eng[0].pos.set(0.5).unwrap();
            params.eng[0].warp.set(0.5).unwrap();
            let a = render_events(&params, &bank, &ev, 24_000).unwrap();
            assert!(a.iter().all(|x| x.is_finite()));
            let rms = (a.iter().map(|x| x * x).sum::<f32>() / a.len() as f32).sqrt();
            assert!(rms > 0.02, "engine {kind} too quiet: {rms}");
            renders.push(a);
        }
        for (i, j) in [(0, 1), (0, 2), (1, 2)] {
            let d: f32 = renders[i]
                .iter()
                .zip(&renders[j])
                .map(|(x, y)| (x - y).abs())
                .sum();
            assert!(d > 50.0, "engines {i} and {j} are too similar");
        }
    }

    #[test]
    fn synced_lfo_follows_tempo() {
        let bank = Arc::new(factory_bank().unwrap());
        let params = Arc::new(Params::new(bank.tables.len()).unwrap());
        // square LFO on amp: loud/quiet alternating every half cycle of a synced 1/4 (0.5 s at 120)
        for (id, v) in [
            ("lfo1.sync", 1.0),
            ("lfo1.div", 6.0),
            ("lfo1.shape", 4.0),
            ("clock.bpm", 120.0),
            ("fx.delay.on", 0.0),
            ("fx.reverb.on", 0.0),
            ("amp.s", 1.0),
        ] {
            params.by_id(id).unwrap().set(v).unwrap();
        }
        params.amount(SRC_LFO1, D_AMP).set(-1.0).unwrap();
        let ev = [(
            0,
            MidiMessage::NoteOn {
                channel: 0,
                note: 60,
                velocity: 100,
            },
        )];
        let audio = render_events(&params, &bank, &ev, 96_000).unwrap();
        let on = onsets(&audio);
        assert!(on.len() >= 3, "{on:?}");
        let period = on[2] - on[1];
        assert!((period - 0.5).abs() < 0.02, "period {period}");
    }

    #[test]
    fn running_engine_switches_to_an_offered_bank() {
        use crate::dsp::build_engine;
        let factory = factory_bank().unwrap();
        let bank = Arc::new(factory.with_user(vec![]));
        let params = Arc::new(Params::new(bank.factory_count()).unwrap());
        let shared = Arc::new(Shared::default());
        let mut engine = build_engine(&params, &bank, &shared, None).unwrap();
        engine
            .prepare(ProcessSpec {
                sample_rate: 48_000.0,
                max_block_frames: 256,
                channels: 2,
            })
            .unwrap();
        // a one-frame "imported" table: a square wave
        let mut b = crate::wavetables::Builder::new().unwrap();
        let sq: Vec<f32> = (0..crate::wavetables::FRAME_LEN)
            .map(|i| {
                if i < crate::wavetables::FRAME_LEN / 2 {
                    1.0
                } else {
                    -1.0
                }
            })
            .collect();
        let t = b.table("Square Import", &[sq.clone(), sq]).unwrap();
        let bigger = Arc::new(bank.with_user(vec![Arc::new(t)]));
        params.eng[0].table.set(12.0).unwrap();
        assert!(shared.offer_bank(bigger.clone()));
        let mut buf = vec![0.0; 512];
        engine
            .process(
                &mut buf,
                &[Event {
                    frame: 0,
                    message: MidiMessage::NoteOn {
                        channel: 0,
                        note: 60,
                        velocity: 100,
                    },
                }],
            )
            .unwrap();
        // the audio thread took the new bank and handed the old one back
        assert!(shared.bank_in.lock().unwrap().is_none());
        assert!(shared
            .bank_out
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|old| Arc::ptr_eq(old, &bank)));
        shared.collect_garbage();
        assert!(shared.bank_out.lock().unwrap().is_none());
        assert_eq!(
            Arc::strong_count(&bank),
            1,
            "old bank freed on this (UI) thread"
        );
        assert!(buf.iter().any(|x| x.abs() > 0.01));
    }

    #[test]
    fn unusual_sample_rates_work() {
        use crate::dsp::build_engine;
        let bank = Arc::new(factory_bank().unwrap());
        let params = Arc::new(Params::new(bank.tables.len()).unwrap());
        for sr in [1_234.567_8, 22_050.0, 384_000.0, 1_234_567.8] {
            let shared = Arc::new(Shared::default());
            let mut engine = build_engine(&params, &bank, &shared, None).unwrap();
            engine.prepare(ProcessSpec { sample_rate: sr, max_block_frames: 512, channels: 2 }).unwrap();
            let mut out = vec![];
            for b in 0..40 {
                let mut buf = vec![0.0; 1024];
                let ev = if b == 0 { vec![Event { frame: 0, message: MidiMessage::NoteOn { channel: 0, note: 60, velocity: 100 } }] } else { vec![] };
                engine.process(&mut buf, &ev).unwrap();
                out.extend(buf);
            }
            assert!(out.iter().all(|x| x.is_finite() && x.abs() <= 1.0), "{sr}");
            assert!(out.iter().any(|x| x.abs() > 0.01), "silent at {sr}");
        }
    }

    #[test]
    fn midi_learn_links_a_controller() {
        use crate::dsp::build_engine;
        let bank = Arc::new(factory_bank().unwrap());
        let params = Arc::new(Params::new(bank.tables.len()).unwrap());
        let shared = Arc::new(Shared::default());
        let mut engine = build_engine(&params, &bank, &shared, None).unwrap();
        engine.prepare(ProcessSpec { sample_rate: 48_000.0, max_block_frames: 256, channels: 2 }).unwrap();
        let cut = params.index_of(&params.filt[0].cutoff).unwrap();
        assert_eq!(shared.learning(), None, "nothing is waiting at start-up");
        let cc = |n: u8, v: u8| Event { frame: 0, message: MidiMessage::ControlChange { channel: 3, controller: n, value: v } };
        let mut buf = vec![0.0; 512];
        // learn: the next controller to move (on any channel) is linked
        shared.start_learn(cut, true);
        engine.process(&mut buf, &[cc(74, 0)]).unwrap();
        assert_eq!(shared.learning(), None);
        assert_eq!(shared.cc_for_param(cut), Some(74));
        assert!((params.filt[0].cutoff.get() - 20.0).abs() < 0.01);
        engine.process(&mut buf, &[cc(74, 127)]).unwrap();
        assert!((params.filt[0].cutoff.get() - 20_000.0).abs() < 1.0);
        engine.process(&mut buf, &[cc(74, 64)]).unwrap();
        let mid = params.filt[0].cutoff.get();
        assert!(mid > 500.0 && mid < 800.0, "log response puts the middle near 640 Hz, got {mid}");
        // relearning the same knob moves it to the new controller; a learned CC 1
        // drives the knob instead of the mod wheel
        shared.start_learn(cut, true);
        engine.process(&mut buf, &[cc(1, 0)]).unwrap();
        assert_eq!(shared.cc_for_param(cut), Some(1));
        assert!(shared.cc_mapping(74).is_none());
        params.wheel.set(0.5).unwrap();
        engine.process(&mut buf, &[cc(1, 127)]).unwrap();
        assert_eq!(params.wheel.get(), 0.5);
        // channel-mode messages can't be learned
        let vol = params.index_of(&params.volume).unwrap();
        shared.start_learn(vol, false);
        engine.process(&mut buf, &[cc(123, 0)]).unwrap();
        assert_eq!(shared.learning(), Some(vol));
        shared.cancel_learn();
        // the map survives a save/load by parameter ID
        let saved = crate::presets::export_midi_map(&params, &shared);
        assert_eq!(saved, vec![crate::presets::MidiMapEntry { cc: 1, param: "f1.cutoff".into(), log: true }]);
        let other = Shared::default();
        crate::presets::import_midi_map(&params, &other, &saved);
        assert_eq!(other.cc_for_param(cut), Some(1));
    }

    #[test]
    fn modulation_matrix_changes_output() {
        let bank = Arc::new(factory_bank().unwrap());
        let params = Arc::new(Params::new(bank.tables.len()).unwrap());
        params.eng[0].table.set(1.0).unwrap();
        let a = render_phrase(&params, &bank, 1.0).unwrap();
        params
            .amount(crate::params::SRC_LFO1, crate::params::D_POS[0])
            .set(1.0)
            .unwrap();
        params.lfo[0].rate.set(3.0).unwrap();
        let b = render_phrase(&params, &bank, 1.0).unwrap();
        let diff: f32 = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).sum();
        assert!(diff > 1.0);
    }
}
