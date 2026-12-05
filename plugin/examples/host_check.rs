//! A minimal CLAP host that exercises the Terranos plugin the way a DAW does:
//! parameters, state, notes, transport, and (with a display) the editor window.
//!
//!     cargo run -p terranos-clap --example host_check [--gui out.png]

use clap_sys::audio_buffer::clap_audio_buffer;
use clap_sys::events::*;
use clap_sys::ext::gui::*;
use clap_sys::ext::params::*;
use clap_sys::ext::state::*;
use clap_sys::factory::plugin_factory::*;
use clap_sys::fixedpoint::CLAP_BEATTIME_FACTOR;
use clap_sys::host::clap_host;
use clap_sys::plugin::clap_plugin;
use clap_sys::process::*;
use clap_sys::stream::*;
use clap_sys::version::CLAP_VERSION;
use std::ffi::{CStr, c_char, c_void};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};

static CALLBACK: AtomicBool = AtomicBool::new(false);

// --- allocation watch: counts allocator calls made inside the plugin's
// `process` (the audio thread), which must be zero
struct Counting;
static AUDIO_ALLOCS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
thread_local! {
    static IN_PROCESS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
fn note_alloc() {
    if IN_PROCESS.try_with(|w| w.get()).unwrap_or(false) {
        AUDIO_ALLOCS.fetch_add(1, Ordering::Relaxed);
    }
}
unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        note_alloc();
        unsafe { std::alloc::System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        note_alloc();
        unsafe { std::alloc::System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: std::alloc::Layout, n: usize) -> *mut u8 {
        note_alloc();
        unsafe { std::alloc::System.realloc(p, l, n) }
    }
}
#[global_allocator]
static ALLOC: Counting = Counting;
static FLUSH: AtomicBool = AtomicBool::new(false);

unsafe extern "C" fn host_ext(_: *const clap_host, id: *const c_char) -> *const c_void {
    let id = unsafe { CStr::from_ptr(id) };
    if id == CLAP_EXT_PARAMS {
        (&HOST_PARAMS as *const clap_host_params).cast()
    } else if id == CLAP_EXT_GUI {
        (&HOST_GUI as *const clap_host_gui).cast()
    } else {
        ptr::null()
    }
}
unsafe extern "C" fn noop(_: *const clap_host) {}
unsafe extern "C" fn callback(_: *const clap_host) {
    CALLBACK.store(true, Ordering::SeqCst);
}
unsafe extern "C" fn rescan(_: *const clap_host, _: u32) {}
unsafe extern "C" fn clear(_: *const clap_host, _: u32, _: u32) {}
unsafe extern "C" fn request_flush(_: *const clap_host) {
    FLUSH.store(true, Ordering::SeqCst);
}
unsafe extern "C" fn gui_resize(_: *const clap_host, w: u32, h: u32) -> bool {
    println!("  host: editor asked for {w}×{h}");
    true
}
unsafe extern "C" fn gui_bool(_: *const clap_host) -> bool {
    true
}
unsafe extern "C" fn gui_closed(_: *const clap_host, _: bool) {}
static HOST_PARAMS: clap_host_params = clap_host_params {
    rescan: Some(rescan),
    clear: Some(clear),
    request_flush: Some(request_flush),
};
static HOST_GUI: clap_host_gui = clap_host_gui {
    resize_hints_changed: Some(noop),
    request_resize: Some(gui_resize),
    request_show: Some(gui_bool),
    request_hide: Some(gui_bool),
    closed: Some(gui_closed),
};

struct HostBox(clap_host);
unsafe impl Sync for HostBox {}
static HOST: HostBox = HostBox(clap_host {
    clap_version: CLAP_VERSION,
    host_data: ptr::null_mut(),
    name: c"host_check".as_ptr(),
    vendor: c"terranos".as_ptr(),
    url: c"".as_ptr(),
    version: c"1".as_ptr(),
    get_extension: Some(host_ext),
    request_restart: Some(noop),
    request_process: Some(noop),
    request_callback: Some(callback),
});

/// Input events for one block.
/// (stored as u64 words so every event is 8-byte aligned, as CLAP requires)
struct Events(Vec<Box<[u64]>>);
unsafe extern "C" fn ev_size(l: *const clap_input_events) -> u32 {
    unsafe {
        let e = &*((*l).ctx as *const Events);
        e.0.len() as u32
    }
}
unsafe extern "C" fn ev_get(l: *const clap_input_events, i: u32) -> *const clap_event_header {
    unsafe {
        let e = &*((*l).ctx as *const Events);
        e.0[i as usize].as_ptr().cast()
    }
}
fn bytes<T>(v: &T) -> Box<[u64]> {
    let mut words = vec![0u64; size_of::<T>().div_ceil(8)];
    unsafe {
        ptr::copy_nonoverlapping(
            (v as *const T).cast::<u8>(),
            words.as_mut_ptr().cast::<u8>(),
            size_of::<T>(),
        )
    };
    words.into()
}
fn note(on: bool, key: i16, time: u32) -> Box<[u64]> {
    bytes(&clap_event_note {
        header: clap_event_header {
            size: size_of::<clap_event_note>() as u32,
            time,
            space_id: CLAP_CORE_EVENT_SPACE_ID,
            type_: if on {
                CLAP_EVENT_NOTE_ON
            } else {
                CLAP_EVENT_NOTE_OFF
            },
            flags: 0,
        },
        note_id: -1,
        port_index: 0,
        channel: 0,
        key,
        velocity: 0.8,
    })
}
fn param(id: u32, value: f64) -> Box<[u64]> {
    bytes(&clap_event_param_value {
        header: clap_event_header {
            size: size_of::<clap_event_param_value>() as u32,
            time: 0,
            space_id: CLAP_CORE_EVENT_SPACE_ID,
            type_: CLAP_EVENT_PARAM_VALUE,
            flags: 0,
        },
        param_id: id,
        cookie: ptr::null_mut(),
        note_id: -1,
        port_index: -1,
        channel: -1,
        key: -1,
        value,
    })
}

struct Out(Vec<(u32, f64)>);
unsafe extern "C" fn out_push(l: *const clap_output_events, h: *const clap_event_header) -> bool {
    unsafe {
        if (*h).type_ == CLAP_EVENT_PARAM_VALUE {
            let e = &*h.cast::<clap_event_param_value>();
            let out = &mut *((*l).ctx as *mut Out);
            out.0.push((e.param_id, e.value));
        }
    }
    true
}

struct Plug {
    p: *const clap_plugin,
}
impl Plug {
    fn ext<T>(&self, id: &CStr) -> &T {
        unsafe { &*((*self.p).get_extension.unwrap())(self.p, id.as_ptr()).cast::<T>() }
    }
    /// Process `frames` with events; returns (L, R, emitted param changes).
    fn process(
        &self,
        frames: usize,
        events: Events,
        tempo: f64,
        beat: f64,
        playing: bool,
    ) -> (Vec<f32>, Vec<f32>, Vec<(u32, f64)>) {
        let mut l = vec![0.0f32; frames];
        let mut r = vec![0.0f32; frames];
        let mut planes = [l.as_mut_ptr(), r.as_mut_ptr()];
        let mut outb = clap_audio_buffer {
            data32: planes.as_mut_ptr(),
            data64: ptr::null_mut(),
            channel_count: 2,
            latency: 0,
            constant_mask: 0,
        };
        let inl = clap_input_events {
            ctx: (&events as *const Events) as *mut c_void,
            size: Some(ev_size),
            get: Some(ev_get),
        };
        // room for every output event, so the host side of try_push doesn't
        // allocate while we're watching the plugin
        let mut out = Out(Vec::with_capacity(4096));
        let outl = clap_output_events {
            ctx: (&mut out as *mut Out).cast(),
            try_push: Some(out_push),
        };
        let transport = clap_event_transport {
            header: clap_event_header {
                size: size_of::<clap_event_transport>() as u32,
                time: 0,
                space_id: CLAP_CORE_EVENT_SPACE_ID,
                type_: CLAP_EVENT_TRANSPORT,
                flags: 0,
            },
            flags: CLAP_TRANSPORT_HAS_TEMPO
                | CLAP_TRANSPORT_HAS_BEATS_TIMELINE
                | if playing {
                    CLAP_TRANSPORT_IS_PLAYING
                } else {
                    0
                },
            song_pos_beats: (beat * CLAP_BEATTIME_FACTOR as f64) as i64,
            song_pos_seconds: 0,
            tempo,
            tempo_inc: 0.0,
            loop_start_beats: 0,
            loop_end_beats: 0,
            loop_start_seconds: 0,
            loop_end_seconds: 0,
            bar_start: 0,
            bar_number: 0,
            tsig_num: 4,
            tsig_denom: 4,
        };
        let proc_ = clap_process {
            steady_time: -1,
            frames_count: frames as u32,
            transport: &transport,
            audio_inputs: ptr::null(),
            audio_outputs: &mut outb,
            audio_inputs_count: 0,
            audio_outputs_count: 1,
            in_events: &inl,
            out_events: &outl,
        };
        IN_PROCESS.with(|w| w.set(true));
        let status = unsafe { ((*self.p).process.unwrap())(self.p, &proc_) };
        IN_PROCESS.with(|w| w.set(false));
        assert_eq!(status, CLAP_PROCESS_CONTINUE);
        (l, r, out.0)
    }
}

fn id_of(plug: &Plug, name: &str) -> u32 {
    let params: &clap_plugin_params = plug.ext(CLAP_EXT_PARAMS);
    let n = unsafe { params.count.unwrap()(plug.p) };
    for i in 0..n {
        let mut info: clap_param_info = unsafe { std::mem::zeroed() };
        unsafe { params.get_info.unwrap()(plug.p, i, &mut info) };
        let s = unsafe { CStr::from_ptr(info.name.as_ptr()) }.to_string_lossy();
        if s == name {
            return info.id;
        }
    }
    panic!("no parameter named {name:?}");
}

fn onsets(x: &[f32], sr: f32) -> Vec<f32> {
    let win = 240;
    let env: Vec<f32> = x
        .chunks(win)
        .map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt())
        .collect();
    let peak = env.iter().cloned().fold(0.0, f32::max);
    let (mut out, mut armed) = (vec![], true);
    for (i, e) in env.iter().enumerate() {
        if armed && *e > peak * 0.5 {
            out.push(i as f32 * win as f32 / sr);
            armed = false;
        } else if *e < peak * 0.15 {
            armed = true;
        }
    }
    out
}

#[allow(dead_code)]
fn main() {
    run(std::env::args()
        .skip_while(|a| a != "--gui")
        .nth(1)
        .as_deref());
}

/// Run every check; `gui_out` also opens the editor and saves a screenshot there.
pub fn run(gui_out: Option<&str>) {
    let entry = &terranos_clap::clap_entry;
    unsafe { assert!(entry.init.unwrap()(c"".as_ptr())) };
    let factory = unsafe {
        &*entry.get_factory.unwrap()(CLAP_PLUGIN_FACTORY_ID.as_ptr()).cast::<clap_plugin_factory>()
    };
    assert_eq!(unsafe { factory.get_plugin_count.unwrap()(factory) }, 1);
    let desc = unsafe { &*factory.get_plugin_descriptor.unwrap()(factory, 0) };
    println!(
        "plugin: {} ({})",
        unsafe { CStr::from_ptr(desc.name) }.to_string_lossy(),
        unsafe { CStr::from_ptr(desc.id) }.to_string_lossy()
    );
    let p = unsafe { factory.create_plugin.unwrap()(factory, &HOST.0, desc.id) };
    assert!(!p.is_null());
    let plug = Plug { p };
    unsafe { assert!(((*p).init.unwrap())(p)) };

    // --- parameters
    let params: &clap_plugin_params = plug.ext(CLAP_EXT_PARAMS);
    let n = unsafe { params.count.unwrap()(p) };
    let mut ids = std::collections::HashSet::new();
    for i in 0..n {
        let mut info: clap_param_info = unsafe { std::mem::zeroed() };
        assert!(unsafe { params.get_info.unwrap()(p, i, &mut info) });
        assert!(ids.insert(info.id), "duplicate id");
    }
    let cutoff = id_of(&plug, "Filter 1 Cutoff");
    let mut buf = [0 as c_char; 64];
    unsafe { params.value_to_text.unwrap()(p, cutoff, 2400.0, buf.as_mut_ptr(), 64) };
    let mut v = 0.0;
    unsafe { params.text_to_value.unwrap()(p, cutoff, c"1.5 kHz".as_ptr(), &mut v) };
    println!(
        "params: {n} unique ids · cutoff 2400 shows {:?} · \"1.5 kHz\" parses to {v}",
        unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy()
    );
    assert_eq!(v, 1500.0);

    // --- audio
    let sr = 48_000.0;
    unsafe {
        assert!(((*p).activate.unwrap())(p, sr, 32, 512));
        assert!(((*p).start_processing.unwrap())(p));
    }
    let (l, _, _) = plug.process(
        512,
        Events(vec![note(true, 60, 0), note(true, 64, 100)]),
        120.0,
        0.0,
        false,
    );
    let mut all = l;
    for _ in 0..40 {
        all.extend(plug.process(512, Events(vec![]), 120.0, 0.0, false).0);
    }
    let rms = (all.iter().map(|x| x * x).sum::<f32>() / all.len() as f32).sqrt();
    println!("audio: chord rms {rms:.3}");
    assert!(rms > 0.01 && all.iter().all(|x| x.is_finite()));
    plug.process(
        512,
        Events(vec![note(false, 60, 0), note(false, 64, 0)]),
        120.0,
        0.0,
        false,
    );

    // --- host tempo drives the arpeggiator: 1/16 at 150 BPM = 100 ms
    let ids_arp = [
        (id_of(&plug, "Arpeggiator On"), 1.0),
        (id_of(&plug, "Amp Sustain"), 0.0),
        (id_of(&plug, "Amp Decay"), 0.03),
        (id_of(&plug, "Amp Release"), 0.01),
        (id_of(&plug, "Delay On"), 0.0),
        (id_of(&plug, "Reverb On"), 0.0),
    ];
    let evs: Vec<_> = ids_arp.iter().map(|(i, v)| param(*i, *v)).collect();
    let (_, _, echoed) = plug.process(512, Events(evs), 150.0, 0.0, true);
    assert!(echoed.is_empty(), "host-set values must not be echoed back");
    let mut beat = 512.0 / sr * 150.0 / 60.0;
    let mut audio = vec![];
    let mut first = true;
    // start the transport, hold a note for 48 blocks
    for _ in 0..48 {
        let ev = if first {
            vec![note(true, 60, 0)]
        } else {
            vec![]
        };
        first = false;
        audio.extend(plug.process(512, Events(ev), 150.0, beat, true).0);
        beat += 512.0 / sr * 150.0 / 60.0;
    }
    // --- a busy block: many unsorted notes (the plugin sorts them) and
    // parameter changes, none of which may allocate on the audio thread
    let busy: Vec<_> = (0..400u32).map(|k| note(k % 3 != 2, 40 + (k * 7 % 40) as i16, 399 - k)).chain([param(id_of(&plug, "Filter 1 Cutoff"), 900.0)]).collect();
    plug.process(512, Events(busy), 150.0, beat, true);
    let allocs = AUDIO_ALLOCS.load(Ordering::Relaxed);
    println!("audio thread: {allocs} allocator calls");
    assert_eq!(allocs, 0, "the plugin allocated or freed memory in process()");
    let on = onsets(&audio, sr as f32);
    let gaps: Vec<f32> = on.windows(2).map(|w| w[1] - w[0]).collect();
    println!(
        "arp: {} steps, gaps {:?}",
        on.len(),
        gaps.iter()
            .map(|g| format!("{:.0} ms", g * 1000.0))
            .collect::<Vec<_>>()
    );
    assert!(on.len() >= 4 && gaps.iter().all(|g| (g - 0.1).abs() < 0.008));

    // --- state round trip
    let state: &clap_plugin_state = plug.ext(CLAP_EXT_STATE);
    unsafe extern "C" fn w(s: *const clap_ostream, b: *const c_void, n: u64) -> i64 {
        unsafe {
            let v = &mut *((*s).ctx as *mut Vec<u8>);
            v.extend_from_slice(std::slice::from_raw_parts(b.cast::<u8>(), n as usize));
        }
        n as i64
    }
    let mut saved: Vec<u8> = vec![];
    let os = clap_ostream {
        ctx: (&mut saved as *mut Vec<u8>).cast(),
        write: Some(w),
    };
    unsafe {
        ((*p).stop_processing.unwrap())(p);
        assert!(state.save.unwrap()(p, &os));
    }
    let mut v_arp = 0.0;
    unsafe { params.get_value.unwrap()(p, ids_arp[0].0, &mut v_arp) };
    // change the arp off through the host, then reload the state
    unsafe { ((*p).start_processing.unwrap())(p) };
    plug.process(
        64,
        Events(vec![param(ids_arp[0].0, 0.0)]),
        150.0,
        0.0,
        false,
    );
    unsafe { ((*p).stop_processing.unwrap())(p) };
    struct Reader(Vec<u8>, usize);
    unsafe extern "C" fn rd(s: *const clap_istream, b: *mut c_void, n: u64) -> i64 {
        unsafe {
            let r = &mut *((*s).ctx as *mut Reader);
            let k = (r.0.len() - r.1).min(n as usize);
            ptr::copy_nonoverlapping(r.0[r.1..].as_ptr(), b.cast(), k);
            r.1 += k;
            k as i64
        }
    }
    let mut reader = Reader(saved.clone(), 0);
    let is = clap_istream {
        ctx: (&mut reader as *mut Reader).cast(),
        read: Some(rd),
    };
    assert!(unsafe { state.load.unwrap()(p, &is) });
    let mut back = 0.0;
    unsafe { params.get_value.unwrap()(p, ids_arp[0].0, &mut back) };
    println!(
        "state: {} bytes · arp {v_arp} → off → reloaded {back}",
        saved.len()
    );
    assert_eq!(back, v_arp);
    // after a load nothing is echoed back
    unsafe { ((*p).start_processing.unwrap())(p) };
    let (_, _, echoed) = plug.process(64, Events(vec![]), 150.0, 0.0, false);
    assert!(
        echoed.is_empty(),
        "state load echoed {} values",
        echoed.len()
    );

    // --- editor
    if let Some(path) = gui_out {
        gui(&plug, path);
    }
    unsafe {
        ((*p).stop_processing.unwrap())(p);
        ((*p).deactivate.unwrap())(p);
        ((*p).destroy.unwrap())(p);
        entry.deinit.unwrap()();
    }
    println!("OK");
}

fn gui(plug: &Plug, path: &str) {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::*;
    use x11rb::wrapper::ConnectionExt as _;
    let p = plug.p;
    let g: &clap_plugin_gui = plug.ext(CLAP_EXT_GUI);
    unsafe {
        assert!(g.is_api_supported.unwrap()(
            p,
            CLAP_WINDOW_API_X11.as_ptr(),
            false
        ));
        assert!(g.create.unwrap()(p, CLAP_WINDOW_API_X11.as_ptr(), false));
        g.set_scale.unwrap()(p, 1.0);
    }
    let (mut w, mut h) = (0, 0);
    unsafe { assert!(g.get_size.unwrap()(p, &mut w, &mut h)) };
    println!("gui: size {w}×{h}");
    let (conn, screen) = x11rb::connect(None).expect("X display");
    let root = conn.setup().roots[screen].root;
    let win = conn.generate_id().unwrap();
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        win,
        root,
        0,
        0,
        w as u16,
        h as u16,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new().background_pixel(0x202020),
    )
    .unwrap();
    conn.map_window(win).unwrap();
    conn.sync().unwrap();
    let cw = clap_window {
        api: CLAP_WINDOW_API_X11.as_ptr(),
        specific: clap_window_handle { x11: win as _ },
    };
    unsafe {
        assert!(g.set_parent.unwrap()(p, &cw), "set_parent failed");
        assert!(g.show.unwrap()(p));
    }
    // pump the main thread like a host would, playing a chord so the meters move
    unsafe { ((*p).start_processing.unwrap())(p) };
    let start = std::time::Instant::now();
    let mut held = false;
    while start.elapsed().as_secs_f32() < 4.0 {
        if CALLBACK.swap(false, Ordering::SeqCst) {
            unsafe { ((*p).on_main_thread.unwrap())(p) };
        }
        let ev = if !held {
            vec![note(true, 57, 0), note(true, 64, 0), note(true, 69, 0)]
        } else {
            vec![]
        };
        held = true;
        plug.process(512, Events(ev), 120.0, 0.0, false);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let _ = std::process::Command::new("import")
        .args(["-window", &win.to_string(), path])
        .status();
    println!(
        "gui: screenshot {path} · host flush requested: {}",
        FLUSH.load(Ordering::SeqCst)
    );
    unsafe {
        g.destroy.unwrap()(p);
    }
}
