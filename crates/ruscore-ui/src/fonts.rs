use ruscore_core::paper::Paper;
use std::sync::{Arc, OnceLock};

/// MuseScore 4's Leland SMuFL engraving font (SIL Open Font License 1.1).
pub const LELAND_OTF: &[u8] = include_bytes!("../assets/fonts/Leland.otf");

/// Companion text-metrics variant of Leland for inline UI buttons and labels (SIL OFL 1.1).
pub const LELAND_TEXT_OTF: &[u8] = include_bytes!("../assets/fonts/LelandText.otf");

/// egui font family name for SMuFL music notation glyphs.
pub const MUSIC_FONT_FAMILY: &str = "music";

/// egui font family for symbols drawn as they look in the score (palettes).
pub const SCORE_FONT_FAMILY: &str = "score";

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

    // Leland itself, for symbols shown large: LelandText draws accidentals small, to sit in text.
    fonts.families.insert(
        egui::FontFamily::Name(SCORE_FONT_FAMILY.into()),
        vec!["Leland".to_owned(), "LelandText".to_owned()],
    );

    // Also append LelandText as fallback on proportional UI text so inline glyphs work.
    if let Some(prop) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        prop.push("LelandText".to_owned());
    }

    ctx.set_fonts(fonts);
}

/// Let the score measure words in the fonts of this computer.
pub fn share_fonts() {
    ruscore_render::set_font_source(|name| {
        use resvg::usvg::fontdb::{Family, Query};
        let db = usvg_options().fontdb;
        let id = db.query(&Query { families: &[Family::Name(name)], ..Default::default() })?;
        db.with_face_data(id, |data, face| (data.to_vec(), face))
    });
}

/// The fonts of this computer for words, in alphabetical order.
pub fn font_names() -> &'static [String] {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let db = usvg_options().fontdb;
        let names = db.faces().filter_map(|face| Some(face.families.first()?.0.clone()));
        // Hidden ones start with a dot, and a few are known not to have letters.
        let symbols = ["Leland", "Bravura", "Wingdings", "Webdings", "Symbol", "Marlett", "MDL2", "Fluent Icons", "Emoji"];
        let mut names: Vec<String> =
            names.filter(|n| !n.starts_with(['.', '@']) && !symbols.iter().any(|s| n.contains(s))).collect();
        names.sort_by_key(|name| name.to_lowercase());
        names.dedup();
        names
    })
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

/// Export `score` directly to a standalone multi-page vector PDF using `svg2pdf` +
/// `pdf-writer` and the embedded `Leland` SMuFL font.
#[allow(dead_code)]
pub fn export_score_pdf(
    score: &ruscore_core::Score,
    path: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    export_score_pdf_with_bars(score, path, None)
}

/// Export `score` to a multi-page vector PDF with this many bars on a line, or as many as fit.
pub fn export_score_pdf_with_bars(
    score: &ruscore_core::Score,
    path: &std::path::Path,
    bars_per_line: Option<usize>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    export_pages(score, None, Paper::of(score), path, bars_per_line)
}

/// Export the music of one instrument the same way, with its name on the first page.
pub fn export_part_pdf(
    score: &ruscore_core::Score,
    part: usize,
    path: &std::path::Path,
    bars_per_line: Option<usize>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let music = ruscore_core::player_parts::printed_part(score, part).ok_or("There is no such instrument")?;
    let player = ruscore_core::player_parts::player_name(score, part);
    export_pages(&music, Some(&player), Paper::of(score).for_part(), path, bars_per_line)
}

fn export_pages(
    score: &ruscore_core::Score,
    player: Option<&str>,
    paper: Paper,
    path: &std::path::Path,
    bars_per_line: Option<usize>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
    use ruscore_render::{only_systems, render_svg_with_layout_config, systems, wide_sheet_layout};
    use std::collections::HashMap;

    share_fonts();
    let engraved = ruscore_core::engraved_score(score);
    let score = engraved.as_ref();

    let (print_w, print_h) = (paper.print_width(), paper.print_height());

    let engrave = |wider: f32| -> Result<_, Box<dyn std::error::Error + Send + Sync>> {
        let (layout, config) = wide_sheet_layout(score, bars_per_line, wider);
        let svg = render_svg_with_layout_config(score, &layout, &config)?;
        let (svg, _) = add_part_names(&svg, score);
        let systems = systems(&svg, config.options().staff_size);
        Ok((svg, config.options().width, systems))
    };
    let opts = pdf_usvg_options();
    // Staves of the size the score asks for need a sheet of so many staff spaces.
    let usual = wide_sheet_layout(score, bars_per_line, 1.0).1;
    let wanted = |space: f32| print_w / space / (usual.options().width / usual.options().staff_size);
    let wider = paper.space.map_or(1.0, wanted).clamp(0.3, 4.0);
    let (mut svg, width, mut systems) = engrave(wider)?;
    // The staves of a big score only fit on the paper if they are small. Lines as wide as that
    // leaves room for fill the page, and hold more bars.
    let tallest = systems.iter().map(|s| s.bottom - s.top).fold(0.0, f32::max);
    let sheet = width * print_h / print_w;
    if tallest > sheet {
        (svg, _, systems) = engrave((wider * tallest / sheet).min(wider.max(4.0)))?;
    }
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
        let names = [ruscore_core::page_title(meta), player.unwrap_or("")];
        let title = names.into_iter().filter(|n| !n.is_empty()).collect::<Vec<_>>().join(" - ");
        if !title.is_empty() {
            info.title(TextStr(&title));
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

    // Room for the titles and the copyright line of the first page.
    let header_h = title_block_height(meta, player);
    let has_header = header_h > 0.0;
    let copyright_h = copyright_height(meta);
    let page1_print_h = (print_h - header_h - copyright_h).max(120.0);
    let first_page_svg_h = page1_print_h / scale;

    // Whole systems on every page (page 1 is shorter if header/copyright are present).
    let breaks = |measure: usize| {
        let staves = score.parts.iter().flat_map(|p| &p.staves);
        staves.filter_map(|s| s.measures.get(measure)).any(|m| m.page_break)
    };
    let lines: Vec<(f32, f32, bool)> = systems
        .iter()
        .map(|s| (s.top, s.bottom, s.measures.iter().any(|m| breaks(*m))))
        .collect();
    let mut slices = page_slices(&lines, first_page_svg_h, page_svg_h);
    if slices.is_empty() {
        slices.push((0..0, 0.0, svg_h));
    }
    let page_count = slices.len();

    // All drawings are converted together, so that they share their fonts.
    let mut drawings: Vec<String> =
        slices.iter().map(|(keep, ..)| only_systems(&svg, keep.clone())).collect();
    if has_header {
        drawings.push(wrap_svg(&title_block_elements(meta, player, print_w), print_w, header_h));
    }
    if copyright_h > 0.0 {
        drawings.push(wrap_svg(&copyright_element(meta, print_w), print_w, copyright_h));
    }
    let (chunk, forms) = to_forms(&drawings, &opts)?;
    let mut map = HashMap::new();
    let chunk = chunk.renumber(|old| *map.entry(old).or_insert_with(|| alloc.bump()));
    pdf.extend(&chunk);
    let mut forms = forms.iter().map(|form| map[form]);
    let page_forms: Vec<Ref> = forms.by_ref().take(page_count).collect();
    let header_form = if has_header { forms.next() } else { None };
    let copyright_form = forms.next();

    let mut page_ids = Vec::with_capacity(page_count);
    for (page_idx, (_, slice_y0, slice_h)) in slices.into_iter().enumerate() {
        let (area_top_y, area_h) = if page_idx == 0 {
            (paper.height - paper.top - header_h, page1_print_h)
        } else {
            (paper.height - paper.top, print_h)
        };
        let content_id = alloc.bump();
        let page_id = alloc.bump();
        page_ids.push(page_id);

        // A system taller than the paper is made smaller rather than cut.
        let fit = (area_h / (slice_h * scale)).min(1.0);
        let (draw_w, draw_h) = (print_w * fit, slice_h * scale * fit);
        let draw_y = area_top_y - draw_h;

        let mut content = Content::new();
        if page_idx == 0 {
            if header_form.is_some() {
                content.save_state();
                content.transform([1.0, 0.0, 0.0, -1.0, paper.left, paper.height - paper.top]);
                content.x_object(Name(b"H"));
                content.restore_state();
            }
            if copyright_form.is_some() {
                content.save_state();
                content.transform([1.0, 0.0, 0.0, -1.0, paper.left, paper.bottom + copyright_h]);
                content.x_object(Name(b"C"));
                content.restore_state();
            }
        }
        content.save_state();
        // Only the part of the drawing that is for this page. The names of the staves of other
        // pages are in it too.
        let draw_x = paper.left + (print_w - draw_w) / 2.0;
        content.rect(draw_x, draw_y, draw_w, draw_h);
        content.clip_nonzero();
        content.end_path();
        // The drawing has its y axis pointing down, and this page starts at `slice_y0` of it.
        let size = scale * fit;
        content.transform([size, 0.0, 0.0, -size, draw_x, draw_y + draw_h + slice_y0 * size]);
        content.x_object(Name(b"S"));
        content.restore_state();

        if page_count > 1 {
            let footer = format!("{} / {}", page_idx + 1, page_count);
            content.begin_text();
            content.set_font(Name(b"F1"), 9.0);
            content.next_line(paper.width * 0.5 - 12.0, 20.0);
            content.show(Str(footer.as_bytes()));
            content.end_text();
        }
        pdf.stream(content_id, &content.finish());

        let mut page = pdf.page(page_id);
        page.media_box(Rect::new(0.0, 0.0, paper.width, paper.height));
        page.parent(page_tree_id);
        page.contents(content_id);
        let mut resources = page.resources();
        let mut xobjs = resources.x_objects();
        xobjs.pair(Name(b"S"), page_forms[page_idx]);
        if page_idx == 0 {
            if let Some(hid) = header_form {
                xobjs.pair(Name(b"H"), hid);
            }
            if let Some(cid) = copyright_form {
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

    let mut bytes = pdf.finish();
    for form in page_forms.into_iter().chain(header_form).chain(copyright_form) {
        make_opaque(&mut bytes, form);
    }
    std::fs::write(path, bytes)?;
    Ok(())
}

/// Blank out the transparency group that the converter gives a form. Nothing here is see-through,
/// and thin lines look different in one. Some printers also print it as a picture.
fn make_opaque(pdf: &mut [u8], form: pdf_writer::Ref) {
    let Some(start) = find_in(pdf, 0, &format!("\n{} 0 obj\n", form.get())) else { return };
    let end = find_in(pdf, start, "stream").unwrap_or(pdf.len());
    let Some(group) = find_in(pdf, start, "/Group <<").filter(|at| *at < end) else { return };
    let Some(close) = find_in(pdf, group, ">>").filter(|at| *at < end) else { return };
    // The same length, as the file lists where every object is.
    pdf[group..close + 2].fill(b' ');
}

/// Where `what` next is in `pdf`, from `from` on.
fn find_in(pdf: &[u8], from: usize, what: &str) -> Option<usize> {
    pdf[from..].windows(what.len()).position(|w| w == what.as_bytes()).map(|at| from + at)
}

/// Turn drawings into PDF forms, in their own coordinates, that share one copy of every font.
fn to_forms(
    drawings: &[String],
    opts: &svg2pdf::usvg::Options,
) -> Result<(pdf_writer::Chunk, Vec<pdf_writer::Ref>), Box<dyn std::error::Error + Send + Sync>> {
    // The converter makes a form of every isolated group in one drawing.
    let mut all = String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="1000">"#);
    for svg in drawings {
        let inside = svg.find("<svg").and_then(|at| Some(at + svg[at..].find('>')? + 1));
        let inside = inside.zip(svg.rfind("</svg>")).and_then(|(start, end)| svg.get(start..end));
        all += r#"<g style="isolation:isolate">"#;
        all += inside.ok_or("A page has no drawing")?;
        all += "</g>";
    }
    all += "</svg>";
    let tree = svg2pdf::usvg::Tree::from_str(&all, opts)?;
    let (chunk, whole) = svg2pdf::to_chunk(&tree, svg2pdf::ConversionOptions::default())
        .map_err(|e| format!("PDF conversion failed: {e}"))?;
    let forms = forms_in(chunk.as_bytes(), whole);
    if forms.len() != drawings.len() {
        return Err(format!("PDF conversion made {} of {} drawings", forms.len(), drawings.len()).into());
    }
    Ok((chunk, forms))
}

/// The forms that the form `whole` draws, in order. It names them `xo0`, `xo1` and so on.
fn forms_in(pdf: &[u8], whole: pdf_writer::Ref) -> Vec<pdf_writer::Ref> {
    let find = |from: usize, what: &str| find_in(pdf, from, what);
    let found = || {
        let start = find(0, &format!("\n{} 0 obj\n", whole.get()))?;
        let names = find(start, "/XObject <<").filter(|at| find(start, "stream").is_none_or(|end| *at < end))?;
        let names = std::str::from_utf8(&pdf[names + "/XObject <<".len()..find(names, ">>")?]).ok()?;
        let mut forms: Vec<(usize, i32)> = Vec::new();
        for entry in names.split('/').skip(1) {
            let mut words = entry.split_whitespace();
            let name = words.next()?.trim_start_matches(|c: char| !c.is_ascii_digit());
            forms.push((name.parse().ok()?, words.next()?.parse().ok()?));
        }
        forms.sort_unstable();
        Some(forms.into_iter().map(|(_, id)| pdf_writer::Ref::new(id)).collect())
    };
    found().unwrap_or_default()
}

/// Share systems out over pages without cutting any. Each is given as its top, its bottom, and
/// whether a page break follows it. Returns the systems of every page with the top and height of
/// the part of the drawing that holds them.
fn page_slices(
    systems: &[(f32, f32, bool)],
    first_height: f32,
    height: f32,
) -> Vec<(std::ops::Range<usize>, f32, f32)> {
    let mut pages: Vec<(std::ops::Range<usize>, f32, f32)> = Vec::new();
    for (index, &(top, bottom, _)) in systems.iter().enumerate() {
        let room = if pages.len() == 1 { first_height } else { height };
        let after_break = index > 0 && systems[index - 1].2;
        match pages.last_mut() {
            Some((keep, start, tall)) if !after_break && bottom - *start <= room => {
                keep.end = index + 1;
                *tall = tall.max(bottom - *start);
            }
            // The first page keeps the space the drawing has above its first system.
            last => {
                let start = if last.is_none() { top.min(0.0) } else { top };
                pages.push((index..index + 1, start, bottom - start));
            }
        }
    }
    pages
}

fn escape_xml_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Height of the title block in points, or 0 when there is nothing to print.
fn title_block_height(meta: &ruscore_core::ScoreMetadata, player: Option<&str>) -> f32 {
    let blank = player.is_none()
        && ruscore_core::page_title(meta).is_empty()
        && [meta.display_subtitle(), &meta.composer, &meta.lyricist]
            .iter()
            .all(|t| t.trim().is_empty());
    if blank {
        0.0
    } else {
        68.0
    }
}

/// Height of the copyright line in points, or 0 without one.
fn copyright_height(meta: &ruscore_core::ScoreMetadata) -> f32 {
    if meta.copyright.trim().is_empty() {
        0.0
    } else {
        16.0
    }
}

fn text_element(text: &str, x: f32, y: f32, anchor: &str, size: f32, style: &str) -> String {
    if text.trim().is_empty() {
        return String::new();
    }
    let family = ruscore_render::unicode_font_family_for(text).unwrap_or("serif");
    format!(
        r#"<text x="{x:.2}" y="{y}" text-anchor="{anchor}" font-family="{family}" font-size="{size}" {style}>{}</text>"#,
        escape_xml_text(text.trim())
    )
}

/// Title, subtitle, credits, and the player a part is for, laid out for a page `w` points wide.
fn title_block_elements(meta: &ruscore_core::ScoreMetadata, player: Option<&str>, w: f32) -> String {
    let cx = w * 0.5;
    let credit = "fill=\"#222222\"";
    [
        text_element(
            ruscore_core::page_title(meta),
            cx,
            22.0,
            "middle",
            20.0,
            "font-weight=\"bold\" fill=\"black\"",
        ),
        text_element(meta.display_subtitle(), cx, 38.0, "middle", 11.5, "fill=\"#333333\""),
        text_element(player.unwrap_or(""), 0.0, 42.0, "start", 13.0, "fill=\"black\""),
        text_element(&meta.lyricist, 0.0, 58.0, "start", 10.5, credit),
        text_element(&meta.composer, w, 58.0, "end", 10.5, credit),
    ]
    .concat()
}

fn copyright_element(meta: &ruscore_core::ScoreMetadata, w: f32) -> String {
    text_element(&meta.copyright, w * 0.5, 11.0, "middle", 8.5, "fill=\"#444444\"")
}

fn wrap_svg(body: &str, w: f32, h: f32) -> String {
    ruscore_render::apply_unicode_text_fonts(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w:.2}" height="{h:.2}" viewBox="0 0 {w:.2} {h:.2}">{body}</svg>"#
    ))
}

/// The title and credits above a page of music, and the copyright below it.
pub struct TitleBlock {
    /// Drawing `width` wide and `music_top` high, with nothing below that.
    pub title: String,
    /// The height of the title, which is also where the music starts.
    pub music_top: f32,
    pub copyright: String,
    pub copyright_height: f32,
}

/// The title, credits, and copyright of the PDF's first page for a score `width` wide on screen.
pub fn title_block(width: f32, meta: &ruscore_core::ScoreMetadata, player: Option<&str>) -> TitleBlock {
    /// Printable width of an A4 page, so screen and PDF proportions match.
    const PAGE_W: f32 = 523.28;
    let scale = width / PAGE_W;
    // Keep credits clear of the page edge; the PDF has real margins for this.
    let inset = 12.0;
    let drawing = |height: f32, body: String| {
        let x = inset * scale;
        wrap_svg(&format!(r#"<g transform="translate({x:.2} 0) scale({scale:.4})">{body}</g>"#), width, height)
    };
    let (music_top, copyright_height) = (title_block_height(meta, player) * scale, copyright_height(meta) * scale);
    TitleBlock {
        title: drawing(music_top, title_block_elements(meta, player, PAGE_W - 2.0 * inset)),
        music_top,
        copyright: drawing(copyright_height, copyright_element(meta, PAGE_W - 2.0 * inset)),
        copyright_height,
    }
}

/// Letters of the instrument names, and the clear space between a name and the braces, which
/// start at the old left edge.
const NAME_SIZE: f32 = 14.0;
const NAME_GAP: f32 = 4.0;

/// The name of a part on the first system, or on the others, unless it is hidden or has no staves.
fn name_of(part: &ruscore_core::Part, first: bool) -> Option<Vec<String>> {
    let (name, hidden) = if first {
        (&part.name, part.name_hidden)
    } else {
        (&part.short_name, part.short_name_hidden)
    };
    let shown = !hidden && !name.trim().is_empty() && part.staves.iter().any(|s| s.presentation.visible);
    shown.then(|| wrap_name(name.trim()))
}

/// Room for the instrument names left of the staves of a score on so many `systems`, or 0 for
/// a single instrument.
pub fn names_width(score: &ruscore_core::Score, systems: usize) -> f32 {
    if score.parts.len() < 2 {
        return 0.0;
    }
    let names = [true, false].into_iter().take(systems);
    let names = names.flat_map(|first| score.parts.iter().filter_map(move |part| name_of(part, first)));
    match names.flatten().map(|line| line.chars().count()).max() {
        Some(widest) => widest as f32 * NAME_SIZE * 0.52 + 2.0 * NAME_GAP,
        None => 0.0,
    }
}

/// Top and bottom of every staff drawn in `svg`.
fn staff_spans(svg: &str) -> Vec<(f32, f32)> {
    const STAFF: &str = r#"<g class="acorde-staff">"#;
    let staves = svg.split(STAFF).skip(1).filter_map(|staff| {
        let lines = &staff[..staff.find("</g>")?];
        let ys = lines.split("y1=\"").skip(1);
        let ys: Vec<f32> = ys.filter_map(|y| y.split('"').next()?.parse().ok()).collect();
        let low = ys.iter().copied().fold(f32::INFINITY, f32::min);
        let high = ys.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        low.is_finite().then_some((low, high))
    });
    staves.collect()
}

fn shown_staves(part: &ruscore_core::Part) -> usize {
    part.staves.iter().filter(|s| s.presentation.visible).count()
}

/// The instrument names of the system `svg`, in room `width` wide: full names on the first
/// system, abbreviations on the others.
pub fn part_names(svg: &str, score: &ruscore_core::Score, first: bool, width: f32) -> String {
    names_beside(&staff_spans(svg), score, first, width)
}

fn names_beside(staves: &[(f32, f32)], score: &ruscore_core::Score, first: bool, width: f32) -> String {
    const LINE: f32 = 15.0;
    let mut names = String::new();
    if staves.len() != score.parts.iter().map(shown_staves).sum::<usize>() {
        return names; // Some are left out, and it cannot be told which.
    }
    let mut rest = staves;
    for part in &score.parts {
        let own;
        (own, rest) = rest.split_at(shown_staves(part));
        let (Some((top, _)), Some((_, bottom)), Some(lines)) = (own.first(), own.last(), name_of(part, first)) else {
            continue;
        };
        let top_line = (top + bottom) / 2.0 + NAME_SIZE * 0.33 - (lines.len() - 1) as f32 * LINE / 2.0;
        for (i, line) in lines.iter().enumerate() {
            let y = top_line + i as f32 * LINE;
            names.push_str(&text_element(line, width - NAME_GAP, y, "end", NAME_SIZE, "fill=\"black\""));
        }
    }
    ruscore_render::apply_unicode_text_fonts(&names)
}

/// Print instrument names left of the staves of a whole page. Returns the new SVG and how far
/// the music moved right, which is 0 for a single instrument.
pub fn add_part_names(svg: &str, score: &ruscore_core::Score) -> (String, f32) {
    let same = || (svg.to_string(), 0.0);
    let (Some(root), Some(end)) = (svg.find("<svg"), svg.rfind("</svg>")) else {
        return same();
    };
    let Some(open) = svg[root..].find('>').map(|i| root + i + 1) else {
        return same();
    };
    let staves = staff_spans(svg);
    let in_system: usize = score.parts.iter().map(shown_staves).sum();
    if in_system == 0 || !staves.len().is_multiple_of(in_system) {
        return same();
    }
    let shift = names_width(score, staves.len() / in_system);
    let size = |attr: &str| -> Option<f32> {
        let tag = &svg[root..open];
        let value = tag.split(&format!(" {attr}=\"")).nth(1)?;
        value.split('"').next()?.parse().ok()
    };
    let (Some(width), Some(height), true) = (size("width"), size("height"), shift > 0.0) else {
        return same();
    };
    let systems = staves.chunks(in_system).enumerate();
    let names: String = systems.map(|(i, staves)| names_beside(staves, score, i == 0, shift)).collect();
    let page = format!(
        r#"{}<g transform="translate({shift:.2} 0)">{}</g>{names}</svg>"#,
        &svg[..open],
        ruscore_render::without_part_labels(&svg[open..end]),
    );
    (slice_svg_viewbox(&page, width + shift, 0.0, height), shift)
}

/// Split a long name into two lines at the space nearest its middle.
fn wrap_name(name: &str) -> Vec<String> {
    let count = name.chars().count();
    let middle = name.len() / 2;
    match name.match_indices(' ').map(|(i, _)| i).min_by_key(|i| i.abs_diff(middle)) {
        Some(i) if count > 12 => vec![name[..i].to_string(), name[i + 1..].to_string()],
        _ => vec![name.to_string()],
    }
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

/// `text` with flat and sharp signs the interface font can show. Its own font has neither, so
/// they would appear as empty boxes; the music font added as its fallback has both.
pub fn ui_text(text: &str) -> String {
    text.replace('♭', smufl::FLAT).replace('♯', smufl::SHARP)
}

/// Returns an `egui::FontId` for rendering SMuFL music glyphs at `size` pt.
/// SMuFL time-signature digit text (`timeSig0`..`timeSig9`) for a number, e.g. `12`.
pub fn time_sig_text(n: u32) -> String {
    const DIGITS: [char; 10] = [
        '\u{E080}', '\u{E081}', '\u{E082}', '\u{E083}', '\u{E084}',
        '\u{E085}', '\u{E086}', '\u{E087}', '\u{E088}', '\u{E089}',
    ];
    n.to_string()
        .chars()
        .filter_map(|c| c.to_digit(10))
        .map(|d| DIGITS[d as usize])
        .collect()
}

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
    pub const NOTEHEAD_X: &str = "\u{E0A9}";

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
    fn pdf_pages_hold_whole_systems() {
        let lines = |n: usize| -> Vec<(f32, f32, bool)> {
            (0..n).map(|i| (i as f32 * 100.0 + 10.0, i as f32 * 100.0 + 90.0, false)).collect()
        };
        assert_eq!(page_slices(&lines(5), 200.0, 290.0), [(0..2, 0.0, 190.0), (2..5, 210.0, 280.0)]);
        let mut broken = lines(3);
        broken[0].2 = true;
        assert_eq!(page_slices(&broken, 500.0, 500.0), [(0..1, 0.0, 90.0), (1..3, 110.0, 180.0)]);
        // One too tall for the paper still gets its page.
        assert_eq!(page_slices(&lines(2), 50.0, 50.0), [(0..1, 0.0, 90.0), (1..2, 110.0, 80.0)]);
        assert!(page_slices(&[], 50.0, 50.0).is_empty());

        let pages = |score: &Score| {
            let path = std::env::temp_dir().join(format!("ruscore-pages-{}.pdf", std::process::id()));
            export_score_pdf(score, &path).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            std::fs::remove_file(&path).ok();
            String::from_utf8_lossy(&bytes).matches("/MediaBox").count()
        };
        let mut score = Score::new("Pages", 120, 4, 4, 0, 8);
        assert_eq!(pages(&score), 1);
        score.parts[0].staves[0].measures[3].page_break = true;
        assert_eq!(pages(&score), 2);
    }

    #[test]
    fn pages_of_a_pdf_share_their_fonts() {
        let path = std::env::temp_dir().join(format!("ruscore_fonts_{}.pdf", std::process::id()));
        let mut score = Score::new("Song", 120, 4, 4, 0, 40);
        score.metadata.composer = "A. Composer".into();
        score.metadata.copyright = "Public domain".into();
        for bar in (3..39).step_by(4) {
            score.parts[0].staves[0].measures[bar].page_break = true;
        }
        export_score_pdf(&score, &path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).ok();
        let text = String::from_utf8_lossy(&bytes);
        assert_eq!(text.matches("/MediaBox").count(), 10);
        // Nothing is see-through, and a page only shows the height of its own line of music.
        assert!(!text.contains("/Transparency"));
        let clips: Vec<f32> = text
            .split(" re\nW\nn")
            .filter_map(|t| t.rsplit(char::is_whitespace).next()?.parse().ok())
            .collect();
        assert_eq!(clips.len(), 10, "{clips:?}");
        assert!(clips.iter().all(|height| *height < 300.0), "{clips:?}");
        let mut fonts: Vec<&str> =
            text.split("/FontName /").skip(1).filter_map(|t| t.split_whitespace().next()?.split('+').nth(1)).collect();
        let count = fonts.len();
        fonts.sort_unstable();
        fonts.dedup();
        assert!(count > 0 && fonts.len() == count, "{fonts:?} in {count}");
        // Ten pages, the titles and the copyright line, each its own drawing.
        let mut drawn: Vec<&str> = Vec::new();
        for name in ["/S ", "/H ", "/C "] {
            let places = text.split(name).skip(1).map(|t| t.split(" 0 R").next().unwrap());
            drawn.extend(places.filter(|t| t.parse::<u32>().is_ok()));
        }
        assert_eq!(drawn.len(), 12);
        drawn.sort_unstable();
        drawn.dedup();
        assert_eq!(drawn.len(), 12);
    }

    #[test]
    fn every_part_gets_its_own_pdf() {
        let mut backend = crate::Backend::new();
        let setup = ruscore_core::setup::ScoreSetup {
            instruments: ruscore_core::setup::TEMPLATES[1].choices(),
            bars: 12,
            ..Default::default()
        };
        assert!(backend.new_score_from(&setup));
        let folder = std::env::temp_dir().join(format!("ruscore-parts-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let paths = backend.part_pdf_paths(&folder);
        assert_eq!(paths.len(), backend.score().parts.len());
        let before = format!("{:?}", backend.score());
        backend.export_part_pdfs_async(&folder);
        while backend.is_waiting() {
            std::thread::sleep(std::time::Duration::from_millis(20));
            backend.poll_background_tasks();
        }
        assert_eq!(format!("{:?}", backend.score()), before);
        assert_eq!(backend.status_message().map(|(_, error)| error), Some(false));
        assert!(paths.iter().all(|p| std::fs::read(p).unwrap().starts_with(b"%PDF-")));
        assert!(backend.export_pdf(&folder.join("one.pdf"), Some(0)).is_ok());
        assert!(backend.export_pdf(&folder.join("none.pdf"), Some(paths.len())).is_err());
        std::fs::remove_dir_all(&folder).ok();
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

    #[test]
    fn part_names_are_printed_beside_scores_with_several_instruments() {
        use ruscore_core::setup::{ScoreSetup, TEMPLATES};
        let config = default_sheet_config();
        let render = |score: &Score| {
            let layout = compute_layout_for_score(score, &LayoutConfig::default());
            render_svg_with_layout_config(score, &layout, &config).unwrap()
        };
        let solo = ScoreSetup::default().build().unwrap();
        let svg = render(&solo);
        assert_eq!(add_part_names(&svg, &solo), (svg, 0.0));

        let combo = TEMPLATES.iter().find(|t| t.name == "Jazz Combo").unwrap();
        let score = ScoreSetup {
            instruments: combo.choices(),
            bars: 8,
            ..Default::default()
        }
        .build()
        .unwrap();
        let svg = render(&score);
        let systems = svg.matches(r#"<g class="acorde-staff">"#).count() / 6;
        assert!(systems > 1);
        let (named, shift) = add_part_names(&svg, &score);
        assert!(shift > 20.0 && shift < 150.0, "{shift}");
        assert_eq!(named.matches(">Piano<").count(), 1);
        assert_eq!(named.matches(">Pno.<").count(), systems - 1);
        let tree = resvg::usvg::Tree::from_str(&named, &usvg_options()).unwrap();
        let plain = resvg::usvg::Tree::from_str(&svg, &usvg_options()).unwrap();
        assert!((tree.size().width() - plain.size().width() - shift).abs() < 0.1);
        assert_eq!(wrap_name("Baritone Saxophone"), ["Baritone", "Saxophone"]);
        assert_eq!(wrap_name("Violin 1"), ["Violin 1"]);
    }

    #[test]
    fn title_block_and_tempo_are_drawn_above_the_music() {
        let mut score = Score::new("Song & Dance", 96, 4, 4, 0, 4);
        score.metadata.composer = "A. Composer".into();
        score.metadata.copyright = "Public domain".into();
        let engraved = ruscore_core::engraved_score(&score);
        let config = default_sheet_config();
        let layout = compute_layout_for_score(&engraved, &LayoutConfig::default());
        let svg = render_svg_with_layout_config(&engraved, &layout, &config).unwrap();
        assert!(svg.contains("96"), "tempo mark missing");

        let page = title_block(1000.0, &score.metadata, None);
        assert!(page.music_top > 100.0 && page.copyright_height > 0.0);
        for text in ["Song &amp; Dance", "A. Composer"] {
            assert!(page.title.contains(text), "{text}");
        }
        assert!(page.copyright.contains("Public domain"));
        let tree = resvg::usvg::Tree::from_str(&page.title, &usvg_options()).unwrap();
        assert!((tree.size().height() - page.music_top).abs() < 0.1);

        score.metadata = Default::default();
        score.metadata.title.clear();
        let bare = title_block(1000.0, &score.metadata, None);
        assert_eq!((bare.music_top, bare.copyright_height), (0.0, 0.0));
        let part = title_block(1000.0, &score.metadata, Some("Violin 1"));
        assert!(part.music_top > 100.0 && part.title.contains(">Violin 1<"));
    }
}
