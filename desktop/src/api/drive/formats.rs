//! Drive items as files: what Google's own types convert to for a preview
//! and for a copy, and the names their files get here.

use crate::api::{Form, Purpose, Representation, WebOnly};

pub(crate) const FOLDER: &str = "application/vnd.google-apps.folder";
pub(crate) const SHORTCUT: &str = "application/vnd.google-apps.shortcut";
const GOOGLE: &str = "application/vnd.google-apps.";
const PDF: (&str, &str) = ("application/pdf", "pdf");
/// Room for " (copy 12)" under the usual 255-byte limit of a file name.
const MAX_NAME_BYTES: usize = 240;
/// The name of an item whose own name is no file name, such as `..`.
const UNTITLED: &str = "Untitled";

/// What a Google type converts to, with the extension of the result, or
/// `None` for a type that has no file form, such as Forms or Sites.
fn export(mime_type: &str, purpose: Purpose) -> Option<(&'static str, &'static str)> {
    Some(match (mime_type.strip_prefix(GOOGLE)?, purpose) {
        ("document" | "spreadsheet" | "presentation", Purpose::Preview) => PDF,
        ("document", Purpose::Copy) => ("application/vnd.openxmlformats-officedocument.wordprocessingml.document", "docx"),
        ("spreadsheet", Purpose::Copy) => ("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "xlsx"),
        ("presentation", Purpose::Copy) => ("application/vnd.openxmlformats-officedocument.presentationml.presentation", "pptx"),
        ("drawing", _) => ("image/png", "png"),
        _ => return None,
    })
}

/// The facts a representation is worked out from.
pub(super) struct Facts<'a> {
    /// The name Drive shows, made safe to display.
    pub name: &'a str,
    /// The extension its own bytes need when `name` lacks it, as a shortcut
    /// named `Paper` to `paper.pdf` needs `pdf`: apps are chosen by it.
    pub extension: Option<&'a str>,
    pub mime_type: &'a str,
    pub can_download: bool,
    /// The types Google refused to convert it to for their size. Its 10 MB
    /// limit is on the result, so a PDF may be refused and a DOCX not.
    pub too_large: &'a [String],
}

/// What an item gives for `purpose`: its own bytes, a conversion, or only its page in Drive.
pub(super) fn represent(facts: &Facts<'_>, purpose: Purpose) -> Representation {
    let own = |form| Representation { name: file_name(facts.name, facts.extension), mime_type: Some(facts.mime_type.to_string()), form };
    if facts.mime_type == FOLDER {
        return own(Form::Own);
    }
    if !facts.can_download {
        return own(Form::WebOnly(WebOnly::DownloadOff));
    }
    if !facts.mime_type.starts_with(GOOGLE) {
        return own(Form::Own);
    }
    match export(facts.mime_type, purpose) {
        Some((mime_type, _)) if facts.too_large.iter().any(|refused| refused == mime_type) => own(Form::WebOnly(WebOnly::TooLargeToExport)),
        Some((mime_type, extension)) => Representation { name: file_name(facts.name, Some(extension)), mime_type: Some(mime_type.into()), form: Form::Export },
        None => own(Form::WebOnly(WebOnly::NoFileForm)),
    }
}

/// A display name as a file name that is safe on this computer and on a
/// BoxBox server, ending in `.extension` when one is given and missing.
/// The display name already has no slashes or control characters.
pub(in crate::api) fn file_name(display: &str, extension: Option<&str>) -> String {
    let name: String = display.chars().map(|letter| if letter == '\\' { '\u{2216}' } else { letter }).collect();
    let name = if matches!(name.as_str(), "." | "..") || name.trim().is_empty() { UNTITLED.to_string() } else { name };
    let name = match extension.filter(|extension| !has_extension(&name, extension)) {
        Some(extension) => format!("{}.{extension}", shortened(&name, MAX_NAME_BYTES - extension.len() - 1)),
        None => shortened(&name, MAX_NAME_BYTES),
    };
    // Last, so Windows' rules judge the name as it is written.
    #[cfg(windows)]
    let name = windows_safe(&name);
    name
}

/// The extension a file of this type usually has, for a shortcut whose
/// target's own name is not known, as rclone lists a target only under
/// its shortcut's name.
pub(super) fn type_extension(mime_type: &str) -> Option<&'static str> {
    Some(match mime_type {
        "application/pdf" => "pdf",
        "text/plain" => "txt",
        "text/csv" => "csv",
        "text/html" => "html",
        "text/markdown" => "md",
        "application/json" => "json",
        "application/xml" | "text/xml" => "xml",
        "application/rtf" => "rtf",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "image/heic" => "heic",
        "image/tiff" => "tif",
        "image/bmp" => "bmp",
        "video/mp4" => "mp4",
        "video/quicktime" => "mov",
        "video/webm" => "webm",
        "video/x-matroska" => "mkv",
        "audio/mpeg" => "mp3",
        "audio/mp4" => "m4a",
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/flac" => "flac",
        "audio/ogg" => "ogg",
        "application/zip" => "zip",
        "application/gzip" => "gz",
        "application/epub+zip" => "epub",
        "application/msword" => "doc",
        "application/vnd.ms-excel" => "xls",
        "application/vnd.ms-powerpoint" => "ppt",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => "docx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => "xlsx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => "pptx",
        "application/vnd.oasis.opendocument.text" => "odt",
        "application/vnd.oasis.opendocument.spreadsheet" => "ods",
        "application/vnd.oasis.opendocument.presentation" => "odp",
        _ => return None,
    })
}

/// The extension of a file name, such as `pdf` for `paper.pdf`: letters and
/// digits after its last dot, which is neither first nor last.
pub(super) fn extension_of(name: &str) -> Option<&str> {
    name.rsplit_once('.').filter(|(stem, extension)| !stem.is_empty() && (1..=16).contains(&extension.len()) && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())).map(|(_, extension)| extension)
}

fn has_extension(name: &str, extension: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(stem, own)| !stem.is_empty() && own.eq_ignore_ascii_case(extension))
}

/// `name` cut to `max` bytes on a character boundary, keeping a short
/// extension. The cut never ends in a space or a dot, which Windows refuses.
fn shortened(name: &str, max: usize) -> String {
    if name.len() <= max {
        return name.to_string();
    }
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 && name.len() - dot <= 17 => name.split_at(dot),
        _ => (name, ""),
    };
    let mut end = max.saturating_sub(extension.len()).min(stem.len());
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    let stem = stem[..end].trim_end_matches(['.', ' ']);
    format!("{}{extension}", if stem.is_empty() { UNTITLED } else { stem })
}

/// What Windows refuses in a name becomes `_`, and a device name such as
/// `CON` gets a `_` in front.
#[cfg(windows)]
fn windows_safe(name: &str) -> String {
    let name = crate::transfer::fat_safe(name);
    match crate::windows::validate_name(&name) {
        Ok(()) => name,
        Err(_) => format!("_{name}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts<'a>(name: &'a str, mime_type: &'a str) -> Facts<'a> {
        Facts { name, extension: None, mime_type, can_download: true, too_large: &[] }
    }

    #[test]
    fn docs_sheets_and_slides_convert_with_the_right_types_and_extensions() {
        let cases = [
            ("application/vnd.google-apps.document", "Report.docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
            ("application/vnd.google-apps.spreadsheet", "Report.xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
            ("application/vnd.google-apps.presentation", "Report.pptx", "application/vnd.openxmlformats-officedocument.presentationml.presentation"),
            ("application/vnd.google-apps.drawing", "Report.png", "image/png"),
        ];
        for (google, name, mime_type) in cases {
            let copy = represent(&facts("Report", google), Purpose::Copy);
            assert_eq!((copy.name.as_str(), copy.mime_type.as_deref(), copy.form), (name, Some(mime_type), Form::Export), "{google}");
        }
        for google in ["document", "spreadsheet", "presentation"].map(|kind| format!("{GOOGLE}{kind}")) {
            let preview = represent(&facts("Report", &google), Purpose::Preview);
            assert_eq!((preview.name.as_str(), preview.mime_type.as_deref(), preview.form), ("Report.pdf", Some("application/pdf"), Form::Export), "{google}");
        }
        // A Word file converted to a Doc keeps its one extension.
        assert_eq!(represent(&facts("Plan.DOCX", "application/vnd.google-apps.document"), Purpose::Copy).name, "Plan.DOCX");
    }

    #[test]
    fn files_keep_their_bytes_and_the_rest_open_in_google_drive() {
        let photo = represent(&facts("photo.jpg", "image/jpeg"), Purpose::Preview);
        assert_eq!((photo.name.as_str(), photo.mime_type.as_deref(), photo.form), ("photo.jpg", Some("image/jpeg"), Form::Own));
        for kind in ["form", "site", "map", "jam", "unknown"] {
            let form = represent(&facts("Survey", &format!("{GOOGLE}{kind}")), Purpose::Copy);
            assert_eq!((form.name.as_str(), form.form), ("Survey", Form::WebOnly(WebOnly::NoFileForm)), "{kind}");
        }
        let locked = Facts { can_download: false, ..facts("paper.pdf", "application/pdf") };
        assert_eq!(represent(&locked, Purpose::Copy).form, Form::WebOnly(WebOnly::DownloadOff));
        // Refused as a PDF, a Doc may still fit as a DOCX.
        let refused = ["application/pdf".to_string()];
        let big = Facts { too_large: &refused, ..facts("Plan", "application/vnd.google-apps.document") };
        assert_eq!(represent(&big, Purpose::Preview).form, Form::WebOnly(WebOnly::TooLargeToExport));
        assert_eq!(represent(&big, Purpose::Copy).form, Form::Export);
        assert_eq!(represent(&facts("Docs", FOLDER), Purpose::Copy).form, Form::Own);
    }

    #[test]
    fn bytes_named_without_their_extension_get_it() {
        let pdf = |name| Facts { extension: extension_of("paper.pdf"), ..facts(name, "application/pdf") };
        assert_eq!(represent(&pdf("Paper"), Purpose::Copy).name, "Paper.pdf");
        assert_eq!(represent(&pdf("Notes.PDF"), Purpose::Preview).name, "Notes.PDF", "one extension");
        assert_eq!([extension_of("archive.tar.gz"), extension_of(".bashrc"), extension_of("v1."), extension_of("a.b c")], [Some("gz"), None, None, None]);
    }

    #[test]
    fn hostile_names_become_safe_file_names() {
        assert_eq!(file_name("..", None), "Untitled");
        assert_eq!(file_name(".", Some("docx")), "Untitled.docx");
        assert_eq!(file_name("   ", None), "Untitled");
        assert_eq!(file_name("a\\b", None), "a\u{2216}b");
        assert_eq!(file_name("..\u{2215}..\u{2215}etc", None), "..\u{2215}..\u{2215}etc");
        let long = format!("{}.pdf", "é".repeat(300));
        let cut = file_name(&long, None);
        assert!(cut.len() <= MAX_NAME_BYTES && cut.ends_with(".pdf"), "{cut}");
        let exported = file_name(&"x".repeat(400), Some("pptx"));
        assert!(exported.len() <= MAX_NAME_BYTES && exported.ends_with(".pptx"));
        #[cfg(windows)]
        {
            assert_eq!(file_name("a:b?", None), "a_b_");
            assert_eq!(file_name("CON", Some("docx")), "_CON.docx");
            assert_eq!(file_name("Plan. ", None), "Plan__", "Windows refuses a name that ends in a dot or a space");
        }
    }

    #[test]
    fn a_shortened_name_never_ends_in_a_space_or_a_dot() {
        let a = "a".repeat(239);
        assert_eq!(file_name(&format!("{a} {}", "b".repeat(20)), None), a);
        assert_eq!(file_name(&format!("{a}.{}", "b".repeat(20)), None), a, "a dot too far from the end is no extension");
        assert_eq!(file_name(&format!("{} {}.pdf", "a".repeat(235), "b".repeat(20)), None), format!("{}.pdf", "a".repeat(235)));
        let converted = file_name(&format!("{} {}", "a".repeat(234), "b".repeat(20)), Some("docx"));
        assert_eq!(converted, format!("{}.docx", "a".repeat(234)));
        // Nothing but dots and spaces up to the cut.
        assert_eq!(file_name(&format!("{}{}", ". ".repeat(130), "b".repeat(20)), None), "Untitled");
    }
}
