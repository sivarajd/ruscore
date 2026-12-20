use crate::pages::start::StartAction;
use crate::{Backend, EditorPage, ScoreView, StartPage, Theme, Toolbar, Transport};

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
    pending_action: Option<PendingReplaceAction>,
    allow_close: bool,
}

impl RuScoreApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        crate::fonts::install_egui_fonts(&cc.egui_ctx);
        cc.egui_ctx.set_visuals(Theme::dark());
        Self {
            backend: Backend::new(),
            start_page: StartPage::new(),
            editor_page: EditorPage::new(),
            transport: Transport::new(),
            show_start: true,
            show_shortcuts: false,
            pending_action: None,
            allow_close: false,
        }
    }

    pub fn score_view(&self) -> &ScoreView {
        self.editor_page.score_view()
    }

    fn request_replace_action(&mut self, action: PendingReplaceAction, ctx: &egui::Context) {
        if self.backend.is_dirty() {
            self.pending_action = Some(action);
        } else {
            self.execute_replace_action(action, ctx);
        }
    }

    fn execute_replace_action(&mut self, action: PendingReplaceAction, ctx: &egui::Context) {
        match action {
            PendingReplaceAction::NewScore => {
                self.backend.new_score();
                self.editor_page.reset_selection();
                self.show_start = false;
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
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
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

        egui::Window::new("Unsaved Changes")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_min_width(340.0);
                ui.label(prompt);
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::Button::new("Save").fill(Theme::ACCENT))
                        .clicked()
                        && Toolbar::save_file_dialog(&mut self.backend)
                    {
                        close_dialog = true;
                        run_action = true;
                    }
                    if ui.button("Don't Save").clicked() {
                        close_dialog = true;
                        run_action = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close_dialog = true;
                    }
                });
            });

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

        if ui.ctx().input(|i| i.viewport().close_requested())
            && self.backend.is_dirty()
            && !self.allow_close
        {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.pending_action = Some(PendingReplaceAction::CloseApp);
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

            if new_pressed {
                self.request_replace_action(PendingReplaceAction::NewScore, ui.ctx());
            }
            if open_pressed {
                self.request_replace_action(PendingReplaceAction::OpenScore, ui.ctx());
            }
            if f1_pressed {
                self.show_shortcuts = !self.show_shortcuts;
            }
        }

        // Top MuseScore-style main toolbar.
        egui::Panel::top("toolbar_panel").show(ui, |ui| {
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
            self.editor_page.ui(ui, &mut self.backend);
            if self.pending_action.is_none() {
                self.editor_page
                    .handle_keyboard_input(ui.ctx(), &mut self.backend);
            }
        }

        if self.show_shortcuts {
            let mut open = self.show_shortcuts;
            egui::Window::new("Keyboard Shortcuts (F1)")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .show(ui.ctx(), |ui| {
                    StartPage::shortcuts_grid(ui, "shortcuts_modal_grid");
                });
            self.show_shortcuts = open;
        }

        self.show_unsaved_dialog(ui.ctx());
    }
}
