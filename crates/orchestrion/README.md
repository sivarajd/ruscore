# orchestrion

A small General MIDI synthesizer in Rust that needs no SoundFont. It plays all 128 instruments and
the drums from 7 MB of sound data, and has no dependencies.

```rust
use orchestrion::{Bank, Program, Synth};

let mut synth = Synth::new(Bank::built_in(), 2);
synth.set_program(0, Program::Melodic(48));
synth.note_on(0, 60, 90);
let (mut left, mut right) = ([0.0; 512], [0.0; 512]);
synth.render(&mut left, &mut right);
synth.note_off(0, 60);
```

- Notes start and end exactly at the frame where `render` was last left.
- After `Synth::new`, nothing allocates memory, locks or waits, so it can run on an audio thread.
- Strings, choirs and brass sections are played by a group of players, each slightly different.
- Output is stereo at 44,100 Hz and passes a limiter, so it does not distort.

It is not a complete MIDI device: there is no pitch bend, no controllers besides volume, pan and
sustain pedal, and it does not read MIDI files.

## Where the sounds come from

The sound data was measured from MuseScore General, a SoundFont under the MIT license. It holds
levels and pitches over time and no recordings. Its notice, in `data/MuseScore_General-LICENSE.txt`,
must go with every copy of the data.

## License

MIT, see `LICENSE`.
