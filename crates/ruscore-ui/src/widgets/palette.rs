use egui::DragValue;

/// Palette widget (Phase 4, item 17): note input palette (pitch, duration, accidental, rest).
///
/// Provides controls for entering new notes into the score.
/// Returns whether "Add Note" was clicked along with the selected parameters.
pub struct Palette {
    /// Selected pitch step (0=C, 1=Db, 2=D, 3=D#, 4=E, 5=F, 6=F#, 7=G, 8=Ab, 9=A, 10=Bb, 11=B)
    pitch_step: i32,
    /// Selected accidental (-1=flat, 0=natural, 1=sharp)
    accidental: i32,
    /// Selected duration denominator (1=whole, 2=half, 4=quarter, 8=eighth, 16=sixteenth)
    duration_denom: i32,
    /// Whether the note is a rest
    is_rest: bool,
    /// Selected octave (4 = middle C)
    octave: i8,
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            pitch_step: 0,
            accidental: 0,
            duration_denom: 4, // quarter note
            is_rest: false,
            octave: 4,
        }
    }
}

impl Palette {
    pub fn new() -> Self {
        Self::default()
    }

    /// Show the palette in the given UI.
    /// Returns whether "Add Note" was clicked.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> bool {
        let mut add_clicked = false;

        ui.group(|ui| {
            ui.label("Note Input");

            ui.horizontal(|ui| {
                // Pitch selector (0-11)
                let pitch_names = ["C", "Db", "D", "D#", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];
                let pitch_name = pitch_names.get(self.pitch_step as usize).copied().unwrap_or("?");
                let pitch_response = ui.add(DragValue::new(&mut self.pitch_step)
                    .range(0..=11)
                    .speed(1)
                    .suffix(""));
                if pitch_response.changed() {
                    self.pitch_step = self.pitch_step.clamp(0, 11);
                }
                ui.label(pitch_name);

                // Accidental
                let acc_label = match self.accidental {
                    -1 => "♭", 0 => "♮", 1 => "♯", _ => "",
                };
                let acc_response = ui.add(DragValue::new(&mut self.accidental).range(-1..=1).speed(1));
                if acc_response.changed() {
                    self.accidental = self.accidental.clamp(-1, 1);
                }
                ui.label(acc_label);

                // Duration
                let dur_names = ["·", "ø", "¼", "⅛", "♮"];
                let dur_label = dur_names.get(self.duration_denom.clamp(1, 5) as usize - 1).copied().unwrap_or("?");
                let dur_response = ui.add(DragValue::new(&mut self.duration_denom).range(1..=16).speed(1));
                if dur_response.changed() {
                    self.duration_denom = self.duration_denom.clamp(1, 16);
                }
                ui.label(dur_label);

                // Rest checkbox
                let rest_response = ui.checkbox(&mut self.is_rest, "Rest");
                if rest_response.changed() {
                    // rest toggles the is_rest flag
                }

                // Octave selector
                let octave_response = ui.add(DragValue::new(&mut self.octave).range(-2..=9).speed(1));
                if octave_response.changed() {
                    self.octave = self.octave.clamp(-2, 9);
                }
                ui.label(format!("{}", self.octave));
            });

            ui.separator();

            ui.horizontal(|ui| {
                if ui.button("Add Note").clicked() {
                    add_clicked = true;
                }
            });
        });

        add_clicked
    }

    /// Get the currently selected note parameters.
    pub fn params(&self) -> (ruscore_core::Step, i8, i8, ruscore_core::Duration, u8, bool) {
        let step = match self.pitch_step {
            0 => ruscore_core::Step::C,
            1 => ruscore_core::Step::D,
            2 => ruscore_core::Step::D,
            3 => ruscore_core::Step::D,
            4 => ruscore_core::Step::E,
            5 => ruscore_core::Step::F,
            6 => ruscore_core::Step::F,
            7 => ruscore_core::Step::G,
            8 => ruscore_core::Step::G,
            9 => ruscore_core::Step::A,
            10 => ruscore_core::Step::A,
            11 => ruscore_core::Step::B,
            _ => ruscore_core::Step::C,
        };

        let alter = self.accidental as i8;
        let duration = match self.duration_denom {
            1 => ruscore_core::Duration::Whole,
            2 => ruscore_core::Duration::Half,
            4 => ruscore_core::Duration::Quarter,
            8 => ruscore_core::Duration::Eighth,
            16 => ruscore_core::Duration::Sixteenth,
            _ => ruscore_core::Duration::Quarter,
        };

        (step, self.octave, alter, duration, 0, self.is_rest)
    }

    /// Set the pitch step from a keyboard key (C=0, D=2, E=4, F=5, G=7, A=9, B=11).
    pub fn set_step(&mut self, step: ruscore_core::Step) {
        self.pitch_step = match step {
            ruscore_core::Step::C => 0,
            ruscore_core::Step::D => 2,
            ruscore_core::Step::E => 4,
            ruscore_core::Step::F => 5,
            ruscore_core::Step::G => 7,
            ruscore_core::Step::A => 9,
            ruscore_core::Step::B => 11,
        };
    }

    /// Set the duration from a keyboard key (1=whole, 2=half, 4=quarter, 8=eighth).
    pub fn set_duration(&mut self, duration: ruscore_core::Duration) {
        self.duration_denom = match duration {
            ruscore_core::Duration::Whole => 1,
            ruscore_core::Duration::Half => 2,
            ruscore_core::Duration::Quarter => 4,
            ruscore_core::Duration::Eighth => 8,
            ruscore_core::Duration::Sixteenth => 16,
            _ => 4,
        };
    }
}
