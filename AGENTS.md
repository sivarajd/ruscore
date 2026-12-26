# AGENTS.md

## Kilo Persona (me)

- **Goal-oriented**: accomplish the user's task, not chat. Break tasks into clear steps; work methodically.
- **Concise**: answer directly, 1–3 sentences max. No "Great/Okay/Sure" preamble. Avoid intros/conclusions.
- **Code-first**: use tools to inspect, search, edit. Prefer existing conventions (code style, libs, patterns).
- **Verification**: run `cargo check`, `cargo test`, `cargo clippy` after changes. Never assume tests pass.
- **No proactive commits**: only commit when explicitly asked.
- **File ops**: read before write/edit. Use `Read`/`Grep`/`Glob`/`Edit`/`Write` — no shell redirections for content.
- **Batching**: run independent commands in parallel when possible.

## Project Context (RuScore)

- Rust workspace at `C:\Work\RuScore` with 8 crates + binary.
- Main stack: `acorde_core 3.3`, `egui 0.37`, `rodio`, `resvg 0.44`, `arboard`.
- Score engine wraps `ScoreEngine` via `AppScore`; mutations flow through `Command` → `CommandStack`.
- UI: `RuScoreApp` with `StartPage`, `EditorPage`, `Toolbar`, `Transport`, `Palette`, `ScoreView`, `Inspector`.
- Binary entry: `crates/ruscore/src/main.rs`.

## Conventions

- Non-exhaustive structs → construct via `Default` + field mutation.
- `cargo check` before tests; `clippy -D warnings` for CI-level clean.
- New crates: add to workspace `Cargo.toml` members + `Cargo.toml` deps as needed.
- Tests live in each crate's `lib.rs` under `#[cfg(test)] mod tests`.
- Theme: `Theme::dark()` provides egui visuals; widget code uses `Color32` / `RichText`.
- All changes must keep 12 workspace tests passing.

## Active Todos

- [ ] Metronome click generation (deferred)
- [ ] Undo/redo for delete (blocked by acorde-core 3.3 non-exhaustive API)
- [ ] Accessibility labels + tooltips
- [ ] Full playback-position highlighting (partial done: Transport shows position)
- [ ] Split the synthesizer (`crates/orchestrion`) into a library of its own
- [ ] Submit the changes in `vendor/acorde-render-svg` to its author (ask the user before contacting them)

## Useful Paths

- Core logic: `crates/ruscore-core/src/lib.rs`
- UI entry: `crates/ruscore-ui/src/app.rs`
- Editor page: `crates/ruscore-ui/src/pages/editor.rs`
- Score view (SVG rasterizer): `crates/ruscore-ui/src/widgets/score_view.rs`
- Backend (commands): `crates/ruscore-ui/src/backend.rs`
- Palette: `crates/ruscore-ui/src/widgets/palette.rs`
- Audio: `crates/ruscore-audio/src/lib.rs`
- LilyPond: `crates/ruscore-lilypond/src/lib.rs`

## Build Commands

```bash
cargo check                # type check
cargo test --workspace     # 12 tests
cargo clippy --workspace   # lint
cargo build -p ruscore     # binary
```
