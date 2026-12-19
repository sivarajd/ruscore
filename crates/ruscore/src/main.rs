use ruscore_ui::RuScoreApp;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1400.0, 860.0])
            .with_min_inner_size([960.0, 620.0]),
        ..Default::default()
    };
    eframe::run_native(
        "RuScore",
        options,
        Box::new(|cc| Ok(Box::new(RuScoreApp::new(cc)))),
    )
}
