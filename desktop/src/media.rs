use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

#[cfg(not(windows))]
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::api::{Api, FileInfo, Purpose};

const MAX_STAGED_NAME_BYTES: usize = 240;
static STAGING_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Resolve a file to a local real path or stage a private remote copy for desktop use.
pub fn prepare_file(api: &Api, item: &FileInfo) -> Result<PathBuf> {
    prepare_file_at_most(api, item, Purpose::Copy, None)
}

/// As `prepare_file`, for `purpose`, but a provider's file is copied only up
/// to `limit` bytes, whatever its listing said; past that, the copy stops and
/// is removed. The copy is named as its representation says, so a Google Doc
/// staged for a preview is a `.pdf`; one that gives no bytes is `Unavailable`.
pub fn prepare_file_at_most(api: &Api, item: &FileInfo, purpose: Purpose, limit: Option<u64>) -> Result<PathBuf> {
    ensure_file(item)?;
    if let Some(path) = local_file(api, &item.path)? {
        return Ok(path);
    }
    // A shortcut's target, looked up by ID, names the copy: `Paper.pdf`.
    let item = &api.resolve(item)?;
    ensure_file(item)?;
    let representation = api.representation(item, purpose);
    if let Some(unavailable) = representation.unavailable() {
        return Err(unavailable.into());
    }

    let staging_dir = create_staging_dir()?;
    let mut staged_item = item.clone();
    staged_item.name = safe_staged_name(&representation.name);
    let target = staging_dir.join(&staged_item.name);
    let result = (|| {
        if target.try_exists()? {
            bail!("staging target already exists");
        }
        let downloaded = api
            .download_at_most(&staged_item, purpose, &staging_dir, limit)
            .with_context(|| format!("cannot stage remote file {}", item.path))?;
        if downloaded != target || !downloaded.is_file() {
            bail!("provider returned an unexpected staged file path");
        }
        Ok(downloaded)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging_dir);
    }
    result
}

/// Prepare a file and ask the platform's default application to open it.
pub fn open_file(api: &Api, item: &FileInfo) -> Result<PathBuf> {
    // As it is staged: a shortcut named `Tool` to `tool.exe` is a program.
    #[cfg(windows)]
    let item = &match api.is_local() {
        true => item.clone(),
        false => api.resolve(item)?,
    };
    #[cfg(windows)]
    if !api.is_local() && crate::launch::program(Path::new(&safe_staged_name(&api.representation(item, Purpose::Copy).name))) {
        bail!("Download this program before running it");
    }
    let path = prepare_file(api, item)?;
    open_default_application(&path)?;
    #[cfg(windows)]
    if api.is_local() {
        crate::windows::add_recent(&path);
    }
    Ok(path)
}


/// Return a PNG thumbnail, rendering local files natively and requesting remote thumbnails directly.
pub fn thumbnail(api: &Api, item: &FileInfo, width: u32, height: u32) -> Result<Vec<u8>> {
    let _span = crate::profile::span("thumbnail").with(|| format!("{} {width}x{height}", item.path));
    ensure_file(item)?;
    if let Some(path) = local_file(api, &item.path)? {
        return crate::local::thumbnails::thumbnail(&path, width, height);
    }
    let bytes = api
        .thumbnail(&item.path, width, height)
        .with_context(|| format!("cannot request remote thumbnail for {}", item.path))?;
    boxbox_thumbnail::thumbnail_bytes(&bytes, width, height)
        .with_context(|| format!("cannot decode remote thumbnail for {}", item.path))
}

fn ensure_file(item: &FileInfo) -> Result<()> {
    if item.is_dir {
        bail!("operation requires a file, not a directory");
    }
    Ok(())
}

fn local_file(api: &Api, virtual_path: &str) -> Result<Option<PathBuf>> {
    api.local_path(virtual_path)
}

fn create_staging_dir() -> Result<PathBuf> {
    let temp_dir = std::env::temp_dir();
    for _ in 0..32 {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let sequence = STAGING_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let path = temp_dir.join(format!(
            "boxbox-open-{}-{timestamp:x}-{sequence:x}",
            std::process::id()
        ));
        match create_private_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error).context("cannot create private staging directory"),
        }
    }
    bail!("cannot allocate a unique private staging directory")
}

fn create_private_dir(path: &Path) -> std::io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

fn safe_staged_name(name: &str) -> String {
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension))
            if !extension.is_empty()
                && extension.len() <= 16
                && extension.bytes().all(|byte| byte.is_ascii_alphanumeric()) =>
        {
            (stem, extension.to_ascii_lowercase())
        }
        _ => (name, String::new()),
    };
    let mut stem = stem
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || "._-".contains(character) {
                character
            } else {
                '_'
            }
        })
        .collect::<String>();
    stem = stem.trim_matches('.').to_owned();
    if stem.is_empty() {
        stem.push_str("file");
    }
    let extension_bytes = if extension.is_empty() {
        0
    } else {
        extension.len() + 1
    };
    let max_stem_bytes = MAX_STAGED_NAME_BYTES.saturating_sub(extension_bytes);
    stem.truncate(max_stem_bytes);
    if extension.is_empty() {
        stem
    } else {
        format!("{stem}.{extension}")
    }
}

fn open_default_application(path: &Path) -> Result<()> {
    #[cfg(target_os = "linux")]
    if crate::sandbox::flatpak() {
        crate::sandbox::open_file(path, false)?;
    } else {
        Command::new("xdg-open")
            .arg(path)
            .spawn()
            .with_context(|| format!("cannot open {} in its default application", path.display()))?;
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(path)
            .spawn()
            .with_context(|| format!("cannot open {} in its default application", path.display()))?;
    }
    #[cfg(target_os = "windows")]
    {
        crate::windows::open(path)?;
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    bail!("opening files is unsupported on this platform");
    Ok(())
}
