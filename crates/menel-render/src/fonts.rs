//! Bundled fonts (ADR-0009), weight mapping and text shaping helpers.

use glyphon::{Attrs, Buffer, FamilyOwned, FontSystem, Metrics, Shaping, Style, Weight, Wrap};

use crate::types::{FontRole, FontWeight};

/// Line height as a multiple of the font size.
pub(crate) const LINE_HEIGHT: f32 = 1.2;

const BUNDLED: [&[u8]; 8] = [
    include_bytes!("../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Italic.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-BoldItalic.ttf"),
    include_bytes!("../assets/fonts/SpaceGrotesk-Bold.ttf"),
];

/// The bundled faces plus the system fonts, which stay as the fallback for emoji, CJK and the
/// user's `font.family`.
pub(crate) fn new_font_system() -> FontSystem {
    let mut fs = FontSystem::new();
    for data in BUNDLED {
        fs.db_mut().load_font_data(data.to_vec());
    }
    fs
}

/// Weight to request from the bundled family of `role`.
///
/// Requests are clamped to the weights each family ships (Inter 400/500/600, JetBrains Mono
/// 400/700, Space Grotesk 700). cosmic-text does not fall back to the nearest face when the exact
/// weight is missing: it picks another, wider font (Inter at 700 measured 15% wider than 600).
pub(crate) fn weight(role: FontRole, weight: FontWeight) -> Weight {
    match (role, weight) {
        (FontRole::Brand, _) => Weight::BOLD,
        (FontRole::Ui, FontWeight::Regular) => Weight::NORMAL,
        (FontRole::Ui, FontWeight::Medium) => Weight::MEDIUM,
        (FontRole::Ui, FontWeight::Semibold | FontWeight::Bold) => Weight::SEMIBOLD,
        (FontRole::Mono, FontWeight::Regular | FontWeight::Medium) => Weight::NORMAL,
        (FontRole::Mono, FontWeight::Semibold | FontWeight::Bold) => Weight::BOLD,
    }
}

/// `tracking` is extra advance after every glyph, in em. Zero sets nothing, so shaping takes the
/// same path as untracked text.
pub(crate) fn attrs(
    family: &FamilyOwned,
    weight: Weight,
    italic: bool,
    tracking: f32,
) -> Attrs<'_> {
    let a = Attrs::new()
        .family(family.as_family())
        .weight(weight)
        .style(if italic { Style::Italic } else { Style::Normal });
    if tracking == 0.0 {
        a
    } else {
        a.letter_spacing(tracking)
    }
}

/// Width of the widest line of `text`, shaped exactly as chrome text is drawn.
pub(crate) fn shaped_width(
    fs: &mut FontSystem,
    family: &FamilyOwned,
    text: &str,
    size: f32,
    weight: Weight,
    tracking: f32,
) -> f32 {
    let buffer = shaped_buffer(fs, family, text, size, weight, tracking);
    buffer.layout_runs().map(|r| r.line_w).fold(0.0, f32::max)
}

pub(crate) fn shaped_buffer(
    fs: &mut FontSystem,
    family: &FamilyOwned,
    text: &str,
    size: f32,
    weight: Weight,
    tracking: f32,
) -> Buffer {
    let mut buffer = Buffer::new(fs, Metrics::new(size, size * LINE_HEIGHT));
    buffer.set_wrap(Wrap::None);
    buffer.set_size(None, None);
    buffer.set_text(
        text,
        &attrs(family, weight, false, tracking),
        Shaping::Advanced,
        None,
    );
    buffer.shape_until_scroll(fs, false);
    buffer
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphon::Family;

    fn family(name: &str) -> FamilyOwned {
        FamilyOwned::new(Family::Name(name))
    }

    #[test]
    fn bundled_faces_are_loaded_with_expected_family_names() {
        let fs = new_font_system();
        for name in ["Inter", "JetBrains Mono", "Space Grotesk"] {
            assert!(
                fs.db()
                    .faces()
                    .any(|f| f.families.iter().any(|(n, _)| n == name)),
                "missing family {name}"
            );
        }
        let count = |name: &str| {
            fs.db()
                .faces()
                .filter(|f| f.families.iter().any(|(n, _)| n == name))
                .count()
        };
        assert!(count("Inter") >= 3);
        assert!(count("JetBrains Mono") >= 4);
        assert!(count("Space Grotesk") >= 1);
    }

    #[test]
    fn weight_mapping_is_clamped_to_shipped_faces() {
        let all = [
            FontWeight::Regular,
            FontWeight::Medium,
            FontWeight::Semibold,
            FontWeight::Bold,
        ];
        let ui: Vec<u16> = all.iter().map(|w| weight(FontRole::Ui, *w).0).collect();
        let mono: Vec<u16> = all.iter().map(|w| weight(FontRole::Mono, *w).0).collect();
        assert_eq!(ui, [400, 500, 600, 600]);
        assert_eq!(mono, [400, 400, 700, 700]);
        assert!(all.iter().all(|w| weight(FontRole::Brand, *w).0 == 700));
    }

    #[test]
    fn weights_resolve_to_distinct_inter_faces() {
        let mut fs = new_font_system();
        let inter = family("Inter");
        let w = |fs: &mut FontSystem, fw| {
            shaped_width(
                fs,
                &inter,
                "Terminal sessions",
                16.0,
                weight(FontRole::Ui, fw),
                0.0,
            )
        };
        let regular = w(&mut fs, FontWeight::Regular);
        let medium = w(&mut fs, FontWeight::Medium);
        let semibold = w(&mut fs, FontWeight::Semibold);
        let bold = w(&mut fs, FontWeight::Bold);
        assert!(regular > 0.0);
        assert_ne!(regular, semibold);
        assert!(semibold > regular);
        assert!(medium >= regular && medium <= semibold);
        assert_eq!(bold, semibold);
    }

    #[test]
    fn jetbrains_mono_medium_is_regular_and_semibold_is_bold() {
        let mut fs = new_font_system();
        let mono = family("JetBrains Mono");
        let w = |fs: &mut FontSystem, fw| {
            shaped_width(fs, &mono, "MENEL", 16.0, weight(FontRole::Mono, fw), 0.0)
        };
        let regular = w(&mut fs, FontWeight::Regular);
        let medium = w(&mut fs, FontWeight::Medium);
        let semibold = w(&mut fs, FontWeight::Semibold);
        let bold = w(&mut fs, FontWeight::Bold);
        assert!(regular > 0.0);
        assert_eq!(medium, regular);
        assert_eq!(semibold, bold);
    }

    #[test]
    fn tracking_adds_em_after_every_character() {
        let mut fs = new_font_system();
        let brand = family("Space Grotesk");
        let text = "MENEL";
        let size = 20.0;
        let plain = shaped_width(
            &mut fs,
            &brand,
            text,
            size,
            weight(FontRole::Brand, FontWeight::Bold),
            0.0,
        );
        let tracked = shaped_width(
            &mut fs,
            &brand,
            text,
            size,
            weight(FontRole::Brand, FontWeight::Bold),
            0.14,
        );
        let expected = 0.14 * size * text.chars().count() as f32;
        assert!(tracked > plain);
        assert!(
            (tracked - plain - expected).abs() < 0.5,
            "delta {} expected {expected}",
            tracked - plain
        );
    }
}
