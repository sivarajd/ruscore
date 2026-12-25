use super::midi_input::PlayedNote;
use super::tab_input::{KeyPress, TabCursor};
use crate::widgets::controls::key_for_app;
use crate::widgets::entry_note::EntryNote;
use crate::widgets::score_view::{clef_bottom_diatonic, pitch_diatonic, ZOOM_STEP};
use crate::widgets::inspector::Inspector;
use crate::widgets::mixer::mixer_panel;
use crate::widgets::palette::{Palette, PanelToggles};
use crate::widgets::palette_catalog::Target;
use crate::widgets::score_view::ScoreView;
use crate::widgets::toolbar::Toolbar;
use crate::{Backend, Theme};
use ruscore_core::brackets::{bracket_on, bracket_span};
use ruscore_core::percussion::{
    drum_shortcut, is_kit_part, kit_note, kit_piece_for_letter, nearest_kit_piece,
};
use ruscore_core::tab::is_doubled_tab;
use ruscore_core::lyrics::verses;
use ruscore_core::signatures::clef_at_note;
use ruscore_core::{
    entry_alter, spell_in_key, written_key_fifths, Clef, Duration, Note, NoteAddr, Pitch, SelectionFilter, SignatureKind, Step,
};

/// Inline lyric editor state anchored directly beneath the active note on the score canvas.
struct LyricEditorState {
    addr: NoteAddr,
    text: String,
    /// The word as it is in the score.
    was: String,
    /// True when the previous note ended with `-` (so the next syllable is `middle` or `end`).
    in_word: bool,
    needs_focus: bool,
}

/// Main MuseScore-compatible score editor workspace.
///
/// Layout:
/// - Top: Note Input toolbar (N, INS/OVR, durations 1–7, dot, rest, accidentals, tie, del, V1–V4, Filter)
/// - Left (F9): Palettes panel (clefs, time/key sigs, tempo, dynamics, articulations)
/// - Center: ScoreView canvas (insertion caret, ghost note preview, voice dimming, selection highlight)
/// - Right (F8): Properties / Inspector panel (selected note + persistent score structure controls)
pub struct EditorPage {
    pub(crate) palette: Palette,
    inspector: Inspector,
    /// Bar copied from the right-click menu (Copy Bar / Paste Bar).
    copied_bar: Option<String>,
    pub(crate) score_view: ScoreView,
    /// Next insertion position used during sequential note input.
    entry_cursor: NoteAddr,
    pub selection_filter: SelectionFilter,
    /// The selection before the filter, what it left, and the score it was made in.
    before_filter: Option<(Vec<NoteAddr>, Vec<NoteAddr>, u64)>,
    pub show_filter: bool,
    /// Whether the filter window was open in the last frame.
    filter_was_open: bool,
    /// Where the toolbar's Filter button is.
    filter_button: Option<egui::Rect>,
    pub show_piano: bool,
    pub show_mixer: bool,
    pub show_palettes: bool,
    pub show_inspector: bool,
    /// In-app clipboard fallback if OS clipboard is unavailable or empty.
    pub(crate) internal_clipboard: Option<String>,
    /// Open right-click score context menu: `(screen_pos, target_measure_addr)`.
    context_menu: Option<(egui::Pos2, Option<NoteAddr>)>,
    /// Active inline lyric editor (`Ctrl+L`).
    lyric_editor: Option<LyricEditorState>,
    /// The box had the keys of this frame, even if one of them closed it.
    lyric_editor_had_keys: bool,
    pub(super) tab_cursor: TabCursor,
    /// Keys down on the MIDI keyboard, and what they entered last.
    pub(super) held_keys: Vec<u8>,
    pub(super) played: Option<PlayedNote>,
    /// The part on the page when the selection was last checked against it.
    seen_part: Option<usize>,
}

impl EditorPage {
    pub fn new() -> Self {
        Self {
            palette: Palette::new(),
            inspector: Inspector::new(),
            copied_bar: None,
            score_view: ScoreView::new(),
            entry_cursor: default_addr(),
            selection_filter: SelectionFilter::default(),
            before_filter: None,
            show_filter: false,
            filter_was_open: false,
            filter_button: None,
            show_piano: false,
            show_mixer: false,
            show_palettes: true,
            show_inspector: true,
            internal_clipboard: None,
            context_menu: None,
            lyric_editor: None,
            lyric_editor_had_keys: false,
            tab_cursor: TabCursor::default(),
            held_keys: Vec::new(),
            played: None,
            seen_part: None,
        }
    }

    pub(super) fn set_entry_cursor(&mut self, addr: NoteAddr) {
        self.entry_cursor = addr;
    }

    pub fn score_view(&self) -> &ScoreView {
        &self.score_view
    }

    pub fn score_view_mut(&mut self) -> &mut ScoreView {
        &mut self.score_view
    }

    pub fn note_input_active(&self) -> bool {
        self.palette.note_input_active
    }

    pub(crate) fn set_insert_mode(&mut self, on: bool) {
        self.palette.insert_mode = on;
    }

    pub fn insert_mode(&self) -> bool {
        self.palette.insert_mode
    }

    pub fn active_voice(&self) -> usize {
        self.palette.active_voice
    }

    pub fn reset_selection(&mut self) {
        self.score_view.clear_selection();
        self.inspector.set_selected(None);
        self.entry_cursor = NoteAddr {
            voice: self.palette.active_voice,
            ..default_addr()
        };
    }

    /// While the part of one instrument is on the page, let go of everything selected on others,
    /// so that no edit can reach what is out of sight.
    fn keep_to_shown_part(&mut self, backend: &Backend) {
        let shown = backend.shown_part();
        if std::mem::replace(&mut self.seen_part, shown) != shown {
            self.before_filter = None;
            self.context_menu = None;
        }
        let Some(part) = shown else { return };
        self.score_view.select_only_in(part);
        self.lyric_editor.take_if(|editor| editor.addr.part != part);
        if self.entry_cursor.part != part {
            let NoteAddr { measure, voice, .. } = self.entry_cursor;
            self.entry_cursor = NoteAddr { part, staff: 0, measure, voice, note: 0 };
        }
    }

    fn set_active_voice(&mut self, voice: usize) {
        let v = voice.min(3);
        self.palette.active_voice = v;
        self.entry_cursor.voice = v;
    }

    pub(crate) fn filtered_selection(&self, backend: &Backend) -> Vec<NoteAddr> {
        let items = &self.score_view.selected_items;
        // One clicked note was meant, whatever the filter says.
        if items.len() <= 1 {
            return items.clone();
        }
        self.passing(backend, items)
    }

    /// Those of `items` the filter lets through.
    fn passing(&self, backend: &Backend, items: &[NoteAddr]) -> Vec<NoteAddr> {
        let app = backend.app();
        let passes = |a: &&NoteAddr| {
            app.note_at(a).is_some_and(|n| self.selection_filter.matches_note(n, a.voice))
        };
        items.iter().filter(passes).cloned().collect()
    }

    /// Bring the selection in line with a filter that was just changed. What an earlier filter
    /// took out comes back when it is let through again.
    fn refilter_selection(&mut self, backend: &Backend) {
        let now = &self.score_view.selected_items;
        let whole = match self.before_filter.take() {
            Some((whole, left, revision)) if left == *now && revision == backend.score_revision() => whole,
            _ => now.clone(),
        };
        if whole.is_empty() {
            return;
        }
        let left = self.passing(backend, &whole);
        let primary = self.score_view.selected.clone().filter(|p| left.contains(p));
        let primary = primary.or_else(|| left.last().cloned());
        self.score_view.set_multi_selection(left.clone(), primary);
        self.before_filter = Some((whole, left, backend.score_revision()));
    }

    /// Render the MuseScore-style editor workspace.
    pub fn ui(&mut self, ui: &mut egui::Ui, backend: &mut Backend) {
        self.keep_to_shown_part(backend);
        // Top Note Input toolbar strip.
        egui::Panel::top("note_input_panel").show(ui, |ui| {
            let has_selection = !self.score_view.selected_items.is_empty();
            let panels = PanelToggles {
                filter_open: self.show_filter,
                filter_active: !self.selection_filter.is_all_enabled(),
                piano_open: self.show_piano,
                mixer_open: self.show_mixer,
            };
            let actions = self.palette.note_input_bar(ui, has_selection, panels);
            self.filter_button = actions.filter_button;

            if actions.toggle_insert_mode {
                self.toggle_insert_mode(backend);
            }
            if let Some(v) = actions.set_voice {
                self.set_active_voice(v);
                backend.set_status(format!("Switched to Voice {}", v + 1), false);
            }
            if actions.clear_voice_selection {
                let measures: Vec<usize> = if self.score_view.selected_items.is_empty() {
                    vec![self.entry_cursor.measure]
                } else {
                    self.score_view
                        .selected_items
                        .iter()
                        .map(|a| a.measure)
                        .collect()
                };
                if backend.clear_voice_in_measures(
                    self.entry_cursor.part,
                    self.entry_cursor.staff,
                    self.palette.active_voice,
                    &measures,
                ) {
                    self.score_view.clear_selection();
                }
            }
            if actions.clear_voice_all
                && backend.clear_voice_all(
                    self.entry_cursor.part,
                    self.entry_cursor.staff,
                    self.palette.active_voice,
                )
            {
                self.score_view.clear_selection();
            }
            if actions.hide_empty_rests {
                backend.hide_empty_voice_rests(
                    self.entry_cursor.part,
                    self.entry_cursor.staff,
                    self.palette.active_voice,
                );
            }
            if actions.toggle_filter {
                self.show_filter = !self.show_filter;
            }
            if actions.toggle_piano {
                self.show_piano = !self.show_piano;
            }
            if actions.toggle_mixer {
                self.show_mixer = !self.show_mixer;
            }
            if actions.toggle_tie && has_selection && self.selection_filter.ties {
                let items = self.filtered_selection(backend);
                backend.toggle_notes_tie(&items);
            }
            if actions.toggle_slur && has_selection {
                self.toggle_slur_on_selection(backend);
            }
            if actions.toggle_triplet && has_selection {
                self.apply_triplet(backend);
            }
            if actions.beam_join && has_selection {
                let items = self.filtered_selection(backend);
                backend.beam_notes_together(&items);
            }
            if actions.beam_break && has_selection {
                let items = self.filtered_selection(backend);
                backend.set_notes_beam(&items, ruscore_core::BeamState::Begin);
            }
            if actions.beam_auto && has_selection {
                let items = self.filtered_selection(backend);
                backend.set_notes_beam(&items, ruscore_core::BeamState::None);
            }
            if actions.delete_selected {
                self.delete_selected(backend);
            }
            if let Some((dur, dots)) = actions.duration_changed {
                if has_selection {
                    let items = self.filtered_selection(backend);
                    self.apply_duration_to_addrs(backend, &items, dur, dots);
                }
            }
        });

        // Mixer (F10), under everything else so that it has the whole width.
        if self.show_mixer {
            egui::Panel::bottom("mixer_panel")
                .resizable(false)
                .show(ui, |ui| mixer_panel(ui, backend));
        }

        // Left Palettes sidebar (F9).
        if self.show_palettes {
            egui::Panel::left("palettes_panel")
                .default_size(220.0)
                .size_range(170.0..=320.0)
                .show(ui, |ui| {
                    let selected = self.filtered_selection(backend);
                    let heads = selected
                        .iter()
                        .map(|a| {
                            let some = self.score_view.selected_pitches_for(a);
                            (a.clone(), some.map(<[usize]>::to_vec))
                        })
                        .collect();
                    let mut at = selected.first().unwrap_or(&self.entry_cursor).clone();
                    let mut bar = selected.iter().map(|a| a.measure).min().unwrap_or(0);
                    if let Some(sign) = self.score_view.selected_signature() {
                        bar = sign.measure;
                        at = NoteAddr {
                            part: sign.part,
                            staff: sign.staff,
                            measure: bar,
                            voice: 0,
                            note: 0,
                        };
                    }
                    let place = self.note_ids(backend);
                    let bars = backend.score().measure_count();
                    let signs = self.score_view.selected_signatures();
                    let (notes, text) = (selected.as_slice(), String::new());
                    let picked = self.score_view.selected_bracket();
                    let target = Target { notes, signs, picked, heads, at, bar, text };
                    self.palette.palettes_panel(ui, backend, target);
                    if backend.score().measure_count() != bars {
                        self.follow_notes(backend, &place);
                    }
                });
        }

        // Right Properties / Inspector sidebar (F8).
        if self.show_inspector {
            egui::Panel::right("inspector_panel")
                .default_size(265.0)
                .size_range(210.0..=380.0)
                .show(ui, |ui| {
                    let count = self.score_view.selected_items.len();
                    let primary = self.score_view.selected.clone();
                    let place = match (self.score_view.selected_signature(), &primary) {
                        (Some(sign), _) => Some((sign.part, sign.staff)),
                        (None, Some(note)) => Some((note.part, note.staff)),
                        (None, None) => backend.shown_part().map(|part| (part, 0)),
                    };
                    self.inspector.set_selection_count(count, primary);
                    self.inspector.follow_staff(place);
                    self.inspector.ui(ui, backend);
                });
        }

        // An instrument may just have been added or deleted.
        self.keep_to_shown_part(backend);
        // Sync caret/ghost/voice-dimming + live playback highlight before drawing canvas.
        self.score_view.set_editor_overlay(
            self.palette.note_input_active,
            self.palette.insert_mode,
            self.palette.active_voice,
            Some(self.entry_cursor.clone()),
        );
        let (accidental, duration, dots, is_rest) = self.palette.params();
        self.score_view.set_entry_note(EntryNote { duration, dots, accidental, is_rest });
        let string_cursor = self.tab_cursor_on_page(backend);
        self.score_view.set_string_cursor(string_cursor);
        self.score_view
            .set_active_playback(backend.active_playback_addrs());

        // Optional Virtual Piano strip (toggle with P or toolbar Piano button).
        if self.show_piano {
            egui::Panel::bottom("virtual_piano_panel")
                .resizable(false)
                .show(ui, |ui| {
                    let on_drums = backend
                        .score()
                        .parts
                        .get(self.entry_cursor.part)
                        .is_some_and(is_kit_part);
                    if on_drums {
                        self.show_drum_pads(ui, backend);
                    } else {
                        self.show_piano_keyboard(ui, backend);
                    }
                });
        }

        // Center Score canvas.
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                self.score_view.ui(ui, backend);
            });

        // Floating Selection Filter dialog (F6).
        let filter_before = self.selection_filter.clone();
        if self.show_filter {
            let mut open = self.show_filter;
            let mut window = egui::Window::new("Selection filter").title_bar(false);
            // Open below its button; after that it stays where it is dragged.
            if !std::mem::replace(&mut self.filter_was_open, true) {
                if let Some(button) = self.filter_button {
                    window = window.current_pos(button.left_bottom() + egui::vec2(0.0, 6.0));
                }
            }
            window
                .resizable(false)
                .default_width(300.0)
                .show(ui.ctx(), |ui| {
                    ui.horizontal(|ui| {
                        ui.heading("Selection filter");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Close").on_hover_text("F6").clicked() {
                                open = false;
                            }
                        });
                    });
                    ui.add_space(8.0);
                    let filter = &mut self.selection_filter;
                    let hint = |ui: &mut egui::Ui, title: &str, text: &str| {
                        crate::widgets::controls::section_title(ui, title);
                        let muted = Theme::muted_text(ui.visuals());
                        ui.label(egui::RichText::new(text).size(12.0).color(muted));
                    };
                    hint(ui, "Select", "What a range, a dragged box and Ctrl+A pick up");
                    egui::Grid::new("filter_select").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
                        ui.checkbox(&mut filter.notes, "Notes");
                        ui.checkbox(&mut filter.voices[0], "Voice 1");
                        ui.end_row();
                        ui.checkbox(&mut filter.rests, "Rests");
                        ui.checkbox(&mut filter.voices[1], "Voice 2");
                        ui.end_row();
                        ui.checkbox(&mut filter.grace_notes, "Grace notes");
                        ui.checkbox(&mut filter.voices[2], "Voice 3");
                        ui.end_row();
                        ui.label("");
                        ui.checkbox(&mut filter.voices[3], "Voice 4");
                        ui.end_row();
                    });
                    ui.add_space(8.0);
                    hint(ui, "Copy with the notes", "What Cut and Copy take along");
                    egui::Grid::new("filter_copy").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
                        let marks = [
                            (&mut filter.dynamics, "Dynamics"),
                            (&mut filter.hairpins, "Hairpins"),
                            (&mut filter.articulations, "Articulations"),
                            (&mut filter.ornaments, "Ornaments"),
                            (&mut filter.ties, "Ties"),
                            (&mut filter.slurs, "Slurs"),
                            (&mut filter.lyrics, "Lyrics"),
                            (&mut filter.chord_symbols, "Chord symbols"),
                            (&mut filter.fingering, "Fingering"),
                            (&mut filter.lines, "Octave & pedal lines"),
                        ];
                        for (index, (on, label)) in marks.into_iter().enumerate() {
                            ui.checkbox(on, label);
                            if index % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("All").clicked() {
                            *filter = SelectionFilter::all(true);
                        }
                        if ui.button("None").clicked() {
                            *filter = SelectionFilter::all(false);
                        }
                        let count = self.score_view.selected_items.len();
                        let muted = Theme::muted_text(ui.visuals());
                        ui.label(egui::RichText::new(format!("{count} selected")).color(muted));
                    });
                });
            self.show_filter = open;
        }
        self.filter_was_open = self.show_filter;
        if self.selection_filter != filter_before {
            self.refilter_selection(backend);
        }

        // Process Shift+Drag rectangular marquee selection.
        if let Some(mut marquee) = self.score_view.take_marquee() {
            marquee.addrs = self.passing(backend, &marquee.addrs);
            if marquee.additive {
                let mut items = self.score_view.selected_items.clone();
                for a in marquee.addrs {
                    if !items.contains(&a) {
                        items.push(a);
                    }
                }
                let primary = items.last().cloned();
                self.score_view.set_multi_selection(items, primary);
            } else {
                let primary = marquee.addrs.last().cloned();
                if let Some(first) = marquee.addrs.first().cloned() {
                    self.score_view.selection_anchor = Some(first);
                }
                self.score_view.set_multi_selection(marquee.addrs, primary);
            }
            if let Some(p) = self.score_view.selected.clone() {
                self.entry_cursor = p;
            }
        }

        // Process clicks on the score sheet (MuseScore: Click, Ctrl+Click, Shift+Click).
        if let Some(click) = self.score_view.take_click() {
            let target = click
                .hit
                .clone()
                .or(click.nearest)
                .unwrap_or_else(|| self.entry_cursor.clone());

            if self.palette.note_input_active && !click.modifiers.ctrl && !click.modifiers.command && !click.modifiers.shift {
                self.entry_cursor = target.clone();
                // A tab note needs a fret, so a click there only picks the slot and string.
                let string = self.score_view.snap_string_at(click.svg_pos, backend.score());
                if let Some((_, string)) = string {
                    self.set_string(string);
                    self.score_view.set_single_selection(Some(target));
                } else {
                    self.place_note_at_click(click.svg_pos, target, backend);
                }
            } else if click.modifiers.shift
                && self.extend_clefs(backend, click.signature.map_or((target.part, target.staff), |s| (s.part, s.staff)))
            {
                self.entry_cursor = target;
            } else if click.modifiers.shift {
                if let Some(anchor) = self.score_view.selection_anchor.clone() {
                    self.select_range(backend, &anchor, &target);
                } else {
                    self.score_view.set_single_selection(Some(target.clone()));
                }
                self.entry_cursor = target;
            } else if click.modifiers.ctrl || click.modifiers.command {
                if let Some(hit) = click.hit {
                    self.score_view
                        .toggle_pitch_in_selection(hit.clone(), click.pitch_index);
                    self.entry_cursor = hit;
                } else if let Some(sign) = click.signature {
                    self.score_view.toggle_signature(sign);
                    self.tell_about_clefs(backend);
                }
            } else if let Some(hit) = click.hit {
                self.score_view
                    .set_single_notehead_selection(hit.clone(), click.pitch_index);
                self.follow_selected_string(backend, &hit, click.pitch_index);
                backend.preview_addr(&hit);
                self.entry_cursor = hit;
            } else if let Some(sign) = click.signature {
                self.score_view.select_signature(sign);
                let name = match sign.kind {
                    SignatureKind::Clef => "Clef",
                    SignatureKind::Key => "Key signature",
                    SignatureKind::Time => "Time signature",
                };
                let remove = if sign.measure > 0 { ", or press Delete to remove it" } else { "" };
                let bar = sign.measure + 1;
                backend.set_status(
                    format!("{name} from bar {bar}: pick another in the palette{remove}"),
                    false,
                );
            } else if let Some(span) = click.bracket {
                self.score_view.select_bracket(span);
                let told = match bracket_span(backend.score(), &span.ends()) {
                    Ok(_) => "Bracket: pick another in the palette, or press Delete to remove it",
                    Err(why) => why,
                };
                backend.set_status(told, false);
            } else if let Some(word) = click.lyric {
                self.entry_cursor = word.0.clone();
                // The box for lyrics has the first verse only.
                let edit = if word.1 == 1 { ", or Ctrl+L to edit it" } else { "" };
                self.score_view.select_lyric(word);
                backend.set_status(format!("Lyric: press Delete to remove it{edit}"), false);
            } else {
                self.score_view.clear_selection();
                self.entry_cursor = target;
            }
        }

        if let Some(req) = self.score_view.take_context_request() {
            let target = req.hit.clone().or(req.nearest.clone());
            if let Some(hit) = req.hit {
                // Preserve an existing multi-selection when right-clicking one of its items.
                if !self.score_view.selected_items.contains(&hit) {
                    self.score_view
                        .set_single_notehead_selection(hit.clone(), req.pitch_index);
                    self.entry_cursor = hit;
                }
            }
            self.context_menu = Some((req.screen_pos, target));
        }

        self.show_context_menu(ui.ctx(), backend);
        self.show_lyric_editor(ui.ctx(), backend);
    }

    fn open_lyric_editor(&mut self, backend: &Backend, addr: NoteAddr) {
        let existing = backend
            .app()
            .note_at(&addr)
            .and_then(|n| n.lyric.as_ref())
            .map(|l| l.text.clone())
            .unwrap_or_default();
        self.score_view.set_single_selection(Some(addr.clone()));
        self.entry_cursor = addr.clone();
        self.lyric_editor = Some(LyricEditorState {
            addr,
            text: existing.clone(),
            was: existing,
            in_word: false,
            needs_focus: true,
        });
    }

    fn step_lyric_addr(backend: &Backend, from: &NoteAddr, forward: bool) -> Option<NoteAddr> {
        let staff = backend
            .score()
            .parts
            .get(from.part)?
            .staves
            .get(from.staff)?;
        let mut all = Vec::new();
        for (mi, m) in staff.measures.iter().enumerate() {
            if let Some(voice) = m.voices.get(from.voice) {
                for (ni, n) in voice.iter().enumerate() {
                    if !n.is_rest {
                        all.push(NoteAddr {
                            part: from.part,
                            staff: from.staff,
                            measure: mi,
                            voice: from.voice,
                            note: ni,
                        });
                    }
                }
            }
        }
        let idx = all.iter().position(|a| a == from)?;
        if forward {
            all.get(idx + 1).cloned()
        } else {
            idx.checked_sub(1).and_then(|i| all.get(i).cloned())
        }
    }

    fn show_lyric_editor(&mut self, ctx: &egui::Context, backend: &mut Backend) {
        let Some(mut state) = self.lyric_editor.take() else {
            return;
        };
        self.lyric_editor_had_keys = true;

        let anchor_pos = if let Some(r) = self.score_view.note_screen_rect(&state.addr) {
            egui::pos2((r.center().x - 48.0).max(8.0), r.bottom() + 26.0)
        } else {
            ctx.content_rect().center()
        };

        let (esc, enter, tab, shift, left, right) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::Enter),
                i.key_pressed(egui::Key::Tab),
                i.modifiers.shift,
                i.key_pressed(egui::Key::ArrowLeft),
                i.key_pressed(egui::Key::ArrowRight),
            )
        });

        let mut close_editor = esc;
        let in_word = state.in_word;
        let mut typed_end = false;
        let mut commit_action: Option<(&'static str, bool, Option<bool>)> = None; // (syllabic, extend, step_forward)

        let area_resp = egui::Area::new(egui::Id::unique("inline_lyric_editor"))
            .order(egui::Order::Foreground)
            .fixed_pos(anchor_pos)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .stroke(egui::Stroke::new(1.5, Theme::ACCENT))
                    .inner_margin(egui::Margin::symmetric(6, 4))
                    .show(ui, |ui| {
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut state.text)
                                .desired_width(92.0)
                                .hint_text("lyric"),
                        );
                        if state.needs_focus {
                            resp.request_focus();
                            state.needs_focus = false;
                        }
                        ui.label(
                            egui::RichText::new("Space next · - syl · _ ext · Esc")
                                .small()
                                .color(Theme::muted_text(ui.visuals())),
                        );
                    });
            });

        // Detect delimiter typed directly into the lyric field.
        if !close_editor {
            if let Some(stripped) = state.text.strip_suffix(' ') {
                state.text = stripped.to_string();
                let syl = if state.in_word { "end" } else { "single" };
                state.in_word = false;
                typed_end = true;
                commit_action = Some((syl, false, Some(true)));
            } else if let Some(stripped) = state.text.strip_suffix('-') {
                state.text = stripped.to_string();
                let syl = if state.in_word { "middle" } else { "begin" };
                state.in_word = true;
                typed_end = true;
                commit_action = Some((syl, false, Some(true)));
            } else if let Some(stripped) = state.text.strip_suffix('_') {
                state.text = stripped.to_string();
                let syl = if state.in_word { "end" } else { "single" };
                state.in_word = false;
                typed_end = true;
                commit_action = Some((syl, true, Some(true)));
            } else if enter {
                let syl = if state.in_word { "end" } else { "single" };
                state.in_word = false;
                commit_action = Some((syl, false, None));
                close_editor = true;
            } else if tab && !shift {
                let syl = if state.in_word { "end" } else { "single" };
                commit_action = Some((syl, false, Some(true)));
            } else if tab && shift {
                commit_action = Some(("single", false, Some(false)));
            } else if right && state.text.is_empty() {
                commit_action = Some(("single", false, Some(true)));
            } else if left && state.text.is_empty() {
                commit_action = Some(("single", false, Some(false)));
            } else if ctx.input(|i| i.pointer.any_click()) {
                if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                    if !area_resp.response.rect.contains(pos) {
                        let syl = if state.in_word { "end" } else { "single" };
                        commit_action = Some((syl, false, None));
                        close_editor = true;
                    }
                }
            }
        }

        if let Some((syl, extend, step_dir)) = commit_action {
            let trimmed = state.text.trim();
            if trimmed.is_empty() {
                if !state.was.is_empty() {
                    backend.remove_lyrics(&[(state.addr.clone(), 1)]);
                }
            } else if typed_end || in_word || trimmed != state.was {
                // Only looking at a word leaves its hyphen or line as it is.
                backend.set_lyric_full(&state.addr, Some(trimmed.to_string()), syl, extend, Some(1));
            }
            if let Some(forward) = step_dir {
                if let Some(next_addr) = Self::step_lyric_addr(backend, &state.addr, forward) {
                    let next_text = backend
                        .app()
                        .note_at(&next_addr)
                        .and_then(|n| n.lyric.as_ref())
                        .map(|l| l.text.clone())
                        .unwrap_or_default();
                    self.score_view
                        .set_single_selection(Some(next_addr.clone()));
                    self.entry_cursor = next_addr.clone();
                    state.addr = next_addr;
                    state.was = next_text.clone();
                    state.text = next_text;
                    state.needs_focus = true;
                } else {
                    close_editor = true;
                }
            }
        }

        if !close_editor {
            self.lyric_editor = Some(state);
        }
    }

    fn show_context_menu(&mut self, ctx: &egui::Context, backend: &mut Backend) {
        let Some((pos, target)) = self.context_menu.clone() else {
            return;
        };
        let mut close_menu = ctx.input(|i| i.key_pressed(egui::Key::Escape));

        let multi = self.score_view.selected_items.len() > 1;
        let single_note = if !multi {
            self.score_view
                .selected
                .as_ref()
                .and_then(|a| backend.app().note_at(a).cloned())
        } else {
            None
        };
        let is_rest = single_note.as_ref().is_some_and(|n| n.is_rest);
        let is_pitched = single_note.as_ref().is_some_and(|n| !n.is_rest);
        let has_head_sel = self.score_view.has_notehead_selection();
        let active_meas = target
            .as_ref()
            .or(self.score_view.selected.as_ref())
            .map_or(self.entry_cursor.measure, |a| a.measure);
        let active_part = target
            .as_ref()
            .or(self.score_view.selected.as_ref())
            .map_or(self.entry_cursor.part, |a| a.part);
        let active_staff = target
            .as_ref()
            .or(self.score_view.selected.as_ref())
            .map_or(self.entry_cursor.staff, |a| a.staff);
        let measure_count = backend.score().measure_count();

        let area_resp = egui::Area::new(egui::Id::unique("score_context_menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .constrain(true)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(236.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    Theme::flatten_buttons(ui);

                    if multi || is_pitched {
                        if menu_item(ui, "Cut  (Ctrl+X)", false).clicked() {
                            self.cut_selected(backend);
                            close_menu = true;
                        }
                        if menu_item(ui, "Copy  (Ctrl+C)", false).clicked() {
                            self.copy_selected(backend);
                            close_menu = true;
                        }
                    }
                    if menu_item(ui, "Paste  (Ctrl+V)", false).clicked() {
                        self.paste_selected(backend);
                        close_menu = true;
                    }

                    if multi || is_pitched || is_rest {
                        ui.separator();
                    }

                    if multi || is_pitched {
                        if has_head_sel && menu_item(ui, "Remove selected head(s)  (Del)", false).clicked() {
                            self.delete_selected(backend);
                            close_menu = true;
                        }
                        if menu_item(ui, "Toggle tie  (T)", false).clicked() {
                            let items = self.filtered_selection(backend);
                            backend.toggle_notes_tie(&items);
                            close_menu = true;
                        }
                        if menu_item(ui, "Toggle slur  (S)", false).clicked() {
                            self.toggle_slur_on_selection(backend);
                            close_menu = true;
                        }
                        if menu_item(ui, "Enharmonic respell  (J)", false).clicked() {
                            let items = self.filtered_selection(backend);
                            backend.cycle_enharmonic_notes(&items);
                            close_menu = true;
                        }
                        if is_pitched && !multi && menu_item(ui, "Edit lyric  (Ctrl+L)", false).clicked() {
                            if let Some(addr) = self.score_view.selected.clone() {
                                self.open_lyric_editor(backend, addr);
                            }
                            close_menu = true;
                        }
                    }
                    let words: Vec<_> = self
                        .filtered_selection(backend)
                        .into_iter()
                        .filter_map(|addr| Some((verses(backend.app().note_at(&addr)?).collect::<Vec<_>>(), addr)))
                        .flat_map(|(all, addr)| all.into_iter().map(move |verse| (addr.clone(), verse)))
                        .collect();
                    if !words.is_empty() && menu_item(ui, "Delete lyrics", false).clicked() {
                        backend.remove_lyrics(&words);
                        close_menu = true;
                    }
                    if multi || is_pitched || is_rest {
                        let triplet_label = if single_note
                            .as_ref()
                            .is_some_and(|n| n.tuplet.is_some())
                        {
                            "Unwrap triplet  (Ctrl+3)"
                        } else {
                            "Split into triplet  (Ctrl+3)"
                        };
                        if menu_item(ui, triplet_label, false).clicked() {
                            self.apply_triplet(backend);
                            close_menu = true;
                        }
                    }
                    if multi {
                        ui.menu_button("Beam", |ui| {
                            ui.set_width(180.0);
                            if menu_item(ui, "Join selected", false).clicked() {
                                let items = self.filtered_selection(backend);
                                backend.beam_notes_together(&items);
                                close_menu = true;
                            }
                            if menu_item(ui, "Start new beam here", false).clicked() {
                                let items = self.filtered_selection(backend);
                                backend.set_notes_beam(&items, ruscore_core::BeamState::Begin);
                                close_menu = true;
                            }
                            if menu_item(ui, "Reset to auto", false).clicked() {
                                let items = self.filtered_selection(backend);
                                backend.set_notes_beam(&items, ruscore_core::BeamState::None);
                                close_menu = true;
                            }
                        });
                    }
                    if (multi || is_pitched) && menu_item(ui, "Delete  (Del)", false).clicked() {
                        self.delete_selected(backend);
                        close_menu = true;
                    }

                    ui.separator();
                    ui.label(
                        egui::RichText::new(format!("Bar {}", active_meas + 1))
                            .small()
                            .color(Theme::muted_text(ui.visuals())),
                    );
                    if menu_item(ui, "Copy bar", false)
                        .on_hover_text("Copy every voice of this bar")
                        .clicked()
                    {
                        if let Some(json) =
                            backend.copy_measure_json(active_part, active_staff, active_meas)
                        {
                            self.copied_bar = Some(json);
                            backend.set_status(format!("Copied bar {}", active_meas + 1), false);
                        }
                        close_menu = true;
                    }
                    ui.add_enabled_ui(self.copied_bar.is_some(), |ui| {
                        if menu_item(ui, "Paste bar", false)
                            .on_hover_text("Replace this bar with the copied bar")
                            .clicked()
                        {
                            if let Some(json) = self.copied_bar.clone() {
                                backend.paste_measure_json(
                                    active_part,
                                    active_staff,
                                    active_meas,
                                    &json,
                                );
                            }
                            close_menu = true;
                        }
                    });
                    if menu_item(ui, "+ bar after", false).clicked() {
                        backend.add_measure(active_meas);
                        close_menu = true;
                    }
                    if menu_item(ui, "Clear bar", false)
                        .on_hover_text("Clear every voice of this bar on this staff")
                        .clicked()
                    {
                        backend.clear_measures_all_voices(active_part, active_staff, &[active_meas]);
                        close_menu = true;
                    }
                    ui.add_enabled_ui(measure_count > 1, |ui| {
                        if menu_item(ui, "Delete bar", false).clicked() {
                            backend.delete_measure_by_index(active_meas);
                            close_menu = true;
                        }
                    });
                    let (sys_brk, page_brk) = backend
                        .score()
                        .parts
                        .get(active_part)
                        .and_then(|p| p.staves.get(active_staff))
                        .and_then(|s| s.measures.get(active_meas))
                        .map_or((false, false), |m| (m.system_break, m.page_break));
                    if menu_item(ui, "System break  (Enter)", sys_brk).clicked() {
                        backend.set_system_break(active_meas, !sys_brk);
                        close_menu = true;
                    }
                    if menu_item(ui, "Page break  (Ctrl+Enter)", page_brk).clicked() {
                        backend.set_page_break(active_meas, !page_brk);
                        close_menu = true;
                    }

                    let Some(part) = backend.score().parts.get(active_part) else { return };
                    let (staves, kit) = (part.staves.len(), is_kit_part(part));
                    let name = Some(part.name.trim()).filter(|n| !n.is_empty()).unwrap_or("Staff");
                    ui.separator();
                    ui.label(
                        egui::RichText::new(crate::fonts::ui_text(name))
                            .small()
                            .color(Theme::muted_text(ui.visuals())),
                    );
                    if menu_item(ui, "Add staff", false)
                        .on_hover_text("Add an empty staff below this instrument's others")
                        .clicked()
                    {
                        use ruscore_core::Clef;
                        backend.add_staff(active_part, if kit { Clef::Percussion } else { Clef::Treble });
                        close_menu = true;
                    }
                    ui.add_enabled_ui(staves > 1, |ui| {
                        if menu_item(ui, "Delete staff", false)
                            .on_hover_text("Delete the staff that was clicked")
                            .clicked()
                        {
                            if backend.delete_staff(active_part, active_staff) {
                                self.reset_selection();
                            }
                            close_menu = true;
                        }
                    });
                });
            });

        if !close_menu && ctx.input(|i| i.pointer.any_pressed()) {
            let clicked_inside = ctx
                .input(|i| i.pointer.interact_pos())
                .is_some_and(|p| area_resp.response.rect.contains(p));
            if !clicked_inside {
                close_menu = true;
            }
        }
        if close_menu {
            self.context_menu = None;
        }
    }

    pub fn set_visible(&mut self, _visible: bool) {}

    pub(crate) fn target_addr_for_insert(&self) -> NoteAddr {
        self.entry_cursor.clone()
    }

    /// Place a note at the clicked SVG Y position using palette duration/accidental/rest.
    fn place_note_at_click(
        &mut self,
        click_pos: egui::Pos2,
        addr: NoteAddr,
        backend: &mut Backend,
    ) {
        let (alter, duration, dot_count, is_rest) = self.palette.params();
        let mut pitch = self.score_view.snap_pitch_at(click_pos, backend.score());
        if pitch.is_none() && !is_rest {
            return;
        }
        if let Some(pitch) = &mut pitch {
            pitch.alter = self.alter_for(backend, &addr, alter, &pitch.step, pitch.octave);
        }

        self.insert_note_and_advance(backend, addr, pitch, duration, dot_count, is_rest);
    }

    /// The chosen accidental, or what the key signature and the bar so far ask for.
    fn alter_for(
        &self,
        backend: &Backend,
        addr: &NoteAddr,
        chosen: Option<i8>,
        step: &Step,
        octave: i8,
    ) -> i8 {
        let addr = NoteAddr { voice: self.palette.active_voice, ..addr.clone() };
        chosen.unwrap_or_else(|| entry_alter(backend.score(), &addr, step, octave))
    }

    /// The last note before `addr` in the voice being written, however many rests or bars back.
    /// Of a chord, the lowest.
    fn pitch_before<'a>(&self, backend: &'a Backend, addr: &NoteAddr) -> Option<&'a Pitch> {
        let part = backend.score().parts.get(addr.part)?;
        let bars = &part.staves.get(addr.staff)?.measures;
        let voices = bars.iter().enumerate().take(addr.measure + 1).rev();
        let notes = voices.flat_map(|(bar, measure)| {
            let voice = measure.voices.get(self.palette.active_voice).map_or(&[][..], Vec::as_slice);
            let end = if bar == addr.measure { addr.note.min(voice.len()) } else { voice.len() };
            voice[..end].iter().rev()
        });
        notes.filter(|note| !note.is_rest).find_map(|note| note.pitches.iter().min_by_key(|p| p.to_midi()))
    }

    /// The octave that puts a note nearest to the one before it, or to the middle of the staff if
    /// it is the first.
    fn nearest_octave(&self, backend: &Backend, addr: &NoteAddr, step: &Step) -> i8 {
        let near = self.pitch_before(backend, addr).map(pitch_diatonic).unwrap_or_else(|| {
            let staff = backend.score().parts.get(addr.part).and_then(|part| part.staves.get(addr.staff));
            let clef = staff.map(|staff| clef_at_note(staff, addr.measure, self.palette.active_voice, addr.note));
            clef_bottom_diatonic(&clef.unwrap_or(Clef::Treble)) + 4
        });
        let place = pitch_diatonic(&Pitch { step: step.clone(), octave: 0, alter: 0, microtone_cents: 0 });
        (near - place + 3).div_euclid(7).clamp(0, 8) as i8
    }

    /// Say where the next typed note goes, which nothing else shows.
    fn shift_next_note(&mut self, backend: &mut Backend, octaves: i8) {
        let shift = self.palette.shift_octave(octaves);
        let told = match shift {
            0 => "Next typed note: usual octave".to_string(),
            _ => format!(
                "Next typed note: {} octave{} {}",
                shift.abs(),
                if shift.abs() == 1 { "" } else { "s" },
                if shift > 0 { "higher" } else { "lower" },
            ),
        };
        backend.set_status(&told, false);
    }

    /// Enter the note of a typed letter, or a rest if those are being written.
    fn enter_letter(&mut self, backend: &mut Backend, addr: NoteAddr, step: Step) {
        let (alter, duration, dot_count, is_rest) = self.palette.params();
        let shift = self.palette.take_octave_shift();
        // On a drum staff the letters pick kit pieces (B = bass drum, A = snare, ...).
        if let Some(part) = backend.score().parts.get(addr.part).filter(|p| is_kit_part(p)) {
            if !is_rest {
                let Some(piece) = kit_piece_for_letter(part, step.to_char()) else {
                    return;
                };
                let mut note = kit_note(piece, duration);
                note.dot_count = dot_count;
                self.enter_note(backend, addr, note);
                return;
            }
        }
        let octave = (self.nearest_octave(backend, &addr, &step) + shift).clamp(0, 8);
        let alter = self.alter_for(backend, &addr, alter, &step, octave);
        let pitch = Pitch {
            step,
            octave,
            alter,
            microtone_cents: 0,
        };

        self.insert_note_and_advance(backend, addr, Some(pitch), duration, dot_count, is_rest);
    }

    /// Build a note from a written pitch and enter it with [`Self::enter_note`]. On a drum
    /// staff the pitch snaps to the kit piece drawn closest to it.
    pub(super) fn insert_note_and_advance(
        &mut self,
        backend: &mut Backend,
        addr: NoteAddr,
        pitch: Option<Pitch>,
        duration: Duration,
        dot_count: u8,
        is_rest: bool,
    ) {
        let piece = pitch.as_ref().and_then(|p| {
            let part = backend.score().parts.get(addr.part)?;
            nearest_kit_piece(part, p)
        });
        let mut note = match (pitch, piece) {
            _ if is_rest => Note::rest(duration),
            (_, Some(piece)) => kit_note(piece, duration),
            (Some(p), None) => Note::new(p, duration),
            (None, None) => Note::rest(duration),
        };
        note.dot_count = dot_count;
        self.enter_note(backend, addr, note);
    }

    /// Insert/overwrite `note` at `addr`, highlight it, and advance `entry_cursor` forward
    /// (automatically rolling into the next measure when the bar fills up).
    ///
    /// - In **Insert Mode** (`I`): pushes downstream notes forward across barlines with auto-ties.
    /// - In **Overwrite Mode**: replaces only the beats covered without silently losing later notes
    ///   (auto-tying across the barline if a note extends past the end of the bar).
    ///
    /// Returns how many steps undo it: none if it failed, two if a bar was added after it.
    pub(super) fn enter_note(&mut self, backend: &mut Backend, addr: NoteAddr, note: Note) -> usize {
        let target = NoteAddr {
            voice: self.palette.active_voice,
            ..addr
        };
        backend.preview_note(&target, &note);
        let current_voice_len = voice_len_at(backend, &target).unwrap_or(0);
        let insert_pos = target.note.min(current_voice_len);
        let insert_addr = NoteAddr {
            note: insert_pos,
            ..target.clone()
        };

        let length = note.beats();
        let ok = if self.palette.insert_mode {
            backend.insert_note_reflow(&insert_addr, note)
        } else {
            backend.overwrite_note_at(&insert_addr, note)
        };
        let mut steps = 1;
        if !ok {
            return 0;
        }

        // Select the note that was just entered (matches MuseScore).
        self.score_view.set_single_selection(Some(insert_addr.clone()));

        // Go on after everything the note covers: tied over a barline it takes several slots.
        let in_tuplet = backend.app().note_at(&insert_addr).is_some_and(|n| n.tuplet.is_some());
        let mut cursor = insert_addr;
        let mut left = length;
        while let Some((beats, full)) = slot_at(backend.score(), &cursor) {
            left -= beats;
            cursor.note += 1;
            if full {
                cursor.measure += 1;
                cursor.note = 0;
                if cursor.measure >= backend.score().measure_count() {
                    steps += usize::from(backend.append_measure());
                    break;
                }
            }
            // A note in a tuplet is shorter than its value, and always one slot.
            if left <= 1e-6 || in_tuplet {
                break;
            }
        }
        self.entry_cursor = cursor;
        steps
    }

    fn apply_duration_to_addrs(
        &mut self,
        backend: &mut Backend,
        addrs: &[NoteAddr],
        duration: Duration,
        dot_count: u8,
    ) {
        if self.palette.insert_mode && addrs.len() == 1 {
            backend.set_duration_reflow(&addrs[0], duration, dot_count);
        } else {
            backend.set_notes_duration(addrs, duration, dot_count);
        }
    }

    /// Ids of the selected notes and of the one at the entry cursor.
    fn note_ids(&self, backend: &Backend) -> Vec<String> {
        let addrs = self.score_view.selected_items.iter().chain([&self.entry_cursor]);
        addrs.map(|a| backend.app().note_at(a).map_or(String::new(), |n| n.id.clone())).collect()
    }

    /// Point the selection and cursor at the same notes again after bars were rebuilt.
    fn follow_notes(&mut self, backend: &Backend, ids: &[String]) {
        let mut found: Vec<Option<NoteAddr>> = vec![None; ids.len()];
        for (part, p) in backend.score().parts.iter().enumerate() {
            for (staff, s) in p.staves.iter().enumerate() {
                for (measure, m) in s.measures.iter().enumerate() {
                    for (voice, v) in m.voices.iter().enumerate() {
                        for (note, n) in v.iter().enumerate() {
                            for (id, slot) in ids.iter().zip(&mut found) {
                                if *id == n.id && slot.is_none() {
                                    *slot = Some(NoteAddr { part, staff, measure, voice, note });
                                }
                            }
                        }
                    }
                }
            }
        }
        let part = backend.shown_part().unwrap_or(0);
        self.entry_cursor = found.pop().flatten().unwrap_or(NoteAddr { part, ..default_addr() });
        let signs = self.score_view.selected_signatures().to_vec();
        let items: Vec<NoteAddr> = found.into_iter().flatten().collect();
        match items.first().cloned() {
            _ if !signs.is_empty() => self.score_view.select_signatures(signs),
            Some(first) => self.score_view.set_multi_selection(items, Some(first)),
            None => self.score_view.clear_selection(),
        }
    }

    pub(crate) fn delete_selected(&mut self, backend: &mut Backend) {
        if let Some(word) = self.score_view.selected_lyric().cloned() {
            backend.remove_lyrics(&[word]);
            self.score_view.clear_selection();
            return;
        }
        if let Some(span) = self.score_view.selected_bracket() {
            let removed = match bracket_span(backend.score(), &span.ends()) {
                Ok(span) => bracket_on(backend.score(), span)
                    .is_none_or(|symbol| backend.edit("Bracket removed", |app| app.toggle_bracket(span, symbol))),
                Err(why) => {
                    backend.set_status(why, false);
                    false
                }
            };
            if removed {
                self.score_view.clear_selection();
            }
            return;
        }
        let signs = self.score_view.selected_signatures().to_vec();
        if !signs.is_empty() {
            let mut left = signs.clone();
            left.retain(|sign| !backend.remove_signature(*sign));
            if left.len() < signs.len() {
                self.score_view.select_signatures(left);
            }
            return;
        }
        if self.score_view.has_notehead_selection() {
            let entries = self.score_view.selected_pitches.clone();
            let mut whole_notes = Vec::new();
            let mut handled_any = false;
            for addr in &self.score_view.selected_items {
                if let Some((_, pis)) = entries.iter().find(|(a, _)| a == addr) {
                    let pitch_count = backend
                        .app()
                        .note_at(addr)
                        .map_or(0, |n| n.pitches.len());
                    if !pis.is_empty() && pis.len() < pitch_count {
                        if backend.remove_pitches_from_note(addr, pis) {
                            handled_any = true;
                        }
                        continue;
                    }
                }
                whole_notes.push(addr.clone());
            }
            if handled_any {
                self.score_view.selected_pitches.clear();
            }
            if whole_notes.is_empty() {
                return;
            }
            let primary = self
                .score_view
                .selected
                .clone()
                .unwrap_or_else(|| whole_notes[0].clone());
            let ok = if self.palette.insert_mode {
                backend.remove_notes_ripple_cross_bar(&whole_notes)
            } else {
                backend.delete_notes(&whole_notes)
            };
            if ok {
                self.sync_after_delete(backend, primary);
            }
            return;
        }
        let items = self.filtered_selection(backend);
        if items.is_empty() {
            return;
        }
        let primary = self
            .score_view
            .selected
            .clone()
            .unwrap_or_else(|| items[0].clone());
        let ok = if self.palette.insert_mode {
            backend.remove_notes_ripple_cross_bar(&items)
        } else {
            backend.delete_notes(&items)
        };
        if !ok {
            return;
        }
        self.sync_after_delete(backend, primary);
    }

    /// Text-editor Backspace behavior:
    /// - Multi-selection: operates on the selected notes (`OVR` = rest, `INS` = ripple remove).
    /// - Single / caret in Note Input mode: deletes the slot immediately before `entry_cursor`.
    /// - Single in Normal mode: deletes the slot immediately before `selected` (crossing bars).
    fn backspace_note(&mut self, backend: &mut Backend) {
        let view = &self.score_view;
        let sign = view.selected_signature().is_some()
            || view.selected_bracket().is_some()
            || view.selected_lyric().is_some();
        if sign || self.score_view.selected_items.len() > 1 {
            self.delete_selected(backend);
            return;
        }

        let origin = if self.palette.note_input_active {
            self.entry_cursor.clone()
        } else {
            self.score_view
                .selected
                .clone()
                .unwrap_or_else(|| self.entry_cursor.clone())
        };

        let Some(target) = previous_slot_addr(backend.score(), &origin) else {
            return;
        };

        let ok = if self.palette.insert_mode {
            backend.remove_notes_ripple_cross_bar(std::slice::from_ref(&target))
        } else {
            backend.delete_notes(std::slice::from_ref(&target))
        };
        if !ok {
            return;
        }

        // Move caret/selection back to the deleted slot (text-editor feel).
        let new_len = voice_len_at(backend, &target).unwrap_or(0);
        if new_len > 0 {
            let clamped = NoteAddr {
                note: target.note.min(new_len - 1),
                ..target
            };
            self.score_view.set_single_selection(Some(clamped.clone()));
            self.entry_cursor = clamped;
        } else {
            self.score_view.clear_selection();
            self.entry_cursor = NoteAddr { note: 0, ..target };
        }
    }

    fn remove_selected_ripple(&mut self, backend: &mut Backend) {
        let items = self.filtered_selection(backend);
        if items.is_empty() {
            return;
        }
        let primary = self
            .score_view
            .selected
            .clone()
            .unwrap_or_else(|| items[0].clone());
        let ok = if self.palette.insert_mode {
            backend.remove_notes_ripple_cross_bar(&items)
        } else {
            backend.remove_notes_ripple(&items)
        };
        if !ok {
            return;
        }
        self.sync_after_delete(backend, primary);
    }

    /// Keep selection/cursor at the deleted slot (clamped to remaining voice length)
    /// so pressing Left immediately moves to the previous note and re-entry fills the spot.
    fn sync_after_delete(&mut self, backend: &Backend, addr: NoteAddr) {
        let new_len = voice_len_at(backend, &addr).unwrap_or(0);
        if new_len > 0 {
            let clamped = NoteAddr {
                note: addr.note.min(new_len - 1),
                ..addr
            };
            self.score_view.set_single_selection(Some(clamped.clone()));
            self.entry_cursor = clamped;
        } else {
            self.score_view.clear_selection();
            self.entry_cursor = NoteAddr { note: 0, ..addr };
        }
    }

    /// Reach the selected clefs to a staff, given as part and staff.
    fn extend_clefs(&mut self, backend: &mut Backend, (part, staff): (usize, usize)) -> bool {
        let done = self.score_view.extend_clefs(backend.score(), part, staff);
        if done {
            self.tell_about_clefs(backend);
        }
        done
    }

    fn tell_about_clefs(&self, backend: &mut Backend) {
        let count = self.score_view.selected_signatures().len();
        if count > 1 {
            backend.set_status(format!("{count} clefs selected: pick a bracket or a clef in the palette"), false);
        }
    }

    /// Select a continuous range of notes/rests between `anchor` and `target` in score order,
    /// or the same beats of every staff between theirs,
    /// respecting the active `SelectionFilter`.
    fn select_range(&mut self, backend: &Backend, anchor: &NoteAddr, target: &NoteAddr) {
        let all = collect_all_note_addrs(backend.score());
        let (from, to) = ((anchor.part, anchor.staff), (target.part, target.staff));
        if from != to {
            // The same stretch of time on every staff in between.
            let app = backend.app();
            let start = |a: &NoteAddr| {
                let before = (0..a.note).filter_map(|note| app.note_at(&NoteAddr { note, ..a.clone() }));
                (a.measure, before.map(Note::beats).sum::<f64>())
            };
            let (a, b) = (start(anchor), start(target));
            let (first, last) = if a <= b { (a, b) } else { (b, a) };
            let staves = from.min(to)..=from.max(to);
            let inside = |n: &NoteAddr| {
                let at = start(n);
                staves.contains(&(n.part, n.staff))
                    && (at.0, at.1 + 1e-6) >= first
                    && at <= (last.0, last.1 + 1e-6)
            };
            let range: Vec<_> = all.into_iter().filter(inside).collect();
            let range = self.passing(backend, &range);
            self.score_view.selection_anchor = Some(anchor.clone());
            self.score_view.set_multi_selection(range, Some(target.clone()));
            return;
        }
        let Some(ia) = all.iter().position(|a| a == anchor) else {
            self.score_view.set_single_selection(Some(target.clone()));
            return;
        };
        let Some(ib) = all.iter().position(|a| a == target) else {
            self.score_view.set_single_selection(Some(target.clone()));
            return;
        };
        let (lo, hi) = if ia <= ib { (ia, ib) } else { (ib, ia) };
        let range = self.passing(backend, &all[lo..=hi]);
        self.score_view.selection_anchor = Some(anchor.clone());
        self.score_view
            .set_multi_selection(range, Some(target.clone()));
    }

    /// Select every note/rest on the page matching the active `SelectionFilter` (Ctrl+A).
    fn select_all(&mut self, backend: &Backend) {
        let mut all = collect_all_note_addrs(backend.score());
        all.retain(|a| backend.shown_part().is_none_or(|part| a.part == part));
        let all = self.passing(backend, &all);
        if let Some(first) = all.first().cloned() {
            let last = all.last().cloned();
            self.score_view.selection_anchor = Some(first);
            self.score_view.set_multi_selection(all, last);
        }
    }

    /// Move selection & entry cursor left/right, seamlessly crossing measure boundaries.
    /// When `extend_range` is true (Shift+Left/Right), extends selection from `selection_anchor`.
    fn move_selection(&mut self, backend: &Backend, delta: isize, extend_range: bool) {
        // After a note is typed it is selected, and the cursor stands behind it.
        let mut addr = if self.palette.note_input_active && !extend_range {
            self.entry_cursor.clone()
        } else {
            self.current_nav_addr()
        };

        let Some(staff) = backend
            .score()
            .parts
            .get(addr.part)
            .and_then(|p| p.staves.get(addr.staff))
        else {
            return;
        };

        if staff.measures.is_empty() {
            return;
        }
        addr.measure = addr.measure.min(staff.measures.len() - 1);

        if delta < 0 {
            if addr.note > 0 {
                addr.note -= 1;
            } else if addr.measure > 0 {
                addr.measure -= 1;
                let prev_len = staff
                    .measures
                    .get(addr.measure)
                    .and_then(|m| m.voices.get(addr.voice))
                    .map_or(0, Vec::len);
                addr.note = prev_len.saturating_sub(1);
            }
        } else if delta > 0 {
            let cur_len = staff
                .measures
                .get(addr.measure)
                .and_then(|m| m.voices.get(addr.voice))
                .map_or(0, Vec::len);
            if addr.note + 1 < cur_len {
                addr.note += 1;
            } else if addr.measure + 1 < staff.measures.len() {
                addr.measure += 1;
                addr.note = 0;
            }
        }

        self.navigate_to(backend, addr, extend_range);
    }

    fn navigate_to(&mut self, backend: &Backend, target: NoteAddr, extend_range: bool) {
        if extend_range {
            let anchor = self
                .score_view
                .selection_anchor
                .clone()
                .or_else(|| self.score_view.selected.clone())
                .unwrap_or_else(|| target.clone());
            self.select_range(backend, &anchor, &target);
        } else {
            self.score_view.set_single_selection(Some(target.clone()));
        }
        self.entry_cursor = target;
    }

    fn current_nav_addr(&self) -> NoteAddr {
        self.score_view
            .selected
            .clone()
            .unwrap_or_else(|| self.entry_cursor.clone())
    }

    /// Move to the staff above or below, to what sounds there at the same moment.
    /// The top and bottom staves stay where they are, and so does a part shown alone.
    fn move_by_staff(&mut self, backend: &Backend, down: bool) {
        let typing = self.palette.note_input_active;
        let from = if typing { self.entry_cursor.clone() } else { self.current_nav_addr() };
        let score = backend.score();
        let mut staves = Vec::new();
        for (p, part) in score.parts.iter().enumerate() {
            if backend.shown_part().is_none_or(|shown| shown == p) {
                staves.extend((0..part.staves.len()).map(|s| (p, s)));
            }
        }
        let Some(at) = staves.iter().position(|&place| place == (from.part, from.staff)) else {
            return;
        };
        let next = if down { at.checked_add(1) } else { at.checked_sub(1) };
        let Some(&(part, staff)) = next.and_then(|i| staves.get(i)) else {
            return;
        };

        let voices = |part: usize, staff: usize| {
            let staff = score.parts.get(part)?.staves.get(staff)?;
            Some(&staff.measures.get(from.measure)?.voices)
        };
        let Some(there) = voices(part, staff) else { return };
        let is_empty = |voice: usize| there.get(voice).is_none_or(|notes| notes.is_empty());
        // Typing goes on in the same voice, even where it has no notes yet.
        let voice = if is_empty(from.voice) && !typing { 0 } else { from.voice };
        let start: f64 = voices(from.part, from.staff)
            .and_then(|voices| voices.get(from.voice))
            .map_or(0.0, |notes| notes.iter().take(from.note).map(Note::beats).sum());
        let mut note = 0;
        let mut end = 0.0;
        for (i, slot) in there.get(voice).into_iter().flatten().enumerate() {
            if end > start + 1e-6 {
                break;
            }
            note = i;
            end += slot.beats();
        }
        let target = NoteAddr { part, staff, measure: from.measure, voice, note };
        self.navigate_to(backend, target.clone(), false);
        self.follow_selected_string(backend, &target, None);
    }

    fn move_by_bar(&mut self, backend: &Backend, delta: isize, extend_range: bool) {
        let mut addr = self.current_nav_addr();
        let Some(staff) = backend
            .score()
            .parts
            .get(addr.part)
            .and_then(|p| p.staves.get(addr.staff))
        else {
            return;
        };
        if staff.measures.is_empty() {
            return;
        }
        if delta < 0 {
            if addr.measure > 0 {
                addr.measure -= 1;
            }
            addr.note = 0;
        } else if delta > 0 {
            if addr.measure + 1 < staff.measures.len() {
                addr.measure += 1;
            }
            addr.note = 0;
        }
        self.navigate_to(backend, addr, extend_range);
    }

    fn move_to_system_edge(&mut self, backend: &Backend, to_end: bool, extend_range: bool) {
        let mut addr = self.current_nav_addr();
        let Some(staff) = backend
            .score()
            .parts
            .get(addr.part)
            .and_then(|p| p.staves.get(addr.staff))
        else {
            return;
        };
        if staff.measures.is_empty() {
            return;
        }
        let (sys_start, sys_end) = self.score_view.line_of(addr.measure, staff.measures.len());
        if to_end {
            addr.measure = sys_end;
            let len = staff
                .measures
                .get(sys_end)
                .and_then(|m| m.voices.get(addr.voice))
                .map_or(0, Vec::len);
            addr.note = len.saturating_sub(1);
        } else {
            addr.measure = sys_start;
            addr.note = 0;
        }
        self.navigate_to(backend, addr, extend_range);
    }

    fn move_to_score_edge(&mut self, backend: &Backend, to_end: bool, extend_range: bool) {
        let mut addr = self.current_nav_addr();
        let Some(staff) = backend
            .score()
            .parts
            .get(addr.part)
            .and_then(|p| p.staves.get(addr.staff))
        else {
            return;
        };
        if staff.measures.is_empty() {
            return;
        }
        if to_end {
            let last_m = staff.measures.len() - 1;
            addr.measure = last_m;
            let len = staff
                .measures
                .get(last_m)
                .and_then(|m| m.voices.get(addr.voice))
                .map_or(0, Vec::len);
            addr.note = len.saturating_sub(1);
        } else {
            addr.measure = 0;
            addr.note = 0;
        }
        self.navigate_to(backend, addr, extend_range);
    }

    /// MuseScore-compatible keyboard shortcuts.
    /// Typing in a field keeps every key; other focused controls keep the ones that work them.
    pub fn handle_keyboard_input(&mut self, ctx: &egui::Context, backend: &mut Backend) {
        let in_lyrics = std::mem::take(&mut self.lyric_editor_had_keys);
        if in_lyrics || ctx.text_edit_focused() {
            return;
        }

        let (events, ctx_mods, time) = ctx.input(|i| (i.events.clone(), i.modifiers, i.time));
        let mut did_copy = false;
        let mut did_cut = false;
        let mut did_paste = false;
        for event in events {
            self.keep_to_shown_part(backend);
            match &event {
                egui::Event::Copy => {
                    if !did_copy {
                        self.copy_selected(backend);
                        did_copy = true;
                    }
                    continue;
                }
                egui::Event::Cut => {
                    if !did_cut {
                        self.cut_selected(backend);
                        did_cut = true;
                    }
                    continue;
                }
                egui::Event::Paste(text) => {
                    if !did_paste {
                        self.paste_from_text_or_internal(backend, text);
                        did_paste = true;
                    }
                    continue;
                }
                _ => {}
            }
            let egui::Event::Key {
                key,
                physical_key,
                pressed: true,
                modifiers,
                ..
            } = event
            else {
                continue;
            };
            if !key_for_app(ctx, key, modifiers) {
                continue;
            }

            let ctrl = modifiers.command || modifiers.ctrl || ctx_mods.command || ctx_mods.ctrl;
            let shift = modifiers.shift || ctx_mods.shift;
            let is_delete_or_backspace = matches!(key, egui::Key::Delete | egui::Key::Backspace)
                || matches!(physical_key, Some(egui::Key::Delete | egui::Key::Backspace));

            let press = KeyPress {
                key,
                physical: physical_key,
                ctrl,
                alt: modifiers.alt || ctx_mods.alt,
                shift,
                time,
            };
            if self.handle_tab_key(backend, press) {
                continue;
            }

            if ctrl && is_delete_or_backspace {
                self.remove_selected_ripple(backend);
                continue;
            }

            if ctrl {
                if modifiers.alt || ctx_mods.alt {
                    match key {
                        egui::Key::Num1 => {
                            self.set_active_voice(0);
                            continue;
                        }
                        egui::Key::Num2 => {
                            self.set_active_voice(1);
                            continue;
                        }
                        egui::Key::Num3 => {
                            self.set_active_voice(2);
                            continue;
                        }
                        egui::Key::Num4 => {
                            self.set_active_voice(3);
                            continue;
                        }
                        _ => {}
                    }
                }

                match key {
                    egui::Key::A => self.select_all(backend),
                    egui::Key::L => {
                        let addr = self
                            .score_view
                            .selected
                            .clone()
                            .unwrap_or_else(|| self.entry_cursor.clone());
                        self.open_lyric_editor(backend, addr);
                    }
                    egui::Key::S if shift => {
                        Toolbar::save_as_dialog(backend);
                    }
                    egui::Key::S => {
                        Toolbar::save_file_dialog(backend);
                    }
                    egui::Key::C => {
                        if !did_copy {
                            self.copy_selected(backend);
                            did_copy = true;
                        }
                    }
                    egui::Key::V => {
                        if !did_paste {
                            self.paste_selected(backend);
                            did_paste = true;
                        }
                    }
                    egui::Key::X => {
                        if !did_cut {
                            self.cut_selected(backend);
                            did_cut = true;
                        }
                    }
                    egui::Key::Z if shift => {
                        backend.redo();
                    }
                    egui::Key::Z => {
                        backend.undo();
                    }
                    egui::Key::Y => {
                        backend.redo();
                    }
                    egui::Key::B => {
                        backend.append_measure();
                    }
                    egui::Key::Plus | egui::Key::Equals => self.score_view.adjust_zoom(ZOOM_STEP),
                    egui::Key::Minus => self.score_view.adjust_zoom(-ZOOM_STEP),
                    egui::Key::Num0 => self.score_view.reset_zoom(),
                    egui::Key::ArrowUp => {
                        if !self.score_view.selected_items.is_empty() {
                            if !self.transpose_selection(backend, 12) {
                                self.shift_next_note(backend, 1);
                            }
                        } else {
                            self.shift_next_note(backend, 1);
                        }
                    }
                    egui::Key::ArrowDown => {
                        if !self.score_view.selected_items.is_empty() {
                            if !self.transpose_selection(backend, -12) {
                                self.shift_next_note(backend, -1);
                            }
                        } else {
                            self.shift_next_note(backend, -1);
                        }
                    }
                    egui::Key::ArrowLeft => self.move_by_bar(backend, -1, shift),
                    egui::Key::ArrowRight => self.move_by_bar(backend, 1, shift),
                    egui::Key::Home => self.move_to_score_edge(backend, false, shift),
                    egui::Key::End => self.move_to_score_edge(backend, true, shift),
                    egui::Key::Num3 => {
                        self.apply_triplet(backend);
                    }
                    egui::Key::Enter => {
                        let m_idx = self.score_view.selected.as_ref().map_or(0, |a| a.measure);
                        let cur = backend
                            .score()
                            .parts
                            .first()
                            .and_then(|p| p.staves.first())
                            .and_then(|s| s.measures.get(m_idx))
                            .is_some_and(|m| m.page_break);
                        backend.set_page_break(m_idx, !cur);
                    }
                    _ => {}
                }
                continue;
            }

            if !ctrl && (modifiers.alt || ctx_mods.alt) {
                if !shift && matches!(key, egui::Key::ArrowUp | egui::Key::ArrowDown) {
                    self.move_by_staff(backend, key == egui::Key::ArrowDown);
                    continue;
                }
                let steps = match key {
                    egui::Key::Num1 => Some(0),
                    egui::Key::Num2 => Some(1),
                    egui::Key::Num3 => Some(2),
                    egui::Key::Num4 => Some(3),
                    egui::Key::Num5 => Some(4),
                    egui::Key::Num6 => Some(5),
                    egui::Key::Num7 => Some(6),
                    egui::Key::Num8 => Some(7),
                    _ => None,
                };
                if let Some(diatonic_steps) = steps {
                    if let Some(addr) = self.score_view.selected.clone() {
                        backend.add_diatonic_interval_above(&addr, diatonic_steps);
                    }
                    continue;
                }
                continue;
            }

            match key {
                egui::Key::F6 => self.show_filter = !self.show_filter,
                egui::Key::F9 => self.show_palettes = !self.show_palettes,
                egui::Key::F8 => self.show_inspector = !self.show_inspector,
                egui::Key::F10 => self.show_mixer = !self.show_mixer,
                egui::Key::P => self.show_piano = !self.show_piano,
                egui::Key::I => {
                    self.toggle_insert_mode(backend);
                }
                egui::Key::Space => {
                    if backend.is_playing() {
                        backend.stop_audio();
                    } else {
                        let _ = backend.play_score_from(self.score_view.selected.as_ref());
                    }
                }
                egui::Key::Home => {
                    if backend.is_playing() && !shift {
                        backend.stop_audio();
                    } else {
                        self.move_to_system_edge(backend, false, shift);
                    }
                }
                egui::Key::End => self.move_to_system_edge(backend, true, shift),
                egui::Key::J => {
                    let items = self.filtered_selection(backend);
                    if !items.is_empty() {
                        backend.cycle_enharmonic_notes(&items);
                    }
                }
                egui::Key::N => self.palette.note_input_active = !self.palette.note_input_active,
                egui::Key::Escape => {
                    if self.palette.note_input_active {
                        self.palette.note_input_active = false;
                    } else {
                        self.score_view.clear_selection();
                    }
                }
                // Standard MuseScore duration keys: 1=64th, 2=32nd, 3=16th, 4=8th, 5=Quarter, 6=Half, 7=Whole
                egui::Key::Num1 => self.apply_duration_key(backend, Duration::SixtyFourth),
                egui::Key::Num2 => self.apply_duration_key(backend, Duration::ThirtySecond),
                egui::Key::Num3 => self.apply_duration_key(backend, Duration::Sixteenth),
                egui::Key::Num4 => self.apply_duration_key(backend, Duration::Eighth),
                egui::Key::Num5 => self.apply_duration_key(backend, Duration::Quarter),
                egui::Key::Num6 => self.apply_duration_key(backend, Duration::Half),
                egui::Key::Num7 => self.apply_duration_key(backend, Duration::Whole),
                egui::Key::Period => {
                    self.palette.toggle_dot();
                    if !self.palette.note_input_active && !self.score_view.selected_items.is_empty() {
                        let (_, dur, dots, _) = self.palette.params();
                        let items = self.filtered_selection(backend);
                        self.apply_duration_to_addrs(backend, &items, dur, dots);
                    }
                }
                egui::Key::Num0 => {
                    if self.palette.note_input_active {
                        // In MuseScore Note Input mode, `0` inserts one rest of current duration
                        // and advances without locking the user in rest mode.
                        let (_, duration, dot_count, _) = self.palette.params();
                        let target = self.target_addr_for_insert();
                        self.insert_note_and_advance(backend, target, None, duration, dot_count, true);
                    } else if !self.score_view.selected_items.is_empty() {
                        // In Normal mode, `0` turns selected note(s) into same-duration rest(s).
                        self.delete_selected(backend);
                    } else {
                        self.palette.toggle_rest();
                    }
                }
                egui::Key::Minus => self.palette.toggle_accidental(-1),
                egui::Key::Equals if modifiers.shift => self.palette.toggle_accidental(1),
                egui::Key::Plus => self.palette.toggle_accidental(1),
                egui::Key::Equals => self.palette.toggle_accidental(0),
                egui::Key::T => {
                    if !self.score_view.selected_items.is_empty() && self.selection_filter.ties {
                        let items = self.filtered_selection(backend);
                        backend.toggle_notes_tie(&items);
                    }
                }
                egui::Key::S => {
                    self.toggle_slur_on_selection(backend);
                }
                egui::Key::Enter if !self.palette.note_input_active => {
                    let m_idx = self.score_view.selected.as_ref().map_or(0, |a| a.measure);
                    let cur = backend
                        .score()
                        .parts
                        .first()
                        .and_then(|p| p.staves.first())
                        .and_then(|s| s.measures.get(m_idx))
                        .is_some_and(|m| m.system_break);
                    backend.set_system_break(m_idx, !cur);
                }
                egui::Key::Delete => self.delete_selected(backend),
                egui::Key::Backspace => self.backspace_note(backend),
                egui::Key::ArrowUp | egui::Key::ArrowDown
                    if shift && self.score_view.has_notehead_selection() =>
                {
                    self.score_view.expand_notehead_to_chord();
                }
                egui::Key::ArrowUp => {
                    self.transpose_selection(backend, 1);
                }
                egui::Key::ArrowDown => {
                    self.transpose_selection(backend, -1);
                }
                egui::Key::ArrowLeft => self.move_selection(backend, -1, shift),
                egui::Key::ArrowRight => self.move_selection(backend, 1, shift),
                // Chord pitch stacking (Shift+A–G) or sequential note entry (A–G in Note Input mode)
                egui::Key::A | egui::Key::B | egui::Key::C | egui::Key::D | egui::Key::E
                | egui::Key::F | egui::Key::G
                    if shift && self.score_view.selected.is_some() =>
                {
                    let step = key_to_step(&key);
                    if let Some(addr) = self.score_view.selected.clone() {
                        let pitch = self.chord_pitch_for_note(backend, &addr, step);
                        backend.add_pitch_to_note(&addr, pitch);
                    }
                }
                egui::Key::A | egui::Key::B | egui::Key::C | egui::Key::D | egui::Key::E
                | egui::Key::F | egui::Key::G
                    if self.palette.note_input_active || !shift && self.start_by_typing(backend) =>
                {
                    let step = key_to_step(&key);
                    self.enter_letter(backend, self.target_addr_for_insert(), step);
                }
                _ => {}
            }
        }
    }

    fn toggle_insert_mode(&mut self, backend: &mut Backend) {
        self.palette.insert_mode = !self.palette.insert_mode;
        let mut settings = backend.settings().clone();
        settings.insert_mode = self.palette.insert_mode;
        backend.set_settings(settings);
        let told = if self.palette.insert_mode {
            "Insert mode on (reflows across bars)"
        } else {
            "Overwrite mode on"
        };
        backend.set_status(told, false);
    }

    /// Start note input because a note name was typed, unless that is switched off or it is not
    /// clear where the note should go.
    fn start_by_typing(&mut self, backend: &mut Backend) -> bool {
        let view = &self.score_view;
        let sign = view.selected_signature().is_some()
            || view.selected_bracket().is_some()
            || view.selected_lyric().is_some();
        if !backend.settings().type_to_enter || sign || view.selected_items.len() > 1 {
            return false;
        }
        let at = &self.entry_cursor;
        let staff = backend.score().parts.get(at.part).and_then(|part| part.staves.get(at.staff));
        if staff.is_none_or(ruscore_core::tab::is_tab_staff) {
            return false;
        }
        // Without a selection the cursor cannot be seen: never write over a note there.
        if view.selected.is_none() && backend.app().note_at(at).is_some_and(|note| !note.is_rest) {
            backend.set_status("Click the note or rest to start from, then type", false);
            return false;
        }
        self.palette.note_input_active = true;
        backend.set_status("Note input on. Press Esc to stop", false);
        true
    }

    pub(super) fn apply_duration_key(&mut self, backend: &mut Backend, dur: Duration) {
        self.palette.set_duration(dur.clone());
        if !self.palette.note_input_active && !self.score_view.selected_items.is_empty() {
            let (_, _, dots, _) = self.palette.params();
            let items = self.filtered_selection(backend);
            self.apply_duration_to_addrs(backend, &items, dur, dots);
        }
    }

    fn chord_pitch_for_note(&self, backend: &Backend, addr: &NoteAddr, step: Step) -> Pitch {
        let (chosen, ..) = self.palette.params();
        let drum = backend
            .score()
            .parts
            .get(addr.part)
            .and_then(|part| kit_piece_for_letter(part, step.to_char()));
        if let Some(pitch) = drum.and_then(|p| kit_note(p, Duration::Quarter).pitches.pop()) {
            return pitch;
        }
        let pitch = |octave: i8| Pitch {
            step: step.clone(),
            octave,
            alter: chosen.unwrap_or_else(|| entry_alter(backend.score(), addr, &step, octave)),
            microtone_cents: 0,
        };
        let note = backend.app().note_at(addr);
        let Some(top) = note.and_then(|n| n.pitches.iter().max_by_key(|p| p.to_midi())) else {
            return pitch(self.nearest_octave(backend, addr, &step));
        };
        // Place stacked chord pitch above the current top pitch (same octave if higher step, else +1).
        let same = pitch(top.octave);
        if same.to_midi() > top.to_midi() {
            same
        } else {
            pitch((top.octave + 1).clamp(0, 8))
        }
    }

    fn transpose_selection(&mut self, backend: &mut Backend, semitones: i8) -> bool {
        if self.score_view.has_notehead_selection() {
            let entries = self.score_view.selected_pitches.clone();
            let mut whole_notes = Vec::new();
            let mut any_ok = false;
            for addr in &self.score_view.selected_items {
                if let Some((_, pis)) = entries.iter().find(|(a, _)| a == addr) {
                    if !pis.is_empty() {
                        if backend.transpose_pitches_in_note(addr, pis, semitones) {
                            any_ok = true;
                        }
                        continue;
                    }
                }
                whole_notes.push(addr.clone());
            }
            if !whole_notes.is_empty() && backend.transpose_notes(&whole_notes, semitones) {
                any_ok = true;
            }
            if any_ok {
                if let Some(primary) = self.score_view.selected.as_ref() {
                    backend.preview_addr(primary);
                }
            }
            return any_ok;
        }
        let items = self.filtered_selection(backend);
        if items.is_empty() {
            return false;
        }
        let ok = backend.transpose_notes(&items, semitones);
        if ok {
            if let Some(primary) = items.first() {
                backend.preview_addr(primary);
            }
        }
        ok
    }

    /// Drum pads shown in place of the piano while the cursor is on a drum staff.
    fn show_drum_pads(&mut self, ui: &mut egui::Ui, backend: &mut Backend) {
        let target = self.target_addr_for_insert();
        let Some(part) = backend.score().parts.get(target.part) else {
            return;
        };
        ui.label(
            egui::RichText::new(if self.palette.note_input_active {
                "Drum pads (P): click a pad or press its letter to enter a hit"
            } else {
                "Drum pads (P): click to audition (press N to enter notes)"
            })
            .small()
            .color(Theme::muted_text(ui.visuals())),
        );
        let mut hit = None;
        ui.horizontal_wrapped(|ui| {
            for piece in &part.percussion_instruments {
                if piece.staff_position.is_none() {
                    continue;
                }
                let name = piece.name.as_deref().unwrap_or("Percussion");
                let label = match piece.midi_unpitched.and_then(drum_shortcut) {
                    Some(letter) => format!("{name}  ({letter})"),
                    None => name.to_string(),
                };
                let pad = egui::Button::new(label).min_size(egui::vec2(112.0, 34.0));
                if ui.add(pad).clicked() {
                    hit = Some(kit_note(piece, Duration::Quarter));
                }
            }
        });
        if let Some(mut note) = hit {
            if self.palette.note_input_active {
                let (_, duration, dot_count, _) = self.palette.params();
                note.duration = duration;
                note.dot_count = dot_count;
                self.enter_note(backend, target, note);
            } else {
                backend.audition(&target, &note);
            }
        }
    }

    fn show_piano_keyboard(&mut self, ui: &mut egui::Ui, backend: &mut Backend) {
        let black = |midi: u8| matches!(midi % 12, 1 | 3 | 6 | 8 | 10);
        let (low, high) = backend.settings().piano_range;
        let whites = (low..=high).filter(|m| !black(*m)).count();
        let key_w = (ui.available_width() / whites as f32).clamp(18.0, 44.0);
        let key_h = 74.0;

        ui.horizontal(|ui| {
            let range = format!("Piano (P): {} to {}", key_label(low), key_label(high));
            let muted = Theme::muted_text(ui.visuals());
            ui.label(egui::RichText::new(range).small().color(muted))
                .on_hover_text("The range can be changed in Settings");
            let hint = if self.palette.note_input_active {
                "Click key to enter note"
            } else {
                "Click key to audition (press N to enter notes)"
            };
            ui.label(egui::RichText::new(hint).small().color(muted));
        });

        let mut clicked_midi: Option<u8> = None;
        egui::ScrollArea::horizontal().id_salt("piano_keys").show(ui, |ui| {
            let size = egui::vec2(key_w * whites as f32, key_h);
            let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
            // Every key from the left, black ones over the line between their neighbours.
            let mut keys: Vec<(u8, egui::Rect)> = Vec::new();
            let mut x = rect.min.x;
            for midi in low..=high {
                let (left, size) = if black(midi) {
                    (x - key_w * 0.3, egui::vec2(key_w * 0.6, key_h * 0.6))
                } else {
                    x += key_w;
                    (x - key_w, egui::vec2(key_w, key_h))
                };
                keys.push((midi, egui::Rect::from_min_size(egui::pos2(left, rect.min.y), size)));
            }
            // White keys first; black ones lie on top.
            keys.sort_by_key(|(midi, _)| black(*midi));
            if let Some(p) = response.interact_pointer_pos().filter(|_| response.clicked()) {
                clicked_midi = keys.iter().rev().find(|(_, r)| r.contains(p)).map(|(m, _)| *m);
            }
            for (midi, r) in keys {
                let (fill, edge) = if black(midi) {
                    (egui::Color32::from_rgb(32, 34, 38), egui::Color32::BLACK)
                } else {
                    (egui::Color32::WHITE, egui::Color32::from_gray(120))
                };
                let stroke = egui::Stroke::new(1.0, edge);
                ui.painter().rect(r, 2.0, fill, stroke, egui::StrokeKind::Inside);
                if midi % 12 == 0 {
                    ui.painter().text(
                        egui::pos2(r.center().x, r.max.y - 10.0),
                        egui::Align2::CENTER_CENTER,
                        key_label(midi),
                        egui::FontId::proportional(crate::theme::TEXT_HINT),
                        egui::Color32::from_gray(90),
                    );
                }
            }
        });

        if let Some(midi) = clicked_midi {
            let target = self.target_addr_for_insert();
            let key = written_key_fifths(
                backend.score(),
                target.part,
                target.staff,
                target.measure,
            );
            let pitch = spell_in_key(midi, key);
            let (_, duration, dot_count, _) = self.palette.params();
            if self.palette.note_input_active {
                self.insert_note_and_advance(backend, target, Some(pitch), duration, dot_count, false);
            } else {
                backend.audition(&target, &Note::new(pitch, duration));
            }
        }
    }

    fn apply_triplet(&mut self, backend: &mut Backend) {
        let items = self.filtered_selection(backend);
        if items.is_empty() {
            return;
        }
        let was_single_split = items.len() == 1
            && backend
                .app()
                .note_at(&items[0])
                .is_some_and(|n| n.tuplet.is_none());
        let was_pitched = was_single_split
            && backend
                .app()
                .note_at(&items[0])
                .is_some_and(|n| !n.is_rest);

        if !backend.toggle_triplet(&items) {
            return;
        }
        let first = &items[0];
        if was_single_split {
            if let Some(sub_dur) = backend.app().note_at(first).map(|n| n.duration.clone()) {
                self.palette.set_duration(sub_dur);
            }
            if self.palette.note_input_active && was_pitched {
                let next = NoteAddr {
                    note: first.note + 1,
                    ..first.clone()
                };
                self.score_view.set_single_selection(Some(next.clone()));
                self.entry_cursor = next;
            }
        } else {
            // Unwrapped a triplet: clamp selection to valid note index & sync palette duration.
            let max_idx = voice_len_at(backend, first).unwrap_or(1).saturating_sub(1);
            let clamped = NoteAddr {
                note: first.note.min(max_idx),
                ..first.clone()
            };
            if let Some(parent_dur) = backend.app().note_at(&clamped).map(|n| n.duration.clone()) {
                self.palette.set_duration(parent_dur);
            }
            self.score_view.set_single_selection(Some(clamped.clone()));
            self.entry_cursor = clamped;
        }
    }

    fn toggle_slur_on_selection(&mut self, backend: &mut Backend) {
        let mut items = self.filtered_selection(backend);
        if items.is_empty() {
            return;
        }
        items.sort_by_key(|a| (a.part, a.staff, a.measure, a.voice, a.note));
        if items.len() >= 2 {
            let start = items.first().unwrap().clone();
            let end = items.last().unwrap().clone();
            backend.toggle_slur(&start, &end);
        } else {
            let start = items[0].clone();
            if let Some(end) = next_slot_addr(backend.score(), &start) {
                backend.toggle_slur(&start, &end);
            } else {
                backend.set_status("Select 2+ notes or a note followed by another note for a slur", true);
            }
        }
    }
}

impl Default for EditorPage {
    fn default() -> Self {
        Self::new()
    }
}

/// A line of the right-click menu, as wide as the menu. Keys named in brackets after the label
/// are set at the right; `checked` marks something that is switched on.
fn menu_item(ui: &mut egui::Ui, text: &str, checked: bool) -> egui::Response {
    let (label, keys) = text.split_once("  (").unwrap_or((text, ""));
    let size = egui::vec2(ui.available_width(), 26.0);
    let sense = if ui.is_enabled() { egui::Sense::click() } else { egui::Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, checked, label));
    let visuals = ui.visuals();
    if enabled && (response.hovered() || response.has_focus()) {
        ui.painter().rect_filled(rect, 4.0, Theme::ghost_hover(visuals));
    }
    let (text, muted) = (visuals.strong_text_color(), Theme::muted_text(visuals));
    let font = egui::TextStyle::Button.resolve(ui.style());
    let left = rect.left_center() + egui::vec2(8.0, 0.0);
    ui.painter().text(left, egui::Align2::LEFT_CENTER, label, font.clone(), text);
    let right = rect.right_center() - egui::vec2(8.0, 0.0);
    let keys = keys.trim_end_matches(')');
    let keys = ui.painter().text(right, egui::Align2::RIGHT_CENTER, keys, font, muted);
    if checked {
        let c = keys.left_center() - egui::vec2(14.0, 0.0);
        let tick = [egui::vec2(-5.0, 0.0), egui::vec2(-1.5, 3.5), egui::vec2(5.0, -4.0)];
        let stroke = egui::Stroke::new(2.0, Theme::ACCENT);
        ui.painter().add(egui::Shape::line(tick.map(|p| c + p).to_vec(), stroke));
    }
    response
}

/// Name of a white piano key, such as B2 (middle C is C4).
pub(crate) fn key_label(midi: u8) -> String {
    let letter = ["C", "", "D", "", "E", "F", "", "G", "", "A", "", "B"][usize::from(midi % 12)];
    format!("{letter}{}", i16::from(midi / 12) - 1)
}

/// The beats of the note or rest at `addr`, and whether its bar is full up to its end.
fn slot_at(score: &ruscore_core::Score, addr: &NoteAddr) -> Option<(f64, bool)> {
    let staff = score.parts.get(addr.part)?.staves.get(addr.staff)?;
    let voice = staff.measures.get(addr.measure)?.voices.get(addr.voice)?;
    let beats = voice.get(addr.note)?.beats();
    let through: f64 = voice[..=addr.note].iter().map(Note::beats).sum();
    let capacity = staff.measure_beats(addr.measure, &score.settings.time_signature);
    Some((beats, through >= capacity - 1e-6))
}

fn default_addr() -> NoteAddr {
    NoteAddr {
        part: 0,
        staff: 0,
        measure: 0,
        voice: 0,
        note: 0,
    }
}

fn key_to_step(key: &egui::Key) -> Step {
    match key {
        egui::Key::A => Step::A,
        egui::Key::B => Step::B,
        egui::Key::C => Step::C,
        egui::Key::D => Step::D,
        egui::Key::E => Step::E,
        egui::Key::F => Step::F,
        _ => Step::G,
    }
}

fn voice_len_at(backend: &Backend, addr: &NoteAddr) -> Option<usize> {
    backend
        .score()
        .parts
        .get(addr.part)?
        .staves
        .get(addr.staff)?
        .measures
        .get(addr.measure)?
        .voices
        .get(addr.voice)
        .map(Vec::len)
}

/// Return the slot immediately after `addr` in the same `(part, staff, voice)`,
/// crossing forward across measure boundaries.
pub(crate) fn next_slot_addr(score: &ruscore_core::Score, addr: &NoteAddr) -> Option<NoteAddr> {
    let staff = score.parts.get(addr.part)?.staves.get(addr.staff)?;
    let cur_len = staff
        .measures
        .get(addr.measure)?
        .voices
        .get(addr.voice)
        .map_or(0, Vec::len);
    if addr.note + 1 < cur_len {
        return Some(NoteAddr {
            note: addr.note + 1,
            ..addr.clone()
        });
    }
    let mut m = addr.measure + 1;
    while m < staff.measures.len() {
        if let Some(len) = staff.measures[m].voices.get(addr.voice).map(Vec::len) {
            if len > 0 {
                return Some(NoteAddr {
                    measure: m,
                    note: 0,
                    ..addr.clone()
                });
            }
        }
        m += 1;
    }
    None
}

/// Return the slot immediately before `addr` in the same `(part, staff, voice)`,
/// crossing backwards across measure boundaries.
fn previous_slot_addr(score: &ruscore_core::Score, addr: &NoteAddr) -> Option<NoteAddr> {
    let staff = score.parts.get(addr.part)?.staves.get(addr.staff)?;
    if addr.note > 0 {
        return Some(NoteAddr {
            note: addr.note - 1,
            ..addr.clone()
        });
    }
    let mut m = addr.measure;
    while m > 0 {
        m -= 1;
        if let Some(len) = staff
            .measures
            .get(m)
            .and_then(|meas| meas.voices.get(addr.voice))
            .map(Vec::len)
        {
            if len > 0 {
                return Some(NoteAddr {
                    measure: m,
                    note: len - 1,
                    ..addr.clone()
                });
            }
        }
    }
    None
}

fn collect_all_note_addrs(score: &ruscore_core::Score) -> Vec<NoteAddr> {
    let mut out = Vec::new();
    for (p, part) in score.parts.iter().enumerate() {
        for (s, staff) in part.staves.iter().enumerate() {
            // Its notes are the ones on the notation staff above, which every edit also reaches.
            if is_doubled_tab(part, s) {
                continue;
            }
            for (m, measure) in staff.measures.iter().enumerate() {
                for (v, voice) in measure.voices.iter().enumerate() {
                    for n in 0..voice.len() {
                        out.push(NoteAddr {
                            part: p,
                            staff: s,
                            measure: m,
                            voice: v,
                            note: n,
                        });
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruscore_core::deserialize_clipboard_notes;

    #[test]
    fn drum_letters_clicks_arrows_and_triplets_keep_kit_identity() {
        let mut backend = Backend::new();
        backend.new_score();
        let kit = ruscore_core::instruments::preset("drum-kit").unwrap();
        assert!(backend.add_instrument(kit, ""));
        let mut editor = EditorPage::new();
        editor.entry_cursor = NoteAddr {
            part: 1,
            ..default_addr()
        };
        for step in [Step::B, Step::G, Step::A, Step::E] {
            enter_pitch(&mut editor, &mut backend, step);
        }
        let keys = |backend: &Backend| -> Vec<Option<u8>> {
            let part = &backend.score().parts[1];
            part.staves[0].measures[0].voices[0]
                .iter()
                .map(|n| part.percussion_key(n, 0))
                .collect()
        };
        assert_eq!(keys(&backend), [Some(36), Some(42), Some(38), Some(46)]);

        // Up/Down walks the kit, telling closed and open hi-hat apart; undo restores it.
        let at = |note| NoteAddr {
            part: 1,
            note,
            ..default_addr()
        };
        assert!(backend.transpose_notes(&[at(1), at(3)], 1));
        assert_eq!(keys(&backend), [Some(36), Some(46), Some(38), Some(49)]);
        backend.undo();
        assert_eq!(keys(&backend), [Some(36), Some(42), Some(38), Some(46)]);

        assert!(backend.toggle_triplet(&[at(3)]));
        assert_eq!(keys(&backend)[3], Some(46));
        let events =
            ruscore_audio::AudioEngine::compute_events(backend.score(), 1.0, false);
        let played: Vec<(u8, u8)> = events.iter().map(|e| (e.channel, e.pitch_midi)).collect();
        assert_eq!(played, [(9, 36), (9, 42), (9, 38), (9, 46)]);
    }

    #[test]
    fn selection_staff_actions_and_clear_bar_work_on_one_staff() {
        let mut backend = Backend::new();
        backend.new_score();
        assert_eq!(backend.score().parts[0].staves.len(), 1);

        // Add Staff / Delete Staff / Transpose act on the part and staff given (the selected note's).
        assert!(backend.add_staff(0, ruscore_core::Clef::Treble));
        assert_eq!(backend.score().parts[0].staves.len(), 2);
        assert!(backend.set_transpose(0, 1, 2));
        assert_eq!(backend.score().parts[0].staves[1].transpose_semitones, 2);
        assert_eq!(backend.score().parts[0].staves[0].transpose_semitones, 0);
        assert!(backend.delete_staff(0, 1));
        assert_eq!(backend.score().parts[0].staves.len(), 1);

        // Clear Bar goes through the one-undo-step clear of every voice in that bar.
        let rev = backend.score_revision();
        assert!(backend.clear_measures_all_voices(0, 0, &[0]));
        assert!(backend.score_revision() > rev);
        assert!(backend.undo());
    }

    #[test]
    fn instrument_picker_renders_and_drum_pads_enter_hits() {
        let mut backend = Backend::new();
        backend.new_score();
        let kit = ruscore_core::instruments::preset("drum-kit").unwrap();
        assert!(backend.add_instrument(kit, "My Kit"));
        assert_eq!(backend.score().parts[1].name, "My Kit");
        let mut editor = EditorPage::new();
        editor.palette.note_input_active = true;
        editor.entry_cursor.part = 1;

        let ctx = egui::Context::default();
        // Opens every collapsed section, including the instrument picker.
        ctx.memory_mut(|m| m.set_everything_is_visible(true));
        let mut frame = |events: Vec<egui::Event>, inspector: bool| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 700.0),
                )),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                if inspector {
                    editor.inspector.ui(ui, &mut backend);
                } else {
                    editor.show_drum_pads(ui, &mut backend);
                }
            });
            output.textures_delta.clear();
        };
        frame(vec![], true);
        frame(vec![], false);
        let pos = egui::pos2(60.0, 45.0); // first pad: bass drum
        for pressed in [true, false] {
            let click = egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            frame(vec![egui::Event::PointerMoved(pos), click], false);
        }
        let part = &backend.score().parts[1];
        let first = &part.staves[0].measures[0].voices[0][0];
        assert_eq!(part.percussion_key(first, 0), Some(36));
    }

    fn enter_pitch(editor: &mut EditorPage, backend: &mut Backend, step: Step) {
        let addr = editor.target_addr_for_insert();
        editor.enter_letter(backend, addr, step);
    }

    fn pitched_steps_in_measure(backend: &Backend, measure: usize) -> Vec<char> {
        backend.score().parts[0].staves[0].measures[measure].voices[0]
            .iter()
            .filter(|n| !n.is_rest)
            .filter_map(|n| n.pitches.first().map(|p| p.step.to_char()))
            .collect()
    }

    #[test]
    fn typed_notes_follow_the_key_unless_an_accidental_is_chosen() {
        let mut backend = Backend::new();
        assert!(backend.set_key_signature(0, 1));
        let mut editor = EditorPage::new();
        editor.palette.note_input_active = true;
        let ctx = egui::Context::default();
        let press = |editor: &mut EditorPage, backend: &mut Backend, keys: &[egui::Key]| {
            for &key in keys {
                let modifiers = egui::Modifiers::NONE;
                let event = egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
                let input = egui::RawInput { events: vec![event], ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| editor.handle_keyboard_input(ui.ctx(), backend));
                out.textures_delta.clear();
            }
        };
        let bar = |backend: &Backend, bar: usize| -> Vec<(char, i8)> {
            let notes = &backend.score().parts[0].staves[0].measures[bar].voices[0];
            notes.iter().flat_map(|n| &n.pitches).map(|p| (p.step.to_char(), p.alter)).collect()
        };
        use egui::Key::{Equals, Minus, Plus, C, F, G};

        // The key signature gives F sharp.
        press(&mut editor, &mut backend, &[F, G, C, F]);
        assert_eq!(bar(&backend, 0), [('F', 1), ('G', 0), ('C', 0), ('F', 1)]);

        // A natural counts for the rest of the bar, also after it is switched off.
        press(&mut editor, &mut backend, &[Equals, F, Equals, F, Plus, C, Plus, C]);
        assert_eq!(bar(&backend, 1), [('F', 0), ('F', 0), ('C', 1), ('C', 1)]);

        // The next bar starts over. One accidental replaces another.
        press(&mut editor, &mut backend, &[F, C, Plus, Minus, G, Minus, G]);
        assert_eq!(bar(&backend, 2), [('F', 1), ('C', 0), ('G', -1), ('G', -1)]);
        assert_eq!(editor.palette.params().0, None);

        // Stacking a note on a chord follows the key as well.
        let first = NoteAddr { measure: 3, ..default_addr() };
        press(&mut editor, &mut backend, &[C]);
        assert_eq!(editor.chord_pitch_for_note(&backend, &first, Step::F).alter, 1);
    }

    #[test]
    fn typed_notes_go_nearest_to_the_note_before() {
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        editor.palette.note_input_active = true;
        let ctx = egui::Context::default();
        let press = |editor: &mut EditorPage, backend: &mut Backend, keys: &[egui::Key], modifiers| {
            for &key in keys {
                let event = egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
                let input = egui::RawInput { events: vec![event], ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| editor.handle_keyboard_input(ui.ctx(), backend));
                out.textures_delta.clear();
            }
        };
        let bar = |backend: &Backend, bar: usize| -> Vec<String> {
            let notes = &backend.score().parts[0].staves[0].measures[bar].voices[0];
            notes.iter().flat_map(|n| &n.pitches).map(|p| format!("{}{}", p.step.to_char(), p.octave)).collect()
        };
        use egui::Key::{ArrowDown, ArrowUp, Num0, A, B, C, E, F, G};
        let (plain, ctrl) = (egui::Modifiers::NONE, egui::Modifiers::CTRL);

        // The first is nearest to the middle of the staff.
        press(&mut editor, &mut backend, &[G, B, C, E], plain);
        assert_eq!(bar(&backend, 0), ["G4", "B4", "C5", "E5"]);
        // On from the bar before, past a rest, and down as well.
        press(&mut editor, &mut backend, &[Num0, C, A, F], plain);
        assert_eq!(bar(&backend, 1), ["C5", "A4", "F4"]);
        // From where a note was moved to.
        press(&mut editor, &mut backend, &[ArrowUp], ctrl);
        press(&mut editor, &mut backend, &[G], plain);
        assert_eq!((bar(&backend, 1), bar(&backend, 2)), (vec!["C5".into(), "A4".into(), "F5".into()], vec!["G5".into()]));
        // Moving the next note by octaves counts once.
        editor.palette.shift_octave(-2);
        press(&mut editor, &mut backend, &[C, B], plain);
        assert_eq!(bar(&backend, 2), ["G5", "C4", "B3"]);
        press(&mut editor, &mut backend, &[ArrowDown], ctrl);
        press(&mut editor, &mut backend, &[C], plain);
        assert_eq!(bar(&backend, 2), ["G5", "C4", "B2", "C3"]);
    }

    #[test]
    fn the_first_typed_note_is_in_the_middle_of_its_staff() {
        let first = |clef: Clef, step: Step, octaves: i8| {
            let mut backend = Backend::new();
            assert!(backend.set_clefs(&[(0, 0, 0)], clef));
            let mut editor = EditorPage::new();
            if octaves != 0 {
                editor.shift_next_note(&mut backend, octaves);
            }
            enter_pitch(&mut editor, &mut backend, step);
            backend.score().parts[0].staves[0].measures[0].voices[0][0].pitches[0].octave
        };
        assert_eq!(first(Clef::Treble, Step::G, 0), 4);
        assert_eq!(first(Clef::Treble, Step::C, 0), 5);
        assert_eq!(first(Clef::Bass, Step::C, 0), 3);
        assert_eq!(first(Clef::Bass, Step::A, 0), 2);
        assert_eq!(first(Clef::Bass, Step::C, -1), 2);
    }

    #[test]
    fn sequential_note_entry_preserves_order_and_advances_bar() {
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        editor.palette.set_duration(Duration::Quarter);

        enter_pitch(&mut editor, &mut backend, Step::C);
        enter_pitch(&mut editor, &mut backend, Step::D);
        enter_pitch(&mut editor, &mut backend, Step::E);
        enter_pitch(&mut editor, &mut backend, Step::F);

        assert_eq!(pitched_steps_in_measure(&backend, 0), vec!['C', 'D', 'E', 'F']);
        // Bar 1 is now full (4 quarter notes in 4/4); cursor should be at bar 2, slot 0.
        assert_eq!(editor.entry_cursor.measure, 1);
        assert_eq!(editor.entry_cursor.note, 0);

        // Next note lands automatically in measure 2.
        enter_pitch(&mut editor, &mut backend, Step::G);
        assert_eq!(pitched_steps_in_measure(&backend, 1), vec!['G']);
        assert_eq!(editor.entry_cursor.measure, 1);
        assert_eq!(editor.entry_cursor.note, 1);
    }

    #[test]
    fn filling_last_measure_appends_new_measure() {
        let mut backend = Backend::new();
        backend.new_score();
        let mut editor = EditorPage::new();
        editor.palette.set_duration(Duration::Whole);

        let initial_count = backend.score().measure_count();
        editor.entry_cursor = NoteAddr {
            part: 0,
            staff: 0,
            measure: initial_count - 1,
            voice: 0,
            note: 0,
        };

        enter_pitch(&mut editor, &mut backend, Step::C);
        assert_eq!(backend.score().measure_count(), initial_count + 1);
        assert_eq!(editor.entry_cursor.measure, initial_count);
        assert_eq!(editor.entry_cursor.note, 0);
    }

    #[test]
    fn delete_then_left_arrow_selects_previous_note_across_bars() {
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        editor.palette.set_duration(Duration::Quarter);

        enter_pitch(&mut editor, &mut backend, Step::C);
        enter_pitch(&mut editor, &mut backend, Step::D);
        enter_pitch(&mut editor, &mut backend, Step::E);
        enter_pitch(&mut editor, &mut backend, Step::F);
        enter_pitch(&mut editor, &mut backend, Step::G);

        // Currently selected: G at (measure 1, note 0).
        assert_eq!(editor.score_view.selected.as_ref().unwrap().measure, 1);
        assert_eq!(editor.score_view.selected.as_ref().unwrap().note, 0);

        // Delete G, then press Left -> crosses back to F at (measure 0, note 3).
        editor.delete_selected(&mut backend);
        editor.move_selection(&backend, -1, false);
        let sel = editor.score_view.selected.as_ref().unwrap();
        assert_eq!(sel.measure, 0);
        assert_eq!(sel.note, 3);

        // Delete F, then press Left -> moves to E at (measure 0, note 2).
        editor.delete_selected(&mut backend);
        editor.move_selection(&backend, -1, false);
        let sel = editor.score_view.selected.as_ref().unwrap();
        assert_eq!(sel.measure, 0);
        assert_eq!(sel.note, 2);
    }

    #[test]
    fn typing_rest_inserts_single_rest_without_getting_stuck() {
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        editor.palette.set_duration(Duration::Quarter);

        enter_pitch(&mut editor, &mut backend, Step::C);
        let (_, dur, dots, _) = editor.palette.params();
        let target = editor.target_addr_for_insert();
        editor.insert_note_and_advance(&mut backend, target, None, dur, dots, true);
        enter_pitch(&mut editor, &mut backend, Step::D);

        let voice = &backend.score().parts[0].staves[0].measures[0].voices[0];
        assert!(!voice[0].is_rest);
        assert_eq!(voice[0].pitches[0].step, Step::C);
        assert!(voice[1].is_rest);
        assert_eq!(voice[1].duration, Duration::Quarter);
        assert!(!voice[2].is_rest);
        assert_eq!(voice[2].pitches[0].step, Step::D);
    }

    #[test]
    fn multi_selection_ctrl_toggle_shift_range_and_select_all() {
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        editor.palette.set_duration(Duration::Quarter);

        enter_pitch(&mut editor, &mut backend, Step::C);
        enter_pitch(&mut editor, &mut backend, Step::D);
        enter_pitch(&mut editor, &mut backend, Step::E);
        enter_pitch(&mut editor, &mut backend, Step::F);
        enter_pitch(&mut editor, &mut backend, Step::G);

        // Single select note 0 (C), then Ctrl-toggle note 2 (E).
        let n0 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 0 };
        let n2 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 2 };
        let n4 = NoteAddr { part: 0, staff: 0, measure: 1, voice: 0, note: 0 };
        editor.score_view.set_single_selection(Some(n0.clone()));
        editor.score_view.toggle_in_selection(n2.clone());
        assert_eq!(editor.score_view.selected_items.len(), 2);
        // Ctrl-toggle note 2 again removes it.
        editor.score_view.toggle_in_selection(n2.clone());
        assert_eq!(editor.score_view.selected_items, vec![n0.clone()]);

        // Shift range from C (bar 1, note 0) to G (bar 2, note 0) selects all 5 notes.
        editor.select_range(&backend, &n0, &n4);
        assert_eq!(editor.score_view.selected_items.len(), 5);

        // Shift+Left shrinks range to 4 notes.
        editor.move_selection(&backend, -1, true);
        assert_eq!(editor.score_view.selected_items.len(), 4);

        // Ctrl+A selects all notes/rests across the score.
        editor.select_all(&backend);
        assert!(editor.score_view.selected_items.len() >= 5);
    }

    #[test]
    fn edits_on_a_part_reach_only_that_instrument() {
        use ruscore_core::setup::{ScoreSetup, TEMPLATES};
        let template = TEMPLATES.iter().find(|t| t.name == "Jazz Combo").unwrap();
        let setup = ScoreSetup { instruments: template.choices(), bars: 4, ..Default::default() };
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        assert!(backend.new_score_from(&setup));
        let note = Note::new(Pitch::new(Step::G, 4), Duration::Quarter);
        for part in 0..backend.score().parts.len() {
            for measure in 0..4 {
                assert!(backend.overwrite_note_at(&NoteAddr { part, measure, ..default_addr() }, note.clone()));
            }
        }
        let ctx = egui::Context::default();
        let frame = |editor: &mut EditorPage, backend: &mut Backend, events: Vec<egui::Event>| {
            let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0)));
            let input = egui::RawInput { events, screen_rect, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                editor.ui(ui, backend);
                editor.handle_keyboard_input(ui.ctx(), backend);
            });
            output.textures_delta.clear();
        };
        let key = |key, modifiers| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        let plain = |k| key(k, egui::Modifiers::NONE);
        let ctrl = |k| key(k, egui::Modifiers::CTRL);
        let music = |backend: &Backend, part: usize| {
            let staves = &backend.score().parts[part].staves;
            // Typing past the end adds bars to every part.
            let bars = staves.iter().flat_map(|s| s.measures.iter().take(4));
            bars.map(|m| m.voices.clone()).collect::<Vec<_>>()
        };
        use egui::Key::{ArrowUp, Backspace, Delete, End, Num0, Num5, A, D, N, S, T, Z};

        frame(&mut editor, &mut backend, vec![]);
        // Something of another instrument is selected when the part comes up.
        for shown in [2, 0, backend.score().parts.len() - 1] {
            backend.show_part(None);
            frame(&mut editor, &mut backend, vec![ctrl(A)]);
            let everyone = editor.score_view.selected_items.len();
            let before: Vec<_> = (0..backend.score().parts.len()).map(|p| music(&backend, p)).collect();
            let others_untouched = |backend: &Backend| {
                (0..before.len()).all(|p| p == shown || music(backend, p) == before[p])
            };
            backend.show_part(Some(shown));
            for keys in [
                vec![Delete],
                vec![A, D],
                vec![ArrowUp, T, S],
                vec![N, A, D, Num5, Num0, N],
                vec![Backspace, End, Backspace],
            ] {
                frame(&mut editor, &mut backend, keys.into_iter().map(plain).collect());
                assert!(others_untouched(&backend), "part {shown}");
                assert_eq!(editor.entry_cursor.part, shown);
                assert!(editor.score_view.selected_items.iter().all(|a| a.part == shown));
            }
            assert_ne!(music(&backend, shown), before[shown]);
            frame(&mut editor, &mut backend, vec![ctrl(A)]);
            let own = editor.score_view.selected_items.len();
            assert!(own > 0 && own < everyone);
            frame(&mut editor, &mut backend, vec![plain(Delete)]);
            assert!(others_untouched(&backend));
            assert!(music(&backend, shown).iter().flatten().flatten().all(|n| n.is_rest));
            frame(&mut editor, &mut backend, vec![ctrl(Z)]);
            assert!(others_untouched(&backend));
        }

        // Notes of two instruments do not fit on the part of one.
        let from = [0, 1].map(|part| NoteAddr { part, ..default_addr() });
        let passage = ruscore_core::Passage::copy(backend.score(), &from).unwrap();
        let to = NoteAddr { measure: 2, ..default_addr() };
        backend.show_part(Some(0));
        assert!(!backend.paste_passage(&to, &passage, false));
        backend.show_part(None);
        assert!(backend.paste_passage(&to, &passage, false));
    }

    #[test]
    fn deleting_the_shown_instrument_never_moves_the_cursor_into_another_part() {
        use ruscore_core::setup::{ScoreSetup, TEMPLATES};
        let template = TEMPLATES.iter().find(|t| t.name == "Jazz Combo").unwrap();
        let setup = ScoreSetup { instruments: template.choices(), bars: 2, ..Default::default() };
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        assert!(backend.new_score_from(&setup));
        backend.show_part(Some(2));
        editor.keep_to_shown_part(&backend);
        assert_eq!(editor.entry_cursor.part, 2);
        // Another instrument goes: the part stays with its own.
        assert!(backend.delete_part(0));
        assert_eq!(backend.shown_part(), Some(1));
        editor.keep_to_shown_part(&backend);
        assert_eq!(editor.entry_cursor.part, 1);
        // Its own goes: the full score comes back, and undo brings the part back.
        assert!(backend.delete_part(1));
        assert_eq!(backend.shown_part(), None);
        assert!(backend.undo());
        assert_eq!(backend.shown_part(), Some(1));
        // Breaks cannot be seen on a part, so they cannot be set there.
        assert!(!backend.set_system_break(0, true) && !backend.set_page_break(0, true));
        backend.new_score();
        assert_eq!(backend.shown_part(), None);
        assert!(backend.set_system_break(0, true));
    }

    #[test]
    fn a_selected_bracket_is_deleted_and_comes_back() {
        use ruscore_core::brackets::BracketSpan;
        use ruscore_core::PartGroupSymbol::Bracket;
        let mut score = ruscore_core::Score::new("T", 120, 4, 4, 0, 1);
        let part = score.parts[0].clone();
        score.parts.push(part);
        let span = BracketSpan::Parts { first: 0, last: 1 };
        let mut backend = Backend::new();
        backend.edit("load", |app| {
            app.engine_mut().replace_score(score);
            app.toggle_bracket(span, Bracket)
        });
        let mut editor = EditorPage::new();
        editor.score_view.select_bracket(span);
        editor.backspace_note(&mut backend);
        assert_eq!(bracket_on(backend.score(), span), None);
        assert!(editor.score_view.selected_bracket().is_none());
        backend.undo();
        assert_eq!(bracket_on(backend.score(), span), Some(Bracket));
    }

    #[test]
    fn a_range_over_several_staves_keeps_to_the_same_beats() {
        let mut score = ruscore_core::Score::new("T", 120, 4, 4, 0, 3);
        for m in &mut score.parts[0].staves[0].measures {
            m.voices[0] =
                (0..4).map(|_| Note::new(Pitch::new(Step::C, 4), Duration::Quarter)).collect();
        }
        for beats in [Duration::Half, Duration::Eighth] {
            let mut part = score.parts[0].clone();
            let count = if beats == Duration::Half { 2 } else { 8 };
            for m in &mut part.staves[0].measures {
                m.voices[0] =
                    (0..count).map(|_| Note::new(Pitch::new(Step::C, 4), beats.clone())).collect();
            }
            score.parts.push(part);
        }
        let mut backend = Backend::new();
        backend.edit("load", |app| {
            app.engine_mut().replace_score(score);
            app.set_key_from(0, 0)
        });
        let mut editor = EditorPage::new();
        let at = |part, measure, note| NoteAddr { part, staff: 0, measure, voice: 0, note };
        // Beats 3 and 4 of bar 2, picked from the bottom up.
        editor.select_range(&backend, &at(2, 1, 4), &at(0, 1, 3));
        let mut expected = vec![at(0, 1, 2), at(0, 1, 3), at(1, 1, 1)];
        expected.extend([at(2, 1, 4), at(2, 1, 5), at(2, 1, 6)]);
        assert_eq!(editor.score_view.selected_items, expected);
    }

    #[test]
    fn alt_up_and_down_move_between_staves_at_the_same_moment() {
        let mut score = ruscore_core::Score::new("T", 120, 4, 4, 0, 2);
        let fill = |part: &mut ruscore_core::Part, count: usize, duration: Duration| {
            for m in &mut part.staves[0].measures {
                m.voices[0] = (0..count)
                    .map(|_| Note::new(Pitch::new(Step::C, 4), duration.clone()))
                    .collect();
            }
        };
        fill(&mut score.parts[0], 4, Duration::Quarter);
        let mut second = score.parts[0].clone();
        fill(&mut second, 2, Duration::Half);
        let below = second.staves[0].clone();
        second.staves.push(below);
        let mut third = score.parts[0].clone();
        fill(&mut third, 8, Duration::Eighth);
        score.parts.extend([second, third]);
        let mut backend = Backend::new();
        backend.edit("load", |app| {
            app.engine_mut().replace_score(score);
            app.set_key_from(0, 0)
        });
        let before = format!("{:?}", backend.score());

        let ctx = egui::Context::default();
        let mut editor = EditorPage::new();
        let go = |editor: &mut EditorPage, backend: &mut Backend, key| {
            let modifiers = egui::Modifiers::ALT;
            let event =
                egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
            let raw = egui::RawInput { events: vec![event], ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| editor.handle_keyboard_input(ui.ctx(), backend));
            out.textures_delta.clear();
            assert_eq!(editor.score_view.selected.as_ref(), Some(&editor.entry_cursor));
            let at = editor.entry_cursor.clone();
            (at.part, at.staff, at.measure, at.voice, at.note)
        };
        let (up, down) = (egui::Key::ArrowUp, egui::Key::ArrowDown);
        let at = |part, voice, note| NoteAddr { part, staff: 0, measure: 1, voice, note };

        // From beat 4: into the half note sounding then, and on through both staves of that part.
        editor.navigate_to(&backend, at(0, 0, 3), false);
        assert_eq!(go(&mut editor, &mut backend, up), (0, 0, 1, 0, 3));
        assert_eq!(go(&mut editor, &mut backend, down), (1, 0, 1, 0, 1));
        assert_eq!(go(&mut editor, &mut backend, down), (1, 1, 1, 0, 1));
        assert_eq!(go(&mut editor, &mut backend, down), (2, 0, 1, 0, 4));
        assert_eq!(go(&mut editor, &mut backend, down), (2, 0, 1, 0, 4));
        assert_eq!(go(&mut editor, &mut backend, up), (1, 1, 1, 0, 1));

        // A voice with no notes there gives way to the first one, except while typing.
        editor.navigate_to(&backend, at(0, 1, 0), false);
        assert_eq!(go(&mut editor, &mut backend, down), (1, 0, 1, 0, 0));
        editor.palette.note_input_active = true;
        editor.navigate_to(&backend, at(0, 1, 0), false);
        assert_eq!(go(&mut editor, &mut backend, down), (1, 0, 1, 1, 0));

        // While typing, the cursor counts, not the note just typed.
        editor.navigate_to(&backend, at(0, 0, 1), false);
        editor.entry_cursor = at(0, 0, 2);
        assert_eq!(go(&mut editor, &mut backend, down), (1, 0, 1, 0, 1));

        // One part on the page: its neighbours are out of reach.
        editor.palette.note_input_active = false;
        backend.show_part(Some(1));
        editor.navigate_to(&backend, at(1, 0, 0), false);
        assert_eq!(go(&mut editor, &mut backend, up), (1, 0, 1, 0, 0));
        assert_eq!(go(&mut editor, &mut backend, down), (1, 1, 1, 0, 0));
        assert_eq!(go(&mut editor, &mut backend, down), (1, 1, 1, 0, 0));
        assert_eq!(format!("{:?}", backend.score()), before);
    }

    #[test]
    fn a_focused_button_keeps_only_the_keys_that_work_it() {
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        let ctx = egui::Context::default();
        let mut press = |key| {
            let raw = egui::RawInput {
                events: vec![egui::Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| ui.button("Focused").request_focus());
            out.textures_delta.clear();
            assert!(ctx.memory(|m| m.focused()).is_some());
            editor.handle_keyboard_input(&ctx, &mut backend);
            (editor.palette.note_input_active, key_for_app(&ctx, key, egui::Modifiers::NONE))
        };
        assert_eq!(press(egui::Key::N), (true, true));
        assert_eq!(press(egui::Key::Space), (true, false));
    }

    /// Show the editor for a moment, with these keys pressed in it.
    fn press(ctx: &egui::Context, editor: &mut EditorPage, backend: &mut Backend, keys: &[egui::Key]) {
        let key = |&key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let input = egui::RawInput {
            events: keys.iter().map(key).collect(),
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 700.0))),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            editor.ui(ui, backend);
            editor.handle_keyboard_input(ui.ctx(), backend);
        });
        output.textures_delta.clear();
    }

    #[test]
    fn lyrics_are_deleted_in_their_box_and_on_the_page() {
        use egui::Key::{Backspace, Delete, Enter, Tab};
        let (ctx, mut backend, mut editor) = (egui::Context::default(), Backend::new(), EditorPage::new());
        for step in [Step::C, Step::D, Step::E] {
            enter_pitch(&mut editor, &mut backend, step);
        }
        editor.palette.note_input_active = false;
        let at = |note| NoteAddr { note, ..default_addr() };
        backend.set_lyric_full(&at(0), Some("a".into()), "begin", false, Some(1));
        backend.set_lyric_full(&at(1), Some("b".into()), "end", true, Some(1));
        backend.set_lyric_full(&at(1), Some("two".into()), "single", false, Some(2));
        let words = |backend: &Backend| -> Vec<(usize, u8)> {
            let note = |n| backend.app().note_at(&at(n)).unwrap();
            (0..3).flat_map(|n| verses(note(n)).map(move |verse| (n, verse))).collect()
        };

        // Going through the words without changing them leaves them as they are.
        editor.open_lyric_editor(&backend, at(0));
        for keys in [&[][..], &[], &[Tab], &[], &[Enter], &[]] {
            press(&ctx, &mut editor, &mut backend, keys);
        }
        assert!(editor.lyric_editor.is_none());
        let word = |backend: &Backend, n| backend.app().note_at(&at(n)).unwrap().lyric.clone().unwrap();
        assert_eq!(word(&backend, 0).syllabic, "begin");
        assert!(word(&backend, 1).syllabic == "end" && word(&backend, 1).extend);

        // Emptying the box takes the word away, and undo brings it back.
        editor.open_lyric_editor(&backend, at(0));
        for keys in [&[][..], &[], &[Backspace], &[Enter]] {
            press(&ctx, &mut editor, &mut backend, keys);
        }
        assert_eq!(words(&backend), [(1, 1), (1, 2)]);
        backend.undo();
        assert_eq!(words(&backend), [(0, 1), (1, 1), (1, 2)]);

        // A word picked on the page goes without its note, one verse at a time.
        for (key, left) in [(Delete, vec![(0, 1), (1, 1)]), (Backspace, vec![(0, 1)])] {
            let verse = if key == Delete { 2 } else { 1 };
            editor.score_view.select_lyric((at(1), verse));
            press(&ctx, &mut editor, &mut backend, &[key]);
            assert_eq!(words(&backend), left);
            assert!(editor.score_view.selected_lyric().is_none());
        }
        assert!((0..3).all(|n| !backend.app().note_at(&at(n)).unwrap().is_rest));
    }

    #[test]
    fn typing_a_note_name_starts_note_input() {
        use egui::Key::{ArrowLeft, ArrowRight, Escape, C, D, E};
        let (ctx, mut backend, mut editor) = (egui::Context::default(), Backend::new(), EditorPage::new());
        backend.new_score();
        let slot = |backend: &Backend, note: usize| {
            let n = &backend.score().parts[0].staves[0].measures[0].voices[0][note];
            n.pitches.first().map(|p| p.step.clone())
        };
        press(&ctx, &mut editor, &mut backend, &[C, D]);
        assert!(editor.palette.note_input_active);
        assert_eq!((slot(&backend, 0), slot(&backend, 1)), (Some(Step::C), Some(Step::D)));
        // The cursor is behind the last note, and goes one place at a time from there.
        assert_eq!(editor.entry_cursor.note, 2);
        press(&ctx, &mut editor, &mut backend, &[ArrowLeft]);
        assert_eq!(editor.entry_cursor.note, 1);
        press(&ctx, &mut editor, &mut backend, &[ArrowRight]);
        assert_eq!((editor.entry_cursor.measure, editor.entry_cursor.note), (0, 2));

        // Nothing selected: a note that is there is not written over.
        press(&ctx, &mut editor, &mut backend, &[Escape, Escape]);
        editor.entry_cursor = default_addr();
        assert!(editor.score_view.selected.is_none());
        press(&ctx, &mut editor, &mut backend, &[E]);
        assert!(!editor.palette.note_input_active);
        assert_eq!(slot(&backend, 0), Some(Step::C));
        // On a selected one it is.
        editor.score_view.set_single_selection(Some(default_addr()));
        press(&ctx, &mut editor, &mut backend, &[E]);
        assert_eq!(slot(&backend, 0), Some(Step::E));

        // Switched off, letters do nothing until N is pressed.
        let settings = crate::backend::AppSettings { type_to_enter: false, ..backend.settings().clone() };
        backend.set_settings(settings);
        press(&ctx, &mut editor, &mut backend, &[Escape, C]);
        assert!(!editor.palette.note_input_active);
    }

    #[test]
    fn the_page_scrolls_to_the_cursor() {
        use egui::Key::{ArrowRight, End, Home};
        let (ctx, mut backend, mut editor) = (egui::Context::default(), Backend::new(), EditorPage::new());
        backend.new_score();
        while backend.score().measure_count() < 60 {
            backend.append_measure();
        }
        press(&ctx, &mut editor, &mut backend, &[]);
        // End goes to the last bar of the line as it is drawn.
        press(&ctx, &mut editor, &mut backend, &[End]);
        let (_, last) = editor.score_view.line_of(0, 60);
        assert_eq!(editor.entry_cursor.measure, last);
        press(&ctx, &mut editor, &mut backend, &[Home]);
        assert_eq!(editor.entry_cursor.measure, 0);

        let on_screen = |editor: &EditorPage| {
            let rect = editor.score_view.note_screen_rect(&editor.entry_cursor).unwrap();
            (0.0..700.0).contains(&rect.min.y) && (0.0..700.0).contains(&rect.max.y)
        };
        for _ in 0..59 {
            press(&ctx, &mut editor, &mut backend, &[ArrowRight]);
        }
        assert_eq!(editor.entry_cursor.measure, 59);
        for _ in 0..60 {
            press(&ctx, &mut editor, &mut backend, &[]);
        }
        assert!(on_screen(&editor));
        // And back up.
        editor.navigate_to(&backend, default_addr(), false);
        for _ in 0..60 {
            press(&ctx, &mut editor, &mut backend, &[]);
        }
        assert!(on_screen(&editor));
    }

    #[test]
    fn ctrl_delete_and_ctrl_backspace_remove_slot_via_keyboard() {
        for key in [egui::Key::Delete, egui::Key::Backspace] {
            let mut backend = Backend::new();
            let mut editor = EditorPage::new();
            editor.palette.set_duration(Duration::Quarter);

            enter_pitch(&mut editor, &mut backend, Step::C);
            enter_pitch(&mut editor, &mut backend, Step::D);
            enter_pitch(&mut editor, &mut backend, Step::E);
            enter_pitch(&mut editor, &mut backend, Step::F);

            // Select D (index 1).
            editor
                .score_view
                .set_single_selection(Some(NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 1 }));

            let ctx = egui::Context::default();
            let raw = egui::RawInput {
                events: vec![egui::Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::CTRL,
                }],
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |_ui| {});
            out.textures_delta.clear();
            editor.handle_keyboard_input(&ctx, &mut backend);

            let voice = &backend.score().parts[0].staves[0].measures[0].voices[0];
            assert_eq!(voice[0].pitches[0].step, Step::C);
            assert_eq!(voice[1].pitches[0].step, Step::E, "expected E shifted into index 1 for {key:?}");
            assert_eq!(voice[2].pitches[0].step, Step::F);
            assert!(voice[3].is_rest);
        }
    }

    #[test]
    fn backspace_and_delete_follow_text_editor_semantics_in_both_modes() {
        // Note Input + Overwrite: typing C, D, E then Backspace turns E (just typed) into a rest.
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        editor.palette.note_input_active = true;
        editor.palette.insert_mode = false;
        editor.palette.set_duration(Duration::Quarter);
        enter_pitch(&mut editor, &mut backend, Step::C);
        enter_pitch(&mut editor, &mut backend, Step::D);
        enter_pitch(&mut editor, &mut backend, Step::E);

        editor.backspace_note(&mut backend);
        let v = &backend.score().parts[0].staves[0].measures[0].voices[0];
        assert_eq!(v[0].pitches[0].step, Step::C);
        assert_eq!(v[1].pitches[0].step, Step::D);
        assert!(v[2].is_rest);
        assert_eq!(editor.entry_cursor.note, 2);

        // Normal + Overwrite: select D (index 1); Delete turns D into rest; Backspace turns C into rest.
        editor.palette.note_input_active = false;
        editor
            .score_view
            .set_single_selection(Some(NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 1 }));
        editor.delete_selected(&mut backend);
        assert!(backend.score().parts[0].staves[0].measures[0].voices[0][1].is_rest);
        editor.backspace_note(&mut backend);
        assert!(backend.score().parts[0].staves[0].measures[0].voices[0][0].is_rest);

        // Normal + Insert: [C, D, E, F], select E (2):
        // - Backspace removes D and shifts E, F left -> [C, E, F]
        // - Delete removes E (current, now at 1) and shifts F left -> [C, F]
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        editor.palette.set_duration(Duration::Quarter);
        enter_pitch(&mut editor, &mut backend, Step::C);
        enter_pitch(&mut editor, &mut backend, Step::D);
        enter_pitch(&mut editor, &mut backend, Step::E);
        enter_pitch(&mut editor, &mut backend, Step::F);
        editor.palette.note_input_active = false;
        editor.palette.insert_mode = true;
        editor
            .score_view
            .set_single_selection(Some(NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 2 }));

        editor.backspace_note(&mut backend);
        let v = &backend.score().parts[0].staves[0].measures[0].voices[0];
        assert_eq!(v[0].pitches[0].step, Step::C);
        assert_eq!(v[1].pitches[0].step, Step::E);
        assert_eq!(v[2].pitches[0].step, Step::F);

        editor.delete_selected(&mut backend);
        let v = &backend.score().parts[0].staves[0].measures[0].voices[0];
        assert_eq!(v[0].pitches[0].step, Step::C);
        assert_eq!(v[1].pitches[0].step, Step::F);
    }

    #[test]
    fn backspace_crosses_barline_backward_in_note_input_mode() {
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        editor.palette.note_input_active = true;
        editor.palette.insert_mode = false;
        editor.palette.set_duration(Duration::Quarter);
        enter_pitch(&mut editor, &mut backend, Step::C);
        enter_pitch(&mut editor, &mut backend, Step::D);
        enter_pitch(&mut editor, &mut backend, Step::E);
        enter_pitch(&mut editor, &mut backend, Step::F);

        // Bar 1 is now full so entry_cursor is at (measure 1, note 0).
        assert_eq!(editor.entry_cursor.measure, 1);
        assert_eq!(editor.entry_cursor.note, 0);

        // Backspace turns F (measure 0, note 3) into a rest and moves caret back there.
        editor.backspace_note(&mut backend);
        assert!(backend.score().parts[0].staves[0].measures[0].voices[0][3].is_rest);
        assert_eq!(editor.entry_cursor.measure, 0);
        assert_eq!(editor.entry_cursor.note, 3);
    }

    #[test]
    fn changing_the_filter_changes_the_selection_at_once() {
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        editor.palette.set_duration(Duration::Quarter);
        enter_pitch(&mut editor, &mut backend, Step::C);
        enter_pitch(&mut editor, &mut backend, Step::D);
        editor.select_all(&backend);
        let everything = editor.score_view.selected_items.clone();
        let is_rest = |a: &NoteAddr| backend.app().note_at(a).unwrap().is_rest;
        assert!(everything.iter().any(is_rest));

        editor.selection_filter.rests = false;
        editor.refilter_selection(&backend);
        assert_eq!(editor.score_view.selected_items.len(), 2);
        editor.selection_filter.notes = false;
        editor.refilter_selection(&backend);
        assert!(editor.score_view.selected_items.is_empty());
        // Letting them through again brings them back.
        editor.selection_filter = SelectionFilter::default();
        editor.refilter_selection(&backend);
        assert_eq!(editor.score_view.selected_items, everything);

        // A clicked note stays selected and editable whatever the filter says.
        editor.selection_filter.notes = false;
        editor.score_view.set_single_selection(Some(everything[0].clone()));
        assert_eq!(editor.filtered_selection(&backend).len(), 1);
    }

    #[test]
    fn multi_note_json_clipboard_respects_filter_and_pastes_in_both_modes() {
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        editor.palette.set_duration(Duration::Quarter);
        enter_pitch(&mut editor, &mut backend, Step::C);
        enter_pitch(&mut editor, &mut backend, Step::D);

        let a0 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 0 };
        let a1 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 1 };
        backend.set_dynamic(&a0, Some(ruscore_core::Dynamic::F));
        backend.toggle_tie(&a1);

        // Uncheck dynamics & ties in SelectionFilter, then collect clipboard notes.
        editor.selection_filter.dynamics = false;
        editor.selection_filter.ties = false;
        editor.score_view.set_multi_selection(vec![a0, a1], None);

        let payload = editor.clipboard_text(&backend).unwrap();
        let copied = deserialize_clipboard_notes(&payload).unwrap();
        assert_eq!(copied.len(), 2);
        assert!(copied[0].dynamic.is_none());
        assert!(!copied[1].tie_start);

        let parsed = deserialize_clipboard_notes(&payload).unwrap();
        assert_eq!(parsed.len(), 2);

        // Paste into measure 1 in Overwrite mode.
        let target = NoteAddr { part: 0, staff: 0, measure: 1, voice: 0, note: 0 };
        assert!(backend.paste_notes_overwrite(&target, parsed));
        let m1 = &backend.score().parts[0].staves[0].measures[1].voices[0];
        assert_eq!(m1[0].pitches[0].step, Step::C);
        assert_eq!(m1[1].pitches[0].step, Step::D);
    }

    #[test]
    fn a_copied_bar_keeps_its_two_voices() {
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        editor.palette.set_duration(Duration::Quarter);
        let at = |measure, voice, note| NoteAddr { part: 0, staff: 0, measure, voice, note };
        for voice in 0..2 {
            let steps = if voice == 0 { [Step::D, Step::C] } else { [Step::C, Step::D] };
            editor.set_active_voice(voice);
            editor.entry_cursor = at(0, voice, 0);
            for step in steps {
                enter_pitch(&mut editor, &mut backend, step);
            }
        }
        let bar = vec![at(0, 0, 0), at(0, 0, 1), at(0, 1, 0), at(0, 1, 1)];
        editor.score_view.set_multi_selection(bar, None);
        let clip = editor.clipboard_text(&backend).unwrap();
        for insert in [false, true] {
            editor.palette.insert_mode = insert;
            editor.entry_cursor = at(2, 0, 0);
            editor.paste_from_text_or_internal(&mut backend, &clip);
            let step = |voice, note| {
                backend.app().note_at(&at(2, voice, note)).unwrap().pitches[0].step.clone()
            };
            assert_eq!([step(0, 0), step(0, 1)], [Step::D, Step::C]);
            assert_eq!([step(1, 0), step(1, 1)], [Step::C, Step::D]);
        }
    }

    #[test]
    fn chord_stacking_interval_and_enharmonic_cycle_work() {
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        editor.palette.set_duration(Duration::Quarter);
        enter_pitch(&mut editor, &mut backend, Step::C);

        let a0 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 0 };
        // Stack E4 (Shift+E) and G4 (Alt+3 above E4).
        let e4 = editor.chord_pitch_for_note(&backend, &a0, Step::E);
        assert!(backend.add_pitch_to_note(&a0, e4));
        assert!(backend.add_diatonic_interval_above(&a0, 2));

        let chord = backend.app().note_at(&a0).unwrap();
        assert_eq!(chord.pitches.len(), 3);
        assert_eq!(chord.pitches[1].step, Step::E);
        assert_eq!(chord.pitches[2].step, Step::G);

        // Transpose up 1 semitone -> C#4/F4/G#4, then cycle enharmonic -> Db4/F4/Ab4.
        assert!(backend.transpose_notes(std::slice::from_ref(&a0), 1));
        assert!(backend.cycle_enharmonic_notes(std::slice::from_ref(&a0)));
        let respelled = backend.app().note_at(&a0).unwrap();
        assert_eq!(respelled.pitches[0].step, Step::D);
        assert_eq!(respelled.pitches[0].alter, -1);
    }

    #[test]
    fn slur_triplet_and_measure_ops_work() {
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        editor.palette.set_duration(Duration::Eighth);
        enter_pitch(&mut editor, &mut backend, Step::C);
        enter_pitch(&mut editor, &mut backend, Step::D);
        enter_pitch(&mut editor, &mut backend, Step::E);

        let a0 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 0 };
        let a1 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 1 };
        let a2 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 2 };

        // Single-note slur spans to next note; multi-note slur spans first..last
        editor.score_view.selected = Some(a0.clone());
        editor.score_view.selected_items = vec![a0.clone()];
        editor.toggle_slur_on_selection(&mut backend);
        assert!(backend.app().note_at(&a0).unwrap().slur_start);
        assert!(backend.app().note_at(&a1).unwrap().slur_end);

        // Triplet toggle
        assert!(backend.toggle_triplet(&[a0.clone(), a1.clone(), a2.clone()]));
        assert!(backend.app().note_at(&a0).unwrap().tuplet.is_some());

        // Measure copy/paste + barline + break
        let copied = backend.copy_measure_json(0, 0, 0).unwrap();
        assert!(backend.paste_measure_json(0, 0, 1, &copied));
        assert!(backend.set_barline(1, "right", ruscore_core::Barline::Final));
        assert!(backend.set_system_break(1, true));
        assert_eq!(
            backend.score().parts[0].staves[0].measures[1].barline_right,
            ruscore_core::Barline::Final
        );
        assert!(backend.score().parts[0].staves[0].measures[1].system_break);
    }

    #[test]
    fn egui_copy_and_paste_events_work_for_single_note() {
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        editor.palette.set_duration(Duration::Quarter);
        enter_pitch(&mut editor, &mut backend, Step::G);

        let a0 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 0 };
        let a1 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 1 };
        editor.score_view.selected = Some(a0.clone());
        editor.score_view.selected_items = vec![a0];

        editor.copy_selected(&mut backend);
        assert!(editor.internal_clipboard.is_some());

        editor.score_view.selected = Some(a1.clone());
        editor.score_view.selected_items = vec![a1.clone()];
        editor.paste_from_text_or_internal(
            &mut backend,
            editor.internal_clipboard.clone().as_deref().unwrap_or(""),
        );
        let pasted = backend.app().note_at(&a1).unwrap();
        assert!(!pasted.is_rest);
        assert_eq!(pasted.pitches[0].step, Step::G);
    }

    #[test]
    fn a_selected_signature_can_be_changed_and_deleted() {
        use crate::widgets::palette_catalog::Action;
        use ruscore_core::{key_in_force, SignatureAddr};
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        backend.set_key_signature(2, 3);
        let sign = SignatureAddr { kind: SignatureKind::Key, part: 0, staff: 0, measure: 2 };
        editor.score_view.select_signature(sign);
        let target = Target {
            notes: &[],
            signs: &[],
            picked: None,
            heads: Vec::new(),
            at: NoteAddr { part: 0, staff: 0, measure: 2, voice: 0, note: 0 },
            bar: 2,
            text: String::new(),
        };
        assert!(Action::Key(3).is_on(&backend, &target));
        assert!(Action::Key(-2).apply(&mut backend, &target, ""));
        let key = |backend: &Backend, bar| key_in_force(backend.score(), 0, 0, bar);
        assert_eq!((key(&backend, 1), key(&backend, 2)), (0, -2));
        editor.delete_selected(&mut backend);
        assert_eq!(key(&backend, 2), 0);
        assert!(editor.score_view.selected_signature().is_none());
        // The opening one stays, with a reason.
        editor.score_view.select_signature(SignatureAddr { measure: 0, ..sign });
        editor.delete_selected(&mut backend);
        assert!(backend.status_message().is_some());
        assert!(editor.score_view.selected_signature().is_some());
    }

    #[test]
    fn the_selection_follows_its_note_into_other_bars() {
        let mut score = ruscore_core::Score::new("T", 120, 4, 4, 0, 3);
        for m in &mut score.parts[0].staves[0].measures {
            m.voices[0] =
                (0..4).map(|_| Note::new(Pitch::new(Step::C, 4), Duration::Quarter)).collect();
        }
        let mut backend = Backend::new();
        backend.edit("load", |app| {
            app.engine_mut().replace_score(score);
            app.set_key_from(0, 0)
        });
        let mut editor = EditorPage::new();
        let at = NoteAddr { part: 0, staff: 0, measure: 1, voice: 0, note: 1 };
        editor.score_view.set_single_selection(Some(at.clone()));
        let ids = editor.note_ids(&backend);
        let time = ruscore_core::TimeSignature { numerator: 3, denominator: 4 };
        assert!(backend.set_time_signature(0, time, None));
        editor.follow_notes(&backend, &ids);
        // The sixth note of the piece: bar 2, third beat.
        let expected = NoteAddr { measure: 1, note: 2, ..at };
        assert_eq!(editor.score_view.selected_items, [expected]);
    }

    #[test]
    fn delete_selected_chord_notehead_removes_only_that_pitch() {
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        editor.palette.set_duration(Duration::Quarter);
        enter_pitch(&mut editor, &mut backend, Step::C);
        let a0 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 0 };
        let e4 = editor.chord_pitch_for_note(&backend, &a0, Step::E);
        assert!(backend.add_pitch_to_note(&a0, e4));
        assert!(backend.add_diatonic_interval_above(&a0, 2)); // G4

        editor.score_view
            .set_single_notehead_selection(a0.clone(), Some(1)); // E4 notehead selected
        editor.delete_selected(&mut backend);

        let note = backend.app().note_at(&a0).unwrap();
        assert_eq!(note.pitches.len(), 2);
        assert_eq!(note.pitches[0].step, Step::C);
        assert_eq!(note.pitches[1].step, Step::G);
    }

    #[test]
    fn notehead_pitch_change_shift_arrow_and_ctrl_click_work() {
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        editor.palette.set_duration(Duration::Quarter);
        enter_pitch(&mut editor, &mut backend, Step::C);
        enter_pitch(&mut editor, &mut backend, Step::D);
        let a0 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 0 };
        let a1 = NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note: 1 };
        let e5 = editor.chord_pitch_for_note(&backend, &a0, Step::E);
        assert!(backend.add_pitch_to_note(&a0, e5));
        assert!(backend.add_diatonic_interval_above(&a0, 2)); // G5

        // Ctrl+Click when nothing selected selects pitch 0, then Ctrl+Click pitch 2 in SAME chord!
        editor.score_view.clear_selection();
        editor.score_view.toggle_pitch_in_selection(a0.clone(), Some(0));
        editor.score_view.toggle_pitch_in_selection(a0.clone(), Some(2));
        assert_eq!(editor.score_view.selected_items, vec![a0.clone()]);
        assert_eq!(
            editor.score_view.selected_pitches_for(&a0),
            Some([0usize, 2usize].as_slice())
        );

        // Up arrow transposes ONLY pitches 0 and 2 (C5->C#5, G5->G#5), leaving E5 unchanged.
        assert!(editor.transpose_selection(&mut backend, 1));
        let note = backend.app().note_at(&a0).unwrap();
        assert_eq!(note.pitches[0].alter, 1);
        assert_eq!(note.pitches[1].alter, 0);
        assert_eq!(note.pitches[2].alter, 1);

        // Shift+Arrow clears notehead selection so whole chord transposes together.
        editor.score_view.expand_notehead_to_chord();
        assert!(!editor.score_view.has_notehead_selection());
        assert!(editor.transpose_selection(&mut backend, 12));
        let note = backend.app().note_at(&a0).unwrap();
        assert_eq!(note.pitches[0].octave, 6);
        assert_eq!(note.pitches[1].octave, 6);
        assert_eq!(note.pitches[2].octave, 6);

        // Ctrl+Click on another note adds a1 to selection.
        editor.score_view.toggle_pitch_in_selection(a1.clone(), None);
        assert_eq!(editor.score_view.selected_items, vec![a0, a1]);
    }

    #[test]
    fn navigation_shortcuts_bar_line_score_and_extend_work() {
        let mut backend = Backend::new();
        let mut editor = EditorPage::new();
        // Default score has 8 measures (4 per system: bars 0..=3, 4..=7).
        let ctx = egui::Context::default();
        backend.set_bars_per_line(Some(4));
        press(&ctx, &mut editor, &mut backend, &[]);
        editor.score_view.set_single_selection(Some(NoteAddr {
            part: 0,
            staff: 0,
            measure: 2,
            voice: 0,
            note: 0,
        }));

        // Ctrl+Right / Ctrl+Left jump by bar.
        editor.move_by_bar(&backend, 1, false);
        assert_eq!(editor.score_view.selected.as_ref().unwrap().measure, 3);
        editor.move_by_bar(&backend, -1, false);
        assert_eq!(editor.score_view.selected.as_ref().unwrap().measure, 2);

        // Home / End jump to current system start/end (bar 0 / bar 3).
        editor.move_to_system_edge(&backend, false, false);
        assert_eq!(editor.score_view.selected.as_ref().unwrap().measure, 0);
        // Pressing Home again stays on bar 0 (does not jump elsewhere).
        editor.move_to_system_edge(&backend, false, false);
        assert_eq!(editor.score_view.selected.as_ref().unwrap().measure, 0);
        editor.move_to_system_edge(&backend, true, false);
        assert_eq!(editor.score_view.selected.as_ref().unwrap().measure, 3);

        // Ctrl+End / Ctrl+Home jump to score end/start (bar 7 / bar 0).
        editor.move_to_score_edge(&backend, true, false);
        assert_eq!(editor.score_view.selected.as_ref().unwrap().measure, 7);
        editor.move_to_system_edge(&backend, false, false);
        assert_eq!(editor.score_view.selected.as_ref().unwrap().measure, 4);
        editor.move_to_score_edge(&backend, false, false);
        assert_eq!(editor.score_view.selected.as_ref().unwrap().measure, 0);

        // Shift+End extends selection across the first system (bars 0..=3).
        editor.move_to_system_edge(&backend, true, true);
        assert_eq!(editor.score_view.selected_items.len(), 4);
        assert_eq!(editor.score_view.selected.as_ref().unwrap().measure, 3);

        // Explicit system break after bar 1 splits system 0 into bars 0..=1.
        backend.set_system_break(1, true);
        press(&ctx, &mut editor, &mut backend, &[]);
        editor.move_to_score_edge(&backend, false, false);
        editor.move_to_system_edge(&backend, true, false);
        assert_eq!(editor.score_view.selected.as_ref().unwrap().measure, 1);
    }
}
