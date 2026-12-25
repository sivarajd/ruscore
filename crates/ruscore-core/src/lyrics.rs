//! Taking lyrics away, and the font they are all printed in.

use crate::details::{file_detail, set_file_detail, style_setting, STYLE};
use crate::paper::{put_setting, EMPTY_STYLE};
use crate::{commands, AppScore, NoteAddr};
use acorde_core::{BatchCmd, ChangeHint, Command, Error, Note, Score};

/// MuseScore has a font for odd verses and one for even ones.
const FACES: [&str; 2] = ["lyricsOddFontFace", "lyricsEvenFontFace"];

/// Separates the id of a score made for drawing from the font of its lyrics.
const MARK: &str = "_lyrics.";

/// Keep the font of the lyrics with `page`, a copy of `score` for drawing, which has no style.
pub(crate) fn keep_font(page: &mut Score, score: &Score) {
    if let Some(name) = lyrics_font(score).filter(|_| !page.id.contains(MARK)) {
        page.id += &format!("{MARK}{name}");
    }
}

/// The verses a note has a word in, from the first.
pub fn verses(note: &Note) -> impl Iterator<Item = u8> + '_ {
    note.lyric.iter().map(|_| 1).chain(note.additional_lyrics.iter().map(|entry| entry.verse))
}

/// The font the score asks for its lyrics, as MuseScore keeps it in the style.
pub fn lyrics_font(score: &Score) -> Option<String> {
    if let Some((_, name)) = score.id.split_once(MARK) {
        return Some(name.to_string());
    }
    let name = style_setting(score, FACES[0])?;
    let name = name.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'");
    Some(name.replace("&amp;", "&")).filter(|name| !name.is_empty())
}

impl AppScore {
    /// Take these words away, each given by its note and verse, as one undo step.
    pub fn remove_lyrics(&mut self, words: &[(NoteAddr, u8)]) -> Result<ChangeHint, Error> {
        let mut commands = Vec::new();
        for (addr, verse) in words {
            if self.note_at(addr).is_some_and(|note| verses(note).any(|v| v == *verse)) {
                commands.push(commands::build_set_lyric_cmd(addr, None, Some(*verse))?);
            }
        }
        if commands.is_empty() {
            return Err(Error::InvalidCommand("there are no lyrics here".into()));
        }
        self.apply(Command::Batch(BatchCmd { commands, label: Some("Delete Lyrics".into()) }))
    }

    /// Print all lyrics in this font, or in the usual one, as one undo step.
    pub fn set_lyrics_font(&mut self, name: Option<&str>) -> Result<ChangeHint, Error> {
        let name = name.map(|n| n.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;"));
        self.edit_score("Lyrics font", |score| {
            let mut style = file_detail(score, STYLE).unwrap_or(EMPTY_STYLE).to_string();
            for face in FACES {
                put_setting(&mut style, face, name.clone());
            }
            set_file_detail(score, STYLE, style);
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use acorde_core::{Duration, Pitch, Step};

    #[test]
    fn words_go_one_verse_at_a_time_or_all_at_once() {
        let mut score = Score::new("T", 120, 4, 4, 0, 1);
        score.parts[0].staves[0].measures[0].voices[0] =
            (0..4).map(|_| Note::new(Pitch::new(Step::C, 4), Duration::Quarter)).collect();
        let mut app = AppScore::new_with_score(score);
        let at = |note| NoteAddr { part: 0, staff: 0, measure: 0, voice: 0, note };
        for (note, verse) in [(0, 1), (0, 2), (1, 2)] {
            app.set_lyric_full(&at(note), Some("la".into()), "single", false, Some(verse)).unwrap();
        }
        let left = |app: &AppScore| {
            (0..4).flat_map(|n| verses(app.note_at(&at(n)).unwrap()).map(move |v| (n, v))).collect::<Vec<_>>()
        };
        app.remove_lyrics(&[(at(0), 1), (at(3), 1)]).unwrap();
        assert_eq!(left(&app), [(0, 2), (1, 2)]);
        app.remove_lyrics(&[(at(0), 2), (at(1), 2)]).unwrap();
        assert_eq!(left(&app), []);
        assert!(app.remove_lyrics(&[(at(0), 1)]).is_err());
        app.undo().unwrap();
        assert_eq!(left(&app), [(0, 2), (1, 2)]);
    }

    #[test]
    fn the_font_is_kept_in_the_style_and_undone() {
        let mut app = AppScore::default_score();
        assert_eq!(lyrics_font(app.score()), None);
        app.set_lyrics_font(Some("A & B")).unwrap();
        assert_eq!(lyrics_font(app.score()).as_deref(), Some("A & B"));
        assert_eq!(style_setting(app.score(), FACES[1]), Some("A &amp; B"));
        // A part is printed in it too, and so is the copy that is drawn.
        let part = crate::player_parts::player_part(app.score(), 0).unwrap();
        for score in [app.score(), &part] {
            let page = crate::engraved_score(score);
            assert!(page.views.is_empty());
            assert_eq!(lyrics_font(&page).as_deref(), Some("A & B"));
        }
        app.set_lyrics_font(None).unwrap();
        assert_eq!(lyrics_font(app.score()), None);
        app.undo().unwrap();
        app.undo().unwrap();
        assert_eq!(lyrics_font(app.score()), None);
    }
}
