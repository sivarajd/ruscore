use crate::pages::editor::EditorPage;
use crate::Backend;
use ruscore_core::{deserialize_clipboard_notes, serialize_clipboard_notes, Note};

impl EditorPage {
    pub(crate) fn collect_clipboard_notes(&self, backend: &Backend) -> Vec<Note> {
        let mut addrs = self.filtered_selection(backend);
        if addrs.is_empty() {
            if let Some(a) = &self.score_view.selected {
                addrs.push(a.clone());
            }
        }
        // Sort in chronological score order before serializing.
        addrs.sort_by_key(|a| (a.part, a.staff, a.measure, a.voice, a.note));
        addrs
            .iter()
            .filter_map(|addr| backend.app().note_at(addr).cloned())
            .map(|mut n| {
                if !self.selection_filter.dynamics {
                    n.dynamic = None;
                }
                if !self.selection_filter.articulations {
                    n.articulations.clear();
                }
                if !self.selection_filter.ties {
                    n.tie_start = false;
                    n.tie_end = false;
                }
                n
            })
            .collect()
    }

    pub(crate) fn copy_selected(&mut self, backend: &mut Backend) {
        let notes = self.collect_clipboard_notes(backend);
        if notes.is_empty() {
            return;
        }
        let Ok(clip) = serialize_clipboard_notes(&notes) else {
            return;
        };
        self.internal_clipboard = Some(clip.clone());
        if let Ok(mut clipboard) = arboard::Clipboard::new() {
            let _ = clipboard.set_text(clip);
        }
        backend.set_status(format!("Copied {} note(s)", notes.len()), false);
    }

    pub(crate) fn cut_selected(&mut self, backend: &mut Backend) {
        let notes = self.collect_clipboard_notes(backend);
        if notes.is_empty() {
            return;
        }
        if let Ok(clip) = serialize_clipboard_notes(&notes) {
            self.internal_clipboard = Some(clip.clone());
            if let Ok(mut clipboard) = arboard::Clipboard::new() {
                let _ = clipboard.set_text(clip);
            }
        }
        let count = notes.len();
        self.delete_selected(backend);
        backend.set_status(format!("Cut {count} note(s)"), false);
    }

    pub(crate) fn paste_selected(&mut self, backend: &mut Backend) {
        let os_text = arboard::Clipboard::new()
            .ok()
            .and_then(|mut c| c.get_text().ok());
        self.paste_from_text_or_internal(backend, os_text.as_deref().unwrap_or(""));
    }

    pub(crate) fn paste_from_text_or_internal(&mut self, backend: &mut Backend, text: &str) {
        let notes = deserialize_clipboard_notes(text).or_else(|| {
            self.internal_clipboard
                .as_deref()
                .and_then(deserialize_clipboard_notes)
        });
        let Some(notes) = notes else {
            return;
        };
        let target = self.target_addr_for_insert();
        if self.palette.insert_mode {
            backend.paste_notes_reflow(&target, notes);
        } else {
            backend.paste_notes_overwrite(&target, notes);
        }
    }
}
