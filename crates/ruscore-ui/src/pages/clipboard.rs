use crate::pages::editor::EditorPage;
use crate::Backend;
use ruscore_core::{deserialize_clipboard_notes, serialize_clipboard_notes, NoteAddr, Passage};

impl EditorPage {
    /// The notes to copy.
    fn clipboard_addrs(&self, backend: &Backend) -> Vec<NoteAddr> {
        let mut addrs = self.filtered_selection(backend);
        if addrs.is_empty() && self.score_view.selected_items.is_empty() {
            if let Some(a) = &self.score_view.selected {
                addrs.push(a.clone());
            }
        }
        addrs
    }

    /// The selection and what is attached to it, less what the filter leaves out.
    fn copied_passage(&self, backend: &Backend) -> Option<Passage> {
        let mut passage = Passage::copy(backend.score(), &self.clipboard_addrs(backend))?;
        for note in passage.lines.iter_mut().flat_map(|l| &mut l.notes) {
            self.selection_filter.strip(note);
        }
        passage.trim_lines();
        Some(passage)
    }

    /// Clipboard text for the selection. Notes of one voice can be pasted into any voice; those
    /// of several keep their voices and beats.
    pub(crate) fn clipboard_text(&self, backend: &Backend) -> Option<String> {
        let passage = self.copied_passage(backend)?;
        match passage.lines.as_slice() {
            [line] => serialize_clipboard_notes(&line.notes).ok(),
            _ => passage.to_text(),
        }
    }

    /// Put the selection on the clipboard. Returns the number of notes, 0 if that failed.
    fn fill_clipboard(&mut self, backend: &Backend) -> usize {
        let count = self.clipboard_addrs(backend).len();
        if count == 0 {
            return 0;
        }
        let Some(clip) = self.clipboard_text(backend) else {
            return 0;
        };
        self.internal_clipboard = Some(clip.clone());
        if let Ok(mut clipboard) = arboard::Clipboard::new() {
            let _ = clipboard.set_text(clip);
        }
        count
    }

    pub(crate) fn copy_selected(&mut self, backend: &mut Backend) {
        let count = self.fill_clipboard(backend);
        if count > 0 {
            backend.set_status(format!("Copied {count} note(s)"), false);
        }
    }

    pub(crate) fn cut_selected(&mut self, backend: &mut Backend) {
        let count = self.fill_clipboard(backend);
        if count > 0 {
            self.delete_selected(backend);
            backend.set_status(format!("Cut {count} note(s)"), false);
        }
    }

    pub(crate) fn paste_selected(&mut self, backend: &mut Backend) {
        let os_text = arboard::Clipboard::new()
            .ok()
            .and_then(|mut c| c.get_text().ok());
        self.paste_from_text_or_internal(backend, os_text.as_deref().unwrap_or(""));
    }

    pub(crate) fn paste_from_text_or_internal(&mut self, backend: &mut Backend, text: &str) {
        let known = |t: &&str| {
            Passage::from_text(t).is_some() || deserialize_clipboard_notes(t).is_some()
        };
        let Some(clip) = Some(text).filter(known).or(self.internal_clipboard.as_deref()) else {
            return;
        };
        let target = self.target_addr_for_insert();
        let insert = self.palette.insert_mode;
        if let Some(passage) = Passage::from_text(clip) {
            backend.paste_passage(&target, &passage, insert);
        } else if let Some(notes) = deserialize_clipboard_notes(clip) {
            if insert {
                backend.paste_notes_reflow(&target, notes);
            } else {
                backend.paste_notes_overwrite(&target, notes);
            }
        }
    }
}
