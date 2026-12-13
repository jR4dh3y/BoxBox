//! The system font list from fontconfig's cache instead of parsing every font file.
//!
//! GPUI builds its font database on the UI thread before the first window. Upstream
//! fontdb opens and parses each installed font (about 1,250 faces here): 26 ms with
//! the files in the page cache and 80 ms without, every launch. fontconfig already
//! keeps those facts in its on-disk cache, which lists them in about 9 ms. Files are
//! mapped only once text uses them.
//!
//! Variable and oblique fonts are still parsed: fontconfig gives a variable font's
//! weight as a range, and cannot say whether an oblique face sets the italic bit.
//! When libfontconfig cannot be loaded, `load` returns false and the caller falls
//! back to upstream's file scan.

use std::collections::{HashMap, HashSet};
use std::convert::TryInto;
use std::ffi::CStr;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::UNIX_EPOCH;

use fontconfig_sys::constants::*;
use fontconfig_sys::statics::LIB_RESULT;
use fontconfig_sys::{Fc, FcPattern, FcResultMatch, FcSetSystem};

use crate::{Database, FaceInfo, Language, Source, Stretch, Style, Weight, ID};

/// Adds every face fontconfig lists. False when fontconfig is unavailable.
pub(crate) fn load(db: &mut Database) -> bool {
    let Ok(fc) = LIB_RESULT.as_ref() else { return false };
    // SAFETY: the font set belongs to the current config, which outlives this call;
    // patterns are only read, and each string is copied before the next call.
    let patterns = unsafe {
        let config = (fc.FcConfigGetCurrent)();
        if config.is_null() {
            return false;
        }
        let set = (fc.FcConfigGetFonts)(config, FcSetSystem);
        if set.is_null() || (*set).fonts.is_null() {
            return false;
        }
        std::slice::from_raw_parts((*set).fonts, (*set).nfont.max(0) as usize)
    };
    let mut files: HashMap<PathBuf, Arc<dyn AsRef<[u8]> + Send + Sync>> = HashMap::with_capacity(patterns.len());
    let mut parse: HashSet<PathBuf> = HashSet::new();
    for &pattern in patterns {
        let Some(face) = (unsafe { Pattern { fc, pattern }.face() }) else { continue };
        match face {
            Face::Parse(path) => {
                parse.insert(path);
            }
            Face::Static { path, info } => {
                let data = files.entry(path.clone()).or_insert_with(|| Arc::new(LazyMap::new(path.clone()))).clone();
                db.push_face_info(FaceInfo { source: Source::SharedFile(path, data), ..info });
            }
        }
    }
    if !parse.is_empty() {
        load_parsed_cached(db, parse, &mut files);
    }
    true
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    size: u64,
    mtime_secs: i64,
    mtime_nanos: u32,
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    let (secs, nanos) = match modified.duration_since(UNIX_EPOCH) {
        Ok(dur) => (dur.as_secs() as i64, dur.subsec_nanos()),
        Err(err) => {
            let dur = err.duration();
            (-(dur.as_secs() as i64), dur.subsec_nanos())
        }
    };
    Some(FileStamp { size: meta.len(), mtime_secs: secs, mtime_nanos: nanos })
}

struct CachedFace {
    index: u32,
    families: Vec<(String, u16)>,
    post_script_name: String,
    style: u8,
    weight: u16,
    stretch: u8,
    monospaced: bool,
}

const PARSED_CACHE_MAGIC: &[u8; 8] = b"BBFD0001";

fn parsed_cache_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".cache")))?;
    let dir = base.join("boxbox-gpui");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join("fontdb-parsed-v1.bin"))
}

fn encode_style(style: Style) -> u8 {
    match style {
        Style::Normal => 0,
        Style::Italic => 1,
        Style::Oblique => 2,
    }
}

fn decode_style(value: u8) -> Option<Style> {
    match value {
        0 => Some(Style::Normal),
        1 => Some(Style::Italic),
        2 => Some(Style::Oblique),
        _ => None,
    }
}

fn encode_stretch(stretch: Stretch) -> u8 {
    match stretch {
        Stretch::UltraCondensed => 0,
        Stretch::ExtraCondensed => 1,
        Stretch::Condensed => 2,
        Stretch::SemiCondensed => 3,
        Stretch::Normal => 4,
        Stretch::SemiExpanded => 5,
        Stretch::Expanded => 6,
        Stretch::ExtraExpanded => 7,
        Stretch::UltraExpanded => 8,
    }
}

fn decode_stretch(value: u8) -> Option<Stretch> {
    match value {
        0 => Some(Stretch::UltraCondensed),
        1 => Some(Stretch::ExtraCondensed),
        2 => Some(Stretch::Condensed),
        3 => Some(Stretch::SemiCondensed),
        4 => Some(Stretch::Normal),
        5 => Some(Stretch::SemiExpanded),
        6 => Some(Stretch::Expanded),
        7 => Some(Stretch::ExtraExpanded),
        8 => Some(Stretch::UltraExpanded),
        _ => None,
    }
}

fn language_to_u16(lang: Language) -> u16 {
    if lang == Language::English_UnitedStates { 1 } else { 0 }
}

fn u16_to_language(code: u16) -> Language {
    if code == 1 { Language::English_UnitedStates } else { Language::Unknown }
}

fn take<'a>(c: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    if c.len() < n {
        return None;
    }
    let (h, t) = c.split_at(n);
    *c = t;
    Some(h)
}

fn read_parsed_cache(path: &Path) -> HashMap<PathBuf, (FileStamp, Vec<CachedFace>)> {
    let Ok(bytes) = std::fs::read(path) else { return HashMap::new() };
    let mut cur = bytes.as_slice();
    let Some(magic) = take(&mut cur, 8) else { return HashMap::new() };
    if magic != PARSED_CACHE_MAGIC {
        return HashMap::new();
    }
    let read_u32 = |c: &mut &[u8]| Some(u32::from_le_bytes(take(c, 4)?.try_into().ok()?));
    let read_u16 = |c: &mut &[u8]| Some(u16::from_le_bytes(take(c, 2)?.try_into().ok()?));
    let read_u64 = |c: &mut &[u8]| Some(u64::from_le_bytes(take(c, 8)?.try_into().ok()?));
    let read_i64 = |c: &mut &[u8]| Some(i64::from_le_bytes(take(c, 8)?.try_into().ok()?));
    let read_str = |c: &mut &[u8]| {
        let len = read_u32(c)? as usize;
        std::str::from_utf8(take(c, len)?).ok().map(str::to_owned)
    };
    let Some(count) = read_u32(&mut cur) else { return HashMap::new() };
    let mut map = HashMap::with_capacity((count as usize).min(1024));
    for _ in 0..count {
        let Some(path_str) = read_str(&mut cur) else { return HashMap::new() };
        let (Some(size), Some(mtime_secs), Some(mtime_nanos)) = (read_u64(&mut cur), read_i64(&mut cur), read_u32(&mut cur)) else {
            return HashMap::new();
        };
        let Some(face_count) = read_u32(&mut cur) else { return HashMap::new() };
        let mut faces = Vec::with_capacity((face_count as usize).min(64));
        for _ in 0..face_count {
            let Some(index) = read_u32(&mut cur) else { return HashMap::new() };
            let Some(fam_count) = read_u32(&mut cur) else { return HashMap::new() };
            let mut families = Vec::with_capacity((fam_count as usize).min(16));
            for _ in 0..fam_count {
                let (Some(fam), Some(lang)) = (read_str(&mut cur), read_u16(&mut cur)) else {
                    return HashMap::new();
                };
                families.push((fam, lang));
            }
            let Some(post_script_name) = read_str(&mut cur) else { return HashMap::new() };
            let Some(tail) = take(&mut cur, 5) else { return HashMap::new() };
            let style = tail[0];
            let weight = u16::from_le_bytes([tail[1], tail[2]]);
            let stretch = tail[3];
            let monospaced = tail[4] != 0;
            faces.push(CachedFace { index, families, post_script_name, style, weight, stretch, monospaced });
        }
        map.insert(PathBuf::from(path_str), (FileStamp { size, mtime_secs, mtime_nanos }, faces));
    }
    map
}

fn write_parsed_cache(path: &Path, map: &HashMap<PathBuf, (FileStamp, Vec<CachedFace>)>) {
    let mut out = Vec::with_capacity(16 * 1024);
    out.extend_from_slice(PARSED_CACHE_MAGIC);
    out.extend_from_slice(&(map.len() as u32).to_le_bytes());
    let write_str = |buf: &mut Vec<u8>, s: &str| {
        buf.extend_from_slice(&(s.len() as u32).to_le_bytes());
        buf.extend_from_slice(s.as_bytes());
    };
    for (file_path, (stamp, faces)) in map {
        let Some(path_str) = file_path.to_str() else { continue };
        write_str(&mut out, path_str);
        out.extend_from_slice(&stamp.size.to_le_bytes());
        out.extend_from_slice(&stamp.mtime_secs.to_le_bytes());
        out.extend_from_slice(&stamp.mtime_nanos.to_le_bytes());
        out.extend_from_slice(&(faces.len() as u32).to_le_bytes());
        for face in faces {
            out.extend_from_slice(&face.index.to_le_bytes());
            out.extend_from_slice(&(face.families.len() as u32).to_le_bytes());
            for (fam, lang) in &face.families {
                write_str(&mut out, fam);
                out.extend_from_slice(&lang.to_le_bytes());
            }
            write_str(&mut out, &face.post_script_name);
            out.push(face.style);
            out.extend_from_slice(&face.weight.to_le_bytes());
            out.push(face.stretch);
            out.push(u8::from(face.monospaced));
        }
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    if std::fs::File::create(&tmp).and_then(|mut f| f.write_all(&out)).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
}

fn load_parsed_cached(
    db: &mut Database,
    parse: HashSet<PathBuf>,
    files: &mut HashMap<PathBuf, Arc<dyn AsRef<[u8]> + Send + Sync>>,
) {
    let cache_file = parsed_cache_path();
    let mut cached = cache_file.as_deref().map(read_parsed_cache).unwrap_or_default();
    let mut to_parse = Vec::new();
    let mut dirty = false;

    for path in parse {
        let Some(stamp) = file_stamp(&path) else { continue };
        if let Some((cached_stamp, faces)) = cached.get(&path) {
            if *cached_stamp == stamp {
                let data = files.entry(path.clone()).or_insert_with(|| Arc::new(LazyMap::new(path.clone()))).clone();
                let mut ok = true;
                for face in faces {
                    let (Some(style), Some(stretch)) = (decode_style(face.style), decode_stretch(face.stretch)) else {
                        ok = false;
                        break;
                    };
                    db.push_face_info(FaceInfo {
                        id: ID::dummy(),
                        source: Source::SharedFile(path.clone(), data.clone()),
                        index: face.index,
                        families: face.families.iter().map(|(f, l)| (f.clone(), u16_to_language(*l))).collect(),
                        post_script_name: face.post_script_name.clone(),
                        style,
                        weight: Weight(face.weight),
                        stretch,
                        monospaced: face.monospaced,
                    });
                }
                if ok {
                    continue;
                }
            }
        }
        to_parse.push((path, stamp));
    }

    if to_parse.is_empty() {
        return;
    }

    let threads = std::thread::available_parallelism().map_or(1, |count| count.get().min(4));
    let parsed_groups: Vec<(PathBuf, FileStamp, Vec<FaceInfo>)> = if to_parse.len() >= 8 && threads >= 2 {
        let chunk = to_parse.len().div_ceil(threads);
        std::thread::scope(|scope| {
            let workers: Vec<_> = to_parse
                .chunks(chunk)
                .map(|part| {
                    scope.spawn(move || {
                        let mut results = Vec::with_capacity(part.len());
                        for (path, stamp) in part {
                            let mut sub = Database::new();
                            if let Err(error) = sub.load_font_file(path) {
                                log::warn!("Failed to load '{}' cause {}.", path.display(), error);
                                continue;
                            }
                            results.push((path.clone(), *stamp, sub.faces().cloned().collect()));
                        }
                        results
                    })
                })
                .collect();
            workers.into_iter().filter_map(|w| w.join().ok()).flatten().collect()
        })
    } else {
        let mut results = Vec::with_capacity(to_parse.len());
        for (path, stamp) in to_parse {
            let mut sub = Database::new();
            if let Err(error) = sub.load_font_file(&path) {
                log::warn!("Failed to load '{}' cause {}.", path.display(), error);
                continue;
            }
            results.push((path, stamp, sub.faces().cloned().collect()));
        }
        results
    };

    for (path, stamp, faces) in parsed_groups {
        let cached_faces: Vec<CachedFace> = faces
            .iter()
            .map(|face| CachedFace {
                index: face.index,
                families: face.families.iter().map(|(f, l)| (f.clone(), language_to_u16(*l))).collect(),
                post_script_name: face.post_script_name.clone(),
                style: encode_style(face.style),
                weight: face.weight.0,
                stretch: encode_stretch(face.stretch),
                monospaced: face.monospaced,
            })
            .collect();
        cached.insert(path, (stamp, cached_faces));
        dirty = true;
        for face in faces {
            db.push_face_info(face);
        }
    }

    if dirty {
        if let Some(ref file) = cache_file {
            write_parsed_cache(file, &cached);
        }
    }
}

enum Face {
    Static { path: PathBuf, info: FaceInfo },
    /// fontconfig does not hold everything upstream reads from this file.
    Parse(PathBuf),
}

struct Pattern<'a> {
    fc: &'a Fc,
    pattern: *mut FcPattern,
}

impl Pattern<'_> {
    /// SAFETY: `pattern` must be a live fontconfig pattern.
    unsafe fn face(&self) -> Option<Face> {
        let path = PathBuf::from(self.string(FC_FILE, 0)?);
        // The same file types upstream's directory scan reads.
        let extension = path.extension()?.to_str()?;
        if !(extension.eq_ignore_ascii_case("ttf")
            || extension.eq_ignore_ascii_case("ttc")
            || extension.eq_ignore_ascii_case("otf")
            || extension.eq_ignore_ascii_case("otc"))
        {
            return None;
        }
        let index = self.integer(FC_INDEX).unwrap_or(0);
        // A named instance of a variable font; upstream lists only the default.
        if index >> 16 != 0 {
            return None;
        }
        let (Some(weight), Some(width), Some(post_script_name)) =
            (self.number(FC_WEIGHT), self.number(FC_WIDTH), self.string(FC_POSTSCRIPT_NAME, 0))
        else {
            return Some(Face::Parse(path));
        };
        let style = match self.integer(FC_SLANT) {
            Some(FC_SLANT_ITALIC) => Style::Italic,
            Some(FC_SLANT_OBLIQUE) => return Some(Face::Parse(path)),
            _ => Style::Normal,
        };
        let mut families = Vec::new();
        while let Some(family) = self.string(FC_FAMILY, families.len() as i32) {
            let language = match self.string(FC_FAMILYLANG, families.len() as i32).as_deref() {
                Some("en") => Language::English_UnitedStates,
                _ => Language::Unknown,
            };
            families.push((family, language));
        }
        if families.is_empty() {
            return None;
        }
        let info = FaceInfo {
            id: ID::dummy(),
            source: Source::File(path.clone()),
            index: index as u32,
            families,
            post_script_name,
            style,
            weight: Weight(open_type_weight(weight)),
            stretch: stretch(width),
            monospaced: self.integer(FC_SPACING) == Some(FC_MONO),
        };
        Some(Face::Static { path, info })
    }

    unsafe fn string(&self, object: &CStr, n: i32) -> Option<String> {
        let mut value = std::ptr::null_mut();
        ((self.fc.FcPatternGetString)(self.pattern, object.as_ptr(), n, &mut value) == FcResultMatch && !value.is_null())
            .then(|| CStr::from_ptr(value.cast()).to_string_lossy().into_owned())
    }

    unsafe fn integer(&self, object: &CStr) -> Option<i32> {
        let mut value = 0;
        ((self.fc.FcPatternGetInteger)(self.pattern, object.as_ptr(), 0, &mut value) == FcResultMatch).then_some(value)
    }

    /// A single number; a variable font's axis is a range and gives None.
    unsafe fn number(&self, object: &CStr) -> Option<f64> {
        let mut value = 0.0;
        ((self.fc.FcPatternGetDouble)(self.pattern, object.as_ptr(), 0, &mut value) == FcResultMatch).then_some(value)
    }
}

/// fontconfig's weight scale back to OpenType's, inverting `FcWeightFromOpenTypeDouble`.
fn open_type_weight(weight: f64) -> u16 {
    const MAP: [(f64, f64); 12] = [
        (0., 100.), (40., 200.), (50., 300.), (55., 350.), (75., 380.), (80., 400.),
        (100., 500.), (180., 600.), (200., 700.), (205., 800.), (210., 900.), (215., 1000.),
    ];
    if weight <= 0. {
        return 100;
    }
    for pair in MAP.windows(2) {
        let ((fc_low, ot_low), (fc_high, ot_high)) = (pair[0], pair[1]);
        if weight <= fc_high {
            return (ot_low + (weight - fc_low) * (ot_high - ot_low) / (fc_high - fc_low)).round() as u16;
        }
    }
    1000
}

/// fontconfig's width percentage to the nearest OpenType width class.
fn stretch(width: f64) -> Stretch {
    const CLASSES: [(f64, Stretch); 9] = [
        (50., Stretch::UltraCondensed), (62.5, Stretch::ExtraCondensed), (75., Stretch::Condensed),
        (87.5, Stretch::SemiCondensed), (100., Stretch::Normal), (112.5, Stretch::SemiExpanded),
        (125., Stretch::Expanded), (150., Stretch::ExtraExpanded), (200., Stretch::UltraExpanded),
    ];
    CLASSES.iter().min_by(|a, b| (a.0 - width).abs().total_cmp(&(b.0 - width).abs())).map_or(Stretch::Normal, |class| class.1)
}

/// A font file mapped the first time its bytes are read.
struct LazyMap {
    path: PathBuf,
    map: OnceLock<Option<memmap2::Mmap>>,
}

impl LazyMap {
    fn new(path: PathBuf) -> Self {
        Self { path, map: OnceLock::new() }
    }
}

impl AsRef<[u8]> for LazyMap {
    /// A file that cannot be mapped reads as empty, which no font parser accepts.
    fn as_ref(&self) -> &[u8] {
        self.map.get_or_init(|| map(&self.path)).as_deref().unwrap_or(&[])
    }
}

fn map(path: &Path) -> Option<memmap2::Mmap> {
    let file = std::fs::File::open(path).ok()?;
    // SAFETY: as upstream: another process may change the file under the mapping.
    unsafe { memmap2::MmapOptions::new().map(&file).ok() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cache gives what parsing every file gives, apart from the monospace flag:
    /// fontconfig measures advances where upstream reads the `post` table.
    #[test]
    fn matches_parsing_the_files() {
        let mut cached = Database::new();
        assert!(load(&mut cached), "libfontconfig is not available");
        let mut parsed = Database::new();
        parsed.load_fontconfig();
        let key = |face: &FaceInfo| match &face.source {
            Source::File(path) | Source::SharedFile(path, _) => (path.clone(), face.index),
            Source::Binary(_) => unreachable!(),
        };
        let cached: HashMap<_, _> = cached.faces().map(|face| (key(face), face.clone())).collect();
        assert!(!cached.is_empty());
        assert_eq!(cached.len(), parsed.faces().count());
        for face in parsed.faces() {
            let found = cached.get(&key(face)).unwrap_or_else(|| panic!("missing {:?}", key(face)));
            assert_eq!(found.families[0].0, face.families[0].0, "{:?}", key(face));
            assert_eq!(found.post_script_name, face.post_script_name, "{:?}", key(face));
            assert_eq!((found.style, found.weight, found.stretch), (face.style, face.weight, face.stretch), "{:?}", key(face));
        }
    }

    #[test]
    fn weights_round_trip() {
        for (fc, ot) in [(0., 100), (80., 400), (100., 500), (200., 700), (210., 900), (90., 450)] {
            assert_eq!(open_type_weight(fc), ot);
        }
    }
}
