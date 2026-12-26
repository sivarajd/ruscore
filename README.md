# RuScore

**MuseScore-compatible sheet music editor in Rust.**

RuScore is a light score editor that opens and saves MuseScore files. It is an early alpha: keep a copy of any score that matters.

**[Download it](https://github.com/sivarajd/ruscore/releases)** for Windows, Linux or macOS, and tell what went wrong in the [issues](https://github.com/sivarajd/ruscore/issues).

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

- **Top Toolbar**: Home, New (`Ctrl+N`), Open (`Ctrl+O`), Save (`Ctrl+S`, asks before dropping anything from a MuseScore file), Save as (`Ctrl+Shift+S`), Export (`MusicXML`, `MIDI`, `LilyPond`), Undo/Redo (`Ctrl+Z` / `Ctrl+Y`), `+ Bar` (`Ctrl+B`), Zoom (`Ctrl+-` / `Ctrl+0` / `Ctrl++`), Palettes (`F9`), Properties (`F8`).
- **Note Input Toolbar**: `N` toggle, `INS`/`OVR` (`I`) Dorico-style Insert Mode with cross-bar reflow & auto-ties, durations `1`–`7` (`1`=64th, `2`=32nd, `3`=16th, `4`=8th, `5`=Quarter, `6`=Half, `7`=Whole), `.` dot, `0` insert rest, `-`/`=`/`+` flat/natural/sharp (again to clear; without one, notes follow the key signature), `T` tie, `Del`/`Ctrl+Del`, `V1`–`V4` voice switcher (`Ctrl+Alt+1–4`), `Hide Rests`, `Filter` (`F6`).
- **Selection**: `Click` single, `Ctrl+Click` list toggle, `Shift+Click` / `Shift+Drag` / `Shift+Left/Right` range & rectangular marquee, `Alt+Up`/`Down` staff above / below, `Ctrl+A` select all, `F6` Selection Filter (notes, rests, dynamics, articulations, ties, voices 1–4).
- **Pitch & Editing**: `A–G` enter the pitch nearest to the note before (the first note: to the middle of the staff), `Up`/`Down` ±1 semitone, `Ctrl+Up`/`Ctrl+Down` ±1 octave (with nothing to move: for the next typed note), `Shift+A–G` stack chord pitch, `Alt+1–8` stack diatonic interval, `J` cycle enharmonic spelling, `Ctrl+C`/`X`/`V` multi-note JSON clipboard (respects `F6` filter & `INS`/`OVR`), `Del` deletes current note, `Backspace` deletes previous note (`OVR`: rest, `INS`: reflow across bars), `Ctrl+Del`/`Ctrl+Backspace` force-removes slot(s).
- **Tablature**: Guitars, bass, and ukulele can be written as notation, tablature, or both (linked: editing one updates the other), with a choice of tunings and capo in the New Score wizard and Properties (`F8`). On a tab staff `0`–`24` types a fret on the current string (more strings build a chord), `Up`/`Down` picks the string, `Left`/`Right` moves on, `Shift+Up`/`Down` changes the fret, `Ctrl+Up`/`Down` moves the note to the next string at the same pitch, `Shift+1`–`7` sets the duration, `Shift+0` inserts a rest, and `Del` clears the string.
- **Bottom Transport**: Rewind (`Home`), Play/Stop (`Space`, starts from selected note), `Metronome` click toggle, live playhead/note highlight, `M:SS.cc / M:SS.cc`, speed multiplier (`0.5×–2.0×`), status messages, and mode badges.
- **MIDI keyboard** (Windows): plug one in and play in Note Input mode to enter notes of the chosen duration; keys held together make a chord, and pads enter drums. Outside Note Input mode the keys just sound. Settings picks the keyboard or turns it off.
- **Sounds**: every instrument and the drums play at once, with nothing to download. Settings takes a `.sf2` or `.sf3` SoundFont of your own instead.
- **Left Palettes (`F9`)**: Clefs, Time Signatures, Key Signatures, Tempo, Dynamics, Articulations.
- **Center Score Canvas**: White sheet on dark studio desk with click-to-select highlight and click-to-place in Note Input mode.
- **Right Properties (`F8`)**: Selected note editing (duration, dot, tie, articulation, dynamic, delete), score settings, and instrument/measure structure controls. **Change instrument...** gives a part another instrument in one step; its notes keep their sound.
- **Bottom Transport**: Rewind (`Home`), Play/Stop (`Space`), live `M:SS.cc` position/duration, speed multiplier (`0.5×–2.0×`), status messages, and mode badge.

## Build & Tests

```bash
cargo check --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build -p ruscore
```

On Ubuntu and Debian, install the sound and file dialog libraries first:

```bash
sudo apt install libasound2-dev libgtk-3-dev
```

`.github/workflows/ci.yml` runs these checks on Windows, Linux and macOS, and keeps the built programs for 14 days. `deny.toml` lists the dependency licenses RuScore accepts.

## Branches

Work goes to `dev`, where a push runs nothing on GitHub. When a batch is ready, a pull request from `dev` into `main` runs the checks on every system, so `main` always holds checked code. The checks can also be started by hand on any branch.

## Releases

`.github/workflows/release.yml` makes the downloads with the scripts in `packaging/`: an installer and a portable `.zip` for Windows, a `.deb` and a `.tar.gz` for Linux, and a `.dmg` for macOS. Each contains the licenses of everything RuScore uses. Pushing a tag on `main` such as `v0.2.0`, which must match the version in `Cargo.toml`, puts them in a draft release on GitHub. Starting the workflow by hand only builds them.

## License

RuScore is licensed under the [GNU General Public License, version 3](LICENSE). The bundled Leland fonts are under the [SIL Open Font License](crates/ruscore-ui/assets/fonts/Leland-LICENSE.txt). The built-in synthesizer, [orchestrion](crates/orchestrion), is under the [MIT License](crates/orchestrion/LICENSE); its sounds were measured from MuseScore General, under a [MIT license of its own](crates/orchestrion/data/MuseScore_General-LICENSE.txt).

## Dev Runner (bacon)

`bacon.toml` configures live rebuild/check jobs:

```bash
bacon run      # kills previous ruscore.exe, rebuilds, and restarts on save
bacon check    # live cargo check --workspace
bacon test     # live cargo test --workspace
bacon clippy   # live clippy (-D warnings)
```
