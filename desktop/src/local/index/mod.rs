//! The system's own file index, which other file managers ask too:
//! LocalSearch (Tracker 3) on Linux, Windows Search on Windows. BoxBox keeps
//! no index of this computer. Where the system's covers a folder, search
//! asks it for names and for words inside files; elsewhere the walk finds
//! names, and the index adds the words it holds. The gallery and this
//! computer's smart folders read capture dates from it. Every call blocks.

#[cfg(target_os = "linux")]
mod cursor;
#[cfg(target_os = "linux")]
mod tracker;
#[cfg(target_os = "linux")]
use tracker as engine;
#[cfg(windows)]
use crate::windows::search_index as engine;

use std::path::{Path, PathBuf};

use anyhow::Result;
use chrono::NaiveDateTime;

use crate::catalog::search::Span;
use crate::catalog::Kind;

/// Which index this system keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    LocalSearch,
    WindowsSearch,
}

impl Engine {
    pub const fn ours() -> Self {
        if cfg!(windows) { Self::WindowsSearch } else { Self::LocalSearch }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::LocalSearch => "LocalSearch",
            Self::WindowsSearch => "Windows Search",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Running { indexing: bool },
    /// Installed, but not running; BoxBox does not start it.
    Stopped,
    Missing,
}

/// A file whose text holds the search's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordHit {
    pub real: PathBuf,
    pub snippet: Vec<Span>,
}

/// A photo or video, with what the index read from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Media {
    pub real: PathBuf,
    pub kind: Kind,
    pub taken: Option<NaiveDateTime>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u64>,
}

/// The most names or files one question returns.
pub const LIMIT: usize = 20_000;

pub fn state() -> State {
    engine::state()
}

/// The folders the system indexes.
pub fn roots() -> Result<Vec<PathBuf>> {
    engine::roots()
}

/// Whether the index holds everything below `folder` and has read it.
pub fn covers(folder: &Path) -> bool {
    engine::covers(folder).unwrap_or_else(|error| {
        log::debug!("{} cannot say whether it covers {}: {error:#}", Engine::ours().name(), folder.display());
        false
    })
}

/// Entries below `folder` whose names hold every one of `words`, lower case.
pub fn names(folder: &Path, words: &[String]) -> Result<Vec<PathBuf>> {
    engine::names(folder, words, LIMIT)
}

/// Files below `folder` whose text holds every one of `words`, best first.
pub fn words(folder: &Path, words: &[String]) -> Result<Vec<WordHit>> {
    engine::words(folder, words, 200)
}

/// Photos and videos below `folders`.
pub fn media(folders: &[PathBuf], kinds: &[Kind]) -> Result<Vec<Media>> {
    engine::media(folders, kinds, LIMIT)
}
