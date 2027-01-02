//! What a file's first bytes say it is, for the bulk rename's content check.
//! The rules are the server's (`backend/internal/catalog/extract/sniff.go`),
//! so a name flagged here is flagged on a paired server too. Text is never
//! sniffed: its extension says more than its bytes.

use std::io::Read as _;
use std::path::Path;

/// How many bytes the check reads, as the server does.
pub const HEADER: usize = 4096;

/// A type the first bytes identify for certain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Type {
    pub mime: &'static str,
    /// How the type reads in a sentence, such as "a JPEG image".
    pub name: &'static str,
    /// The names this type normally ends in, preferred first.
    pub extensions: &'static [&'static str],
}

macro_rules! types {
    ($($id:ident = $mime:literal, $name:literal, [$($ext:literal),*];)*) => {
        $(const $id: Type = Type { mime: $mime, name: $name, extensions: &[$($ext),*] };)*
    };
}

types! {
    JPEG = "image/jpeg", "a JPEG image", ["jpg", "jpeg", "jpe", "jfif"];
    PNG = "image/png", "a PNG image", ["png"];
    GIF = "image/gif", "a GIF image", ["gif"];
    WEBP = "image/webp", "a WebP image", ["webp"];
    BMP = "image/bmp", "a BMP image", ["bmp"];
    TIFF = "image/tiff", "a TIFF image", ["tif", "tiff", "dng", "nef", "cr2", "arw", "pef", "srw"];
    HEIC = "image/heic", "a HEIC image", ["heic", "heif"];
    AVIF = "image/avif", "an AVIF image", ["avif"];
    PDF = "application/pdf", "a PDF", ["pdf", "ai"];
    ZIP = "application/zip", "a ZIP archive", ["zip", "docx", "xlsx", "pptx", "odt", "ods", "odp", "epub", "jar", "apk", "cbz", "pages", "numbers", "key", "kmz", "xpi", "whl", "nupkg", "3mf", "vsix", "ipa"];
    GZIP = "application/gzip", "a gzip file", ["gz", "tgz"];
    SEVEN_Z = "application/x-7z-compressed", "a 7z archive", ["7z"];
    RAR = "application/vnd.rar", "a RAR archive", ["rar", "cbr"];
    XZ = "application/x-xz", "an XZ file", ["xz", "txz"];
    ZSTD = "application/zstd", "a Zstandard file", ["zst", "tzst"];
    MP3 = "audio/mpeg", "an MP3", ["mp3"];
    FLAC = "audio/flac", "a FLAC file", ["flac"];
    OGG = "audio/ogg", "an Ogg file", ["ogg", "oga", "opus", "ogv", "spx"];
    WAV = "audio/wav", "a WAV file", ["wav", "wave"];
    AVI = "video/x-msvideo", "an AVI video", ["avi"];
    MP4 = "video/mp4", "an MP4", ["mp4", "m4v", "m4a", "m4b", "mov", "3gp", "3g2", "f4v", "mj2"];
    MOV = "video/quicktime", "a QuickTime movie", ["mov", "qt", "mp4", "m4v"];
    MKV = "video/x-matroska", "a Matroska video", ["mkv", "mka", "mk3d", "webm"];
    WEBM = "video/webm", "a WebM video", ["webm", "mkv"];
    ELF = "application/x-executable", "a Linux program", ["so", "o", "elf", "bin", "run", "appimage", "ko"];
    EXE = "application/vnd.microsoft.portable-executable", "a Windows program", ["exe", "dll", "sys", "scr", "efi", "cpl", "ocx", "mui"];
    SQLITE = "application/vnd.sqlite3", "a SQLite database", ["sqlite", "sqlite3", "db", "db3"];
    OLE = "application/x-ole-storage", "an Office 97 file", ["doc", "xls", "ppt", "msg", "msi", "vsd", "pub"];
    ICO = "image/x-icon", "an icon", ["ico", "cur"];
    PSD = "image/vnd.adobe.photoshop", "a Photoshop file", ["psd", "psb"];
}

/// The types whose extensions claim a binary type `sniff` can check. ELF and
/// icons are left out, as on the server.
const CHECKED: &[Type] = &[JPEG, PNG, GIF, WEBP, BMP, TIFF, HEIC, AVIF, PDF, ZIP, GZIP, SEVEN_Z, RAR, XZ, ZSTD, MP3, FLAC, OGG, WAV, AVI, MP4, MOV, MKV, WEBM, EXE, SQLITE, OLE, PSD];

/// The type `header` holds, or `None` when it matches nothing known for certain.
pub fn sniff(header: &[u8]) -> Option<Type> {
    let has = |offset: usize, magic: &[u8]| header.get(offset..offset + magic.len()) == Some(magic);
    let le32 = |at: usize| header.get(at..at + 4).map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
    Some(match () {
        _ if has(0, b"\xff\xd8\xff") => JPEG,
        _ if has(0, b"\x89PNG\r\n\x1a\n") => PNG,
        _ if has(0, b"GIF87a") || has(0, b"GIF89a") => GIF,
        _ if has(0, b"RIFF") && has(8, b"WEBP") => WEBP,
        _ if has(0, b"RIFF") && has(8, b"WAVE") => WAV,
        _ if has(0, b"RIFF") && has(8, b"AVI ") => AVI,
        _ if has(0, b"BM") && header.len() >= 18 && le32(14).is_some_and(|size| (12..=124).contains(&size)) => BMP,
        _ if has(0, b"II*\x00") || has(0, b"MM\x00*") => TIFF,
        _ if has(0, b"%PDF-") => PDF,
        _ if has(0, b"PK\x03\x04") || has(0, b"PK\x05\x06") => ZIP,
        _ if has(0, b"\x1f\x8b") => GZIP,
        _ if has(0, b"7z\xbc\xaf\x27\x1c") => SEVEN_Z,
        _ if has(0, b"Rar!\x1a\x07") => RAR,
        _ if has(0, b"\xfd7zXZ\x00") => XZ,
        _ if has(0, b"\x28\xb5\x2f\xfd") => ZSTD,
        _ if has(0, b"ID3") => MP3,
        _ if has(0, b"fLaC") => FLAC,
        _ if has(0, b"OggS") => OGG,
        _ if has(0, b"\x1a\x45\xdf\xa3") => match header[..header.len().min(64)].windows(4).any(|window| window == b"webm") {
            true => WEBM,
            false => MKV,
        },
        _ if has(0, b"\x7fELF") => ELF,
        _ if has(0, b"MZ") && header.len() >= 64 => EXE,
        _ if has(0, b"SQLite format 3\x00") => SQLITE,
        _ if has(0, b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") => OLE,
        _ if has(0, b"\x00\x00\x01\x00") && header.len() >= 6 && header[4] > 0 => ICO,
        _ if has(0, b"8BPS") => PSD,
        _ if has(4, b"ftyp") => return sniff_isobmff(header),
        _ if header.len() >= 2 && header[0] == 0xff && header[1] & 0xe0 == 0xe0 && header[1] & 0x06 != 0 => MP3,
        _ => return None,
    })
}

fn sniff_isobmff(header: &[u8]) -> Option<Type> {
    if header.len() < 12 {
        return None;
    }
    let size = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
    let major = &header[8..12];
    let compatible = (16..size.min(header.len()).saturating_sub(3)).step_by(4).map(|offset| &header[offset..offset + 4]);
    for brand in std::iter::once(major).chain(compatible) {
        match brand {
            b"avif" | b"avis" => return Some(AVIF),
            b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"hevx" | b"mif1" | b"msf1" if !matches!(major, b"isom" | b"mp41" | b"mp42") => return Some(HEIC),
            _ => {}
        }
    }
    Some(if major == b"qt  " { MOV } else { MP4 })
}

/// The lower-case extension of `name`, without its dot; empty when it has
/// none. As Go's `path.Ext`, so `.png` alone has one, as on the server.
pub fn extension(name: &str) -> String {
    name.rsplit_once('.').map(|(_, extension)| extension.to_lowercase()).unwrap_or_default()
}

/// Whether `extension` claims a binary type the check can test.
pub fn checked_extension(extension: &str) -> bool {
    CHECKED.iter().any(|kind| kind.extensions.contains(&extension))
}

/// Whether a file named `name` holding contents of the type with these usual
/// `extensions` is misnamed: its extension claims another type the check
/// knows. Unknown extensions and text never count.
pub fn mismatched(name: &str, extensions: &[impl AsRef<str>]) -> bool {
    let ext = extension(name);
    !ext.is_empty() && !extensions.iter().any(|known| known.as_ref() == ext) && checked_extension(&ext)
}

/// What a file's contents are, from its first bytes; `None` when they say
/// nothing certain or the file cannot be read. Blocks on the disk.
pub fn sniff_file(path: &Path) -> Option<Type> {
    let mut header = Vec::with_capacity(HEADER);
    std::fs::File::open(path).ok()?.take(HEADER as u64).read_to_end(&mut header).ok()?;
    sniff(&header)
}

/// The short word the rename preview shows for a misnamed file: "Is a JPEG".
pub fn problem(name: &str) -> String {
    format!("Is {}", name.strip_suffix(" image").unwrap_or(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magic_bytes_name_their_type() {
        assert_eq!(sniff(b"\xff\xd8\xff\xe0rest").map(|kind| kind.mime), Some("image/jpeg"));
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n....").map(|kind| kind.name), Some("a PNG image"));
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 ").map(|kind| kind.mime), Some("image/webp"));
        assert_eq!(sniff(b"%PDF-1.7").map(|kind| kind.mime), Some("application/pdf"));
        assert_eq!(sniff(b"\x1a\x45\xdf\xa3....webm").map(|kind| kind.mime), Some("video/webm"));
        assert_eq!(sniff(b"\x1a\x45\xdf\xa3....matroska").map(|kind| kind.mime), Some("video/x-matroska"));
        assert_eq!(sniff(b"plain text, nothing binary"), None);
        assert_eq!(sniff(b""), None);
    }

    #[test]
    fn iso_media_tells_photos_from_movies() {
        let boxed = |major: &[u8; 4], compatible: &[&[u8; 4]]| {
            let size = 16 + 4 * compatible.len();
            let mut header = (size as u32).to_be_bytes().to_vec();
            header.extend_from_slice(b"ftyp");
            header.extend_from_slice(major);
            header.extend_from_slice(&[0, 0, 0, 0]);
            compatible.iter().for_each(|brand| header.extend_from_slice(*brand));
            header
        };
        assert_eq!(sniff(&boxed(b"heic", &[b"mif1"])).map(|kind| kind.mime), Some("image/heic"));
        assert_eq!(sniff(&boxed(b"avif", &[])).map(|kind| kind.mime), Some("image/avif"));
        assert_eq!(sniff(&boxed(b"isom", &[b"mif1", b"mp41"])).map(|kind| kind.mime), Some("video/mp4"), "an MP4 that lists mif1 stays a video");
        assert_eq!(sniff(&boxed(b"qt  ", &[])).map(|kind| kind.mime), Some("video/quicktime"));
    }

    #[test]
    fn only_a_known_other_extension_is_a_mismatch() {
        let jpeg = sniff(b"\xff\xd8\xff\xe0").unwrap();
        assert!(mismatched("IMG_2044.png", jpeg.extensions));
        assert!(mismatched("IMG_2044.PNG", jpeg.extensions), "case is ignored");
        assert!(!mismatched("IMG_2044.jpeg", jpeg.extensions));
        assert!(!mismatched("IMG_2044.backup", jpeg.extensions), "an unknown extension never mismatches");
        assert!(!mismatched("IMG_2044", jpeg.extensions));
        assert!(mismatched(".png", jpeg.extensions), "as the server reads extensions");
        let zip = sniff(b"PK\x03\x04").unwrap();
        assert!(!mismatched("report.docx", zip.extensions), "Office files are ZIP archives");
        assert!(mismatched("report.pdf", zip.extensions));
    }

    #[test]
    fn the_problem_word_is_short() {
        assert_eq!(problem("a JPEG image"), "Is a JPEG");
        assert_eq!(problem("a PDF"), "Is a PDF");
        assert_eq!(problem("a ZIP archive"), "Is a ZIP archive");
    }
}
