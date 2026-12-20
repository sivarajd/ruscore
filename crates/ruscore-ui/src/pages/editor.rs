use crate::widgets::inspector::Inspector;
use crate::widgets::palette::Palette;
use crate::widgets::score_view::ScoreView;
use crate::widgets::toolbar::Toolbar;
use crate::{Backend, Theme};
use ruscore_core::{
    deserialize_clipboard_notes, serialize_clipboard_notes, Duration, Note, NoteAddr, Pitch,
    SelectionFilter, Step,
};

/// Main MuseScore-compatible score editor workspace.
///
/// Layout:
/// - Top: Note Input toolbar (N, INS/OVR, durations 1–7, dot, rest, accidentals, tie, del, V1–V4, Filter)
/// - Left (F9): Palettes panel (clefs, time/key sigs, tempo, dynamics, articulations)
/// - Center: ScoreView canvas (insertion caret, ghost note preview, voice dimming, selection highlight)
/// - Right (F8): Properties / Inspector panel (selected note + persistent score structure controls)
pub struct EditorPage {
    palette: Palette,
    inspector: Inspector,
    score_view: ScoreView,
    /// Next insertion position used during sequential note input.
    entry_cursor: NoteAddr,
    pub selection_filter: SelectionFilter,
    pub show_filter: bool,
    pub show_palettes: bool,
    pub show_inspector: bool,
    /// In-app clipboard fallback if OS clipboard is unavailable or empty.
    internal_clipboard: Option<String>,
}

impl EditorPage {
    pub fn new() -> Self {
        Self {
            palette: Palette::new(),
            inspector: Inspector::new(),
            score_view: ScoreView::new(),
            entry_cursor: default_addr(),
            selection_filter: SelectionFilter::default(),
            show_filter: false,
            show_palettes: true,
            show_inspector: true,
            internal_clipboard: None,
        }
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

    fn set_active_voice(&mut self, voice: usize) {
        let v = voice.min(3);
        self.palette.active_voice = v;
        self.entry_cursor.voice = v;
    }

    fn filtered_selection(&self, backend: &Backend) -> Vec<NoteAddr> {
        if self.selection_filter.is_all_enabled() {
            return self.score_view.selected_items.clone();
        }
        self.score_view
            .selected_items
            .iter()
            .filter(|addr| {
                backend
                    .app()
                    .note_at(addr)
                    .is_some_and(|n| self.selection_filter.matches_note(n, addr.voice))
            })
            .cloned()
            .collect()
    }

    /// Render the MuseScore-style editor workspace.
    pub fn ui(&mut self, ui: &mut egui::Ui, backend: &mut Backend) {
        // Top Note Input toolbar strip.
        egui::Panel::top("note_input_panel").show(ui, |ui| {
            let has_selection = !self.score_view.selected_items.is_empty();
            let filter_active = !self.selection_filter.is_all_enabled();
            let actions = self
                .palette
                .note_input_bar(ui, has_selection, filter_active);

            if actions.toggle_insert_mode {
                self.palette.insert_mode = !self.palette.insert_mode;
                backend.set_status(
                    if self.palette.insert_mode {
                        "Insert Mode ON (reflows across bars)"
                    } else {
                        "Overwrite Mode ON"
                    },
                    false,
                );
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
            if actions.add_note {
                self.add_note_from_palette(backend, self.target_addr_for_insert());
            }
            if actions.toggle_tie && has_selection && self.selection_filter.ties {
                let items = self.filtered_selection(backend);
                backend.toggle_notes_tie(&items);
            }
            if actions.toggle_slur && has_selection {
                self.toggle_slur_on_selection(backend);
            }
            if actions.toggle_triplet && has_selection {
                let items = self.filtered_selection(backend);
                backend.toggle_triplet(&items);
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

        // Left Palettes sidebar (F9).
        if self.show_palettes {
            egui::Panel::left("palettes_panel")
                .default_size(220.0)
                .size_range(170.0..=320.0)
                .show(ui, |ui| {
                    let selected = self.filtered_selection(backend);
                    self.palette.palettes_panel(ui, backend, &selected);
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
                    self.inspector.set_selection_count(count, primary);
                    if self.inspector.ui(ui, backend) {
                        self.delete_selected(backend);
                    }
                });
        }

        // Sync caret/ghost/voice-dimming + live playback highlight before drawing canvas.
        self.score_view.set_editor_overlay(
            self.palette.note_input_active,
            self.palette.insert_mode,
            self.palette.active_voice,
            Some(self.entry_cursor.clone()),
        );
        self.score_view
            .set_active_playback(backend.active_playback_addrs());

        // Center Score canvas.
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                self.score_view.ui(ui, backend);
            });

        // Floating Selection Filter dialog (F6).
        if self.show_filter {
            let mut open = self.show_filter;
            egui::Window::new("Selection Filter (F6)")
                .open(&mut open)
                .resizable(false)
                .default_width(220.0)
                .show(ui.ctx(), |ui| {
                    ui.label(
                        egui::RichText::new("Include in selection & batch edits:")
                            .small()
                            .color(Theme::MUTED_TEXT),
                    );
                    ui.add_space(4.0);
                    ui.checkbox(&mut self.selection_filter.notes, "Pitched Notes");
                    ui.checkbox(&mut self.selection_filter.rests, "Rests");
                    ui.checkbox(&mut self.selection_filter.dynamics, "Dynamics");
                    ui.checkbox(&mut self.selection_filter.articulations, "Articulations");
                    ui.checkbox(&mut self.selection_filter.ties, "Ties");
                    ui.separator();
                    ui.label("Voices:");
                    ui.horizontal(|ui| {
                        for v in 0..4 {
                            ui.checkbox(&mut self.selection_filter.voices[v], format!("V{}", v + 1));
                        }
                    });
                    ui.add_space(4.0);
                    if ui.button("Reset All").clicked() {
                        self.selection_filter.reset();
                    }
                });
            self.show_filter = open;
        }

        // Process Shift+Drag rectangular marquee selection.
        if let Some(marquee) = self.score_view.take_marquee() {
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
                .unwrap_or_else(default_addr);

            if self.palette.note_input_active && !click.modifiers.ctrl && !click.modifiers.command && !click.modifiers.shift {
                self.entry_cursor = target.clone();
                self.place_note_at_click(click.svg_pos, target, backend);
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
                }
            } else if let Some(hit) = click.hit {
                self.score_view
                    .set_single_notehead_selection(hit.clone(), click.pitch_index);
                self.entry_cursor = hit;
            } else {
                self.score_view.clear_selection();
                self.entry_cursor = target;
            }
        }
    }

    pub fn set_visible(&mut self, _visible: bool) {}

    fn target_addr_for_insert(&self) -> NoteAddr {
        self.entry_cursor.clone()
    }

    /// Place a note at the clicked SVG Y position using palette duration/accidental/rest.
    fn place_note_at_click(
        &mut self,
        click_pos: egui::Pos2,
        addr: NoteAddr,
        backend: &mut Backend,
    ) {
        let center_y = self.score_view.svg_size().y / 2.0;
        let step_size = 14.0;
        let steps_from_center = ((center_y - click_pos.y) / step_size).round() as i32;

        let step_names = [
            Step::C,
            Step::D,
            Step::E,
            Step::F,
            Step::G,
            Step::A,
            Step::B,
        ];
        let octave_offset = steps_from_center.div_euclid(7);
        let step_idx = steps_from_center.rem_euclid(7) as usize;
        let step = step_names[step_idx].clone();
        let octave = (4i32 + octave_offset).clamp(0, 8) as i8;

        let (_step, _octave, alter, duration, dot_count, is_rest) = self.palette.params();
        let pitch = Pitch {
            step,
            octave,
            alter,
            microtone_cents: 0,
        };

        self.insert_note_and_advance(backend, addr, Some(pitch), duration, dot_count, is_rest);
    }

    fn add_note_from_palette(&mut self, backend: &mut Backend, addr: NoteAddr) {
        let (step, octave, alter, duration, dot_count, is_rest) = self.palette.params();
        let pitch = Pitch {
            step,
            octave,
            alter,
            microtone_cents: 0,
        };

        self.insert_note_and_advance(backend, addr, Some(pitch), duration, dot_count, is_rest);
    }

    /// Insert/overwrite a note at `addr`, highlight the entered note, and advance `entry_cursor`
    /// forward (automatically rolling into the next measure when the bar fills up).
    ///
    /// - In **Insert Mode** (`I`): pushes downstream notes forward across barlines with auto-ties.
    /// - In **Overwrite Mode**: replaces only the beats covered without silently losing later notes
    ///   (auto-tying across the barline if a note extends past the end of the bar).
    fn insert_note_and_advance(
        &mut self,
        backend: &mut Backend,
        addr: NoteAddr,
        pitch: Option<Pitch>,
        duration: Duration,
        dot_count: u8,
        is_rest: bool,
    ) {
        let target = NoteAddr {
            voice: self.palette.active_voice,
            ..addr
        };
        let current_voice_len = voice_len_at(backend, &target).unwrap_or(0);
        let insert_pos = target.note.min(current_voice_len);
        let insert_addr = NoteAddr {
            note: insert_pos,
            ..target.clone()
        };

        let mut note = if is_rest {
            Note::rest(duration.clone())
        } else if let Some(p) = pitch.clone() {
            Note::new(p, duration.clone())
        } else {
            Note::rest(duration.clone())
        };
        note.dot_count = dot_count;

        let ok = if self.palette.insert_mode {
            backend.insert_note_reflow(&insert_addr, note)
        } else {
            backend.overwrite_note_at(&insert_addr, note)
        };
        if !ok {
            return;
        }

        // Select the note that was just entered (matches MuseScore).
        self.score_view.set_single_selection(Some(insert_addr.clone()));

        // Check whether the measure is now full up through the newly inserted note.
        let score = backend.score();
        let (measure_full, measure_count) = {
            let mc = score.measure_count();
            let full = score
                .parts
                .get(target.part)
                .and_then(|p| p.staves.get(target.staff))
                .and_then(|s| {
                    let capacity = s.measure_beats(target.measure, &score.settings.time_signature);
                    let voice = s.measures.get(target.measure)?.voices.get(target.voice)?;
                    let beats_through: f64 = voice
                        .iter()
                        .take(insert_pos + 1)
                        .map(Note::beats)
                        .sum();
                    Some(beats_through >= capacity - 1e-6)
                })
                .unwrap_or(false);
            (full, mc)
        };

        if measure_full {
            let next_measure = target.measure + 1;
            if next_measure >= measure_count {
                backend.append_measure();
            }
            self.entry_cursor = NoteAddr {
                part: target.part,
                staff: target.staff,
                measure: next_measure,
                voice: target.voice,
                note: 0,
            };
        } else {
            self.entry_cursor = NoteAddr {
                part: target.part,
                staff: target.staff,
                measure: target.measure,
                voice: target.voice,
                note: insert_pos + 1,
            };
        }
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

    fn delete_selected(&mut self, backend: &mut Backend) {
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
        if self.score_view.selected_items.len() > 1 {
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

    /// Select a continuous range of notes/rests between `anchor` and `target` in score order,
    /// respecting the active `SelectionFilter`.
    fn select_range(&mut self, backend: &Backend, anchor: &NoteAddr, target: &NoteAddr) {
        let all = collect_all_note_addrs(backend.score());
        let Some(ia) = all.iter().position(|a| a == anchor) else {
            self.score_view.set_single_selection(Some(target.clone()));
            return;
        };
        let Some(ib) = all.iter().position(|a| a == target) else {
            self.score_view.set_single_selection(Some(target.clone()));
            return;
        };
        let (lo, hi) = if ia <= ib { (ia, ib) } else { (ib, ia) };
        let range: Vec<NoteAddr> = all[lo..=hi]
            .iter()
            .filter(|a| {
                self.selection_filter.is_all_enabled()
                    || backend
                        .app()
                        .note_at(a)
                        .is_some_and(|n| self.selection_filter.matches_note(n, a.voice))
            })
            .cloned()
            .collect();
        self.score_view.selection_anchor = Some(anchor.clone());
        self.score_view
            .set_multi_selection(range, Some(target.clone()));
    }

    /// Select every note/rest in the score matching the active `SelectionFilter` (Ctrl+A).
    fn select_all(&mut self, backend: &Backend) {
        let all: Vec<NoteAddr> = collect_all_note_addrs(backend.score())
            .into_iter()
            .filter(|a| {
                self.selection_filter.is_all_enabled()
                    || backend
                        .app()
                        .note_at(a)
                        .is_some_and(|n| self.selection_filter.matches_note(n, a.voice))
            })
            .collect();
        if let Some(first) = all.first().cloned() {
            let last = all.last().cloned();
            self.score_view.selection_anchor = Some(first);
            self.score_view.set_multi_selection(all, last);
        }
    }

    /// Move selection & entry cursor left/right, seamlessly crossing measure boundaries.
    /// When `extend_range` is true (Shift+Left/Right), extends selection from `selection_anchor`.
    fn move_selection(&mut self, backend: &Backend, delta: isize, extend_range: bool) {
        let mut addr = self
            .score_view
            .selected
            .clone()
            .unwrap_or_else(|| self.entry_cursor.clone());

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

        if extend_range {
            let anchor = self
                .score_view
                .selection_anchor
                .clone()
                .or_else(|| self.score_view.selected.clone())
                .unwrap_or_else(|| addr.clone());
            self.select_range(backend, &anchor, &addr);
        } else {
            self.score_view.set_single_selection(Some(addr.clone()));
        }
        self.entry_cursor = addr;
    }

    /// MuseScore-compatible keyboard shortcuts.
    /// Skips non-command shortcuts whenever a text field has focus.
    pub fn handle_keyboard_input(&mut self, ctx: &egui::Context, backend: &mut Backend) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }

        let (events, ctx_mods) = ctx.input(|i| (i.events.clone(), i.modifiers));
        let mut did_copy = false;
        let mut did_cut = false;
        let mut did_paste = false;
        for event in events {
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

            let ctrl = modifiers.command || modifiers.ctrl || ctx_mods.command || ctx_mods.ctrl;
            let shift = modifiers.shift || ctx_mods.shift;
            let is_delete_or_backspace = matches!(key, egui::Key::Delete | egui::Key::Backspace)
                || matches!(physical_key, Some(egui::Key::Delete | egui::Key::Backspace));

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
                    egui::Key::Plus | egui::Key::Equals => self.score_view.adjust_zoom(0.15),
                    egui::Key::Minus => self.score_view.adjust_zoom(-0.15),
                    egui::Key::Num0 => self.score_view.reset_zoom(),
                    egui::Key::ArrowUp => {
                        if !self.score_view.selected_items.is_empty() {
                            if !self.transpose_selection(backend, 12) {
                                self.palette.shift_octave(1);
                            }
                        } else {
                            self.palette.shift_octave(1);
                        }
                    }
                    egui::Key::ArrowDown => {
                        if !self.score_view.selected_items.is_empty() {
                            if !self.transpose_selection(backend, -12) {
                                self.palette.shift_octave(-1);
                            }
                        } else {
                            self.palette.shift_octave(-1);
                        }
                    }
                    egui::Key::Num3 => {
                        let items = self.filtered_selection(backend);
                        if !items.is_empty() {
                            backend.toggle_triplet(&items);
                        }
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
            }

            match key {
                egui::Key::F6 => self.show_filter = !self.show_filter,
                egui::Key::F9 => self.show_palettes = !self.show_palettes,
                egui::Key::F8 => self.show_inspector = !self.show_inspector,
                egui::Key::I => {
                    self.palette.insert_mode = !self.palette.insert_mode;
                    backend.set_status(
                        if self.palette.insert_mode {
                            "Insert Mode ON (reflows across bars)"
                        } else {
                            "Overwrite Mode ON"
                        },
                        false,
                    );
                }
                egui::Key::Space => {
                    if backend.is_playing() {
                        backend.stop_audio();
                    } else {
                        let _ = backend.play_score_from(self.score_view.selected.as_ref());
                    }
                }
                egui::Key::Home => backend.stop_audio(),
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
                        let (_, _, _, dur, dots, _) = self.palette.params();
                        let items = self.filtered_selection(backend);
                        self.apply_duration_to_addrs(backend, &items, dur, dots);
                    }
                }
                egui::Key::Num0 => {
                    if self.palette.note_input_active {
                        // In MuseScore Note Input mode, `0` inserts one rest of current duration
                        // and advances without locking the user in rest mode.
                        let (_, _, _, duration, dot_count, _) = self.palette.params();
                        let target = self.target_addr_for_insert();
                        self.insert_note_and_advance(backend, target, None, duration, dot_count, true);
                    } else if !self.score_view.selected_items.is_empty() {
                        // In Normal mode, `0` turns selected note(s) into same-duration rest(s).
                        self.delete_selected(backend);
                    } else {
                        self.palette.toggle_rest();
                    }
                }
                egui::Key::Minus => self.palette.set_accidental(-1),
                egui::Key::Equals if modifiers.shift => self.palette.set_accidental(1),
                egui::Key::Plus => self.palette.set_accidental(1),
                egui::Key::Equals => self.palette.set_accidental(0),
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
                    if self.palette.note_input_active =>
                {
                    let step = key_to_step(&key);
                    self.palette.set_step(step);
                    self.add_note_from_palette(backend, self.target_addr_for_insert());
                }
                _ => {}
            }
        }
    }

    fn apply_duration_key(&mut self, backend: &mut Backend, dur: Duration) {
        self.palette.set_duration(dur.clone());
        if !self.palette.note_input_active && !self.score_view.selected_items.is_empty() {
            let (_, _, _, _, dots, _) = self.palette.params();
            let items = self.filtered_selection(backend);
            self.apply_duration_to_addrs(backend, &items, dur, dots);
        }
    }

    fn chord_pitch_for_note(&self, backend: &Backend, addr: &NoteAddr, step: Step) -> Pitch {
        let (_, palette_oct, alter, _, _, _) = self.palette.params();
        let Some(note) = backend.app().note_at(addr) else {
            return Pitch {
                step,
                octave: palette_oct,
                alter,
                microtone_cents: 0,
            };
        };
        let Some(top) = note.pitches.iter().max_by_key(|p| p.to_midi()) else {
            return Pitch {
                step,
                octave: palette_oct,
                alter,
                microtone_cents: 0,
            };
        };
        // Place stacked chord pitch above the current top pitch (same octave if higher step, else +1).
        let candidate_same = Pitch {
            step: step.clone(),
            octave: top.octave,
            alter,
            microtone_cents: 0,
        };
        if candidate_same.to_midi() > top.to_midi() {
            candidate_same
        } else {
            Pitch {
                step,
                octave: (top.octave + 1).clamp(0, 8),
                alter,
                microtone_cents: 0,
            }
        }
    }

    fn collect_clipboard_notes(&self, backend: &Backend) -> Vec<Note> {
        let mut addrs = self.filtered_selection(backend);
        if addrs.is_empty() {
            if let Some(a) = &self.score_view.selected {
                addrs.push(a.clone());
            }
        }
        // Sort in chronological score order before serializing.
        addrs.sort_by_key(|a| (a.part, a.staff, a.measure, a.voice, a.note));
        addrs
            .iter()
            .filter_map(|addr| backend.app().note_at(addr).cloned())
            .map(|mut n| {
                if !self.selection_filter.dynamics {
                    n.dynamic = None;
                }
                if !self.selection_filter.articulations {
                    n.articulations.clear();
                }
                if !self.selection_filter.ties {
                    n.tie_start = false;
                    n.tie_end = false;
                }
                n
            })
            .collect()
    }

    fn copy_selected(&mut self, backend: &mut Backend) {
        let notes = self.collect_clipboard_notes(backend);
        if notes.is_empty() {
            return;
        }
        let Ok(clip) = serialize_clipboard_notes(&notes) else {
            return;
        };
        self.internal_clipboard = Some(clip.clone());
        if let Ok(mut clipboard) = arboard::Clipboard::new() {
            let _ = clipboard.set_text(clip);
        }
        backend.set_status(format!("Copied {} note(s)", notes.len()), false);
    }

    fn cut_selected(&mut self, backend: &mut Backend) {
        let notes = self.collect_clipboard_notes(backend);
        if notes.is_empty() {
            return;
        }
        if let Ok(clip) = serialize_clipboard_notes(&notes) {
            self.internal_clipboard = Some(clip.clone());
            if let Ok(mut clipboard) = arboard::Clipboard::new() {
                let _ = clipboard.set_text(clip);
            }
        }
        let count = notes.len();
        self.delete_selected(backend);
        backend.set_status(format!("Cut {count} note(s)"), false);
    }

    fn paste_selected(&mut self, backend: &mut Backend) {
        let os_text = arboard::Clipboard::new()
            .ok()
            .and_then(|mut c| c.get_text().ok());
        self.paste_from_text_or_internal(backend, os_text.as_deref().unwrap_or(""));
    }

    fn paste_from_text_or_internal(&mut self, backend: &mut Backend, text: &str) {
        let notes = deserialize_clipboard_notes(text).or_else(|| {
            self.internal_clipboard
                .as_deref()
                .and_then(deserialize_clipboard_notes)
        });
        let Some(notes) = notes else {
            return;
        };
        let target = self.target_addr_for_insert();
        if self.palette.insert_mode {
            backend.paste_notes_reflow(&target, notes);
        } else {
            backend.paste_notes_overwrite(&target, notes);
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
            return any_ok;
        }
        let items = self.filtered_selection(backend);
        if items.is_empty() {
            return false;
        }
        backend.transpose_notes(&items, semitones)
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
fn next_slot_addr(score: &ruscore_core::Score, addr: &NoteAddr) -> Option<NoteAddr> {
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

    fn enter_pitch(editor: &mut EditorPage, backend: &mut Backend, step: Step) {
        editor.palette.set_step(step);
        let addr = editor.target_addr_for_insert();
        editor.add_note_from_palette(backend, addr);
    }

    fn pitched_steps_in_measure(backend: &Backend, measure: usize) -> Vec<char> {
        backend.score().parts[0].staves[0].measures[measure].voices[0]
            .iter()
            .filter(|n| !n.is_rest)
            .filter_map(|n| n.pitches.first().map(|p| p.step.to_char()))
            .collect()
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
        let (_, _, _, dur, dots, _) = editor.palette.params();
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

        let copied = editor.collect_clipboard_notes(&backend);
        assert_eq!(copied.len(), 2);
        assert!(copied[0].dynamic.is_none());
        assert!(!copied[1].tie_start);

        let payload = serialize_clipboard_notes(&copied).unwrap();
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
        let e4 = editor.chord_pitch_for_note(&backend, &a0, Step::E);
        assert!(backend.add_pitch_to_note(&a0, e4));
        assert!(backend.add_diatonic_interval_above(&a0, 2)); // G4

        // Ctrl+Click when nothing selected selects pitch 0, then Ctrl+Click pitch 2 in SAME chord!
        editor.score_view.clear_selection();
        editor.score_view.toggle_pitch_in_selection(a0.clone(), Some(0));
        editor.score_view.toggle_pitch_in_selection(a0.clone(), Some(2));
        assert_eq!(editor.score_view.selected_items, vec![a0.clone()]);
        assert_eq!(
            editor.score_view.selected_pitches_for(&a0),
            Some([0usize, 2usize].as_slice())
        );

        // Up arrow transposes ONLY pitches 0 and 2 (C4->C#4, G4->G#4), leaving E4 unchanged.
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
        assert_eq!(note.pitches[0].octave, 5);
        assert_eq!(note.pitches[1].octave, 5);
        assert_eq!(note.pitches[2].octave, 5);

        // Ctrl+Click on another note adds a1 to selection.
        editor.score_view.toggle_pitch_in_selection(a1.clone(), None);
        assert_eq!(editor.score_view.selected_items, vec![a0, a1]);
    }
}
