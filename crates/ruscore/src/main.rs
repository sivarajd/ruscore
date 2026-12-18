use ruscore_ui::RuScoreApp;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions::default();
    eframe::run_native(
        "RuScore",
        options,
        Box::new(|cc| Ok(Box::new(RuScoreApp::new(cc)))),
    )
}
