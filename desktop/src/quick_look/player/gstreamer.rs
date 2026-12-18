//! GStreamer, opened at run time in the media helper (`player.rs`). `playbin`
//! picks the demuxers and decoders the system has, plays the sound, and hands
//! each video frame to an `appsink` as BGRA scaled to the room it is shown in,
//! which a thread copies out for the helper to send.

use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context as _, Result};

use super::{Playback, Status, VideoFrame, MAX_EDGE};
use crate::library::{functions, Library};

// Mirrors a C layout; some fields are only there for their size.
#[allow(dead_code)]
#[repr(C)]
struct GError {
    domain: u32,
    code: c_int,
    message: *mut c_char,
}

/// `GstMapInfo`.
// Mirrors a C layout; some fields are only there for their size.
#[allow(dead_code)]
#[repr(C)]
struct MapInfo {
    memory: *mut c_void,
    flags: c_int,
    data: *mut u8,
    size: usize,
    maxsize: usize,
    user_data: [*mut c_void; 4],
    reserved: [*mut c_void; 4],
}

/// `GstMiniObject`, which starts every message.
// Mirrors a C layout; some fields are only there for their size.
#[allow(dead_code)]
#[repr(C)]
struct MiniObject {
    kind: usize,
    refcount: c_int,
    lockstate: c_int,
    flags: c_uint,
    copy: *mut c_void,
    dispose: *mut c_void,
    free: *mut c_void,
    priv_uint: c_uint,
    priv_pointer: *mut c_void,
}

/// The start of `GstMessage`: what `GST_MESSAGE_TYPE` reads.
// Mirrors a C layout; some fields are only there for their size.
#[allow(dead_code)]
#[repr(C)]
struct Message {
    mini_object: MiniObject,
    kind: c_uint,
}

functions! {
    struct Gst {
        gst_init_check: fn(*mut c_int, *mut *mut *mut c_char, *mut *mut GError) -> c_int,
        gst_element_factory_make: fn(*const c_char, *const c_char) -> *mut c_void,
        gst_parse_bin_from_description: fn(*const c_char, c_int, *mut *mut GError) -> *mut c_void,
        gst_bin_get_by_name: fn(*mut c_void, *const c_char) -> *mut c_void,
        gst_object_ref_sink: fn(*mut c_void) -> *mut c_void,
        gst_object_unref: fn(*mut c_void),
        gst_mini_object_unref: fn(*mut c_void),
        gst_element_set_state: fn(*mut c_void, c_int) -> c_int,
        gst_element_get_state: fn(*mut c_void, *mut c_int, *mut c_int, u64) -> c_int,
        gst_element_get_bus: fn(*mut c_void) -> *mut c_void,
        gst_bus_timed_pop_filtered: fn(*mut c_void, u64, c_uint) -> *mut Message,
        gst_message_parse_error: fn(*mut Message, *mut *mut GError, *mut *mut c_char),
        gst_element_query_position: fn(*mut c_void, c_int, *mut i64) -> c_int,
        gst_element_query_duration: fn(*mut c_void, c_int, *mut i64) -> c_int,
        gst_element_seek_simple: fn(*mut c_void, c_int, c_int, i64) -> c_int,
        gst_sample_get_buffer: fn(*mut c_void) -> *mut c_void,
        gst_sample_get_caps: fn(*mut c_void) -> *mut c_void,
        gst_caps_get_structure: fn(*mut c_void, c_uint) -> *mut c_void,
        gst_structure_get_int: fn(*mut c_void, *const c_char, *mut c_int) -> c_int,
        gst_buffer_map: fn(*mut c_void, *mut MapInfo, c_int) -> c_int,
        gst_buffer_unmap: fn(*mut c_void, *mut MapInfo),
        gst_filename_to_uri: fn(*const c_char, *mut *mut GError) -> *mut c_char,
        gst_caps_from_string: fn(*const c_char) -> *mut c_void,
    }
}

functions! {
    struct GstApp {
        gst_app_sink_try_pull_sample: fn(*mut c_void, u64) -> *mut c_void,
        gst_app_sink_try_pull_preroll: fn(*mut c_void, u64) -> *mut c_void,
    }
}

functions! {
    struct GLib {
        g_free: fn(*mut c_void),
        g_error_free: fn(*mut GError),
    }
}

/// `g_object_set` is variadic, so it is looked up by hand.
struct GObject {
    _library: Library,
    g_object_set: unsafe extern "C" fn(*mut c_void, *const c_char, ...),
}

struct Libraries {
    gst: Gst,
    app: GstApp,
    glib: GLib,
    gobject: GObject,
}

const STATE_NULL: c_int = 1;
const STATE_PAUSED: c_int = 3;
const STATE_PLAYING: c_int = 4;
const STATE_CHANGE_FAILURE: c_int = 0;
const FORMAT_TIME: c_int = 3;
const SEEK_FLUSH: c_int = 1;
const SEEK_ACCURATE: c_int = 2;
const SEEK_KEY_UNIT: c_int = 4;
const MESSAGE_EOS: c_uint = 1;
const MESSAGE_ERROR: c_uint = 2;
const MAP_READ: c_int = 1;

/// `videoconvertscale` (GStreamer 1.22) converts and scales in one pass. The
/// capsfilter's size follows `Engine::fit`.
const SINKS: [&str; 2] = [
    "videoconvertscale ! capsfilter name=size ! appsink name=sink max-buffers=2 drop=true enable-last-sample=false",
    "videoscale ! videoconvert ! capsfilter name=size ! appsink name=sink max-buffers=2 drop=true enable-last-sample=false",
];
/// Room is rounded up to this, so resizing the window renegotiates now and then, not per pixel.
const FIT_STEP: u32 = 64;
/// How often position and duration are read.
const STATUS_EVERY: Duration = Duration::from_millis(200);
/// How long a seek waits for a state change in progress.
const SETTLE: Duration = Duration::from_millis(500);
const SEEK_TRIES: usize = 6;
/// A paused seek whose frame has not come in this long is made again, at
/// most `RESEEKS` times, each wait twice the last. Under load GStreamer
/// sometimes drops the preroll of a seek made just after another preroll.
const RESEEK_AFTER: Duration = Duration::from_secs(1);
const RESEEKS: u32 = 3;

fn libraries() -> Result<&'static Libraries> {
    static LIBRARIES: OnceLock<Result<Libraries, String>> = OnceLock::new();
    LIBRARIES
        .get_or_init(|| {
            let libraries = Libraries {
                gst: Gst::load(&["libgstreamer-1.0.so.0", "libgstreamer-1.0.so"])?,
                app: GstApp::load(&["libgstapp-1.0.so.0", "libgstapp-1.0.so"])?,
                glib: GLib::load(&["libglib-2.0.so.0", "libglib-2.0.so"])?,
                gobject: {
                    let library = Library::open(&["libgobject-2.0.so.0", "libgobject-2.0.so"])?;
                    // SAFETY: `g_object_set (GObject *object, const gchar *first_property_name, ...)`.
                    let g_object_set = unsafe { library.get("g_object_set")? };
                    GObject { _library: library, g_object_set }
                },
            };
            let mut error = std::ptr::null_mut();
            // SAFETY: no arguments to parse; GStreamer sets `error` when it fails.
            if unsafe { (libraries.gst.gst_init_check)(std::ptr::null_mut(), std::ptr::null_mut(), &mut error) } == 0 {
                return Err(take_error(&libraries.glib, error));
            }
            Ok(libraries)
        })
        .as_ref()
        .map_err(|error| anyhow!("Playing media needs GStreamer (gstreamer1.0 and its base plugins): {error}"))
}

fn take_error(glib: &GLib, error: *mut GError) -> String {
    if error.is_null() {
        return "unknown error".into();
    }
    // SAFETY: a GError GStreamer set, freed once here.
    unsafe {
        let message = if (*error).message.is_null() { "unknown error".into() } else { CStr::from_ptr((*error).message).to_string_lossy().into_owned() };
        (glib.g_error_free)(error);
        message
    }
}

/// A GStreamer object reference. GStreamer objects are safe to use from any thread.
struct Object(*mut c_void);

// SAFETY: GstObject and its subclasses are MT-safe; each reference is released once, in `Drop`.
unsafe impl Send for Object {}
unsafe impl Sync for Object {}

impl Drop for Object {
    fn drop(&mut self) {
        if let Ok(libraries) = libraries() {
            // SAFETY: a reference this program owns.
            unsafe { (libraries.gst.gst_object_unref)(self.0) };
        }
    }
}

struct Shared {
    libraries: &'static Libraries,
    playbin: Object,
    sink: Object,
    /// The capsfilter that sets the size frames are scaled to.
    size: Object,
    /// The size last asked of `size`.
    fit: Mutex<(u32, u32)>,
    bus: Object,
    stop: AtomicBool,
    /// Opened, sought or refitted while paused: the next frame is the preroll one.
    want_preroll: AtomicBool,
    /// The last paused seek, made again if its frame does not come. Every
    /// seek and state change holds this lock and clears or replaces it, so a
    /// retry is never older than the user's last command.
    paused_seek: Mutex<Option<(Duration, c_int)>>,
    frame: Mutex<Option<VideoFrame>>,
    status: Mutex<Status>,
    wake: async_channel::Sender<()>,
}

impl Shared {
    fn status(&self) -> MutexGuard<'_, Status> {
        self.status.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn wake(&self) {
        let _ = self.wake.try_send(());
    }

    fn set_state(&self, state: c_int) -> bool {
        // SAFETY: a live element and a valid state.
        unsafe { (self.libraries.gst.gst_element_set_state)(self.playbin.0, state) != STATE_CHANGE_FAILURE }
    }

    fn query(&self, query: unsafe extern "C" fn(*mut c_void, c_int, *mut i64) -> c_int) -> Option<Duration> {
        let mut value = -1i64;
        // SAFETY: a live element; GStreamer writes the time in nanoseconds.
        let known = unsafe { query(self.playbin.0, FORMAT_TIME, &mut value) } != 0;
        (known && value >= 0).then(|| Duration::from_nanos(value as u64))
    }

    /// Error and end-of-stream messages; the bus drops the rest.
    fn read_bus(&self) {
        let gst = &self.libraries.gst;
        loop {
            // SAFETY: a live bus; no waiting.
            let message = unsafe { (gst.gst_bus_timed_pop_filtered)(self.bus.0, 0, MESSAGE_EOS | MESSAGE_ERROR) };
            if message.is_null() {
                return;
            }
            // SAFETY: a message the bus handed over, released below.
            let kind = unsafe { (*message).kind };
            match kind {
                MESSAGE_ERROR => {
                    let (mut error, mut debug) = (std::ptr::null_mut(), std::ptr::null_mut());
                    // SAFETY: an error message; both outputs are freed below.
                    unsafe { (gst.gst_message_parse_error)(message, &mut error, &mut debug) };
                    if !debug.is_null() {
                        // SAFETY: GStreamer's string.
                        unsafe { (self.libraries.glib.g_free)(debug.cast()) };
                    }
                    self.status().playback = Playback::Failed(take_error(&self.libraries.glib, error));
                    self.set_state(STATE_NULL);
                }
                _ => {
                    // The last frame stays; Play starts again from the top.
                    self.set_state(STATE_PAUSED);
                    let mut status = self.status();
                    status.playback = Playback::Ended;
                    let duration = status.duration;
                    if let Some(duration) = duration {
                        status.position = duration;
                    }
                }
            }
            // SAFETY: released once.
            unsafe { (gst.gst_mini_object_unref)(message.cast()) };
            self.wake();
        }
    }

    fn seek_to(&self, position: Duration, flags: c_int) {
        let nanos = i64::try_from(position.as_nanos()).unwrap_or(i64::MAX);
        // A seek during a state change (Play, then Pause at once) is refused; let it
        // settle and try again. This runs on the helper's command thread, or the media thread seeking again.
        for _ in 0..SEEK_TRIES {
            // SAFETY: a live element; the outputs may be null.
            unsafe { (self.libraries.gst.gst_element_get_state)(self.playbin.0, std::ptr::null_mut(), std::ptr::null_mut(), SETTLE.as_nanos() as u64) };
            // SAFETY: a live element and a time in nanoseconds.
            if unsafe { (self.libraries.gst.gst_element_seek_simple)(self.playbin.0, FORMAT_TIME, flags, nanos) } != 0 {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// A seek while paused, whose frame comes as the preroll.
    fn pending_seek(&self) -> MutexGuard<'_, Option<(Duration, c_int)>> {
        self.paused_seek.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn paused_seek(&self, position: Duration, flags: c_int) {
        let mut pending = self.pending_seek();
        *pending = Some((position, flags));
        self.seek_to(position, flags);
        self.want_preroll.store(true, Ordering::Release);
    }

    /// A seek while playing, which nothing makes again.
    fn playing_seek(&self, position: Duration, flags: c_int) {
        let mut pending = self.pending_seek();
        *pending = None;
        self.seek_to(position, flags);
    }

    /// Makes the last paused seek again, if it is still the latest command
    /// and the video is still paused.
    fn retry_paused_seek(&self) {
        let pending = self.pending_seek();
        let Some((position, flags)) = *pending else { return };
        if self.status().playback == Playback::Paused {
            self.seek_to(position, flags);
        }
    }

    /// Copies a sample's picture out, then releases the sample.
    fn take_sample(&self, sample: *mut c_void) -> Option<VideoFrame> {
        let gst = &self.libraries.gst;
        struct Release<'a>(&'a Gst, *mut c_void);
        impl Drop for Release<'_> {
            fn drop(&mut self) {
                // SAFETY: the sample appsink handed over, released once.
                unsafe { (self.0.gst_mini_object_unref)(self.1) };
            }
        }
        let _sample = Release(gst, sample);
        // SAFETY: the sample is live for this whole block; caps, structure and
        // buffer belong to it, and the mapping is undone before it goes.
        unsafe {
            let caps = (gst.gst_sample_get_caps)(sample);
            let buffer = (gst.gst_sample_get_buffer)(sample);
            if caps.is_null() || buffer.is_null() {
                return None;
            }
            let structure = (gst.gst_caps_get_structure)(caps, 0);
            let (mut width, mut height) = (0, 0);
            if structure.is_null()
                || (gst.gst_structure_get_int)(structure, c"width".as_ptr(), &mut width) == 0
                || (gst.gst_structure_get_int)(structure, c"height".as_ptr(), &mut height) == 0
            {
                return None;
            }
            let (width, height) = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
            if width == 0 || height == 0 || width > MAX_EDGE * 2 || height > MAX_EDGE * 2 {
                return None;
            }
            let mut map: MapInfo = std::mem::zeroed();
            if (gst.gst_buffer_map)(buffer, &mut map, MAP_READ) == 0 {
                return None;
            }
            let row = width as usize * 4;
            let rows = height as usize;
            // BGRA rows are whole words, so a buffer is `row` wide unless padded evenly.
            let stride = match map.size / rows {
                stride if stride >= row && map.size.is_multiple_of(rows) => stride,
                _ => row,
            };
            let frame = (!map.data.is_null() && map.size >= stride * (rows - 1) + row).then(|| {
                let data = std::slice::from_raw_parts(map.data, map.size);
                let mut bgra = Vec::with_capacity(row * rows);
                for y in 0..rows {
                    bgra.extend_from_slice(&data[y * stride..y * stride + row]);
                }
                VideoFrame { width, height, bgra }
            });
            (gst.gst_buffer_unmap)(buffer, &mut map);
            frame
        }
    }

    fn run(&self) {
        let app = &self.libraries.app;
        // A paused pipeline hands its frame over only as the preroll, which
        // may take a while to decode; it is waited for until it comes or Play.
        let mut prerolling = false;
        // When to make the last paused seek again, and how many times it was.
        let mut reseek: Option<(Instant, u32)> = None;
        let mut status_at = Instant::now() - STATUS_EVERY;
        while !self.stop.load(Ordering::Acquire) {
            if self.want_preroll.swap(false, Ordering::AcqRel) {
                prerolling = true;
                reseek = Some((Instant::now() + RESEEK_AFTER, 0));
            }
            if prerolling && matches!(self.status().playback, Playback::Playing | Playback::Failed(_)) {
                prerolling = false;
            }
            if !prerolling {
                reseek = None;
            }
            if let Some((_, made)) = reseek.filter(|(at, made)| Instant::now() >= *at && *made < RESEEKS) {
                self.retry_paused_seek();
                reseek = Some((Instant::now() + RESEEK_AFTER * 2u32.pow(made + 1), made + 1));
            }
            let started = Instant::now();
            // SAFETY: a live appsink; the timeouts are in nanoseconds.
            let sample = unsafe {
                if prerolling {
                    (app.gst_app_sink_try_pull_preroll)(self.sink.0, 100_000_000)
                } else {
                    (app.gst_app_sink_try_pull_sample)(self.sink.0, 40_000_000)
                }
            };
            if sample.is_null() {
                // At the end, or stopped, appsink returns at once.
                if started.elapsed() < Duration::from_millis(5) {
                    std::thread::sleep(Duration::from_millis(40));
                }
            } else {
                prerolling = false;
                if let Some(frame) = self.take_sample(sample) {
                    *self.frame.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(frame);
                    self.wake();
                }
            }
            self.read_bus();
            if status_at.elapsed() >= STATUS_EVERY {
                status_at = Instant::now();
                let position = self.query(self.libraries.gst.gst_element_query_position);
                let duration = self.query(self.libraries.gst.gst_element_query_duration);
                let mut status = self.status();
                if status.playback != Playback::Ended {
                    if let Some(position) = position {
                        status.position = position;
                    }
                }
                status.duration = duration.or(status.duration);
                drop(status);
                self.wake();
            }
        }
    }
}

pub(crate) struct Engine {
    shared: Arc<Shared>,
    changes: async_channel::Receiver<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Engine {
    /// Opens the file paused on its first frame.
    pub(crate) fn open(path: &Path, room: (u32, u32)) -> Result<Self> {
        let libraries = libraries()?;
        let Libraries { gst, glib, gobject, .. } = libraries;
        let path = CString::new(path.as_os_str().as_bytes()).context("the path holds a NUL byte")?;
        let mut error = std::ptr::null_mut();
        // SAFETY: a NUL-terminated absolute path; GStreamer returns a new string or sets `error`.
        let uri = unsafe { (gst.gst_filename_to_uri)(path.as_ptr(), &mut error) };
        if uri.is_null() {
            bail!("cannot name the file as a URI: {}", take_error(glib, error));
        }
        struct Free<'a>(&'a GLib, *mut c_char);
        impl Drop for Free<'_> {
            fn drop(&mut self) {
                // SAFETY: GStreamer's string, freed once.
                unsafe { (self.0.g_free)(self.1.cast()) };
            }
        }
        let uri = Free(glib, uri);
        // SAFETY: valid names; a floating reference is sunk at once so this program owns it.
        let playbin = unsafe {
            let element = (gst.gst_element_factory_make)(c"playbin".as_ptr(), std::ptr::null());
            if element.is_null() {
                bail!("GStreamer has no playbin: install its base plugins (gstreamer1.0-plugins-base)");
            }
            Object((gst.gst_object_ref_sink)(element))
        };
        let mut failure = String::new();
        let bin = SINKS.iter().find_map(|description| {
            let description = CString::new(*description).ok()?;
            let mut error = std::ptr::null_mut();
            // SAFETY: a NUL-terminated description; unlinked pads become the bin's own.
            let bin = unsafe { (gst.gst_parse_bin_from_description)(description.as_ptr(), 1, &mut error) };
            if bin.is_null() {
                failure = take_error(glib, error);
            }
            (!bin.is_null()).then_some(bin)
        });
        let Some(bin) = bin else { bail!("GStreamer cannot convert video: {failure}") };
        // SAFETY: the bin is floating until playbin takes it below; the sink is a new reference.
        let sink = unsafe { (gst.gst_bin_get_by_name)(bin, c"sink".as_ptr()) };
        if sink.is_null() {
            // SAFETY: still floating and unowned, so sunk and released here.
            unsafe { (gst.gst_object_unref)((gst.gst_object_ref_sink)(bin)) };
            bail!("GStreamer has no appsink: install its base plugins (gstreamer1.0-plugins-base)");
        }
        let sink = Object(sink);
        // SAFETY: as above; a new reference.
        let size = unsafe { (gst.gst_bin_get_by_name)(bin, c"size".as_ptr()) };
        if size.is_null() {
            // SAFETY: still floating and unowned, so sunk and released here.
            unsafe { (gst.gst_object_unref)((gst.gst_object_ref_sink)(bin)) };
            bail!("GStreamer has no capsfilter: install its core plugins");
        }
        let size = Object(size);
        // SAFETY: property names and value types as playbin declares them; the list ends in NULL.
        unsafe { (gobject.g_object_set)(playbin.0, c"uri".as_ptr(), uri.1, c"video-sink".as_ptr(), bin, std::ptr::null::<c_char>()) };
        drop(uri);
        // SAFETY: a live element; the bus is a new reference.
        let bus = Object(unsafe { (gst.gst_element_get_bus)(playbin.0) });
        let (wake, changes) = async_channel::bounded(1);
        let shared = Arc::new(Shared {
            libraries,
            playbin,
            sink,
            size,
            fit: Mutex::new((0, 0)),
            bus,
            stop: AtomicBool::new(false),
            // Paused, the first frame comes as the preroll.
            want_preroll: AtomicBool::new(true),
            paused_seek: Mutex::new(None),
            frame: Mutex::new(None),
            status: Mutex::new(Status::default()),
            wake,
        });
        set_fit(&shared, room.0, room.1);
        if !shared.set_state(STATE_PAUSED) {
            shared.read_bus();
            let reason = match &shared.status().playback {
                Playback::Failed(reason) => reason.clone(),
                _ => "GStreamer could not play the file".into(),
            };
            shared.set_state(STATE_NULL);
            bail!(reason);
        }
        let thread = std::thread::Builder::new()
            .name("media-preview".into())
            .spawn({
                let shared = shared.clone();
                move || shared.run()
            });
        let thread = match thread {
            Ok(thread) => thread,
            Err(error) => {
                shared.set_state(STATE_NULL);
                return Err(error).context("cannot start the media thread");
            }
        };
        Ok(Self { shared, changes, thread: Some(thread) })
    }

    /// Ready whenever a frame or the status changed.
    pub(crate) fn changes(&self) -> async_channel::Receiver<()> {
        self.changes.clone()
    }

    pub(crate) fn take_frame(&self) -> Option<VideoFrame> {
        self.shared.frame.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take()
    }

    /// Frames are scaled to fit `width` x `height` device pixels, the room they
    /// are shown in. A paused video draws its frame again at the new size.
    pub(crate) fn fit(&self, width: u32, height: u32) {
        if set_fit(&self.shared, width, height) && self.shared.status().playback == Playback::Paused {
            // Paused, nothing flows to take up the new size until a seek to here.
            let at = self.shared.query(self.shared.libraries.gst.gst_element_query_position).unwrap_or_else(|| self.shared.status().position);
            self.shared.paused_seek(at, SEEK_FLUSH | SEEK_ACCURATE);
        }
    }

    pub(crate) fn status(&self) -> Status {
        self.shared.status().clone()
    }

    pub(crate) fn set_playing(&self, playing: bool) {
        // Held before the status, as a retry takes them; no older seek runs after this.
        let mut pending = self.shared.pending_seek();
        let mut status = self.shared.status();
        let restart = match (&status.playback, playing) {
            (Playback::Failed(_), _) | (Playback::Playing, true) | (Playback::Paused | Playback::Ended, false) => return,
            (Playback::Ended, true) => true,
            _ => false,
        };
        *pending = None;
        if restart {
            status.position = Duration::ZERO;
            self.shared.seek_to(Duration::ZERO, SEEK_FLUSH | SEEK_KEY_UNIT);
        }
        status.playback = if playing { Playback::Playing } else { Playback::Paused };
        drop(status);
        self.shared.set_state(if playing { STATE_PLAYING } else { STATE_PAUSED });
        self.shared.wake();
    }

    pub(crate) fn seek(&self, position: Duration) {
        let mut status = self.shared.status();
        let ended = match &status.playback {
            Playback::Failed(_) => return,
            Playback::Ended => true,
            Playback::Playing | Playback::Paused => false,
        };
        if ended {
            status.playback = Playback::Paused;
        }
        status.position = position;
        let paused = status.playback == Playback::Paused;
        drop(status);
        if paused {
            self.shared.paused_seek(position, SEEK_FLUSH | SEEK_KEY_UNIT);
        } else {
            self.shared.playing_seek(position, SEEK_FLUSH | SEEK_KEY_UNIT);
        }
        self.shared.wake();
    }

    /// From 0 to 1. playbin's `volume` is linear, as PulseAudio's is.
    pub(crate) fn set_volume(&self, volume: f32) {
        // SAFETY: playbin's `volume` is a gdouble; the list ends in NULL.
        unsafe {
            (self.shared.libraries.gobject.g_object_set)(self.shared.playbin.0, c"volume".as_ptr(), f64::from(volume), std::ptr::null::<c_char>())
        };
        self.shared.status().volume = volume;
        self.shared.wake();
    }

    pub(crate) fn set_muted(&self, muted: bool) {
        // SAFETY: playbin's `mute` is a gboolean; the list ends in NULL.
        unsafe {
            (self.shared.libraries.gobject.g_object_set)(self.shared.playbin.0, c"mute".as_ptr(), c_int::from(muted), std::ptr::null::<c_char>())
        };
        self.shared.status().muted = muted;
        self.shared.wake();
    }
}

/// Whether the size changed.
fn set_fit(shared: &Shared, width: u32, height: u32) -> bool {
    let step = |edge: u32| edge.max(1).div_ceil(FIT_STEP).saturating_mul(FIT_STEP).min(MAX_EDGE);
    let wanted = (step(width), step(height));
    let mut fit = shared.fit.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if *fit == wanted {
        return false;
    }
    *fit = wanted;
    let Ok(description) = CString::new(format!("video/x-raw,format=BGRA,pixel-aspect-ratio=1/1,width=[1,{}],height=[1,{}]", wanted.0, wanted.1)) else { return false };
    let gst = &shared.libraries.gst;
    // SAFETY: a NUL-terminated caps description; the caps are a new reference,
    // which the capsfilter copies and this releases.
    unsafe {
        let caps = (gst.gst_caps_from_string)(description.as_ptr());
        if caps.is_null() {
            return false;
        }
        (shared.libraries.gobject.g_object_set)(shared.size.0, c"caps".as_ptr(), caps, std::ptr::null::<c_char>());
        (gst.gst_mini_object_unref)(caps);
    }
    true
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        // Stopping the pipeline also wakes an appsink that is waiting for a frame.
        self.shared.set_state(STATE_NULL);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        // The thread may have paused the pipeline at its end in the meantime;
        // GStreamer needs it stopped before it is released.
        self.shared.set_state(STATE_NULL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One second of a 320 x 240 test pattern, as Theora in Ogg, which GStreamer's base plugins play.
    fn sample(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("boxbox-quick-look-{}-{name}.ogv", std::process::id()));
        let made = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=320x240:rate=10", "-t", "1", "-c:v", "libtheora"])
            .arg(&path)
            .status()
            .expect("ffmpeg makes the sample video");
        assert!(made.success());
        path
    }

    #[track_caller]
    fn wait(player: &Engine, done: impl Fn(&Engine) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(player) {
            assert!(Instant::now() < deadline, "timed out: {:?}", player.status());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_video_plays_its_frames_seeks_and_ends() {
        let path = sample("plays");
        let player = Engine::open(&path, (MAX_EDGE, MAX_EDGE)).unwrap();
        assert_eq!(player.status().playback, Playback::Paused, "it opens paused");
        player.set_playing(true);
        let frame = std::cell::RefCell::new(None);
        wait(&player, |player| {
            if let Some(next) = player.take_frame() {
                *frame.borrow_mut() = Some(next);
            }
            frame.borrow().is_some()
        });
        let frame = frame.into_inner().unwrap();
        assert_eq!((frame.width, frame.height), (320, 240));
        assert_eq!(frame.bgra.len(), 320 * 240 * 4);
        assert!(frame.bgra.chunks_exact(4).all(|pixel| pixel[3] == 255), "frames are opaque");
        wait(&player, |player| player.status().duration.is_some_and(|duration| duration > Duration::from_millis(800)));

        // A seek while paused brings that frame.
        wait(&player, |player| player.status().position >= Duration::from_millis(200));
        player.set_playing(false);
        assert_eq!(player.status().playback, Playback::Paused);
        while player.take_frame().is_some() {}
        player.seek(Duration::from_millis(500));
        wait(&player, |player| player.take_frame().is_some());

        player.set_playing(true);
        wait(&player, |player| player.status().playback == Playback::Ended);
        player.set_muted(true);
        assert!(player.status().muted);
        drop(player);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_paused_video_shows_its_first_frame_scaled_to_fit_its_room() {
        let path = sample("paused");
        let player = Engine::open(&path, (160, 160)).unwrap();
        let frame = std::cell::RefCell::new(None);
        wait(&player, |player| {
            if let Some(next) = player.take_frame() {
                *frame.borrow_mut() = Some(next);
            }
            frame.borrow().is_some()
        });
        assert_eq!(player.status().playback, Playback::Paused);
        let frame = frame.into_inner().unwrap();
        assert!(frame.width <= 192 && frame.height <= 192, "{}x{}", frame.width, frame.height);
        assert_eq!(frame.width * 3, frame.height * 4, "the shape is kept");
        // A larger room while paused brings the frame again at its size.
        player.fit(640, 640);
        let sizes = std::cell::RefCell::new(Vec::new());
        let deadline = Instant::now() + Duration::from_secs(20);
        while !sizes.borrow().contains(&320) {
            if let Some(next) = player.take_frame() {
                sizes.borrow_mut().push(next.width);
            }
            assert!(Instant::now() < deadline, "no frame at the new size: {:?} {:?}", sizes.borrow(), player.status());
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(player.status().playback, Playback::Paused, "it stays paused");
        drop(player);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_video_plays_through_the_helper() {
        let path = sample("helper");
        let player = crate::quick_look::player::Player::open(&path, (160, 160)).unwrap();
        assert_eq!(player.status().playback, Playback::Paused);
        let deadline = Instant::now() + Duration::from_secs(20);
        let first = loop {
            if let Some(frame) = player.take_frame() {
                break frame;
            }
            assert!(Instant::now() < deadline, "no first frame: {:?}", player.status());
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(first.width <= 192 && first.height <= 192);
        player.set_playing(true);
        while player.status().playback != Playback::Ended {
            assert!(Instant::now() < deadline, "did not end: {:?}", player.status());
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(player);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_file_that_is_not_media_fails_with_a_reason() {
        let path = std::env::temp_dir().join(format!("boxbox-quick-look-{}-broken.mp4", std::process::id()));
        std::fs::write(&path, "not a video").unwrap();
        let failed = match Engine::open(&path, (MAX_EDGE, MAX_EDGE)) {
            Err(error) => error.to_string(),
            Ok(player) => {
                wait(&player, |player| matches!(player.status().playback, Playback::Failed(_)));
                format!("{:?}", player.status().playback)
            }
        };
        assert!(!failed.is_empty());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn c_layouts_match_gstreamer_on_this_target() {
        // GstMapInfo is 4 pointers of fields plus 8 of padding and user data.
        assert_eq!(std::mem::size_of::<MapInfo>(), std::mem::size_of::<usize>() * 13);
        // GST_MESSAGE_TYPE sits right after the 64-byte mini object on 64-bit targets.
        #[cfg(target_pointer_width = "64")]
        assert_eq!(std::mem::offset_of!(Message, kind), 64);
    }
}
