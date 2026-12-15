//! Video and audio playback for Quick Look: GStreamer on Linux, the framework
//! GNOME Videos, Sushi and KDE's players use. Windows has no player yet; its
//! previews show the file's thumbnail and open the file in its app.

use std::time::Duration;

#[cfg(target_os = "linux")]
#[path = "player/gstreamer.rs"]
mod platform;

#[cfg(not(target_os = "linux"))]
mod platform {
    use super::{Start, Status, VideoFrame};

    /// No player on this platform: `open` always fails, so none exists.
    pub(crate) enum Player {}

    impl Player {
        pub(crate) fn open(_: &std::path::Path, _: Start, _: (u32, u32)) -> anyhow::Result<Self> {
            anyhow::bail!("Playing media here is not available on this system yet")
        }
        pub(crate) fn changes(&self) -> async_channel::Receiver<()> {
            match *self {}
        }
        pub(crate) fn take_frame(&self) -> Option<VideoFrame> {
            match *self {}
        }
        pub(crate) fn fit(&self, _: u32, _: u32) {
            match *self {}
        }
        pub(crate) fn status(&self) -> Status {
            match *self {}
        }
        pub(crate) fn set_playing(&self, _: bool) {
            match *self {}
        }
        pub(crate) fn seek(&self, _: std::time::Duration) {
            match *self {}
        }
        pub(crate) fn set_muted(&self, _: bool) {
            match *self {}
        }
    }
}

pub(crate) use platform::Player;

/// Whether a player starts playing, as Quick Look's does, or waits on its
/// first frame, as the Details panel's does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) enum Start {
    Playing,
    Paused,
}

/// A decoded picture, BGRA, `width * 4` bytes a row.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) struct VideoFrame {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bgra: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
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
}

impl Default for Status {
    fn default() -> Self {
        Self { playback: Playback::Playing, position: Duration::ZERO, duration: None, muted: false }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_as_a_player_shows_them() {
        assert_eq!(clock(Duration::from_millis(65_900)), "1:05");
        assert_eq!(clock(Duration::from_secs(3725)), "1:02:05");
        assert_eq!(clock(Duration::ZERO), "0:00");
    }
}
