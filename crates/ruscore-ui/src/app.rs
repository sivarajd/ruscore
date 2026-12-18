use crate::{Backend, EditorPage, ScoreView, StartPage, Toolbar, Transport};

pub struct RuScoreApp {
    backend: Backend,
    start_page: StartPage,
    editor_page: EditorPage,
    transport: Transport,
    show_start: bool,
}

impl RuScoreApp {
    pub fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        let backend = Backend::new();
        let transport = Transport::new();
        Self {
            backend,
            start_page: StartPage::new(),
            editor_page: EditorPage::new(),
            transport,
            show_start: true,
        }
    }
}

impl eframe::App for RuScoreApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Top toolbar.
        egui::Panel::top("toolbar_panel").show(ui, |ui| {
            let mut toolbar = Toolbar::new(&mut self.backend);
            if toolbar.ui(ui) {
                self.show_start = false;
            }
        });

        // Bottom transport panel.
        egui::Panel::bottom("transport_panel").show(ui, |ui| {
            self.transport.ui(ui, &self.backend);
        });

        if self.show_start {
            if self.start_page.ui(ui, &mut self.backend) {
                self.show_start = false;
            }
        } else {
            if self.editor_page.ui(ui, &mut self.backend) {
                // Score was modified; score_view will re-render on next frame.
            }
        }

        // Phase 5 item 20: keyboard note entry (handled by editor page).
        self.editor_page
            .handle_keyboard_input(ui.ctx(), &mut self.backend);

        ui.ctx().request_repaint();
    }
}

impl RuScoreApp {
    /// Access the score view for external queries (e.g. tests).
    pub fn score_view(&self) -> &ScoreView {
        self.editor_page.score_view()
    }
}
