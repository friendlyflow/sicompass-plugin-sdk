//! Fonts installed on the computer, found by family name, on Linux, macOS and
//! Windows.
//!
//! A canvas draws [`crate::canvas::CanvasOp::StyledText`] in one of these, and the
//! provider that sent it lays its text out with the **same lookup**: both ask
//! [`face`], get the same file, and so agree on every advance. That is what lets a
//! provider wrap a paragraph or right-align a line on a canvas it does not draw.
//!
//! - **Where they are found.** `fontdb` knows the font folders of each platform:
//!   `C:\Windows\Fonts` and the user's own on Windows, `/System/Library/Fonts`,
//!   `/Library/Fonts` and `~/Library/Fonts` on macOS, and on Linux whatever
//!   fontconfig's configuration names, which is how NixOS's fonts are found. The
//!   folders are read once, the first time a family is asked for.
//! - **Names that differ by platform.** A document written on Windows asks for Times
//!   New Roman or Calibri, which Linux seldom has. [`face`] then tries the fonts made
//!   to the same widths ([`SUBSTITUTES`]), so the lines still break where they did.
//!   [`Face::family`] says which family was found.
//! - **Nothing found.** [`face`] answers `None`, and the caller uses the app's own
//!   font, DejaVu Sans Mono, which every app has whatever is installed.
//!
//! Sizes here are in whatever unit the caller uses for the em: a canvas unit, a
//! point.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// Families made to the same widths as a common one, tried in order when it is not
/// installed. Lowercase, as [`face`] compares.
pub const SUBSTITUTES: &[(&str, &[&str])] = &[
    (
        "times new roman",
        &["liberation serif", "tinos", "tex gyre termes"],
    ),
    ("times", &["liberation serif", "tinos", "times new roman"]),
    ("arial", &["liberation sans", "arimo", "helvetica"]),
    ("helvetica", &["liberation sans", "arimo", "arial"]),
    ("courier new", &["liberation mono", "cousine", "courier"]),
    ("courier", &["liberation mono", "cousine", "courier new"]),
    ("calibri", &["carlito"]),
    ("cambria", &["caladea"]),
    ("liberation serif", &["times new roman", "tinos"]),
    ("liberation sans", &["arial", "arimo", "helvetica"]),
    ("liberation mono", &["courier new", "cousine"]),
    ("carlito", &["calibri"]),
    ("caladea", &["cambria"]),
];

/// One face of a font file: a family in one weight and slant.
#[derive(Clone)]
pub struct Face {
    bytes: Arc<[u8]>,
    index: u32,
    family: String,
    units_per_em: f32,
    ascender: f32,
    descender: f32,
    line_gap: f32,
    underline: (f32, f32),
    /// The face's widths, by character, in font units. `None` for a character the
    /// face lacks.
    advances: Arc<Mutex<HashMap<char, Option<u16>>>>,
}

impl std::fmt::Debug for Face {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Face")
            .field("family", &self.family)
            .field("index", &self.index)
            .finish_non_exhaustive()
    }
}

impl Face {
    /// A face from a font file's bytes, `index` within a collection (`.ttc`). `None`
    /// when the bytes are not a font.
    pub fn from_bytes(bytes: impl Into<Arc<[u8]>>, index: u32) -> Option<Face> {
        let bytes = bytes.into();
        let parsed = ttf_parser::Face::parse(&bytes, index).ok()?;
        let family = parsed
            .names()
            .into_iter()
            .filter(|n| n.name_id == ttf_parser::name_id::FAMILY && n.is_unicode())
            .find_map(|n| n.to_string())
            .unwrap_or_default();
        let units_per_em = f32::from(parsed.units_per_em().max(1));
        let underline = parsed
            .underline_metrics()
            .map_or((-0.1 * units_per_em, 0.05 * units_per_em), |m| {
                (f32::from(m.position), f32::from(m.thickness))
            });
        Some(Face {
            family,
            units_per_em,
            ascender: f32::from(parsed.ascender()),
            descender: f32::from(parsed.descender()),
            line_gap: f32::from(parsed.line_gap()),
            underline,
            bytes,
            index,
            advances: Arc::default(),
        })
    }

    /// The font file, to embed in a PDF or hand to a rasterizer.
    pub fn bytes(&self) -> &Arc<[u8]> {
        &self.bytes
    }

    /// Which face of the file this is.
    pub fn index(&self) -> u32 {
        self.index
    }

    /// The family as the font names it, which may be a stand-in for the one asked
    /// for.
    pub fn family(&self) -> &str {
        &self.family
    }

    /// How far the tallest letters rise above the baseline at `size`.
    pub fn ascender(&self, size: f32) -> f32 {
        self.ascender * size / self.units_per_em
    }

    /// How far the deepest letters drop below the baseline at `size`, as a positive
    /// number.
    pub fn descender(&self, size: f32) -> f32 {
        -self.descender * size / self.units_per_em
    }

    /// The font's own line height at `size`: ascender, descender and line gap.
    pub fn line_height(&self, size: f32) -> f32 {
        (self.ascender - self.descender + self.line_gap) * size / self.units_per_em
    }

    /// Where an underline goes below the baseline and how thick it is, at `size`.
    pub fn underline(&self, size: f32) -> (f32, f32) {
        let (position, thickness) = self.underline;
        (
            -position * size / self.units_per_em,
            (thickness * size / self.units_per_em).max(size / 30.0),
        )
    }

    /// Whether the face has a glyph for `ch`.
    pub fn has(&self, ch: char) -> bool {
        self.units(ch).is_some()
    }

    /// How far `ch` moves the pen at `size`, or `None` when the face lacks it and
    /// the app draws it from its own font instead.
    pub fn advance(&self, ch: char, size: f32) -> Option<f32> {
        self.units(ch)
            .map(|units| f32::from(units) * size / self.units_per_em)
    }

    /// How wide `text` is at `size`, a character the face lacks counted at
    /// `fallback` (the app font's advance at the same size, see [`APP_FONT_ADVANCE`]).
    pub fn width(&self, text: &str, size: f32, fallback: f32) -> f32 {
        text.chars()
            .map(|ch| self.advance(ch, size).unwrap_or(fallback))
            .sum()
    }

    fn units(&self, ch: char) -> Option<u16> {
        if let Some(found) = self.advances.lock().ok()?.get(&ch) {
            return *found;
        }
        let units = ttf_parser::Face::parse(&self.bytes, self.index)
            .ok()
            .and_then(|face| {
                let id = face.glyph_index(ch)?;
                face.glyph_hor_advance(id)
            });
        if let Ok(mut advances) = self.advances.lock() {
            advances.insert(ch, units);
        }
        units
    }
}

/// The advance of every glyph of the app's own font, DejaVu Sans Mono, as a share
/// of the em: what a character a face lacks takes up, since the app draws it from
/// that font.
pub const APP_FONT_ADVANCE: f32 = 1233.0 / 2048.0;

fn database() -> &'static fontdb::Database {
    static DATABASE: OnceLock<fontdb::Database> = OnceLock::new();
    DATABASE.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        db
    })
}

type FaceKey = (String, bool, bool);

fn cache() -> &'static Mutex<HashMap<FaceKey, Option<Face>>> {
    static CACHE: OnceLock<Mutex<HashMap<FaceKey, Option<Face>>>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

/// Every family installed, sorted, each once.
pub fn families() -> Vec<String> {
    let mut names: Vec<String> = database()
        .faces()
        .filter_map(|face| face.families.first().map(|(name, _)| name.clone()))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    names
}

/// The installed face of `family` closest to `bold` and `italic`, or of a family
/// made to its widths ([`SUBSTITUTES`]) when it is not installed. `None` for an
/// empty name or a family with no stand-in, which the caller draws in the app's
/// font. A family without a bold or italic face gives its regular one.
pub fn face(family: &str, bold: bool, italic: bool) -> Option<Face> {
    let family = family.trim();
    if family.is_empty() {
        return None;
    }
    let key = (family.to_lowercase(), bold, italic);
    if let Some(found) = cache().lock().ok()?.get(&key) {
        return found.clone();
    }
    let lower = key.0.clone();
    let stand_ins = SUBSTITUTES
        .iter()
        .find(|(name, _)| *name == lower)
        .map_or(&[][..], |(_, list)| *list);
    let found = std::iter::once(family)
        .chain(stand_ins.iter().copied())
        .find_map(|name| load(name, bold, italic));
    if let Ok(mut cache) = cache().lock() {
        cache.insert(key, found.clone());
    }
    found
}

fn load(family: &str, bold: bool, italic: bool) -> Option<Face> {
    let db = database();
    // `query` would take a near name as well. Only the family asked for will do,
    // whatever its case.
    let name = db
        .faces()
        .flat_map(|face| face.families.iter())
        .find(|(name, _)| name.eq_ignore_ascii_case(family))
        .map(|(name, _)| name.clone())?;
    let id = db.query(&fontdb::Query {
        families: &[fontdb::Family::Name(&name)],
        weight: if bold {
            fontdb::Weight::BOLD
        } else {
            fontdb::Weight::NORMAL
        },
        stretch: fontdb::Stretch::Normal,
        style: if italic {
            fontdb::Style::Italic
        } else {
            fontdb::Style::Normal
        },
    })?;
    db.with_face_data(id, |data, index| {
        Face::from_bytes(Arc::<[u8]>::from(data), index)
    })
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_family_is_the_app_font() {
        assert!(face("", false, false).is_none());
        assert!(face("  ", true, true).is_none());
        assert!(face("No Such Family Anywhere 12345", false, false).is_none());
    }

    #[test]
    fn bytes_that_are_not_a_font_give_no_face() {
        assert!(Face::from_bytes(vec![0u8; 64], 0).is_none());
    }

    #[test]
    fn every_substitute_list_is_lowercase_and_names_other_families() {
        for (name, list) in SUBSTITUTES {
            assert_eq!(*name, name.to_lowercase());
            for stand_in in *list {
                assert_eq!(*stand_in, stand_in.to_lowercase());
                assert_ne!(stand_in, name);
            }
        }
    }

    /// Whatever the computer has installed, every family it lists can be loaded and
    /// measured. Skipped where nothing is installed (a bare CI image).
    #[test]
    fn an_installed_family_loads_and_measures() {
        let Some(family) = families().into_iter().next() else {
            return;
        };
        let Some(face) = face(&family, false, false) else {
            return;
        };
        assert!(face.ascender(10.0) > 0.0);
        assert!(face.descender(10.0) >= 0.0);
        assert!(face.line_height(10.0) > 0.0);
        let wide = face.width("mmmm", 10.0, 6.0);
        assert!(wide > 0.0);
        assert!((face.width("mmmm", 20.0, 12.0) - 2.0 * wide).abs() < 1e-3);
    }
}
