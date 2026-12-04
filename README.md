# Terranos

A polyphonic **wavetable synthesizer** for the desktop.
Audio runs on **Soniclaw**; the interface is built with **crug**.

![Synth page](docs/synth.png)

## Run

Terranos expects to sit next to its two libraries:

```
projects/
├── Soniclaw/
├── crug/
└── terranos/      ← this folder
```

```bash
cargo run --release                      # open the synth on the default output
cargo run --release -- --list-devices    # list audio outputs and MIDI inputs
cargo run --release -- --device 1 --midi 0
cargo run --release -- --preset "Prism Pad"
cargo run --release -- --render demo.wav --preset "FM Glass Keys"   # offline, no hardware
```

Play with the on-screen keyboard, a MIDI controller, or the computer keyboard
(`A W S E D F T G Y H U J K O L P ;`, `Z`/`X` change octave). The gear icon opens
audio-device and MIDI-input settings. If no output can be opened, Terranos runs
in **preview mode**: everything works, including the meters and the live
modulation display, but the audio is discarded.

## Sound engine

| Section | What it does |
|---|---|
| **2 wavetable engines** | 12 factory tables × 32 frames (Basic Shapes, Harmonic Sweep, Pulse Width, Vowels, FM Bells, Hard Sync, Wavefold, Phase Distortion, Digital, Drawbars, Spectral Comb, Chaos). Smooth position morphing; coarse/fine tune, level, pan; **unison** up to 7 voices with detune and stereo spread; **warp** modes Bend, Sync and Mirror |
| **Anti-aliasing** | Every frame is stored as per-octave band-limited mip levels built with Soniclaw's FFT; the oscillator picks the level whose top harmonic stays below 0.45 × sample rate |
| **Noise** | White noise layer |
| **2 filters** | State-variable (TPT) LP24 / LP12 / BP / HP / Notch with drive and key tracking; serial, parallel or F1-only routing. Drag the nodes in the response display to set cutoff, scroll to set resonance |
| **Amp** | Exponential ADSR with velocity sensitivity |
| **Modulation** | ENV 2, ENV 3, LFO 1 and LFO 2 (sine, triangle, saw, ramp, square, S&H, retrigger or free-running), velocity, key, mod wheel, aftertouch, per-note random and **4 macros**, routed through a **13 × 14 matrix** to engine position, pitch, level and warp, unison detune, filter cutoff and resonance, amp and pan |
| **Voices** | 16-voice poly, mono or legato, glide, pitch-bend range, sustain pedal |
| **FX** | Drive → Chorus → Phaser → Ping-pong delay → Reverb, each switchable. Drive, chorus, phaser and reverb are Soniclaw `AutomatedEffect`s; the delay is Terranos's own |
| **Output** | Volume with a gentle safety soft-clip, spectrum analyser, vectorscope and meters |

## Modulating things

* **Right-click any knob with a ring** (position, warp, coarse, level, detune,
  cutoff, resonance) to get a slider per modulation source.
* Or use the **MOD page** matrix: drag a cell up or down, Shift for fine, double-click to clear.
* Modulated knobs show their **modulation span** as a coloured ring and, while
  notes are held, a **live dot** riding it. The wavetable display shows the
  live scan position too.

## Presets

Twelve factory presets ship in code (`src/presets.rs`). The preset bar's save
button writes JSON to `~/.terranos/presets/`; those files load at start-up and
appear in the browser. A preset stores only values that differ from the
defaults, so presets keep working as parameters are added.

![MOD page](docs/mod.png)
![FX page](docs/fx.png)

## Code map

| File | Role |
|---|---|
| `src/wavetables.rs` | Factory table generators, FFT band-limiting, table reads |
| `src/dsp/synth.rs` | Voices, oscillators, unison, warp, filters, mod matrix, voice allocation |
| `src/dsp/parts.rs` | Envelope, LFO shapes, SVF filter, RNG |
| `src/dsp/delay.rs` | Ping-pong delay |
| `src/dsp/mod.rs` | Engine graph: synth → FX slots → master + UI tap |
| `src/dsp/shared.rs` | Lock-free audio → UI telemetry (voices, live modulation, peaks) |
| `src/params.rs` | Every parameter (Soniclaw `Parameter` atomics), matrix layout |
| `src/audio.rs` | Soniclaw `OutputHost`, preview-mode thread, MIDI input |
| `src/presets.rs` | Factory presets, JSON save/load |
| `src/ui/` | crug interface: pages, parameter-bound controls, analysis |

**Real-time rules:** the audio callback never allocates, locks or does I/O. The
UI writes parameters, which are atomic; notes travel through bounded SPSC
queues; telemetry comes back through atomics; and audio for the scopes comes
back through a lock-free ring buffer.

## Tests

```bash
cargo test
```

The tests cover the wavetable bank (finite, normalised, band-limit level
selection), the envelope and filter, parameter IDs, preset round-trips, and an
offline render of **every factory preset**: each must produce finite audio,
not be silent, and stay under full scale.

## Notes

* Soniclaw declares Rust 1.100. With an older toolchain, build with
  `cargo build --ignore-rust-version`.
* Terranos doesn't use Soniclaw's `ui` feature: crug (egui 0.38) provides the
  interface, so no second egui version is pulled in.
