//! Media Foundation's Media Engine in the media helper (`player.rs`), as the
//! Films & TV app plays files: it picks the system's demuxers and decoders and
//! plays the sound, and in frame-server mode it draws each new video frame
//! into a WIC bitmap that is copied out as BGRA. Media Foundation is missing
//! on Windows N without the Media Feature Pack, so it is loaded at run time.
//! Every call to the engine is made on its own thread.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, ensure, Context as _, Result};
use windows::core::{implement, Interface, BSTR, HRESULT};
use windows::Win32::Foundation::{RECT, S_OK};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmap, IWICImagingFactory, WICBitmapCacheOnLoad, WICBitmapLockRead, WICRect,
};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};

use super::{Playback, Status, VideoFrame, MAX_EDGE};
use crate::windows::SystemLibrary;

/// `DXGI_FORMAT_B8G8R8A8_UNORM`, the order GPUI draws.
const BGRA: u32 = 87;
/// How long a file may take to load its metadata.
const OPEN_WAIT: Duration = Duration::from_secs(20);
/// How often the engine is asked for a new frame; under a 60 Hz frame.
const TICK: Duration = Duration::from_millis(8);
/// How often position and duration are read.
const STATUS_EVERY: Duration = Duration::from_millis(200);

enum Input {
    Command(Command),
    /// A `MF_MEDIA_ENGINE_EVENT` from the engine.
    Event(i32),
}

enum Command {
    Playing(bool),
    Seek(Duration),
    Muted(bool),
    Volume(f32),
    Fit(u32, u32),
    Stop,
}

/// The engine's callback, which only passes its events to the engine's thread.
#[implement(IMFMediaEngineNotify)]
struct Notify(Mutex<mpsc::Sender<Input>>);

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, _: usize, _: u32) -> windows::core::Result<()> {
        if let Ok(sender) = self.0.lock() {
            let _ = sender.send(Input::Event(event as i32));
        }
        Ok(())
    }
}

struct Shared {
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
}

pub(crate) struct Engine {
    inputs: mpsc::Sender<Input>,
    shared: Arc<Shared>,
    changes: async_channel::Receiver<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Engine {
    /// Opens the file paused on its first frame, scaled to fit `room`.
    pub(crate) fn open(path: &Path, room: (u32, u32)) -> Result<Self> {
        let (inputs, received) = mpsc::channel();
        let (ready, opened) = mpsc::channel();
        let (wake, changes) = async_channel::bounded(1);
        let shared = Arc::new(Shared { frame: Mutex::new(None), status: Mutex::new(Status::default()), wake });
        let thread = std::thread::Builder::new()
            .name("media-engine".into())
            .spawn({
                let (path, sender, shared) = (path.to_path_buf(), inputs.clone(), shared.clone());
                move || {
                    if let Err(error) = run(&path, room, sender, received, &shared, &ready) {
                        // Before it opened, `open` reports it; after, the status does.
                        let reason = format!("{error:#}");
                        shared.status().playback = Playback::Failed(reason.clone());
                        let _ = ready.send(Err(anyhow!(reason)));
                        shared.wake();
                    }
                }
            })
            .context("cannot start the media thread")?;
        let mut engine = Self { inputs, shared, changes, thread: Some(thread) };
        match opened.recv_timeout(OPEN_WAIT + Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(engine),
            Ok(Err(error)) => {
                engine.stop();
                Err(error)
            }
            Err(_) => bail!("Windows took too long to open the file"),
        }
    }

    /// Ready whenever a frame or the status changed.
    pub(crate) fn changes(&self) -> async_channel::Receiver<()> {
        self.changes.clone()
    }

    pub(crate) fn take_frame(&self) -> Option<VideoFrame> {
        self.shared.frame.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take()
    }

    pub(crate) fn status(&self) -> Status {
        self.shared.status().clone()
    }

    pub(crate) fn set_playing(&self, playing: bool) {
        let _ = self.inputs.send(Input::Command(Command::Playing(playing)));
    }

    pub(crate) fn seek(&self, position: Duration) {
        let _ = self.inputs.send(Input::Command(Command::Seek(position)));
    }

    pub(crate) fn set_muted(&self, muted: bool) {
        let _ = self.inputs.send(Input::Command(Command::Muted(muted)));
    }

    /// From 0 to 1, as the Media Engine takes it.
    pub(crate) fn set_volume(&self, volume: f32) {
        let _ = self.inputs.send(Input::Command(Command::Volume(volume)));
    }

    pub(crate) fn fit(&self, width: u32, height: u32) {
        let _ = self.inputs.send(Input::Command(Command::Fit(width, height)));
    }

    fn stop(&mut self) {
        let _ = self.inputs.send(Input::Command(Command::Stop));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

/// Shuts the engine and then Media Foundation down, in that order.
struct Running {
    engine: IMFMediaEngine,
    shutdown: unsafe extern "system" fn() -> HRESULT,
}

impl Drop for Running {
    fn drop(&mut self) {
        unsafe {
            let _ = self.engine.Shutdown();
            let _ = (self.shutdown)();
        }
    }
}

fn run(path: &Path, mut room: (u32, u32), sender: mpsc::Sender<Input>, inputs: mpsc::Receiver<Input>, shared: &Shared, ready: &mpsc::Sender<Result<()>>) -> Result<()> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let _apartment = Apartment;
    let platform = SystemLibrary::open(windows_sys::core::w!("mfplat.dll")).context("Playing media needs Windows' Media Feature Pack")?;
    // SAFETY: the documented signatures of these mfplat exports.
    let (startup, shutdown, create_attributes) = unsafe {
        let startup: unsafe extern "system" fn(u32, u32) -> HRESULT = std::mem::transmute(platform.symbol(c"MFStartup")?);
        let shutdown: unsafe extern "system" fn() -> HRESULT = std::mem::transmute(platform.symbol(c"MFShutdown")?);
        let create_attributes: unsafe extern "system" fn(*mut *mut c_void, u32) -> HRESULT = std::mem::transmute(platform.symbol(c"MFCreateAttributes")?);
        (startup, shutdown, create_attributes)
    };
    unsafe { startup(MF_VERSION, MFSTARTUP_FULL).ok()? };
    let attributes = unsafe {
        let mut raw = null_mut();
        if let Err(error) = create_attributes(&mut raw, 2).ok() {
            let _ = shutdown();
            return Err(error.into());
        }
        IMFAttributes::from_raw(raw)
    };
    let notify: IMFMediaEngineNotify = Notify(Mutex::new(sender)).into();
    let created = (|| -> Result<IMFMediaEngine> {
        unsafe {
            attributes.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
            attributes.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, BGRA)?;
            let factory: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)
                .context("Windows has no Media Engine; install the Media Feature Pack")?;
            Ok(factory.CreateInstance(0, &attributes)?)
        }
    })();
    let engine = match created {
        Ok(engine) => engine,
        Err(error) => {
            let _ = unsafe { shutdown() };
            return Err(error);
        }
    };
    let running = Running { engine: engine.clone(), shutdown };
    unsafe {
        engine.SetAutoPlay(false)?;
        engine.SetPreload(MF_MEDIA_ENGINE_PRELOAD_AUTOMATIC)?;
        engine.SetSource(&BSTR::from(source(path)))?;
    }
    let deadline = Instant::now() + OPEN_WAIT;
    loop {
        match inputs.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Input::Event(event)) if event == MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA.0 => break,
            Ok(Input::Event(event)) if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 => bail!(error_text(&engine)),
            Ok(Input::Command(Command::Stop)) => return Ok(()),
            Ok(_) => {}
            Err(_) => bail!("Windows took too long to open the file"),
        }
    }
    let video = unsafe { engine.HasVideo() }.as_bool();
    let wic: Option<IWICImagingFactory> = if video { Some(unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? }) } else { None };
    *shared.status() = read_status(&engine, None);
    let _ = ready.send(Ok(()));
    let mut bitmap: Option<(IWICBitmap, u32, u32)> = None;
    let mut failed: Option<String> = None;
    let mut status_at = Instant::now();
    // A new room while paused: the shown frame is drawn again at its size,
    // since a paused engine has no new frame to tick.
    let mut redraw = false;
    loop {
        let mut changed = false;
        match inputs.recv_timeout(TICK) {
            Ok(Input::Command(Command::Stop)) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(Input::Command(command)) => {
                let before = room;
                apply(&engine, command, &mut room);
                redraw |= room != before;
                changed = true;
            }
            Ok(Input::Event(event)) => {
                if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 {
                    failed = Some(error_text(&engine));
                }
                changed = true;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if let (Some(wic), None) = (&wic, &failed) {
            let mut pts = 0i64;
            // S_FALSE means no new frame, which the wrapper would report as success too.
            let tick = unsafe { (Interface::vtable(&engine).OnVideoStreamTick)(Interface::as_raw(&engine), &mut pts) };
            if tick == S_OK || (redraw && bitmap.is_some()) {
                redraw = false;
                match transfer(&engine, wic, &mut bitmap, room) {
                    Ok(frame) => {
                        *shared.frame.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(frame);
                        shared.wake();
                    }
                    Err(error) => log::debug!("media engine frame: {error:#}"),
                }
            }
        }
        if changed || status_at.elapsed() >= STATUS_EVERY {
            status_at = Instant::now();
            *shared.status() = read_status(&engine, failed.clone());
            shared.wake();
        }
    }
    drop(running);
    Ok(())
}

/// The engine's source: the file as a URL, or its path when it has none.
fn source(path: &Path) -> String {
    url::Url::from_file_path(path).map(String::from).unwrap_or_else(|()| PathBuf::from(path).display().to_string())
}

fn apply(engine: &IMFMediaEngine, command: Command, room: &mut (u32, u32)) {
    let result = unsafe {
        match command {
            // Play from the end starts again from the top, as a <video> does.
            Command::Playing(true) => engine.Play(),
            Command::Playing(false) => engine.Pause(),
            Command::Seek(position) => engine.SetCurrentTime(position.as_secs_f64()),
            Command::Muted(muted) => engine.SetMuted(muted),
            Command::Volume(volume) => engine.SetVolume(f64::from(volume)),
            Command::Fit(width, height) => {
                *room = (width.max(1), height.max(1));
                Ok(())
            }
            Command::Stop => Ok(()),
        }
    };
    if let Err(error) = result {
        log::debug!("media engine: {error}");
    }
}

fn read_status(engine: &IMFMediaEngine, failed: Option<String>) -> Status {
    unsafe {
        let playback = match failed {
            Some(reason) => Playback::Failed(reason),
            None if engine.IsEnded().as_bool() => Playback::Ended,
            None if engine.IsPaused().as_bool() => Playback::Paused,
            None => Playback::Playing,
        };
        let seconds = |value: f64| (value.is_finite() && value >= 0.).then(|| Duration::from_secs_f64(value));
        let duration = seconds(engine.GetDuration()).filter(|duration| !duration.is_zero());
        let mut position = seconds(engine.GetCurrentTime()).unwrap_or_default();
        if playback == Playback::Ended {
            position = duration.unwrap_or(position);
        }
        Status { playback, position, duration, muted: engine.GetMuted().as_bool(), volume: engine.GetVolume() as f32 }
    }
}

fn error_text(engine: &IMFMediaEngine) -> String {
    let Ok(error) = (unsafe { engine.GetError() }) else { return "Windows could not play the file.".into() };
    let extended = unsafe { error.GetExtendedErrorCode() }.err();
    // MF_E_TOPO_SINK_ACTIVATES_UNSUPPORTED: no sound device to play the audio on.
    if extended.as_ref().is_some_and(|error| error.code().0 as u32 == 0xC00D_36FA) {
        return "Windows found no sound output to play this on.".into();
    }
    let detail = extended.map(|error| format!(" ({})", error.message())).unwrap_or_default();
    match MF_MEDIA_ENGINE_ERR(i32::from(unsafe { error.GetErrorCode() })) {
        MF_MEDIA_ENGINE_ERR_SRC_NOT_SUPPORTED => format!("Windows cannot play this kind of file{detail}."),
        MF_MEDIA_ENGINE_ERR_DECODE => format!("Windows could not decode the file{detail}."),
        MF_MEDIA_ENGINE_ERR_ENCRYPTED => "The file is protected and cannot be played here.".into(),
        _ => format!("Windows could not play the file{detail}."),
    }
}

/// `width` x `height` scaled down to fit `room`, at least a pixel each way.
fn fit((width, height): (u32, u32), room: (u32, u32)) -> (u32, u32) {
    let (room_x, room_y) = (room.0.clamp(1, MAX_EDGE), room.1.clamp(1, MAX_EDGE));
    let scale = (f64::from(room_x) / f64::from(width)).min(f64::from(room_y) / f64::from(height)).min(1.);
    (((f64::from(width) * scale).round() as u32).max(1), ((f64::from(height) * scale).round() as u32).max(1))
}

/// The engine's current frame, fitted to `room`. The engine gives the
/// video's size already at its display shape.
fn transfer(engine: &IMFMediaEngine, wic: &IWICImagingFactory, bitmap: &mut Option<(IWICBitmap, u32, u32)>, room: (u32, u32)) -> Result<VideoFrame> {
    let (mut width, mut height) = (0u32, 0u32);
    unsafe { engine.GetNativeVideoSize(Some(&mut width), Some(&mut height))? };
    ensure!(width > 0 && height > 0, "the video has no size yet");
    let (frame_width, frame_height) = fit((width, height), room);
    if !matches!(bitmap, Some((_, w, h)) if *w == frame_width && *h == frame_height) {
        let made = unsafe { wic.CreateBitmap(frame_width, frame_height, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)? };
        *bitmap = Some((made, frame_width, frame_height));
    }
    let Some((target, _, _)) = bitmap.as_ref() else { bail!("no bitmap") };
    let rect = RECT { left: 0, top: 0, right: frame_width as i32, bottom: frame_height as i32 };
    let black = MFARGB { rgbBlue: 0, rgbGreen: 0, rgbRed: 0, rgbAlpha: 255 };
    unsafe { engine.TransferVideoFrame(target, None, &rect, Some(&black))? };
    let area = WICRect { X: 0, Y: 0, Width: frame_width as i32, Height: frame_height as i32 };
    let lock = unsafe { target.Lock(&area, WICBitmapLockRead.0 as u32)? };
    let stride = unsafe { lock.GetStride()? } as usize;
    let (mut size, mut data) = (0u32, null_mut());
    unsafe { lock.GetDataPointer(&mut size, &mut data)? };
    let row = frame_width as usize * 4;
    let rows = frame_height as usize;
    ensure!(!data.is_null() && stride >= row && size as usize >= stride * (rows - 1) + row, "the frame is smaller than its size");
    // SAFETY: the lock's buffer, `size` bytes, valid until the lock is released below.
    let pixels = unsafe { std::slice::from_raw_parts(data, size as usize) };
    let mut bgra = Vec::with_capacity(row * rows);
    for y in 0..rows {
        bgra.extend_from_slice(&pixels[y * stride..y * stride + row]);
    }
    drop(lock);
    // Video is opaque; the bitmap's premultiplied alpha may not say so.
    for pixel in bgra.chunks_exact_mut(4) {
        pixel[3] = 255;
    }
    Ok(VideoFrame { width: frame_width, height: frame_height, bgra })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_fit_their_room_and_keep_their_shape() {
        assert_eq!(fit((1920, 1080), (960, 960)), (960, 540));
        assert_eq!(fit((320, 240), (1920, 1920)), (320, 240));
        assert_eq!(fit((4000, 10), (100, 100)), (100, 1));
    }

    /// A WAV of a second of silence, which every Windows that has Media Foundation plays.
    fn wav(path: &Path) {
        let (rate, samples) = (8000u32, 8000u32);
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + samples * 2).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * 2).to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&(samples * 2).to_le_bytes());
        bytes.resize(bytes.len() + samples as usize * 2, 0);
        std::fs::write(path, bytes).unwrap();
    }

    /// Media Foundation is optional on Windows N and Windows Server, where these do not run.
    fn available() -> bool {
        let present = SystemLibrary::open(windows_sys::core::w!("mfmediaengine.dll")).is_ok();
        if !present {
            eprintln!("skipped: this Windows has no Media Engine");
        }
        present
    }

    fn wait(engine: &Engine, done: impl Fn(&Engine) -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(engine) {
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    #[test]
    fn audio_opens_paused_plays_and_ends() {
        if !available() {
            return;
        }
        let path = std::env::temp_dir().join(format!("boxbox-media-engine-{}.wav", std::process::id()));
        wav(&path);
        let engine = match Engine::open(&path, (320, 240)) {
            Ok(engine) => engine,
            // A machine without a sound device cannot render audio.
            Err(error) if format!("{error:#}").contains("sound output") => {
                eprintln!("skipped: {error:#}");
                return;
            }
            Err(error) => panic!("{error:#}"),
        };
        assert_eq!(engine.status().playback, Playback::Paused);
        assert!(wait(&engine, |engine| engine.status().duration.is_some_and(|duration| duration >= Duration::from_millis(900))), "{:?}", engine.status());
        engine.set_playing(true);
        assert!(wait(&engine, |engine| engine.status().playback == Playback::Ended), "{:?}", engine.status());
        drop(engine);
        std::fs::remove_file(&path).unwrap();
    }

    /// A short H.264 clip, when the test machine has one ready (`BOXBOX_TEST_VIDEO`).
    #[test]
    fn a_video_brings_its_first_frame_paused_then_plays() {
        let Some(path) = std::env::var_os("BOXBOX_TEST_VIDEO").map(PathBuf::from) else { return };
        if !available() {
            return;
        }
        let engine = match Engine::open(&path, (320, 320)) {
            Ok(engine) => engine,
            Err(error) if format!("{error:#}").contains("sound output") => {
                eprintln!("skipped: {error:#}");
                return;
            }
            Err(error) => panic!("{error:#}"),
        };
        assert!(wait(&engine, |engine| engine.take_frame().is_some_and(|frame| frame.width <= 320 && frame.height <= 320 && frame.bgra.len() == frame.width as usize * frame.height as usize * 4)));
        assert_eq!(engine.status().playback, Playback::Paused);
        engine.seek(Duration::from_millis(500));
        engine.set_playing(true);
        assert!(wait(&engine, |engine| engine.status().position > Duration::from_millis(600)), "{:?}", engine.status());
        assert!(wait(&engine, |engine| engine.take_frame().is_some()));
    }
}
