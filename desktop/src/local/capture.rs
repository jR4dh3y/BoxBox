//! When a photo or video was taken, read from its header without decoding
//! it: EXIF in JPEG, PNG, WebP, TIFF and camera raw, HEIC and AVIF items,
//! and an MP4 or QuickTime movie's creation time. The rules follow the
//! server's (`backend/internal/catalog/extract/exif.go`, `media.go`), so a
//! date this computer gives a rename matches what a server's gallery shows.
//! Call it off the UI thread: it reads the file.

use std::fs::File;
use std::path::Path;

use chrono::NaiveDateTime;

use super::sniff;

/// The most of a file read while looking for its tags.
const SCAN: u64 = 4 << 20;

/// Reads at an offset; a short read is the end of the file.
trait At {
    fn at(&self, offset: u64, buffer: &mut [u8]) -> bool;
    fn bytes(&self, offset: u64, length: u64) -> Option<Vec<u8>> {
        let mut buffer = vec![0; usize::try_from(length).ok()?];
        self.at(offset, &mut buffer).then_some(buffer)
    }
}

impl At for File {
    fn at(&self, offset: u64, buffer: &mut [u8]) -> bool {
        #[cfg(unix)]
        use std::os::unix::fs::FileExt as _;
        #[cfg(unix)]
        return self.read_exact_at(buffer, offset).is_ok();
        #[cfg(windows)]
        {
            use std::os::windows::fs::FileExt as _;
            let mut done = 0;
            while done < buffer.len() {
                match self.seek_read(&mut buffer[done..], offset + done as u64) {
                    Ok(0) | Err(_) => return false,
                    Ok(read) => done += read,
                }
            }
            true
        }
    }
}

impl At for [u8] {
    fn at(&self, offset: u64, buffer: &mut [u8]) -> bool {
        let Ok(start) = usize::try_from(offset) else { return false };
        match self.get(start..start + buffer.len()) {
            Some(bytes) => {
                buffer.copy_from_slice(bytes);
                true
            }
            None => false,
        }
    }
}

/// The capture time `path` records, as a wall clock without a zone, as
/// cameras write it; `None` when it records none or cannot be read.
pub fn taken(path: &Path) -> Option<NaiveDateTime> {
    let file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let header = file.bytes(0, size.min(sniff::HEADER as u64))?;
    taken_in(&file, size, &header)
}

fn taken_in(file: &(impl At + ?Sized), size: u64, header: &[u8]) -> Option<NaiveDateTime> {
    match sniff::sniff(header)?.mime {
        "image/jpeg" => jpeg(file, size),
        "image/png" => png(file, size),
        "image/webp" => webp(file, size),
        "image/tiff" => tiff(&file.bytes(0, size.min(SCAN))?),
        "image/heic" | "image/avif" => heif(file, size),
        "video/mp4" | "video/quicktime" => movie(file, size),
        _ => None,
    }
}

fn be16(bytes: &[u8]) -> u16 {
    u16::from_be_bytes([bytes[0], bytes[1]])
}

fn be32(bytes: &[u8]) -> u32 {
    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn le32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn jpeg(file: &(impl At + ?Sized), size: u64) -> Option<NaiveDateTime> {
    let mut offset = 2u64;
    let mut segment = [0u8; 4];
    while offset + 4 <= size && offset < SCAN {
        if !file.at(offset, &mut segment) || segment[0] != 0xff {
            return None;
        }
        let marker = segment[1];
        if marker == 0xff {
            offset += 1;
            continue;
        }
        let length = u64::from(be16(&segment[2..]));
        if length < 2 {
            return None;
        }
        let body = offset + 4;
        match marker {
            0xe1 => {
                if let Some(data) = file.bytes(body, length - 2).filter(|data| data.starts_with(b"Exif\0\0")) {
                    if let Some(taken) = tiff(&data[6..]) {
                        return Some(taken);
                    }
                }
            }
            // The picture starts; tags come before it.
            0xc0..=0xcf | 0xda if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => return None,
            _ => {}
        }
        offset = body + length - 2;
    }
    None
}

fn png(file: &(impl At + ?Sized), size: u64) -> Option<NaiveDateTime> {
    let mut offset = 8u64;
    let mut head = [0u8; 8];
    while offset + 8 <= size && offset < SCAN {
        if !file.at(offset, &mut head) {
            return None;
        }
        let length = u64::from(be32(&head));
        match &head[4..] {
            b"eXIf" if length < 1 << 20 => return tiff(&file.bytes(offset + 8, length)?),
            b"IDAT" | b"IEND" => return None,
            _ => {}
        }
        offset += 12 + length;
    }
    None
}

fn webp(file: &(impl At + ?Sized), size: u64) -> Option<NaiveDateTime> {
    let mut offset = 12u64;
    let mut head = [0u8; 8];
    while offset + 8 <= size && offset < SCAN {
        if !file.at(offset, &mut head) {
            return None;
        }
        let length = u64::from(le32(&head[4..]));
        let body = offset + 8;
        if &head[..4] == b"EXIF" && length < 1 << 20 {
            let data = file.bytes(body, length)?;
            return tiff(data.strip_prefix(b"Exif\0\0").unwrap_or(&data));
        }
        offset = body + length + length % 2;
    }
    None
}

/// The capture time in a TIFF structure: an EXIF block, a TIFF image or a
/// camera raw file built on TIFF. DateTimeOriginal, then DateTimeDigitized,
/// then the file's own DateTime.
fn tiff(data: &[u8]) -> Option<NaiveDateTime> {
    if data.len() < 8 {
        return None;
    }
    let little = match &data[..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let reader = Tiff { data, little };
    let first = reader.dir(reader.u32(4)? as usize);
    let mut taken = reader.text(&first, 0x0132);
    if let Some(exif) = reader.number(&first, 0x8769) {
        let exif = reader.dir(exif);
        taken = reader.text(&exif, 0x9003).or_else(|| reader.text(&exif, 0x9004)).or(taken);
    }
    exif_time(&taken?)
}

/// "2006:01:02 15:04:05" as a wall clock; years before 1900 mean no clock.
fn exif_time(text: &str) -> Option<NaiveDateTime> {
    let text = text.trim().trim_end_matches('\0');
    let time = NaiveDateTime::parse_from_str(text.get(..19)?, "%Y:%m:%d %H:%M:%S").ok()?;
    (chrono::Datelike::year(&time) >= 1900).then_some(time)
}

struct Tiff<'a> {
    data: &'a [u8],
    little: bool,
}

/// An entry's type and count, and the bytes it holds.
struct Entry<'a> {
    kind: u16,
    count: u32,
    value: &'a [u8],
}

impl<'a> Tiff<'a> {
    fn u16(&self, at: usize) -> Option<u16> {
        let bytes: [u8; 2] = self.data.get(at..at + 2)?.try_into().ok()?;
        Some(if self.little { u16::from_le_bytes(bytes) } else { u16::from_be_bytes(bytes) })
    }

    fn u32(&self, at: usize) -> Option<u32> {
        let bytes: [u8; 4] = self.data.get(at..at + 4)?.try_into().ok()?;
        Some(if self.little { u32::from_le_bytes(bytes) } else { u32::from_be_bytes(bytes) })
    }

    fn dir(&self, offset: usize) -> Vec<(u16, Entry<'a>)> {
        let mut entries = Vec::new();
        let Some(count) = self.u16(offset).filter(|_| offset > 0) else { return entries };
        for index in 0..usize::from(count).min(512) {
            let at = offset + 2 + index * 12;
            let (Some(tag), Some(kind), Some(count)) = (self.u16(at), self.u16(at + 2), self.u32(at + 4)) else { break };
            let unit = match kind {
                1 | 2 | 7 => 1,
                3 => 2,
                4 | 9 => 4,
                5 | 10 => 8,
                _ => continue,
            };
            if count > 1 << 16 {
                continue;
            }
            let size = unit * count as usize;
            let value = match size {
                0..=4 => self.data.get(at + 8..at + 12),
                _ => self.u32(at + 8).and_then(|start| self.data.get(start as usize..start as usize + size)),
            };
            if let Some(value) = value {
                entries.push((tag, Entry { kind, count, value }));
            }
        }
        entries
    }

    fn entry<'b>(entries: &'b [(u16, Entry<'a>)], tag: u16) -> Option<&'b Entry<'a>> {
        entries.iter().find(|(found, _)| *found == tag).map(|(_, entry)| entry)
    }

    fn text(&self, entries: &[(u16, Entry<'a>)], tag: u16) -> Option<String> {
        let entry = Self::entry(entries, tag).filter(|entry| entry.kind == 2)?;
        let bytes = &entry.value[..(entry.count as usize).min(entry.value.len())];
        let text = String::from_utf8_lossy(bytes).trim_end_matches(['\0', ' ']).to_string();
        (!text.is_empty()).then_some(text)
    }

    fn number(&self, entries: &[(u16, Entry<'a>)], tag: u16) -> Option<usize> {
        let entry = Self::entry(entries, tag)?;
        let value = Tiff { data: entry.value, little: self.little };
        match entry.kind {
            3 => value.u16(0).map(usize::from),
            4 | 9 => value.u32(0).map(|number| number as usize),
            _ => None,
        }
    }
}

/// An ISO media box: its type and the bytes after its header.
struct Box {
    kind: [u8; 4],
    start: u64,
    end: u64,
}

fn boxes(file: &(impl At + ?Sized), start: u64, end: u64) -> Vec<Box> {
    let mut list = Vec::new();
    let mut head = [0u8; 16];
    let mut offset = start;
    while offset + 8 <= end && list.len() < 4096 {
        if !file.at(offset, &mut head[..8]) {
            break;
        }
        let (mut size, mut header) = (u64::from(be32(&head)), 8u64);
        if size == 1 {
            if !file.at(offset + 8, &mut head[8..16]) {
                break;
            }
            size = u64::from_be_bytes(head[8..16].try_into().unwrap_or_default());
            header = 16;
        } else if size == 0 {
            size = end - offset;
        }
        if size < header || offset + size > end {
            break;
        }
        list.push(Box { kind: head[4..8].try_into().unwrap_or_default(), start: offset + header, end: offset + size });
        offset += size;
    }
    list
}

fn child(file: &(impl At + ?Sized), start: u64, end: u64, kind: &[u8; 4]) -> Option<Box> {
    boxes(file, start, end).into_iter().find(|found| &found.kind == kind)
}

fn contents(file: &(impl At + ?Sized), found: &Box, limit: u64) -> Vec<u8> {
    let length = (found.end - found.start).min(limit);
    file.bytes(found.start, length).unwrap_or_default()
}

fn heif(file: &(impl At + ?Sized), size: u64) -> Option<NaiveDateTime> {
    let meta = child(file, 0, size, b"meta")?;
    // A full box: version and flags first.
    let (start, end) = (meta.start + 4, meta.end);
    let item = heif_exif_item(file, start, end)?;
    let (offset, length) = heif_location(file, start, end, item)?;
    if !(8..=1 << 20).contains(&length) {
        return None;
    }
    let data = file.bytes(offset, length)?;
    let skip = be32(&data) as usize;
    let tiff_data = data.get(4 + skip..)?;
    tiff(tiff_data.strip_prefix(b"Exif\0\0").unwrap_or(tiff_data))
}

fn heif_exif_item(file: &(impl At + ?Sized), start: u64, end: u64) -> Option<u32> {
    let iinf = child(file, start, end, b"iinf")?;
    let head = contents(file, &iinf, 6);
    let skip = if head.first() == Some(&0) { 6 } else { 8 };
    boxes(file, iinf.start + skip, iinf.end).into_iter().filter(|found| &found.kind == b"infe").find_map(|infe| {
        let data = contents(file, &infe, 16);
        let (id, kind) = match data.first()? {
            2 if data.len() >= 12 => (u32::from(be16(&data[4..])), &data[8..12]),
            3.. if data.len() >= 14 => (be32(&data[4..]), &data[10..14]),
            _ => return None,
        };
        (kind == b"Exif").then_some(id)
    })
}

fn heif_location(file: &(impl At + ?Sized), start: u64, end: u64, item: u32) -> Option<(u64, u64)> {
    let iloc = child(file, start, end, b"iloc")?;
    let data = contents(file, &iloc, 1 << 16);
    let version = *data.first()?;
    let (offset_size, length_size, base_size) = (usize::from(data.get(4)? >> 4), usize::from(data.get(4)? & 15), usize::from(data.get(5)? >> 4));
    let index_size = if matches!(version, 1 | 2) { usize::from(data[5] & 15) } else { 0 };
    let mut at = 6;
    let mut read = |width: usize| -> Option<u64> {
        let bytes = data.get(at..at + width)?;
        at += width;
        Some(bytes.iter().fold(0u64, |value, byte| value << 8 | u64::from(*byte)))
    };
    let wide = if version == 2 { 4 } else { 2 };
    let count = read(wide)?;
    for _ in 0..count.min(4096) {
        let id = read(wide)?;
        if matches!(version, 1 | 2) {
            read(2)?;
        }
        read(2)?;
        let base = read(base_size)?;
        let extents = read(2)?;
        let mut first = None;
        for extent in 0..extents {
            read(index_size)?;
            let (offset, length) = (read(offset_size)?, read(length_size)?);
            if extent == 0 {
                first = Some((offset, length));
            }
        }
        if id == u64::from(item) {
            let (offset, length) = first?;
            return Some((base + offset, length));
        }
    }
    None
}

/// An MP4 or QuickTime movie's creation time, in UTC as the format keeps it,
/// shown on this computer's clock.
fn movie(file: &(impl At + ?Sized), size: u64) -> Option<NaiveDateTime> {
    let moov = child(file, 0, size, b"moov")?;
    let mvhd = child(file, moov.start, moov.end, b"mvhd")?;
    let data = contents(file, &mvhd, 40);
    let created = match data.first()? {
        1 if data.len() >= 32 => u64::from_be_bytes(data[4..12].try_into().ok()?),
        _ if data.len() >= 20 => u64::from(be32(&data[4..])),
        _ => return None,
    };
    // Seconds from 1904; cameras without a clock write zero, and some 1970.
    const MAC_TO_UNIX: u64 = 2_082_844_800;
    if created <= MAC_TO_UNIX + 86_400 * 365 || created >= 1 << 40 {
        return None;
    }
    let utc = chrono::DateTime::from_timestamp(i64::try_from(created - MAC_TO_UNIX).ok()?, 0)?;
    Some(utc.with_timezone(&chrono::Local).naive_local())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A little-endian TIFF block with DateTime in IFD0 and, when given,
    /// DateTimeOriginal in an EXIF IFD.
    fn exif_block(file_time: &str, original: Option<&str>) -> Vec<u8> {
        let mut data = b"II*\0\x08\0\0\0".to_vec();
        let entries: u16 = if original.is_some() { 2 } else { 1 };
        let ifd0_end = 8 + 2 + 12 * usize::from(entries) + 4;
        let exif_ifd = ifd0_end + 20;
        let exif_end = exif_ifd + 2 + 12 + 4;
        data.extend_from_slice(&entries.to_le_bytes());
        // DateTime, ASCII, 20 bytes at ifd0_end.
        data.extend_from_slice(&0x0132u16.to_le_bytes());
        data.extend_from_slice(&2u16.to_le_bytes());
        data.extend_from_slice(&20u32.to_le_bytes());
        data.extend_from_slice(&(ifd0_end as u32).to_le_bytes());
        if original.is_some() {
            data.extend_from_slice(&0x8769u16.to_le_bytes());
            data.extend_from_slice(&4u16.to_le_bytes());
            data.extend_from_slice(&1u32.to_le_bytes());
            data.extend_from_slice(&(exif_ifd as u32).to_le_bytes());
        }
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(format!("{file_time}\0").as_bytes());
        if let Some(original) = original {
            data.extend_from_slice(&1u16.to_le_bytes());
            data.extend_from_slice(&0x9003u16.to_le_bytes());
            data.extend_from_slice(&2u16.to_le_bytes());
            data.extend_from_slice(&20u32.to_le_bytes());
            data.extend_from_slice(&(exif_end as u32).to_le_bytes());
            data.extend_from_slice(&0u32.to_le_bytes());
            data.extend_from_slice(format!("{original}\0").as_bytes());
        }
        data
    }

    fn jpeg_with(exif: &[u8]) -> Vec<u8> {
        let mut file = b"\xff\xd8".to_vec();
        file.extend_from_slice(b"\xff\xe0\x00\x10JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
        let segment = [b"Exif\0\0".as_slice(), exif].concat();
        file.extend_from_slice(b"\xff\xe1");
        file.extend_from_slice(&((segment.len() + 2) as u16).to_be_bytes());
        file.extend_from_slice(&segment);
        file.extend_from_slice(b"\xff\xda\x00\x02");
        file
    }

    fn read(bytes: &[u8]) -> Option<String> {
        let header = &bytes[..bytes.len().min(sniff::HEADER)];
        taken_in(bytes, bytes.len() as u64, header).map(|time| time.format("%Y-%m-%d %H:%M:%S").to_string())
    }

    #[test]
    fn a_photo_says_when_it_was_taken() {
        let original = jpeg_with(&exif_block("2027:01:02 10:00:00", Some("2026:12:26 14:03:11")));
        assert_eq!(read(&original).as_deref(), Some("2026-12-26 14:03:11"), "DateTimeOriginal wins");
        let edited_only = jpeg_with(&exif_block("2027:01:02 10:00:00", None));
        assert_eq!(read(&edited_only).as_deref(), Some("2027-01-02 10:00:00"));
        let no_clock = jpeg_with(&exif_block("0000:00:00 00:00:00", None));
        assert_eq!(read(&no_clock), None);
        assert_eq!(read(b"\xff\xd8\xff\xda\x00\x02"), None, "no tags before the picture");
    }

    #[test]
    fn png_and_tiff_carry_exif_too() {
        let exif = exif_block("2025:05:06 07:08:09", None);
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&(exif.len() as u32).to_be_bytes());
        png.extend_from_slice(b"eXIf");
        png.extend_from_slice(&exif);
        png.extend_from_slice(&[0; 4]);
        assert_eq!(read(&png).as_deref(), Some("2025-05-06 07:08:09"));
        assert_eq!(read(&exif).as_deref(), Some("2025-05-06 07:08:09"), "a TIFF is its own EXIF block");
    }

    #[test]
    fn a_movie_says_when_it_was_recorded() {
        let created: u32 = (2_082_844_800u64 + 1_767_225_600) as u32; // 2026-01-01T00:00:00Z
        let mut mvhd = vec![0u8; 4];
        mvhd.extend_from_slice(&created.to_be_bytes());
        mvhd.extend_from_slice(&created.to_be_bytes());
        mvhd.extend_from_slice(&1000u32.to_be_bytes());
        mvhd.extend_from_slice(&5000u32.to_be_bytes());
        let boxed = |kind: &[u8], body: &[u8]| [((body.len() + 8) as u32).to_be_bytes().as_slice(), kind, body].concat();
        let file = [boxed(b"ftyp", b"isom\0\0\0\0isom"), boxed(b"moov", &boxed(b"mvhd", &mvhd))].concat();
        let expected = chrono::DateTime::from_timestamp(1_767_225_600, 0).unwrap().with_timezone(&chrono::Local).naive_local();
        assert_eq!(read(&file), Some(expected.format("%Y-%m-%d %H:%M:%S").to_string()));
    }
}
