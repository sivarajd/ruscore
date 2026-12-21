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

/// Returns a `svg2pdf::usvg::Options` configured with a cached `fontdb` containing
/// the embedded `Leland` SMuFL font (plus system fonts) for built-in vector PDF export.
pub fn pdf_usvg_options() -> svg2pdf::usvg::Options<'static> {
    static PDF_FONTDB: OnceLock<Arc<svg2pdf::usvg::fontdb::Database>> = OnceLock::new();
    let db = PDF_FONTDB.get_or_init(|| {
        let mut db = svg2pdf::usvg::fontdb::Database::new();
        db.load_system_fonts();
        db.load_font_data(LELAND_OTF.to_vec());
        db.load_font_data(LELAND_TEXT_OTF.to_vec());
        Arc::new(db)
    });
    svg2pdf::usvg::Options {
        fontdb: Arc::clone(db),
        ..Default::default()
    }
}

/// Export `score` directly to a standalone multi-page A4 vector PDF using `svg2pdf` +
/// `pdf-writer` and the embedded `Leland` SMuFL font.
#[allow(dead_code)]
pub fn export_score_pdf(
    score: &ruscore_core::Score,
    path: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    export_score_pdf_with_bars(score, path, 4)
}

/// Export `score` to a multi-page A4 vector PDF with an explicit `bars_per_line` layout setting.
pub fn export_score_pdf_with_bars(
    score: &ruscore_core::Score,
    path: &std::path::Path,
    bars_per_line: usize,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
    use ruscore_layout::LayoutConfig;
    use ruscore_render::{
        compute_layout_for_score, render_svg_with_layout_config, sheet_config_with_bars,
    };
    use std::collections::HashMap;

    const A4_W: f32 = 595.28;
    const A4_H: f32 = 841.89;
    const MARGIN_X: f32 = 36.0;
    const MARGIN_TOP: f32 = 36.0;
    const MARGIN_BOTTOM: f32 = 44.0;
    let print_w = A4_W - 2.0 * MARGIN_X;
    let print_h = A4_H - MARGIN_TOP - MARGIN_BOTTOM;

    let config = sheet_config_with_bars(bars_per_line);
    let layout = compute_layout_for_score(
        score,
        &LayoutConfig {
            measures_per_row: config.measures_per_system,
            ..Default::default()
        },
    );
    let svg = render_svg_with_layout_config(score, &layout, &config)?;
    let opts = pdf_usvg_options();
    let tree = svg2pdf::usvg::Tree::from_str(&svg, &opts)?;
    let svg_size = tree.size();
    let svg_w = svg_size.width().max(1.0);
    let svg_h = svg_size.height().max(1.0);

    let scale = print_w / svg_w;
    let page_svg_h = print_h / scale;

    let mut pdf = Pdf::new();
    let mut alloc = Ref::new(1);
    let catalog_id = alloc.bump();
    let page_tree_id = alloc.bump();
    let info_id = alloc.bump();
    let font_id = alloc.bump();

    // Base14 Helvetica font for page-number footers (zero extra embedding size).
    pdf.type1_font(font_id).base_font(Name(b"Helvetica"));

    // PDF Document Info metadata dictionary (pdf-writer encodes Unicode TextStr as UTF-16BE).
    let meta = &score.metadata;
    {
        let mut info = pdf.document_info(info_id);
        if !meta.title.trim().is_empty() {
            info.title(TextStr(meta.title.trim()));
        }
        if !meta.composer.trim().is_empty() {
            info.author(TextStr(meta.composer.trim()));
        }
        if !meta.print_subtitle.trim().is_empty() {
            info.subject(TextStr(meta.print_subtitle.trim()));
        }
        info.creator(TextStr("RuScore"));
        info.producer(TextStr("RuScore (svg2pdf)"));
    }

    // Build optional Page 1 vector metadata header (supports full Unicode / Indic shaping).
    let has_header = !meta.title.trim().is_empty()
        || !meta.print_subtitle.trim().is_empty()
        || !meta.composer.trim().is_empty()
        || !meta.lyricist.trim().is_empty();
    let header_h = if has_header { 68.0_f32 } else { 0.0_f32 };
    let copyright_h = if !meta.copyright.trim().is_empty() {
        16.0_f32
    } else {
        0.0_f32
    };
    let page1_print_h = (print_h - header_h - copyright_h).max(120.0);
    let first_page_svg_h = page1_print_h / scale;

    let header_xobj_id = if has_header {
        let header_svg = build_pdf_header_svg(meta, print_w, header_h);
        let header_tree = svg2pdf::usvg::Tree::from_str(&header_svg, &opts)?;
        let (chunk, x_ref) =
            svg2pdf::to_chunk(&header_tree, svg2pdf::ConversionOptions::default())
                .map_err(|e| format!("PDF header conversion failed: {e}"))?;
        let mut map = HashMap::new();
        let renumbered = chunk.renumber(|old| *map.entry(old).or_insert_with(|| alloc.bump()));
        let id = map[&x_ref];
        pdf.extend(&renumbered);
        Some(id)
    } else {
        None
    };

    let copyright_xobj_id = if copyright_h > 0.0 {
        let c_svg = build_pdf_copyright_svg(&meta.copyright, print_w, copyright_h);
        let c_tree = svg2pdf::usvg::Tree::from_str(&c_svg, &opts)?;
        let (chunk, x_ref) = svg2pdf::to_chunk(&c_tree, svg2pdf::ConversionOptions::default())
            .map_err(|e| format!("PDF copyright conversion failed: {e}"))?;
        let mut map = HashMap::new();
        let renumbered = chunk.renumber(|old| *map.entry(old).or_insert_with(|| alloc.bump()));
        let id = map[&x_ref];
        pdf.extend(&renumbered);
        Some(id)
    } else {
        None
    };

    // Compute vertical page slices (page 1 is shorter if header/copyright are present).
    let mut slices: Vec<(f32, f32, f32, f32)> = Vec::new(); // (y0, slice_h, area_top_y, area_h)
    let mut y0 = 0.0_f32;
    let first_slice = (svg_h - y0).min(first_page_svg_h).max(1.0);
    slices.push((y0, first_slice, A4_H - MARGIN_TOP - header_h, page1_print_h));
    y0 += first_slice;
    while y0 < svg_h - 0.5 {
        let slice_h = (svg_h - y0).min(page_svg_h).max(1.0);
        slices.push((y0, slice_h, A4_H - MARGIN_TOP, print_h));
        y0 += slice_h;
    }
    let page_count = slices.len();

    let mut page_ids = Vec::with_capacity(page_count);
    for (page_idx, (slice_y0, slice_h, area_top_y, area_h)) in slices.into_iter().enumerate() {
        let page_svg = slice_svg_viewbox(&svg, svg_w, slice_y0, slice_h);
        let page_tree = svg2pdf::usvg::Tree::from_str(&page_svg, &opts)?;
        let (chunk, x_ref) = svg2pdf::to_chunk(&page_tree, svg2pdf::ConversionOptions::default())
            .map_err(|e| format!("PDF conversion failed: {e}"))?;

        let mut map = HashMap::new();
        let renumbered = chunk.renumber(|old| *map.entry(old).or_insert_with(|| alloc.bump()));
        let xobj_id = map[&x_ref];
        pdf.extend(&renumbered);

        let content_id = alloc.bump();
        let page_id = alloc.bump();
        page_ids.push(page_id);

        let draw_h = slice_h * scale;
        let draw_y = area_top_y - draw_h;

        let mut content = Content::new();
        if page_idx == 0 {
            if header_xobj_id.is_some() {
                content.save_state();
                content.transform([print_w, 0.0, 0.0, header_h, MARGIN_X, A4_H - MARGIN_TOP - header_h]);
                content.x_object(Name(b"H"));
                content.restore_state();
            }
            if copyright_xobj_id.is_some() {
                content.save_state();
                content.transform([print_w, 0.0, 0.0, copyright_h, MARGIN_X, MARGIN_BOTTOM]);
                content.x_object(Name(b"C"));
                content.restore_state();
            }
        }
        content.save_state();
        // Clip to the printable content area and place the vector Form XObject.
        content.rect(MARGIN_X, area_top_y - area_h, print_w, area_h);
        content.clip_nonzero();
        content.end_path();
        content.transform([print_w, 0.0, 0.0, draw_h, MARGIN_X, draw_y]);
        content.x_object(Name(b"S"));
        content.restore_state();

        if page_count > 1 {
            let footer = format!("{} / {}", page_idx + 1, page_count);
            content.begin_text();
            content.set_font(Name(b"F1"), 9.0);
            content.next_line(A4_W * 0.5 - 12.0, 20.0);
            content.show(Str(footer.as_bytes()));
            content.end_text();
        }
        pdf.stream(content_id, &content.finish());

        let mut page = pdf.page(page_id);
        page.media_box(Rect::new(0.0, 0.0, A4_W, A4_H));
        page.parent(page_tree_id);
        page.contents(content_id);
        let mut resources = page.resources();
        let mut xobjs = resources.x_objects();
        xobjs.pair(Name(b"S"), xobj_id);
        if page_idx == 0 {
            if let Some(hid) = header_xobj_id {
                xobjs.pair(Name(b"H"), hid);
            }
            if let Some(cid) = copyright_xobj_id {
                xobjs.pair(Name(b"C"), cid);
            }
        }
        xobjs.finish();
        resources.fonts().pair(Name(b"F1"), font_id);
        resources.finish();
        page.finish();
    }

    pdf.pages(page_tree_id)
        .kids(page_ids)
        .count(page_count as i32);
    pdf.catalog(catalog_id).pages(page_tree_id);

    std::fs::write(path, pdf.finish())?;
    Ok(())
}

fn escape_xml_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn build_pdf_header_svg(meta: &ruscore_core::ScoreMetadata, w: f32, h: f32) -> String {
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w:.2}" height="{h:.2}" viewBox="0 0 {w:.2} {h:.2}">"#
    );
    let cx = w * 0.5;
    if !meta.title.trim().is_empty() {
        let ff = ruscore_render::unicode_font_family_for(&meta.title).unwrap_or("serif");
        svg.push_str(&format!(
            r#"<text x="{cx:.2}" y="22" text-anchor="middle" font-family="{ff}" font-size="20" font-weight="bold" fill="black">{}</text>"#,
            escape_xml_text(meta.title.trim())
        ));
    }
    if !meta.print_subtitle.trim().is_empty() {
        let ff = ruscore_render::unicode_font_family_for(&meta.print_subtitle).unwrap_or("serif");
        svg.push_str(&format!(
            r##"<text x="{cx:.2}" y="38" text-anchor="middle" font-family="{ff}" font-size="11.5" fill="#333333">{}</text>"##,
            escape_xml_text(meta.print_subtitle.trim())
        ));
    }
    if !meta.lyricist.trim().is_empty() {
        let ff = ruscore_render::unicode_font_family_for(&meta.lyricist).unwrap_or("serif");
        svg.push_str(&format!(
            r##"<text x="0" y="58" text-anchor="start" font-family="{ff}" font-size="10.5" fill="#222222">{}</text>"##,
            escape_xml_text(meta.lyricist.trim())
        ));
    }
    if !meta.composer.trim().is_empty() {
        let ff = ruscore_render::unicode_font_family_for(&meta.composer).unwrap_or("serif");
        svg.push_str(&format!(
            r##"<text x="{w:.2}" y="58" text-anchor="end" font-family="{ff}" font-size="10.5" fill="#222222">{}</text>"##,
            escape_xml_text(meta.composer.trim())
        ));
    }
    svg.push_str("</svg>");
    ruscore_render::apply_unicode_text_fonts(&svg)
}

fn build_pdf_copyright_svg(copyright: &str, w: f32, h: f32) -> String {
    let ff = ruscore_render::unicode_font_family_for(copyright).unwrap_or("serif");
    let raw = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w:.2}" height="{h:.2}" viewBox="0 0 {w:.2} {h:.2}"><text x="{cx:.2}" y="11" text-anchor="middle" font-family="{ff}" font-size="8.5" fill="#444444">{}</text></svg>"##,
        escape_xml_text(copyright.trim()),
        cx = w * 0.5
    );
    ruscore_render::apply_unicode_text_fonts(&raw)
}

/// Rewrite the root `<svg>` tag's `width`, `height`, and `viewBox` to select a vertical page slice.
fn slice_svg_viewbox(svg: &str, width: f32, y0: f32, height: f32) -> String {
    let Some(start) = svg.find("<svg") else {
        return svg.to_string();
    };
    let Some(rel_end) = svg[start..].find('>') else {
        return svg.to_string();
    };
    let end = start + rel_end;
    let open_tag = &svg[start..end];
    let mut new_tag = String::from("<svg xmlns=\"http://www.w3.org/2000/svg\"");
    new_tag.push_str(&format!(
        " width=\"{width:.2}\" height=\"{height:.2}\" viewBox=\"0 {y0:.2} {width:.2} {height:.2}\""
    ));
    let _ = open_tag;
    format!("{}{}{}", &svg[..start], new_tag, &svg[end..])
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

    #[test]
    fn built_in_pdf_export_writes_valid_vector_pdf() {
        let score = Score::new("PDF Test", 120, 4, 4, 0, 4);
        let path = std::env::temp_dir().join("ruscore_unit_test_export.pdf");
        export_score_pdf(&score, &path).expect("PDF export should succeed");
        let bytes = std::fs::read(&path).expect("PDF file should exist");
        let _ = std::fs::remove_file(&path);
        assert!(bytes.starts_with(b"%PDF-"), "expected valid PDF header");
        assert!(bytes.len() > 500, "expected non-trivial PDF output");
        assert!(
            bytes.windows(6).any(|w| w == b"/Title"),
            "expected PDF /Title metadata entry"
        );
    }

    #[test]
    fn tamil_lyric_uses_indic_font_family() {
        let mut score = Score::new("கோடை", 120, 4, 4, 0, 1);
        let mut note = ruscore_core::Note::new(
            ruscore_core::Pitch::new(ruscore_core::Step::C, 4),
            ruscore_core::Duration::Quarter,
        );
        note.lyric = Some(ruscore_core::Lyric {
            placement_above: None,
            text: "தென்றல்".to_string(),
            syllabic: "single".to_string(),
            extend: false,
        });
        score.parts[0].staves[0].measures[0].voices[0] = vec![note];

        let config = default_sheet_config();
        let layout = compute_layout_for_score(
            &score,
            &LayoutConfig {
                measures_per_row: config.measures_per_system,
                ..Default::default()
            },
        );
        let svg = render_svg_with_layout_config(&score, &layout, &config).unwrap();
        assert!(
            svg.contains(r#"<path class="acorde-lyric""#) || svg.contains("Nirmala UI"),
            "expected Indic lyric shaped to vector path or using Indic-capable font-family"
        );
    }
}
