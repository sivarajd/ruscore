//! The New Score wizard: instruments, then music settings, then titles and credits.

use crate::theme::TEXT_SECTION;
use crate::widgets::controls::{
    dialog, field, footer, footer_left, primary_button, section_title, segmented, toggle,
    DIALOG_WIDE,
};
use crate::fonts::ui_text;
use crate::icons::{icon_button, Icon};
use crate::widgets::tab_options::tab_options;
use crate::Theme;
use ruscore_core::instruments::INSTRUMENTS;
use ruscore_core::setup::{
    InstrumentChoice, ScoreSetup, MAX_BARS, MAX_INSTRUMENTS, METER_DENOMINATORS, TEMPLATES,
    TEMPO_RANGE,
};
use ruscore_core::tab::tunings_for;
use ruscore_core::MeasureLength;

const STEPS: [&str; 3] = ["1. Instruments", "2. Music", "3. Details"];
const METERS: [(u8, u8); 7] = [(4, 4), (3, 4), (2, 4), (6, 8), (2, 2), (5, 4), (7, 8)];
const PICKUP_UNITS: [(u8, &str); 4] = [
    (2, "half notes"),
    (4, "quarter notes"),
    (8, "eighth notes"),
    (16, "sixteenth notes"),
];
/// Tonics from seven flats to seven sharps.
const MAJOR_KEYS: [&str; 15] = [
    "C♭", "G♭", "D♭", "A♭", "E♭", "B♭", "F", "C", "G", "D", "A", "E", "B", "F♯", "C♯",
];
const MINOR_KEYS: [&str; 15] = [
    "A♭", "E♭", "B♭", "F", "C", "G", "D", "A", "E", "B", "F♯", "C♯", "G♯", "D♯", "A♯",
];

/// What the user decided this frame.
#[derive(Debug, Clone, PartialEq)]
pub enum WizardAction {
    None,
    Cancel,
    Create(Box<ScoreSetup>),
}

/// Dialog state; dropped when the dialog closes, so every new score starts from defaults.
pub struct NewScoreWizard {
    setup: ScoreSetup,
    step: usize,
    search: String,
    has_pickup: bool,
    pickup_count: u8,
    pickup_unit: u8,
    /// Move the keyboard to the first field of the step just shown.
    needs_focus: bool,
}

impl Default for NewScoreWizard {
    fn default() -> Self {
        Self::new()
    }
}

impl NewScoreWizard {
    pub fn new() -> Self {
        Self {
            setup: ScoreSetup::default(),
            step: 0,
            search: String::new(),
            has_pickup: false,
            pickup_count: 1,
            pickup_unit: 4,
            needs_focus: true,
        }
    }

    fn go_to(&mut self, step: usize) {
        self.step = step.min(STEPS.len() - 1);
        self.needs_focus = true;
    }

    /// Show the dialog. Clicking outside it does nothing, so entered details are not lost.
    pub fn ui(&mut self, ctx: &egui::Context) -> WizardAction {
        let mut cancel = false;
        let mut create = false;
        let screen = ctx.content_rect().size();

        let modal = dialog(ctx, "new_score_wizard", "New score", DIALOG_WIDE, |ui| {
            let mut step = self.step;
            let steps: Vec<(usize, &str)> = STEPS.iter().copied().enumerate().collect();
            if segmented(ui, &mut step, &steps) {
                self.go_to(step);
            }
            ui.add_space(8.0);

            // A fixed height keeps the buttons in place from step to step.
            let body = egui::vec2(ui.available_width(), (screen.y - 230.0).clamp(140.0, 400.0));
            ui.allocate_ui_with_layout(body, egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_min_size(body);
                match self.step {
                    0 => self.instruments_step(ui),
                    1 => self.music_step(ui),
                    _ => self.details_step(ui),
                }
            });
            self.needs_focus = false;

            let problem = self.setup.problem();
            footer(ui, |ui| {
                create = ui
                    .add_enabled(problem.is_none(), primary_button("Create"))
                    .on_hover_text("Ctrl+Enter")
                    .clicked();
                let last = self.step + 1 == STEPS.len();
                if ui.add_enabled(!last, egui::Button::new("Next")).clicked() {
                    self.go_to(self.step + 1);
                }
                if ui.add_enabled(self.step > 0, egui::Button::new("Back")).clicked() {
                    self.go_to(self.step - 1);
                }
                footer_left(ui, |ui| {
                    if ui.button("Cancel").on_hover_text("Esc").clicked() {
                        cancel = true;
                    }
                    if let Some(problem) = &problem {
                        ui.colored_label(Theme::error_text(ui.visuals()), problem);
                    }
                });
            });
        });

        if modal.is_top_modal && !modal.any_popup_open {
            cancel |= ctx.input(|i| i.key_pressed(egui::Key::Escape));
            create |=
                ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        }
        if cancel {
            WizardAction::Cancel
        } else if create && self.setup.problem().is_none() {
            WizardAction::Create(Box::new(self.setup.clone()))
        } else {
            WizardAction::None
        }
    }

    fn instruments_step(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("Start from a template").size(TEXT_SECTION).strong());
        ui.horizontal_wrapped(|ui| {
            for template in TEMPLATES {
                let layout = |c: &InstrumentChoice| (c.preset.id, c.tab.map(|t| t.layout));
                let active = self
                    .setup
                    .instruments
                    .iter()
                    .map(layout)
                    .eq(template.choices().iter().map(layout));
                if toggle(ui, active, template.name).clicked() {
                    self.setup.instruments = template.choices();
                }
            }
        });
        ui.add_space(8.0);
        let height = ui.available_height();
        ui.columns(2, |cols| {
            self.instrument_picker(&mut cols[0], height);
            self.chosen_instruments(&mut cols[1], height);
        });
    }

    fn instrument_picker(&mut self, ui: &mut egui::Ui, height: f32) {
        ui.label(egui::RichText::new("Add instruments").size(TEXT_SECTION).strong());
        let search = ui.add(
            field(egui::TextEdit::singleline(&mut self.search))
                .hint_text("Search")
                .desired_width(f32::INFINITY),
        );
        if self.needs_focus {
            search.request_focus();
        }
        let query = self.search.trim().to_lowercase();
        let matches = |text: &str| text.to_lowercase().contains(&query);
        let found: Vec<_> = INSTRUMENTS
            .iter()
            .filter(|i| query.is_empty() || matches(i.name) || matches(i.family))
            .collect();

        // Enter adds the best match and keeps the cursor here for the next one.
        let mut add = None;
        if search.lost_focus()
            && !query.is_empty()
            && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.any())
        {
            add = found.first().copied();
            self.search.clear();
            search.request_focus();
        }
        let room = self.setup.instruments.len() < MAX_INSTRUMENTS;
        egui::ScrollArea::vertical()
            .id_salt("wizard_picker")
            .max_height((height - 52.0).max(40.0))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if found.is_empty() {
                    muted(ui, "No matching instrument.");
                }
                let mut family = "";
                for item in found {
                    if item.family != family {
                        if !family.is_empty() {
                            ui.add_space(8.0);
                        }
                        family = item.family;
                        family_heading(ui, family);
                    }
                    // Indented, so the names read as belonging to the heading above.
                    let clicked = ui
                        .horizontal(|ui| {
                            ui.add_space(16.0);
                            ui.add_enabled(room, egui::Button::new(ui_text(item.name)).frame(false))
                                .on_hover_text("Click to add")
                                .clicked()
                        })
                        .inner;
                    if clicked {
                        add = Some(item);
                    }
                }
            });
        if let (Some(preset), true) = (add, room) {
            self.setup.instruments.push(InstrumentChoice::new(preset));
        }
    }

    fn chosen_instruments(&mut self, ui: &mut egui::Ui, height: f32) {
        let count = self.setup.instruments.len();
        ui.label(egui::RichText::new(format!("In this score ({count})")).size(TEXT_SECTION).strong());
        let names = self.setup.resolved_names();
        let mut swap = None;
        let mut remove = None;
        egui::ScrollArea::vertical()
            .id_salt("wizard_chosen")
            .max_height((height - 24.0).max(40.0))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if count == 0 {
                    muted(ui, "Pick a template or click an instrument on the left.");
                }
                for (i, (choice, (name, short))) in
                    self.setup.instruments.iter_mut().zip(names).enumerate()
                {
                    let name = ui_text(&name);
                    ui.horizontal(|ui| {
                        ui.add(
                            field(egui::TextEdit::singleline(&mut choice.name))
                                .hint_text(name.as_str())
                                .desired_width((ui.available_width() - 196.0).max(60.0)),
                        )
                        .on_hover_text(format!("{} (type to rename)", ui_text(choice.preset.name)));
                        ui.add(
                            field(egui::TextEdit::singleline(&mut choice.short_name))
                                .hint_text(ui_text(&short))
                                .desired_width(64.0),
                        )
                        .on_hover_text("Short name, for every line but the first");
                        let mut button = |icon, enabled, tip: String| {
                            icon_button(ui, icon, 28.0, false, enabled, &tip).clicked() && enabled
                        };
                        if button(Icon::MoveUp, i > 0, format!("Move {name} up")) {
                            swap = Some((i, i - 1));
                        }
                        if button(Icon::MoveDown, i + 1 < count, format!("Move {name} down")) {
                            swap = Some((i, i + 1));
                        }
                        if button(Icon::Delete, true, format!("Remove {name}")) {
                            remove = Some(i);
                        }
                    });
                    if let Some(tab) = &mut choice.tab {
                        let id = egui::Id::unique(("wizard_tuning", i));
                        ui.indent(id, |ui| {
                            tab_options(ui, id, tab, tunings_for(choice.preset.id));
                        });
                    }
                }
            });
        if let Some((a, b)) = swap {
            self.setup.instruments.swap(a, b);
        }
        if let Some(i) = remove {
            self.setup.instruments.remove(i);
        }
    }

    fn music_step(&mut self, ui: &mut egui::Ui) {
        egui::Grid::new("wizard_music")
            .num_columns(2)
            .spacing([18.0, 14.0])
            .show(ui, |ui| {
                ui.label("Key");
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("wizard_key")
                        .selected_text(key_label(self.setup.fifths, self.setup.minor))
                        .width(170.0)
                        .height(360.0)
                        .show_ui(ui, |ui| {
                            for fifths in -7..=7 {
                                let label = key_label(fifths, self.setup.minor);
                                ui.selectable_value(&mut self.setup.fifths, fifths, label);
                            }
                        });
                    segmented(ui, &mut self.setup.minor, &[(false, "Major"), (true, "Minor")]);
                });
                ui.end_row();

                ui.label("Time signature");
                ui.vertical(|ui| {
                    let mut meter = (self.setup.numerator, self.setup.denominator);
                    let meters: Vec<_> =
                        METERS.iter().map(|&(n, d)| ((n, d), format!("{n}/{d}"))).collect();
                    if segmented(ui, &mut meter, &meters) {
                        (self.setup.numerator, self.setup.denominator) = meter;
                    }
                    ui.horizontal(|ui| {
                        muted(ui, "Other:");
                        ui.add(egui::DragValue::new(&mut self.setup.numerator).range(1..=32));
                        ui.label("/");
                        egui::ComboBox::from_id_salt("wizard_denominator")
                            .selected_text(self.setup.denominator.to_string())
                            .width(50.0)
                            .show_ui(ui, |ui| {
                                for d in METER_DENOMINATORS {
                                    ui.selectable_value(
                                        &mut self.setup.denominator,
                                        d,
                                        d.to_string(),
                                    );
                                }
                            });
                    });
                });
                ui.end_row();

                ui.label("Tempo");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut self.setup.tempo_bpm).range(TEMPO_RANGE));
                    muted(ui, "quarter notes per minute");
                });
                ui.end_row();

                ui.label("Bars");
                ui.add(egui::DragValue::new(&mut self.setup.bars).range(1..=MAX_BARS));
                ui.end_row();

                ui.label("Pickup");
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.has_pickup, "Start with a short bar of");
                    ui.add_enabled_ui(self.has_pickup, |ui| {
                        ui.add(egui::DragValue::new(&mut self.pickup_count).range(1..=32));
                        let unit = PICKUP_UNITS.iter().find(|(u, _)| *u == self.pickup_unit);
                        egui::ComboBox::from_id_salt("wizard_pickup_unit")
                            .selected_text(unit.map_or("", |(_, label)| *label))
                            .show_ui(ui, |ui| {
                                for (value, label) in PICKUP_UNITS {
                                    ui.selectable_value(&mut self.pickup_unit, value, label);
                                }
                            });
                    });
                });
                ui.end_row();
            });
        self.setup.pickup = self
            .has_pickup
            .then(|| {
                let beats = 4.0 * f64::from(self.pickup_count) / f64::from(self.pickup_unit);
                MeasureLength::from_beats(beats)
            })
            .flatten();

        let written = self.setup.written_keys();
        if !written.is_empty() {
            ui.add_space(8.0);
            let list: Vec<String> = written
                .iter()
                .map(|(name, fifths)| {
                    format!("{}: {}", ui_text(name), key_label(*fifths, self.setup.minor))
                })
                .collect();
            egui::ScrollArea::vertical()
                .id_salt("wizard_written_keys")
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!(
                                "This is the key you hear. Transposing instruments are written in \
                                 their own key. {}",
                                list.join(" · ")
                            ))
                            .small()
                            .color(Theme::muted_text(ui.visuals())),
                        )
                        .wrap(),
                    );
                });
        }
    }

    fn details_step(&mut self, ui: &mut egui::Ui) {
        muted(ui, "All optional. These are printed on the first page.");
        ui.add_space(6.0);
        let setup = &mut self.setup;
        let fields = [
            ("Title", &mut setup.title, "Untitled Score"),
            ("Subtitle", &mut setup.subtitle, ""),
            ("Composer", &mut setup.composer, ""),
            ("Lyricist", &mut setup.lyricist, ""),
            ("Copyright", &mut setup.copyright, ""),
        ];
        egui::Grid::new("wizard_details")
            .num_columns(2)
            .spacing([18.0, 10.0])
            .show(ui, |ui| {
                for (i, (label, value, hint)) in fields.into_iter().enumerate() {
                    let label = ui.label(label);
                    let width = (ui.available_width() - 8.0).clamp(120.0, 420.0);
                    let edit = ui
                        .add(
                            field(egui::TextEdit::singleline(value))
                                .hint_text(hint)
                                .desired_width(width),
                        )
                        .labelled_by(label.id);
                    if i == 0 && self.needs_focus {
                        edit.request_focus();
                    }
                    ui.end_row();
                }
            });
    }
}

/// The name of an instrument family, on a band across the list.
fn family_heading(ui: &mut egui::Ui, family: &str) {
    egui::Frame::new()
        .fill(Theme::ghost_hover(ui.visuals()))
        .corner_radius(egui::CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            section_title(ui, family);
        });
}

fn muted(ui: &mut egui::Ui, text: &str) {
    let color = Theme::muted_text(ui.visuals());
    ui.label(egui::RichText::new(text).small().color(color));
}

fn key_names(minor: bool) -> &'static [&'static str; 15] {
    if minor {
        &MINOR_KEYS
    } else {
        &MAJOR_KEYS
    }
}

/// "E♭ major (3 flats)"
fn key_label(fifths: i8, minor: bool) -> String {
    let index = usize::from((fifths.clamp(-7, 7) + 7).unsigned_abs());
    let count = fifths.unsigned_abs();
    let signs = match fifths {
        0 => "no sharps or flats".to_string(),
        1 => "1 sharp".to_string(),
        -1 => "1 flat".to_string(),
        2.. => format!("{count} sharps"),
        _ => format!("{count} flats"),
    };
    let mode = if minor { "minor" } else { "major" };
    format!("{} {mode} ({signs})", ui_text(key_names(minor)[index]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Backend;
    use egui::{Event, Key, Modifiers};

    fn frame(ctx: &egui::Context, wizard: &mut NewScoreWizard, events: Vec<Event>) -> WizardAction {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 700.0),
            )),
            events,
            ..Default::default()
        };
        let mut action = WizardAction::None;
        let mut output = ctx.run_ui(input, |ui| action = wizard.ui(ui.ctx()));
        output.textures_delta.clear();
        action
    }

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn keys_are_named_by_their_tonic() {
        assert_eq!(key_label(0, false), "C major (no sharps or flats)");
        assert_eq!(key_label(-3, false), ui_text("E♭ major (3 flats)"));
        assert_eq!(key_label(-3, true), "C minor (3 flats)");
        assert_eq!(key_label(1, true), "E minor (1 sharp)");
    }

    #[test]
    fn tab_template_creates_linked_staves() {
        let ctx = egui::Context::default();
        let mut wizard = NewScoreWizard::new();
        let template = TEMPLATES.iter().find(|t| t.name == "Guitar & Tab").unwrap();
        wizard.setup.instruments = template.choices();
        assert_eq!(frame(&ctx, &mut wizard, vec![]), WizardAction::None);
        let mut backend = Backend::new();
        assert!(backend.new_score_from(&wizard.setup));
        let part = &backend.score().parts[0];
        assert_eq!(ruscore_core::tab::linked_pairs(part), [0]);

        // Retuning keeps the staves linked; one undo restores the old tuning.
        let old = part.staves[1].tablature.clone();
        let drop_d = tunings_for("acoustic-guitar")[1].strings;
        assert!(backend.set_tuning(0, 1, drop_d, 2));
        let tab = backend.score().parts[0].staves[1].tablature.clone().unwrap();
        assert_eq!((tab.tuning_midi.as_slice(), tab.capo), (drop_d, 2));
        assert!(backend.undo());
        assert_eq!(backend.score().parts[0].staves[1].tablature, old);
    }

    #[test]
    fn searching_adds_an_instrument_and_ctrl_enter_creates_from_any_step() {
        let ctx = egui::Context::default();
        let mut wizard = NewScoreWizard::new();
        for step in 0..STEPS.len() {
            wizard.go_to(step);
            assert_eq!(frame(&ctx, &mut wizard, vec![]), WizardAction::None);
        }
        wizard.go_to(0);
        frame(&ctx, &mut wizard, vec![]);
        frame(&ctx, &mut wizard, vec![Event::Text("viol".into())]);
        assert_eq!(wizard.search, "viol");
        frame(&ctx, &mut wizard, vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(wizard.search, "");
        let ids = |s: &ScoreSetup| -> Vec<_> { s.instruments.iter().map(|c| c.preset.id).collect() };
        assert_eq!(ids(&wizard.setup), ["piano", "violin"]);

        let ctrl_enter = || vec![key(Key::Enter, Modifiers::COMMAND | Modifiers::CTRL)];
        let WizardAction::Create(setup) = frame(&ctx, &mut wizard, ctrl_enter()) else {
            panic!("Ctrl+Enter should create");
        };
        assert_eq!(ids(&setup), ["piano", "violin"]);

        let mut backend = Backend::new();
        assert!(backend.new_score_from(&setup));
        assert_eq!(backend.score().parts.len(), 2);
        assert!(!backend.is_dirty());

        // Nothing to create without instruments, and the open score stays as it was.
        wizard.setup.instruments.clear();
        assert_eq!(frame(&ctx, &mut wizard, ctrl_enter()), WizardAction::None);
        assert!(!backend.new_score_from(&wizard.setup));
        assert_eq!(backend.score().parts.len(), 2);
    }

    #[test]
    fn escape_cancels() {
        let ctx = egui::Context::default();
        let mut wizard = NewScoreWizard::new();
        frame(&ctx, &mut wizard, vec![]);
        let action = frame(&ctx, &mut wizard, vec![key(Key::Escape, Modifiers::NONE)]);
        assert_eq!(action, WizardAction::Cancel);
    }
}
