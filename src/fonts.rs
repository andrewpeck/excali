//! Bundled fonts and font database construction.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::path::PathBuf;
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use resvg::usvg::fontdb;

use crate::scene::Scene;

pub struct Font {
    /// Family name used in CSS.
    pub name: &'static str,
    pub data: &'static [u8],
}

impl Font {
    pub fn covers(&self, c: char) -> bool {
        ttf_parser::Face::parse(self.data, 0).is_ok_and(|f| f.glyph_index(c).is_some())
    }
}

pub const VIRGIL: Font = Font {
    name: "Virgil",
    data: include_bytes!("../fonts/Virgil-Regular.ttf"),
};
pub const EXCALIFONT: Font = Font {
    name: "Excalifont",
    data: include_bytes!("../fonts/Excalifont-Regular.ttf"),
};
pub const CASCADIA: Font = Font {
    name: "Cascadia Code",
    data: include_bytes!("../fonts/CascadiaCode-Regular.ttf"),
};
pub const NUNITO: Font = Font {
    name: "Nunito",
    data: include_bytes!("../fonts/Nunito-Regular.ttf"),
};
pub const LILITA: Font = Font {
    name: "Lilita One",
    data: include_bytes!("../fonts/LilitaOne-Regular.ttf"),
};
pub const COMIC_SHANNS: Font = Font {
    name: "Comic Shanns",
    data: include_bytes!("../fonts/ComicShanns-Regular.ttf"),
};
pub const LIBERATION_SANS: Font = Font {
    name: "Liberation Sans",
    data: include_bytes!("../fonts/LiberationSans-Regular.ttf"),
};

pub const BUNDLED: [&Font; 7] = [
    &VIRGIL,
    &EXCALIFONT,
    &CASCADIA,
    &NUNITO,
    &LILITA,
    &COMIC_SHANNS,
    &LIBERATION_SANS,
];

/// Bundled fonts that an Excalidraw `fontFamily` id resolves to, in order.
pub fn bundled_for(id: u32) -> &'static [&'static Font] {
    match id {
        1 => &[&VIRGIL, &EXCALIFONT],
        2 => &[], // Helvetica: system font
        3 => &[&CASCADIA],
        6 => &[&NUNITO],
        7 => &[&LILITA],
        8 => &[&COMIC_SHANNS],
        9 => &[&LIBERATION_SANS],
        _ => &[&EXCALIFONT, &VIRGIL],
    }
}

/// CSS font-family list per Excalidraw `fontFamily` id, with generic fallbacks.
/// Some bundled fonts carry a different internal family name than the CSS
/// one (e.g. "Comic Shanns Regular"), so both are listed.
pub fn css_family(id: u32) -> &'static str {
    match id {
        1 => "Virgil, Excalifont, Segoe UI Emoji, sans-serif",
        2 => "Helvetica, Arial, Liberation Sans, sans-serif",
        3 => "Cascadia Code, monospace",
        5 => "Excalifont, Virgil, Segoe UI Emoji, sans-serif",
        6 => "Nunito, Nunito ExtraLight, sans-serif",
        7 => "Lilita One, sans-serif",
        8 => "Comic Shanns, Comic Shanns Regular, monospace",
        9 => "Liberation Sans, Arial, Helvetica, sans-serif",
        _ => "Excalifont, Virgil, sans-serif",
    }
}

/// Whether drawing the scene needs system fonts, i.e. some text uses a
/// non-bundled family or characters none of the bundled fonts cover. When it
/// doesn't, scanning the (often large) set of system fonts can be skipped.
pub fn needs_system_fonts(scene: &Scene) -> bool {
    let faces: Vec<ttf_parser::Face> = BUNDLED
        .iter()
        .filter_map(|f| ttf_parser::Face::parse(f.data, 0).ok())
        .collect();
    let covered = |c: char| c.is_whitespace() || faces.iter().any(|f| f.glyph_index(c).is_some());

    scene
        .elements
        .iter()
        .filter(|e| !e.is_deleted)
        .any(|e| match e.kind.as_str() {
            "text" => bundled_for(e.font_family as u32).is_empty() || !e.text.chars().all(covered),
            // Frame names use a generic system font.
            "frame" | "magicframe" => true,
            _ => false,
        })
}

/// Builds a font database from any extra directories, the bundled fonts and,
/// if `system` is set, the installed system fonts.
///
/// Generic families (`sans-serif`, `monospace`, ...) are pointed at the first
/// installed candidate, since fontdb's defaults (Arial, Courier New, ...) are
/// often missing on Linux.
pub fn database(font_dirs: &[PathBuf], system: bool) -> fontdb::Database {
    let mut db = fontdb::Database::new();
    // User-supplied fonts first so they take precedence over the bundled ones.
    for dir in font_dirs {
        db.load_fonts_dir(dir);
    }
    for font in BUNDLED {
        db.load_font_source(fontdb::Source::Binary(Arc::new(font.data)));
    }
    if system {
        db.load_system_fonts();
    }

    let pick = |db: &fontdb::Database, candidates: &[&str]| -> Option<String> {
        candidates
            .iter()
            .find(|name| {
                db.query(&fontdb::Query {
                    families: &[fontdb::Family::Name(name)],
                    ..Default::default()
                })
                .is_some()
            })
            .map(|s| s.to_string())
    };

    let sans = [
        "Arial",
        "Helvetica",
        "Liberation Sans",
        "DejaVu Sans",
        "Noto Sans",
    ];
    let serif = [
        "Times New Roman",
        "Liberation Serif",
        "DejaVu Serif",
        "Noto Serif",
    ];
    let mono = [
        "Cascadia Code",
        "Courier New",
        "Liberation Mono",
        "DejaVu Sans Mono",
        "Noto Sans Mono",
    ];
    if let Some(f) = pick(&db, &sans) {
        db.set_sans_serif_family(f);
    }
    if let Some(f) = pick(&db, &serif) {
        db.set_serif_family(f);
    }
    if let Some(f) = pick(&db, &mono) {
        db.set_monospace_family(f);
    }
    db
}

/// `@font-face` rules embedding the bundled fonts in `used` (font name ->
/// characters drawn with it), each subset to just those characters.
pub fn font_face_css(used: &HashMap<&str, HashSet<char>>) -> String {
    let mut css = String::new();
    for font in BUNDLED {
        let Some(chars) = used.get(font.name) else {
            continue;
        };
        // Fall back to the whole font rather than dropping it.
        let data = fontcull::subset_font_data(font.data, chars, &[])
            .unwrap_or_else(|_| font.data.to_vec());
        let _ = write!(
            css,
            r#"@font-face{{font-family:"{}";src:url(data:font/ttf;base64,{}) format("truetype");}}"#,
            font.name,
            BASE64.encode(data)
        );
    }
    css
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(json: &str) -> Scene {
        crate::scene::parse(json).unwrap()
    }

    #[test]
    fn bundled_for_maps_family_ids() {
        assert_eq!(bundled_for(1)[0].name, "Virgil");
        assert_eq!(bundled_for(5)[0].name, "Excalifont");
        assert_eq!(bundled_for(3)[0].name, "Cascadia Code");
        assert!(bundled_for(2).is_empty(), "Helvetica is a system font");
        // Unknown ids fall back to Excalifont, Excalidraw's default.
        assert_eq!(bundled_for(42)[0].name, "Excalifont");
    }

    #[test]
    fn every_bundled_family_resolves_without_system_fonts() {
        let db = database(&[], false);
        for id in [1, 3, 5, 6, 7, 8, 9] {
            let names: Vec<&str> = css_family(id).split(", ").collect();
            let families: Vec<fontdb::Family> =
                names.iter().map(|n| fontdb::Family::Name(n)).collect();
            let query = fontdb::Query {
                families: &families,
                ..Default::default()
            };
            assert!(
                db.query(&query).is_some(),
                "family {id} ({names:?}) not found"
            );
        }
    }

    #[test]
    fn covers_checks_the_cmap() {
        assert!(EXCALIFONT.covers('a'));
        assert!(!EXCALIFONT.covers('你'));
    }

    #[test]
    fn needs_system_fonts_only_when_bundled_fonts_fall_short() {
        let text = |family: u32, s: &str| {
            scene(&format!(
                r#"{{"elements":[{{"type":"text","text":"{s}","fontFamily":{family}}}]}}"#
            ))
        };
        assert!(!needs_system_fonts(&scene(
            r#"{"elements":[{"type":"rectangle"}]}"#
        )));
        assert!(!needs_system_fonts(&text(5, "Hello world")));
        assert!(!needs_system_fonts(&text(3, "fn main() {}")));
        assert!(needs_system_fonts(&text(2, "Helvetica")));
        assert!(needs_system_fonts(&text(5, "你好")));
        assert!(needs_system_fonts(&scene(
            r#"{"elements":[{"type":"frame"}]}"#
        )));
        assert!(!needs_system_fonts(&scene(
            r#"{"elements":[{"type":"text","text":"x","fontFamily":2,"isDeleted":true}]}"#
        )));
    }

    #[test]
    fn font_face_css_subsets_used_fonts() {
        assert_eq!(font_face_css(&HashMap::new()), "");

        let used = HashMap::from([("Excalifont", HashSet::from(['a', 'b']))]);
        let css = font_face_css(&used);
        assert!(
            css.starts_with(r#"@font-face{font-family:"Excalifont";src:url(data:font/ttf;base64,"#)
        );

        let b64 = css
            .split("base64,")
            .nth(1)
            .unwrap()
            .split(')')
            .next()
            .unwrap();
        let data = BASE64.decode(b64).unwrap();
        assert!(
            data.len() < EXCALIFONT.data.len() / 4,
            "font should be subset"
        );
        let face = ttf_parser::Face::parse(&data, 0).unwrap();
        assert!(face.glyph_index('a').is_some() && face.glyph_index('b').is_some());
        assert!(face.glyph_index('z').is_none());
    }
}
