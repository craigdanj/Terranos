//! Terranos as a CLAP instrument plugin.
//!
//! The same engine, parameters, presets and crug interface as the desktop app,
//! wrapped in the CLAP ABI:
//!
//! * **params** — every Terranos parameter, with stable IDs (a hash of the
//!   parameter's string ID), so automation survives new versions;
//! * **state** — the full sound as preset JSON (imported tables by name);
//! * **note-ports / audio-ports** — MIDI and CLAP notes in, stereo out;
//! * **gui** — the crug interface in the host's window (see `gui.rs`);
//! * the host's **tempo and song position** drive synced LFOs, the delay and the arp.
//!
//! Threading follows CLAP: `process`/`activate`-time state lives in `Runtime`
//! (audio thread only); everything else is main-thread or atomic.

#![deny(unsafe_op_in_unsafe_fn)]
#![allow(clippy::missing_safety_doc)]

pub mod editor;
mod gui;

use clap_sys::events::*;
use clap_sys::ext::audio_ports::*;
use clap_sys::ext::note_ports::*;
use clap_sys::ext::params::*;
use clap_sys::ext::state::*;
use clap_sys::factory::plugin_factory::*;
use clap_sys::fixedpoint::{CLAP_BEATTIME_FACTOR, CLAP_SECTIME_FACTOR};
use clap_sys::host::clap_host;
use clap_sys::id::clap_id;
use clap_sys::plugin::*;
use clap_sys::process::*;
use clap_sys::stream::*;
use clap_sys::version::CLAP_VERSION;
use soniclaw::core::{Event, MidiMessage, ProcessSpec, Transport};
use soniclaw::engine::Engine;
use std::cell::UnsafeCell;
use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use terranos::dsp::shared::Shared;
use terranos::dsp::{TapConsumer, build_engine};
use terranos::params::Params;
use terranos::presets::{self, Preset};
use terranos::wavetables::{self, Bank};

pub const PLUGIN_ID: &CStr = c"audio.terranos.synth";
const MAX_EVENTS: usize = 2048;

struct Features([*const c_char; 4]);
// SAFETY: static, immutable, NUL-terminated strings (and a null terminator).
unsafe impl Sync for Features {}
static FEATURES: Features = Features([
    c"instrument".as_ptr(),
    c"synthesizer".as_ptr(),
    c"stereo".as_ptr(),
    ptr::null(),
]);

struct Descriptor(clap_plugin_descriptor);
// SAFETY: every pointer is to static data.
unsafe impl Sync for Descriptor {}
static DESCRIPTOR: Descriptor = Descriptor(clap_plugin_descriptor {
    clap_version: CLAP_VERSION,
    id: PLUGIN_ID.as_ptr(),
    name: c"Terranos".as_ptr(),
    vendor: c"Terranos".as_ptr(),
    url: c"".as_ptr(),
    manual_url: c"".as_ptr(),
    support_url: c"".as_ptr(),
    version: c"0.2.0".as_ptr(),
    description: c"Polyphonic wavetable synthesizer (Soniclaw + crug)".as_ptr(),
    features: FEATURES.0.as_ptr(),
});

/// The factory wavetables are built once per process and shared by every instance.
fn factory_bank() -> Option<&'static Bank> {
    static BANK: OnceLock<Option<Bank>> = OnceLock::new();
    BANK.get_or_init(|| wavetables::factory_bank().ok())
        .as_ref()
}

/// The saved form of a Terranos instance.
#[derive(serde::Serialize, serde::Deserialize)]
struct SavedState {
    format: String,
    version: u32,
    preset_name: String,
    sound: Preset,
    /// MIDI-learn links, saved with the project.
    #[serde(default)]
    midi_map: Vec<presets::MidiMapEntry>,
}

/// Audio-thread state.
pub(crate) struct Runtime {
    engine: Option<Engine>,
    buffer: Vec<f32>,
    events: Vec<Event>,
    notes_rx: rtrb::Consumer<MidiMessage>,
    /// Values last reported to the host, to send changes made in the editor.
    sent: Vec<f32>,
    max_frames: usize,
}

pub(crate) struct Instance {
    pub clap: clap_plugin,
    pub host: *const clap_host,
    pub params: Arc<Params>,
    pub shared: Arc<Shared>,
    /// The bank used for new engines and state loads (the editor swaps it on import).
    pub bank: Arc<Mutex<Arc<Bank>>>,
    ids: Vec<clap_id>,
    by_id: HashMap<clap_id, usize>,
    /// Notes played on the editor's keyboard.
    pub notes_tx: Arc<Mutex<rtrb::Producer<MidiMessage>>>,
    /// The scope tap of the newest engine, collected by the editor.
    pub tap_slot: Arc<Mutex<Option<TapConsumer>>>,
    pub sample_rate: Arc<AtomicU64>,
    pub preset_name: Arc<Mutex<String>>,
    /// After a state load: adopt current values without reporting them back.
    resync: AtomicBool,
    active: AtomicBool,
    processing: AtomicBool,
    runtime: UnsafeCell<Runtime>,
    pub gui: UnsafeCell<gui::GuiState>,
}

// SAFETY: CLAP's threading contract separates the audio-thread `runtime` from
// main-thread `gui`; everything shared is atomic or behind a mutex.
unsafe impl Send for Instance {}
unsafe impl Sync for Instance {}

/// Human-readable group for a parameter ID (the CLAP "module" path).
fn group(id: &str) -> &'static str {
    let head = id.split('.').next().unwrap_or("");
    match head {
        "eng1" => "Engine 1",
        "eng2" => "Engine 2",
        "noise" => "Engine 2",
        "f1" => "Filter 1",
        "f2" => "Filter 2",
        "filter" => "Filters",
        "amp" => "Amp",
        "env2" => "Envelope 2",
        "env3" => "Envelope 3",
        "lfo1" => "LFO 1",
        "lfo2" => "LFO 2",
        "macro1" | "macro2" | "macro3" | "macro4" => "Macros",
        "mod" => "Mod Matrix",
        "voice" => "Voice",
        "master" => "Master",
        "perf" => "Performance",
        "clock" => "Clock",
        "arp" => "Arpeggiator",
        "fx" => "Effects",
        _ => "Terranos",
    }
}

/// A full display name: "Engine 1 Position", "ENV 2 > E1 POS", "Arp Step 3 Velocity".
fn display_name(id: &str, name: &str) -> String {
    use terranos::params::{DESTS, SOURCES};
    let parts: Vec<&str> = id.split('.').collect();
    if parts.first() == Some(&"mod")
        && parts.len() == 3
        && let (Ok(s), Ok(d)) = (parts[1].parse::<usize>(), parts[2].parse::<usize>())
        && let (Some(s), Some(d)) = (SOURCES.get(s), DESTS.get(d))
    {
        return format!("Mod {s} > {d}");
    }
    if parts.first() == Some(&"arp")
        && parts.len() == 3
        && let Some(n) = parts[1].strip_prefix("step")
    {
        let what = name.trim_start_matches("Step ");
        let mut c = what.chars();
        let what = c
            .next()
            .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
            .unwrap_or_default();
        return format!("Arp Step {n} {what}");
    }
    if parts.first() == Some(&"fx") && parts.len() >= 2 {
        let fx = parts[1];
        let mut c = fx.chars();
        let fx = c
            .next()
            .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
            .unwrap_or_default();
        if name.eq_ignore_ascii_case(&fx) {
            return format!("{fx} On");
        }
        return format!("{fx} {name}");
    }
    if id.ends_with(".on") && parts.len() == 2 {
        return format!("{} On", group(id));
    }
    match group(id) {
        "Terranos" | "Macros" | "Master" | "Performance" | "Clock" => name.to_string(),
        g => format!("{g} {name}"),
    }
}

/// Parameters that only take whole-number values.
fn stepped(id: &str) -> bool {
    const SUFFIX: [&str; 18] = [
        ".type",
        ".table",
        ".warp_mode",
        ".unison",
        ".fm_ratio",
        ".shape",
        ".retrig",
        ".sync",
        ".div",
        ".mode",
        ".rate",
        ".octaves",
        ".latch",
        ".length",
        ".on",
        ".routing",
        ".coarse",
        ".trans",
    ];
    if id == "arp.rate" {
        return true;
    }
    if id.ends_with(".rate") {
        return false; // LFO rates are continuous
    }
    SUFFIX.iter().any(|s| id.ends_with(s))
}

impl Instance {
    fn new(host: *const clap_host) -> Option<Box<Self>> {
        let factory = factory_bank()?;
        let (user, _) = wavetables::load_user_tables(&wavetables::user_dir());
        let (samples, _) = terranos::samples::load_user_samples(&terranos::samples::user_dir());
        let bank = Arc::new(factory.with_user(user).with_user_samples(samples));
        let params = Arc::new(Params::new(bank.factory_count()).ok()?);
        let shared = Arc::new(Shared::default());
        shared.host_clock.store(true, Ordering::Relaxed);
        let ids: Vec<clap_id> = params
            .all
            .iter()
            .map(|p| soniclaw::core::stable_parameter_id(p.info().id))
            .collect();
        let by_id: HashMap<_, _> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        if by_id.len() != ids.len() {
            return None; // ID collision: refuse rather than alias parameters
        }
        let (tx, rx) = rtrb::RingBuffer::new(512);
        let sent = params.all.iter().map(|p| p.get()).collect();
        let mut instance = Box::new(Instance {
            clap: clap_plugin {
                desc: &DESCRIPTOR.0,
                plugin_data: ptr::null_mut(),
                init: Some(init),
                destroy: Some(destroy),
                activate: Some(activate),
                deactivate: Some(deactivate),
                start_processing: Some(start_processing),
                stop_processing: Some(stop_processing),
                reset: Some(reset),
                process: Some(process),
                get_extension: Some(get_extension),
                on_main_thread: Some(on_main_thread),
            },
            host,
            params,
            shared,
            bank: Arc::new(Mutex::new(bank)),
            ids,
            by_id,
            notes_tx: Arc::new(Mutex::new(tx)),
            tap_slot: Arc::new(Mutex::new(None)),
            sample_rate: Arc::new(AtomicU64::new(48_000f64.to_bits())),
            preset_name: Arc::new(Mutex::new("Init".into())),
            resync: AtomicBool::new(false),
            active: AtomicBool::new(false),
            processing: AtomicBool::new(false),
            runtime: UnsafeCell::new(Runtime {
                engine: None,
                buffer: vec![],
                events: Vec::with_capacity(MAX_EVENTS),
                notes_rx: rx,
                sent,
                max_frames: 0,
            }),
            gui: UnsafeCell::new(gui::GuiState::default()),
        });
        let data: *mut Instance = &mut *instance;
        instance.clap.plugin_data = data.cast();
        Some(instance)
    }

    fn param(&self, id: clap_id) -> Option<(usize, &terranos::params::P)> {
        self.by_id.get(&id).map(|&i| (i, &self.params.all[i]))
    }

    /// Ask the host to call `flush` (editor changed something while stopped).
    pub fn request_flush(&self) {
        // SAFETY: host pointer is valid for the plugin's lifetime; request_flush is thread-safe.
        unsafe {
            let host = self.host;
            if let Some(get) = (*host).get_extension {
                let ext = get(host, CLAP_EXT_PARAMS.as_ptr()).cast::<clap_host_params>();
                if let Some(f) = ext.as_ref().and_then(|e| e.request_flush) {
                    f(host);
                }
            }
        }
    }

    fn save_state(&self) -> Option<String> {
        let bank = self.bank.lock().ok()?.clone();
        let name = self
            .preset_name
            .lock()
            .map(|n| n.clone())
            .unwrap_or_default();
        let state = SavedState {
            format: "terranos".into(),
            version: 1,
            preset_name: name.clone(),
            sound: presets::capture(&self.params, &bank, &name),
            midi_map: presets::export_midi_map(&self.params, &self.shared),
        };
        serde_json::to_string(&state).ok()
    }

    fn load_state(&self, json: &str) -> bool {
        let Ok(state) = serde_json::from_str::<SavedState>(json) else {
            return false;
        };
        if state.format != "terranos" {
            return false;
        }
        let Ok(bank) = self.bank.lock().map(|b| b.clone()) else {
            return false;
        };
        presets::apply_with_bank(&self.params, &bank, &state.sound);
        presets::import_midi_map(&self.params, &self.shared, &state.midi_map);
        if let Ok(mut n) = self.preset_name.lock() {
            *n = state.preset_name;
        }
        self.resync.store(true, Ordering::Release);
        true
    }
}

/// # Safety
/// `p` must be a plugin created by this library and not yet destroyed.
pub(crate) unsafe fn instance<'a>(p: *const clap_plugin) -> Option<&'a Instance> {
    // SAFETY: plugin_data points at the boxed Instance for the plugin's lifetime.
    unsafe {
        p.as_ref()
            .and_then(|p| (p.plugin_data as *const Instance).as_ref())
    }
}

// ---------------------------------------------------------------------------
// Plugin lifecycle
// ---------------------------------------------------------------------------

unsafe extern "C" fn init(_: *const clap_plugin) -> bool {
    true
}

unsafe extern "C" fn destroy(p: *const clap_plugin) {
    // SAFETY: called once on the main thread after deactivation; reclaim the box.
    unsafe {
        if let Some(i) = instance(p) {
            let _ = catch_unwind(AssertUnwindSafe(|| gui::destroy_editor(i)));
            drop(Box::from_raw(i as *const Instance as *mut Instance));
        }
    }
}

unsafe extern "C" fn activate(
    p: *const clap_plugin,
    sample_rate: f64,
    _min: u32,
    max: u32,
) -> bool {
    // SAFETY: main thread, plugin not processing; we own the runtime here.
    unsafe {
        let Some(i) = instance(p) else { return false };
        catch_unwind(AssertUnwindSafe(|| {
            let r = &mut *i.runtime.get();
            let max = (max as usize).clamp(1, 1 << 16);
            let Ok(bank) = i.bank.lock().map(|b| b.clone()) else {
                return false;
            };
            let (tap_tx, tap_rx) = rtrb::RingBuffer::new(16_384);
            let Ok(mut engine) = build_engine(&i.params, &bank, &i.shared, Some(tap_tx)) else {
                return false;
            };
            if engine
                .prepare(ProcessSpec {
                    sample_rate,
                    max_block_frames: max,
                    channels: 2,
                })
                .is_err()
            {
                return false;
            }
            r.engine = Some(engine);
            r.buffer = vec![0.0; max * 2];
            r.max_frames = max;
            i.sample_rate
                .store(sample_rate.to_bits(), Ordering::Relaxed);
            if let Ok(mut slot) = i.tap_slot.lock() {
                *slot = Some(tap_rx);
            }
            i.active.store(true, Ordering::Release);
            true
        }))
        .unwrap_or(false)
    }
}

unsafe extern "C" fn deactivate(p: *const clap_plugin) {
    // SAFETY: main thread, processing stopped.
    unsafe {
        if let Some(i) = instance(p) {
            i.active.store(false, Ordering::Release);
            (*i.runtime.get()).engine = None;
        }
    }
}

unsafe extern "C" fn start_processing(p: *const clap_plugin) -> bool {
    // SAFETY: audio thread.
    unsafe {
        instance(p).is_some_and(|i| {
            let ok = i.active.load(Ordering::Acquire);
            i.processing.store(ok, Ordering::Release);
            ok
        })
    }
}

unsafe extern "C" fn stop_processing(p: *const clap_plugin) {
    // SAFETY: audio thread.
    unsafe {
        if let Some(i) = instance(p) {
            i.processing.store(false, Ordering::Release);
        }
    }
}

unsafe extern "C" fn reset(p: *const clap_plugin) {
    // SAFETY: audio thread, not concurrently with process.
    unsafe {
        if let Some(i) = instance(p)
            && let Some(e) = (*i.runtime.get()).engine.as_mut()
        {
            e.reset();
        }
    }
}

unsafe extern "C" fn on_main_thread(p: *const clap_plugin) {
    // SAFETY: main thread.
    unsafe {
        if let Some(i) = instance(p) {
            gui::on_main_thread(i);
        }
    }
}

// ---------------------------------------------------------------------------
// Processing
// ---------------------------------------------------------------------------

/// Read input events: notes and MIDI into `r.events`, parameter changes applied now.
///
/// # Safety
/// `list` must be a valid CLAP input event list for this call.
unsafe fn read_events(
    i: &Instance,
    r: &mut Runtime,
    list: *const clap_input_events,
    frames: usize,
) {
    // SAFETY: host-owned list valid for this call; headers are checked for size.
    unsafe {
        let Some(list) = list.as_ref() else { return };
        let (Some(size), Some(get)) = (list.size, list.get) else {
            return;
        };
        let last = frames.saturating_sub(1);
        for n in 0..size(list) {
            let header = get(list, n);
            let Some(h) = header.as_ref() else { continue };
            if h.space_id != CLAP_CORE_EVENT_SPACE_ID {
                continue;
            }
            let frame = (h.time as usize).min(last);
            let mut push = |m: MidiMessage| {
                if r.events.len() < MAX_EVENTS {
                    r.events.push(Event { frame, message: m });
                }
            };
            match h.type_ {
                CLAP_EVENT_NOTE_ON if h.size as usize >= size_of::<clap_event_note>() => {
                    let e = &*header.cast::<clap_event_note>();
                    if (0..=127).contains(&e.key) {
                        let v = (e.velocity * 127.0).round().clamp(1.0, 127.0) as u8;
                        push(MidiMessage::NoteOn {
                            channel: e.channel.clamp(0, 15) as u8,
                            note: e.key as u8,
                            velocity: v,
                        });
                    }
                }
                CLAP_EVENT_NOTE_OFF | CLAP_EVENT_NOTE_CHOKE
                    if h.size as usize >= size_of::<clap_event_note>() =>
                {
                    let e = &*header.cast::<clap_event_note>();
                    if (0..=127).contains(&e.key) {
                        push(MidiMessage::NoteOff {
                            channel: e.channel.clamp(0, 15) as u8,
                            note: e.key as u8,
                            velocity: 0,
                        });
                    } else if e.key == -1 {
                        push(MidiMessage::AllNotesOff);
                    }
                }
                CLAP_EVENT_NOTE_EXPRESSION
                    if h.size as usize >= size_of::<clap_event_note_expression>() =>
                {
                    // per-note tuning, pressure and brightness (VST3 note
                    // expression arrives here too, through the wrapper)
                    let e = &*header.cast::<clap_event_note_expression>();
                    use soniclaw::core::{NoteExpression as X, NoteTarget};
                    let x = match e.expression_id {
                        CLAP_NOTE_EXPRESSION_TUNING => Some(X::Tuning),
                        CLAP_NOTE_EXPRESSION_PRESSURE => Some(X::Pressure),
                        CLAP_NOTE_EXPRESSION_BRIGHTNESS => Some(X::Timbre),
                        _ => None,
                    };
                    if let Some(expression) = x {
                        push(MidiMessage::NoteExpression {
                            target: NoteTarget { note_id: e.note_id, channel: e.channel, key: e.key },
                            expression,
                            value: e.value,
                        });
                    }
                }
                CLAP_EVENT_MIDI if h.size as usize >= size_of::<clap_event_midi>() => {
                    let e = &*header.cast::<clap_event_midi>();
                    let mut parser = soniclaw::midi::Parser::default();
                    for byte in e.data {
                        if let Some(m) = parser.feed(byte) {
                            push(m);
                        }
                    }
                }
                CLAP_EVENT_PARAM_VALUE
                    if h.size as usize >= size_of::<clap_event_param_value>() =>
                {
                    let e = &*header.cast::<clap_event_param_value>();
                    if let Some((idx, p)) = i.param(e.param_id) {
                        let _ = p.set(e.value as f32);
                        if let Some(s) = r.sent.get_mut(idx) {
                            *s = p.get();
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// Report values changed by the editor (or the engine, e.g. the mod wheel) to the host.
///
/// # Safety
/// `out` must be a valid CLAP output event list for this call (or null).
unsafe fn report_changes(i: &Instance, r: &mut Runtime, out: *const clap_output_events) {
    if i.resync.swap(false, Ordering::AcqRel) {
        for (s, p) in r.sent.iter_mut().zip(&i.params.all) {
            *s = p.get();
        }
        return;
    }
    // SAFETY: host-owned list valid for this call.
    let Some(out) = (unsafe { out.as_ref() }) else {
        return;
    };
    let Some(try_push) = out.try_push else { return };
    for (idx, (s, p)) in r.sent.iter_mut().zip(&i.params.all).enumerate() {
        let v = p.get();
        if v != *s {
            *s = v;
            let e = clap_event_param_value {
                header: clap_event_header {
                    size: size_of::<clap_event_param_value>() as u32,
                    time: 0,
                    space_id: CLAP_CORE_EVENT_SPACE_ID,
                    type_: CLAP_EVENT_PARAM_VALUE,
                    flags: 0,
                },
                param_id: i.ids[idx],
                cookie: ptr::null_mut(),
                note_id: -1,
                port_index: -1,
                channel: -1,
                key: -1,
                value: v as f64,
            };
            // SAFETY: the event is fully initialised and outlives the call.
            if !unsafe { try_push(out, &e.header) } {
                break;
            }
        }
    }
}

unsafe extern "C" fn process(
    p: *const clap_plugin,
    context: *const clap_process,
) -> clap_process_status {
    // SAFETY: audio thread; process is exclusive per instance; host buffers are
    // valid for frames_count frames.
    unsafe {
        catch_unwind(AssertUnwindSafe(|| process_inner(p, context))).unwrap_or(CLAP_PROCESS_ERROR)
    }
}

/// Stable insertion sort by frame: no allocation, and nearly free for the
/// almost-sorted lists hosts send.
fn sort_events(ev: &mut [Event]) {
    for i in 1..ev.len() {
        let mut j = i;
        while j > 0 && ev[j - 1].frame > ev[j].frame {
            ev.swap(j - 1, j);
            j -= 1;
        }
    }
}

unsafe fn process_inner(
    p: *const clap_plugin,
    context: *const clap_process,
) -> clap_process_status {
    // SAFETY: see `process`.
    unsafe {
        let (Some(i), Some(c)) = (instance(p), context.as_ref()) else {
            return CLAP_PROCESS_ERROR;
        };
        let r = &mut *i.runtime.get();
        let frames = c.frames_count as usize;
        if frames > r.max_frames || c.audio_outputs_count < 1 || c.audio_outputs.is_null() {
            return CLAP_PROCESS_ERROR;
        }
        let out = &mut *c.audio_outputs;
        if out.channel_count != 2 || out.data32.is_null() {
            return CLAP_PROCESS_ERROR;
        }
        let (l, rr) = (*out.data32, *out.data32.add(1));
        if l.is_null() || rr.is_null() {
            return CLAP_PROCESS_ERROR;
        }
        r.events.clear();
        while let Ok(m) = r.notes_rx.pop() {
            if r.events.len() < MAX_EVENTS / 2 {
                r.events.push(Event {
                    frame: 0,
                    message: m,
                });
            }
        }
        read_events(i, r, c.in_events, frames);
        // the engine wants events in time order (CLAP lists are already sorted
        // per list). Stable, and in place: `sort_by_key` would allocate a
        // buffer for longer lists, which the audio thread must never do.
        sort_events(&mut r.events);
        // transport: tempo and song position for synced LFOs, delay and arp
        let sr = f64::from_bits(i.sample_rate.load(Ordering::Relaxed));
        let mut t = Transport {
            sample_position: 0,
            tempo: 120.0,
            playing: false,
        };
        if let Some(tr) = c.transport.as_ref() {
            if tr.flags & CLAP_TRANSPORT_HAS_TEMPO != 0 && tr.tempo.is_finite() && tr.tempo > 0.0 {
                t.tempo = tr.tempo;
            }
            t.playing = tr.flags & CLAP_TRANSPORT_IS_PLAYING != 0;
            let seconds = if tr.flags & CLAP_TRANSPORT_HAS_BEATS_TIMELINE != 0 {
                tr.song_pos_beats as f64 / CLAP_BEATTIME_FACTOR as f64 * 60.0 / t.tempo
            } else if tr.flags & CLAP_TRANSPORT_HAS_SECONDS_TIMELINE != 0 {
                tr.song_pos_seconds as f64 / CLAP_SECTIME_FACTOR as f64
            } else {
                0.0
            };
            t.sample_position = (seconds.max(0.0) * sr) as u64;
        }
        let Some(engine) = r.engine.as_mut() else {
            return CLAP_PROCESS_ERROR;
        };
        let _ = engine.set_transport(t);
        let buf = &mut r.buffer[..frames * 2];
        if engine.process(buf, &r.events).is_err() {
            buf.fill(0.0);
        }
        let (ls, rs) = (
            std::slice::from_raw_parts_mut(l, frames),
            std::slice::from_raw_parts_mut(rr, frames),
        );
        for (n, f) in buf.chunks_exact(2).enumerate() {
            ls[n] = f[0];
            rs[n] = f[1];
        }
        out.constant_mask = 0;
        report_changes(i, r, c.out_events);
        CLAP_PROCESS_CONTINUE
    }
}

// ---------------------------------------------------------------------------
// Extensions
// ---------------------------------------------------------------------------

unsafe extern "C" fn get_extension(_: *const clap_plugin, id: *const c_char) -> *const c_void {
    if id.is_null() {
        return ptr::null();
    }
    // SAFETY: host-owned NUL-terminated string.
    let id = unsafe { CStr::from_ptr(id) };
    if id == CLAP_EXT_PARAMS {
        (&PARAMS as *const clap_plugin_params).cast()
    } else if id == CLAP_EXT_STATE {
        (&STATE as *const clap_plugin_state).cast()
    } else if id == CLAP_EXT_AUDIO_PORTS {
        (&AUDIO_PORTS as *const clap_plugin_audio_ports).cast()
    } else if id == CLAP_EXT_NOTE_PORTS {
        (&NOTE_PORTS as *const clap_plugin_note_ports).cast()
    } else if id == clap_sys::ext::gui::CLAP_EXT_GUI {
        (&gui::GUI as *const clap_sys::ext::gui::clap_plugin_gui).cast()
    } else {
        ptr::null()
    }
}

fn copy_str<const N: usize>(target: &mut [c_char; N], value: &str) {
    target.fill(0);
    for (d, s) in target.iter_mut().take(N - 1).zip(value.bytes()) {
        *d = s as c_char;
    }
}

unsafe extern "C" fn param_count(p: *const clap_plugin) -> u32 {
    // SAFETY: valid plugin pointer.
    unsafe { instance(p).map_or(0, |i| i.params.all.len() as u32) }
}

unsafe extern "C" fn param_info(
    p: *const clap_plugin,
    index: u32,
    out: *mut clap_param_info,
) -> bool {
    // SAFETY: out is writable host storage.
    unsafe {
        let (Some(i), Some(out)) = (instance(p), out.as_mut()) else {
            return false;
        };
        let Some(param) = i.params.all.get(index as usize) else {
            return false;
        };
        let info = param.info();
        *out = clap_param_info {
            id: i.ids[index as usize],
            flags: CLAP_PARAM_IS_AUTOMATABLE
                | if stepped(info.id) {
                    CLAP_PARAM_IS_STEPPED
                } else {
                    0
                },
            cookie: ptr::null_mut(),
            name: [0; 256],
            module: [0; 1024],
            min_value: info.min as f64,
            max_value: info.max as f64,
            default_value: info.default as f64,
        };
        copy_str(&mut out.name, &display_name(info.id, info.name));
        copy_str(&mut out.module, group(info.id));
        true
    }
}

unsafe extern "C" fn param_value(p: *const clap_plugin, id: clap_id, out: *mut f64) -> bool {
    // SAFETY: out is writable host storage.
    unsafe {
        let (Some(i), Some(out)) = (instance(p), out.as_mut()) else {
            return false;
        };
        let Some((_, param)) = i.param(id) else {
            return false;
        };
        *out = param.get() as f64;
        true
    }
}

fn format_param(id: &str, unit: &str, v: f64) -> String {
    use terranos::params::*;
    let i = v.round().max(0.0) as usize;
    let pick = |names: &[&str]| names.get(i).map(|s| s.to_string());
    let named = if id.ends_with(".type") && id.starts_with("eng") {
        pick(&ENGINE_TYPES)
    } else if id.ends_with(".type") {
        pick(&FILTER_TYPES)
    } else if id.ends_with(".warp_mode") {
        pick(&WARP_MODES)
    } else if id.ends_with(".fm_ratio") {
        pick(&FM_RATIO_NAMES)
    } else if id.ends_with(".shape") {
        pick(&LFO_SHAPES)
    } else if id.ends_with(".div") || id == "arp.rate" {
        pick(&DIV_NAMES)
    } else if id == "arp.mode" {
        pick(&ARP_MODES)
    } else if id == "voice.mode" {
        pick(&VOICE_MODES)
    } else if id == "filter.routing" {
        pick(&ROUTINGS)
    } else if id.ends_with(".on")
        || id.ends_with(".sync")
        || id.ends_with(".retrig")
        || id.ends_with(".latch")
    {
        Some(if v > 0.5 { "On" } else { "Off" }.to_string())
    } else {
        None
    };
    if let Some(n) = named {
        return n;
    }
    match unit {
        "Hz" if v >= 1000.0 => format!("{:.2} kHz", v / 1000.0),
        "Hz" => format!("{v:.1} Hz"),
        "s" if v < 1.0 => format!("{:.0} ms", v * 1000.0),
        "s" => format!("{v:.2} s"),
        "ms" => format!("{v:.0} ms"),
        "st" | "ct" | "bpm" => format!("{v:.1} {unit}"),
        _ => format!("{:.0}%", v * 100.0),
    }
}

unsafe extern "C" fn value_to_text(
    p: *const clap_plugin,
    id: clap_id,
    value: f64,
    buf: *mut c_char,
    cap: u32,
) -> bool {
    // SAFETY: buf is writable for cap bytes.
    unsafe {
        let Some(i) = instance(p) else { return false };
        let Some((_, param)) = i.param(id) else {
            return false;
        };
        if buf.is_null() || cap == 0 || !value.is_finite() {
            return false;
        }
        let info = param.info();
        let s = format_param(info.id, info.unit, value);
        let n = s.len().min(cap as usize - 1);
        ptr::copy_nonoverlapping(s.as_ptr(), buf.cast(), n);
        *buf.add(n) = 0;
        true
    }
}

unsafe extern "C" fn text_to_value(
    p: *const clap_plugin,
    id: clap_id,
    text: *const c_char,
    out: *mut f64,
) -> bool {
    // SAFETY: text is a host-owned C string; out is writable.
    unsafe {
        let (Some(i), Some(out)) = (instance(p), out.as_mut()) else {
            return false;
        };
        let Some((_, param)) = i.param(id) else {
            return false;
        };
        if text.is_null() {
            return false;
        }
        let t = CStr::from_ptr(text).to_string_lossy();
        let info = param.info();
        let num: String = t
            .trim()
            .chars()
            .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+'))
            .collect();
        let Ok(mut v) = num.parse::<f64>() else {
            return false;
        };
        let lower = t.to_lowercase();
        if info.unit == "Hz" && lower.contains('k') {
            v *= 1000.0;
        }
        if info.unit == "s" && lower.contains("ms") {
            v /= 1000.0;
        }
        if info.unit.is_empty() && lower.contains('%') {
            v /= 100.0;
        }
        *out = v.clamp(info.min as f64, info.max as f64);
        true
    }
}

unsafe extern "C" fn flush(
    p: *const clap_plugin,
    input: *const clap_input_events,
    output: *const clap_output_events,
) {
    // SAFETY: CLAP serialises flush with process; the runtime is ours here.
    unsafe {
        let Some(i) = instance(p) else { return };
        let r = &mut *i.runtime.get();
        let pending = r.events.len();
        read_events(i, r, input, 1);
        r.events.truncate(pending); // notes can't be played from flush
        report_changes(i, r, output);
    }
}

static PARAMS: clap_plugin_params = clap_plugin_params {
    count: Some(param_count),
    get_info: Some(param_info),
    get_value: Some(param_value),
    value_to_text: Some(value_to_text),
    text_to_value: Some(text_to_value),
    flush: Some(flush),
};

unsafe extern "C" fn audio_ports_count(_: *const clap_plugin, input: bool) -> u32 {
    if input { 0 } else { 1 }
}

unsafe extern "C" fn audio_ports_get(
    _: *const clap_plugin,
    index: u32,
    input: bool,
    out: *mut clap_audio_port_info,
) -> bool {
    // SAFETY: out is writable host storage.
    unsafe {
        let Some(out) = out.as_mut() else {
            return false;
        };
        if input || index != 0 {
            return false;
        }
        *out = clap_audio_port_info {
            id: 0,
            name: [0; 256],
            flags: CLAP_AUDIO_PORT_IS_MAIN,
            channel_count: 2,
            port_type: CLAP_PORT_STEREO.as_ptr(),
            in_place_pair: u32::MAX,
        };
        copy_str(&mut out.name, "Output");
        true
    }
}

static AUDIO_PORTS: clap_plugin_audio_ports = clap_plugin_audio_ports {
    count: Some(audio_ports_count),
    get: Some(audio_ports_get),
};

unsafe extern "C" fn note_ports_count(_: *const clap_plugin, input: bool) -> u32 {
    u32::from(input)
}

unsafe extern "C" fn note_ports_get(
    _: *const clap_plugin,
    index: u32,
    input: bool,
    out: *mut clap_note_port_info,
) -> bool {
    // SAFETY: out is writable host storage.
    unsafe {
        let Some(out) = out.as_mut() else {
            return false;
        };
        if !input || index != 0 {
            return false;
        }
        *out = clap_note_port_info {
            id: 0,
            supported_dialects: CLAP_NOTE_DIALECT_CLAP | CLAP_NOTE_DIALECT_MIDI | CLAP_NOTE_DIALECT_MIDI_MPE,
            preferred_dialect: CLAP_NOTE_DIALECT_CLAP,
            name: [0; 256],
        };
        copy_str(&mut out.name, "Notes");
        true
    }
}

static NOTE_PORTS: clap_plugin_note_ports = clap_plugin_note_ports {
    count: Some(note_ports_count),
    get: Some(note_ports_get),
};

const MAX_STATE: usize = 4 << 20;

unsafe extern "C" fn state_save(p: *const clap_plugin, stream: *const clap_ostream) -> bool {
    // SAFETY: main thread; stream is host-owned and valid for the call.
    unsafe {
        let (Some(i), Some(s)) = (instance(p), stream.as_ref()) else {
            return false;
        };
        let Some(write) = s.write else { return false };
        let Some(json) = catch_unwind(AssertUnwindSafe(|| i.save_state()))
            .ok()
            .flatten()
        else {
            return false;
        };
        let mut bytes = json.as_bytes();
        while !bytes.is_empty() {
            let n = write(s, bytes.as_ptr().cast(), bytes.len() as u64);
            if n <= 0 {
                return false;
            }
            bytes = &bytes[n as usize..];
        }
        true
    }
}

unsafe extern "C" fn state_load(p: *const clap_plugin, stream: *const clap_istream) -> bool {
    // SAFETY: main thread; stream is host-owned and valid for the call.
    unsafe {
        let (Some(i), Some(s)) = (instance(p), stream.as_ref()) else {
            return false;
        };
        let Some(read) = s.read else { return false };
        let mut data = vec![];
        let mut chunk = [0u8; 4096];
        loop {
            let n = read(s, chunk.as_mut_ptr().cast(), chunk.len() as u64);
            if n < 0 {
                return false;
            }
            if n == 0 {
                break;
            }
            data.extend_from_slice(&chunk[..n as usize]);
            if data.len() > MAX_STATE {
                return false;
            }
        }
        let Ok(text) = String::from_utf8(data) else {
            return false;
        };
        catch_unwind(AssertUnwindSafe(|| i.load_state(&text))).unwrap_or(false)
    }
}

static STATE: clap_plugin_state = clap_plugin_state {
    save: Some(state_save),
    load: Some(state_load),
};

// ---------------------------------------------------------------------------
// Factory and entry point
// ---------------------------------------------------------------------------

unsafe extern "C" fn factory_count(_: *const clap_plugin_factory) -> u32 {
    1
}

unsafe extern "C" fn factory_descriptor(
    _: *const clap_plugin_factory,
    index: u32,
) -> *const clap_plugin_descriptor {
    if index == 0 {
        &DESCRIPTOR.0
    } else {
        ptr::null()
    }
}

unsafe extern "C" fn factory_create(
    _: *const clap_plugin_factory,
    host: *const clap_host,
    id: *const c_char,
) -> *const clap_plugin {
    // SAFETY: id is a host-owned C string.
    unsafe {
        if host.is_null() || id.is_null() || CStr::from_ptr(id) != PLUGIN_ID {
            return ptr::null();
        }
        match catch_unwind(|| Instance::new(host)) {
            Ok(Some(i)) => &Box::leak(i).clap,
            _ => ptr::null(),
        }
    }
}

static FACTORY: clap_plugin_factory = clap_plugin_factory {
    get_plugin_count: Some(factory_count),
    get_plugin_descriptor: Some(factory_descriptor),
    create_plugin: Some(factory_create),
};

unsafe extern "C" fn entry_init(_: *const c_char) -> bool {
    true
}
unsafe extern "C" fn entry_deinit() {}
unsafe extern "C" fn entry_get_factory(id: *const c_char) -> *const c_void {
    // SAFETY: host-owned C string.
    if !id.is_null() && unsafe { CStr::from_ptr(id) } == CLAP_PLUGIN_FACTORY_ID {
        (&FACTORY as *const clap_plugin_factory).cast()
    } else {
        ptr::null()
    }
}

#[allow(non_upper_case_globals)]
#[cfg(feature = "export-entry")]
#[unsafe(no_mangle)]
pub static clap_entry: clap_sys::entry::clap_plugin_entry =
    clap_sys::entry::clap_plugin_entry { clap_version: CLAP_VERSION, init: Some(entry_init), deinit: Some(entry_deinit), get_factory: Some(entry_get_factory) };

// The entry points as plain C functions, for the clap-wrapper builds (VST3, AU),
// which link this crate statically and define `clap_entry` in C++.

#[unsafe(no_mangle)]
pub unsafe extern "C" fn terranos_entry_init(path: *const c_char) -> bool {
    // SAFETY: forwarded unchanged from the wrapper's clap_entry.
    unsafe { entry_init(path) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn terranos_entry_deinit() {
    // SAFETY: as above.
    unsafe { entry_deinit() }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn terranos_entry_get_factory(id: *const c_char) -> *const c_void {
    // SAFETY: as above.
    unsafe { entry_get_factory(id) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_steps() {
        assert_eq!(display_name("eng1.pos", "Position"), "Engine 1 Position");
        assert_eq!(display_name("mod.2.9", "Amount"), "Mod LFO 1 > F1 CUT");
        assert_eq!(display_name("fx.delay.time_ms", "Time"), "Delay Time");
        assert_eq!(display_name("fx.delay.on", "Delay"), "Delay On");
        assert_eq!(
            display_name("arp.step3.vel", "Step velocity"),
            "Arp Step 3 Velocity"
        );
        assert_eq!(display_name("arp.on", "Arp"), "Arpeggiator On");
        assert_eq!(display_name("eng2.on", "On"), "Engine 2 On");
        assert!(stepped("eng1.table") && stepped("arp.rate") && stepped("lfo1.div"));
        assert!(!stepped("lfo1.rate") && !stepped("eng1.pos"));
        assert_eq!(format_param("lfo1.div", "", 6.0), "1/4");
        assert_eq!(format_param("f1.cutoff", "Hz", 2400.0), "2.40 kHz");
    }
}

#[cfg(test)]
mod sort_tests {
    use super::*;

    #[test]
    fn events_sort_stably_in_place() {
        let on = |f: usize, n: u8| Event { frame: f, message: MidiMessage::NoteOn { channel: 0, note: n, velocity: 1 } };
        let mut v = vec![on(5, 1), on(0, 2), on(5, 3), on(2, 4), on(0, 5)];
        sort_events(&mut v);
        let got: Vec<(usize, u8)> = v.iter().map(|e| match e.message { MidiMessage::NoteOn { note, .. } => (e.frame, note), _ => (0, 0) }).collect();
        assert_eq!(got, vec![(0, 2), (0, 5), (2, 4), (5, 1), (5, 3)]);
    }
}
