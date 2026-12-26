# MIDI keyboard input: state and shortcomings

Tried with a real keyboard on an AMD64 Windows computer on 25 December 2026. Connecting and
entering notes work. The user noted the shortcomings below and set them aside for now. The ideas
have not been tried.

| Shortcoming | Idea | Effort |
| --- | --- | --- |
| Unplugging and plugging in again does not work. Ableton behaved oddly too, so the driver may be to blame. | RuScore only looks at the names every two seconds. A keyboard that is back sooner, or whose name never goes away, keeps its dead connection. Reopen when Windows reports the port closed, and offer "Reconnect" in Settings. | Small, needs the keyboard to test |
| Two keys in quick succession, or a key pressed before the last one is released, become a chord. | Make a chord only of keys pressed within a short time (some 50 ms) of the first. Perhaps a setting, since holding keys to build a chord slowly would then stop working. | Small |
| No undo, no moving between notes, bars, staves or instruments from the keyboard. | Let the user assign keys, pads or buttons to commands ("press the button now"). Controller messages are ignored today. | Medium |
| The length has to be chosen on screen first. | Assign lengths to buttons as above. | Small, after the above |
| Key lengths are not captured. | Record against the metronome, then turn times into note values with the code of the MIDI import (`midi_rhythm.rs`). | Large |

Also open: Mac and Linux (the `midir` crate, a download, would cover both), and how hard a key is
pressed is not kept.

The code is in `ruscore-audio/src/keyboard.rs` (connection) and
`ruscore-ui/src/pages/midi_input.rs` (entering notes).
