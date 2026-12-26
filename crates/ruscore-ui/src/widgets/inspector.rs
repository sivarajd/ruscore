use crate::{Backend, Theme};
use super::sidebar::section;
use super::tab_options::{tab_options, tuning_and_capo};
use ruscore_core::details::{NoteDetails, PLAIN_LOUDNESS};
use ruscore_core::instruments::INSTRUMENTS;
use ruscore_core::mid_changes::{can_change_to, instrument_change, repeat_times, MAX_TIMES};
use crate::fonts::font_names;
use ruscore_core::lyrics::lyrics_font;
use ruscore_core::paper::{Paper, SIZES};
use ruscore_core::tab::{
    can_add_tab_staff, is_fretted_part, is_tab_staff, linked_partner, tunings_for,
    tunings_for_part, TabOptions,
};
use ruscore_core::{
    change_refused, format_chord_symbol, parse_chord_symbol, Barline, Clef, Note, NoteAddr, OttavaKind, TimeSignature,
};

/// Width of the label column in Properties rows, so every control lines up.
const LABEL_W: f32 = 108.0;

/// A fixed-width label cell at the start of a Properties row.
fn prop_label(ui: &mut egui::Ui, text: &str) {
    ui.allocate_ui_with_layout(
        egui::vec2(LABEL_W, 28.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            // Without this the cell shrinks to its text and the controls stop lining up.
            ui.set_min_width(LABEL_W);
            ui.label(text);
        },
    );
}

/// Start a button row in line with the controls above it.
fn action_indent(ui: &mut egui::Ui) {
    ui.add_space(LABEL_W + ui.spacing().item_spacing.x);
}

/// Right MuseScore-style Properties / Inspector panel (F8).
///
/// Holds persistent UI state for structure controls (no per-frame reset bugs).
#[derive(Default)]
pub struct Inspector {
    /// Instrument and staff the staff controls act on, and the selection they last followed.
    staff_target: (usize, usize),
    followed: Option<(usize, usize)>,
    selected: Option<NoteAddr>,
    selected_count: usize,
    new_part_name: String,
    names: NameFields,
    new_instrument_idx: usize,
    /// Tablature choice for the instrument with this id.
    new_tab: Option<(&'static str, TabOptions)>,
    transpose_semitones: i8,
    chord_input: String,
    chord_addr: Option<NoteAddr>,
    rehearsal_input: String,
    rehearsal_meas: Option<usize>,
    meta_title: String,
    meta_subtitle: String,
    meta_composer: String,
    meta_lyricist: String,
    meta_copyright: String,
    meta_revision: u64,
    meta_dirty: bool,
}

/// The two names of an instrument. They change when the field is left, or with Enter.
#[derive(Default)]
struct NameFields {
    texts: [String; 2],
    /// The instrument they belong to.
    part: usize,
}

impl NameFields {
    fn ui(&mut self, ui: &mut egui::Ui, backend: &mut Backend, part: usize) {
        let mut editing = false;
        let mut done = false;
        let fields = [
            ("Name", "Printed on the first line"),
            ("Short name", "Printed on every line but the first"),
        ];
        for (text, (label, hint)) in self.texts.iter_mut().zip(fields) {
            ui.horizontal(|ui| {
                prop_label(ui, label);
                let field = egui::TextEdit::singleline(text).id_salt(label).desired_width(ui.available_width() - 16.0);
                let response = ui.add(field).on_hover_text(hint);
                editing |= response.has_focus();
                done |= response.lost_focus();
            });
        }
        let kept = |part: usize, backend: &Backend| {
            backend.score().parts.get(part).map(|p| [p.name.clone(), p.short_name.clone()])
        };
        if done && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            // Selecting something else may already have moved on to another instrument.
            let changed = kept(self.part, backend).is_some_and(|names| names != self.texts);
            if changed {
                backend.set_part_names(self.part, &self.texts[0], &self.texts[1]);
            }
        }
        if !editing {
            self.texts = kept(part, backend).unwrap_or_default();
            self.part = part;
        }
    }
}

/// Every instrument by family; choosing one gives it to `part`.
fn change_menu(ui: &mut egui::Ui, backend: &mut Backend, part: usize) {
    for family in INSTRUMENTS.chunk_by(|a, b| a.family == b.family) {
        ui.menu_button(family[0].family, |ui| {
            for item in family {
                let Some(old) = backend.score().parts.get(part) else { return };
                let refused = change_refused(old, item);
                let button = egui::Button::new(crate::fonts::ui_text(item.name));
                let response = ui.add_enabled(refused.is_none(), button);
                if response.on_disabled_hover_text(refused.unwrap_or_default()).clicked() {
                    backend.change_instrument(part, item);
                    ui.close();
                }
            }
        });
    }
}

/// Colors offered for noteheads.
const NOTE_COLORS: [(&str, Option<[u8; 3]>); 6] = [
    ("Black", None),
    ("Red", Some([200, 30, 30])),
    ("Orange", Some([220, 120, 0])),
    ("Green", Some([30, 140, 60])),
    ("Blue", Some([30, 90, 200])),
    ("Purple", Some([130, 50, 170])),
];

/// Loudness, muting and color of one note.
fn note_details(ui: &mut egui::Ui, backend: &mut Backend, addr: &NoteAddr, note: &Note) {
    let details = NoteDetails::of(note);
    let at = std::slice::from_ref(addr);
    ui.horizontal(|ui| {
        prop_label(ui, "Loudness");
        let own = details.loudness.first().copied();
        // One change for the whole drag, so that it is undone at once.
        let id = ui.scope_id().with(("loudness", &note.id));
        let dragged = ui.data(|data| data.get_temp::<u8>(id));
        let mut loudness = dragged.or(own).unwrap_or(PLAIN_LOUDNESS);
        let field = egui::DragValue::new(&mut loudness).range(1..=127);
        let hint = "How loud this note is played, from 1 to 127. Dynamics such as p and f still count.";
        let response = ui.add(field).on_hover_text(hint);
        if response.changed() {
            ui.data_mut(|data| data.insert_temp(id, loudness));
        }
        let done = !response.dragged() && !response.has_focus();
        if done && ui.data_mut(|data| data.remove_temp::<u8>(id)).is_some() {
            // A chord keeps the balance between its notes.
            let change = i16::from(loudness) - i16::from(own.unwrap_or(PLAIN_LOUDNESS));
            backend.set_note_details(at, "Loudness", |details| {
                if details.loudness.is_empty() {
                    details.loudness = vec![PLAIN_LOUDNESS];
                }
                for each in &mut details.loudness {
                    *each = (i16::from(*each) + change).clamp(1, 127) as u8;
                }
            });
        }
        if own.is_some() && ui.button("×").on_hover_text("Back to plain loudness").clicked() {
            backend.set_note_details(at, "Loudness", |details| details.loudness.clear());
        }
        let count = note.pitches.len();
        let mut play = details.silent.len() < count;
        if ui.checkbox(&mut play, "Play").on_hover_text("Whether this note sounds").changed() {
            backend.set_note_details(at, "Note playback", |details| {
                details.silent = if play { Vec::new() } else { (0..count).collect() };
            });
        }
    });
    ui.horizontal(|ui| {
        prop_label(ui, "Color");
        for (name, color) in NOTE_COLORS {
            let chosen = details.color == color;
            let [r, g, b] = color.unwrap_or_default();
            let (area, response) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::click());
            ui.painter().circle_filled(area.center(), 6.0, egui::Color32::from_rgb(r, g, b));
            let ring = if chosen { ui.visuals().strong_text_color() } else { Theme::muted_text(ui.visuals()) };
            ui.painter().circle_stroke(area.center(), 7.0, egui::Stroke::new(if chosen { 2.0 } else { 1.0 }, ring));
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, chosen, name));
            if response.on_hover_text(name).clicked() {
                backend.set_note_details(at, "Note color", |details| details.color = color);
            }
        }
    });
}

/// The paper and staff size of the PDF.
fn paper_controls(ui: &mut egui::Ui, backend: &mut Backend) {
    let paper = Paper::of(backend.score());
    let mut wanted = paper;
    ui.horizontal(|ui| {
        prop_label(ui, "Paper");
        let name = paper.size_name();
        let mut landscape = paper.is_landscape();
        egui::ComboBox::from_id_salt("insp_paper").width(76.0).selected_text(name.unwrap_or("Custom")).show_ui(ui, |ui| {
            for size in SIZES {
                if ui.selectable_label(name == Some(size.0), size.0).clicked() {
                    wanted = paper.with_size(size, landscape);
                }
            }
        });
        if ui.checkbox(&mut landscape, "Wide").on_hover_text("Print with the long side of the paper at the top").changed() {
            (wanted.width, wanted.height) = (paper.height, paper.width);
        }
    });
    ui.horizontal(|ui| {
        prop_label(ui, "Staff size");
        let size = paper.staff_height();
        let label = |mm: Option<f32>| mm.map_or("Auto".to_string(), |mm| format!("{mm:.1} mm"));
        let combo = egui::ComboBox::from_id_salt("insp_staff_size").width(76.0).selected_text(label(size));
        let response = combo.show_ui(ui, |ui| {
            for mm in [None, Some(4.0), Some(5.0), Some(6.0), Some(7.0), Some(8.0), Some(10.0)] {
                if ui.selectable_label(size == mm, label(mm)).clicked() {
                    wanted = paper.with_staff_height(mm);
                }
            }
        });
        response.response.on_hover_text("Height of a staff on paper. MuseScore's own is 7 mm.");
    });
    if wanted != paper {
        backend.set_paper(wanted);
    }
}

/// The font of all the lyrics, on the page and in the PDF.
fn lyrics_font_control(ui: &mut egui::Ui, backend: &mut Backend) {
    const USUAL: &str = "Default";
    let current = lyrics_font(backend.score());
    let mut wanted = None;
    ui.horizontal(|ui| {
        prop_label(ui, "Lyrics font");
        let names = font_names();
        let shown = current.as_deref().unwrap_or(USUAL);
        let combo = egui::ComboBox::from_id_salt("insp_lyrics_font").width(130.0).truncate().selected_text(shown);
        let response = combo.show_ui(ui, |ui| {
            if ui.selectable_label(current.is_none(), USUAL).clicked() {
                wanted = Some(None);
            }
            for name in names {
                if ui.selectable_label(current.as_ref() == Some(name), name).clicked() {
                    wanted = Some(Some(name.as_str()));
                }
            }
        });
        let missing = current.as_ref().is_some_and(|name| !names.contains(name));
        response.response.on_hover_text(if missing {
            "This font is not on this computer, so the default one is shown instead"
        } else {
            "Font of all the lyrics in this score"
        });
    });
    if let Some(name) = wanted.filter(|name| *name != current.as_deref()) {
        backend.set_lyrics_font(name);
    }
}

impl Inspector {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_selected(&mut self, addr: Option<NoteAddr>) {
        self.selected_count = usize::from(addr.is_some());
        self.selected = addr;
    }

    pub fn set_selection_count(&mut self, count: usize, primary: Option<NoteAddr>) {
        self.selected_count = count;
        self.selected = primary;
    }

    /// Point the staff controls at a newly selected note, clef or signature.
    pub fn follow_staff(&mut self, place: Option<(usize, usize)>) {
        if place != self.followed {
            self.followed = place;
            self.staff_target = place.unwrap_or(self.staff_target);
        }
    }

    /// Adding, deleting and transposing staves of any instrument.
    fn staff_controls(&mut self, ui: &mut egui::Ui, backend: &mut Backend) {
        let parts = &backend.score().parts;
        let names: Vec<(String, usize)> = parts
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let name = Some(p.name.trim()).filter(|n| !n.is_empty());
                let name = name.map_or_else(|| format!("Instrument {}", i + 1), crate::fonts::ui_text);
                (name, p.staves.len())
            })
            .collect();
        let (part, staff) = &mut self.staff_target;
        *part = (*part).min(names.len().saturating_sub(1));
        let Some((name, staves)) = names.get(*part) else { return };
        *staff = (*staff).min(staves.saturating_sub(1));

        ui.horizontal(|ui| {
            prop_label(ui, "Instrument");
            egui::ComboBox::from_id_salt("staff_part")
                .selected_text(name)
                .width(ui.available_width() - 16.0)
                .truncate()
                .show_ui(ui, |ui| {
                    for (i, (name, _)) in names.iter().enumerate() {
                        ui.selectable_value(part, i, name);
                    }
                });
        });
        let part = *part;
        self.names.ui(ui, backend, part);
        ui.horizontal(|ui| {
            action_indent(ui);
            let button = ui.menu_button("Change instrument...", |ui| change_menu(ui, backend, part));
            button.response.on_hover_text("Turn this into another instrument. Its notes keep their sound");
        });
        ui.horizontal(|ui| {
            prop_label(ui, "New staff");
            ui.menu_button("Add staff...", |ui| {
                for (label, clef) in [
                    ("Treble clef", Clef::Treble),
                    ("Bass clef", Clef::Bass),
                    ("Alto clef", Clef::Alto),
                    ("Tenor clef", Clef::Tenor),
                    ("Percussion clef", Clef::Percussion),
                ] {
                    if ui.button(label).clicked() {
                        if backend.add_staff(part, clef) {
                            *staff = *staves;
                        }
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text("Add an empty staff below this instrument's others");
        });
        ui.horizontal(|ui| {
            prop_label(ui, "Staff");
            egui::ComboBox::from_id_salt("staff_index")
                .selected_text(format!("{} of {staves}", *staff + 1))
                .show_ui(ui, |ui| {
                    for i in 0..*staves {
                        ui.selectable_value(staff, i, (i + 1).to_string());
                    }
                });
            if ui
                .add_enabled(*staves > 1, egui::Button::new("Delete"))
                .on_hover_text("Delete this staff")
                .on_disabled_hover_text("An instrument needs at least one staff")
                .clicked()
            {
                backend.delete_staff(part, *staff);
            }
        });
        ui.horizontal(|ui| {
            prop_label(ui, "Transpose");
            ui.add(
                egui::DragValue::new(&mut self.transpose_semitones).range(-24..=24).suffix(" st"),
            );
        });
        ui.horizontal(|ui| {
            action_indent(ui);
            if ui.button("Transpose staff").on_hover_text("Transpose this staff by this amount").clicked() {
                backend.set_transpose(part, *staff, self.transpose_semitones);
            }
        });
        if ui
            .add_enabled(names.len() > 1, egui::Button::new("Delete instrument"))
            .on_hover_text("Delete this instrument and all its staves")
            .clicked()
        {
            backend.delete_part(part);
        }
    }

    /// Tuning and capo of the selected part, or a way to add tablature to it.
    fn tablature_section(&self, ui: &mut egui::Ui, backend: &mut Backend) {
        let home = (backend.shown_part().unwrap_or(0), 0);
        let (p, s) = self.selected.as_ref().map_or(home, |a| (a.part, a.staff));
        let Some(part) = backend.score().parts.get(p) else {
            return;
        };
        let tunings = tunings_for_part(part);
        let is_tab = |s: &usize| part.staves.get(*s).is_some_and(is_tab_staff);
        let tab_staff = Some(s)
            .filter(is_tab)
            .or_else(|| linked_partner(part, s).filter(is_tab))
            .or_else(|| (0..part.staves.len()).find(is_tab));
        let config = tab_staff.and_then(|s| part.staves[s].tablature.clone());
        let can_add = is_fretted_part(part) && can_add_tab_staff(part);
        if config.is_none() && !can_add {
            return;
        }
        let name = crate::fonts::ui_text(&part.name);
        section(ui, "Tablature", "Tablature", true, |ui| {
                ui.label(egui::RichText::new(name).small().color(Theme::muted_text(ui.visuals())));
                if let (Some(staff), Some(config)) = (tab_staff, config) {
                    let mut strings = config.tuning_midi;
                    let mut capo = config.capo;
                    ui.horizontal_wrapped(|ui| {
                        let id = egui::Id::unique("inspector_tuning");
                        if tuning_and_capo(ui, id, &mut strings, &mut capo, tunings) {
                            backend.set_tuning(p, staff, &strings, capo);
                        }
                    });
                } else if ui
                    .button("Add tablature staff")
                    .on_hover_text("Shows the same notes as frets, and stays in step with them")
                    .clicked()
                {
                    backend.add_tab_staff(p, tunings[0].strings);
                }
            });
        ui.add_space(6.0);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, backend: &mut Backend) {

        ui.heading("Properties");
        ui.add_space(4.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            // Selected Element Properties
            section(ui, "Selection", "Selection", true, |ui| {
                    if self.selected_count > 1 {
                        ui.strong(format!("{} notes selected", self.selected_count));
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(
                                    "Use Up/Down, Ctrl+Up/Down, Palettes, Tie, or Delete to edit all selected notes.",
                                )
                                .small()
                                .color(Theme::muted_text(ui.visuals())),
                            )
                            .wrap(),
                        );
                    } else if let Some(addr) = self.selected.clone() {
                        if let Some(note) = backend.app().note_at(&addr).cloned() {
                            ui.label(
                                egui::RichText::new(format!(
                                    "Bar {}, voice {}",
                                    addr.measure + 1,
                                    addr.voice + 1
                                ))
                                .small()
                                .color(Theme::muted_text(ui.visuals())),
                            );

                            let desc = if note.is_rest {
                                "Rest".to_string()
                            } else {
                                note.pitches
                                    .iter()
                                    .map(|p| {
                                        let acc = match p.alter {
                                            -2 => "bb",
                                            -1 => "b",
                                            1 => "#",
                                            2 => "x",
                                            _ => "",
                                        };
                                        format!("{}{}{}", p.step.to_char(), acc, p.octave)
                                    })
                                    .collect::<Vec<_>>()
                                    .join(" ")
                            };
                            ui.strong(desc);

                            // Chord symbol input
                            if self.chord_addr.as_ref() != Some(&addr) {
                                self.chord_addr = Some(addr.clone());
                                self.chord_input = note
                                    .chord_symbol
                                    .as_ref()
                                    .map(format_chord_symbol)
                                    .unwrap_or_default();
                            }
                            // Enter in the field counts as pressing the button below it.
                            let mut enter = false;
                            ui.horizontal(|ui| {
                                prop_label(ui, "Chord");
                                let resp = ui.add(
                                    egui::TextEdit::singleline(&mut self.chord_input)
                                        .desired_width(90.0)
                                        .hint_text("e.g. Cmaj7"),
                                );
                                enter =
                                    resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            });
                            ui.horizontal(|ui| {
                                action_indent(ui);
                                if enter || ui.button("Set chord").clicked() {
                                    let parsed = parse_chord_symbol(&self.chord_input);
                                    backend.set_chord_symbol(&addr, parsed);
                                }
                                if note.chord_symbol.is_some()
                                    && ui
                                        .button("×")
                                        .on_hover_text("Clear chord symbol")
                                        .clicked()
                                {
                                    self.chord_input.clear();
                                    backend.set_chord_symbol(&addr, None);
                                }
                            });

                            // Grace note & Ottava
                            ui.horizontal(|ui| {
                                prop_label(ui, "Grace");
                                let cur_grace = if !note.is_grace {
                                    "Off"
                                } else if note.grace_slash {
                                    "Acciacc."
                                } else {
                                    "Appogg."
                                };
                                egui::ComboBox::from_id_salt("insp_grace")
                                    .width(76.0)
                                    .selected_text(cur_grace)
                                    .show_ui(ui, |ui| {
                                        if ui
                                            .selectable_label(!note.is_grace, "Off")
                                            .clicked()
                                        {
                                            backend.set_grace(&addr, false, false);
                                        }
                                        if ui
                                            .selectable_label(
                                                note.is_grace && note.grace_slash,
                                                "Acciacc.",
                                            )
                                            .clicked()
                                        {
                                            backend.set_grace(&addr, true, true);
                                        }
                                        if ui
                                            .selectable_label(
                                                note.is_grace && !note.grace_slash,
                                                "Appogg.",
                                            )
                                            .clicked()
                                        {
                                            backend.set_grace(&addr, true, false);
                                        }
                                    });

                            });
                            ui.horizontal(|ui| {
                                prop_label(ui, "Octave line");
                                let cur_ott = note.ottava_start;
                                let ott_label = match cur_ott {
                                    None => "None",
                                    Some(OttavaKind::Va8) => "8va",
                                    Some(OttavaKind::Vb8) => "8vb",
                                    Some(OttavaKind::Ma15) => "15ma",
                                    Some(OttavaKind::Mb15) => "15mb",
                                    _ => "8va",
                                };
                                egui::ComboBox::from_id_salt("insp_ottava")
                                    .width(62.0)
                                    .selected_text(ott_label)
                                    .show_ui(ui, |ui| {
                                        if ui.selectable_label(cur_ott.is_none(), "None").clicked() {
                                            backend.set_ottava(&addr, None, None);
                                        }
                                        for (kind, lbl) in [
                                            (OttavaKind::Va8, "8va"),
                                            (OttavaKind::Vb8, "8vb"),
                                            (OttavaKind::Ma15, "15ma"),
                                            (OttavaKind::Mb15, "15mb"),
                                        ] {
                                            if ui
                                                .selectable_label(cur_ott == Some(kind), lbl)
                                                .clicked()
                                            {
                                                backend.set_ottava(&addr, None, Some(kind));
                                            }
                                        }
                                    });
                            });
                            if !note.is_rest {
                                note_details(ui, backend, &addr, &note);
                            }

                        } else {
                            ui.label(
                                egui::RichText::new("Selection no longer exists.")
                                    .color(Theme::muted_text(ui.visuals())),
                            );
                        }
                    } else {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new("Click a note on the score to inspect or edit it.")
                                    .small()
                                    .color(Theme::muted_text(ui.visuals())),
                            )
                            .wrap(),
                        );
                    }
                });

            ui.add_space(6.0);

            // Score settings
            let (ts_num, ts_den, key_fifths, part_count, measure_count) = {
                let s = backend.score();
                (
                    s.settings.time_signature.numerator,
                    s.settings.time_signature.denominator,
                    s.settings.key_signature.fifths,
                    s.parts.len(),
                    s.measure_count(),
                )
            };

            section(ui, "Score Settings", "Score settings", true, |ui| {
                    ui.horizontal(|ui| {
                        prop_label(ui, "Time");
                        let (mut num, mut den) = (ts_num, ts_den);
                        let numbers: &[u8] = &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 15, 16];
                        for (id, value, choices) in
                            [("insp_num", &mut num, numbers), ("insp_den", &mut den, &[1, 2, 4, 8, 16, 32])]
                        {
                            if id == "insp_den" {
                                ui.label("/");
                            }
                            egui::ComboBox::from_id_salt(id)
                                .width(46.0)
                                .selected_text(value.to_string())
                                .show_ui(ui, |ui| {
                                    for n in choices {
                                        ui.selectable_value(value, *n, n.to_string());
                                    }
                                });
                        }
                        if (num, den) != (ts_num, ts_den) {
                            let time = TimeSignature { numerator: num, denominator: den };
                            backend.set_time_signature(0, time, None);
                        }
                    });
                    ui.horizontal(|ui| {
                        prop_label(ui, "Key");
                        let mut fifths = key_fifths;
                        egui::ComboBox::from_id_salt("insp_key")
                            .width(110.0)
                            .selected_text(key_name(fifths))
                            .show_ui(ui, |ui| {
                                for f in -7i8..=7 {
                                    if ui.selectable_value(&mut fifths, f, key_name(f)).clicked() {
                                        backend.set_key_signature(0, f);
                                    }
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        prop_label(ui, "Bars / line");
                        let mut fixed = backend.bars_per_line();
                        let mut fit = fixed.is_none();
                        if ui
                            .checkbox(&mut fit, "Auto")
                            .on_hover_text("Fit as many bars on each line as the notes leave room for")
                            .changed()
                        {
                            fixed = (!fit).then_some(4);
                        }
                        if let Some(count) = &mut fixed {
                            ui.add(egui::DragValue::new(count).range(1..=16))
                                .on_hover_text("Number of bars per line (also used for PDF export)");
                        }
                        backend.set_bars_per_line(fixed);
                    });
                    paper_controls(ui, backend);
                    lyrics_font_control(ui, backend);
                    ui.label(
                        egui::RichText::new(format!(
                            "{part_count} instrument(s) · {measure_count} bar(s)"
                        ))
                        .small()
                        .color(Theme::muted_text(ui.visuals())),
                    );
                });

            ui.add_space(6.0);

            self.tablature_section(ui, backend);

            // Structure controls (all state persisted in Inspector struct!)
            section(ui, "Instruments & Staves", "Instruments and staves", false, |ui| {
                    ui.label("Add instrument");
                    let chosen = &INSTRUMENTS[self.new_instrument_idx.min(INSTRUMENTS.len() - 1)];
                    egui::ComboBox::from_id_salt("add_instrument")
                        .selected_text(crate::fonts::ui_text(chosen.name))
                        .width(ui.available_width() - 16.0)
                        .show_ui(ui, |ui| {
                            let mut family = "";
                            for (i, item) in INSTRUMENTS.iter().enumerate() {
                                if item.family != family {
                                    family = item.family;
                                    ui.label(
                                        egui::RichText::new(family)
                                            .small()
                                            .color(Theme::muted_text(ui.visuals())),
                                    );
                                }
                                ui.selectable_value(
                                    &mut self.new_instrument_idx,
                                    i,
                                    crate::fonts::ui_text(item.name),
                                );
                            }
                        });
                    if self.new_tab.is_none_or(|(id, _)| id != chosen.id) {
                        self.new_tab = TabOptions::for_preset(chosen.id).map(|t| (chosen.id, t));
                    }
                    if let Some((_, tab)) = &mut self.new_tab {
                        let id = egui::Id::unique("add_instrument_tuning");
                        tab_options(ui, id, tab, tunings_for(chosen.id));
                    }
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.new_part_name)
                                .hint_text("Name (optional)")
                                .desired_width(130.0),
                        );
                        if ui.button("Add instrument").clicked()
                            && backend.add_instrument_with_tab(
                                chosen,
                                &self.new_part_name,
                                self.new_tab.map(|(_, tab)| tab),
                            )
                        {
                            self.new_part_name.clear();
                        }
                    });

                    ui.add_space(8.0);
                    self.staff_controls(ui, backend);
                });

            ui.add_space(6.0);

            // Measure-level ops (Barlines, Breaks, Rehearsal Mark, Copy/Paste)
            let active_meas = self.selected.as_ref().map_or(0, |a| a.measure);
            let home = backend.shown_part().unwrap_or(0);
            let active_part = self.selected.as_ref().map_or(home, |a| a.part);
            let active_staff = self.selected.as_ref().map_or(0, |a| a.staff);
            section(ui, "measure", &format!("Bar {}", active_meas + 1), false, |ui| {
                    let meas_info = backend
                        .score()
                        .parts
                        .get(active_part)
                        .and_then(|p| p.staves.get(active_staff))
                        .and_then(|s| s.measures.get(active_meas))
                        .map(|m| {
                            (
                                m.barline_left.clone(),
                                m.barline_right.clone(),
                                m.rehearsal.clone(),
                                m.volta.as_ref().filter(|_| !m.volta_hidden).map(|v| v.number),
                                m.navigation.clone(),
                                repeat_times(m).filter(|_| m.volta.is_none() || m.volta_hidden),
                                instrument_change(&backend.score().parts[active_part], active_meas).map(|i| i.name.clone()),
                            )
                        });
                    if let Some((bl_left, bl_right, reh, volta_num, nav_mark, times, instrument)) =
                        meas_info
                    {
                        ui.horizontal(|ui| {
                            prop_label(ui, "Right barline");
                            egui::ComboBox::from_id_salt("insp_barline_right")
                                .selected_text(barline_label(&bl_right))
                                .show_ui(ui, |ui| {
                                    for b in [
                                        Barline::Normal,
                                        Barline::Double,
                                        Barline::Final,
                                        Barline::RepeatEnd,
                                        Barline::RepeatBoth,
                                        Barline::Dashed,
                                        Barline::Dotted,
                                        Barline::Invisible,
                                    ] {
                                        if ui
                                            .selectable_label(bl_right == b, barline_label(&b))
                                            .clicked()
                                        {
                                            backend.set_barline(active_meas, "right", b);
                                        }
                                    }
                                });
                        });
                        if let Some(times) = times {
                            ui.horizontal(|ui| {
                                prop_label(ui, "Play");
                                egui::ComboBox::from_id_salt("insp_times")
                                    .width(62.0)
                                    .selected_text(format!("{times} times"))
                                    .show_ui(ui, |ui| {
                                        for n in 2..=MAX_TIMES {
                                            if ui.selectable_label(times == n, format!("{n} times")).clicked() {
                                                backend.set_repeat_times(active_meas, n);
                                            }
                                        }
                                    });
                            });
                        }
                        ui.horizontal(|ui| {
                            prop_label(ui, "Instrument");
                            let name = instrument.as_deref().unwrap_or("No change");
                            ui.menu_button(crate::fonts::ui_text(name), |ui| {
                                let families = INSTRUMENTS.chunk_by(|a, b| a.family == b.family);
                                for family in families {
                                    let Some(part) = backend.score().parts.get(active_part) else { return };
                                    let fit: Vec<_> = family.iter().filter(|i| can_change_to(part, i)).collect();
                                    if fit.is_empty() {
                                        continue;
                                    }
                                    ui.menu_button(family[0].family, |ui| {
                                        for item in fit {
                                            if ui.button(crate::fonts::ui_text(item.name)).clicked() {
                                                backend.change_instrument_from(active_part, active_meas, Some(item));
                                                ui.close();
                                            }
                                        }
                                    });
                                }
                            })
                            .response
                            .on_hover_text("Play another instrument from this bar on. Only instruments that read the same notes are offered.");
                            if instrument.is_some() && ui.button("×").on_hover_text("No change here").clicked() {
                                backend.change_instrument_from(active_part, active_meas, None);
                            }
                        });
                        ui.horizontal(|ui| {
                            prop_label(ui, "Left barline");
                            egui::ComboBox::from_id_salt("insp_barline_left")
                                .selected_text(barline_label(&bl_left))
                                .show_ui(ui, |ui| {
                                    for b in [
                                        Barline::Normal,
                                        Barline::RepeatStart,
                                        Barline::Double,
                                    ] {
                                        if ui
                                            .selectable_label(bl_left == b, barline_label(&b))
                                            .clicked()
                                        {
                                            backend.set_barline(active_meas, "left", b);
                                        }
                                    }
                                });
                        });

                        if self.rehearsal_meas != Some(active_meas) {
                            self.rehearsal_meas = Some(active_meas);
                            self.rehearsal_input = reh.clone().unwrap_or_default();
                        }
                        // Enter in the field counts as pressing the button below it.
                        let mut enter = false;
                        ui.horizontal(|ui| {
                            prop_label(ui, "Rehearsal");
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.rehearsal_input)
                                    .desired_width(60.0)
                                    .hint_text("A, B..."),
                            );
                            enter =
                                resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        });
                        ui.horizontal(|ui| {
                            action_indent(ui);
                            if enter || ui.button("Set mark").clicked() {
                                backend.set_rehearsal_mark(
                                    active_meas,
                                    Some(self.rehearsal_input.clone()),
                                );
                            }
                            if reh.is_some()
                                && ui
                                    .button("×")
                                    .on_hover_text("Clear rehearsal mark")
                                    .clicked()
                            {
                                self.rehearsal_input.clear();
                                backend.set_rehearsal_mark(active_meas, None);
                            }
                        });

                        ui.horizontal(|ui| {
                            prop_label(ui, "Ending");
                            let volta_lbl = match volta_num {
                                Some(n) => format!("{n}."),
                                None => "None".to_string(),
                            };
                            egui::ComboBox::from_id_salt("insp_volta")
                                .width(62.0)
                                .selected_text(volta_lbl)
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(volta_num.is_none(), "None")
                                        .clicked()
                                    {
                                        backend.set_volta(active_meas, None);
                                    }
                                    for n in [1u8, 2u8] {
                                        if ui
                                            .selectable_label(volta_num == Some(n), format!("{n}."))
                                            .clicked()
                                        {
                                            backend.set_volta(active_meas, Some(n));
                                        }
                                    }
                                });

                        });
                        ui.horizontal(|ui| {
                            prop_label(ui, "Jump");
                            let nav_lbl = nav_mark.as_deref().unwrap_or("None");
                            egui::ComboBox::from_id_salt("insp_nav")
                                .width(76.0)
                                .selected_text(nav_lbl)
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(nav_mark.is_none(), "None")
                                        .clicked()
                                    {
                                        backend.set_navigation_mark(active_meas, None);
                                    }
                                    for (val, lbl) in [
                                        ("Segno", "Segno"),
                                        ("Coda", "Coda"),
                                        ("Fine", "Fine"),
                                        ("DalSegno", "D.S."),
                                        ("DaCapo", "D.C."),
                                    ] {
                                        if ui
                                            .selectable_label(
                                                nav_mark.as_deref() == Some(val),
                                                lbl,
                                            )
                                            .clicked()
                                        {
                                            backend.set_navigation_mark(
                                                active_meas,
                                                Some(val.to_string()),
                                            );
                                        }
                                    }
                                });
                        });
                    }
                });

            ui.add_space(6.0);

            // Score Metadata (Title, Subtitle, Composer, Lyricist, Copyright)
            let rev = backend.score_revision();
            if !self.meta_dirty
                && (self.meta_revision != rev || (rev == 0 && self.meta_title.is_empty()))
            {
                let m = &backend.score().metadata;
                self.meta_title = m.title.clone();
                self.meta_subtitle = m.print_subtitle.clone();
                self.meta_composer = m.composer.clone();
                self.meta_lyricist = m.lyricist.clone();
                self.meta_copyright = m.copyright.clone();
                self.meta_revision = rev;
            }
            section(ui, "Score Metadata", "Score details", false, |ui| {
                    let mut submit = false;
                    ui.horizontal(|ui| {
                        prop_label(ui, "Title");
                        let r = ui.text_edit_singleline(&mut self.meta_title);
                        if r.changed() {
                            self.meta_dirty = true;
                        }
                        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            submit = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        prop_label(ui, "Subtitle");
                        let r = ui.text_edit_singleline(&mut self.meta_subtitle);
                        if r.changed() {
                            self.meta_dirty = true;
                        }
                        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            submit = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        prop_label(ui, "Composer");
                        let r = ui.text_edit_singleline(&mut self.meta_composer);
                        if r.changed() {
                            self.meta_dirty = true;
                        }
                        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            submit = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        prop_label(ui, "Lyricist");
                        let r = ui.text_edit_singleline(&mut self.meta_lyricist);
                        if r.changed() {
                            self.meta_dirty = true;
                        }
                        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            submit = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        prop_label(ui, "Copyright");
                        let r = ui.text_edit_singleline(&mut self.meta_copyright);
                        if r.changed() {
                            self.meta_dirty = true;
                        }
                        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            submit = true;
                        }
                    });
                    let apply_label = if self.meta_dirty {
                        "Apply details *"
                    } else {
                        "Apply details"
                    };
                    if (ui.button(apply_label).clicked() || submit)
                        && backend.set_metadata(
                            Some(self.meta_title.clone()),
                            Some(self.meta_subtitle.clone()),
                            Some(self.meta_composer.clone()),
                            Some(self.meta_lyricist.clone()),
                            Some(self.meta_copyright.clone()),
                        )
                    {
                        self.meta_dirty = false;
                        self.meta_revision = backend.score_revision();
                    }
                });
        });

    }
}

fn key_name(fifths: i8) -> &'static str {
    match fifths {
        -7 => "Cb major",
        -6 => "Gb major",
        -5 => "Db major",
        -4 => "Ab major",
        -3 => "Eb major",
        -2 => "Bb major",
        -1 => "F major",
        1 => "G major",
        2 => "D major",
        3 => "A major",
        4 => "E major",
        5 => "B major",
        6 => "F# major",
        7 => "C# major",
        _ => "C major",
    }
}

fn barline_label(b: &Barline) -> &'static str {
    match b {
        Barline::Normal => "Normal",
        Barline::Double => "Double",
        Barline::Final => "Final",
        Barline::RepeatStart => "Repeat start |:",
        Barline::RepeatEnd => "Repeat end :|",
        Barline::RepeatBoth => "Repeat both :|:",
        Barline::Dashed => "Dashed",
        Barline::Dotted => "Dotted",
        Barline::Invisible => "Invisible",
        _ => "Normal",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_names_of_an_instrument_can_be_typed() {
        let mut backend = Backend::new();
        backend.set_part_names(0, "Piano", "Pian");
        let mut fields = NameFields::default();
        let ctx = egui::Context::default();
        let mut frame = |backend: &mut Backend, events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| fields.ui(ui, backend, 0));
            out.textures_delta.clear();
        };
        let key = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        let names = |backend: &Backend| (backend.score().parts[0].name.clone(), backend.score().parts[0].short_name.clone());
        frame(&mut backend, vec![]);
        // On to the second field, whose text Tab selects.
        frame(&mut backend, vec![key(egui::Key::Tab)]);
        frame(&mut backend, vec![key(egui::Key::Tab)]);
        frame(&mut backend, vec![]);
        frame(&mut backend, vec![key(egui::Key::End), egui::Event::Text("o".into())]);
        assert_eq!(names(&backend).1, "Pian", "only when it is done");
        frame(&mut backend, vec![key(egui::Key::Enter)]);
        assert_eq!(names(&backend), ("Piano".into(), "Piano".into()));
        assert!(backend.undo());
        assert_eq!(names(&backend).1, "Pian");
    }
}
