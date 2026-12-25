use crate::icons::{icon_button, icon_text_button, icon_text_toggle_subtle, Icon};
use crate::widgets::score_view::ZOOM_STEP;
use crate::{Backend, LilyPondFormat, Theme};
use ruscore_core::player_parts::{part_file_names, player_name};

/// Actions requested from the main toolbar.
#[derive(Default)]
pub struct ToolbarActions {
    pub open_editor: bool,
    pub request_new: bool,
    pub request_open: bool,
    pub toggle_palettes: bool,
    pub toggle_inspector: bool,
    pub toggle_shortcuts: bool,
    pub toggle_settings: bool,
    pub zoom_delta: f32,
    pub zoom_reset: bool,
    pub score_replaced: bool,
}

/// Top MuseScore-style main toolbar with crisp vector icons.
pub struct Toolbar<'a> {
    backend: &'a mut Backend,
    show_start: bool,
    show_palettes: bool,
    show_inspector: bool,
    zoom: f32,
}

impl<'a> Toolbar<'a> {
    pub fn new(
        backend: &'a mut Backend,
        show_start: bool,
        show_palettes: bool,
        show_inspector: bool,
        zoom: f32,
    ) -> Self {
        Self {
            backend,
            show_start,
            show_palettes,
            show_inspector,
            zoom,
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) -> ToolbarActions {
        let mut actions = ToolbarActions::default();

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            ui.spacing_mut().interact_size.y = 28.0;
            Theme::flatten_buttons(ui);

            if icon_text_button(
                ui,
                Icon::NewFile,
                "New",
                false,
                true,
                "New score (Ctrl+N)",
            )
            .clicked()
            {
                actions.request_new = true;
            }

            if icon_text_button(
                ui,
                Icon::OpenFolder,
                "Open",
                false,
                true,
                "Open score (Ctrl+O)",
            )
            .clicked()
            {
                actions.request_open = true;
            }

            if icon_text_button(ui, Icon::Save, "Save", false, true, "Save score (Ctrl+S)")
                .clicked()
            {
                Self::save_file_dialog(self.backend);
            }
            if ui
                .button("Save as...")
                .on_hover_text("Save to a new file (Ctrl+Shift+S)")
                .clicked()
            {
                Self::save_as_dialog(self.backend);
            }

            ui.menu_button("Export", |ui| {
                let shown = self.backend.shown_part();
                if let Some(part) = shown {
                    let name = crate::fonts::ui_text(&player_name(self.backend.score(), part));
                    if ui.button(format!("PDF of the part for {name}")).clicked() {
                        let names = part_file_names(self.backend.score());
                        Self::export_pdf_dialog(self.backend, Some(part), Some(&names[part]));
                        ui.close();
                    }
                }
                let label = if shown.is_some() { "PDF of the full score" } else { "PDF (.pdf)" };
                if ui.button(label).clicked() {
                    Self::export_pdf_dialog(self.backend, None, None);
                    ui.close();
                }
                if self.backend.score().parts.len() > 1
                    && ui
                        .button("All parts as PDFs...")
                        .on_hover_text("One PDF for each instrument, in a folder you choose")
                        .clicked()
                {
                    Self::export_parts_dialog(self.backend);
                    ui.close();
                }
                ui.separator();
                if ui.button("MusicXML (.musicxml)").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("MusicXML", &["musicxml", "xml"])
                        .save_file()
                    {
                        self.backend.export_copy(&path);
                    }
                    ui.close();
                }
                if ui.button("MIDI (.mid)").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("MIDI", &["mid", "midi"])
                        .save_file()
                    {
                        self.backend.export_copy(&path);
                    }
                    ui.close();
                }
                ui.separator();
                if ui.button("LilyPond source (.ly)").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("LilyPond source", &["ly"])
                        .save_file()
                    {
                        let _ = self.backend.export_lilypond(&path);
                    }
                    ui.close();
                }
                if ui.button("Compile with LilyPond...").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("PDF", &["pdf"])
                        .add_filter("SVG", &["svg"])
                        .add_filter("PostScript", &["ps"])
                        .add_filter("MIDI", &["mid", "midi"])
                        .save_file()
                    {
                        let format = match path
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|s| s.to_ascii_lowercase())
                            .as_deref()
                        {
                            Some("mid" | "midi") => LilyPondFormat::Midi,
                            Some("ps") => LilyPondFormat::Ps,
                            Some("svg") => LilyPondFormat::Svg,
                            _ => LilyPondFormat::Pdf,
                        };
                        self.backend.compile_lilypond_async(path, format);
                    }
                    ui.close();
                }
            });

            ui.separator();

            let can_undo = self.backend.app().can_undo();
            if icon_button(ui, Icon::Undo, 28.0, false, can_undo, "Undo (Ctrl+Z)").clicked()
                && can_undo
            {
                self.backend.undo();
            }

            let can_redo = self.backend.app().can_redo();
            if icon_button(
                ui,
                Icon::Redo,
                28.0,
                false,
                can_redo,
                "Redo (Ctrl+Y / Ctrl+Shift+Z)",
            )
            .clicked()
                && can_redo
            {
                self.backend.redo();
            }

            if !self.show_start {
                ui.separator();

                if icon_text_button(
                    ui,
                    Icon::AddBar,
                    "Add bar",
                    false,
                    true,
                    "Append bar (Ctrl+B)",
                )
                .clicked()
                {
                    self.backend.append_measure();
                }

                self.part_picker(ui);

                ui.separator();

                if icon_button(ui, Icon::ZoomOut, 28.0, false, true, "Zoom out (Ctrl+-)")
                    .clicked()
                {
                    actions.zoom_delta = -ZOOM_STEP;
                }
                if ui
                    .button(format!("{:.0}%", self.zoom * 100.0))
                    .on_hover_text("Fit the page width, up to 100% (Ctrl+0)")
                    .clicked()
                {
                    actions.zoom_reset = true;
                }
                if icon_button(ui, Icon::ZoomIn, 28.0, false, true, "Zoom in (Ctrl++)")
                    .clicked()
                {
                    actions.zoom_delta = ZOOM_STEP;
                }

                ui.separator();

                if icon_text_toggle_subtle(
                    ui,
                    Icon::Palettes,
                    "Palettes",
                    self.show_palettes,
                    "Palettes panel (F9)",
                )
                .clicked()
                {
                    actions.toggle_palettes = true;
                }

                if icon_text_toggle_subtle(
                    ui,
                    Icon::Properties,
                    "Properties",
                    self.show_inspector,
                    "Properties panel (F8)",
                )
                .clicked()
                {
                    actions.toggle_inspector = true;
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                if icon_button(ui, Icon::Keyboard, 28.0, false, true, "Keyboard shortcuts (F1)")
                    .clicked()
                {
                    actions.toggle_shortcuts = true;
                }
                if icon_button(ui, Icon::Settings, 28.0, false, true, "Settings").clicked() {
                    actions.toggle_settings = true;
                }
                if !self.show_start {
                    ui.separator();
                    let dirty_mark = if self.backend.is_dirty() { " *" } else { "" };
                    let title = if self.backend.score().metadata.title.is_empty() {
                        "Untitled Score"
                    } else {
                        &self.backend.score().metadata.title
                    };
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!("{title}{dirty_mark}")).color(
                                if self.backend.is_dirty() {
                                    Theme::insert_text(ui.visuals())
                                } else {
                                    ui.visuals().text_color()
                                },
                            ),
                        )
                        .truncate(),
                    );
                }
            });
        });

        actions
    }

    /// Which music is on the page: that of everyone, or of one player.
    fn part_picker(&mut self, ui: &mut egui::Ui) {
        let count = self.backend.score().parts.len();
        let shown = self.backend.shown_part();
        if count < 2 && shown.is_none() {
            return;
        }
        ui.separator();
        let name = |part: Option<usize>| match part {
            Some(part) => crate::fonts::ui_text(&player_name(self.backend.score(), part)),
            None => "Full score".to_string(),
        };
        let mut picked = shown;
        egui::ComboBox::from_id_salt("shown_part")
            .selected_text(name(shown))
            .width(130.0)
            .height(420.0)
            .truncate()
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut picked, None, name(None));
                ui.separator();
                for part in 0..count {
                    ui.selectable_value(&mut picked, Some(part), name(Some(part)));
                }
            })
            .response
            .on_hover_text("Show the full score, or the part of one player");
        if picked != shown {
            self.backend.show_part(picked);
        }
    }

    fn export_pdf_dialog(backend: &mut Backend, part: Option<usize>, name: Option<&str>) {
        let mut dialog = rfd::FileDialog::new().add_filter("PDF", &["pdf"]);
        if let Some(name) = name {
            dialog = dialog.set_file_name(format!("{name}.pdf"));
        }
        if let Some(path) = dialog.save_file() {
            let _ = backend.export_pdf(&path, part);
        }
    }

    /// Ask for a folder and write every part there, after a question if that replaces files.
    fn export_parts_dialog(backend: &mut Backend) {
        let Some(folder) = rfd::FileDialog::new().set_title("Folder for the parts").pick_folder() else {
            return;
        };
        let there = backend.part_pdf_paths(&folder).iter().filter(|p| p.exists()).count();
        let replace = || {
            let files = if there == 1 { "1 of these files is".into() } else { format!("{there} of these files are") };
            rfd::MessageDialog::new()
                .set_title("Replace files?")
                .set_description(format!("{files} already in this folder and will be replaced."))
                .set_buttons(rfd::MessageButtons::OkCancel)
                .show()
                == rfd::MessageDialogResult::Ok
        };
        if there == 0 || replace() {
            backend.export_part_pdfs_async(&folder);
        }
    }

    pub fn open_file_dialog(backend: &mut Backend) -> bool {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter(
                "All Score Files",
                &["mscz", "mscx", "xml", "musicxml", "mxl", "mid", "midi"],
            )
            .add_filter("MuseScore", &["mscz", "mscx"])
            .add_filter("MusicXML", &["xml", "musicxml", "mxl"])
            .add_filter("MIDI", &["mid", "midi"])
            .pick_file()
        {
            backend.load_score(&path).is_ok()
        } else {
            false
        }
    }

    /// Save to the open file, or ask for one. Returns whether the score is saved; if not, the
    /// user cancelled, it failed, or `Backend::overwrite_warning` has a question.
    pub fn save_file_dialog(backend: &mut Backend) -> bool {
        match backend.save_path().map(|p| p.to_path_buf()) {
            Some(path) => backend.save_or_ask(&path),
            None => Self::save_as_dialog(backend),
        }
    }

    /// Ask where to save the score, and go on with that file.
    pub fn save_as_dialog(backend: &mut Backend) -> bool {
        let mut dialog = rfd::FileDialog::new()
            .add_filter("MuseScore MSCZ", &["mscz"])
            .add_filter("MuseScore MSCX", &["mscx"])
            .add_filter("MusicXML", &["musicxml", "xml"]);
        if let Some(path) = backend.current_path() {
            if let Some(folder) = path.parent() {
                dialog = dialog.set_directory(folder);
            }
            dialog = dialog.set_file_name(copy_name(path));
        }
        dialog.save_file().is_some_and(|path| backend.save_or_ask(&path))
    }
}

/// A name for a new file beside `path`, so that accepting it leaves the original alone.
fn copy_name(path: &std::path::Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let free = |name: &String| !path.with_file_name(name).exists();
    let names = std::iter::once(format!("{stem}.mscz"))
        .chain(std::iter::once(format!("{stem} (RuScore).mscz")))
        .chain((2..100).map(|n| format!("{stem} (RuScore {n}).mscz")));
    names.into_iter().find(free).unwrap_or_else(|| format!("{stem} (RuScore).mscz"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_suggested_name_never_points_at_an_existing_file() {
        let dir = std::env::temp_dir().join(format!("ruscore_names_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let midi = dir.join("song.mid");
        assert_eq!(super::copy_name(&midi), "song.mscz");
        for next in ["song (RuScore).mscz", "song (RuScore 2).mscz"] {
            std::fs::write(dir.join(super::copy_name(&midi)), "").unwrap();
            assert_eq!(super::copy_name(&dir.join("song.mscz")), next);
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
