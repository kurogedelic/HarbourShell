//! Document icons: a picture for the kind of file, with its extension written on the bottom 8 px.
//!
//! The pictures are drawn by hand, one per kind (`assets/images/icons/doc/<Kind>.png`, 32 x 32, the bottom
//! band left empty); `assets/images/icons/doc/kinds.txt` says which extensions wear which. Both can grow
//! without a change here. A kind that has no picture yet wears the plain page, `icons/File`.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::assets::{AssetStore, IconPalette};
use crate::gfx::{Canvas, Color, Rect};
use crate::launcher::keycap::mini;

/// Read at the start, so a kind can be added on the device.
const KINDS: &str = "assets/images/icons/doc/kinds.txt";
const BUILT_IN: &str = include_str!("../../assets/images/icons/doc/kinds.txt");

/// The kind of a file no line names.
pub const OTHER: &str = "Document";
const PAGE: &str = "icons/File";
/// The band inside the page's outline (the page is x 7..=24, y 4..=26 of the 32 px cell).
pub const BAND: (i32, i32, i32, i32) = (8, 18, 16, 8);
/// 3 x 5 letters, one pixel apart: three take 11 of the band's 16 px. A fourth would touch the outline.
pub const MAX_LABEL: usize = 3;

struct Kinds(HashMap<String, (String, Option<String>)>);

impl Kinds {
    fn parse(text: &str) -> Kinds {
        let mut m = HashMap::new();
        for l in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let mut w = l.split_whitespace();
            let Some(kind) = w.next() else { continue };
            for e in w {
                let (ext, label) = e.split_once('=').map_or((e, None), |(e, l)| (e, Some(l.to_string())));
                m.entry(ext.to_ascii_lowercase()).or_insert_with(|| (kind.to_string(), label));
            }
        }
        Kinds(m)
    }

    /// The kind of a file called `name`, and what its band says (None: nothing).
    fn of(&self, name: &str) -> (&str, Option<String>) {
        let ext = match name.rsplit_once('.') {
            Some((stem, e)) if !stem.is_empty() && !e.is_empty() => e.to_ascii_lowercase(),
            _ => return (OTHER, None),
        };
        let (kind, own) = self.0.get(&ext).map_or((OTHER, None), |(k, l)| (k.as_str(), l.as_deref()));
        let label: String = own.unwrap_or(&ext).chars().take(MAX_LABEL).map(|c| c.to_ascii_uppercase()).collect();
        // A letter the small face does not have would leave a hole: better no label.
        let fits = label.chars().all(|c| c.is_ascii_alphanumeric());
        (kind, (fits && !label.is_empty()).then_some(label))
    }
}

fn kinds() -> &'static Kinds {
    static K: OnceLock<Kinds> = OnceLock::new();
    K.get_or_init(|| Kinds::parse(&std::fs::read_to_string(KINDS).unwrap_or_else(|_| BUILT_IN.to_string())))
}

/// Draw the icon of the file called `name` in the 32 x 32 cell `r`.
pub fn draw(c: &mut Canvas, assets: &mut AssetStore, name: &str, r: Rect, palette: IconPalette) {
    let (kind, label) = kinds().of(name);
    let own = format!("icons/doc/{kind}");
    let key = if assets.has_icon(&own) { own.as_str() } else { PAGE };
    // A colour page is white whatever the theme is, so its letters are black.
    let ink = if assets.shows_colour(key) { Color::RGB(0, 0, 0) } else { palette.ink };
    let _ = assets.blit_icon(c, key, r, palette);
    if let Some(t) = label {
        // Ink on the page itself, clear of the shade along its bottom row.
        let (x, y, w, _) = BAND;
        mini::draw(c, r.x() + x + (w - mini::width(&t)) / 2, r.y() + y + 1, &t, ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_picks_the_picture_and_the_label() {
        let k = Kinds::parse(BUILT_IN);
        let of = |n: &str| {
            let (kind, label) = k.of(n);
            (kind.to_string(), label.unwrap_or_default())
        };
        for (name, kind, label) in [
            ("a.txt", "Text", "TXT"),
            ("a.b.CSV", "Sheet", "CSV"),
            ("p.jpeg", "Image", "JPG"),
            ("song.mod", "Module", "MOD"),
            ("fw.bin", "Binary", "BIN"),
            ("fw.hex", "Binary", "HEX"),
            ("game.nes", "Rom", "NES"),
            ("system.rom", "Rom", "ROM"),
            ("card.img", "Disk", "IMG"),
            ("wave.graph", "Graph", "GPH"),
            ("x.hstack", "Stack", "STK"),
            ("x.unknown", OTHER, "UNK"),
            ("README", OTHER, ""),
            ("ends.", OTHER, ""),
            (".txt", OTHER, ""),
            ("a.日本", OTHER, ""),
        ] {
            assert_eq!(of(name), (kind.to_string(), label.to_string()), "{name}");
        }
    }

    #[test]
    fn every_label_in_the_list_fits_the_band() {
        let k = Kinds::parse(BUILT_IN);
        assert!(k.0.len() > 100);
        for ext in k.0.keys() {
            let l = k.of(&format!("a.{ext}")).1.unwrap_or_else(|| panic!("{ext} has no label"));
            assert!(mini::width(&l) + 4 <= BAND.2 && l.chars().all(|c| mini::glyph(c).is_some()), "{ext}: {l}");
        }
        // Nothing the shell opens is a plain Document.
        use crate::launcher::{apps, fileops};
        for e in fileops::TEXT_EXT.iter().chain(&fileops::SHEET_EXT).chain(&apps::imageviewer::EXTENSIONS).chain(&apps::music::EXTENSIONS) {
            assert_ne!(k.of(&format!("a.{e}")).0, OTHER, "{e}");
        }
    }

    #[test]
    fn the_first_line_that_names_an_extension_wins() {
        let k = Kinds::parse("# c\nRom md\nText md=MKD txt\n\nEmpty\n");
        assert_eq!(k.of("a.md"), ("Rom", Some("MD".into())));
        assert_eq!(k.of("a.txt"), ("Text", Some("TXT".into())));
    }
}
