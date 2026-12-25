//! What the Palettes panel offers: every section, its items, and what each item does.
//!
//! Items marked with [`item`] show straight away; those marked with [`extra`] wait behind the
//! section's More button.

use crate::pages::editor::next_slot_addr;
use crate::Backend;
use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke};
use ruscore_core::brackets::{bracket_on, bracket_span, BracketSpan};
use ruscore_core::tab::is_tab_staff;
use ruscore_core::tempo::{gradual_word, tempo_words_at, Place};
use ruscore_core::{
    clef_in_force, key_in_force, parse_chord_symbol, tempo_in_force, time_in_force, Articulation, Barline, BeamState, Clef, Dynamic, HairpinKind, LineMark,
    Measure, NoteAddr, NoteHead, OttavaKind, PartGroupSymbol, Score, SignatureAddr, Staff,
    TextStyle,
    TimeSignature, TimeSymbol, WrittenTempo,
};

/// How an item is drawn in its cell.
#[derive(Clone, Copy)]
pub enum Art {
    /// SMuFL glyphs scaled to fill the cell.
    Glyph(&'static str),
    /// Dynamic letters, all at one size.
    Dynamic(&'static str),
    Time(u8, u8),
    /// Key letter with its alteration (-1 flat, 0 none, 1 sharp).
    Key(&'static str, i8),
    Label(&'static str),
    Paint(fn(&Painter, Rect, Color32)),
}

/// Text items that write what is typed in the Text section's field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    Staff,
    Expression,
    Rehearsal,
    Chord,
    Lyric,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Break {
    System,
    Page,
    Section,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Beam {
    Join,
    Split,
    Auto,
    None,
}

#[derive(Clone, Debug)]
pub enum Action {
    Clef(Clef),
    Tablature,
    Time(u8, u8),
    /// 4/4 written C or 2/2 written as a cut C.
    TimeSymbol(TimeSymbol),
    Key(i8),
    /// A tempo word with its usual speed.
    Tempo(&'static str, u16),
    /// A change of tempo bit by bit, by MuseScore's name for it.
    Gradual(&'static str),
    ATempo,
    Accidental(i8),
    Dynamic(Dynamic),
    Articulation(Articulation),
    Line(LineMark),
    Arpeggio(bool),
    Barline(Barline),
    Break(Break),
    Volta(u8),
    Jump(&'static str),
    Grace(bool),
    Head(NoteHead),
    Finger(u8),
    Beam(Beam),
    Bracket(PartGroupSymbol),
    Phrase(TextStyle, &'static str),
    Typed(Typed),
}

pub struct Item {
    pub art: Art,
    pub tip: &'static str,
    pub action: Action,
    /// Shown without pressing More.
    pub common: bool,
}

pub struct Section {
    pub title: &'static str,
    /// Expanded the first time the panel is shown.
    pub open: bool,
    pub items: &'static [Item],
}

const fn item(art: Art, tip: &'static str, action: Action) -> Item {
    Item { art, tip, action, common: true }
}

const fn extra(art: Art, tip: &'static str, action: Action) -> Item {
    Item { art, tip, action, common: false }
}

use Action as A;
use Art::{Glyph, Key, Label, Paint, Time};
use Articulation as Mark;

pub static SECTIONS: &[Section] = &[
    Section {
        title: "Clefs",
        open: true,
        items: &[
            item(Glyph("\u{E050}"), "Treble clef", A::Clef(Clef::Treble)),
            item(Glyph("\u{E062}"), "Bass clef", A::Clef(Clef::Bass)),
            item(Glyph("\u{E05C}"), "Alto clef", A::Clef(Clef::Alto)),
            item(Paint(tenor_clef), "Tenor clef", A::Clef(Clef::Tenor)),
            item(Glyph("\u{E052}"), "Treble clef 8vb (guitar, tenor voice)", A::Clef(Clef::Treble8vb)),
            item(Glyph("\u{E06D}"), "Tablature: show the staff as strings and frets", A::Tablature),
            extra(Glyph("\u{E053}"), "Treble clef 8va", A::Clef(Clef::Treble8va)),
            extra(Glyph("\u{E064}"), "Bass clef 8vb (double bass)", A::Clef(Clef::Bass8vb)),
            extra(Glyph("\u{E065}"), "Bass clef 8va", A::Clef(Clef::Bass8va)),
            extra(Glyph("\u{E069}"), "Percussion clef", A::Clef(Clef::Percussion)),
            extra(Label("Soprano"), "Soprano C clef", A::Clef(Clef::Soprano)),
            extra(Label("Mezzo"), "Mezzo-soprano C clef", A::Clef(Clef::MezzoSoprano)),
            extra(Label("Baritone"), "Baritone C clef", A::Clef(Clef::Baritone)),
        ],
    },
    Section {
        title: "Key signatures",
        open: true,
        items: &[
            item(Key("C", 0), "C major / A minor", A::Key(0)),
            item(Key("G", 0), "G major / E minor (1 sharp)", A::Key(1)),
            item(Key("D", 0), "D major / B minor (2 sharps)", A::Key(2)),
            item(Key("A", 0), "A major / F# minor (3 sharps)", A::Key(3)),
            item(Key("E", 0), "E major / C# minor (4 sharps)", A::Key(4)),
            extra(Key("B", 0), "B major / G# minor (5 sharps)", A::Key(5)),
            extra(Key("F", 1), "F# major / D# minor (6 sharps)", A::Key(6)),
            extra(Key("C", 1), "C# major / A# minor (7 sharps)", A::Key(7)),
            item(Key("F", 0), "F major / D minor (1 flat)", A::Key(-1)),
            item(Key("B", -1), "Bb major / G minor (2 flats)", A::Key(-2)),
            item(Key("E", -1), "Eb major / C minor (3 flats)", A::Key(-3)),
            item(Key("A", -1), "Ab major / F minor (4 flats)", A::Key(-4)),
            extra(Key("D", -1), "Db major / Bb minor (5 flats)", A::Key(-5)),
            extra(Key("G", -1), "Gb major / Eb minor (6 flats)", A::Key(-6)),
            extra(Key("C", -1), "Cb major / Ab minor (7 flats)", A::Key(-7)),
        ],
    },
    Section {
        title: "Time signatures",
        open: true,
        items: &[
            item(Time(4, 4), "4/4", A::Time(4, 4)),
            item(Glyph("\u{E08A}"), "Common time: 4/4 written as C", A::TimeSymbol(TimeSymbol::Common)),
            item(Glyph("\u{E08B}"), "Cut time: 2/2 written as a C with a line", A::TimeSymbol(TimeSymbol::Cut)),
            item(Time(3, 4), "3/4", A::Time(3, 4)),
            item(Time(2, 4), "2/4", A::Time(2, 4)),
            item(Time(6, 8), "6/8", A::Time(6, 8)),
            item(Time(2, 2), "2/2", A::Time(2, 2)),
            extra(Time(3, 8), "3/8", A::Time(3, 8)),
            extra(Time(5, 8), "5/8", A::Time(5, 8)),
            extra(Time(7, 8), "7/8", A::Time(7, 8)),
            extra(Time(9, 8), "9/8", A::Time(9, 8)),
            extra(Time(12, 8), "12/8", A::Time(12, 8)),
            extra(Time(5, 4), "5/4", A::Time(5, 4)),
            extra(Time(6, 4), "6/4", A::Time(6, 4)),
            extra(Time(3, 2), "3/2", A::Time(3, 2)),
            extra(Time(4, 2), "4/2", A::Time(4, 2)),
        ],
    },
    Section {
        title: "Tempo",
        open: true,
        items: &[
            item(Label("Largo"), "Largo, 60 BPM", A::Tempo("Largo", 60)),
            item(Label("Andante"), "Andante, 84 BPM", A::Tempo("Andante", 84)),
            item(Label("Moderato"), "Moderato, 108 BPM", A::Tempo("Moderato", 108)),
            item(Label("Allegro"), "Allegro, 132 BPM", A::Tempo("Allegro", 132)),
            item(Label("Presto"), "Presto, 168 BPM", A::Tempo("Presto", 168)),
            extra(Label("Grave"), "Grave, 40 BPM", A::Tempo("Grave", 40)),
            extra(Label("Adagio"), "Adagio, 72 BPM", A::Tempo("Adagio", 72)),
            extra(Label("Allegretto"), "Allegretto, 116 BPM", A::Tempo("Allegretto", 116)),
            extra(Label("Vivace"), "Vivace, 152 BPM", A::Tempo("Vivace", 152)),
            extra(Label("Prestissimo"), "Prestissimo, 200 BPM", A::Tempo("Prestissimo", 200)),
            extra(Label("rit."), "Slow down over the selected notes, or to the end of the bar", A::Gradual("ritardando")),
            extra(Label("rall."), "Slow down (rallentando) over the selected notes, or to the end of the bar", A::Gradual("rallentando")),
            extra(Label("accel."), "Speed up over the selected notes, or to the end of the bar", A::Gradual("accelerando")),
            extra(Label("a tempo"), "Go back to the earlier tempo at the selected note", A::ATempo),
        ],
    },
    Section {
        title: "Accidentals",
        open: true,
        items: &[
            item(Glyph("\u{E260}"), "Flat", A::Accidental(-1)),
            item(Glyph("\u{E261}"), "Natural (shows a cautionary sign on a natural note)", A::Accidental(0)),
            item(Glyph("\u{E262}"), "Sharp", A::Accidental(1)),
            item(Glyph("\u{E264}"), "Double flat", A::Accidental(-2)),
            item(Glyph("\u{E263}"), "Double sharp", A::Accidental(2)),
        ],
    },
    Section {
        title: "Dynamics",
        open: true,
        items: &[
            item(Art::Dynamic("pp"), "Pianissimo", A::Dynamic(Dynamic::Pp)),
            item(Art::Dynamic("p"), "Piano", A::Dynamic(Dynamic::P)),
            item(Art::Dynamic("mp"), "Mezzo-piano", A::Dynamic(Dynamic::Mp)),
            item(Art::Dynamic("mf"), "Mezzo-forte", A::Dynamic(Dynamic::Mf)),
            item(Art::Dynamic("f"), "Forte", A::Dynamic(Dynamic::F)),
            item(Art::Dynamic("ff"), "Fortissimo", A::Dynamic(Dynamic::Ff)),
            item(Glyph("\u{E53E}"), "Crescendo hairpin", A::Line(LineMark::Hairpin(HairpinKind::Crescendo))),
            item(Glyph("\u{E53F}"), "Diminuendo hairpin", A::Line(LineMark::Hairpin(HairpinKind::Decrescendo))),
            extra(Art::Dynamic("ppp"), "Pianississimo", A::Dynamic(Dynamic::Ppp)),
            extra(Art::Dynamic("pppp"), "Very quiet indeed", A::Dynamic(Dynamic::Pppp)),
            extra(Art::Dynamic("fff"), "Fortississimo", A::Dynamic(Dynamic::Fff)),
            extra(Art::Dynamic("ffff"), "Very loud indeed", A::Dynamic(Dynamic::Ffff)),
            extra(Art::Dynamic("fp"), "Forte-piano", A::Dynamic(Dynamic::Fp)),
            extra(Art::Dynamic("pf"), "Piano-forte", A::Dynamic(Dynamic::Pf)),
            extra(Art::Dynamic("sf"), "Sforzando", A::Dynamic(Dynamic::Sf)),
            extra(Art::Dynamic("sfz"), "Sforzato", A::Dynamic(Dynamic::Sfz)),
            extra(Art::Dynamic("sffz"), "Strong sforzato", A::Dynamic(Dynamic::Sffz)),
            extra(Art::Dynamic("sfp"), "Sforzando-piano", A::Dynamic(Dynamic::Sfp)),
            extra(Art::Dynamic("sfpp"), "Sforzando-pianissimo", A::Dynamic(Dynamic::Sfpp)),
            extra(Art::Dynamic("rfz"), "Rinforzando", A::Dynamic(Dynamic::Rfz)),
            extra(Art::Dynamic("fz"), "Forzando", A::Dynamic(Dynamic::Fz)),
            extra(Art::Dynamic("n"), "Niente", A::Dynamic(Dynamic::N)),
        ],
    },
    Section {
        title: "Articulations",
        open: true,
        items: &[
            item(Glyph("\u{E4A2}"), "Staccato", A::Articulation(Mark::Staccato)),
            item(Glyph("\u{E4A0}"), "Accent", A::Articulation(Mark::Accent)),
            item(Glyph("\u{E4A4}"), "Tenuto", A::Articulation(Mark::Tenuto)),
            item(Glyph("\u{E4AC}"), "Marcato", A::Articulation(Mark::Marcato)),
            item(Glyph("\u{E4A6}"), "Staccatissimo", A::Articulation(Mark::Staccatissimo)),
            extra(Glyph("\u{E610}"), "Down-bow", A::Articulation(Mark::DownBow)),
            extra(Glyph("\u{E612}"), "Up-bow", A::Articulation(Mark::UpBow)),
            extra(Glyph("\u{E614}"), "Harmonic", A::Articulation(Mark::Harmonic)),
            extra(Glyph("\u{E5E7}"), "Open string", A::Articulation(Mark::OpenString)),
            extra(Glyph("\u{E5E5}"), "Stopped / left-hand pizzicato", A::Articulation(Mark::Stopped)),
            extra(Glyph("\u{E631}"), "Snap pizzicato", A::Articulation(Mark::SnapPizzicato)),
            extra(Label("T"), "Tapping", A::Articulation(Mark::Tap)),
            extra(Label("(T)"), "Left-hand tapping", A::Articulation(Mark::LeftHandTap)),
            extra(Paint(vibrato), "Vibrato", A::Articulation(Mark::Vibrato)),
            extra(Paint(scoop), "Scoop", A::Articulation(Mark::Scoop)),
            extra(Paint(plop), "Plop", A::Articulation(Mark::Plop)),
            extra(Paint(doit), "Doit", A::Articulation(Mark::Doit)),
            extra(Paint(fall), "Fall", A::Articulation(Mark::Falloff)),
        ],
    },
    Section {
        title: "Text",
        open: false,
        items: &[
            item(Label("Staff text"), "Write the text above the staff", A::Typed(Typed::Staff)),
            item(Label("Expression"), "Write the text below the staff in italics", A::Typed(Typed::Expression)),
            item(Label("Chord symbol"), "Write a chord such as Am7 or F#m7/A", A::Typed(Typed::Chord)),
            item(Label("Lyric"), "Write the syllable under the note", A::Typed(Typed::Lyric)),
            item(Label("Rehearsal mark"), "Mark the bar; leave the field empty for the next letter", A::Typed(Typed::Rehearsal)),
            extra(Label("pizz."), "Pizzicato", A::Phrase(TextStyle::Technique, "pizz.")),
            extra(Label("arco"), "With the bow", A::Phrase(TextStyle::Technique, "arco")),
            extra(Label("con sord."), "With mute", A::Phrase(TextStyle::Technique, "con sord.")),
            extra(Label("senza sord."), "Without mute", A::Phrase(TextStyle::Technique, "senza sord.")),
            extra(Label("solo"), "Solo", A::Phrase(TextStyle::Technique, "solo")),
            extra(Label("tutti"), "Tutti", A::Phrase(TextStyle::Technique, "tutti")),
            extra(Label("simile"), "Simile", A::Phrase(TextStyle::Technique, "simile")),
            extra(Label("dolce"), "Sweetly", A::Phrase(TextStyle::Expression, "dolce")),
            extra(Label("espress."), "Expressively", A::Phrase(TextStyle::Expression, "espress.")),
            extra(Label("legato"), "Smoothly", A::Phrase(TextStyle::Expression, "legato")),
            extra(Label("cantabile"), "In a singing style", A::Phrase(TextStyle::Expression, "cantabile")),
        ],
    },
    Section {
        title: "Lines",
        open: false,
        items: &[
            item(Paint(slur), "Slur", A::Line(LineMark::Slur)),
            item(Glyph("\u{E512}"), "8va: an octave higher", A::Line(LineMark::Ottava(OttavaKind::Va8))),
            item(Glyph("\u{E51C}"), "8vb: an octave lower", A::Line(LineMark::Ottava(OttavaKind::Vb8))),
            item(Glyph("\u{E650}"), "Sustain pedal", A::Line(LineMark::Pedal)),
            extra(Label("15ma"), "15ma: two octaves higher", A::Line(LineMark::Ottava(OttavaKind::Ma15))),
            extra(Label("15mb"), "15mb: two octaves lower", A::Line(LineMark::Ottava(OttavaKind::Mb15))),
            extra(Glyph("\u{E566}\u{EAA4}\u{EAA4}"), "Trill line", A::Line(LineMark::TrillLine)),
        ],
    },
    Section {
        title: "Barlines",
        open: false,
        items: &[
            item(Paint(bar_single), "Single barline", A::Barline(Barline::Normal)),
            item(Paint(bar_double), "Double barline", A::Barline(Barline::Double)),
            item(Paint(bar_final), "Final barline", A::Barline(Barline::Final)),
            item(Paint(repeat_start), "Start repeat", A::Barline(Barline::RepeatStart)),
            item(Paint(repeat_end), "End repeat", A::Barline(Barline::RepeatEnd)),
            extra(Paint(repeat_both), "End and start repeat", A::Barline(Barline::RepeatBoth)),
            extra(Paint(bar_dashed), "Dashed barline", A::Barline(Barline::Dashed)),
            extra(Paint(bar_dotted), "Dotted barline", A::Barline(Barline::Dotted)),
            extra(Label("Hidden"), "Invisible barline", A::Barline(Barline::Invisible)),
        ],
    },
    Section {
        title: "Repeats & jumps",
        open: false,
        items: &[
            item(Paint(volta_1), "First ending", A::Volta(1)),
            item(Paint(volta_2), "Second ending", A::Volta(2)),
            item(Glyph("\u{E047}"), "Segno", A::Jump("Segno")),
            item(Glyph("\u{E048}"), "Coda", A::Jump("Coda")),
            item(Label("D.C."), "Da capo: back to the beginning", A::Jump("DaCapo")),
            item(Label("D.S."), "Dal segno: back to the sign", A::Jump("DalSegno")),
            item(Label("Fine"), "The end, after a jump back", A::Jump("Fine")),
            extra(Paint(volta_3), "Third ending", A::Volta(3)),
            extra(Label("To Coda"), "Jump to the coda", A::Jump("ToCoda")),
            extra(Label("D.C. al Fine"), "From the beginning to Fine", A::Jump("DaCapoAlFine")),
            extra(Label("D.C. al Coda"), "From the beginning, then to the coda", A::Jump("DaCapoAlCoda")),
            extra(Label("D.S. al Fine"), "From the sign to Fine", A::Jump("DalSegnoAlFine")),
            extra(Label("D.S. al Coda"), "From the sign, then to the coda", A::Jump("DalSegnoAlCoda")),
        ],
    },
    Section {
        title: "Ornaments",
        open: false,
        items: &[
            item(Glyph("\u{E566}"), "Trill", A::Articulation(Mark::Trill)),
            item(Glyph("\u{E56D}"), "Mordent", A::Articulation(Mark::Mordent)),
            item(Glyph("\u{E56C}"), "Short trill (inverted mordent)", A::Articulation(Mark::InvertedMordent)),
            item(Glyph("\u{E567}"), "Turn", A::Articulation(Mark::Turn)),
            extra(Glyph("\u{E568}"), "Inverted turn", A::Articulation(Mark::InvertedTurn)),
            extra(Glyph("\u{E56E}"), "Shake", A::Articulation(Mark::Shake)),
        ],
    },
    Section {
        title: "Grace notes",
        open: false,
        items: &[
            item(Glyph("\u{E560}"), "Acciaccatura: make the note a slashed grace note", A::Grace(true)),
            item(Glyph("\u{E562}"), "Appoggiatura: make the note a grace note", A::Grace(false)),
        ],
    },
    Section {
        title: "Breaths & pauses",
        open: false,
        items: &[
            item(Glyph("\u{E4C0}"), "Fermata", A::Articulation(Mark::Fermata)),
            item(Glyph("\u{E4CE}"), "Breath mark", A::Articulation(Mark::BreathMark)),
            item(Glyph("\u{E4D1}"), "Caesura", A::Articulation(Mark::Caesura)),
        ],
    },
    Section {
        title: "Arpeggios & glissandi",
        open: false,
        items: &[
            item(Paint(arpeggio_up), "Arpeggio upwards", A::Arpeggio(true)),
            item(Paint(arpeggio_down), "Arpeggio downwards", A::Arpeggio(false)),
            item(Paint(glissando), "Glissando", A::Line(LineMark::Glissando)),
        ],
    },
    Section {
        title: "Tremolos",
        open: false,
        items: &[
            item(Glyph("\u{E220}"), "Eighth-note tremolo", A::Articulation(Mark::Tremolo(1))),
            item(Glyph("\u{E221}"), "16th-note tremolo", A::Articulation(Mark::Tremolo(2))),
            item(Glyph("\u{E222}"), "32nd-note tremolo", A::Articulation(Mark::Tremolo(3))),
            extra(Glyph("\u{E223}"), "64th-note tremolo", A::Articulation(Mark::Tremolo(4))),
        ],
    },
    Section {
        title: "Noteheads",
        open: false,
        items: &[
            item(Glyph("\u{E0A4}"), "Normal", A::Head(NoteHead::Normal)),
            item(Glyph("\u{E0A9}"), "Cross (muted note)", A::Head(NoteHead::X)),
            item(Glyph("\u{E0DB}"), "Diamond (harmonic)", A::Head(NoteHead::Diamond)),
            extra(Paint(slash_head), "Slash", A::Head(NoteHead::Slash)),
            extra(Glyph("\u{E0BE}"), "Triangle", A::Head(NoteHead::Triangle)),
            extra(Glyph("\u{E0AF}"), "Plus", A::Head(NoteHead::Cross)),
        ],
    },
    Section {
        title: "Fingering",
        open: false,
        items: &[
            item(Glyph("\u{ED11}"), "Finger 1", A::Finger(1)),
            item(Glyph("\u{ED12}"), "Finger 2", A::Finger(2)),
            item(Glyph("\u{ED13}"), "Finger 3", A::Finger(3)),
            item(Glyph("\u{ED14}"), "Finger 4", A::Finger(4)),
            item(Glyph("\u{ED15}"), "Finger 5", A::Finger(5)),
            extra(Glyph("\u{ED10}"), "Open string or thumb", A::Finger(0)),
        ],
    },
    Section {
        title: "Beams",
        open: false,
        items: &[
            item(Label("Join"), "Beam the selected notes together", A::Beam(Beam::Join)),
            item(Label("Break"), "Start a new beam at the selected note", A::Beam(Beam::Split)),
            item(Label("Auto"), "Let the time signature decide", A::Beam(Beam::Auto)),
            extra(Label("No beam"), "Give each note its own flag", A::Beam(Beam::None)),
        ],
    },
    Section {
        title: "Brackets",
        open: false,
        items: &[
            item(Paint(thick_bracket), "Bracket the selected staves", A::Bracket(PartGroupSymbol::Bracket)),
            item(Paint(brace), "Brace the selected staves", A::Bracket(PartGroupSymbol::Brace)),
            extra(Paint(square_bracket), "Square bracket", A::Bracket(PartGroupSymbol::Square)),
            extra(Paint(line_bracket), "Line", A::Bracket(PartGroupSymbol::Line)),
        ],
    },
    Section {
        title: "Breaks",
        open: false,
        items: &[
            item(Label("System"), "Start a new line after this bar (Enter)", A::Break(Break::System)),
            item(Label("Page"), "Start a new page after this bar (Ctrl+Enter)", A::Break(Break::Page)),
            extra(Label("Section"), "End a movement after this bar", A::Break(Break::Section)),
        ],
    },
];

/// What the panel's items act on.
pub struct Target<'a> {
    /// Selected notes.
    pub notes: &'a [NoteAddr],
    /// The same notes, with the chord heads picked out where only some are selected.
    pub heads: Vec<(NoteAddr, Option<Vec<usize>>)>,
    /// Selected clefs or signatures; there are none when notes are selected.
    pub signs: &'a [SignatureAddr],
    /// The bracket selected on the page.
    pub picked: Option<BracketSpan>,
    /// First selected note, or the entry cursor when nothing is selected.
    pub at: NoteAddr,
    /// Bar where clefs, signatures and tempo change: that of the selected signature or note,
    /// else the first.
    pub bar: usize,
    /// What is typed in the Text section.
    pub text: String,
}

impl Target<'_> {
    fn staff<'s>(&self, score: &'s Score) -> Option<&'s Staff> {
        score.parts.get(self.at.part)?.staves.get(self.at.staff)
    }

    fn measure<'s>(&self, score: &'s Score) -> Option<&'s Measure> {
        self.staff(score)?.measures.get(self.at.measure)
    }

    /// The staves a bracket would join, or why there is none to set.
    fn bracket(&self, score: &Score) -> Result<BracketSpan, &'static str> {
        if let Some(span) = self.picked {
            return bracket_span(score, &span.ends());
        }
        let signs = self.signs.iter().map(|s| (s.part, s.staff));
        let staves: Vec<_> = self.notes.iter().map(|a| (a.part, a.staff)).chain(signs).collect();
        bracket_span(score, &staves)
    }

    /// Part, staff and bar of every clef to change.
    fn clefs(&self) -> Vec<(usize, usize, usize)> {
        if self.signs.len() > 1 {
            self.signs.iter().map(|s| (s.part, s.staff, s.measure)).collect()
        } else {
            vec![(self.at.part, self.at.staff, self.bar)]
        }
    }

    /// Where the selected notes start and how long they last; one note reaches to the end of
    /// its bar.
    fn time(&self, app: &ruscore_core::AppScore) -> Option<(Place, f64)> {
        app.time_of_notes(if self.notes.is_empty() { std::slice::from_ref(&self.at) } else { self.notes })
    }

    /// First and last selected note of every voice; a lone note reaches to the next one.
    fn spans(&self, score: &Score) -> Vec<(NoteAddr, NoteAddr)> {
        let mut notes = self.notes.to_vec();
        notes.sort_by_key(|a| (a.part, a.staff, a.voice, a.measure, a.note));
        notes
            .chunk_by(|a, b| (a.part, a.staff, a.voice) == (b.part, b.staff, b.voice))
            .map(|lane| {
                let (first, last) = (lane[0].clone(), lane[lane.len() - 1].clone());
                let last = if first == last { next_slot_addr(score, &first).unwrap_or(last) } else { last };
                (first, last)
            })
            .collect()
    }
}

/// The letter after the last single-letter rehearsal mark.
fn next_rehearsal_letter(score: &Score) -> String {
    let marks = score.parts.iter().flat_map(|p| &p.staves).flat_map(|s| &s.measures);
    let last = marks
        .filter_map(|m| m.rehearsal.as_deref())
        .filter(|t| t.len() == 1)
        .filter_map(|t| t.bytes().next())
        .filter(u8::is_ascii_uppercase)
        .max();
    char::from(last.map_or(b'A', |c| (c + 1).min(b'Z'))).to_string()
}

fn barline_side(barline: &Barline) -> &'static str {
    if *barline == Barline::RepeatStart { "left" } else { "right" }
}

impl Action {
    /// Why the item cannot be used right now, if it cannot.
    pub fn blocked(&self, score: &Score, target: &Target) -> Option<&'static str> {
        match self {
            Self::Clef(_) | Self::Tablature | Self::Time(..) | Self::TimeSymbol(_) | Self::Key(_) | Self::Tempo(..) | Self::Barline(_)
            | Self::Break(_) | Self::Volta(_) | Self::Jump(_) | Self::Phrase(..)
            | Self::Gradual(_) | Self::ATempo => None,
            Self::Typed(Typed::Rehearsal) => None,
            Self::Typed(_) if target.text.trim().is_empty() => Some("Type the text first"),
            Self::Typed(Typed::Staff | Typed::Expression) => None,
            Self::Bracket(_) => target.bracket(score).err(),
            _ if target.notes.is_empty() => Some("Select a note first"),
            _ => None,
        }
    }

    /// Whether the selection already has this, so the item is lit and pressing it removes it.
    pub fn is_on(&self, backend: &Backend, target: &Target) -> bool {
        let score = backend.score();
        let app = backend.app();
        let bar = target.measure(score);
        match self {
            Self::Clef(clef) => target.clefs().into_iter().all(|(part, staff, bar)| {
                let staff = score.parts.get(part).and_then(|p| p.staves.get(staff));
                staff.is_some_and(|s| !is_tab_staff(s) && clef_in_force(s, bar) == *clef)
            }),
            Self::Tablature => target.staff(score).is_some_and(is_tab_staff),
            Self::Key(fifths) => {
                key_in_force(score, target.at.part, target.at.staff, target.bar) == *fifths
            }
            Self::Time(n, d) => {
                time_in_force(score, target.bar) == (TimeSignature { numerator: *n, denominator: *d }, None)
            }
            Self::TimeSymbol(symbol) => time_in_force(score, target.bar).1 == Some(*symbol),
            Self::Tempo(word, bpm) => {
                tempo_words_at(score, target.bar) == *word
                    && tempo_in_force(score, target.bar).per_minute == *bpm
            }
            Self::Gradual(kind) => target.time(app).is_some_and(|(at, _)| app.has_gradual_at(at, kind)),
            Self::ATempo => target.time(app).is_some_and(|(at, _)| app.has_a_tempo_at(at)),
            Self::Dynamic(dynamic) => app.all_notes(target.notes, |n| n.dynamic == Some(*dynamic)),
            Self::Articulation(mark) => app.all_notes(target.notes, |n| n.articulations.contains(mark)),
            Self::Line(line) => target.notes.iter().min_by_key(|a| (a.part, a.staff, a.measure, a.note))
                .is_some_and(|a| app.note_at(a).is_some_and(|n| line.is_on(n))),
            Self::Arpeggio(up) => app.all_notes(target.notes, |n| n.arpeggiate == Some(*up)),
            Self::Grace(slash) => app.all_notes(target.notes, |n| n.is_grace && n.grace_slash == *slash),
            Self::Head(head) => app.all_notes(target.notes, |n| n.note_head == *head),
            Self::Finger(finger) => app.all_notes(target.notes, |n| n.fingering == Some(*finger)),
            Self::Barline(barline) => bar.is_some_and(|m| {
                let current = if barline_side(barline) == "left" { &m.barline_left } else { &m.barline_right };
                current == barline && *barline != Barline::Normal
            }),
            Self::Break(kind) => bar.is_some_and(|m| match kind {
                Break::System => m.system_break,
                Break::Page => m.page_break,
                Break::Section => m.section_break,
            }),
            Self::Volta(number) => bar.is_some_and(|m| m.volta.as_ref().is_some_and(|v| v.number == *number)),
            Self::Jump(mark) => bar.is_some_and(|m| m.navigation.as_deref() == Some(*mark)),
            Self::Bracket(symbol) => target
                .bracket(score)
                .is_ok_and(|span| bracket_on(score, span).as_ref() == Some(symbol)),
            Self::Accidental(_) | Self::Beam(_) | Self::Phrase(..) | Self::Typed(_) => false,
        }
    }

    /// Apply the item, or take it off again when it [`is_on`](Self::is_on).
    pub fn apply(&self, backend: &mut Backend, target: &Target, what: &str) -> bool {
        let on = self.is_on(backend, target);
        let (notes, at, bar) = (target.notes, &target.at, target.bar);
        let sets_state = matches!(
            self,
            Self::Clef(_) | Self::Tablature | Self::Time(..) | Self::TimeSymbol(_) | Self::Key(_) | Self::Tempo(..)
        );
        if on && sets_state {
            return false; // Already so; there is nothing to switch off.
        }
        match self {
            Self::Clef(clef) => backend.set_clefs(&target.clefs(), clef.clone()),
            Self::Tablature => backend.set_tab_staff(at.part, at.staff),
            Self::Time(n, d) => {
                backend.set_time_signature(bar, TimeSignature { numerator: *n, denominator: *d }, None)
            }
            Self::TimeSymbol(symbol) => {
                let beats = if *symbol == TimeSymbol::Common { 4 } else { 2 };
                let time = TimeSignature { numerator: beats, denominator: beats };
                backend.set_time_signature(bar, time, Some(*symbol))
            }
            Self::Key(fifths) => backend.set_key_signature(bar, *fifths),
            Self::Tempo(word, bpm) => {
                // Counted in the note already chosen for the tempo.
                let now = tempo_in_force(backend.score(), bar);
                let what = format!("{word} from bar {}", bar + 1);
                backend.edit(&what, |app| app.set_tempo_mark(bar, word, WrittenTempo { per_minute: *bpm, ..now }))
            }
            Self::Gradual(kind) => {
                let Some((from, beats)) = target.time(backend.app()) else { return false };
                let (word, place) = (gradual_word(kind), from.0 + 1);
                let done = if on { format!("{word} removed") } else { format!("{word} added in bar {place}") };
                backend.edit(&done, |app| app.toggle_gradual(from, beats, kind))
            }
            Self::ATempo => {
                let Some((from, _)) = target.time(backend.app()) else { return false };
                let place = from.0 + 1;
                let done = if on { "a tempo removed".into() } else { format!("a tempo added in bar {place}") };
                backend.edit(&done, |app| app.toggle_a_tempo(from))
            }
            Self::Accidental(alter) => backend.edit(what, |app| app.set_accidentals(&target.heads, *alter)),
            Self::Dynamic(dynamic) => backend.set_notes_dynamic(notes, (!on).then_some(*dynamic)),
            Self::Articulation(mark) => backend.toggle_notes_articulation(notes, mark.clone()),
            Self::Line(line) => {
                let spans = target.spans(backend.score());
                backend.edit(what, |app| app.toggle_lines(&spans, *line))
            }
            Self::Arpeggio(up) => backend.edit(what, |app| app.toggle_arpeggio(notes, *up)),
            Self::Barline(barline) => {
                let new = if on { Barline::Normal } else { barline.clone() };
                backend.set_barline(at.measure, barline_side(barline), new)
            }
            Self::Break(Break::System) => backend.set_system_break(at.measure, !on),
            Self::Break(Break::Page) => backend.set_page_break(at.measure, !on),
            Self::Break(Break::Section) => backend.apply_command(ruscore_core::Command::SetSectionBreak(
                ruscore_core::SetSectionBreakCmd { measure_index: at.measure, value: !on },
            )),
            Self::Volta(number) => backend.set_volta(at.measure, (!on).then_some(*number)),
            Self::Jump(mark) => backend.set_navigation_mark(at.measure, (!on).then(|| (*mark).to_string())),
            Self::Grace(slash) => backend.edit(what, |app| app.toggle_grace(notes, *slash)),
            Self::Head(head) => backend.edit(what, |app| app.toggle_note_head(notes, head.clone())),
            Self::Finger(finger) => backend.edit(what, |app| app.toggle_fingering(notes, *finger)),
            Self::Beam(Beam::Join) => backend.beam_notes_together(notes),
            Self::Beam(Beam::Split) => backend.set_notes_beam(notes, BeamState::Begin),
            Self::Beam(Beam::Auto) => backend.edit(what, |app| {
                app.edit_notes("Auto Beam", notes, |_, n| {
                    n.beam = BeamState::None;
                    n.explicit_unbeamed = false;
                })
            }),
            Self::Beam(Beam::None) => backend.edit(what, |app| {
                app.edit_notes("No Beam", notes, |_, n| {
                    n.beam = BeamState::None;
                    n.explicit_unbeamed = true;
                })
            }),
            Self::Bracket(symbol) => {
                let Ok(span) = target.bracket(backend.score()) else {
                    return false;
                };
                if backend.shown_part().is_some() && matches!(span, BracketSpan::Parts { .. }) {
                    backend.set_status("Brackets that join instruments are set in the full score", true);
                    return false;
                }
                let done = match (on, span) {
                    (true, _) => "Bracket removed".to_string(),
                    (false, BracketSpan::Parts { first, last }) => {
                        format!("Bracket set on {} instruments", last - first + 1)
                    }
                    (false, BracketSpan::Staves { first, last, .. }) => {
                        format!("Bracket set on {} staves", last - first + 1)
                    }
                };
                backend.edit(&done, |app| app.toggle_bracket(span, symbol.clone()))
            }
            Self::Phrase(style, text) => {
                backend.edit(what, |app| app.toggle_staff_text(at, *style, text))
            }
            Self::Typed(kind) => {
                let text = target.text.trim();
                match kind {
                    Typed::Staff => backend.edit(what, |app| app.toggle_staff_text(at, TextStyle::Generic, text)),
                    Typed::Expression => {
                        backend.edit(what, |app| app.toggle_staff_text(at, TextStyle::Expression, text))
                    }
                    Typed::Rehearsal => {
                        let mark = if text.is_empty() {
                            next_rehearsal_letter(backend.score())
                        } else {
                            text.to_string()
                        };
                        backend.set_rehearsal_mark(at.measure, Some(mark))
                    }
                    Typed::Chord => match parse_chord_symbol(text) {
                        Some(chord) => backend.set_chord_symbol(at, Some(chord)),
                        None => {
                            backend.set_status(format!("\"{text}\" is not a chord symbol"), true);
                            false
                        }
                    },
                    Typed::Lyric => backend.set_lyric(at, Some(text.to_string())),
                }
            }
        }
    }
}

// ── painted items: marks the music font has no glyph for ────────────────────────────────

fn line(p: &Painter, points: Vec<Pos2>, width: f32, c: Color32) {
    p.add(Shape::line(points, Stroke::new(width, c)));
}

/// A curve through `f(t)` for `t` in 0..=1.
fn curve(p: &Painter, width: f32, c: Color32, f: impl Fn(f32) -> Pos2) {
    line(p, (0..=24).map(|i| f(i as f32 / 24.0)).collect(), width, c);
}

fn head(p: &Painter, center: Pos2, c: Color32) {
    p.add(Shape::ellipse_filled(center, vec2(4.5, 3.4), c));
}

fn tenor_clef(p: &Painter, r: Rect, c: Color32) {
    // The same C clef as the alto, one staff line higher.
    let staff = c.gamma_multiply(0.45);
    for i in -2..=2 {
        let y = r.center().y + 2.0 + i as f32 * 4.0;
        line(p, vec![pos2(r.left() + 5.0, y), pos2(r.right() - 5.0, y)], 0.8, staff);
    }
    let up = Rect::from_center_size(r.center() - vec2(0.0, 2.0), vec2(r.width(), 26.0));
    super::sidebar::fit_glyph(p, up, "\u{E05C}", 16.0, c);
}

fn bar_at(p: &Painter, r: Rect, x: f32, width: f32, c: Color32) {
    let x = r.center().x + x;
    line(p, vec![pos2(x, r.center().y - 9.0), pos2(x, r.center().y + 9.0)], width, c);
}

fn dots(p: &Painter, r: Rect, x: f32, c: Color32) {
    for y in [-2.5, 2.5] {
        p.circle_filled(r.center() + vec2(x, y), 1.5, c);
    }
}

fn bar_single(p: &Painter, r: Rect, c: Color32) {
    bar_at(p, r, 0.0, 1.2, c);
}

fn bar_double(p: &Painter, r: Rect, c: Color32) {
    bar_at(p, r, -2.0, 1.2, c);
    bar_at(p, r, 2.0, 1.2, c);
}

fn bar_final(p: &Painter, r: Rect, c: Color32) {
    bar_at(p, r, -3.0, 1.2, c);
    bar_at(p, r, 2.0, 3.5, c);
}

fn repeat_start(p: &Painter, r: Rect, c: Color32) {
    bar_at(p, r, -5.0, 3.5, c);
    bar_at(p, r, 0.0, 1.2, c);
    dots(p, r, 5.0, c);
}

fn repeat_end(p: &Painter, r: Rect, c: Color32) {
    dots(p, r, -5.0, c);
    bar_at(p, r, 0.0, 1.2, c);
    bar_at(p, r, 5.0, 3.5, c);
}

fn repeat_both(p: &Painter, r: Rect, c: Color32) {
    dots(p, r, -9.0, c);
    bar_at(p, r, -5.0, 1.2, c);
    bar_at(p, r, 0.0, 3.5, c);
    bar_at(p, r, 5.0, 1.2, c);
    dots(p, r, 9.0, c);
}

fn dash_bar(p: &Painter, r: Rect, dash: f32, gap: f32, width: f32, c: Color32) {
    let ends = [r.center() - vec2(0.0, 9.0), r.center() + vec2(0.0, 9.0)];
    p.extend(Shape::dashed_line(&ends, Stroke::new(width, c), dash, gap));
}

fn bar_dashed(p: &Painter, r: Rect, c: Color32) {
    dash_bar(p, r, 4.0, 3.0, 1.4, c);
}

fn bar_dotted(p: &Painter, r: Rect, c: Color32) {
    dash_bar(p, r, 1.6, 2.4, 1.8, c);
}

fn volta(p: &Painter, r: Rect, label: &str, c: Color32) {
    let b = Rect::from_center_size(r.center(), vec2(26.0, 16.0));
    line(p, vec![b.left_bottom(), b.left_top(), b.right_top()], 1.2, c);
    p.text(b.left_top() + vec2(4.0, 1.0), Align2::LEFT_TOP, label, FontId::proportional(crate::theme::TEXT_HINT), c);
}

fn volta_1(p: &Painter, r: Rect, c: Color32) {
    volta(p, r, "1.", c);
}

fn volta_2(p: &Painter, r: Rect, c: Color32) {
    volta(p, r, "2.", c);
}

fn volta_3(p: &Painter, r: Rect, c: Color32) {
    volta(p, r, "3.", c);
}

fn slur(p: &Painter, r: Rect, c: Color32) {
    let o = r.center();
    for thickness in [0.0, 0.8, 1.6] {
        curve(p, 1.0, c, |t| {
            let bow = 4.0 * t * (1.0 - t);
            o + vec2(24.0 * (t - 0.5), 4.0 - (7.0 + thickness) * bow)
        });
    }
}

fn wave(p: &Painter, from: Pos2, to: Pos2, waves: f32, c: Color32) {
    let along = to - from;
    let side = along.normalized().rot90() * 1.6;
    curve(p, 1.4, c, |t| from + along * t + side * (t * waves * std::f32::consts::TAU).sin());
}

fn vibrato(p: &Painter, r: Rect, c: Color32) {
    wave(p, r.center() - vec2(11.0, 0.0), r.center() + vec2(11.0, 0.0), 4.0, c);
}

fn glissando(p: &Painter, r: Rect, c: Color32) {
    let (a, b) = (r.center() + vec2(-11.0, 6.0), r.center() + vec2(11.0, -6.0));
    head(p, a, c);
    head(p, b, c);
    wave(p, a + vec2(6.0, -3.0), b + vec2(-6.0, 3.0), 2.0, c);
}

fn arpeggio(p: &Painter, r: Rect, up: f32, c: Color32) {
    let o = r.center();
    wave(p, o + vec2(0.0, 10.0 * up), o - vec2(0.0, 6.0 * up), 3.0, c);
    let tip = o - vec2(0.0, 11.0 * up);
    let base = tip + vec2(0.0, 6.0 * up);
    p.add(Shape::convex_polygon(vec![tip, base + vec2(3.5, 0.0), base - vec2(3.5, 0.0)], c, Stroke::NONE));
}

fn arpeggio_up(p: &Painter, r: Rect, c: Color32) {
    arpeggio(p, r, 1.0, c);
}

fn arpeggio_down(p: &Painter, r: Rect, c: Color32) {
    arpeggio(p, r, -1.0, c);
}

/// A notehead with a curve into it (`side` -1) or out of it (1), coming from or going up (-1)
/// or down (1).
fn bend(p: &Painter, r: Rect, side: f32, vertical: f32, c: Color32) {
    let o = r.center() + vec2(-6.0 * side, -4.0 * vertical);
    head(p, o, c);
    curve(p, 1.4, c, |t| o + vec2(side * (6.0 + 9.0 * t), vertical * 9.0 * t * t));
}

fn scoop(p: &Painter, r: Rect, c: Color32) {
    bend(p, r, -1.0, 1.0, c);
}

fn plop(p: &Painter, r: Rect, c: Color32) {
    bend(p, r, -1.0, -1.0, c);
}

fn doit(p: &Painter, r: Rect, c: Color32) {
    bend(p, r, 1.0, -1.0, c);
}

fn fall(p: &Painter, r: Rect, c: Color32) {
    bend(p, r, 1.0, 1.0, c);
}

fn slash_head(p: &Painter, r: Rect, c: Color32) {
    let o = r.center();
    line(p, vec![o + vec2(-5.0, 7.0), o + vec2(5.0, -7.0)], 4.0, c);
}

/// Thin at its ends and point, thick between.
fn brace(p: &Painter, r: Rect, c: Color32) {
    let (point, back, tip) = (r.center().x - 4.0, r.center().x - 0.5, r.center().x + 4.0);
    for half in [-1.0, 1.0] {
        let edge = |t: f32| {
            let u = 1.0 - t;
            // From the point in the middle to the end above or below.
            let ends = [point, back + 3.5, back - 5.0, tip];
            let weights = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            let x: f32 = ends.iter().zip(weights).map(|(x, w)| x * w).sum();
            (x, r.center().y + half * 11.0 * t, 0.5 + 1.5 * (std::f32::consts::PI * t).sin())
        };
        for i in 0..16 {
            let ((x0, y0, w0), (x1, y1, w1)) = (edge(i as f32 / 16.0), edge((i + 1) as f32 / 16.0));
            let mut corners = vec![pos2(x0 - w0, y0), pos2(x0 + w0, y0), pos2(x1 + w1, y1), pos2(x1 - w1, y1)];
            if half < 0.0 {
                corners.reverse();
            }
            let mut mesh = egui::Mesh::default();
            corners.into_iter().for_each(|at| mesh.colored_vertex(at, c));
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            p.add(Shape::mesh(mesh));
        }
        // Meshes have hard edges; lines along them are smoothed.
        for side in [-1.0, 1.0] {
            curve(p, 0.8, c, |t| {
                let (x, y, w) = edge(t);
                pos2(x + side * w, y)
            });
        }
    }
}

fn thick_bracket(p: &Painter, r: Rect, c: Color32) {
    let b = Rect::from_center_size(r.center(), vec2(9.0, 18.0));
    let x = b.left() + 1.5;
    line(p, vec![pos2(x, b.top()), pos2(x, b.bottom())], 3.0, c);
    // Curved tips, thick at the bar and pointed at the end.
    for (y, away) in [(b.top(), -1.0), (b.bottom(), 1.0)] {
        let at = |dx: f32, dy: f32| pos2(b.left() + dx, y + away * dy);
        p.add(Shape::convex_polygon(vec![at(0.0, 0.0), at(0.0, 2.0), at(3.0, 2.0), at(3.0, 0.0)], c, Stroke::NONE));
        p.add(Shape::convex_polygon(vec![at(3.0, 0.0), at(3.0, 2.0), at(9.0, 5.0)], c, Stroke::NONE));
    }
}

fn square_bracket(p: &Painter, r: Rect, c: Color32) {
    let b = Rect::from_center_size(r.center(), vec2(9.0, 22.0));
    line(p, vec![b.right_top(), b.left_top(), b.left_bottom(), b.right_bottom()], 1.4, c);
}

fn line_bracket(p: &Painter, r: Rect, c: Color32) {
    bar_at(p, r.expand2(vec2(0.0, 2.0)), 0.0, 2.0, c);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruscore_core::{AppScore, Duration, Note, Pitch, Step};
    use std::collections::HashSet;

    #[test]
    fn sections_are_unique_and_show_something_without_more() {
        let titles: HashSet<_> = SECTIONS.iter().map(|s| s.title).collect();
        assert_eq!(titles.len(), SECTIONS.len());
        for section in SECTIONS {
            assert!(section.items.iter().any(|i| i.common), "{}", section.title);
            // Hidden sections are stored as a comma-separated list of titles.
            assert!(!section.title.contains(','), "{}", section.title);
            let tips: HashSet<_> = section.items.iter().map(|i| i.tip).collect();
            assert_eq!(tips.len(), section.items.len(), "{}", section.title);
        }
    }

    fn at(part: usize, note: usize) -> NoteAddr {
        NoteAddr { part, staff: 0, measure: 0, voice: 0, note }
    }

    /// Two instruments, four bars of eighth notes each.
    fn fixture() -> Score {
        let mut score = Score::new("Test", 120, 4, 4, 0, 4);
        for measure in &mut score.parts[0].staves[0].measures {
            measure.voices[0] = (0..8)
                .map(|_| Note::new(Pitch::new(Step::G, 4), Duration::Eighth))
                .collect();
        }
        let mut second = score.parts[0].clone();
        second.id = "second".to_string();
        for note in second.staves[0].measures.iter_mut().flat_map(|m| m.voices.iter_mut().flatten()) {
            note.id = format!("{}-b", note.id);
        }
        score.parts.push(second);
        score
    }

    fn svg(score: &Score) -> String {
        let engraved = ruscore_core::engraved_score(score);
        // As the editor draws it, with automatic beams.
        let config = ruscore_render::sheet_config_with_bars(4);
        let options = ruscore_layout::LayoutConfig {
            measures_per_row: config.measures_per_system,
            ..Default::default()
        };
        let layout = ruscore_render::compute_layout_for_score(&engraved, &options);
        ruscore_render::render_svg_with_layout_config(&engraved, &layout, &config).unwrap()
    }

    #[test]
    fn every_item_applies_draws_undoes_and_survives_saving() {
        let dir = std::env::temp_dir().join(format!("ruscore-palette-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let start = dir.join("start.mscz");
        ruscore_io::save_app_score(&AppScore::new_with_score(fixture()), &start).unwrap();
        let mut backend = Backend::new();
        backend.load_score(&start).unwrap();

        let mut problems = Vec::new();
        for (section, item) in SECTIONS.iter().flat_map(|s| s.items.iter().map(move |i| (s, i))) {
            let name = format!("{} / {}", section.title, item.tip);
            let notes = match item.action {
                Action::Bracket(_) => vec![at(0, 1), at(1, 1)],
                _ => vec![at(0, 1), at(0, 2)],
            };
            let text = if section.title == "Text" { "Am7" } else { "" };
            let target = Target {
                heads: notes.iter().map(|a| (a.clone(), None)).collect(),
                at: notes[0].clone(),
                bar: 0,
                notes: &notes,
                signs: &[],
                picked: None,
                text: text.to_string(),
            };
            // Items restoring the usual state need something to restore.
            let prepare = match item.action {
                Action::Time(4, 4) => Some(Action::Time(3, 4)),
                Action::Key(0) => Some(Action::Key(2)),
                Action::Clef(Clef::Treble) => Some(Action::Clef(Clef::Bass)),
                Action::Barline(Barline::Normal) => Some(Action::Barline(Barline::Double)),
                Action::Head(NoteHead::Normal) => Some(Action::Head(NoteHead::X)),
                Action::Beam(Beam::Auto) => Some(Action::Beam(Beam::None)),
                _ => None,
            };
            if let Some(prepare) = &prepare {
                assert!(prepare.apply(&mut backend, &target, "prepare"), "{name}");
            }
            let saved = |backend: &Backend| {
                let path = dir.join("item.mscz");
                ruscore_io::save_app_score(backend.app(), &path).unwrap();
                svg(ruscore_io::load_app_score(&path).unwrap().score())
            };
            let before = svg(backend.score());
            let before_saved = saved(&backend);

            if let Some(why) = item.action.blocked(backend.score(), &target) {
                problems.push(format!("{name}: blocked: {why}"));
            } else if !item.action.apply(&mut backend, &target, item.tip) {
                problems.push(format!("{name}: failed: {:?}", backend.status_message()));
            } else {
                if svg(backend.score()) == before {
                    problems.push(format!("{name}: not drawn"));
                }
                if saved(&backend) == before_saved {
                    problems.push(format!("{name}: lost when saved"));
                }
                backend.undo();
                if svg(backend.score()) != before {
                    problems.push(format!("{name}: one undo does not restore the score"));
                }
            }
            if prepare.is_some() {
                backend.undo();
            }
        }
        std::fs::remove_dir_all(&dir).ok();
        assert!(problems.is_empty(), "\n{}", problems.join("\n"));
    }

    #[test]
    fn pressing_a_lit_item_again_removes_it() {
        let mut backend = Backend::new();
        let dir = std::env::temp_dir().join(format!("ruscore-toggle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let start = dir.join("start.mscz");
        ruscore_io::save_app_score(&AppScore::new_with_score(fixture()), &start).unwrap();
        backend.load_score(&start).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        for item in SECTIONS.iter().flat_map(|s| s.items) {
            let toggles = matches!(
                item.action,
                Action::Dynamic(_) | Action::Articulation(_) | Action::Line(_) | Action::Arpeggio(_)
                    | Action::Grace(_) | Action::Finger(_) | Action::Break(_) | Action::Volta(_)
                    | Action::Jump(_) | Action::Bracket(_) | Action::Gradual(_) | Action::ATempo
            );
            if !toggles {
                continue;
            }
            let notes = match item.action {
                Action::Bracket(_) => vec![at(0, 1), at(1, 1)],
                _ => vec![at(0, 1), at(0, 2)],
            };
            let target = Target {
                heads: Vec::new(),
                at: notes[0].clone(),
                bar: 0,
                notes: &notes,
                signs: &[],
                picked: None,
                text: String::new(),
            };
            assert!(!item.action.is_on(&backend, &target), "{} starts lit", item.tip);
            item.action.apply(&mut backend, &target, item.tip);
            assert!(item.action.is_on(&backend, &target), "{} does not light up", item.tip);
            item.action.apply(&mut backend, &target, item.tip);
            assert!(!item.action.is_on(&backend, &target), "{} stays lit", item.tip);
        }
    }

    #[test]
    fn a_tempo_is_lit_only_when_its_word_and_speed_are_there() {
        let mut backend = Backend::new();
        backend.edit("load", |app| {
            app.engine_mut().replace_score(fixture());
            app.set_tempo_words(0, "")
        });
        let notes = [at(0, 1)];
        let target = Target {
            heads: Vec::new(),
            at: notes[0].clone(),
            bar: 0,
            notes: &notes,
            signs: &[],
            picked: None,
            text: String::new(),
        };
        let (largo, rit) = (Action::Tempo("Largo", 60), Action::Gradual("ritardando"));
        assert!(largo.apply(&mut backend, &target, "") && largo.is_on(&backend, &target));
        assert_eq!(backend.score().parts[0].staves[0].measures[0].tempo_text.as_deref(), Some("Largo"));
        backend.edit("words", |app| app.set_tempo_words(0, "Very slow"));
        assert!(!largo.is_on(&backend, &target));
        assert!(rit.apply(&mut backend, &target, ""));
        assert!(rit.is_on(&backend, &target));
        assert!(!Action::Gradual("accelerando").is_on(&backend, &target));
        for _ in 0..3 {
            backend.undo();
        }
        assert!(!rit.is_on(&backend, &target) && !largo.is_on(&backend, &target));
        assert!(tempo_words_at(backend.score(), 0).is_empty());
    }

    #[test]
    fn selected_clefs_are_bracketed_and_changed_together() {
        use ruscore_core::SignatureKind;
        let mut backend = Backend::new();
        backend.edit("load", |app| {
            app.engine_mut().replace_score(fixture());
            app.set_key_from(0, 0)
        });
        let clef = |part| SignatureAddr { kind: SignatureKind::Clef, part, staff: 0, measure: 0 };
        let both = [clef(0), clef(1)];
        let target = |signs| Target {
            notes: &[],
            signs,
            picked: None,
            heads: Vec::new(),
            at: at(0, 0),
            bar: 0,
            text: String::new(),
        };
        let brace = Action::Bracket(PartGroupSymbol::Brace);
        assert!(brace.blocked(backend.score(), &target(&both[..1])).is_some());
        assert!(brace.blocked(backend.score(), &target(&both)).is_none());
        assert!(brace.apply(&mut backend, &target(&both), ""));
        // Now one of them is enough to change or remove it.
        assert!(brace.is_on(&backend, &target(&both[..1])));
        let line = Action::Bracket(PartGroupSymbol::Line);
        assert!(line.apply(&mut backend, &target(&both[..1]), ""));
        assert_eq!(backend.score().part_groups.len(), 1);
        assert!(line.is_on(&backend, &target(&both)));

        let bass = Action::Clef(Clef::Bass);
        assert!(bass.apply(&mut backend, &target(&both), ""));
        assert!(bass.is_on(&backend, &target(&both)));
        backend.undo();
        assert!(Action::Clef(Clef::Treble).is_on(&backend, &target(&both)));
    }

    #[test]
    fn a_lone_note_draws_its_line_to_the_next_one() {
        let score = fixture();
        let notes = [at(0, 7)];
        let target = Target { notes: &notes, signs: &[], picked: None, heads: Vec::new(), at: at(0, 7), bar: 0, text: String::new() };
        let end = NoteAddr { measure: 1, note: 0, ..at(0, 0) };
        assert_eq!(target.spans(&score), vec![(at(0, 7), end)]);
    }
}
