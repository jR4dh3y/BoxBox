//! Video and audio playback for Quick Look and the Details panel, in a media
//! helper process (`helper.rs`): GStreamer on Linux, the framework GNOME
//! Videos, Sushi and KDE's players use, and Media Foundation's Media Engine on
//! Windows, as the Films & TV app uses. The helper plays the sound itself and
//! sends each video frame, scaled to the room it is shown in, as BGRA. A
//! player opens paused on its first frame; Play starts it.

use std::ffi::OsString;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use anyhow::{bail, Context as _, Result};

use crate::helper::{self, Fields, Helper, Input, Limits, Output};

#[cfg(target_os = "linux")]
#[path = "player/gstreamer.rs"]
mod engine;

#[cfg(windows)]
#[path = "player/media_foundation.rs"]
mod engine;

/// Frames are scaled down to fit this, and to the room they are shown in.
pub(crate) const MAX_EDGE: u32 = 1920;
/// How long a file may take to open.
const OPEN_WAIT: Duration = Duration::from_secs(20);
/// Private memory for the decoders: an 8K stream's reference frames take
/// about 1 GB, and a file that claims a larger frame stops the helper.
const DATA: u64 = 4 << 30;

const STATUS: u8 = 1;
const FRAME: u8 = 2;
const PLAY: u8 = 3;
const SEEK: u8 = 4;
const MUTE: u8 = 5;
const FIT: u8 = 6;
const VOLUME: u8 = 7;

/// A decoded picture, BGRA, `width * 4` bytes a row.
pub(crate) struct VideoFrame {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bgra: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Playback {
    Playing,
    Paused,
    Ended,
    Failed(String),
}

#[derive(Clone, Debug)]
pub(crate) struct Status {
    pub(crate) playback: Playback,
    pub(crate) position: Duration,
    /// Unknown until the stream says, and for live streams.
    pub(crate) duration: Option<Duration>,
    pub(crate) muted: bool,
    /// From 0 to 1, as the system mixer shows it.
    pub(crate) volume: f32,
}

impl Default for Status {
    fn default() -> Self {
        Self { playback: Playback::Paused, position: Duration::ZERO, duration: None, muted: false, volume: 1. }
    }
}

/// The volume and mute the user set last, which the next player starts with,
/// as Totem and mpv keep them from one file to the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sound {
    pub(crate) volume: f32,
    pub(crate) muted: bool,
}

static SOUND: Mutex<Sound> = Mutex::new(Sound { volume: 1., muted: false });

pub(crate) fn sound() -> Sound {
    *SOUND.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn remember(change: impl FnOnce(&mut Sound)) {
    change(&mut SOUND.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
}

/// Sets what the next player starts with, for a volume changed before a player is ready.
pub(crate) fn set_sound(sound: Sound) {
    remember(|remembered| *remembered = sound);
}

/// The speaker glyph for a volume, as GNOME and Windows draw it.
pub(crate) fn speaker(muted: bool, volume: f32) -> &'static str {
    match (muted, volume) {
        (true, _) => "volume-x",
        (false, volume) if volume <= 0. => "volume-x",
        (false, volume) if volume < 0.5 => "volume-1",
        _ => "volume-2",
    }
}

impl Status {
    fn encode(&self) -> Vec<u8> {
        let (kind, reason) = match &self.playback {
            Playback::Playing => (0u8, ""),
            Playback::Paused => (1, ""),
            Playback::Ended => (2, ""),
            Playback::Failed(reason) => (3, reason.as_str()),
        };
        let mut payload = vec![kind, u8::from(self.muted)];
        payload.extend_from_slice(&nanos(self.position).to_le_bytes());
        payload.extend_from_slice(&self.duration.map_or(u64::MAX, nanos).to_le_bytes());
        payload.extend_from_slice(&self.volume.to_bits().to_le_bytes());
        payload.extend_from_slice(reason.as_bytes());
        payload
    }

    fn decode(payload: &[u8]) -> Result<Self> {
        let [kind, muted, rest @ ..] = payload else { bail!("the media helper sent a short message") };
        let mut fields = Fields(rest);
        let position = Duration::from_nanos(fields.u64()?);
        let duration = fields.u64()?;
        let volume = fields.f32()?;
        let volume = if volume.is_finite() { volume.clamp(0., 1.) } else { 1. };
        let reason = String::from_utf8_lossy(&fields.rest()).chars().take(500).collect::<String>();
        let playback = match kind {
            0 => Playback::Playing,
            1 => Playback::Paused,
            2 => Playback::Ended,
            _ => Playback::Failed(if reason.is_empty() { "The file could not be played.".into() } else { reason }),
        };
        Ok(Self { playback, position, duration: (duration != u64::MAX).then(|| Duration::from_nanos(duration)), muted: *muted != 0, volume })
    }
}

fn nanos(time: Duration) -> u64 {
    u64::try_from(time.as_nanos()).unwrap_or(u64::MAX - 1)
}

/// `1:05`, or `1:02:05` past an hour.
pub(crate) fn clock(time: Duration) -> String {
    let seconds = time.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

struct Shared {
    frame: Mutex<Option<VideoFrame>>,
    status: Mutex<Status>,
    wake: async_channel::Sender<()>,
    /// Set when the player is dropped, so the reader ends even if the helper lingers.
    stop: std::sync::atomic::AtomicBool,
}

impl Shared {
    fn status(&self) -> MutexGuard<'_, Status> {
        self.status.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// The app's side of a media helper. Dropping it stops the helper.
pub(crate) struct Player {
    helper: Arc<Helper>,
    shared: Arc<Shared>,
    changes: async_channel::Receiver<()>,
    reader: Option<std::thread::JoinHandle<()>>,
    /// The room last sent, width and height packed.
    fitted: std::sync::atomic::AtomicU64,
}

impl Player {
    /// Opens the file paused on its first frame, scaled to fit `room` device
    /// pixels, at the volume the user set last.
    pub(crate) fn open(path: &Path, room: (u32, u32)) -> Result<Self> {
        let Sound { volume, muted } = sound();
        let args = vec![
            path.as_os_str().to_owned(),
            room.0.to_string().into(),
            room.1.to_string().into(),
            volume.to_string().into(),
            u8::from(muted).to_string().into(),
        ];
        let helper = Arc::new(Helper::spawn("media", args, Limits::Data(DATA))?);
        let (tag, payload) = helper.receive(Some(OPEN_WAIT)).context("the file did not open")?;
        let status = match tag {
            STATUS => Status::decode(&payload)?,
            helper::ERROR => return Err(helper::failure(&payload)),
            _ => bail!("the media helper sent an unexpected message"),
        };
        if let Playback::Failed(reason) = status.playback {
            bail!(reason);
        }
        let (wake, changes) = async_channel::bounded(1);
        let shared = Arc::new(Shared { frame: Mutex::new(None), status: Mutex::new(status), wake, stop: false.into() });
        let reader = std::thread::Builder::new()
            .name("media-reader".into())
            .spawn({
                let (helper, shared) = (helper.clone(), shared.clone());
                move || read(&helper, &shared)
            })
            .context("cannot start the media reader")?;
        Ok(Self { helper, shared, changes, reader: Some(reader), fitted: (u64::from(room.0) << 32 | u64::from(room.1)).into() })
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
        {
            let mut status = self.shared.status();
            match (&status.playback, playing) {
                (Playback::Failed(_), _) => return,
                (_, true) => status.playback = Playback::Playing,
                (_, false) => status.playback = Playback::Paused,
            }
        }
        if let Err(error) = self.helper.send(PLAY, &[u8::from(playing)]) {
            log::warn!("media helper: {error:#}");
        }
    }

    pub(crate) fn seek(&self, position: Duration) {
        self.shared.status().position = position;
        if let Err(error) = self.helper.send_latest(SEEK, &nanos(position).to_le_bytes()) {
            log::warn!("media helper: {error:#}");
        }
    }

    pub(crate) fn set_muted(&self, muted: bool) {
        remember(|sound| sound.muted = muted);
        self.shared.status().muted = muted;
        if let Err(error) = self.helper.send(MUTE, &[u8::from(muted)]) {
            log::warn!("media helper: {error:#}");
        }
    }

    /// Sets the volume, from 0 to 1, and unmutes, as a mixer's slider does.
    pub(crate) fn set_volume(&self, volume: f32) {
        let volume = volume.clamp(0., 1.);
        remember(|sound| *sound = Sound { volume, muted: false });
        {
            let mut status = self.shared.status();
            status.volume = volume;
            status.muted = false;
        }
        if let Err(error) = self.helper.send_latest(VOLUME, &volume.to_bits().to_le_bytes()) {
            log::warn!("media helper: {error:#}");
        }
    }

    /// Frames are scaled to fit `width` x `height` device pixels, the room they are shown in.
    pub(crate) fn fit(&self, width: u32, height: u32) {
        // The panel asks every frame it draws; the helper hears only changes.
        let packed = u64::from(width) << 32 | u64::from(height);
        if self.fitted.load(std::sync::atomic::Ordering::Relaxed) == packed {
            return;
        }
        let mut payload = width.to_le_bytes().to_vec();
        payload.extend_from_slice(&height.to_le_bytes());
        // Remembered only once queued, so a refused size is asked again next frame.
        match self.helper.send_latest(FIT, &payload) {
            Ok(()) => self.fitted.store(packed, std::sync::atomic::Ordering::Relaxed),
            Err(error) => log::debug!("media helper: {error:#}"),
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.stop.store(true, std::sync::atomic::Ordering::Release);
        self.helper.kill();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

/// How long the reader waits for a message before it checks whether the player is gone.
const READ_WAIT: Duration = Duration::from_millis(100);

/// The helper's frames and status, until it stops or the player is dropped.
fn read(helper: &Helper, shared: &Shared) {
    loop {
        if shared.stop.load(std::sync::atomic::Ordering::Acquire) {
            return;
        }
        match helper.receive_within(READ_WAIT) {
            Ok(None) => continue,
            Ok(Some((FRAME, payload))) => match helper::frame(payload, MAX_EDGE) {
                Ok((width, height, bgra)) => *shared.frame.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(VideoFrame { width, height, bgra }),
                Err(error) => log::warn!("media helper: {error:#}"),
            },
            Ok(Some((STATUS, payload))) => match Status::decode(&payload) {
                Ok(status) => *shared.status() = status,
                Err(error) => log::warn!("media helper: {error:#}"),
            },
            Ok(Some((helper::ERROR, payload))) => shared.status().playback = Playback::Failed(format!("{:#}", helper::failure(&payload))),
            Ok(Some(_)) => log::warn!("media helper: an unexpected message"),
            Err(_) => {
                let mut status = shared.status();
                if !matches!(status.playback, Playback::Failed(_)) {
                    status.playback = Playback::Failed("The player stopped while reading this file.".into());
                }
                drop(status);
                let _ = shared.wake.try_send(());
                return;
            }
        }
        let _ = shared.wake.try_send(());
    }
}

/// The helper's side: `media PATH WIDTH HEIGHT VOLUME MUTED`.
pub(crate) fn serve(args: Vec<OsString>, mut input: Input, output: &mut Output) -> Result<()> {
    let [path, width, height, volume, muted] = args.as_slice() else { bail!("the media helper takes a path, a size and a volume") };
    let number = |arg: &OsString| arg.to_str().and_then(|arg| arg.parse::<u32>().ok()).context("not a size");
    let volume = volume.to_str().and_then(|volume| volume.parse::<f32>().ok()).filter(|volume| volume.is_finite()).context("not a volume")?.clamp(0., 1.);
    let engine = Arc::new(engine::Engine::open(Path::new(path), (number(width)?, number(height)?))?);
    engine.set_volume(volume);
    engine.set_muted(muted == "1");
    // Later changes are measured against what the app was sent, not a second look.
    let mut sent = engine.status().encode();
    helper::send(output, STATUS, &sent)?;
    enum Event {
        Changed,
        Quit,
    }
    let (events, received) = std::sync::mpsc::channel();
    std::thread::spawn({
        let (engine, events) = (engine.clone(), events.clone());
        move || {
            // Commands until the app closes the player.
            while let Ok((tag, payload)) = helper::receive(&mut input) {
                let mut fields = Fields(&payload);
                match tag {
                    PLAY => engine.set_playing(payload.first().is_some_and(|playing| *playing != 0)),
                    SEEK => {
                        if let Ok(nanos) = fields.u64() {
                            engine.seek(Duration::from_nanos(nanos));
                        }
                    }
                    MUTE => engine.set_muted(payload.first().is_some_and(|muted| *muted != 0)),
                    VOLUME => {
                        if let Ok(volume) = fields.f32() {
                            if volume.is_finite() {
                                // A volume unmutes, as `Player::set_volume` does.
                                engine.set_volume(volume.clamp(0., 1.));
                                engine.set_muted(false);
                            }
                        }
                    }
                    FIT => {
                        if let (Ok(width), Ok(height)) = (fields.u32(), fields.u32()) {
                            engine.fit(width, height);
                        }
                    }
                    _ => {}
                }
            }
            let _ = events.send(Event::Quit);
        }
    });
    std::thread::spawn({
        let changes = engine.changes();
        move || {
            while changes.recv_blocking().is_ok() {
                if events.send(Event::Changed).is_err() {
                    break;
                }
            }
        }
    });
    while let Ok(Event::Changed) = received.recv() {
        if let Some(frame) = engine.take_frame() {
            helper::send(output, FRAME, &helper::frame_payload(frame.width, frame.height, &frame.bgra))?;
        }
        let status = engine.status().encode();
        if status != sent {
            helper::send(output, STATUS, &status)?;
            sent = status;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_as_a_player_shows_them() {
        assert_eq!(clock(Duration::from_millis(65_900)), "1:05");
        assert_eq!(clock(Duration::from_secs(3725)), "1:02:05");
        assert_eq!(clock(Duration::ZERO), "0:00");
    }

    #[test]
    fn the_speaker_shows_the_level() {
        assert_eq!(speaker(true, 1.), "volume-x");
        assert_eq!(speaker(false, 0.), "volume-x");
        assert_eq!(speaker(false, 0.3), "volume-1");
        assert_eq!(speaker(false, 0.8), "volume-2");
    }

    #[test]
    fn a_status_reads_back_as_it_was_sent() {
        let status = Status { playback: Playback::Failed("no codec".into()), position: Duration::from_millis(1500), duration: None, muted: true, volume: 0.25 };
        let read = Status::decode(&status.encode()).unwrap();
        assert_eq!((read.playback, read.position, read.duration, read.muted, read.volume), (Playback::Failed("no codec".into()), Duration::from_millis(1500), None, true, 0.25));
        let playing = Status { playback: Playback::Playing, duration: Some(Duration::from_secs(9)), ..Status::default() };
        assert_eq!(Status::decode(&playing.encode()).unwrap().duration, Some(Duration::from_secs(9)));
        assert!(Status::decode(&[0]).is_err());
    }
}
