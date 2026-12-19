use crate::{Backend, EditorPage, ScoreView, StartPage, Theme, Toolbar, Transport};

pub struct RuScoreApp {
    backend: Backend,
    start_page: StartPage,
    editor_page: EditorPage,
    transport: Transport,
    show_start: bool,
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
        }
    }

    pub fn score_view(&self) -> &ScoreView {
        self.editor_page.score_view()
    }
}

impl eframe::App for RuScoreApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Global file shortcuts (Ctrl+N, Ctrl+O) work on both Start and Editor pages.
        if !ui.ctx().egui_wants_keyboard_input() {
            let (new_pressed, open_pressed) = ui.ctx().input(|i| {
                let mut n = false;
                let mut o = false;
                for ev in &i.events {
                    if let egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } = ev
                    {
                        if modifiers.command || modifiers.ctrl {
                            if *key == egui::Key::N {
                                n = true;
                            } else if *key == egui::Key::O {
                                o = true;
                            }
                        }
                    }
                }
                (n, o)
            });

            if new_pressed {
                self.backend.new_score();
                self.editor_page.reset_selection();
                self.show_start = false;
            }
            if open_pressed && Toolbar::open_file_dialog(&mut self.backend) {
                self.editor_page.reset_selection();
                self.show_start = false;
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
            if actions.go_home {
                self.show_start = true;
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
            );
        });

        if self.show_start {
            egui::CentralPanel::default().show(ui, |ui| {
                if self.start_page.ui(ui, &mut self.backend) {
                    self.editor_page.reset_selection();
                    self.show_start = false;
                }
            });
        } else {
            self.editor_page.ui(ui, &mut self.backend);
            self.editor_page
                .handle_keyboard_input(ui.ctx(), &mut self.backend);
        }
    }
}
