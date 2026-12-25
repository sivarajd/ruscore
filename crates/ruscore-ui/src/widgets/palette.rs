use crate::widgets::controls::selected;
use crate::icons::{icon_button, icon_text_button, Icon};
use crate::{Backend, Theme};
use super::palette_catalog::{Action, Art, Item, Section, Target, SECTIONS};
use super::sidebar::{fit_glyph, grid_cell, key_letter, section, stacked_numerals, TIME_SIZE};
use ruscore_core::tempo::tempo_words_at;
use ruscore_core::{tempo_in_force, Duration, Step};

/// Actions triggered from the MuseScore-style Note Input toolbar.
#[derive(Default)]
pub struct NoteInputToolbarActions {
    pub add_note: bool,
    pub toggle_tie: bool,
    pub beam_join: bool,
    pub beam_break: bool,
    pub beam_auto: bool,
    pub delete_selected: bool,
    pub duration_changed: Option<(Duration, u8)>,
    pub toggle_insert_mode: bool,
    pub set_voice: Option<usize>,
    pub clear_voice_selection: bool,
    pub clear_voice_all: bool,
    pub hide_empty_rests: bool,
    pub toggle_filter: bool,
    pub toggle_piano: bool,
    pub toggle_mixer: bool,
    /// Where the Filter button was drawn.
    pub filter_button: Option<egui::Rect>,
    pub toggle_slur: bool,
    pub toggle_triplet: bool,
}

/// What the toolbar's panel buttons show as switched on.
#[derive(Debug, Clone, Copy, Default)]
pub struct PanelToggles {
    pub filter_open: bool,
    /// The filter leaves something out.
    pub filter_active: bool,
    pub piano_open: bool,
    pub mixer_open: bool,
}

/// MuseScore-style Note Input state + Note Input toolbar + left Palettes panel.
pub struct Palette {
    pub note_input_active: bool,
    pub insert_mode: bool,
    pub active_voice: usize,
    step: Step,
    octave: i8,
    /// -1 flat, 0 natural, 1 sharp. Without one, notes follow the key signature.
    accidental: Option<i8>,
    duration: Duration,
    dot_count: u8,
    is_rest: bool,
    /// Sections showing their less common items.
    more_open: std::collections::HashSet<&'static str>,
    /// What is typed in the Text section.
    text_entry: String,
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            note_input_active: false,
            insert_mode: false,
            active_voice: 0,
            step: Step::C,
            octave: 4,
            accidental: None,
            duration: Duration::Quarter,
            dot_count: 0,
            is_rest: false,
            more_open: std::collections::HashSet::new(),
            text_entry: String::new(),
        }
    }
}

impl Palette {
    pub fn new() -> Self {
        Self::default()
    }

    /// Top Note Input toolbar with vector-painted / Leland SMuFL glyphs,
    /// Insert/Overwrite toggle (`I`), Voice selector (`V1–V4`), and Filter toggle (`F6`).
    pub fn note_input_bar(
        &mut self,
        ui: &mut egui::Ui,
        has_selection: bool,
        panels: PanelToggles,
    ) -> NoteInputToolbarActions {
        let mut actions = NoteInputToolbarActions::default();

        ui.horizontal_wrapped(|ui| {
            Theme::flatten_buttons(ui);
            ui.spacing_mut().item_spacing.x = 4.0;

            if icon_button(
                ui,
                Icon::NoteInput,
                28.0,
                self.note_input_active,
                true,
                "Toggle Note Input mode (N)",
            )
            .clicked()
            {
                self.note_input_active = !self.note_input_active;
            }

            let ins_label = if self.insert_mode { "INS" } else { "OVR" };
            let ins_tip = if self.insert_mode {
                "Insert Mode (I): pushes downstream notes across bars with auto-ties"
            } else {
                "Overwrite Mode (I): replaces beats in place without losing later notes"
            };
            let ins_btn = egui::Button::new(ins_label).min_size(egui::vec2(38.0, 28.0));
            let ins_btn = selected(ins_btn, self.insert_mode);
            if ui.add(ins_btn).on_hover_text(ins_tip).clicked() {
                actions.toggle_insert_mode = true;
            }

            ui.separator();

            // MuseScore standard duration keys: 1=64th .. 7=Whole
            let durations = [
                (Duration::SixtyFourth, Icon::Note64th, "64th note (1)"),
                (Duration::ThirtySecond, Icon::Note32nd, "32nd note (2)"),
                (Duration::Sixteenth, Icon::Note16th, "16th note (3)"),
                (Duration::Eighth, Icon::NoteEighth, "Eighth note (4)"),
                (Duration::Quarter, Icon::NoteQuarter, "Quarter note (5)"),
                (Duration::Half, Icon::NoteHalf, "Half note (6)"),
                (Duration::Whole, Icon::NoteWhole, "Whole note (7)"),
            ];

            for (dur, icon, tip) in durations {
                let selected = self.duration == dur;
                if icon_button(ui, icon, 28.0, selected, true, tip).clicked() {
                    self.duration = dur.clone();
                    if has_selection && !self.note_input_active {
                        actions.duration_changed = Some((dur, self.dot_count));
                    }
                }
            }

            if icon_button(
                ui,
                Icon::Dot,
                28.0,
                self.dot_count > 0,
                true,
                "Augmentation dot (.)",
            )
            .clicked()
            {
                self.dot_count = if self.dot_count == 0 { 1 } else { 0 };
                if has_selection && !self.note_input_active {
                    actions.duration_changed = Some((self.duration.clone(), self.dot_count));
                }
            }

            ui.separator();

            if icon_button(
                ui,
                Icon::Rest,
                28.0,
                self.is_rest,
                true,
                "Rest mode (0)",
            )
            .clicked()
            {
                self.is_rest = !self.is_rest;
            }

            for (alt, icon, tip) in [
                (-1i8, Icon::Flat, "Flat (-)"),
                (0i8, Icon::Natural, "Natural (=)"),
                (1i8, Icon::Sharp, "Sharp (+)"),
            ] {
                if icon_button(ui, icon, 28.0, self.accidental == Some(alt), true, tip).clicked() {
                    self.toggle_accidental(alt);
                }
            }

            if icon_text_button(
                ui,
                Icon::Tie,
                "Tie",
                false,
                has_selection,
                "Toggle tie on selected note (T)",
            )
            .clicked()
                && has_selection
            {
                actions.toggle_tie = true;
            }

            ui.add_enabled_ui(has_selection, |ui| {
                if ui
                    .add(egui::Button::new("Slur").min_size(egui::vec2(38.0, 28.0)))
                    .on_hover_text("Toggle slur on selected range or next note (S)")
                    .clicked()
                {
                    actions.toggle_slur = true;
                }
                if ui
                    .add(egui::Button::new("3:2").min_size(egui::vec2(34.0, 28.0)))
                    .on_hover_text("Toggle triplet on selected note(s) (Ctrl+3)")
                    .clicked()
                {
                    actions.toggle_triplet = true;
                }
            });

            ui.add_enabled_ui(has_selection, |ui| {
                ui.menu_button("Beam", |ui| {
                    if ui
                        .button("Join selected")
                        .on_hover_text("Connect selected 8th/16th notes under one beam (e.g. CDE)")
                        .clicked()
                    {
                        actions.beam_join = true;
                        ui.close();
                    }
                    if ui
                        .button("Start new beam here")
                        .on_hover_text("Break previous beam and begin a new group at selected note")
                        .clicked()
                    {
                        actions.beam_break = true;
                        ui.close();
                    }
                    if ui
                        .button("Reset to auto")
                        .on_hover_text("Restore automatic beat-based beaming")
                        .clicked()
                    {
                        actions.beam_auto = true;
                        ui.close();
                    }
                });
            });

            if icon_text_button(
                ui,
                Icon::Delete,
                "Delete",
                false,
                has_selection,
                "Delete current note (Del) • Previous note (Backspace). In OVR: rest; in INS: remove & shift left",
            )
            .clicked()
                && has_selection
            {
                actions.delete_selected = true;
            }

            ui.separator();

            egui::ComboBox::from_id_salt("note_input_step")
                .width(42.0)
                .selected_text(format!("{}", self.step.to_char()))
                .show_ui(ui, |ui| {
                    for s in [
                        Step::C,
                        Step::D,
                        Step::E,
                        Step::F,
                        Step::G,
                        Step::A,
                        Step::B,
                    ] {
                        ui.selectable_value(&mut self.step, s.clone(), format!("{}", s.to_char()));
                    }
                });

            ui.add(
                egui::DragValue::new(&mut self.octave)
                    .range(0..=8)
                    .prefix("Oct "),
            )
            .on_hover_text("Octave (Ctrl+Up / Ctrl+Down)");

            if ui
                .button("+ Note")
                .on_hover_text("Insert note with current settings (or press A-G in Note Input mode)")
                .clicked()
            {
                actions.add_note = true;
            }

            ui.separator();

            // Voice selector (V1–V4)
            // The selected one opens a menu of what can be done with that voice.
            for v in 0..4 {
                let v_num = v + 1;
                if self.active_voice != v {
                    let btn = egui::Button::new(format!("V{v_num}")).min_size(egui::vec2(28.0, 28.0));
                    let tip = format!("Voice {v_num} (Ctrl+Alt+{v_num})");
                    if ui.add(btn).on_hover_text(tip).clicked() {
                        actions.set_voice = Some(v);
                    }
                    continue;
                }
                let arrow = egui::IdSalt::new("voice_menu_arrow");
                let space = egui::Atom::custom(arrow, egui::vec2(8.0, 8.0));
                let btn = egui::Button::new((format!("V{v_num}"), space))
                    .min_size(egui::vec2(28.0, 28.0));
                let btn = selected(btn, true);
                let drawn = btn.atom_ui(ui);
                if let Some(rect) = drawn.rect(arrow) {
                    let c = rect.center();
                    let tip = [egui::vec2(-4.0, -2.0), egui::vec2(4.0, -2.0), egui::vec2(0.0, 3.0)];
                    ui.painter().add(egui::Shape::convex_polygon(
                        tip.map(|p| c + p).to_vec(),
                        ui.visuals().selection.stroke.color,
                        egui::Stroke::NONE,
                    ));
                }
                let button = drawn.response.on_hover_text(format!("Voice {v_num}: more actions"));
                egui::Popup::menu(&button).show(|ui| {
                    if ui
                        .button(format!("Clear V{v_num} in selected bar(s)"))
                        .clicked()
                    {
                        actions.clear_voice_selection = true;
                        ui.close();
                    }
                    if ui
                        .button(format!("Clear V{v_num} in entire staff"))
                        .clicked()
                    {
                        actions.clear_voice_all = true;
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .button(format!("Hide unused rests in V{v_num}"))
                        .clicked()
                    {
                        actions.hide_empty_rests = true;
                        ui.close();
                    }
                });
            }

            ui.separator();

            let tip = if panels.filter_active {
                "Selection filter (F6): some items are left out"
            } else {
                "Selection filter (F6)"
            };
            let on = panels.filter_open || panels.filter_active;
            let filter = icon_button(ui, Icon::Filter, 28.0, on, true, tip);
            if panels.filter_active {
                let corner = filter.rect.right_top() + egui::vec2(-6.0, 6.0);
                ui.painter().circle_filled(corner, 3.0, Theme::ACCENT);
            }
            actions.filter_button = Some(filter.rect);
            actions.toggle_filter = filter.clicked();
            actions.toggle_piano =
                icon_button(ui, Icon::Piano, 28.0, panels.piano_open, true, "On-screen piano (P)")
                    .clicked();
            actions.toggle_mixer =
                icon_button(ui, Icon::Mixer, 28.0, panels.mixer_open, true, "Mixer (F10)").clicked();
        });

        actions
    }

    /// Left Palettes panel (F9): the sections of [`SECTIONS`] that are switched on.
    pub fn palettes_panel(
        &mut self,
        ui: &mut egui::Ui,
        backend: &mut Backend,
        mut target: Target,
    ) {
        ui.horizontal(|ui| {
            ui.heading("Palettes");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                section_menu(ui, backend);
            });
        });
        ui.add_space(4.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            for palette in SECTIONS {
                if is_hidden(&backend.settings().hidden_palettes, palette.title) {
                    continue;
                }
                section(ui, palette.title, palette.title, palette.open, |ui| {
                    match palette.title {
                        "Tempo" => tempo_field(ui, backend, target.bar),
                        "Text" => {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.text_entry)
                                    .hint_text("Text to add")
                                    .desired_width(f32::INFINITY),
                            );
                            ui.add_space(4.0);
                        }
                        // Several staves have to be picked, which nothing else here asks for.
                        "Brackets" => {
                            let bracket = palette.items.first().map(|i| &i.action);
                            if let Some(why) = bracket.and_then(|a| a.blocked(backend.score(), &target)) {
                                let muted = Theme::muted_text(ui.visuals());
                                ui.label(egui::RichText::new(why).size(12.0).color(muted));
                                ui.add_space(4.0);
                            }
                        }
                        _ => {}
                    }
                    target.text.clone_from(&self.text_entry);
                    let more = self.more_open.contains(palette.title);
                    // A section that fits in one row has no need of a More button.
                    let row: f32 = palette.items.iter().map(|i| cell_size(ui, i).x).sum();
                    let one_row = row <= ui.available_width();
                    item_grid(ui, backend, palette, &target, more || one_row);
                    let hidden = palette.items.iter().filter(|i| !i.common).count();
                    let extras = if one_row { 0 } else { hidden };
                    if extras > 0 {
                        ui.add_space(2.0);
                        let label = if more { "Less".to_string() } else { format!("More ({extras})") };
                        let text = egui::RichText::new(label).size(12.0).color(Theme::link(ui.visuals()));
                        if ui.add(egui::Button::new(text).frame(false)).clicked() {
                            if more {
                                self.more_open.remove(palette.title);
                            } else {
                                self.more_open.insert(palette.title);
                            }
                        }
                    }
                });
            }
        });
    }

    /// Legacy compact UI wrapper.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> bool {
        self.note_input_bar(ui, false, PanelToggles::default()).add_note
    }

    pub fn params(&self) -> (Step, i8, Option<i8>, Duration, u8, bool) {
        (
            self.step.clone(),
            self.octave,
            self.accidental,
            self.duration.clone(),
            self.dot_count,
            self.is_rest,
        )
    }

    pub fn set_step(&mut self, step: Step) {
        self.step = step;
    }

    pub fn set_duration(&mut self, duration: Duration) {
        self.duration = duration;
    }

    /// Choose the accidental of the next notes; choosing it again takes it off.
    pub fn toggle_accidental(&mut self, alter: i8) {
        self.accidental = (self.accidental != Some(alter)).then_some(alter);
    }

    pub fn toggle_dot(&mut self) {
        self.dot_count = if self.dot_count == 0 { 1 } else { 0 };
    }

    pub fn toggle_rest(&mut self) {
        self.is_rest = !self.is_rest;
    }

    pub fn shift_octave(&mut self, delta: i8) {
        self.octave = (self.octave + delta).clamp(0, 8);
    }
}

/// Saved names ignore case, so settings written before titles changed case still apply.
fn is_hidden(hidden: &[String], title: &str) -> bool {
    hidden.iter().any(|t| t.eq_ignore_ascii_case(title))
}

/// The menu switching sections on and off. It stays open while boxes are ticked.
fn section_menu(ui: &mut egui::Ui, backend: &mut Backend) {
    use egui::containers::menu::{MenuButton, MenuConfig};
    let config = MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let (response, _) = MenuButton::new("Sections").config(config).ui(ui, |ui| {
        let mut settings = backend.settings().clone();
        for palette in SECTIONS {
            let mut shown = !is_hidden(&settings.hidden_palettes, palette.title);
            if ui.checkbox(&mut shown, palette.title).changed() {
                settings.hidden_palettes.retain(|t| !t.eq_ignore_ascii_case(palette.title));
                if !shown {
                    settings.hidden_palettes.push(palette.title.to_string());
                }
            }
        }
        ui.separator();
        let any_hidden = !settings.hidden_palettes.is_empty();
        if ui.add_enabled(any_hidden, egui::Button::new("Show all")).clicked() {
            settings.hidden_palettes.clear();
        }
        if settings != *backend.settings() {
            backend.set_settings(settings);
        }
    });
    response.on_hover_text("Choose which sections are shown");
}

/// Notes a tempo can be counted in.
const TEMPO_UNITS: [(Duration, u8, &str); 7] = [
    (Duration::Whole, 0, "Whole note"),
    (Duration::Half, 1, "Dotted half note"),
    (Duration::Half, 0, "Half note"),
    (Duration::Quarter, 1, "Dotted quarter note"),
    (Duration::Quarter, 0, "Quarter note"),
    (Duration::Eighth, 1, "Dotted eighth note"),
    (Duration::Eighth, 0, "Eighth note"),
];

/// The note a tempo is counted in, as SMuFL metronome glyphs.
fn tempo_note(unit: &Duration, dots: u8) -> String {
    let note = match unit {
        Duration::Whole => '\u{E1D2}',
        Duration::Half => '\u{E1D3}',
        Duration::Eighth => '\u{E1D7}',
        Duration::Sixteenth => '\u{E1D9}',
        _ => '\u{E1D5}',
    };
    let dots = "\u{E1E7}".repeat(usize::from(dots));
    format!("{note}{}{dots}", if dots.is_empty() { "" } else { "\u{2009}" })
}

fn tempo_field(ui: &mut egui::Ui, backend: &mut Backend, bar: usize) {
    let now = tempo_in_force(backend.score(), bar);
    let mut new = now.clone();
    ui.horizontal(|ui| {
        let tip = "Count the tempo in another note";
        let unit = grid_cell(ui, egui::vec2(48.0, 34.0), false, true, tip, |p, r, color| {
            let (note, arrow) = r.split_left_right_at_x(r.right() - 16.0);
            fit_glyph(p, note.shrink(3.0), &tempo_note(&now.unit, now.dots), 34.0, color);
            let c = arrow.center() - egui::vec2(3.0, 0.0);
            let tip = [egui::vec2(-4.0, -2.0), egui::vec2(4.0, -2.0), egui::vec2(0.0, 3.0)];
            let tip = tip.map(|v| c + v).to_vec();
            p.add(egui::Shape::convex_polygon(tip, color, egui::Stroke::NONE));
        });
        egui::Popup::menu(&unit).show(|ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            ui.horizontal(|ui| {
                for (unit, dots, name) in &TEMPO_UNITS {
                    let on = now.unit == *unit && now.dots == *dots;
                    let size = egui::vec2(38.0, 38.0);
                    let cell = grid_cell(ui, size, on, true, name, |p, r, color| {
                        fit_glyph(p, r.shrink(3.0), &tempo_note(unit, *dots), 34.0, color);
                    });
                    if cell.clicked() {
                        (new.unit, new.dots) = (unit.clone(), *dots);
                    }
                }
            });
        });
        ui.label(egui::RichText::new("=").size(crate::theme::TEXT_SECTION));
        let number = egui::DragValue::new(&mut new.per_minute).range(10..=400).speed(1);
        ui.spacing_mut().interact_size = egui::vec2(48.0, 28.0);
        ui.add(number).on_hover_text("Beats per minute");
        ui.label(egui::RichText::new("BPM").size(crate::theme::TEXT_BODY).color(Theme::muted_text(ui.visuals())));
    });
    if new != now {
        backend.set_tempo(bar, new);
    }
    tempo_words_field(ui, backend, bar);
    ui.add_space(4.0);
}

/// The words of the tempo mark, taken over when the field is left.
fn tempo_words_field(ui: &mut egui::Ui, backend: &mut Backend, bar: usize) {
    let now = tempo_words_at(backend.score(), bar).to_string();
    let typing = ui.scope_id().with("tempo words");
    // What is typed, and for which bar.
    let draft: Option<(usize, String)> = ui.data(|d| d.get_temp(typing));
    let (at, mut words) = draft.unwrap_or((bar, now));
    let field = egui::TextEdit::singleline(&mut words).hint_text("Words, such as Allegro").desired_width(f32::INFINITY);
    let response = ui.add(field).on_hover_text("Words in front of the tempo");
    if response.has_focus() {
        ui.data_mut(|d| d.insert_temp(typing, (at, words)));
    } else if response.lost_focus() {
        ui.data_mut(|d| d.remove::<(usize, String)>(typing));
        let given_up = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if !given_up && words.trim() != tempo_words_at(backend.score(), at) {
            let what = format!("Tempo words changed in bar {}", at + 1);
            backend.edit(&what, |app| app.set_tempo_words(at, &words));
        }
    } else {
        ui.data_mut(|d| d.remove::<(usize, String)>(typing));
    }
}

fn label_font() -> egui::FontId {
    egui::FontId::proportional(15.0)
}

fn cell_size(ui: &egui::Ui, item: &Item) -> egui::Vec2 {
    match item.art {
        Art::Label(text) => {
            let galley =
                ui.painter().layout_no_wrap(text.to_string(), label_font(), egui::Color32::WHITE);
            egui::vec2((galley.size().x + 16.0).max(38.0), 34.0)
        }
        _ if matches!(item.action, Action::Time(..) | Action::TimeSymbol(_)) => egui::vec2(38.0, 42.0),
        _ => egui::vec2(38.0, 34.0),
    }
}

/// The items of one section: the common ones, then the rest when `more` is set.
fn item_grid(ui: &mut egui::Ui, backend: &mut Backend, palette: &Section, target: &Target, more: bool) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        for item in palette.items.iter().filter(|i| more || i.common) {
            let size = cell_size(ui, item);
            let blocked = item.action.blocked(backend.score(), target);
            let tip = match blocked {
                Some(why) => format!("{}\n{why}", item.tip),
                None => item.tip.to_string(),
            };
            let on = item.action.is_on(backend, target);
            let cell = grid_cell(ui, size, on, blocked.is_none(), &tip, |p, r, color| match item.art {
                Art::Glyph(glyph) => {
                    let numeral = matches!(item.action, Action::TimeSymbol(_));
                    fit_glyph(p, r, glyph, if numeral { TIME_SIZE } else { 60.0 }, color);
                }
                Art::Dynamic(letters) => fit_glyph(p, r, &dynamic_glyphs(letters), 30.0, color),
                Art::Time(n, d) => stacked_numerals(p, r, n, d, color),
                Art::Key(letter, alter) => key_letter(p, r, letter, alter, color),
                Art::Label(text) => {
                    p.text(r.center(), egui::Align2::CENTER_CENTER, text, label_font(), color);
                }
                Art::Paint(paint) => paint(p, r, color),
            });
            if cell.clicked() {
                item.action.apply(backend, target, item.tip);
            }
        }
    });
}

/// Dynamic letters as SMuFL glyphs.
fn dynamic_glyphs(letters: &str) -> String {
    letters
        .chars()
        .map(|c| match c {
            'p' => '\u{E520}',
            'm' => '\u{E521}',
            'f' => '\u{E522}',
            'r' => '\u{E523}',
            's' => '\u{E524}',
            'z' => '\u{E525}',
            _ => '\u{E526}',
        })
        .collect()
}
