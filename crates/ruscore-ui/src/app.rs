use ruscore_audio::keyboard::{KeyboardChoice, Keyboards};
use crate::theme::TEXT_HINT;
use crate::widgets::controls::{
    dialog, field, focus_by_default, footer, footer_left, primary_button, section_title, segmented, DIALOG_FORM,
    DIALOG_QUESTION, DIALOG_WIDE,
};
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
    /// Listens for MIDI keyboards from the first frame on.
    keyboards: Option<Keyboards>,
    allow_close: bool,
    /// What the title bar shows.
    window_title: String,
    /// Whether the title bar was made dark or light.
    #[cfg(windows)]
    dark_title_bar: Option<bool>,
}

impl RuScoreApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        crate::fonts::install_egui_fonts(&cc.egui_ctx);
        // Ctrl+plus and Ctrl+minus zoom the score only, not the whole window as well.
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let backend = Backend::new();
        Theme::apply(&cc.egui_ctx, backend.settings().theme_mode);
        Self::with_backend(backend)
    }

    fn with_backend(backend: Backend) -> Self {
        let draft_lily = backend.settings().lilypond_path.clone();
        let draft_sf = backend.settings().soundfont_path.clone();
        let show_recovery = Backend::has_recovery_file();
        let mut editor_page = EditorPage::new();
        editor_page.set_insert_mode(backend.settings().insert_mode);
        Self {
            backend,
            start_page: StartPage::new(),
            editor_page,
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
            keyboards: None,
            allow_close: false,
            window_title: String::new(),
            #[cfg(windows)]
            dark_title_bar: None,
        }
    }

    /// Show the open file in the title bar, with a star while it has unsaved changes.
    fn update_window_title(&mut self, ctx: &egui::Context) {
        let file = self.backend.current_path().and_then(|path| path.file_name());
        let title = match file {
            None if self.show_start && !self.backend.is_dirty() => "RuScore".to_string(),
            file => {
                let name = file.map_or("Untitled".into(), |name| name.to_string_lossy());
                let star = if self.backend.is_dirty() { "*" } else { "" };
                format!("{name}{star} - RuScore")
            }
        };
        // Every command to the window makes it draw another frame.
        if title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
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
            || self.backend.overwrite_warning().is_some()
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

    /// Save the two typed paths, loading the SoundFont if it changed.
    fn apply_settings_paths(&mut self) {
        let mut next = self.backend.settings().clone();
        next.lilypond_path = self.settings_draft_lilypond.trim().to_string();
        next.soundfont_path = self.settings_draft_soundfont.trim().to_string();
        if next != *self.backend.settings() {
            self.backend.set_settings(next);
        }
    }

    fn midi_keyboard_settings(&mut self, ui: &mut egui::Ui) {
        settings_heading(ui, "MIDI keyboard", "Press N in a score, then play to enter notes. Hold keys together for a chord.");
        let muted = Theme::muted_text(ui.visuals());
        if !ruscore_audio::keyboard::SUPPORTED {
            ui.colored_label(muted, "Only works on Windows so far.");
            return;
        }
        let state = self.keyboards.as_ref().map(Keyboards::state).unwrap_or_default();
        let mut next = self.backend.settings().clone();
        let label = |choice: &KeyboardChoice| match choice {
            KeyboardChoice::Automatic => "Automatic".to_string(),
            KeyboardChoice::Off => "Off".to_string(),
            KeyboardChoice::Named(name) => crate::fonts::ui_text(name).to_string(),
        };
        let mut choices = vec![KeyboardChoice::Automatic, KeyboardChoice::Off];
        choices.extend(state.found.iter().cloned().map(KeyboardChoice::Named));
        if !choices.contains(&next.midi_keyboard) {
            choices.push(next.midi_keyboard.clone());
        }
        egui::ComboBox::from_id_salt("midi_keyboard")
            .width(260.0)
            .selected_text(label(&next.midi_keyboard))
            .show_ui(ui, |ui| {
                for choice in choices {
                    let text = label(&choice);
                    ui.selectable_value(&mut next.midi_keyboard, choice, text);
                }
            });
        match (&state.connected, &state.problem) {
            (Some(name), _) => ui.colored_label(muted, format!("Connected: {}", crate::fonts::ui_text(name))),
            (None, Some(problem)) => {
                ui.colored_label(Theme::error_text(ui.visuals()), format!("Can't use the keyboard: {problem}"))
            }
            _ if next.midi_keyboard == KeyboardChoice::Off => ui.colored_label(muted, "Not listening to any keyboard"),
            _ => ui.colored_label(muted, "Not connected. Plug it in and it will be found."),
        };
        if next != *self.backend.settings() {
            if let Some(keyboards) = &self.keyboards {
                keyboards.choose(next.midi_keyboard.clone());
            }
            self.backend.set_settings(next);
        }
    }

    fn show_unsaved_dialog(&mut self, ctx: &egui::Context) {
        let Some(action) = self.pending_action.clone() else {
            return;
        };
        if self.backend.overwrite_warning().is_some() {
            return; // That question comes first; this one waits for its answer.
        }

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

        let modal = dialog(ctx, "unsaved_changes_modal", "Unsaved changes", DIALOG_QUESTION, |ui| {
            ui.label(prompt);
            let (mut save, mut discard, mut cancel) = (None, None, None);
            footer(ui, |ui| {
                save = Some(ui.add(primary_button("Save")));
                cancel = Some(ui.button("Cancel").on_hover_text("Esc"));
                footer_left(ui, |ui| discard = Some(ui.button("Don't save")));
            });
            let (Some(save_resp), Some(dont_save_resp), Some(cancel_resp)) = (save, discard, cancel)
            else {
                return;
            };

            if std::mem::take(&mut self.dialog_needs_focus) {
                save_resp.request_focus();
            }
            focus_by_default(ui, &save_resp);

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

    /// Ask before saving over a MuseScore file that holds more than RuScore can keep.
    fn show_overwrite_dialog(&mut self, ctx: &egui::Context) {
        let Some(warning) = self.backend.overwrite_warning().cloned() else {
            return;
        };
        let (mut save_as, mut overwrite) = (false, false);
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let title = "Keep the original file?";
        let modal = dialog(ctx, "overwrite_modal", title, DIALOG_FORM, |ui| {
            let name = warning.path.file_name().unwrap_or_default().to_string_lossy();
            ui.label(format!("RuScore cannot keep everything in {name}. Saving over it would remove:"));
            ui.add_space(8.0);
            egui::ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 280.0).max(80.0))
                .show(ui, |ui| {
                    for loss in &warning.losses {
                        ui.label(format!("\u{2022} {loss}"));
                    }
                });
            ui.add_space(8.0);
            ui.label("Save to a new file to keep the original as it is.");
            footer(ui, |ui| {
                let primary = ui.add(primary_button("Save as..."));
                focus_by_default(ui, &primary);
                save_as = primary.clicked();
                cancel |= ui.button("Cancel").on_hover_text("Esc").clicked();
                footer_left(ui, |ui| overwrite = ui.button("Overwrite").clicked());
            });
        });
        cancel |= modal.should_close();

        let saved = if save_as {
            self.backend.dismiss_overwrite_warning();
            Toolbar::save_as_dialog(&mut self.backend)
        } else if overwrite {
            self.backend.dismiss_overwrite_warning();
            self.backend.save_score(&warning.path).is_ok()
        } else {
            if cancel {
                self.backend.dismiss_overwrite_warning();
            }
            false
        };
        // Go on with what the user was doing when asked to save.
        if saved {
            if let Some(action) = self.pending_action.take() {
                self.execute_replace_action(action, ctx);
            }
        }
    }

}

impl eframe::App for RuScoreApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        #[cfg(windows)]
        {
            let dark = ui.visuals().dark_mode;
            if self.dark_title_bar != Some(dark) {
                self.dark_title_bar = Some(dark);
                crate::theme::set_title_bar(_frame, dark);
            }
        }
        self.backend.poll_background_tasks();
        if self.backend.is_waiting() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        self.backend.maybe_autosave();
        let keys = self
            .keyboards
            .get_or_insert_with(|| {
                let ctx = ui.ctx().clone();
                Keyboards::listen(self.backend.settings().midi_keyboard.clone(), move || ctx.request_repaint())
            })
            .poll();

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
        if self.pending_action.is_none() && !ui.ctx().text_edit_focused() {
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
            // F1 opens over the main window only, and closes its own dialog.
            if f1_pressed && (!modal_open || self.show_shortcuts) {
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
        // Behind a dialog or the start page, keys are only followed.
        self.editor_page.play_keys(&keys, !self.show_start && !modal_open, &mut self.backend);

        if self.show_shortcuts {
            let mut close_shortcuts = ui
                .ctx()
                .input(|i| i.key_pressed(egui::Key::Escape));
            let modal = dialog(ui.ctx(), "shortcuts_modal", "Keyboard shortcuts", DIALOG_WIDE, |ui| {
                egui::ScrollArea::vertical()
                    .max_height((ui.ctx().content_rect().height() - 180.0).max(160.0))
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                    .show(ui, |ui| {
                        StartPage::shortcuts_grid(ui, "shortcuts_modal_grid");
                    });
                footer(ui, |ui| {
                    let close_resp = ui.button("Close").on_hover_text("Esc");
                    if self.shortcuts_needs_focus {
                        close_resp.request_focus();
                        self.shortcuts_needs_focus = false;
                    }
                    if close_resp.clicked() {
                        close_shortcuts = true;
                    }
                });
            });
            if modal.should_close() || close_shortcuts {
                self.show_shortcuts = false;
                self.shortcuts_needs_focus = false;
            }
        }

        if self.show_settings {
            let mut close_settings = ui.ctx().input(|i| i.key_pressed(egui::Key::Escape));
            // Every change applies at once; a typed path applies when its field is left.
            let mut apply_paths = false;
            let modal = dialog(ui.ctx(), "settings_modal", "Settings", DIALOG_FORM, |ui| {
                settings_heading(ui, "Appearance", "Dark, light, or follow Windows.");
                let mut mode = self.backend.settings().theme_mode;
                if segmented(
                    ui,
                    &mut mode,
                    &[(ThemeMode::Dark, "Dark"), (ThemeMode::Light, "Light"), (ThemeMode::System, "System")],
                ) {
                    let mut next = self.backend.settings().clone();
                    next.theme_mode = mode;
                    self.backend.set_settings(next);
                    Theme::apply(ui.ctx(), mode);
                }

                ui.add_space(16.0);
                let mut next = self.backend.settings().clone();
                settings_heading(ui, "Note entry", "Without this, press N before typing notes.");
                ui.checkbox(&mut next.type_to_enter, "Typing A\u{2013}G starts note input");

                ui.add_space(16.0);
                settings_heading(ui, "Note sounds", "Playback and the on-screen piano are not affected.");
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
                self.midi_keyboard_settings(ui);

                ui.add_space(16.0);
                settings_heading(ui, "LilyPond program", "Leave blank to use `lilypond` from PATH.");
                ui.horizontal(|ui| {
                    let edit = ui.add(field(
                        egui::TextEdit::singleline(&mut self.settings_draft_lilypond)
                            .desired_width(ui.available_width() - 96.0)
                            .hint_text("lilypond"),
                    ));
                    apply_paths |= edit.lost_focus();
                    if self.settings_needs_focus {
                        edit.request_focus();
                        self.settings_needs_focus = false;
                    }
                    if ui.button("Browse...").on_hover_text("Locate the lilypond program").clicked() {
                        if let Some(path) = rfd::FileDialog::new().pick_file() {
                            self.settings_draft_lilypond = path.to_string_lossy().to_string();
                            apply_paths = true;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    if ui
                        .button("Detect")
                        .on_hover_text("Search PATH and common install locations")
                        .clicked()
                    {
                        match ruscore_lilypond::detect_lilypond_path() {
                            Some(found) => {
                                self.settings_draft_lilypond = found.to_string_lossy().to_string();
                                self.backend.set_status(
                                    format!("Found LilyPond at {}", found.display()),
                                    false,
                                );
                                apply_paths = true;
                            }
                            None => self.backend.set_status(
                                "LilyPond not found on PATH or standard install folders",
                                true,
                            ),
                        }
                    }
                    if !self.settings_draft_lilypond.is_empty() && ui.button("Clear").clicked() {
                        self.settings_draft_lilypond.clear();
                        apply_paths = true;
                    }
                });

                ui.add_space(16.0);
                settings_heading(
                    ui,
                    "SoundFont (.sf2, .sf3)",
                    "Leave blank to use the built-in sounds.",
                );
                ui.horizontal(|ui| {
                    let edit = ui.add(field(
                        egui::TextEdit::singleline(&mut self.settings_draft_soundfont)
                            .desired_width(ui.available_width() - 96.0)
                            .hint_text("Built-in sounds"),
                    ));
                    apply_paths |= edit.lost_focus();
                    if ui
                        .button("Browse...")
                        .on_hover_text("Play with a SoundFont (.sf2 or .sf3) of your own")
                        .clicked()
                    {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("SoundFont", &["sf2", "sf3"])
                            .pick_file()
                        {
                            self.settings_draft_soundfont = path.to_string_lossy().to_string();
                            apply_paths = true;
                        }
                    }
                });
                if !self.settings_draft_soundfont.is_empty() && ui.button("Clear").clicked() {
                    self.settings_draft_soundfont.clear();
                    apply_paths = true;
                }

                if let Some((message, true)) = self.backend.status_message() {
                    ui.add_space(8.0);
                    ui.colored_label(Theme::error_text(ui.visuals()), message);
                }
                footer(ui, |ui| {
                    if ui.button("Close").on_hover_text("Esc").clicked() {
                        close_settings = true;
                    }
                });
            });
            if apply_paths || close_settings || modal.should_close() {
                self.apply_settings_paths();
            }
            if modal.should_close() || close_settings {
                self.show_settings = false;
                self.settings_needs_focus = false;
            }
        }

        if self.show_recovery {
            let mut close_recovery = false;
            dialog(ui.ctx(), "recovery_modal", "Recover unsaved score", DIALOG_QUESTION, |ui| {
                ui.label(
                    "An auto-saved snapshot from a previous session was found. Would you like to recover it?",
                );
                footer(ui, |ui| {
                    if ui.add(primary_button("Recover")).clicked() {
                        if self.backend.recover_autosave() {
                            self.editor_page.reset_selection();
                            self.show_start = false;
                        }
                        close_recovery = true;
                    }
                    footer_left(ui, |ui| {
                        if ui.button("Discard").clicked() {
                            Backend::clear_recovery_file();
                            close_recovery = true;
                        }
                    });
                });
            });
            if close_recovery {
                self.show_recovery = false;
            }
        }

        self.show_new_score_wizard(ui.ctx());
        self.show_unsaved_dialog(ui.ctx());
        self.show_overwrite_dialog(ui.ctx());
        self.update_window_title(ui.ctx());
    }
}

/// Heading and muted hint for one group of the settings dialog.
fn settings_heading(ui: &mut egui::Ui, title: &str, hint: &str) {
    section_title(ui, title);
    ui.label(
        egui::RichText::new(hint)
            .size(TEXT_HINT)
            .color(Theme::muted_text(ui.visuals())),
    );
    ui.add_space(6.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Show the save questions once, and say where each text on screen is.
    fn frame(app: &mut RuScoreApp, ctx: &egui::Context, events: Vec<egui::Event>) -> Vec<(String, egui::Pos2)> {
        let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0)));
        let raw = egui::RawInput { events, screen_rect, ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            app.show_unsaved_dialog(ui.ctx());
            app.show_overwrite_dialog(ui.ctx());
        });
        out.textures_delta.clear();
        let mut texts = Vec::new();
        for clipped in out.shapes.drain(..) {
            if let egui::Shape::Text(text) = clipped.shape {
                texts.push((text.galley.text().to_string(), text.visual_bounding_rect().center()));
            }
        }
        texts
    }

    fn click(app: &mut RuScoreApp, ctx: &egui::Context, label: &str) {
        frame(app, ctx, vec![]); // The first frame of a dialog only measures it.
        let texts = frame(app, ctx, vec![]);
        let pos = texts.iter().find(|(text, _)| text == label).unwrap_or_else(|| panic!("{label}: {texts:?}")).1;
        frame(app, ctx, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            let button = egui::PointerButton::Primary;
            let modifiers = egui::Modifiers::NONE;
            frame(app, ctx, vec![egui::Event::PointerButton { pos, button, pressed, modifiers }]);
        }
    }

    #[test]
    fn tab_goes_round_the_unsaved_changes_buttons() {
        let mut backend = Backend::new();
        backend.append_measure();
        let mut app = RuScoreApp::with_backend(backend);
        let ctx = egui::Context::default();
        app.request_replace_action(PendingReplaceAction::NewScore, &ctx);
        for _ in 0..3 {
            frame(&mut app, &ctx, vec![]); // The first frame of a dialog only measures it.
        }
        let mut press_tab = |shift: bool| -> String {
            let modifiers = egui::Modifiers { shift, ..Default::default() };
            let key = egui::Key::Tab;
            let tab = egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
            frame(&mut app, &ctx, vec![tab]);
            frame(&mut app, &ctx, vec![]); // A focus asked for now shows in the next frame.
            let texts = frame(&mut app, &ctx, vec![]);
            let id = ctx.memory(|m| m.focused()).expect("a button has the focus");
            let rect = ctx.read_response(id).unwrap().rect;
            texts.into_iter().rfind(|(_, pos)| rect.contains(*pos)).unwrap().0
        };
        let mut order: Vec<String> = (0..3).map(|_| press_tab(false)).collect();
        assert_eq!(press_tab(false), order[0], "round and round");
        assert_eq!(press_tab(true), order[2], "and back");
        order.sort();
        assert_eq!(order, ["Cancel", "Don't save", "Save"]);
    }

    #[test]
    fn saving_before_closing_still_asks_about_a_lossy_overwrite() {
        let path = std::env::temp_dir().join(format!("ruscore_close_{}.mscx", std::process::id()));
        let mut backend = Backend::new();
        assert!(backend.save_or_ask(&path));
        let plain = std::fs::read_to_string(&path).unwrap();
        let styled = plain.replacen("<voice>", "<voice><FretDiagram><strings>6</strings></FretDiagram>", 1);
        std::fs::write(&path, &styled).unwrap();
        backend.load_score(&path).unwrap();
        backend.append_measure();

        let ctx = egui::Context::default();
        let mut app = RuScoreApp::with_backend(backend);
        app.request_replace_action(PendingReplaceAction::CloseApp, &ctx);

        // Save leads to the second question, and Esc back to the first, closing nothing.
        click(&mut app, &ctx, "Save");
        assert!(app.backend.overwrite_warning().is_some());
        let key = egui::Key::Escape;
        let modifiers = egui::Modifiers::NONE;
        let escape = egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        frame(&mut app, &ctx, vec![escape]);
        assert!(app.backend.overwrite_warning().is_none());
        assert_eq!(app.pending_action, Some(PendingReplaceAction::CloseApp));

        click(&mut app, &ctx, "Save");
        click(&mut app, &ctx, "Cancel");
        assert!(app.backend.overwrite_warning().is_none());
        assert!(app.pending_action.is_some() && app.backend.is_dirty() && !app.allow_close);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), styled, "still untouched");

        // Overwriting saves, and then the window may close.
        click(&mut app, &ctx, "Save");
        click(&mut app, &ctx, "Overwrite");
        assert!(!app.backend.is_dirty() && app.allow_close);
        assert_eq!(app.pending_action, None);
        assert!(!std::fs::read_to_string(&path).unwrap().contains("pageWidth"));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn the_title_bar_names_the_open_file() {
        let ctx = egui::Context::default();
        let mut app = RuScoreApp::with_backend(Backend::new());
        app.update_window_title(&ctx);
        assert_eq!(app.window_title, "RuScore");
        app.show_start = false;
        app.update_window_title(&ctx);
        assert_eq!(app.window_title, "Untitled - RuScore");

        let path = std::env::temp_dir().join(format!("ruscore title {}.mscz", std::process::id()));
        app.backend.save_score(&path).unwrap();
        app.update_window_title(&ctx);
        let name = path.file_name().unwrap().to_string_lossy();
        assert_eq!(app.window_title, format!("{name} - RuScore"));
        app.backend.append_measure();
        app.update_window_title(&ctx);
        assert_eq!(app.window_title, format!("{name}* - RuScore"));
        std::fs::remove_file(&path).ok();
    }
}
