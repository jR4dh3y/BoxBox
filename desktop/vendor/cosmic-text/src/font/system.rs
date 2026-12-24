use crate::{Attrs, Font, FontMatchAttrs, HashMap, ShapeBuffer};
use alloc::boxed::Box;
use alloc::collections::BTreeSet;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt;
use core::ops::{Deref, DerefMut};
use fontdb::{FaceInfo, Query, Style};
use skrifa::raw::{ReadError, TableProvider as _};
use skrifa::MetadataProvider;

// re-export fontdb and harfrust
pub use fontdb;
pub use harfrust;

use super::fallback::{Fallback, Fallbacks, MonospaceFallbackInfo, PlatformFallback};

// The fields are used in the derived Ord implementation for sorting fallback candidates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct FontMatchKey {
    pub(crate) not_emoji: bool,
    pub(crate) font_weight_diff: u16,
    pub(crate) font_stretch_diff: u16,
    pub(crate) font_style_diff: u8,
    pub(crate) font_weight: u16,
    pub(crate) font_stretch: u16,
    pub(crate) id: fontdb::ID,
    pub(crate) variable_weight_match: bool,
}

impl FontMatchKey {
    fn new(attrs: &Attrs, face: &FaceInfo, db: &fontdb::Database) -> FontMatchKey {
        // TODO: smarter way of detecting emoji
        let not_emoji = !face.post_script_name.contains("Emoji");
        let font_weight_diff = attrs.weight.0.abs_diff(face.weight.0);

        let variable_weight_match = font_weight_diff != 0
            && match db.weight_axis_range(face.id) {
                Some(Some((min, max))) => {
                    let w = attrs.weight.0 as f32;
                    w >= min && w <= max
                }
                Some(None) => false,
                None => {
                    db.with_face_data(face.id, |font_data, face_index| {
                        let font_ref = skrifa::FontRef::from_index(font_data, face_index).ok()?;
                        let axis = font_ref.axes().get_by_tag(skrifa::Tag::new(b"wght"))?;
                        let w = attrs.weight.0 as f32;
                        Some(w >= axis.min_value() && w <= axis.max_value())
                    }) == Some(Some(true))
                }
            };
        let font_weight = face.weight.0;
        let font_stretch_diff = attrs.stretch.to_number().abs_diff(face.stretch.to_number());
        let font_stretch = face.stretch.to_number();
        let font_style_diff = match (attrs.style, face.style) {
            (Style::Normal, Style::Normal)
            | (Style::Italic, Style::Italic)
            | (Style::Oblique, Style::Oblique) => 0,
            (Style::Italic, Style::Oblique) | (Style::Oblique, Style::Italic) => 1,
            (Style::Normal, Style::Italic)
            | (Style::Normal, Style::Oblique)
            | (Style::Italic, Style::Normal)
            | (Style::Oblique, Style::Normal) => 2,
        };
        let id = face.id;
        FontMatchKey {
            not_emoji,
            font_weight_diff,
            font_stretch_diff,
            font_style_diff,
            font_weight,
            font_stretch,
            id,
            variable_weight_match,
        }
    }
}

struct FontCachedCodepointSupportInfo {
    supported: Vec<u32>,
    not_supported: Vec<u32>,
}

impl FontCachedCodepointSupportInfo {
    const SUPPORTED_MAX_SZ: usize = 512;
    const NOT_SUPPORTED_MAX_SZ: usize = 1024;

    fn new() -> Self {
        Self {
            supported: Vec::with_capacity(Self::SUPPORTED_MAX_SZ),
            not_supported: Vec::with_capacity(Self::NOT_SUPPORTED_MAX_SZ),
        }
    }

    #[inline(always)]
    fn unknown_has_codepoint(
        &mut self,
        font_codepoints: &[u32],
        codepoint: u32,
        supported_insert_pos: usize,
        not_supported_insert_pos: usize,
    ) -> bool {
        let ret = font_codepoints.contains(&codepoint);
        if ret {
            // don't bother inserting if we are going to truncate the entry away
            if supported_insert_pos != Self::SUPPORTED_MAX_SZ {
                self.supported.insert(supported_insert_pos, codepoint);
                self.supported.truncate(Self::SUPPORTED_MAX_SZ);
            }
        } else {
            // don't bother inserting if we are going to truncate the entry away
            if not_supported_insert_pos != Self::NOT_SUPPORTED_MAX_SZ {
                self.not_supported
                    .insert(not_supported_insert_pos, codepoint);
                self.not_supported.truncate(Self::NOT_SUPPORTED_MAX_SZ);
            }
        }
        ret
    }

    #[inline(always)]
    fn has_codepoint(&mut self, font_codepoints: &[u32], codepoint: u32) -> bool {
        match self.supported.binary_search(&codepoint) {
            Ok(_) => true,
            Err(supported_insert_pos) => match self.not_supported.binary_search(&codepoint) {
                Ok(_) => false,
                Err(not_supported_insert_pos) => self.unknown_has_codepoint(
                    font_codepoints,
                    codepoint,
                    supported_insert_pos,
                    not_supported_insert_pos,
                ),
            },
        }
    }
}

/// Access to the system fonts.
pub struct FontSystem {
    /// The locale of the system.
    locale: String,

    /// The underlying font database.
    db: fontdb::Database,

    /// Cache for loaded fonts from the database.
    font_cache: HashMap<(fontdb::ID, fontdb::Weight), Option<Arc<Font>>>,

    /// Sorted unique ID's of all Monospace fonts in DB
    monospace_font_ids: Vec<fontdb::ID>,

    /// Sorted unique ID's of all Monospace fonts in DB per script.
    /// A font may support multiple scripts of course, so the same ID
    /// may appear in multiple map value vecs.
    per_script_monospace_font_ids: HashMap<[u8; 4], Vec<fontdb::ID>>,

    /// Cache for font codepoint support info
    font_codepoint_support_info_cache: HashMap<fontdb::ID, FontCachedCodepointSupportInfo>,

    /// Cache for font matches.
    font_matches_cache: HashMap<FontMatchAttrs, Arc<Vec<FontMatchKey>>>,

    /// Cache for the primary font face matching `attrs`, avoiding a full DB scan/sort
    /// when the primary font covers every glyph in a run.
    primary_font_cache: HashMap<FontMatchAttrs, Option<fontdb::ID>>,

    /// Scratch buffer for shaping and laying out.
    pub(crate) shape_buffer: ShapeBuffer,

    /// Buffer for use in `FontFallbackIter`.
    pub(crate) monospace_fallbacks_buffer: BTreeSet<MonospaceFallbackInfo>,

    /// Cache for shaped runs
    #[cfg(feature = "shape-run-cache")]
    pub shape_run_cache: crate::ShapeRunCache,

    /// List of fallbacks
    pub(crate) dyn_fallback: Box<dyn Fallback>,

    /// List of fallbacks
    pub(crate) fallbacks: Fallbacks,
}

impl fmt::Debug for FontSystem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FontSystem")
            .field("locale", &self.locale)
            .field("db", &self.db)
            .finish_non_exhaustive()
    }
}

impl FontSystem {
    const FONT_MATCHES_CACHE_SIZE_LIMIT: usize = 256;
    /// Create a new [`FontSystem`], that allows access to any installed system fonts
    ///
    /// # Timing
    ///
    /// This function takes some time to run. On the release build, it can take up to a second,
    /// while debug builds can take up to ten times longer. For this reason, it should only be
    /// called once, and the resulting [`FontSystem`] should be shared.
    pub fn new() -> Self {
        Self::new_with_fonts(core::iter::empty())
    }

    /// Create a new [`FontSystem`] with a pre-specified set of fonts.
    pub fn new_with_fonts(fonts: impl IntoIterator<Item = fontdb::Source>) -> Self {
        let locale = Self::get_locale();
        log::debug!("Locale: {locale}");

        let mut db = fontdb::Database::new();

        Self::load_fonts(&mut db, fonts.into_iter());

        //TODO: configurable default fonts
        db.set_monospace_family("Noto Sans Mono");
        db.set_sans_serif_family("Open Sans");
        db.set_serif_family("DejaVu Serif");

        Self::new_with_locale_and_db_and_fallback(locale, db, PlatformFallback)
    }

    /// Create a new [`FontSystem`] with a pre-specified locale, font database and font fallback list.
    pub fn new_with_locale_and_db_and_fallback(
        locale: String,
        db: fontdb::Database,
        impl_fallback: impl Fallback + 'static,
    ) -> Self {
        let mut monospace_font_ids = db
            .faces()
            .filter(|face_info| {
                face_info.monospaced && !face_info.post_script_name.contains("Emoji")
            })
            .map(|face_info| face_info.id)
            .collect::<Vec<_>>();
        monospace_font_ids.sort();

        let mut per_script_monospace_font_ids: HashMap<[u8; 4], BTreeSet<fontdb::ID>> =
            HashMap::default();

        if cfg!(feature = "monospace_fallback") {
            for &id in &monospace_font_ids {
                db.with_face_data(id, |font_data, face_index| {
                    let face = skrifa::FontRef::from_index(font_data, face_index)?;
                    for script in face
                        .gpos()?
                        .script_list()?
                        .script_records()
                        .iter()
                        .chain(face.gsub()?.script_list()?.script_records().iter())
                    {
                        per_script_monospace_font_ids
                            .entry(script.script_tag().into_bytes())
                            .or_default()
                            .insert(id);
                    }
                    Ok::<_, ReadError>(())
                });
            }
        }

        let per_script_monospace_font_ids = per_script_monospace_font_ids
            .into_iter()
            .map(|(k, v)| (k, Vec::from_iter(v)))
            .collect();

        let fallbacks = Fallbacks::new(&impl_fallback, &[], &locale);

        Self {
            locale,
            db,
            monospace_font_ids,
            per_script_monospace_font_ids,
            font_cache: HashMap::default(),
            font_matches_cache: HashMap::default(),
            primary_font_cache: HashMap::default(),
            font_codepoint_support_info_cache: HashMap::default(),
            monospace_fallbacks_buffer: BTreeSet::default(),
            #[cfg(feature = "shape-run-cache")]
            shape_run_cache: crate::ShapeRunCache::default(),
            shape_buffer: ShapeBuffer::default(),
            dyn_fallback: Box::new(impl_fallback),
            fallbacks,
        }
    }

    /// Create a new [`FontSystem`] with a pre-specified locale and font database.
    pub fn new_with_locale_and_db(locale: String, db: fontdb::Database) -> Self {
        Self::new_with_locale_and_db_and_fallback(locale, db, PlatformFallback)
    }

    /// Get the locale.
    pub fn locale(&self) -> &str {
        &self.locale
    }

    /// Get the database.
    pub const fn db(&self) -> &fontdb::Database {
        &self.db
    }

    /// Get a mutable reference to the database.
    pub fn db_mut(&mut self) -> &mut fontdb::Database {
        self.font_matches_cache.clear();
        self.primary_font_cache.clear();
        &mut self.db
    }

    /// Consume this [`FontSystem`] and return the locale and database.
    pub fn into_locale_and_db(self) -> (String, fontdb::Database) {
        (self.locale, self.db)
    }

    /// Get a font by its ID and weight.
    pub fn get_font(&mut self, id: fontdb::ID, weight: fontdb::Weight) -> Option<Arc<Font>> {
        self.font_cache
            .entry((id, weight))
            .or_insert_with(|| {
                #[cfg(feature = "std")]
                unsafe {
                    self.db.make_shared_face_data(id);
                }
                if let Some(font) = Font::new(&self.db, id, weight) {
                    Some(Arc::new(font))
                } else {
                    log::warn!(
                        "failed to load font '{}'",
                        self.db.face(id)?.post_script_name
                    );
                    None
                }
            })
            .clone()
    }

    pub fn is_monospace(&self, id: fontdb::ID) -> bool {
        self.monospace_font_ids.binary_search(&id).is_ok()
    }

    pub fn get_monospace_ids_for_scripts(
        &self,
        scripts: impl Iterator<Item = [u8; 4]>,
    ) -> Vec<fontdb::ID> {
        let mut ret = scripts
            .filter_map(|script| self.per_script_monospace_font_ids.get(&script))
            .flat_map(|ids| ids.iter().copied())
            .collect::<Vec<_>>();
        ret.sort();
        ret.dedup();
        ret
    }

    #[inline(always)]
    pub fn get_font_supported_codepoints_in_word(
        &mut self,
        id: fontdb::ID,
        weight: fontdb::Weight,
        word: &str,
    ) -> Option<usize> {
        self.get_font(id, weight).map(|font| {
            let code_points = font.unicode_codepoints();
            let cache = self
                .font_codepoint_support_info_cache
                .entry(id)
                .or_insert_with(FontCachedCodepointSupportInfo::new);
            word.chars()
                .filter(|ch| cache.has_codepoint(code_points, u32::from(*ch)))
                .count()
        })
    }

    /// Resolves only the primary matching font for `attrs` without scoring and
    /// sorting every face in the font database. Returns `None` for `Family::Monospace`
    /// (which uses monospace fallback scoring) or when the matched face does not
    /// directly match the requested weight (static or variable range).
    pub(crate) fn get_primary_font(&mut self, attrs: &Attrs<'_>) -> Option<Arc<Font>> {
        if attrs.family == fontdb::Family::Monospace {
            return None;
        }
        if self.primary_font_cache.len() >= Self::FONT_MATCHES_CACHE_SIZE_LIMIT {
            self.primary_font_cache.clear();
        }
        let id = *self
            .primary_font_cache
            .entry(attrs.into())
            .or_insert_with(|| {
                let query = Query {
                    families: &[attrs.family],
                    weight: attrs.weight,
                    stretch: attrs.stretch,
                    style: attrs.style,
                };
                let id = self.db.query(&query)?;
                let face = self.db.face(id)?;
                let family_name = self.db.family_name(&attrs.family);
                if !face.families.iter().any(|(name, _)| name == family_name) {
                    return None;
                }
                let weight_match = face.weight == attrs.weight
                    || matches!(
                        self.db.weight_axis_range(id),
                        Some(Some((min, max)))
                            if (attrs.weight.0 as f32) >= min && (attrs.weight.0 as f32) <= max
                    );
                weight_match.then_some(id)
            });
        self.get_font(id?, attrs.weight)
    }

    pub fn get_font_matches(&mut self, attrs: &Attrs<'_>) -> Arc<Vec<FontMatchKey>> {
        // Clear the cache first if it reached the size limit
        if self.font_matches_cache.len() >= Self::FONT_MATCHES_CACHE_SIZE_LIMIT {
            log::trace!("clear font mache cache");
            self.font_matches_cache.clear();
        }

        self.font_matches_cache
            //TODO: do not create AttrsOwned unless entry does not already exist
            .entry(attrs.into())
            .or_insert_with(|| {
                #[cfg(all(feature = "std", not(target_arch = "wasm32")))]
                let now = std::time::Instant::now();

                let mut font_match_keys = self
                    .db
                    .faces()
                    .map(|face| FontMatchKey::new(attrs, face, &self.db))
                    .collect::<Vec<_>>();

                // Sort so we get the keys with weight_offset=0 first
                font_match_keys.sort();

                // db.query is better than above, but returns just one font
                let query = Query {
                    families: &[attrs.family],
                    weight: attrs.weight,
                    stretch: attrs.stretch,
                    style: attrs.style,
                };

                if let Some(id) = self.db.query(&query) {
                    if let Some(i) = font_match_keys
                        .iter()
                        .enumerate()
                        .find(|(_i, key)| key.id == id)
                        .map(|(i, _)| i)
                    {
                        // if exists move to front
                        let match_key = font_match_keys.remove(i);
                        font_match_keys.insert(0, match_key);
                    } else if let Some(face) = self.db.face(id) {
                        // else insert in front
                        let match_key = FontMatchKey::new(attrs, face, &self.db);
                        font_match_keys.insert(0, match_key);
                    } else {
                        log::error!("Could not get face from db, that should've been there.");
                    }
                }

                #[cfg(all(feature = "std", not(target_arch = "wasm32")))]
                {
                    let elapsed = now.elapsed();
                    log::debug!("font matches for {attrs:?} in {elapsed:?}");
                }

                Arc::new(font_match_keys)
            })
            .clone()
    }

    #[cfg(feature = "std")]
    fn get_locale() -> String {
        sys_locale::get_locale().unwrap_or_else(|| {
            log::warn!("failed to get system locale, falling back to en-US");
            String::from("en-US")
        })
    }

    #[cfg(not(feature = "std"))]
    fn get_locale() -> String {
        String::from("en-US")
    }

    #[cfg(feature = "std")]
    fn load_fonts(db: &mut fontdb::Database, fonts: impl Iterator<Item = fontdb::Source>) {
        #[cfg(not(target_arch = "wasm32"))]
        let now = std::time::Instant::now();

        db.load_system_fonts();

        for source in fonts {
            db.load_font_source(source);
        }

        #[cfg(not(target_arch = "wasm32"))]
        log::debug!(
            "Parsed {} font faces in {}ms.",
            db.len(),
            now.elapsed().as_millis()
        );
    }

    #[cfg(not(feature = "std"))]
    fn load_fonts(db: &mut fontdb::Database, fonts: impl Iterator<Item = fontdb::Source>) {
        for source in fonts {
            db.load_font_source(source);
        }
    }
}

/// A value borrowed together with an [`FontSystem`]
#[derive(Debug)]
pub struct BorrowedWithFontSystem<'a, T> {
    pub(crate) inner: &'a mut T,
    pub(crate) font_system: &'a mut FontSystem,
}

impl<T> Deref for BorrowedWithFontSystem<'_, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        self.inner
    }
}

impl<T> DerefMut for BorrowedWithFontSystem<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.inner
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    use crate::{AttrsList, ShapeLine, Shaping};

    /// Builds a minimal valid TrueType font for `family` covering `'A'..='C'`
    /// (glyphs 1..=3) and `'…'` (U+2026, glyph 4, used by `ShapeLine`'s ellipsis
    /// span), so tests do not depend on system fonts or optional `swash` APIs.
    fn minimal_test_ttf(family: &str) -> Vec<u8> {
        fn sfnt_checksum(data: &[u8]) -> u32 {
            let mut sum = 0u32;
            for chunk in data.chunks(4) {
                let mut bytes = [0u8; 4];
                bytes[..chunk.len()].copy_from_slice(chunk);
                sum = sum.wrapping_add(u32::from_be_bytes(bytes));
            }
            sum
        }

        // head (54 bytes)
        let mut head = vec![0u8; 54];
        head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes()); // major/minor
        head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes()); // magicNumber
        head[18..20].copy_from_slice(&1000u16.to_be_bytes()); // unitsPerEm
        head[40..42].copy_from_slice(&600i16.to_be_bytes()); // xMax
        head[42..44].copy_from_slice(&800i16.to_be_bytes()); // yMax
        head[46..48].copy_from_slice(&8u16.to_be_bytes()); // lowestRecPPEM
        head[48..50].copy_from_slice(&2i16.to_be_bytes()); // fontDirectionHint

        // hhea (36 bytes)
        let mut hhea = vec![0u8; 36];
        hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        hhea[4..6].copy_from_slice(&800i16.to_be_bytes()); // ascender
        hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes()); // descender
        hhea[10..12].copy_from_slice(&600u16.to_be_bytes()); // advanceWidthMax
        hhea[34..36].copy_from_slice(&5u16.to_be_bytes()); // numberOfHMetrics

        // maxp (32 bytes, version 1.0)
        let mut maxp = vec![0u8; 32];
        maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        maxp[4..6].copy_from_slice(&5u16.to_be_bytes()); // numGlyphs (.notdef, A, B, C, …)

        // OS/2 (78 bytes, version 0)
        let mut os2 = vec![0u8; 78];
        os2[4..6].copy_from_slice(&400u16.to_be_bytes()); // usWeightClass = Normal
        os2[6..8].copy_from_slice(&5u16.to_be_bytes()); // usWidthClass = Normal
        os2[62..64].copy_from_slice(&0x0040u16.to_be_bytes()); // fsSelection = REGULAR
        os2[64..66].copy_from_slice(&0x0041u16.to_be_bytes()); // usFirstCharIndex = 'A'
        os2[66..68].copy_from_slice(&0x2026u16.to_be_bytes()); // usLastCharIndex = '…'
        os2[68..70].copy_from_slice(&800i16.to_be_bytes()); // sTypoAscender
        os2[70..72].copy_from_slice(&(-200i16).to_be_bytes()); // sTypoDescender
        os2[74..76].copy_from_slice(&800u16.to_be_bytes()); // usWinAscent
        os2[76..78].copy_from_slice(&200u16.to_be_bytes()); // usWinDescent

        // hmtx (5 glyphs * 4 bytes)
        let mut hmtx = Vec::with_capacity(20);
        for _ in 0..5 {
            hmtx.extend_from_slice(&600u16.to_be_bytes());
            hmtx.extend_from_slice(&0i16.to_be_bytes());
        }

        // loca (short format: 6 u16 offsets) and empty glyf
        let loca = vec![0u8; 12];
        let glyf = vec![0u8; 4];

        // post (32 bytes, version 3.0)
        let mut post = vec![0u8; 32];
        post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());

        // cmap: 1 subtable (platform 3, encoding 1, format 4) mapping 'A'..='C' -> 1..=3, '…' -> 4
        let mut cmap_sub = Vec::new();
        cmap_sub.extend_from_slice(&4u16.to_be_bytes()); // format
        cmap_sub.extend_from_slice(&40u16.to_be_bytes()); // length (14 + 3*8 + 2)
        cmap_sub.extend_from_slice(&0u16.to_be_bytes()); // language
        cmap_sub.extend_from_slice(&6u16.to_be_bytes()); // segCountX2 (3 segments)
        cmap_sub.extend_from_slice(&4u16.to_be_bytes()); // searchRange
        cmap_sub.extend_from_slice(&1u16.to_be_bytes()); // entrySelector
        cmap_sub.extend_from_slice(&2u16.to_be_bytes()); // rangeShift
        cmap_sub.extend_from_slice(&0x0043u16.to_be_bytes()); // endCode[0] = 'C'
        cmap_sub.extend_from_slice(&0x2026u16.to_be_bytes()); // endCode[1] = '…'
        cmap_sub.extend_from_slice(&0xFFFFu16.to_be_bytes()); // endCode[2]
        cmap_sub.extend_from_slice(&0u16.to_be_bytes()); // reservedPad
        cmap_sub.extend_from_slice(&0x0041u16.to_be_bytes()); // startCode[0] = 'A'
        cmap_sub.extend_from_slice(&0x2026u16.to_be_bytes()); // startCode[1] = '…'
        cmap_sub.extend_from_slice(&0xFFFFu16.to_be_bytes()); // startCode[2]
        cmap_sub.extend_from_slice(&((-0x0040i16) as u16).to_be_bytes()); // idDelta[0]: 'A'->1
        cmap_sub.extend_from_slice(&((4i16 - 0x2026i16) as u16).to_be_bytes()); // idDelta[1]: '…'->4
        cmap_sub.extend_from_slice(&1u16.to_be_bytes()); // idDelta[2]: 0xFFFF->0
        cmap_sub.extend_from_slice(&0u16.to_be_bytes()); // idRangeOffset[0]
        cmap_sub.extend_from_slice(&0u16.to_be_bytes()); // idRangeOffset[1]
        cmap_sub.extend_from_slice(&0u16.to_be_bytes()); // idRangeOffset[2]
        let mut cmap = Vec::new();
        cmap.extend_from_slice(&0u16.to_be_bytes()); // version
        cmap.extend_from_slice(&1u16.to_be_bytes()); // numTables
        cmap.extend_from_slice(&3u16.to_be_bytes()); // platformID = Windows
        cmap.extend_from_slice(&1u16.to_be_bytes()); // encodingID = Unicode BMP
        cmap.extend_from_slice(&12u32.to_be_bytes()); // subtable offset
        cmap.extend_from_slice(&cmap_sub);

        // name (format 0, UTF-16BE records for family, subfamily, full, PostScript)
        let records = [
            (1u16, family.to_string()),
            (2u16, "Regular".to_string()),
            (4u16, format!("{family} Regular")),
            (6u16, format!("{family}-Regular")),
        ];
        let mut str_storage = Vec::new();
        let mut name_records = Vec::new();
        for (name_id, text) in &records {
            let offset = str_storage.len() as u16;
            for unit in text.encode_utf16() {
                str_storage.extend_from_slice(&unit.to_be_bytes());
            }
            let len = (str_storage.len() as u16) - offset;
            name_records.push((*name_id, len, offset));
        }
        let string_offset = (6 + name_records.len() * 12) as u16;
        let mut name = Vec::new();
        name.extend_from_slice(&0u16.to_be_bytes()); // format
        name.extend_from_slice(&(name_records.len() as u16).to_be_bytes());
        name.extend_from_slice(&string_offset.to_be_bytes());
        for (name_id, len, offset) in name_records {
            name.extend_from_slice(&3u16.to_be_bytes()); // platformID = Windows
            name.extend_from_slice(&1u16.to_be_bytes()); // encodingID = Unicode BMP
            name.extend_from_slice(&0x0409u16.to_be_bytes()); // languageID = en-US
            name.extend_from_slice(&name_id.to_be_bytes());
            name.extend_from_slice(&len.to_be_bytes());
            name.extend_from_slice(&offset.to_be_bytes());
        }
        name.extend_from_slice(&str_storage);

        // Tables MUST be sorted alphabetically by 4-byte tag.
        let tables: [([u8; 4], Vec<u8>); 10] = [
            (*b"OS/2", os2),
            (*b"cmap", cmap),
            (*b"glyf", glyf),
            (*b"head", head),
            (*b"hhea", hhea),
            (*b"hmtx", hmtx),
            (*b"loca", loca),
            (*b"maxp", maxp),
            (*b"name", name),
            (*b"post", post),
        ];

        let num_tables = tables.len() as u16;
        let mut out = Vec::new();
        out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        out.extend_from_slice(&num_tables.to_be_bytes());
        out.extend_from_slice(&128u16.to_be_bytes()); // searchRange = 8 * 16
        out.extend_from_slice(&3u16.to_be_bytes()); // entrySelector = log2(8)
        out.extend_from_slice(&((num_tables - 8) * 16).to_be_bytes()); // rangeShift

        let mut offset = 12 + tables.len() * 16;
        for (tag, data) in &tables {
            let len = data.len();
            let padded = (len + 3) & !3;
            out.extend_from_slice(tag);
            out.extend_from_slice(&sfnt_checksum(data).to_be_bytes());
            out.extend_from_slice(&(offset as u32).to_be_bytes());
            out.extend_from_slice(&(len as u32).to_be_bytes());
            offset += padded;
        }
        for (_, data) in &tables {
            out.extend_from_slice(data);
            while out.len() % 4 != 0 {
                out.push(0);
            }
        }
        out
    }

    #[test]
    fn primary_font_fast_path_skips_full_scan_until_fallback_needed() {
        let mut db = fontdb::Database::new();
        db.load_font_data(minimal_test_ttf("TestFastPath"));
        assert_eq!(db.len(), 1, "synthetic test font must load into fontdb");

        let mut fs = FontSystem::new_with_locale_and_db("en-US".to_string(), db);
        let attrs = Attrs::new().family(fontdb::Family::Name("TestFastPath"));
        let attrs_list = AttrsList::new(&attrs);

        assert!(
            fs.get_primary_font(&attrs).is_some(),
            "get_primary_font must resolve the loaded TestFastPath face"
        );

        let line = ShapeLine::new(&mut fs, "ABC", &attrs_list, Shaping::Advanced, 4);
        assert!(
            fs.font_matches_cache.is_empty(),
            "covered run must not trigger a full font_matches scan"
        );
        assert!(
            !fs.primary_font_cache.is_empty(),
            "primary_font_cache should record the matched primary face"
        );
        let glyphs: Vec<_> = line
            .spans
            .iter()
            .flat_map(|s| s.words.iter())
            .flat_map(|w| w.glyphs.iter())
            .collect();
        assert_eq!(glyphs.len(), 3);
        assert!(glyphs.iter().all(|g| g.glyph_id != 0));

        // 'Z' is absent from our synthetic font's cmap ('A'..='C'), so fallback scanning must run.
        let _ = ShapeLine::new(&mut fs, "AZ", &attrs_list, Shaping::Advanced, 4);
        assert!(
            !fs.font_matches_cache.is_empty(),
            "missing glyph must fall back to full font_matches"
        );

        let _ = fs.db_mut();
        assert!(
            fs.primary_font_cache.is_empty(),
            "db_mut must invalidate primary_font_cache"
        );
    }
}
