# RuScore

**MuseScore-inspired sheet music editor in Rust.**

## Layout

```
C:\Work\RuScore/
├── Cargo.toml
└── crates/
    ├── ruscore-core/      # core score engine (acorde_core 3.3)
    ├── ruscore-audio/     # audio synthesis / playback
    ├── ruscore-layout/    # layout config
    ├── ruscore-render/    # SVG rendering via resvg
    ├── ruscore-lilypond/  # GNU LilyPond shell-out (pdf/ps/svg/midi)
    ├── ruscore-io/        # load/app save
    ├── ruscore-layout/    # (see above)
    └── ruscore-ui/        # egui UI layer (pages, widgets, backend)
```

## Crates

| Crate | Purpose |
|---|---|
| `ruscore-core` | Score engine (`AppScore`, `ScoreEngine`, command system) |
| `ruscore-audio` | Sine-wave tone synthesis, playback events |
| `ruscore-layout` | Layout config parsing |
| `ruscore-render` | SVG → pixmap via resvg |
| `ruscore-lilypond` | `to_ly()` text generation for PDF/PostScript/SVG/MIDI |
| `ruscore-io` | `load_app_score`, `save_app_score` |
| `ruscore-ui` | egui UI: pages, widgets, transport, palette, editor |

## Features

- **Note entry**: palette (pitch step/durations/accidentals/rest/octave); keyboard shortcuts N/C/D/E/F/G/A/B/Num1-8; Ctrl+C/V copy/paste; Ctrl+X cut selected note.
- **Structure panel**: Add/Delete Part, Staff, Measure; Set Clef dropdown; Transpose semitone slider.
- **Properties**: Time signature, Key signature (fifths), Tempo (BPM).
- **Playback**: Play/Stop, Position display (MM:SS.xx), Tempo control, Audio engine start_time tracking.
- **LilyPond export**: PDF/PostScript/SVG/MIDI via `compile_lilypond`.
- **Keyboard**: Space = play/pause, Z = Undo, Y = Redo, N = focus palette, Num keys = duration steps.
- **Undo/Redo**: supported only for commands; delete operations bypass the command system (no undo/redo yet — known limitation).

## Build & Tests

```bash
cargo build          # binary
cargo test --workspace   # 12 passing
cargo clippy --workspace  # clean
```

## Dependencies

All crates depend on `acorde_core 3.3.1`. egui 0.37, arboard, resvg 0.44, tiny_skia.

## Theme

Kilo follows Kilo's theme settings (`--background`, `--foreground`, ... `--card`). Dark mode uses `egui::Visuals::dark()`.

## Tasks (Phase plan)

- Phase 6: time signature, key signature, tempo changes
- Phase 6: add/delete part/staff/measure, clefs, transposition
- Phase 7: GNU LilyPond shell-out
- Phase 8: playback position highlighting + metronome click
- Phase 9: keyboard shortcuts, tooltips, accessibility labels
- New score seed default part/staff/measure (fixes blank canvas)

## Notes

- acorde-core 3.3 structs are `#[non_exhaustive]`; direct `Score` mutation bypasses the command stack (delete_note/delete_measure). Undo/redo tracked by AppScore.
- Metric: "last_duration" field removed dead code after refactor.
