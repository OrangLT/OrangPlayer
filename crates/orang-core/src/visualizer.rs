use crate::spectrum;
pub use crate::spectrum::{BARS, RATE, WINDOW};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::sync::atomic::AtomicPtr;

#[cfg(windows)]
#[path = "visualizer_win.rs"]
mod wasapi;

struct Tap {
    #[cfg(unix)]
    stream: *mut pulse::pa_stream,
    ring: Vec<f32>,
    pos: usize,
    last: Option<Instant>,
    ready: bool,
}

// SAFETY: the stream is only touched under the mainloop lock
unsafe impl Send for Tap {}

impl Tap {
    fn new(#[cfg(unix)] stream: *mut pulse::pa_stream) -> Self {
        Self {
            #[cfg(unix)]
            stream,
            ring: vec![0.0; WINDOW],
            pos: 0,
            last: None,
            ready: false,
        }
    }
}

struct TickerHandle {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

#[cfg(unix)]
struct PulseSession {
    pa_loop: *mut pulse::pa_threaded_mainloop,
    ctx: *mut pulse::pa_context,
    userdata: *const VisualizerInner,
}

#[cfg(unix)]
unsafe impl Send for PulseSession {}

struct ControlState {
    holders: HashSet<String>,
    ticker: Option<TickerHandle>,
    #[cfg(unix)]
    pulse: Option<PulseSession>,
}

struct VisualizerInner {
    running: AtomicBool,
    gain_bits: AtomicU64,
    bars: Mutex<[f32; BARS]>,
    // the bars before the last tick, and when that was
    before: Mutex<([f32; BARS], Instant)>,
    taps: Mutex<HashMap<u32, Tap>>,
    control: Mutex<ControlState>,
    /// the sound server went away
    #[cfg(unix)]
    pa_lost: AtomicBool,
    #[cfg(unix)]
    server: Option<std::ffi::CString>,
    #[cfg(unix)]
    pa_ctx: AtomicPtr<pulse::pa_context>,
    #[cfg(unix)]
    pa_userdata: AtomicPtr<std::ffi::c_void>,
}

pub struct Visualizer {
    inner: Arc<VisualizerInner>,
}

impl std::fmt::Debug for Visualizer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Visualizer")
            .field("running", &self.running())
            .finish()
    }
}

impl Default for Visualizer {
    fn default() -> Self {
        Self::new()
    }
}

const TICK: Duration = Duration::from_millis(16);

impl Visualizer {
    pub fn new() -> Self {
        Self::on_server(
            #[cfg(unix)]
            None,
        )
    }

    fn on_server(#[cfg(unix)] server: Option<std::ffi::CString>) -> Self {
        Self {
            inner: Arc::new(VisualizerInner {
                running: AtomicBool::new(false),
                gain_bits: AtomicU64::new(1.0f64.to_bits()),
                bars: Mutex::new([0.0; BARS]),
                before: Mutex::new(([0.0; BARS], Instant::now())),
                taps: Mutex::new(HashMap::new()),
                control: Mutex::new(ControlState {
                    holders: HashSet::new(),
                    ticker: None,
                    #[cfg(unix)]
                    pulse: None,
                }),
                #[cfg(unix)]
                pa_lost: AtomicBool::new(false),
                #[cfg(unix)]
                server,
                #[cfg(unix)]
                pa_ctx: AtomicPtr::new(std::ptr::null_mut()),
                #[cfg(unix)]
                pa_userdata: AtomicPtr::new(std::ptr::null_mut()),
            }),
        }
    }

    /// captures only while somebody holds it
    pub fn hold(&self, holder: &str, on: bool) {
        if holder.is_empty() {
            return;
        }
        let mut ctrl = self.inner.control.lock().unwrap();
        let changed = if on {
            ctrl.holders.insert(holder.to_string())
        } else {
            ctrl.holders.remove(holder)
        };
        if !changed {
            return;
        }
        let want = !ctrl.holders.is_empty();
        let was = self.inner.running.load(Ordering::SeqCst);
        if want == was {
            return;
        }
        self.inner.running.store(want, Ordering::SeqCst);
        if want {
            self.inner.start_locked(&mut ctrl);
        } else {
            self.inner.stop_locked(&mut ctrl);
        }
    }

    /// the same cubic curve as in mpv and librespot
    pub fn set_playback_gain(&self, muted: bool, volume: f64) {
        let gain = if muted {
            0.0
        } else {
            (volume.max(0.0) / 100.0).powi(3)
        };
        self.inner
            .gain_bits
            .store(gain.to_bits(), Ordering::Relaxed);
    }

    pub fn running(&self) -> bool {
        self.inner.running.load(Ordering::SeqCst)
    }

    pub fn bars(&self) -> [f32; BARS] {
        *self.inner.bars.lock().unwrap()
    }

    pub fn levels(&self, n: usize, peak: bool) -> Vec<f32> {
        // the ticks and the screen run at their own pace, in between keeps the motion even
        let before = self.inner.before.lock().unwrap();
        let mut bars = self.bars();
        let t = (before.1.elapsed().as_secs_f32() / TICK.as_secs_f32()).min(1.0);
        for (v, old) in bars.iter_mut().zip(before.0) {
            *v = old + (*v - old) * t;
        }
        drop(before);
        spectrum::buckets(&bars, n, peak)
    }

    pub fn tick(&self) {
        self.inner.tick();
    }

    /// mono, 48 kHz
    pub fn push_samples(&self, tap_id: u32, samples: &[f32]) {
        let mut taps = self.inner.taps.lock().unwrap();
        let tap = taps.entry(tap_id).or_insert_with(|| {
            Tap::new(
                #[cfg(unix)]
                std::ptr::null_mut(),
            )
        });
        for &s in samples {
            tap.ring[tap.pos] = s;
            tap.pos = (tap.pos + 1) % WINDOW;
        }
        tap.last = Some(Instant::now());
        tap.ready = true;
    }
}

impl Drop for Visualizer {
    fn drop(&mut self) {
        let mut ctrl = self.inner.control.lock().unwrap();
        self.inner.running.store(false, Ordering::SeqCst);
        ctrl.holders.clear();
        self.inner.stop_locked(&mut ctrl);
    }
}

impl VisualizerInner {
    fn tick(&self) {
        let mut mix = vec![0.0f32; WINDOW];
        let mut any = false;
        {
            let taps = self.taps.lock().unwrap();
            let now = Instant::now();
            for t in taps.values() {
                let Some(last) = t.last else {
                    continue;
                };
                if now.duration_since(last) > Duration::from_millis(200) {
                    continue;
                }
                any = true;
                for i in 0..WINDOW {
                    mix[i] += t.ring[(t.pos + i) % WINDOW];
                }
            }
        }

        let gain = f64::from_bits(self.gain_bits.load(Ordering::Relaxed));
        if gain < 1e-6 {
            mix.fill(0.0);
        }

        let mut before = self.before.lock().unwrap();
        let mut bars = self.bars.lock().unwrap();
        *before = (*bars, Instant::now());
        if (!any || gain < 1e-6) && bars.iter().all(|&v| v < 0.001) {
            return;
        }
        let target = spectrum::analyze(&mix, gain.max(1e-6));
        for b in 0..BARS {
            let rate = if target[b] > bars[b] { 0.6f32 } else { 0.12f32 };
            bars[b] += (target[b] - bars[b]) * rate;
        }
    }

    fn start_locked(self: &Arc<Self>, ctrl: &mut ControlState) {
        #[cfg(unix)]
        self.start_pulse_locked(ctrl);

        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let weak: Weak<VisualizerInner> = Arc::downgrade(self);
        #[cfg(windows)]
        wasapi::start(Arc::clone(&stop), weak.clone());
        let join = std::thread::Builder::new()
            .name("orang-visualizer-tick".into())
            .spawn(move || {
                #[cfg(unix)]
                let mut tried = Instant::now();
                while !stop_flag.load(Ordering::Relaxed) {
                    std::thread::sleep(TICK);
                    if stop_flag.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Some(inner) = weak.upgrade() {
                        inner.tick();
                        #[cfg(unix)]
                        inner.reconnect_pulse(&mut tried);
                    } else {
                        break;
                    }
                }
            })
            .ok();
        ctrl.ticker = Some(TickerHandle { stop, join });
    }

    fn stop_locked(&self, ctrl: &mut ControlState) {
        if let Some(mut ticker) = ctrl.ticker.take() {
            ticker.stop.store(true, Ordering::SeqCst);
            if let Some(handle) = ticker.join.take() {
                let _ = handle.join();
            }
        }

        #[cfg(unix)]
        self.stop_pulse_locked(ctrl);

        #[cfg(not(unix))]
        {
            self.taps.lock().unwrap().clear();
        }

        self.bars.lock().unwrap().fill(0.0);
    }
}

#[cfg(unix)]
#[allow(non_camel_case_types)]
mod pulse {
    use super::*;
    use std::ffi::{c_char, c_int, c_uint, c_void, CStr};
    use std::mem::ManuallyDrop;
    use std::ptr;

    pub const PA_CHANNELS_MAX: usize = 32;
    pub const PA_CONTEXT_READY: c_int = 4;
    pub const PA_CONTEXT_FAILED: c_int = 5;
    pub const PA_CONTEXT_NOFLAGS: c_uint = 0x0000;
    pub const PA_SUBSCRIPTION_MASK_SINK_INPUT: c_uint = 0x0004;
    pub const PA_SUBSCRIPTION_EVENT_REMOVE: c_uint = 0x0020;
    pub const PA_SUBSCRIPTION_EVENT_TYPE_MASK: c_uint = 0x0030;
    pub const PA_STREAM_READY: c_int = 2;
    pub const PA_STREAM_FAILED: c_int = 3;
    pub const PA_STREAM_TERMINATED: c_int = 4;
    pub const PA_STREAM_DONT_MOVE: c_uint = 0x0200;
    pub const PA_STREAM_ADJUST_LATENCY: c_uint = 0x2000;

    #[cfg(target_endian = "big")]
    pub const PA_SAMPLE_FLOAT32NE: c_int = 6;
    #[cfg(not(target_endian = "big"))]
    pub const PA_SAMPLE_FLOAT32NE: c_int = 5;

    #[repr(C)]
    pub struct pa_threaded_mainloop {
        _private: [u8; 0],
    }
    #[repr(C)]
    pub struct pa_mainloop_api {
        _private: [u8; 0],
    }
    #[repr(C)]
    pub struct pa_context {
        _private: [u8; 0],
    }
    #[repr(C)]
    pub struct pa_stream {
        _private: [u8; 0],
    }
    #[repr(C)]
    pub struct pa_operation {
        _private: [u8; 0],
    }
    #[repr(C)]
    pub struct pa_proplist {
        _private: [u8; 0],
    }
    #[repr(C)]
    pub struct pa_spawn_api {
        _private: [u8; 0],
    }
    #[repr(C)]
    pub struct pa_format_info {
        _private: [u8; 0],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct pa_sample_spec {
        pub format: c_int,
        pub rate: u32,
        pub channels: u8,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct pa_channel_map {
        pub channels: u8,
        pub map: [c_int; PA_CHANNELS_MAX],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct pa_cvolume {
        pub channels: u8,
        pub values: [u32; PA_CHANNELS_MAX],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct pa_buffer_attr {
        pub maxlength: u32,
        pub tlength: u32,
        pub prebuf: u32,
        pub minreq: u32,
        pub fragsize: u32,
    }

    #[repr(C)]
    pub struct pa_sink_input_info {
        pub index: u32,
        pub name: *const c_char,
        pub owner_module: u32,
        pub client: u32,
        pub sink: u32,
        pub sample_spec: pa_sample_spec,
        pub channel_map: pa_channel_map,
        pub volume: pa_cvolume,
        pub buffer_usec: u64,
        pub sink_usec: u64,
        pub resample_method: *const c_char,
        pub driver: *const c_char,
        pub mute: c_int,
        pub proplist: *mut pa_proplist,
        pub corked: c_int,
        pub has_volume: c_int,
        pub volume_writable: c_int,
        pub format: *mut pa_format_info,
    }

    pub type pa_context_notify_cb_t = Option<unsafe extern "C" fn(*mut pa_context, *mut c_void)>;
    pub type pa_context_subscribe_cb_t =
        Option<unsafe extern "C" fn(*mut pa_context, c_uint, u32, *mut c_void)>;
    pub type pa_context_success_cb_t =
        Option<unsafe extern "C" fn(*mut pa_context, c_int, *mut c_void)>;
    pub type pa_sink_input_info_cb_t =
        Option<unsafe extern "C" fn(*mut pa_context, *const pa_sink_input_info, c_int, *mut c_void)>;
    pub type pa_stream_request_cb_t =
        Option<unsafe extern "C" fn(*mut pa_stream, usize, *mut c_void)>;
    pub type pa_stream_notify_cb_t = Option<unsafe extern "C" fn(*mut pa_stream, *mut c_void)>;

    unsafe extern "C" {
        pub fn pa_threaded_mainloop_new() -> *mut pa_threaded_mainloop;
        pub fn pa_threaded_mainloop_free(m: *mut pa_threaded_mainloop);
        pub fn pa_threaded_mainloop_start(m: *mut pa_threaded_mainloop) -> c_int;
        pub fn pa_threaded_mainloop_stop(m: *mut pa_threaded_mainloop);
        pub fn pa_threaded_mainloop_lock(m: *mut pa_threaded_mainloop);
        pub fn pa_threaded_mainloop_unlock(m: *mut pa_threaded_mainloop);
        pub fn pa_threaded_mainloop_get_api(m: *mut pa_threaded_mainloop) -> *mut pa_mainloop_api;

        pub fn pa_context_new(
            mainloop: *mut pa_mainloop_api,
            name: *const c_char,
        ) -> *mut pa_context;
        pub fn pa_context_unref(c: *mut pa_context);
        pub fn pa_context_set_state_callback(
            c: *mut pa_context,
            cb: pa_context_notify_cb_t,
            userdata: *mut c_void,
        );
        pub fn pa_context_get_state(c: *const pa_context) -> c_int;
        pub fn pa_context_connect(
            c: *mut pa_context,
            server: *const c_char,
            flags: c_uint,
            api: *const pa_spawn_api,
        ) -> c_int;
        pub fn pa_context_disconnect(c: *mut pa_context);
        pub fn pa_context_set_subscribe_callback(
            c: *mut pa_context,
            cb: pa_context_subscribe_cb_t,
            userdata: *mut c_void,
        );
        pub fn pa_context_subscribe(
            c: *mut pa_context,
            m: c_uint,
            cb: pa_context_success_cb_t,
            userdata: *mut c_void,
        ) -> *mut pa_operation;
        pub fn pa_context_get_sink_input_info_list(
            c: *mut pa_context,
            cb: pa_sink_input_info_cb_t,
            userdata: *mut c_void,
        ) -> *mut pa_operation;

        pub fn pa_stream_new(
            c: *mut pa_context,
            name: *const c_char,
            ss: *const pa_sample_spec,
            map: *const pa_channel_map,
        ) -> *mut pa_stream;
        pub fn pa_stream_unref(s: *mut pa_stream);
        pub fn pa_stream_get_state(s: *const pa_stream) -> c_int;
        pub fn pa_stream_connect_record(
            s: *mut pa_stream,
            dev: *const c_char,
            attr: *const pa_buffer_attr,
            flags: c_uint,
        ) -> c_int;
        pub fn pa_stream_disconnect(s: *mut pa_stream) -> c_int;
        pub fn pa_stream_peek(
            s: *mut pa_stream,
            data: *mut *const c_void,
            nbytes: *mut usize,
        ) -> c_int;
        pub fn pa_stream_drop(s: *mut pa_stream) -> c_int;
        pub fn pa_stream_set_state_callback(
            s: *mut pa_stream,
            cb: pa_stream_notify_cb_t,
            userdata: *mut c_void,
        );
        pub fn pa_stream_set_read_callback(
            s: *mut pa_stream,
            cb: pa_stream_request_cb_t,
            userdata: *mut c_void,
        );
        pub fn pa_stream_set_monitor_stream(s: *mut pa_stream, sink_input_idx: u32) -> c_int;
        pub fn pa_stream_get_monitor_stream(s: *const pa_stream) -> u32;

        pub fn pa_proplist_gets(p: *const pa_proplist, key: *const c_char) -> *const c_char;
        pub fn pa_operation_unref(o: *mut pa_operation);
    }

    pub fn ours(pid: i32) -> bool {
        let me = unsafe { libc::getpid() };
        if pid == me {
            return true;
        }
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            return false;
        };
        let Some(close) = stat.rfind(')') else {
            return false;
        };
        let mut parts = stat[close + 1..].split_whitespace();
        let _state = parts.next();
        parts
            .next()
            .and_then(|s| s.parse::<i32>().ok())
            .is_some_and(|ppid| ppid == me)
    }

    unsafe fn with_inner(userdata: *mut c_void, f: impl FnOnce(&VisualizerInner)) {
        if userdata.is_null() {
            return;
        }
        let weak = ManuallyDrop::new(unsafe { Weak::from_raw(userdata as *const VisualizerInner) });
        if let Some(arc) = weak.upgrade() {
            f(&arc);
        }
    }

    unsafe extern "C" fn context_state_cb(c: *mut pa_context, userdata: *mut c_void) {
        unsafe {
            let state = pa_context_get_state(c);
            if state == PA_CONTEXT_FAILED {
                with_inner(userdata, |v| v.pa_lost.store(true, Ordering::Release));
            }
            if state != PA_CONTEXT_READY {
                return;
            }
            with_inner(userdata, |v| {
                pa_context_set_subscribe_callback(c, Some(subscribe_cb), userdata);
                let op = pa_context_subscribe(c, PA_SUBSCRIPTION_MASK_SINK_INPUT, None, ptr::null_mut());
                if !op.is_null() {
                    pa_operation_unref(op);
                }
                v.rescan_pulse();
            });
        }
    }

    unsafe extern "C" fn subscribe_cb(
        _c: *mut pa_context,
        e: c_uint,
        idx: u32,
        userdata: *mut c_void,
    ) {
        unsafe {
            with_inner(userdata, |v| {
                if (e & PA_SUBSCRIPTION_EVENT_TYPE_MASK) == PA_SUBSCRIPTION_EVENT_REMOVE {
                    v.untap_pulse(idx, false);
                } else {
                    v.rescan_pulse();
                }
            });
        }
    }

    unsafe extern "C" fn sink_input_cb(
        _c: *mut pa_context,
        info: *const pa_sink_input_info,
        eol: c_int,
        userdata: *mut c_void,
    ) {
        if eol != 0 || info.is_null() {
            return;
        }
        unsafe {
            let i = &*info;
            let pid_ptr = if !i.proplist.is_null() {
                pa_proplist_gets(i.proplist, c"application.process.id".as_ptr())
            } else {
                ptr::null()
            };
            let name_ptr = if !i.proplist.is_null() {
                pa_proplist_gets(i.proplist, c"application.name".as_ptr())
            } else {
                ptr::null()
            };

            let matched = if !pid_ptr.is_null() {
                CStr::from_ptr(pid_ptr)
                    .to_str()
                    .ok()
                    .and_then(|s| s.parse::<i32>().ok())
                    .is_some_and(ours)
            } else if !name_ptr.is_null() {
                CStr::from_ptr(name_ptr).to_str().ok() == Some("orangplayer")
            } else {
                false
            };

            if matched {
                with_inner(userdata, |v| {
                    v.tap_pulse(i.index);
                });
            }
        }
    }

    unsafe extern "C" fn stream_read_cb(s: *mut pa_stream, _nbytes: usize, userdata: *mut c_void) {
        unsafe {
            with_inner(userdata, |v| {
                let mut data: *const c_void = ptr::null();
                let mut bytes: usize = 0;
                while pa_stream_peek(s, &mut data, &mut bytes) == 0 && bytes > 0 {
                    if !data.is_null() {
                        let sink_input = pa_stream_get_monitor_stream(s);
                        let mut taps = v.taps.lock().unwrap();
                        if let Some(t) = taps.get_mut(&sink_input) {
                            let raw = std::slice::from_raw_parts(data as *const u8, bytes);
                            for chunk in raw.chunks_exact(4) {
                                t.ring[t.pos] =
                                    f32::from_ne_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                                t.pos = (t.pos + 1) % WINDOW;
                            }
                            t.last = Some(Instant::now());
                        }
                    }
                    pa_stream_drop(s);
                }
            });
        }
    }

    unsafe extern "C" fn stream_state_cb(s: *mut pa_stream, userdata: *mut c_void) {
        unsafe {
            with_inner(userdata, |v| {
                let st = pa_stream_get_state(s);
                let sink_input = pa_stream_get_monitor_stream(s);
                if st == PA_STREAM_READY {
                    let mut taps = v.taps.lock().unwrap();
                    if let Some(t) = taps.get_mut(&sink_input) {
                        t.ready = true;
                    }
                } else if st == PA_STREAM_FAILED || st == PA_STREAM_TERMINATED {
                    v.untap_pulse(sink_input, true);
                }
            });
        }
    }

    impl VisualizerInner {
        pub(super) fn start_pulse_locked(self: &Arc<Self>, ctrl: &mut ControlState) {
            unsafe {
                let pa_loop = pa_threaded_mainloop_new();
                if pa_loop.is_null() {
                    return;
                }
                let api = pa_threaded_mainloop_get_api(pa_loop);
                let ctx = pa_context_new(api, c"orangplayer visualizer".as_ptr());
                if ctx.is_null() {
                    pa_threaded_mainloop_free(pa_loop);
                    return;
                }
                let userdata = Weak::into_raw(Arc::downgrade(self));
                self.pa_ctx.store(ctx, Ordering::Release);
                self.pa_userdata
                    .store(userdata as *mut c_void, Ordering::Release);

                pa_context_set_state_callback(ctx, Some(context_state_cb), userdata as *mut c_void);
                pa_context_connect(ctx, self.server.as_ref().map_or(ptr::null(), |s| s.as_ptr()), PA_CONTEXT_NOFLAGS, ptr::null());
                pa_threaded_mainloop_start(pa_loop);

                ctrl.pulse = Some(PulseSession {
                    pa_loop,
                    ctx,
                    userdata,
                });
            }
        }

        /// tries every 2 seconds until the sound server is back
        pub(super) fn reconnect_pulse(self: &Arc<Self>, tried: &mut Instant) {
            if !self.pa_lost.load(Ordering::Acquire) || tried.elapsed() < Duration::from_secs(2) {
                return;
            }
            // whoever stops us holds this lock and waits for our thread
            let Ok(mut ctrl) = self.control.try_lock() else { return };
            *tried = Instant::now();
            self.stop_pulse_locked(&mut ctrl);
            self.pa_lost.store(false, Ordering::Release);
            self.start_pulse_locked(&mut ctrl);
        }

        pub(super) fn stop_pulse_locked(&self, ctrl: &mut ControlState) {
            let Some(session) = ctrl.pulse.take() else {
                self.taps.lock().unwrap().clear();
                return;
            };
            unsafe {
                pa_threaded_mainloop_lock(session.pa_loop);
                self.pa_ctx.store(ptr::null_mut(), Ordering::Release);
                self.pa_userdata.store(ptr::null_mut(), Ordering::Release);
                loop {
                    let next_key = self.taps.lock().unwrap().keys().next().copied();
                    match next_key {
                        Some(k) => self.untap_pulse(k, false),
                        None => break,
                    }
                }
                pa_context_set_state_callback(session.ctx, None, ptr::null_mut());
                pa_context_set_subscribe_callback(session.ctx, None, ptr::null_mut());
                pa_context_disconnect(session.ctx);
                pa_context_unref(session.ctx);
                pa_threaded_mainloop_unlock(session.pa_loop);
                pa_threaded_mainloop_stop(session.pa_loop);
                pa_threaded_mainloop_free(session.pa_loop);
                drop(Weak::from_raw(session.userdata));
            }
        }

        // the mainloop lock is held in everything below

        fn rescan_pulse(&self) {
            let ctx = self.pa_ctx.load(Ordering::Acquire);
            let ud = self.pa_userdata.load(Ordering::Acquire);
            if ctx.is_null() || ud.is_null() {
                return;
            }
            unsafe {
                let op = pa_context_get_sink_input_info_list(ctx, Some(sink_input_cb), ud);
                if !op.is_null() {
                    pa_operation_unref(op);
                }
            }
        }

        fn tap_pulse(&self, sink_input: u32) {
            if self.taps.lock().unwrap().contains_key(&sink_input) {
                return;
            }
            let ctx = self.pa_ctx.load(Ordering::Acquire);
            let ud = self.pa_userdata.load(Ordering::Acquire);
            if ctx.is_null() || ud.is_null() {
                return;
            }
            unsafe {
                let spec = pa_sample_spec {
                    format: PA_SAMPLE_FLOAT32NE,
                    rate: RATE as u32,
                    channels: 1,
                };
                let s = pa_stream_new(ctx, c"visualizer".as_ptr(), &spec, ptr::null());
                if s.is_null() {
                    return;
                }
                pa_stream_set_monitor_stream(s, sink_input);
                {
                    let mut taps = self.taps.lock().unwrap();
                    taps.insert(sink_input, Tap::new(s));
                }
                pa_stream_set_read_callback(s, Some(stream_read_cb), ud);
                pa_stream_set_state_callback(s, Some(stream_state_cb), ud);
                let attr = pa_buffer_attr {
                    maxlength: u32::MAX,
                    tlength: u32::MAX,
                    prebuf: u32::MAX,
                    minreq: u32::MAX,
                    fragsize: (512 * std::mem::size_of::<f32>()) as u32,
                };
                pa_stream_connect_record(
                    s,
                    ptr::null(),
                    &attr,
                    PA_STREAM_DONT_MOVE | PA_STREAM_ADJUST_LATENCY,
                );
            }
        }

        fn untap_pulse(&self, sink_input: u32, failed: bool) {
            let removed = self.taps.lock().unwrap().remove(&sink_input);
            let Some(tap) = removed else {
                return;
            };
            if !tap.stream.is_null() {
                unsafe {
                    pa_stream_set_read_callback(tap.stream, None, ptr::null_mut());
                    pa_stream_set_state_callback(tap.stream, None, ptr::null_mut());
                    if !failed {
                        pa_stream_disconnect(tap.stream);
                    }
                    pa_stream_unref(tap.stream);
                }
            }
            // the stream moved to another sink and its monitor died, follow it
            if failed && tap.ready {
                self.rescan_pulse();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    fn sine(hz: f64, amp: f64) -> Vec<f32> {
        (0..WINDOW)
            .map(|i| (amp * (2.0 * PI * hz * i as f64 / RATE as f64).sin()) as f32)
            .collect()
    }

    #[cfg(unix)]
    #[test]
    fn connects_again_when_the_sound_server_is_gone() {
        let path = std::env::temp_dir().join(format!("orang_pa_{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let server = std::os::unix::net::UnixListener::bind(&path).unwrap();
        server.set_nonblocking(true).unwrap();
        let vis = Visualizer::on_server(Some(std::ffi::CString::new(format!("unix:{}", path.display())).unwrap()));
        vis.hold("page", true);
        // a server that hangs up on everyone
        let start = Instant::now();
        let mut calls = 0;
        while calls < 2 && start.elapsed() < Duration::from_secs(10) {
            calls += server.accept().is_ok() as u32;
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(calls, 2);
        drop(vis);
        let _ = std::fs::remove_file(&path);
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "needs a sound server and pacat"]
    fn sound_is_read_after_a_stream_ends() {
        let file = std::env::temp_dir().join(format!("orang_sine_{}", std::process::id()));
        let raw: Vec<u8> = (0..RATE as usize * 60)
            .flat_map(|i| ((2.0 * PI * 1000.0 * i as f64 / RATE as f64).sin() as f32 * 0.05).to_le_bytes())
            .collect();
        std::fs::write(&file, raw).unwrap();
        let play = || {
            std::process::Command::new("pacat")
                .args(["--raw", "--format=float32le", "--rate=48000", "--channels=1"])
                .arg(&file)
                .spawn()
                .unwrap()
        };
        let vis = Visualizer::new();
        vis.hold("page", true);
        let loudest = || vis.bars().into_iter().fold(0.0f32, f32::max);
        let wait = |what: &str, ok: &dyn Fn() -> bool| {
            let start = Instant::now();
            while !ok() {
                assert!(start.elapsed() < Duration::from_secs(10), "{what}");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        for round in 0..5 {
            let mut a = play();
            wait(&format!("sound {round}"), &|| loudest() > 0.3);
            // one of two ends, the other is still heard
            let mut b = play();
            wait("both are read", &|| vis.inner.taps.lock().unwrap().values().filter(|t| t.last.is_some()).count() == 2);
            a.kill().unwrap();
            a.wait().unwrap();
            wait("the ended one is let go", &|| vis.inner.taps.lock().unwrap().len() == 1);
            std::thread::sleep(Duration::from_secs(1));
            assert!(loudest() > 0.3, "round {round}");
            b.kill().unwrap();
            b.wait().unwrap();
            wait("silence", &|| loudest() < 0.05);
        }
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn hold_refcounting_and_drop() {
        let vis = Visualizer::new();
        assert!(!vis.running());

        vis.hold("page-a", true);
        assert!(vis.running());
        vis.hold("page-a", true);
        vis.hold("page-b", true);
        assert!(vis.running());

        vis.hold("page-a", false);
        assert!(vis.running());
        vis.hold("page-b", false);
        assert!(!vis.running());

        for b in vis.bars() {
            assert_eq!(b, 0.0);
        }
    }

    #[test]
    fn tick_smoothing_gain_compensation_and_levels() {
        let vis = Visualizer::new();
        let tone = sine(1000.0, 0.05);
        vis.set_playback_gain(false, 100.0);
        vis.push_samples(1, &tone);

        vis.tick();
        let first = vis.bars();
        let peak_idx = first
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        assert!(first[peak_idx] > 0.3);

        vis.tick();
        let second = vis.bars();
        assert!(second[peak_idx] > first[peak_idx]);

        let lv = vis.levels(16, true);
        assert_eq!(lv.len(), 16);
        assert!(lv.iter().any(|&v| v > 0.3));

        vis.set_playback_gain(true, 100.0);
        vis.tick();
        let decayed = vis.bars();
        assert!(decayed[peak_idx] < second[peak_idx]);
        assert!((decayed[peak_idx] - second[peak_idx] * 0.88).abs() < 1e-4);

        let vis2 = Visualizer::new();
        vis2.set_playback_gain(false, 50.0);
        vis2.push_samples(1, &sine(1000.0, 0.05 * 0.125));
        vis2.tick();
        let comp = vis2.bars();
        assert!((comp[peak_idx] - first[peak_idx]).abs() < 0.01);
    }

    #[test]
    fn stale_tap_is_ignored_after_200ms() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Visualizer>();

        let vis = Visualizer::new();
        vis.set_playback_gain(false, 100.0);
        vis.push_samples(7, &sine(1000.0, 0.05));
        vis.tick();
        let active_max = vis
            .bars()
            .into_iter()
            .fold(0.0f32, f32::max);
        assert!(active_max > 0.3);

        {
            let mut taps = vis.inner.taps.lock().unwrap();
            taps.get_mut(&7).unwrap().last =
                Some(Instant::now() - Duration::from_millis(250));
        }
        vis.tick();
        let decayed_max = vis
            .bars()
            .into_iter()
            .fold(0.0f32, f32::max);
        assert!(decayed_max < active_max);
    }

    #[cfg(unix)]
    #[test]
    fn ours_matches_current_pid() {
        let me = unsafe { libc::getpid() };
        assert!(pulse::ours(me));
        assert!(!pulse::ours(1));
    }
}
