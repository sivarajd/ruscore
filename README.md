# RuScore

**MuseScore-compatible sheet music editor in Rust.**

## Layout

```text
C:\Work\RuScore/
├── Cargo.toml
└── crates/
    ├── ruscore/           # desktop binary entry (eframe)
    ├── ruscore-core/      # score engine wrapper (acorde-core 3.3, command undo/redo)
    ├── ruscore-audio/     # audio synthesis / playback (rodio)
    ├── ruscore-layout/    # layout config re-export (acorde-layout)
    ├── ruscore-render/    # SVG rendering via acorde-render-svg
    ├── ruscore-lilypond/  # GNU LilyPond export & CLI compile (pdf/ps/svg/png/midi)
    ├── ruscore-io/        # import/export (.mscz, .mscx, .xml, .musicxml, .mxl, .mid)
    └── ruscore-ui/        # egui 0.37 workspace UI (toolbar, palettes, score view, properties, transport)
```

## MuseScore-Compatible Layout & Shortcuts

- **Top Toolbar**: Home, New (`Ctrl+N`), Open (`Ctrl+O`), Save (`Ctrl+S`), Export (`MusicXML`, `MIDI`, `LilyPond`), Undo/Redo (`Ctrl+Z` / `Ctrl+Y`), `+ Bar` (`Ctrl+B`), Zoom (`Ctrl+-` / `Ctrl+0` / `Ctrl++`), Palettes (`F9`), Properties (`F8`).
- **Note Input Toolbar**: `N` toggle, durations `1`–`7` (`1`=64th, `2`=32nd, `3`=16th, `4`=8th, `5`=Quarter, `6`=Half, `7`=Whole), `.` dot, `0` rest, `-`/`=`/`+` flat/natural/sharp, `T` tie, `Delete`/`Backspace`.
- **Left Palettes (`F9`)**: Clefs, Time Signatures, Key Signatures, Tempo, Dynamics, Articulations.
- **Center Score Canvas**: White sheet on dark studio desk with click-to-select highlight and click-to-place in Note Input mode.
- **Right Properties (`F8`)**: Selected note editing (duration, dot, tie, articulation, dynamic, delete), score settings, and persistent instrument/measure structure controls.
- **Bottom Transport**: Rewind (`Home`), Play/Stop (`Space`), live `M:SS.cc` position/duration, speed multiplier (`0.5×–2.0×`), status messages, and mode badge.

## Build & Tests

```bash
cargo check --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build -p ruscore
```
