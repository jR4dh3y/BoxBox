use super::*;
use crate::{AttrsList, ShapeLine, Shaping};

#[test]
fn primary_font_fast_path_skips_full_scan_until_fallback_needed() {
    let mut db = fontdb::Database::new();
    // The synthetic face covers A–C and the ellipsis used during layout.
    db.load_font_data(include_bytes!("primary-test.ttf").to_vec());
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
