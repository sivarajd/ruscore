use acorde_core::*;

pub(crate) fn build_cycle_enharmonic_cmd(addr: &NoteAddr) -> Result<Command, acorde_core::Error> {
    let val = serde_json::json!({
        "part_index": addr.part,
        "staff_index": addr.staff,
        "measure_index": addr.measure,
        "voice": addr.voice,
        "note_index": addr.note,
        "pitch_index": serde_json::Value::Null,
    });
    serde_json::from_value::<CycleEnharmonicSpellingCmd>(val)
        .map(Command::CycleEnharmonicSpelling)
        .map_err(|e| acorde_core::Error::InvalidCommand(e.to_string()))
}

pub(crate) fn build_add_pitch_cmd(
    addr: &NoteAddr,
    pitch: Pitch,
) -> Result<Command, acorde_core::Error> {
    let val = serde_json::json!({
        "part_index": addr.part,
        "staff_index": addr.staff,
        "measure_index": addr.measure,
        "voice": addr.voice,
        "note_index": addr.note,
        "pitch": pitch,
    });
    serde_json::from_value::<AddPitchCmd>(val)
        .map(Command::AddPitch)
        .map_err(|e| acorde_core::Error::InvalidCommand(e.to_string()))
}

pub(crate) fn replace_with_rest_commands(
    addr: &NoteAddr,
    existing: Note,
) -> Result<Vec<Command>, acorde_core::Error> {
    let del_cmd = build_delete_note_cmd(
        existing.id,
        addr.part,
        addr.staff,
        addr.measure,
        addr.voice,
    )?;
    let mut add_rest = AddNoteCmd::default();
    add_rest.part_index = addr.part;
    add_rest.staff_index = addr.staff;
    add_rest.measure_index = addr.measure;
    add_rest.voice = addr.voice;
    add_rest.position = addr.note;
    add_rest.pitch = None;
    add_rest.duration = existing.duration;
    add_rest.dot_count = existing.dot_count;
    add_rest.is_rest = true;
    add_rest.tuplet = existing.tuplet;
    Ok(vec![del_cmd, Command::AddNote(add_rest)])
}

pub(crate) fn build_delete_note_cmd(
    note_id: String,
    part_index: usize,
    staff_index: usize,
    measure_index: usize,
    voice: usize,
) -> Result<Command, acorde_core::Error> {
    let val = serde_json::json!({
        "note_id": note_id,
        "part_index": part_index,
        "staff_index": staff_index,
        "measure_index": measure_index,
        "voice": voice,
    });
    serde_json::from_value::<DeleteNoteCmd>(val)
        .map(Command::DeleteNote)
        .map_err(|e| acorde_core::Error::InvalidCommand(e.to_string()))
}

pub(crate) fn build_set_duration_cmd(
    addr: &NoteAddr,
    duration: Duration,
    dot_count: u8,
) -> Result<Command, acorde_core::Error> {
    let val = serde_json::json!({
        "part_index": addr.part,
        "staff_index": addr.staff,
        "measure_index": addr.measure,
        "voice": addr.voice,
        "note_index": addr.note,
        "duration": duration,
        "dot_count": dot_count,
    });
    serde_json::from_value::<SetDurationCmd>(val)
        .map(Command::SetDuration)
        .map_err(|e| acorde_core::Error::InvalidCommand(e.to_string()))
}

pub(crate) fn build_toggle_tie_cmd(addr: &NoteAddr) -> Result<Command, acorde_core::Error> {
    let val = serde_json::json!({
        "part_index": addr.part,
        "staff_index": addr.staff,
        "measure_index": addr.measure,
        "voice": addr.voice,
        "note_index": addr.note,
    });
    serde_json::from_value::<ToggleTieCmd>(val)
        .map(Command::ToggleTie)
        .map_err(|e| acorde_core::Error::InvalidCommand(e.to_string()))
}

pub(crate) fn build_toggle_articulation_cmd(
    addr: &NoteAddr,
    articulation: Articulation,
) -> Result<Command, acorde_core::Error> {
    let val = serde_json::json!({
        "part_index": addr.part,
        "staff_index": addr.staff,
        "measure_index": addr.measure,
        "voice": addr.voice,
        "note_index": addr.note,
        "articulation": articulation,
    });
    serde_json::from_value::<ToggleArticulationCmd>(val)
        .map(Command::ToggleArticulation)
        .map_err(|e| acorde_core::Error::InvalidCommand(e.to_string()))
}

pub(crate) fn build_set_dynamic_cmd(
    addr: &NoteAddr,
    dynamic: Option<Dynamic>,
) -> Result<Command, acorde_core::Error> {
    let val = serde_json::json!({
        "part_index": addr.part,
        "staff_index": addr.staff,
        "measure_index": addr.measure,
        "voice": addr.voice,
        "note_index": addr.note,
        "dynamic": dynamic,
    });
    serde_json::from_value::<SetDynamicCmd>(val)
        .map(Command::SetDynamic)
        .map_err(|e| acorde_core::Error::InvalidCommand(e.to_string()))
}

pub(crate) fn build_set_tuplet_cmd(
    addr: &NoteAddr,
    tuplet: Option<TupletInfo>,
) -> Result<Command, acorde_core::Error> {
    let val = serde_json::json!({
        "part_index": addr.part,
        "staff_index": addr.staff,
        "measure_index": addr.measure,
        "voice_index": addr.voice,
        "note_index": addr.note,
        "tuplet": tuplet,
    });
    serde_json::from_value::<SetTupletCmd>(val)
        .map(Command::SetTuplet)
        .map_err(|e| acorde_core::Error::InvalidCommand(e.to_string()))
}

pub(crate) fn build_set_lyric_cmd(
    addr: &NoteAddr,
    lyric: Option<Lyric>,
    verse: Option<u8>,
) -> Result<Command, acorde_core::Error> {
    let val = serde_json::json!({
        "part_index": addr.part,
        "staff_index": addr.staff,
        "measure_index": addr.measure,
        "voice": addr.voice,
        "note_index": addr.note,
        "lyric": lyric,
        "verse": verse,
    });
    serde_json::from_value::<SetLyricCmd>(val)
        .map(Command::SetLyric)
        .map_err(|e| acorde_core::Error::InvalidCommand(e.to_string()))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_add_hairpin_cmd(
    part_index: usize,
    staff_index: usize,
    measure_index: usize,
    voice: usize,
    start_note_idx: usize,
    end_note_idx: usize,
    kind: HairpinKind,
) -> Result<Command, acorde_core::Error> {
    let val = serde_json::json!({
        "part_index": part_index,
        "staff_index": staff_index,
        "measure_index": measure_index,
        "voice": voice,
        "start_note_idx": start_note_idx,
        "end_note_idx": end_note_idx,
        "kind": kind,
    });
    serde_json::from_value::<AddHairpinCmd>(val)
        .map(Command::AddHairpin)
        .map_err(|e| acorde_core::Error::InvalidCommand(e.to_string()))
}

pub(crate) fn build_set_grace_cmd(
    addr: &NoteAddr,
    is_grace: bool,
    slash: bool,
) -> Result<Command, acorde_core::Error> {
    let val = serde_json::json!({
        "part_index": addr.part,
        "staff_index": addr.staff,
        "measure_index": addr.measure,
        "voice": addr.voice,
        "note_index": addr.note,
        "is_grace": is_grace,
        "slash": slash,
    });
    serde_json::from_value::<SetGraceCmd>(val)
        .map(Command::SetGrace)
        .map_err(|e| acorde_core::Error::InvalidCommand(e.to_string()))
}

pub(crate) fn build_set_ottava_cmd(
    addr: &NoteAddr,
    ottava_start: Option<OttavaKind>,
    ottava_end: bool,
) -> Result<Command, acorde_core::Error> {
    let val = serde_json::json!({
        "part_index": addr.part,
        "staff_index": addr.staff,
        "measure_index": addr.measure,
        "voice": addr.voice,
        "note_index": addr.note,
        "ottava_start": ottava_start,
        "ottava_end": ottava_end,
    });
    serde_json::from_value::<SetOttavaCmd>(val)
        .map(Command::SetOttava)
        .map_err(|e| acorde_core::Error::InvalidCommand(e.to_string()))
}

/// Commands restoring what `AddNote` cannot carry: the notehead shape and, for drums, which
/// kit piece the note plays. Empty for an ordinary note.
pub(crate) fn build_identity_cmds(
    addr: &NoteAddr,
    is_unpitched: bool,
    instrument_id: Option<String>,
    note_head: NoteHead,
) -> Result<Vec<Command>, acorde_core::Error> {
    let with = |key: &str, value: serde_json::Value| {
        let mut val = serde_json::json!({
            "part_index": addr.part,
            "staff_index": addr.staff,
            "measure_index": addr.measure,
            "voice": addr.voice,
            "note_index": addr.note,
        });
        val[key] = value;
        val
    };
    let invalid = |e: serde_json::Error| acorde_core::Error::InvalidCommand(e.to_string());
    let mut commands = Vec::new();
    if is_unpitched {
        commands.push(
            serde_json::from_value::<SetUnpitchedCmd>(with("is_unpitched", true.into()))
                .map(Command::SetUnpitched)
                .map_err(invalid)?,
        );
    }
    if let Some(id) = instrument_id {
        commands.push(
            serde_json::from_value::<SetInstrumentIdCmd>(with("instrument_id", id.into()))
                .map(Command::SetInstrumentId)
                .map_err(invalid)?,
        );
    }
    if note_head != NoteHead::Normal {
        let head = serde_json::to_value(&note_head).map_err(invalid)?;
        commands.push(
            serde_json::from_value::<SetNoteHeadCmd>(with("note_head", head))
                .map(Command::SetNoteHead)
                .map_err(invalid)?,
        );
    }
    Ok(commands)
}
