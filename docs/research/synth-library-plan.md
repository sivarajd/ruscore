# Plan: the synth as its own library

Status: milestones 1 and 2 are built. RuScore plays with `crates/orchestrion`. The sound research behind it is in [built-in-synth.md](built-in-synth.md).

## Summary

- Build the synth as a separate crate inside the RuScore workspace. It becomes RuScore's built-in sound and replaces the simple one.
- When it goes in, RuScore no longer downloads SoundFonts at all: not at the first Play, and not from Settings. People can still pick a SoundFont file of their own in Settings.
- Publish the crate for other apps only after RuScore has used it for a while.
- The synth goes into RuScore before the private test, so testers get it from the start. Milestones 1 and 2 therefore come first; publishing can wait.

## Decided

| Decision | Source |
|---|---|
| The synth copies MuseScore General | Your listening, round 3 |
| Choir, strings, tremolo strings and brass are played as sections | Your listening, round 4. Tremolo and brass are not yet confirmed by ear |
| No more work on glockenspiel, solo violin or organ | You, after round 5 |
| The SoundFont offer at the first Play and the "Download..." button in Settings both go. Picking a SoundFont file stays | You |
| We build our own synth, not rumpl or ferrosintesis | You, after listening to four scores with each |
| The private test starts after the synth is in RuScore | You, 24 December 2026 |

## The parts

| Part | What it holds | Who needs it |
|---|---|---|
| Synth crate | Plays notes into an audio buffer. Knows nothing about scores, files or sound cards | Every app |
| Sound data | One file for 128 instruments and the drums, built for the test copy: 6.8 MB, or 3.8 MB compressed (zlib) | Every app, built in by default |
| Fitting tool | Makes the data file from a SoundFont | Developers only, never shipped |

`ruscore-audio` keeps everything specific to RuScore: turning a score into notes, the mixer strips, the metronome click, seeking, and the choice between synth and SoundFont.

Names are left open. The crate should not be called after RuScore if others are to use it.

## The interface

A sketch, to be adjusted during milestone 1:

```rust
let bank = Bank::built_in();               // or Bank::from_bytes(data)
let mut synth = Synth::new(bank, 44_100);

synth.set_program(channel, Program::Melodic(48));   // or Program::Drums
synth.set_mix(channel, volume, pan);                // may change while playing
synth.note_on(channel, key, velocity);
synth.note_off(channel, key);
synth.pedal(channel, true);
synth.render(&mut left, &mut right);                // overwrites both
```

What RuScore needs from it, and the prototype does not have yet:

- **Any number of channels**, one per part. RuScore already allows more than MIDI's 16.
- **Volume and pan per channel**, changing smoothly during playback, as the mixer does today.
- **Note off as a live event.** The prototype is told each note's length in advance.
- **Sustain pedal.** `acorde_core` 3.3.1 marks a pedal press on a note (`PlaybackEvent::pedal`), but the release is only in its separate offline render events. RuScore has to work out pedal releases itself or use those events. This is the least certain piece.
- **Exact start times.** The prototype starts notes on a 64-sample grid (1.5 ms).
- **No memory allocation while playing.** The prototype allocates for every new note, which can cause clicks in a live app.
- **A limiter.** The loudest test passage peaked at 2.2 to 2.5 times full scale.
- **A limit on simultaneous notes**, dropping the quietest first, to protect slow computers.
- **Other sample rates than 44.1 kHz.** Not needed by RuScore, needed by others. Milestone 4.

Not planned: reading MIDI files, opening a sound card, MIDI controllers beyond those above, legato.

## What changes in RuScore

| Place | Change |
|---|---|
| `crates/ruscore-audio/src/timbre.rs` | The old built-in sounds go. The metronome click stays |
| `crates/ruscore-audio/src/lib.rs`, `PlaybackSource` | Drives the new synth. The SoundFont player stays as it is |
| `crates/ruscore-ui/src/soundfonts.rs` | Deleted, with its list of fonts and download code |
| `crates/ruscore-ui/src/app.rs` | The download dialog and the "Download..." button go |
| `crates/ruscore-ui/src/backend.rs` | `FontOffer`, the download functions and `soundfont_offered` go. `play_score_from` simply plays. The old line in `settings.ini` is ignored |
| `crates/ruscore-ui/Cargo.toml` | `ureq` and `sha2` go, as only the downloads use them |
| `crates/ruscore-ui/assets/soundfonts/` | The GeneralUser GS licence goes. The MuseScore General one moves to the synth crate, for the sound data |
| `README.md`, the Sounds line | Describes the built-in synth first, and any `.sf2` or `.sf3` file as an option. The sentence about downloaded SoundFonts' licences goes |
| Third-party notices | Add the MuseScore General MIT notice for the sound data |

- **Settings keep** the SoundFont path, the file picker and "Clear".
- **RuScore's own code then makes no network connections**, since the font download is its only one.
- **People who already chose a SoundFont** keep it, including a font RuScore downloaded, because the setting still points to the file. Everyone else gets the new synth.
- **A missing or damaged SoundFont** still falls back to the built-in sound.
- **The fourth SoundFont** (branch `claude/agitated-lamarr-45c8e6`) is pull request sivarajd/ruscore#2, which you are merging yourself. Its download goes with the others when the synth goes in.
- **Keep the GitHub release `soundfonts-1`** for as long as people use versions that download from it.
- **App size** grows by about the size of the sound data.

## Test copy

A throwaway copy of RuScore already plays with the new synth: `.local/synth-research/ruscore-new-synth.exe`, source in `ruscore-synth` beside it (both ignored by Git). It has a limiter, the mixer, previews and the full data file. It has no pedal, starts notes on the 1.5 ms grid, and allocates memory per note. Measured: every note compared was within 0.01 dB of the experiment, and 60 notes at once used 29% of one core with the limiter and mixer.

Your test, 24 December 2026, with a single instrument:

- It sounds good overall.
- About 2% CPU, and 120 MB of memory at the start, falling to about 30 MB.
- **To improve later:** some voices, such as Bird Tweet (General MIDI 124). The full list is still to be made.
- **Still to test:** a large orchestral piece with many instruments.

The test also found a fault in RuScore itself, not in the synth: it stayed on the sound device it started with, and froze on the second Play after headphones were unplugged. Both the test copy and RuScore now have a fix (`output.rs` and `follow_device` in `crates/ruscore-audio`), not yet tried with real headphones.

## Milestones

Each one ends in something you can check, and work can stop after any of them.

1. **The crate plays.** Synth crate with the interface above, limiter, note limit and live note off, plus the complete data file.
   *Check:* the round 3 to 5 pieces sound the same as the prototype. *Stop if* the compressed data goes well over 4 MB or it sounds worse.
2. **It is RuScore's built-in sound.** Mixer, seeking, previews and pedal work, and the SoundFont downloads are gone.
   *Check:* you listen in the app; all workspace checks pass; it plays without gaps on the slowest computer you can find.
3. **It settles.** RuScore ships with it. Fix what users report and let the interface change freely.
4. **Publish, if still worthwhile.** Documentation, examples, other sample rates, a name, and a first 0.1 version on crates.io.

Speed today, on this computer: 60 notes at once use about 25% of one core, and NUCLEUS, one of your real scores, 2.6%. That was with a release build. Development builds will be slower and need a check in milestone 1.

## Is there room for it?

Two crates on crates.io already play General MIDI without a SoundFont. Your four scores are recorded with both, next to ours and MuseScore General, in `.local/synth-research/round6-other-libraries` (ignored by Git). You compared them and chose ours.

| | Approach | Size | Licence |
|---|---|---|---|
| [rumpl](https://crates.io/crates/rumpl) 0.4.0 | Everything calculated. Its own description says to expect "a chiptune / analog-synth aesthetic" | 0.2 MB package | ISC |
| [ferrosintesis](https://docs.rs/ferrosintesis/latest/ferrosintesis/) 0.21.61 | Calculated sounds with recorded note starts. A smaller build leaves the recordings out | About 51.5 MiB of recordings by default | MIT or Apache-2.0, recordings licensed separately |
| Ours | Data measured from a SoundFont, no recordings | 6.8 MB, or 3.8 MB compressed | MIT |

Ours would sit between them: close to a real SoundFont at a small size. Both others are recent and support far more MIDI features.

Measured on this computer, with four scores rendering at once. Seconds of work for each score:

| | NUCLEUS | Judas | Parting Glass | Simple Gifts |
|---|---|---|---|---|
| Ours | 2.7 | 4.8 | 1.4 | 2.4 |
| rumpl | 2.7 | 5.3 | 1.8 | 4.2 |
| ferrosintesis | 3.3 | 11.8 | 2.7 | 7.1 |
| MuseScore General | 1.5 | 1.9 | 1.1 | 1.0 |

`ferrosintesis` packages with recordings came to a 43 MB download. Judas sounds the same with and without them, as its choir uses none.

## Licences

This is not legal advice.

- **Code.** RuScore is GPL-3.0-only, and a GPL library would shut out many apps. You chose MIT, which can be used inside a GPL-3.0 program.
- **Reverb.** The prototype used `oxisynth-reverb`, which is LGPL-2.1. The library has its own instead.
- **Sound data.** It is made from MuseScore General, so its MIT notice travels with it. Nothing fitted from GeneralUser GS goes in.
- **SoundFont support** keeps `oxisynth` in RuScore. The synth crate does not depend on it.

crates.io accepts packages up to [10 MB](https://doc.rust-lang.org/cargo/reference/publishing.html), so code and data could fit in one package.

## Milestone 1, as built

- **Name:** `orchestrion`, a working name that was free on crates.io on 24 December 2026.
- **Licence:** MIT. It has no dependencies and no code from other libraries. The sound data carries the MuseScore General notice.
- **Reverb:** our own, a standard feedback delay network. It was matched to the old one by measuring that one's sound, without reading its code.
- **Same sound:** 387 single notes were compared with the prototype, without reverb. Until the key is released, all but tremolo strings differ by less than a hundredth of the note's level (-40 dB). Tremolo strings differ more (-20 dB), because their strokes now begin about 3 ms earlier. After release the difference is at most -25 dB, as live notes start to fade at a slightly different moment. Your four scores are within 0.6 dB in loudness.
- **Speed on this computer:** 60 notes at once take 1 to 3 ms of every 10. Starting 60 string notes at the same moment takes about 1.8 ms.
- **Exact timing,** live note ends, sustain pedal, 128 notes at once at most, no memory allocated while playing. Tests cover each of these.
- **Fixed at 44.1 kHz.** Other rates are milestone 4.

Recordings of the four scores, prototype against library, are in `.local/synth-research/round7-library`.

## Milestone 2, as built

- RuScore plays scores and note previews with the library, in `crates/ruscore-audio/src/builtin.rs`. The old simple sounds are gone; the metronome click stayed.
- Both SoundFont downloads are gone, with the code and packages only they needed. A SoundFont file of your own still works.
- The third-party notices include the MuseScore General license.
- The four scores played through RuScore's own code match the approved library recordings; the difference is only rounding.
- **Sustain pedal (added after milestone 2).** Notes ring until the pedal goes up, on every staff of the part, with the built-in synth and with a SoundFont. `ruscore_core::pedal` takes the press and release times from `acorde_core`'s offline render events and lengthens the notes, so neither player needs pedal messages. A line drawn from note to note lasts to the end of its last note. A pedal that never goes up is ignored. Pedalling stored in MIDI files (controller 64) counts too. Half-pedalling is not handled.
- **Volume, expression and pitch bend (added with the MIDI import).** `Synth::set_expression` and `Synth::set_bend` change notes while they sound. `ruscore_core::moves` reads them from MIDI controllers 7 and 11 and from pitch bends, with the bend range the file sets.
- Tried by the user in a test copy, which works well.
