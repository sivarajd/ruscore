use crate::pages::new_score::{NewScoreWizard, WizardAction};
use crate::pages::start::StartAction;
use crate::{Backend, EditorPage, ScoreView, StartPage, Theme, ThemeMode, Toolbar, Transport};

#[derive(Debug, Clone, PartialEq, Eq)]
enum PendingReplaceAction {
    NewScore,
    OpenScore,
    OpenRecent(std::path::PathBuf),
    CloseApp,
}

pub struct RuScoreApp {
    backend: Backend,
    start_page: StartPage,
    editor_page: EditorPage,
    transport: Transport,
    show_start: bool,
    show_shortcuts: bool,
    show_settings: bool,
    show_recovery: bool,
    pending_action: Option<PendingReplaceAction>,
    /// The New Score wizard while it is open.
    new_score: Option<NewScoreWizard>,
    dialog_needs_focus: bool,
    shortcuts_needs_focus: bool,
    settings_needs_focus: bool,
    settings_draft_lilypond: String,
    settings_draft_soundfont: String,
    allow_close: bool,
}

impl RuScoreApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        crate::fonts::install_egui_fonts(&cc.egui_ctx);
        let backend = Backend::new();
        let initial_theme = backend.settings().theme_mode;
        Theme::apply(&cc.egui_ctx, initial_theme);
        let draft_lily = backend.settings().lilypond_path.clone();
        let draft_sf = backend.settings().soundfont_path.clone();
        let show_recovery = Backend::has_recovery_file();
        Self {
            backend,
            start_page: StartPage::new(),
            editor_page: EditorPage::new(),
            transport: Transport::new(),
            show_start: true,
            show_shortcuts: false,
            show_settings: false,
            show_recovery,
            pending_action: None,
            new_score: None,
            dialog_needs_focus: false,
            shortcuts_needs_focus: false,
            settings_needs_focus: false,
            settings_draft_lilypond: draft_lily,
            settings_draft_soundfont: draft_sf,
            allow_close: false,
        }
    }

    /// Open a score named on the command line and leave the start page.
    /// On failure the start page stays up and the error text is returned.
    pub fn open_at_startup(&mut self, path: &std::path::Path) -> Result<(), String> {
        self.backend.load_score(path).map_err(|e| e.to_string())?;
        self.editor_page.reset_selection();
        self.start_page.refresh_recent();
        self.show_start = false;
        Ok(())
    }

    pub fn score_view(&self) -> &ScoreView {
        self.editor_page.score_view()
    }

    fn request_replace_action(&mut self, action: PendingReplaceAction, ctx: &egui::Context) {
        if self.backend.is_dirty() {
            self.pending_action = Some(action);
            self.dialog_needs_focus = true;
        } else {
            self.execute_replace_action(action, ctx);
        }
    }

    fn execute_replace_action(&mut self, action: PendingReplaceAction, ctx: &egui::Context) {
        match action {
            PendingReplaceAction::NewScore => {
                self.new_score = Some(NewScoreWizard::new());
            }
            PendingReplaceAction::OpenScore => {
                if Toolbar::open_file_dialog(&mut self.backend) {
                    self.editor_page.reset_selection();
                    self.start_page.refresh_recent();
                    self.show_start = false;
                }
            }
            PendingReplaceAction::OpenRecent(path) => {
                if self.backend.load_score(&path).is_ok() {
                    self.editor_page.reset_selection();
                    self.start_page.refresh_recent();
                    self.show_start = false;
                }
            }
            PendingReplaceAction::CloseApp => {
                Backend::clear_recovery_file();
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    /// Whether any dialog covers the main window.
    fn modal_open(&self) -> bool {
        self.pending_action.is_some()
            || self.new_score.is_some()
            || self.show_shortcuts
            || self.show_settings
            || self.show_recovery
    }

    fn show_new_score_wizard(&mut self, ctx: &egui::Context) {
        let Some(wizard) = &mut self.new_score else {
            return;
        };
        match wizard.ui(ctx) {
            WizardAction::None => {}
            WizardAction::Cancel => self.new_score = None,
            WizardAction::Create(setup) => {
                if self.backend.new_score_from(&setup) {
                    self.new_score = None;
                    self.editor_page.reset_selection();
                    self.show_start = false;
                }
            }
        }
    }

    fn show_unsaved_dialog(&mut self, ctx: &egui::Context) {
        let Some(action) = self.pending_action.clone() else {
            return;
        };

        let prompt = match &action {
            PendingReplaceAction::NewScore => {
                "You have unsaved changes. Save before creating a new score?"
            }
            PendingReplaceAction::OpenScore | PendingReplaceAction::OpenRecent(_) => {
                "You have unsaved changes. Save before opening another score?"
            }
            PendingReplaceAction::CloseApp => {
                "You have unsaved changes. Save before closing RuScore?"
            }
        };

        let mut close_dialog = false;
        let mut run_action = false;

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close_dialog = true;
        }

        let modal = egui::Modal::new(egui::Id::unique("unsaved_changes_modal")).show(ctx, |ui| {
            ui.set_min_width(340.0);
            ui.heading("Unsaved Changes");
            ui.add_space(6.0);
            ui.label(prompt);
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let save_resp = ui.add(egui::Button::new(egui::RichText::new("Save").color(egui::Color32::WHITE))
                    .fill(Theme::ACCENT));
                let dont_save_resp = ui.button("Don't Save");
                let cancel_resp = ui.button("Cancel");

                if self.dialog_needs_focus {
                    save_resp.request_focus();
                    self.dialog_needs_focus = false;
                }

                // Trap Tab / Shift+Tab focus cleanly inside Save <-> Don't Save <-> Cancel.
                let buttons = [&save_resp, &dont_save_resp, &cancel_resp];
                let focused_idx = buttons.iter().position(|r| r.has_focus());
                if let Some(idx) = focused_idx {
                    let (tab, shift) = ctx.input(|i| {
                        (i.key_pressed(egui::Key::Tab), i.modifiers.shift)
                    });
                    if tab {
                        let next = if shift {
                            (idx + buttons.len() - 1) % buttons.len()
                        } else {
                            (idx + 1) % buttons.len()
                        };
                        buttons[next].request_focus();
                    }
                } else {
                    save_resp.request_focus();
                }

                if save_resp.clicked() && Toolbar::save_file_dialog(&mut self.backend) {
                    close_dialog = true;
                    run_action = true;
                }
                if dont_save_resp.clicked() {
                    close_dialog = true;
                    run_action = true;
                }
                if cancel_resp.clicked() {
                    close_dialog = true;
                }
            });
        });

        if modal.should_close() {
            close_dialog = true;
        }

        if close_dialog {
            self.pending_action = None;
        }
        if run_action {
            self.execute_replace_action(action, ctx);
        }
    }
}

impl eframe::App for RuScoreApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.backend.poll_background_tasks();
        self.backend.maybe_autosave();

        if ui.ctx().input(|i| i.viewport().close_requested())
            && !self.backend.is_dirty()
        {
            Backend::clear_recovery_file();
        }

        if ui.ctx().input(|i| i.viewport().close_requested())
            && self.backend.is_dirty()
            && !self.allow_close
        {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.pending_action = Some(PendingReplaceAction::CloseApp);
            self.dialog_needs_focus = true;
        }
        // Global file shortcuts (Ctrl+N, Ctrl+O) and F1 shortcuts help.
        if self.pending_action.is_none() && !ui.ctx().egui_wants_keyboard_input() {
            let (new_pressed, open_pressed, f1_pressed) = ui.ctx().input(|i| {
                let mut n = false;
                let mut o = false;
                let mut f1 = false;
                for ev in &i.events {
                    if let egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } = ev
                    {
                        if *key == egui::Key::F1 {
                            f1 = true;
                        } else if modifiers.command || modifiers.ctrl {
                            if *key == egui::Key::N {
                                n = true;
                            } else if *key == egui::Key::O {
                                o = true;
                            }
                        }
                    }
                }
                (n, o, f1)
            });

            // Ctrl+N and Ctrl+O wait until open dialogs are dealt with.
            let modal_open = self.modal_open();
            if new_pressed && !modal_open {
                self.request_replace_action(PendingReplaceAction::NewScore, ui.ctx());
            }
            if open_pressed && !modal_open && self.pending_action.is_none() {
                self.request_replace_action(PendingReplaceAction::OpenScore, ui.ctx());
            }
            if f1_pressed && self.new_score.is_none() {
                self.show_shortcuts = !self.show_shortcuts;
                if self.show_shortcuts {
                    self.shortcuts_needs_focus = true;
                }
            }
        }

        let modal_open = self.modal_open();

        // Top MuseScore-style main toolbar.
        egui::Panel::top("toolbar_panel").show(ui, |ui| {
            if modal_open {
                ui.disable();
            }
            let mut toolbar = Toolbar::new(
                &mut self.backend,
                self.show_start,
                self.editor_page.show_palettes,
                self.editor_page.show_inspector,
                self.editor_page.score_view().zoom,
            );
            let actions = toolbar.ui(ui);
            if actions.request_new {
                self.request_replace_action(PendingReplaceAction::NewScore, ui.ctx());
            }
            if actions.request_open {
                self.request_replace_action(PendingReplaceAction::OpenScore, ui.ctx());
            }
            if actions.toggle_shortcuts {
                self.show_shortcuts = !self.show_shortcuts;
                if self.show_shortcuts {
                    self.shortcuts_needs_focus = true;
                }
            }
            if actions.toggle_settings {
                self.show_settings = !self.show_settings;
                if self.show_settings {
                    self.settings_draft_lilypond = self.backend.settings().lilypond_path.clone();
                    self.settings_draft_soundfont = self.backend.settings().soundfont_path.clone();
                    self.settings_needs_focus = true;
                }
            }
            if actions.open_editor {
                self.show_start = false;
            }
            if actions.score_replaced {
                self.editor_page.reset_selection();
            }
            if actions.toggle_palettes {
                self.editor_page.show_palettes = !self.editor_page.show_palettes;
            }
            if actions.toggle_inspector {
                self.editor_page.show_inspector = !self.editor_page.show_inspector;
            }
            if actions.zoom_delta != 0.0 {
                self.editor_page
                    .score_view_mut()
                    .adjust_zoom(actions.zoom_delta);
            }
            if actions.zoom_reset {
                self.editor_page.score_view_mut().reset_zoom();
            }
        });

        // Bottom transport & status bar.
        egui::Panel::bottom("transport_panel").show(ui, |ui| {
            if modal_open {
                ui.disable();
            }
            self.transport.ui(
                ui,
                &mut self.backend,
                !self.show_start && self.editor_page.note_input_active(),
                self.editor_page.insert_mode(),
                self.editor_page.active_voice(),
                if self.show_start {
                    None
                } else {
                    self.editor_page.score_view().selected.as_ref()
                },
            );
        });

        if self.show_start {
            egui::CentralPanel::default().show(ui, |ui| {
                if modal_open {
                    ui.disable();
                }
                match self.start_page.ui_action(ui, &self.backend) {
                    StartAction::NewScore => {
                        self.request_replace_action(PendingReplaceAction::NewScore, ui.ctx());
                    }
                    StartAction::OpenScore => {
                        self.request_replace_action(PendingReplaceAction::OpenScore, ui.ctx());
                    }
                    StartAction::OpenRecent(path) => {
                        self.request_replace_action(
                            PendingReplaceAction::OpenRecent(path),
                            ui.ctx(),
                        );
                    }
                    StartAction::None => {}
                }
            });
        } else {
            if modal_open {
                ui.disable();
            }
            self.editor_page.ui(ui, &mut self.backend);
            if !modal_open {
                self.editor_page
                    .handle_keyboard_input(ui.ctx(), &mut self.backend);
            }
        }

        if self.show_shortcuts {
            let mut close_shortcuts = ui
                .ctx()
                .input(|i| i.key_pressed(egui::Key::Escape));
            let modal = egui::Modal::new(egui::Id::unique("shortcuts_modal")).show(ui.ctx(), |ui| {
                ui.set_min_width(ui.ctx().content_rect().width().min(720.0));
                ui.horizontal(|ui| {
                    ui.heading("Keyboard Shortcuts (F1)");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close_resp = ui.button("Close (Esc)");
                        if self.shortcuts_needs_focus {
                            close_resp.request_focus();
                            self.shortcuts_needs_focus = false;
                        }
                        if close_resp.clicked() {
                            close_shortcuts = true;
                        }
                    });
                });
                ui.separator();
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .max_height((ui.ctx().content_rect().height() - 140.0).max(200.0))
                    .show(ui, |ui| {
                        StartPage::shortcuts_grid(ui, "shortcuts_modal_grid");
                    });
            });
            if modal.should_close() || close_shortcuts {
                self.show_shortcuts = false;
                self.shortcuts_needs_focus = false;
            }
        }

        if self.show_settings {
            let mut close_settings = ui.ctx().input(|i| i.key_pressed(egui::Key::Escape));
            let modal = egui::Modal::new(egui::Id::unique("settings_modal")).show(ui.ctx(), |ui| {
                ui.set_min_width(ui.ctx().content_rect().width().min(520.0));
                ui.label(egui::RichText::new("Settings").size(18.0).strong());
                ui.add_space(12.0);

                settings_heading(ui, "Appearance", "Dark, light, or follow Windows.");
                let cur_mode = self.backend.settings().theme_mode;
                ui.horizontal(|ui| {
                    for (mode, label) in [
                        (ThemeMode::Dark, "Dark"),
                        (ThemeMode::Light, "Light"),
                        (ThemeMode::System, "System"),
                    ] {
                        if ui.selectable_label(cur_mode == mode, label).clicked() {
                            let mut next = self.backend.settings().clone();
                            next.theme_mode = mode;
                            self.backend.set_settings(next);
                            Theme::apply(ui.ctx(), mode);
                        }
                    }
                });

                ui.add_space(16.0);
                settings_heading(ui, "Note sounds", "Playback and the on-screen piano are not affected.");
                let mut next = self.backend.settings().clone();
                ui.checkbox(&mut next.mute_entry, "Mute notes while typing, editing or selecting");

                ui.add_space(16.0);
                settings_heading(ui, "On-screen piano", "The lowest and highest keys shown.");
                ui.horizontal(|ui| {
                    let (low, high) = next.piano_range;
                    let white = |m: &u8| !matches!(m % 12, 1 | 3 | 6 | 8 | 10);
                    // At least an octave.
                    let lows: Vec<u8> = (21..=high - 12).filter(white).collect();
                    let highs: Vec<u8> = (low + 12..=108).filter(white).collect();
                    for (label, value, choices) in [
                        ("From", &mut next.piano_range.0, lows),
                        ("To", &mut next.piano_range.1, highs),
                    ] {
                        ui.label(label);
                        egui::ComboBox::from_id_salt(label)
                            .width(64.0)
                            .selected_text(crate::pages::editor::key_label(*value))
                            .show_ui(ui, |ui| {
                                for key in choices {
                                    let name = crate::pages::editor::key_label(key);
                                    ui.selectable_value(value, key, name);
                                }
                            });
                    }
                    if ui.button("Reset").on_hover_text("B2 to C6").clicked() {
                        next.piano_range = crate::backend::AppSettings::default().piano_range;
                    }
                });
                if next != *self.backend.settings() {
                    self.backend.set_settings(next);
                }

                ui.add_space(16.0);
                settings_heading(
                    ui,
                    "LilyPond executable",
                    "Leave blank to use `lilypond` from PATH.",
                );
                egui::Grid::new("settings_lilypond_grid")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("Path");
                        ui.horizontal(|ui| {
                            let edit = ui.add(
                                egui::TextEdit::singleline(&mut self.settings_draft_lilypond)
                                    .desired_width(300.0)
                                    .hint_text("lilypond"),
                            );
                            if self.settings_needs_focus {
                                edit.request_focus();
                                self.settings_needs_focus = false;
                            }
                            if ui
                                .button("Browse...")
                                .on_hover_text("Locate the lilypond executable")
                                .clicked()
                            {
                                if let Some(path) = rfd::FileDialog::new().pick_file() {
                                    self.settings_draft_lilypond = path.to_string_lossy().to_string();
                                }
                            }
                        });
                        ui.end_row();

                        ui.label("");
                        ui.horizontal(|ui| {
                            if ui
                                .button("Auto-detect")
                                .on_hover_text("Search PATH and common install locations")
                                .clicked()
                            {
                                match ruscore_lilypond::detect_lilypond_path() {
                                    Some(found) => {
                                        self.settings_draft_lilypond =
                                            found.to_string_lossy().to_string();
                                        self.backend.set_status(
                                            format!("Found LilyPond at {}", found.display()),
                                            false,
                                        );
                                    }
                                    None => {
                                        self.backend.set_status(
                                            "LilyPond not found on PATH or standard install folders",
                                            true,
                                        );
                                    }
                                }
                            }
                            if !self.settings_draft_lilypond.is_empty()
                                && ui.button("Clear").clicked()
                            {
                                self.settings_draft_lilypond.clear();
                            }
                        });
                        ui.end_row();
                    });

                ui.add_space(16.0);
                settings_heading(
                    ui,
                    "SoundFont (.sf2, .sf3)",
                    "Leave blank to use the built-in synthesizer.",
                );
                egui::Grid::new("settings_soundfont_grid")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("Path");
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.settings_draft_soundfont)
                                    .desired_width(300.0)
                                    .hint_text("Built-in synth"),
                            );
                            if ui
                                .button("Browse...")
                                .on_hover_text("Select a SoundFont (.sf2 or .sf3) file for richer playback")
                                .clicked()
                            {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("SoundFont", &["sf2", "sf3"])
                                    .pick_file()
                                {
                                    self.settings_draft_soundfont =
                                        path.to_string_lossy().to_string();
                                }
                            }
                        });
                        ui.end_row();

                        if !self.settings_draft_soundfont.is_empty() {
                            ui.label("");
                            if ui.button("Clear").clicked() {
                                self.settings_draft_soundfont.clear();
                            }
                            ui.end_row();
                        }
                    });

                ui.add_space(18.0);
                ui.separator();
                ui.add_space(8.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Right to left: Save is the primary action at the right edge.
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new("Save").color(egui::Color32::WHITE))
                                .fill(Theme::ACCENT),
                        )
                        .clicked()
                    {
                        let mut next = self.backend.settings().clone();
                        next.lilypond_path = self.settings_draft_lilypond.trim().to_string();
                        next.soundfont_path = self.settings_draft_soundfont.trim().to_string();
                        self.backend.set_settings(next);
                        if !self.backend.status_message().is_some_and(|(_, err)| err) {
                            self.backend.set_status("Settings saved", false);
                        }
                        close_settings = true;
                    }
                    if ui.button("Close (Esc)").clicked() {
                        close_settings = true;
                    }
                });
            });
            if modal.should_close() || close_settings {
                self.show_settings = false;
                self.settings_needs_focus = false;
            }
        }

        if self.show_recovery {
            let mut close_recovery = false;
            egui::Modal::new(egui::Id::unique("recovery_modal")).show(ui.ctx(), |ui| {
                ui.set_min_width(360.0);
                ui.heading("Recover Unsaved Score");
                ui.add_space(6.0);
                ui.label(
                    "An auto-saved snapshot from a previous session was found. Would you like to recover it?",
                );
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Recover").color(egui::Color32::WHITE),
                            )
                            .fill(Theme::ACCENT),
                        )
                        .clicked()
                    {
                        if self.backend.recover_autosave() {
                            self.editor_page.reset_selection();
                            self.show_start = false;
                        }
                        close_recovery = true;
                    }
                    if ui.button("Discard").clicked() {
                        Backend::clear_recovery_file();
                        close_recovery = true;
                    }
                });
            });
            if close_recovery {
                self.show_recovery = false;
            }
        }

        self.show_new_score_wizard(ui.ctx());
        self.show_unsaved_dialog(ui.ctx());
    }
}

/// Heading and muted hint for one group of the settings dialog.
fn settings_heading(ui: &mut egui::Ui, title: &str, hint: &str) {
    ui.label(egui::RichText::new(title).size(14.0).strong());
    ui.label(
        egui::RichText::new(hint)
            .size(12.0)
            .color(Theme::muted_text(ui.visuals())),
    );
    ui.add_space(6.0);
}
