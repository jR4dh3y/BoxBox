//! What an item gives when it is previewed or copied out, known before
//! either step: the name its file gets here, its type, and whether its bytes
//! are its own, a conversion, or not on offer at all. Quick Look, media
//! staging, transfers and drags to other apps all start from it.

/// Why the bytes are wanted. A Google Doc is previewed as a PDF, which
/// BoxBox draws, and copied as DOCX, which an editor opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Preview,
    Copy,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Representation {
    /// Safe as a file name here and on a server, with the extension its type needs.
    pub name: String,
    pub mime_type: String,
    pub form: Form,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// The item's own bytes; a folder is walked.
    Own,
    /// Converted by the provider, as a Google Doc to PDF or DOCX.
    Export,
    /// No bytes: the item opens only on the provider's website.
    WebOnly(WebOnly),
}

impl Representation {
    /// An item that arrives as it is, under its own name.
    pub(crate) fn own(name: &str, is_dir: bool) -> Self {
        let mime_type = match is_dir {
            true => "inode/directory".to_string(),
            false => crate::local::mime::from_name(std::path::Path::new(name)).unwrap_or_else(|| "application/octet-stream".into()),
        };
        Self { name: name.to_string(), mime_type, form: Form::Own }
    }

    /// The reason it gives no bytes, as an error a copy or preview reports.
    pub fn unavailable(&self) -> Option<Unavailable> {
        match self.form {
            Form::WebOnly(reason) => Some(Unavailable::WebOnly(reason)),
            Form::Own | Form::Export => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebOnly {
    /// Its owner turned off downloading.
    DownloadOff,
    /// A Google type with no file form, such as Forms or Sites.
    NoFileForm,
    /// Google converts at most 10 MB of a document, and this one is larger.
    TooLargeToExport,
}

/// An item BoxBox cannot fetch, for a reason trying again does not change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unavailable {
    WebOnly(WebOnly),
    /// A shortcut whose target was deleted or is no longer shared.
    BrokenShortcut,
}

impl std::fmt::Display for Unavailable {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::WebOnly(WebOnly::DownloadOff) => "Its owner turned off downloading, so it opens only in Google Drive.",
            Self::WebOnly(WebOnly::NoFileForm) => "Google Drive has no file version of this kind of item, so it opens only in Google Drive.",
            Self::WebOnly(WebOnly::TooLargeToExport) => "It is too large for Google Drive to convert, so it opens only in Google Drive.",
            Self::BrokenShortcut => "This shortcut leads to an item you can no longer open. It may have been deleted, or its owner stopped sharing it.",
        })
    }
}

impl std::error::Error for Unavailable {}

/// The `Unavailable` somewhere in `error`'s chain.
pub fn unavailable(error: &anyhow::Error) -> Option<Unavailable> {
    error.chain().find_map(|cause| cause.downcast_ref::<Unavailable>().copied())
}

/// A shortcut as browsing and copying see it, before its target is fetched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutTo {
    pub folder: bool,
    /// The target's name, once a listing or lookup brought it.
    pub target: Option<String>,
}
