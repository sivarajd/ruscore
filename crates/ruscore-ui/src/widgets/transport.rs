use crate::Backend;

/// Transport widget: play/stop/loop controls for score playback.
pub struct Transport {}

impl Default for Transport {
    fn default() -> Self {
        Self::new()
    }
}

impl Transport {
    pub fn new() -> Self {
        Self {}
    }

    /// Show the transport in the given UI.
    /// Returns true if playback state changed.
    pub fn ui(&mut self, ui: &mut egui::Ui, backend: &Backend) -> bool {
        let mut changed = false;
        let playing = backend.is_playing();

        ui.horizontal(|ui| {
            let play_label = if playing { "Stop" } else { "Play" };
            let play_icon = if playing { "■" } else { "▶" };
            if ui.button(format!("{} {}", play_icon, play_label)).clicked() {
                if playing {
                    backend.stop_audio();
                } else {
                    let _ = backend.play_score();
                }
                changed = true;
            }

            ui.separator();

            // Position display.
            let pos_secs = backend.get_position_secs();
            let pos_str = format_pos(pos_secs);
            ui.label(format!("Position: {pos_str}"));

            ui.separator();

            ui.label("Tempo:");
            let _ = ui.add(egui::Slider::new(&mut 1.0_f32, 0.5..=2.0).text("×"));
        });

        // Request repaint while playing to update position display.
        if playing {
            ui.ctx().request_repaint();
        }

        changed
    }
}

/// Format seconds as MM:SS.
fn format_pos(secs: f64) -> String {
    let total = secs as u64;
    let minutes = total / 60;
    let seconds = total % 60;
    let centis = ((secs.fract() * 100.0) as u64) % 100;
    format!("{minutes}:{seconds:02}.{centis:02}")
}
