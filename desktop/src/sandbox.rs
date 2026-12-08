//! Running inside Flatpak. The host's apps and desktop entries are out of reach
//! there, so files open through the desktop portal's OpenURI, which hands the
//! host a file descriptor and lets it pick or ask for the app.

use std::path::Path;
use std::sync::OnceLock;

use anyhow::{Context as _, Result};
use ashpd::desktop::open_uri::OpenFileRequest;
use ashpd::desktop::ResponseError;

/// Whether this process runs in a Flatpak sandbox.
pub fn flatpak() -> bool {
    static FLATPAK: OnceLock<bool> = OnceLock::new();
    *FLATPAK.get_or_init(|| Path::new("/.flatpak-info").exists() || std::env::var_os("FLATPAK_ID").is_some_and(|id| !id.is_empty()))
}

/// Opens `path` in its default app, or with `ask` lets the user choose the app
/// in the desktop's own dialog. Blocks until the portal answers; a dismissed
/// dialog is not an error.
pub fn open_file(path: &Path, ask: bool) -> Result<()> {
    let file = std::fs::File::open(path).with_context(|| format!("cannot read {}", path.display()))?;
    async_io::block_on(async {
        let request = OpenFileRequest::default().ask(ask).send_file(&file).await?;
        match request.response() {
            Err(ashpd::Error::Response(ResponseError::Cancelled)) => Ok(()),
            other => other,
        }
    })
    .context("the desktop portal could not open it")
}
