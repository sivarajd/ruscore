use std::sync::{Arc, OnceLock};

/// MuseScore 4's Leland SMuFL engraving font (SIL Open Font License 1.1).
pub const LELAND_OTF: &[u8] = include_bytes!("../assets/fonts/Leland.otf");

/// Companion text-metrics variant of Leland for inline UI buttons and labels (SIL OFL 1.1).
pub const LELAND_TEXT_OTF: &[u8] = include_bytes!("../assets/fonts/LelandText.otf");

/// egui font family name for SMuFL music notation glyphs.
pub const MUSIC_FONT_FAMILY: &str = "music";

/// Install `LelandText` (falling back to `Leland`) into egui's font definitions.
pub fn install_egui_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    fonts.font_data.insert(
        "LelandText".to_owned(),
        Arc::new(egui::FontData::from_static(LELAND_TEXT_OTF)),
    );
    fonts.font_data.insert(
        "Leland".to_owned(),
        Arc::new(egui::FontData::from_static(LELAND_OTF)),
    );

    // Dedicated music font family for crisp SMuFL toolbar/palette glyphs.
    fonts.families.insert(
        egui::FontFamily::Name(MUSIC_FONT_FAMILY.into()),
        vec!["LelandText".to_owned(), "Leland".to_owned()],
    );

    // Also append LelandText as fallback on proportional UI text so inline glyphs work.
    if let Some(prop) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        prop.push("LelandText".to_owned());
    }

    ctx.set_fonts(fonts);
}

/// Returns a `resvg::usvg::Options` configured with a cached `fontdb` containing
/// the embedded `Leland` engraving font (plus system fonts for title/lyric text).
pub fn usvg_options() -> resvg::usvg::Options<'static> {
    static FONTDB: OnceLock<Arc<resvg::usvg::fontdb::Database>> = OnceLock::new();
    let db = FONTDB.get_or_init(|| {
        let mut db = resvg::usvg::fontdb::Database::new();
        db.load_system_fonts();
        db.load_font_data(LELAND_OTF.to_vec());
        db.load_font_data(LELAND_TEXT_OTF.to_vec());
        Arc::new(db)
    });
    resvg::usvg::Options {
        fontdb: Arc::clone(db),
        ..Default::default()
    }
}

/// Returns an `egui::FontId` for rendering SMuFL music glyphs at `size` pt.
pub fn music_font_id(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(MUSIC_FONT_FAMILY.into()))
}

/// SMuFL Unicode codepoints used by toolbar, note-input, and palette controls.
#[allow(dead_code)]
pub mod smufl {
    pub const G_CLEF: &str = "\u{E050}";
    pub const C_CLEF: &str = "\u{E05C}";
    pub const F_CLEF: &str = "\u{E062}";
    pub const PERCUSSION_CLEF: &str = "\u{E069}";

    pub const NOTE_WHOLE: &str = "\u{E1D2}";
    pub const NOTE_HALF: &str = "\u{E1D3}";
    pub const NOTE_QUARTER: &str = "\u{E1D5}";
    pub const NOTE_EIGHTH: &str = "\u{E1D7}";
    pub const NOTE_16TH: &str = "\u{E1D9}";
    pub const NOTE_32ND: &str = "\u{E1DB}";
    pub const NOTE_64TH: &str = "\u{E1DD}";
    pub const AUGMENTATION_DOT: &str = "\u{E1E7}";

    pub const NOTEHEAD_WHOLE: &str = "\u{E0A2}";
    pub const NOTEHEAD_HALF: &str = "\u{E0A3}";
    pub const NOTEHEAD_BLACK: &str = "\u{E0A4}";

    pub const REST_BREVE: &str = "\u{E4E2}";
    pub const REST_WHOLE: &str = "\u{E4E3}";
    pub const REST_HALF: &str = "\u{E4E4}";
    pub const REST_QUARTER: &str = "\u{E4E5}";
    pub const REST_EIGHTH: &str = "\u{E4E6}";
    pub const REST_SIXTEENTH: &str = "\u{E4E7}";
    pub const REST_THIRTY_SECOND: &str = "\u{E4E8}";
    pub const REST_SIXTY_FOURTH: &str = "\u{E4E9}";

    pub const FLAT: &str = "\u{E260}";
    pub const NATURAL: &str = "\u{E261}";
    pub const SHARP: &str = "\u{E262}";
    pub const DOUBLE_SHARP: &str = "\u{E263}";
    pub const DOUBLE_FLAT: &str = "\u{E264}";

    pub const ACCENT: &str = "\u{E4A0}";
    pub const STACCATO: &str = "\u{E4A2}";
    pub const TENUTO: &str = "\u{E4A4}";
    pub const MARCATO: &str = "\u{E4AC}";
    pub const FERMATA: &str = "\u{E4C0}";

    pub const DYN_PP: &str = "\u{E520}\u{E520}";
    pub const DYN_P: &str = "\u{E520}";
    pub const DYN_MP: &str = "\u{E521}\u{E520}";
    pub const DYN_MF: &str = "\u{E521}\u{E522}";
    pub const DYN_F: &str = "\u{E522}";
    pub const DYN_FF: &str = "\u{E522}\u{E522}";
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruscore_core::Score;
    use ruscore_layout::LayoutConfig;
    use ruscore_render::{
        compute_layout_for_score, default_sheet_config, render_svg_with_layout_config,
    };

    #[test]
    fn leland_font_loads_and_renders_score_svg() {
        let opts = usvg_options();
        let query = resvg::usvg::fontdb::Query {
            families: &[resvg::usvg::fontdb::Family::Name("Leland")],
            ..Default::default()
        };
        assert!(opts.fontdb.query(&query).is_some(), "Leland font missing from fontdb");

        let score = Score::new("Test", 120, 4, 4, 0, 4);
        let config = default_sheet_config();
        let layout = compute_layout_for_score(
            &score,
            &LayoutConfig {
                measures_per_row: config.measures_per_system,
                ..Default::default()
            },
        );
        let svg = render_svg_with_layout_config(&score, &layout, &config).unwrap();
        assert!(svg.contains("font-family=\"Leland\""), "expected Leland font in SVG");
        assert!(svg.contains("&#xE050;"), "expected SMuFL gClef in SVG");
        assert!(svg.contains("&#xE084;"), "expected SMuFL timeSig4 in SVG");

        let tree = resvg::usvg::Tree::from_str(&svg, &opts).unwrap();
        let size = tree.size().to_int_size();
        let mut pixmap = resvg::tiny_skia::Pixmap::new(size.width(), size.height()).unwrap();
        pixmap.fill(resvg::tiny_skia::Color::WHITE);
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::default(),
            &mut pixmap.as_mut(),
        );
        // Confirm dark glyph pixels were actually rasterized.
        let has_ink = pixmap.pixels().iter().any(|p| p.red() < 50 && p.green() < 50);
        assert!(has_ink, "expected rasterized Leland glyph pixels");
    }

    #[test]
    fn auto_beams_connect_short_notes_and_space_events() {
        use ruscore_core::{Duration, Note, Pitch, Step};
        use ruscore_render::render_svg_metadata_with_config;

        let mut score = Score::new("Beam Test", 120, 4, 4, 0, 4);
        let mk = |step: Step, octave: i8, dur: Duration| {
            Note::new(
                Pitch {
                    step,
                    octave,
                    alter: 0,
                    microtone_cents: 0,
                },
                dur,
            )
        };
        score.parts[0].staves[0].measures[0].voices[0] = vec![
            mk(Step::C, 4, Duration::Sixteenth),
            mk(Step::D, 4, Duration::Sixteenth),
            mk(Step::E, 4, Duration::Sixteenth),
            mk(Step::F, 4, Duration::Sixteenth),
            mk(Step::G, 4, Duration::Eighth),
            mk(Step::A, 4, Duration::Eighth),
            mk(Step::B, 4, Duration::Quarter),
            mk(Step::C, 5, Duration::Quarter),
        ];
        score.parts[0].staves[0].measures[1].voices[0] = vec![
            mk(Step::E, 4, Duration::Eighth),
            Note::rest(Duration::Quarter),
            Note::rest(Duration::Half),
            Note::rest(Duration::Eighth),
        ];

        let config = default_sheet_config();
        let layout = compute_layout_for_score(
            &score,
            &LayoutConfig {
                measures_per_row: config.measures_per_system,
                ..Default::default()
            },
        );
        let svg = render_svg_with_layout_config(&score, &layout, &config).unwrap();
        assert!(svg.contains("acorde-beam"), "expected auto-beam elements in SVG");

        let meta = render_svg_metadata_with_config(&score, &layout, &config).unwrap();
        // Verify adjacent noteheads/rests in measure 2 do not share identical X origin.
        let m1: Vec<_> = meta
            .address_bounds
            .iter()
            .filter(|b| b.measure == 1)
            .collect();
        assert!(m1.len() >= 2);
        assert!(
            m1[1].x > m1[0].x + 12.0,
            "expected clear separation in measure 2, got {} vs {}",
            m1[0].x,
            m1[1].x
        );
    }

    #[test]
    fn manual_beam_grouping_overrides_auto_beaming_in_4_4() {
        use ruscore_core::{AppScore, BeamState, Duration, Note, NoteAddr, Pitch, Step};

        let mut score = Score::new("BeamGroup", 120, 4, 4, 0, 1);
        let mk = |step: Step| {
            Note::new(
                Pitch {
                    step,
                    octave: 4,
                    alter: 0,
                    microtone_cents: 0,
                },
                Duration::Eighth,
            )
        };
        score.parts[0].staves[0].measures[0].voices[0] = vec![
            mk(Step::C),
            mk(Step::D),
            mk(Step::E),
            mk(Step::C),
            mk(Step::D),
            mk(Step::E),
            Note::new(
                Pitch {
                    step: Step::C,
                    octave: 4,
                    alter: 0,
                    microtone_cents: 0,
                },
                Duration::Quarter,
            ),
        ];

        let mut app = AppScore::new_with_score(score);
        let addr = |note: usize| NoteAddr {
            part: 0,
            staff: 0,
            measure: 0,
            voice: 0,
            note,
        };
        app.beam_notes_together(&[addr(0), addr(1), addr(2)]).unwrap();
        app.beam_notes_together(&[addr(3), addr(4), addr(5)]).unwrap();

        let voice = &app.score().parts[0].staves[0].measures[0].voices[0];
        assert_eq!(voice[0].beam, BeamState::Begin);
        assert_eq!(voice[1].beam, BeamState::Continue);
        assert_eq!(voice[2].beam, BeamState::End);
        assert_eq!(voice[3].beam, BeamState::Begin);
        assert_eq!(voice[4].beam, BeamState::Continue);
        assert_eq!(voice[5].beam, BeamState::End);

        let config = default_sheet_config();
        let layout = compute_layout_for_score(
            app.score(),
            &LayoutConfig {
                measures_per_row: config.measures_per_system,
                ..Default::default()
            },
        );
        let svg = render_svg_with_layout_config(app.score(), &layout, &config).unwrap();
        assert_eq!(svg.matches("class=\"acorde-beam\"").count(), 2);
    }
}
