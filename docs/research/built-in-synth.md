# A better built-in synth: is it worth building?

Research note, 24 December 2026. No app code was changed.

Each claim is marked where it matters: **measured** (I ran it), **read** (source linked) or **estimate** (my judgement). I cannot hear. Every statement about sound here comes from numbers or sources, and only listening can confirm it.

## Update after round 1

You listened, found the prototype almost on par with GeneralUser GS, and decided two things:

- **Compressed GeneralUser GS** becomes a fourth download option, not a bundled font.
- **The advanced synth goes ahead for its own sake.** [Section 7](#7-round-2-the-second-prototype), [section 8](#8-round-3-airy-sound-and-wind-noise), [section 9](#9-round-4-choir-and-strings-as-sections) and [section 10](#10-round-5-larger-sections-tremolo-and-brass) follow that work.

Sections 1 to 6 are the original report. Where they argue against building the synth, your decision replaces them.

## Summary (round 1)

**Recommendation: don't build a synth to match the SoundFonts. Bundle a compressed SoundFont instead.**

- **The built-in synth is far from both fonts.** On a scale where the two fonts differ from each other by about 6.5 dB, it differs from them by about 13 dB (measured).
- **A much better synth is possible.** A throwaway prototype, fitted to recorded notes, came within 4.5 to 4.8 dB of the font it copied, on notes it had not seen. That is closer than the two fonts are to each other.
- **A small font beats it at almost no cost.** All 128 General MIDI sounds of GeneralUser GS plus its main drum kit pack into **9.0 MB**, and differ from the original by only 0.3 dB (measured). RuScore's existing player already plays the file.
- **The synth's only real advantage is size.** It would need about 1 to 3 MB instead of 4.6 to 9 MB. In return you would take on a long tuning job, ending in something that at best imitates the font.
- **It doesn't avoid the licence question either.** A synth fitted to a font's samples raises much the same questions as shipping the samples.

The price is the download, which grows from about 8–9 MB to about 17–18 MB with all 128 sounds, or about 14–15 MB with a set of 42 common instruments. The main risk is that the author of GeneralUser GS says he cannot be sure where every sample came from.

**First step:** listen to the blind files below. If the small font sounds as good as the full one, the question is mostly settled.

## Listen first

Everything is in a git-ignored folder:
`.local\synth-research\`

It lives inside this worktree, so copy it elsewhere before removing the worktree.

| What | Where |
|---|---|
| Blind test, 4 scores × 5 versions, 25 s each | `…\synth-research\blind\SimpleGifts-A.wav` to `-E.wav`, and the same for `PartingGlass`, `NUCLEUS`, `judas` |
| Answers | `…\synth-research\blind\KEY - open last.txt` |
| One phrase per instrument, five versions in a row | `…\synth-research\instrument-piano.wav`, `instrument-violin.wav`, `instrument-trumpet.wav` and 11 more |
| Small fonts to load in RuScore's Settings | `…\synth-research\fonts\GeneralUser-GS-small.sf3` (9.0 MB), `GeneralUser-GS-43-sounds.sf3` (4.6 MB, 42 instruments and a kit), `MuseScore-General-small.sf3` (18.9 MB, 42 instruments and a kit) |
| Experiment code and raw results | `…\synth-research\lab\`, and the `.txt` files beside it |

The order in every `instrument-*.wav` is: built-in, fitted prototype, small font, GeneralUser GS, MuseScore General. Loudness is matched by average level. None of the listening files contains drums, and the prototype has none.

## 1. Where we are

The synth is `crates/ruscore-audio/src/timbre.rs`, mixed by `PlaybackSource` in `lib.rs`. Each note adds 3 to 8 sine waves at fixed strengths and shapes the total with one loudness curve. There are 11 recipes for 128 programs.

| Sound family | GM programs (counted from 0) |
|---|---|
| Mallet | 8–15, 47, 108, 112–119 |
| Organ | 16–23 |
| Guitar | 24–31, 45, 46, 104–107 |
| Bass | 32–39 |
| Strings | 40–44, 48–51, 110 |
| Voice | 52–54, 85, 91 |
| Brass | 55–63 |
| Clarinet | 71 |
| Reed | 64–70, 109, 111 |
| Flute | 72–79 |
| Plucked (everything else) | piano, electric pianos, harpsichord, accordion-like leads, pads, effects |

So a piano, a harpsichord and a synth pad are the same sound, and so are a trumpet and a tuba. Organ includes accordion and harmonica (21–23).

Drums cover keys 35–53, 55, 57 and 59. Every other key, including tambourine, cowbell, congas and triangle, is one generic thud.

| Feature | Built-in synth |
|---|---|
| Loudness curve | Attack, decay and sustain, per family |
| Release | 15–60 ms, and it happens *inside* the written length, so every note ends early and dry |
| Velocity | Loudness only; the tone never gets brighter |
| Tone across the range | Identical harmonic recipe at every pitch |
| Tone over time | Fixed; all harmonics fade together |
| Attack noise (hammer, bow, breath) | None |
| Vibrato, ensemble movement | None |
| Stereo | Mixer pan only |
| Reverb | None; the SoundFont player has reverb and chorus on |
| Very high notes | Harmonics above the audible limit are not removed, so they can fold back as false tones |

## 2. What parity means

### How I measured

I rendered two-second notes through copies of the app's two playback paths. There were 14 pitched instruments at 3 pitches and 3 velocities, and 8 drums. Reverb was off, so only the instruments were compared.

"Distance" is the average difference in dB between two sounds after matching loudness, across 64 pitch bands spaced as the ear hears them, frame by frame. Lower is closer. These reference points give it meaning:

| Comparison (measured) | Distance |
|---|---|
| MuseScore General, plain against compressed | 0.1–0.6 |
| GeneralUser GS, plain against my 9.0 MB version | 0.3 |
| Two different good fonts | 6.5 average (5.6–8.9; cello is the same recording in both) |
| Built-in against either font | 13 average (9–18) |

### Results by instrument

| Instrument | Built-in to GeneralUser | Built-in to MuseScore | Font to font | Prototype, unseen note |
|---|---|---|---|---|
| Piano | 18.4 | 16.2 | 8.2 | 4.9 |
| Acoustic guitar | 14.5 | 13.6 | 8.8 | 6.0 |
| Church organ | 13.9 | 12.2 | 8.1 | 5.9 |
| Violin | 13.8 | 14.5 | 6.0 | 6.2 |
| Strings | 13.6 | 12.8 | 5.8 | 3.4 |
| Trumpet | 12.3 | 13.8 | 5.6 | 4.2 |
| Horn | 9.9 | 10.7 | 8.3 | 3.8 |
| Flute | 9.6 | 10.8 | 5.6 | 4.8 |
| Clarinet | 12.2 | 13.7 | 5.7 | 5.8 |
| Oboe | 10.7 | 9.6 | 6.1 | 3.8 |
| Choir | 15.8 | 15.8 | 5.7 | 5.4 |
| Cello | 11.6 | 11.6 | 0.1 | 4.4 |
| Bass guitar | 12.7 | 15.6 | 8.5 | 2.2 |
| Vibraphone | 9.4 | 9.9 | 8.9 | 2.9 |
| Drums, 8 sounds | 9.8–25.6 | 10.1–25.5 | 4.5–14.0 | not modelled |

"Unseen note" means the prototype blended its neighbours three semitones away, at other velocities, without using the note itself. The figure is its distance to GeneralUser GS. The test is somewhat easy, because a font often stretches one recording over several neighbouring notes.

### What is wrong, in numbers

| | Built-in | The two fonts |
|---|---|---|
| Soft to loud (velocity 45 to 115) | 8 dB, tone unchanged | 10–16 dB; piano, trumpet, clarinet and guitar get brighter |
| Time to fade 30 dB after a note ends | 1–4 ms | 60–600 ms |
| Trumpet brightness, G4 | 910 Hz | about 1,480 Hz |
| Violin pitch movement | 0 | 6–18 cents |
| Violin time to full level | about 50 ms | 250–325 ms |
| Hi-hat brightness | about 15,700 Hz (hiss) | 8,700–11,300 Hz |
| Crash, time to fade 30 dB | 0.9 s | 2.2–2.4 s |

### Which ingredient matters most

I rebuilt each font note with a model and added one feature at a time (average of 14 instruments, measured).

| Model | Distance to GeneralUser | Distance to MuseScore |
|---|---|---|
| Built-in today | 12.8 | 13.0 |
| Right harmonic strengths for that note, fixed over time | 4.5 | 4.0 |
| Each harmonic with its own curve | 3.0 | 2.8 |
| Plus noise | 2.6 | 2.7 |
| Full detail, every 3 ms | 1.7 | 1.8 |
| Blended from neighbouring notes (realistic use) | 4.5 | 4.8 |

Most of the measured gain comes from correct harmonics per pitch.

### What the numbers cannot tell

- They compare averages. A click, a buzzing loop or a dull attack is short and hardly moves the figure, yet the ear notices at once.
- They reward imitation of one font. A different but beautiful piano would score badly.
- They ignore phrasing. A row of identical notes sounds mechanical whatever the distance.
- Common spectral measures have known blind spots. One study found many have a [poor sense of pitch direction](https://arxiv.org/abs/2012.04572) (read).

### How to judge progress

1. **Numbers as a filter.** Reject any change that raises distance, and check velocity, attack and release against the table above.
2. **Blind rating.** Four real scores, five versions, random letters, 1 to 5 each. The files are ready.
3. **Blind pairs.** For "can I hear a difference?", do 16 random trials. 12 or more right happens by luck about 4% of the time.
4. **Your testers.** Ask the five musicians one question: "Would you leave this sound on?"

**Proposed definition of good enough:** your average rating is within half a point of GeneralUser GS, and no instrument rates below 3.

### A side finding on the "tinny" sf3 brass

I found no spectral reason for it. Across all eight brass programs, the compressed MuseScore font is within 0.8 dB of the plain one. It is about 1 dB quieter throughout, and quieter often comes across as thinner (estimate). Your earlier `brass-A`/`brass-B` test files, which are already level-matched, differ by just 0.15 dB. If you picked B out reliably there, trust your ears, and use higher quality or plain samples for brass.

## 3. The options

Effort is about how many listen-and-fix rounds you would need, since your ears are the bottleneck, not the code:

- **Small:** one or two rounds
- **Medium:** perhaps 5 to 10 rounds
- **Large:** dozens of rounds, with no clear end

Quality, effort and risk are estimates unless marked. CPU and size are measured where a figure is given for the font, the current synth or the additive model.

| Option | Expected quality | Effort | CPU | Added download | Main risk |
|---|---|---|---|---|---|
| **Small SoundFont** | Same as GeneralUser GS (0.3 dB, measured) | Small | 7% of a core at 60 notes | 4.6–9 MB | Sample origins; bigger download |
| Improve the present synth | Fair winds, organ, mallets; poor piano, guitar, strings | Small to medium | Now 19%; fixable | Under 0.1 MB | Still clearly synthetic |
| Additive, fitted to recordings | Good winds, brass, organ, mallets, bass; fair piano, strings; weak drums | Medium to large | About 4% at 60 notes, without noise | About 1–3 MB | Lifeless sustained notes, soft attacks |
| FM or wavetable | Good electric piano, bells, organ; fair brass; poor solo strings | Medium | Very low | Under 1 MB | A dated, "sound card" character |
| Physical modelling | Very good plucked strings and mallets when tuned; hard for winds and bowed strings | Large, per instrument | Low to medium | Almost nothing | Each instrument is its own project |
| Recorded attack, synthetic rest | Better piano, guitar, drums than pure additive | Large | Low | About 2–4 MB | Audible join; needs samples anyway |
| Neural (DDSP and similar) | Can be very good for solo violin, winds, brass | Large | Too high for full scores | Several MB plus a runtime | Data, training, polyphony |
| Reuse an engine | Depends on the sounds supplied | Medium | Varies | Varies | Engines don't come with good orchestral sounds |

### Small SoundFont: the baseline to beat

Measured with GeneralUser GS, packed as Ogg Vorbis (`.sf3`):

| Contents | Quality | Size | Distance to original | Load time here |
|---|---|---|---|---|
| Original `.sf2` | – | 32.3 MB | – | 0.04 s (GM set alone) |
| All 287 sounds and kits | 0.8 | 10.0 MB | 0.34 | 1.0 s |
| **128 GM sounds, one kit** | **0.8** | **9.0 MB** | **0.34** | **0.9 s** |
| 128 GM sounds, one kit | 0.4 | 6.6 MB | 0.70 | 0.8 s |
| 42 instruments, one kit | 0.8 | 6.3 MB | 0.34 | 0.6 s |
| 42 instruments, one kit | 0.4 | 4.6 MB | 0.70 | 0.6 s |

- I checked all 128 sounds of the 9.0 MB file at two pitches. The worst differs by 1.4 dB.
- The author of GeneralUser GS himself [recommends this conversion](https://github.com/mrbumpy409/GeneralUser-GS/blob/main/documentation/README.md) at quality 0.8 with a 1 dB cut, to protect short loops, and calls the result nearly indistinguishable (read). I followed those settings for 0.8.
- The app plays only the standard kit today, so dropping the others loses nothing.
- The 42 are RuScore's own instrument list plus a few common extras. With that file, a score using a missing instrument gets a different sound. It would need a substitution table, so all 128 is safer.
- The same 42 instruments from MuseScore General take 18.9 MB at quality 0.4. Its piano alone is about 9.7 MB, so a lighter piano would halve it (estimate).

### Improving the present synth

Three cheap fixes stand out: harmonic strengths per pitch range, release after the note ends, and a wider velocity range that also brightens. Reverb would help too, and `oxisynth` already brings one in. This gives a tolerable fallback, not parity.

### Additive, fitted to recordings

This is the best of the pure synths, and what my prototype does. Each stored note needs about 830 bytes. At 26 stored notes, that is about 21 KB per instrument, or 2.8 MB for all 128 before compression. The published method, [spectral modelling synthesis](https://repositori.upf.edu/items/544323f8-f0d0-4ee6-8824-8a9bac100502), splits a sound into sine waves plus filtered noise in the same way (read).

Still unsolved in the prototype: natural long notes, crisp attacks, drums, note-to-note variation and legato.

### Physical modelling

It can be superb. [Pianoteq](https://www.modartt.com/pianoteq_features) models pianos and other instruments in about 50 MB with no samples (read), but a [2026 review](https://www.soundonsound.com/reviews/modartt-pianoteq-9) puts it at 20 years of development by a specialist company. My quick plucked-string model scored 10–18 dB against the guitars, about the same as today's synth. That was one short attempt, so it shows only that this doesn't come free.

### Neural

- [MIDI-DDSP](https://arxiv.org/abs/2112.09312) reports realistic results for violin, and its [release](https://github.com/magenta/midi-ddsp) covers 13 orchestral instruments, one line at a time (read). There is no piano, guitar or drums.
- [Neural Waveshaping](https://arxiv.org/abs/2107.05050) needs only 260,000 parameters and runs in real time on a CPU (read). That is for one voice, and a score needs dozens.
- MIDI-DDSP's authors say [their training recordings](https://midi-ddsp.github.io) are by students, and that the intonation problems carry over (read).

### Existing engines and crates

| Project | Licence (read) | Use here |
|---|---|---|
| [STK](https://github.com/thestk/stk) | MIT-style | Classic physical models in C++; good reference to port from |
| [fundsp](https://docs.rs/crate/fundsp/latest) | MIT or Apache-2.0 | Building blocks in Rust, no ready instruments |
| [sfizz](https://github.com/sfztools/sfizz) | BSD 2-clause | Plays SFZ samples; still needs a sample set |
| [FluidSynth](https://github.com/FluidSynth/fluidsynth) | LGPL 2.1 | Same job as `oxisynth`, but a C dependency |
| [ZynAddSubFX](https://github.com/ZynAddSubFX/zynaddsubfx) | GPL v2 text; check whether "or later" applies | Strong pads and organs, not orchestral realism |

None of these solves the actual problem, which is good orchestral sounds.

## 4. Licences

This is not legal advice.

| Source | What it says (read) | Shipping samples | Deriving tables or models |
|---|---|---|---|
| [GeneralUser GS 2.0.3](https://github.com/mrbumpy409/GeneralUser-GS/blob/main/documentation/LICENSE.txt) | Free to use in software projects and to modify. The author "cannot be 100% sure" of every sample's origin | Appears allowed | Not mentioned; "modify" probably covers it |
| [MuseScore General](https://src.fedoraproject.org/rpms/mscore/blob/f36/f/MuseScore_General_License.md) | MIT. Its notices must be in any derivative work | Allowed, with notices | Allowed, with notices |
| [Iowa instrument samples](https://theremin.music.uiowa.edu/MIS.html) | Usable for any project, without restrictions | Allowed | Allowed |
| [VSCO 2 Community Edition](https://github.com/sgossner/VSCO-2-CE) | CC0, public domain | Allowed | Allowed |

- **GPL fit.** The FSF lists the MIT (Expat) licence as [compatible with the GPL](https://www.gnu.org/licenses/license-list.html). GeneralUser GS uses its own wording, which I did not find on that list.
- **Separate file or built in?** The GPL allows [separate works shipped together](https://www.gnu.org/licenses/gpl-faq.html#MereAggregation). Keep the font as its own file with its own licence, not compiled into the program. Whether a font counts as separate is my reading, not a ruling.
- **Measurements against recordings.** US law lets you make [an independent recording that imitates](https://www.law.cornell.edu/uscode/text/17/114) another. That suggests a synth tuned to resemble a sound is safer than one storing pieces of it, but the law does not address fitted parameters or trained models.
- **Europe is stricter on samples.** The EU court held that even a very short sample can infringe, unless it is [changed beyond recognition by ear](https://www.twobirds.com/en/insights/2019/global/copyright-infringement-by-sampling) (secondary source; I could not open the judgment).
- **If the origin of a sample is bad, fitting does not clearly cure it.** The clean route for any fitted synth is Iowa or VSCO 2 recordings.

You already redistribute GeneralUser GS from your GitHub release, so bundling extends an existing risk instead of creating a new one.

## 5. The hard parts

**Realistic to do well (estimate):** organ, clarinet, oboe, flute, horn, vibraphone, marimba, glockenspiel, bass guitar, electric piano. Their tone is steady or fades simply.

**Hard:**

- **Piano:** everyone knows its sound. It has hammer noise, slightly stretched harmonics, beating strings and a different tone at every velocity.
- **Solo violin and cello:** the life is in bow noise, vibrato and note connections.
- **String sections and choir:** many players drifting apart. A fitted model averages that away into an organ.
- **Acoustic guitar:** the pluck and body resonance matter more than the sustained tone.
- **Cymbals, hi-hat, snare:** dense, noisy and changing. Short recordings are cheap and better.

**CPU, measured on this 8-core arm64 PC, release build, one core:**

| Music | Built-in | GeneralUser GS | MuseScore General |
|---|---|---|---|
| Your four scores (2–7 notes at once) | 0.7–1.3% | 0.3–1.4% | 0.3–1.4% |
| Made-up orchestral tutti (60 notes at once) | **19.4%** | 7.3% | 6.6% |

The present synth is the *most* expensive under load, because it computes a separate high-precision sine for every harmonic of every sample. On a PC three to five times slower (estimate), a dense tutti could take most of a core. A well-written additive kernel took 3.8% for 60 notes of 40 harmonics, before noise and envelopes.

**Testing.** Numbers can run in CI: distance to stored references, level, release time, no clicks, CPU budget. They catch breakage, not ugliness. Every change to a synth needs a listening round, which a font does not.

**Maintenance.** A synth means owning 40 to 128 instruments, and each "the oboe sounds odd" report. A font means owning a build script, a licence file and the occasional update.

## 6. Recommendation

| Stage | Work | Effort | Stop if |
|---|---|---|---|
| **0. Listen** | Rate the blind files, then load `GeneralUser-GS-small.sf3` in Settings and play your own scores | None for the code | The small font clearly loses to the full one: try quality 1.0 or plain samples for the bad instruments |
| **1. Smaller offer** | Offer GeneralUser GS as a 10 MB `.sf3` instead of 32 MB | Small | – |
| **2. Bundle it** | Ship the 9.0 MB font as a separate file; use it when nothing else is chosen. The first-Play question can go; bigger fonts stay in Settings | Small | You decide the licence doubt or the extra size is unacceptable |
| **3. Tidy the fallback** | Keep the synth for a missing or damaged font, and fix only release and velocity | Small | Good enough to recognise the tune |
| **4. Optional synth hobby** | Fit clarinet, trumpet and piano to Iowa or VSCO 2 recordings, then a blind test | Medium | See below |

None of this needs to delay the private test. Stage 0 can happen now. Stages 1 and 2 can wait until after it, or go in before it if you want testers to judge the sound they will actually get.

**The experiment that proves or kills the synth idea.** Most of it is done: compare the "fitted" versions in the blind files with the small font.

- If you rate the fitted version **more than one point below** the small font, drop the synth idea.
- If it is within one point, try stage 4 with three instruments. Stop if piano stays below 3 out of 5 after five rounds.
- Drop it in any case if bundling 9 MB is acceptable to you. A synth would then save megabytes nobody is asking for.

**When a synth would be the right call:** if you need the whole download under about 10 MB, if you decide against GeneralUser GS and cannot find a clean small font, or if you simply want to build one. The last is a fine reason, but it is a hobby project beside RuScore, not a step towards the beta.

### More reference fonts

I downloaded none, and none is needed for this decision. For a licence-clean alternative later, these would help. Ask before fetching:

| Source | Size | Licence |
|---|---|---|
| [FluidR3Mono GM `.sf3`](https://people.debian.org/~tg/sf/) | 23 MB | MIT |
| [VSCO 2 Community Edition](https://github.com/sgossner/VSCO-2-CE) | Not listed on its page; expect a large download | CC0 |
| [Iowa instrument samples](https://theremin.music.uiowa.edu/MIS.html) | Per instrument; not checked | Unrestricted |

## Decision asked in round 1 (answered above)

**May RuScore's download grow by about 9 MB to include GeneralUser GS, accepting the author's uncertainty about where some samples came from?**

- **Yes:** do stages 1 to 3 and drop the synth.
- **Size is the problem:** use the 4.6 MB font with a substitution table.
- **Licence is the problem:** use MuseScore General (MIT) with a lighter piano, about 9 to 10 MB (estimate).
- **Neither is acceptable:** the fitted synth, stage 4, becomes worth trying.

## 7. Round 2: the second prototype

The first prototype rendered notes offline, borrowed recorded drums and covered 14 instruments. The second is a real streaming engine that builds the sound block by block on one thread, as the app would.

### What changed

- **All 128 sounds and 61 drums** are modelled, with no recordings inside.
- **Bells, mallets, timpani and drums** use their true, uneven overtones instead of a harmonic series.
- **Attacks** are analysed more sharply.
- **Notes up to 3.8 s** are fitted directly, instead of 2 s. Longer notes loop or keep fading.
- **Swells and tremolo** are one shared curve per note. Sections, choir and organ also let each overtone drift.
- **Stereo width** follows the font.

### Results (measured)

| | Result |
|---|---|
| Data for 128 sounds and 61 drums | 4.1 MB plain; 2.4 MB with ordinary zip compression; 1.9 MB with LZMA |
| Average distance to MuseScore General, one unseen note per sound | **New synth 5.2**; GeneralUser GS 8.7; current synth 15.2 |
| Sounds closer to MuseScore General than GeneralUser GS is | 106 of 128 |
| Drums, 61 keys, distance to MuseScore General | New synth 4.2; current synth 16.6 |
| CPU, orchestral tutti (60 notes at once) | 19% of a core, the same as the current synth |
| CPU, NUCLEUS | 1.8% of a core |
| Start-up work for noise tables | 55 ms |

The first version of the engine needed 30% of a core. Updating held notes less often cut that to 19%. The 3.8% in section 5 covered only the inner loop, so it was too optimistic. The size and all-128 rows were measured before that speed-up, which barely moved the distances (4.40 to 4.34 on notes between stored ones).

**On notes, the new version is not clearly better than the first by the numbers.** On whole scores, distance to GeneralUser GS went from 4.3 to 4.1, 4.9 to 4.4 and 3.7 to 3.6, but on `judas` (choir) it went from 4.3 to 4.8. What it adds for certain is drums, bells, coverage and a working engine. Your ears must judge the rest.

### Where it is weak

Distance to GeneralUser GS, at a loud velocity:

| Instrument | Stored note | Midway between stored notes |
|---|---|---|
| Violin | 4.0 | 7.5 |
| Church organ | 5.0 | 5.9 |
| Choir | 4.1 | 5.2 |
| Acoustic guitar | 1.0 | 5.0 |
| Strings | 4.1 | 4.6 |
| Piano | 2.3 | 4.3 |
| Clarinet | 0.6 | 3.4 |
| Vibraphone | 1.4 | 1.9 |

- **Guitar, violin, clarinet and piano** lose most *between* stored notes. The body of the instrument colours fixed frequencies, and blending neighbours blurs that. More stored notes for these is the simple cure.
- **Organ, choir and strings** are inexact even on stored notes. Their random movement is imitated, not copied, so some of that distance is harmless.
- **Worst of the 128:** synth effects such as 97 and 98, reverse cymbal-like sounds such as 118, and telephone (124). Few scores use them.
- **Still missing:** legato, variation between repeated notes, sustain pedal behaviour and a limiter for loud tuttis.
- **Compiler:** Rust 1.98.1 crashed once on arm64 while compiling the experiment. Rewording one line avoided it.

### Which recordings to fit

**Use MuseScore General for anything you ship.** It is MIT licensed, so derived data is allowed with its notices, and you ranked it best by ear. GeneralUser GS is fine for comparison, but its sample origins are uncertain. The Iowa and VSCO 2 recordings would be cleaner still and offer real dynamics (Iowa has three levels), at the price of cleaning up raw recordings.

### Listen to round 2

Folder: `.local\synth-research\round2\`

- **27 instruments**, one file each, such as `piano.wav`, `violin.wav`, `harp.wav` and `alto-sax.wav`. Order: first prototype, new synth from GeneralUser GS, GeneralUser GS, new synth from MuseScore General, MuseScore General.
- **`drums.wav`**, in the same order, except that the first is the current built-in synth.
- **`blind\`**, four scores with five versions each. Answers are in `KEY - open last.txt`.

### Next steps for the synth

| Step | Work | Effort (as defined in section 3) | Move on when |
|---|---|---|---|
| **A. You listen** | Note the three worst instruments, and whether new beats first | – | You have a list |
| **B. Fix the worst** | More stored notes for guitar, violin and piano; a third velocity for piano; better drift for choir and organ | Medium | No instrument rates below 3 of 5 |
| **C. Make it musical** | Legato for winds and strings, small variation on repeats, limiter | Medium | You would leave it on for a whole score |
| **D. Put it in RuScore** | Move the engine into `ruscore-audio` in place of `timbre.rs`; ship about 2 MB of data and MuseScore General's notices; add tests | Medium | Blind ratings within half a point of GeneralUser GS |

Stop, or keep it as a hobby, if step B takes more than ten listening rounds without the ratings moving.

## 8. Round 3: airy sound and wind noise

After round 2 you said the synths sound "airy" and "coloured", as if recorded in an auditorium, while the fonts are "tight"; and that the church organ has a wind noise beside its notes. Both show up in measurements.

| What you heard | Cause | Fonts (GeneralUser / MuseScore) | Round 2 synth | Round 3 synth |
|---|---|---|---|---|
| Auditorium | One guessed reverb level for everything | -16 / -14 dB | -8 / -8 dB | -16 / -15 dB |
| Airy | Sound close to the harmonics was replayed as hiss | -39 / -41 dB | -31 / -36 dB | -38 / -39 dB |
| Organ wind (GeneralUser version) | Organ pipes that sound between the normal harmonics were turned into hiss | -31 dB | -11 dB | -26 dB |

The figures are average levels relative to the note itself, over 27 instruments (organ: one note).

### What changed

- **Reverb** is set per instrument from what each font does.
- **Steady in-between tones** are now sine waves of their own, up to 24 per note.
- **Hiss** is measured only in the quiet gaps between tones.
- **A third velocity** is stored, so medium-loud notes are no longer guessed.

### Effect (measured)

| | Round 2 | Round 3 |
|---|---|---|
| Distance to own font, 27 instruments, GeneralUser / MuseScore | 3.9 / 4.0 | 3.0 / 3.8 |
| Whole scores, synth from GeneralUser | 3.7–4.8 | 3.4–4.6 |
| Whole scores, synth from MuseScore | 4.0–5.3 | 3.3–5.2 |
| Data for all 128 sounds and the kit, packed | 1.9–2.4 MB | about 3.3–4.0 MB (projected from 4 of 14 note columns) |
| CPU, 60 notes at once | 19% of a core | 22–25% |

### Instrument by instrument

Each pair is the distance on a stored note, then midway between two stored notes. "Extra hiss" is how much louder the synth's hiss is than its font's, for the GeneralUser and MuseScore versions. It is less reliable for sounds that die away fast.

| Instrument | From GeneralUser | From MuseScore | Extra hiss, dB | To work on |
|---|---|---|---|---|
| Piano | 1.6 / 4.5 | 2.0 / 5.7 | +1 / +7 | hiss, more notes |
| Acoustic guitar | 0.7 / 2.7 | 0.9 / 3.1 | -7 / -3 | listen only |
| Church organ | 3.6 / 4.3 | 3.6 / 6.0 | +5 / +4 | model, more notes |
| Violin | 3.7 / 5.6 | 3.1 / 5.7 | -1 / -1 | model, more notes |
| Strings | 4.2 / 5.2 | 5.4 / 6.1 | +3 / +13 | hiss, model, more notes |
| Trumpet | 1.8 / 5.5 | 1.1 / 2.4 | +27 / +7 | hiss, more notes |
| Horn | 2.9 / 4.0 | 3.5 / 4.6 | +6 / +3 | hiss, model |
| Flute | 3.1 / 4.7 | 3.4 / 5.3 | +1 / -3 | model, more notes |
| Clarinet | 0.4 / 4.0 | 0.6 / 7.1 | -2 / +2 | more notes |
| Oboe | 2.8 / 4.6 | 2.4 / 4.3 | -2 / -4 | listen only |
| Choir | 4.6 / 6.3 | 4.6 / 5.4 | -3 / +5 | model, more notes |
| Cello | 1.8 / 4.4 | 1.9 / 4.4 | -2 / -3 | listen only |
| Bass | 1.0 / 4.6 | 0.9 / 4.7 | +0 / +0 | listen only |
| Vibraphone | 1.2 / 1.2 | 1.2 / 4.1 | +1 / +3 | listen only |
| Electric piano | 0.6 / 4.4 | 0.8 / 4.1 | -5 / +0 | listen only |
| Harpsichord | 1.6 / 3.9 | 1.8 / 6.6 | -4 / +1 | more notes |
| Glockenspiel | 5.0 / 5.6 | 4.3 / 12.0 | +28 / +25 | hiss, model, more notes |
| Marimba | 2.5 / 3.4 | 2.6 / 3.1 | -2 / +0 | listen only |
| Xylophone | 5.7 / 6.0 | 4.4 / 5.1 | +18 / -8 | hiss, model, more notes |
| Classical guitar | 1.3 / 5.3 | 1.3 / 3.5 | -16 / +1 | more notes |
| Electric guitar | 1.3 / 4.2 | 1.0 / 7.7 | +0 / +6 | hiss, more notes |
| Harp | 1.2 / 3.7 | 1.1 / 5.3 | -6 / -4 | more notes |
| Timpani | 4.0 / 3.6 | 3.3 / 4.1 | -2 / -8 | model |
| Trombone | 0.5 / 3.0 | 0.6 / 4.0 | +5 / +0 | listen only |
| Tuba | 0.5 / 3.2 | 0.5 / 3.4 | +13 / -1 | hiss |
| Alto sax | 1.0 / 3.8 | 2.3 / 5.7 | -6 / -7 | more notes |
| Bassoon | 0.6 / 3.9 | 2.6 / 5.9 | +2 / +6 | hiss, more notes |

- **More notes:** the model is good, but the gap between stored notes is too wide. Halving it for these alone is simple and costs some size.
- **Model:** even a stored note is 3 dB or more away. Violin, strings, choir and organ need better movement; bells and timpani need better overtones.
- **Hiss:** at least 6 dB too much in one of the versions.

These labels come from numbers. Your notes should overrule them.

### Listen to round 3

Folder: `.local\synth-research\round3\`

- 27 instruments and `drums.wav`. Order: GeneralUser GS, synth from GeneralUser GS, MuseScore General, synth from MuseScore General. Each synth comes right after the font it copies.
- `ratings.txt` has a line per instrument to fill in.
- `blind\` has four scores in four versions, with `KEY - open last.txt`.

### Choosing per instrument

The engine can mix sources, so each instrument can use whichever version you like best. For anything shipped, prefer the MuseScore version when it is close, because its licence is clear. Where GeneralUser wins clearly, decide case by case, given its uncertain sample origins.

## 9. Round 4: choir and strings as sections

**Decided after round 3:** the synth copies MuseScore General from here on. You and a second listener preferred that version. You also said that choir and strings do not sound like a large group in the synth, though they do in both fonts.

### Why

The synth built every note as one player whose harmonics wobbled a little. Measured on held notes that the synth had to work out between stored ones (mean of 3 notes; strings / choir):

| | MuseScore General | Round 3 | Round 4 |
|---|---|---|---|
| Likeness of left and right, per harmonic (1 = identical) | 0.35 / 0.35 | 0.95 / 0.97 | 0.2 / 0.25 |
| Depth of the shimmer (1 = a large crowd) | 1.0 / 0.9 | 2.9 / 2.4 | 1.0 / 0.9 |
| Speed of the shimmer, Hz | 14 / 15 | 10 / 10 | 13 / 15 |
| Distance to the font, dB | – | 5.2 / 5.9 | 4.6 / 5.5 |

So the old version was narrow, and its shimmer was too deep and too slow in the high harmonics. The distance figure barely notices any of this, which is why earlier rounds did not flag it.

### What changed

- A section note is now 16 players, each with its own tuning, vibrato and seat. They are added up per harmonic, so 60 section notes cost about 23-24% of a core, against 21% for 60 solo violin notes.
- The recording's own shimmer is taken out of the stored data, and the players put a fresh one in. Repeated notes therefore differ from each other.
- This applies to General MIDI programs 49 to 54: string ensembles, synth strings, choir aahs and voice oohs. Other instruments measured exactly the same as before.

### Still open

- "Voice oohs" is mono in the font. The synth makes it slightly wide on purpose, and by distance it got slightly worse (3.7 to 4.2 dB).
- Tremolo strings and the brass section are still single players and are the obvious next candidates.
- The synth strings use the string-section settings, which are wider than the font's own.
- The players all start together. Real sections do not, quite.

### Listen to round 4

Folder: `.local\synth-research\round4\`

- `strings.wav`, `choir-ahs.wav`, `choir-oohs.wav`: two single notes, then four chords. Order: MuseScore General, round 3 synth, new synth, new synth with a larger section.
- `judas-1` to `-4` and `NUCLEUS-1` to `-4`: the same four versions as separate files.
- The "larger" version has more spread in tuning and width than the font. It is there to find out whether you want to go beyond the font.

## 10. Round 5: larger sections, tremolo and brass

**What you heard in round 4:** choir and strings now sound like a group. The new and larger versions were nearly the same, the larger perhaps slightly better. So the larger setting is now the default for strings, synth strings, choir and oohs, and costs nothing extra.

| | Change | Measured |
|---|---|---|
| Tremolo strings | 16 players, each with bow strokes at 11.6 a second, partly out of step | The loudness now pulses at 11.8 a second, as the font does on two of the four notes measured (11 and 12); before, it did not |
| Brass section | 5 players, spread slightly wide | Shimmer depth 0.7 against the font's 0.7; before, 0.3 |

The average distance to the font got slightly worse for both: tremolo 4.4 to 4.7 dB, brass 3.9 to 4.6 dB. That figure also failed to notice the section problem in round 4, so listening decides. The brass section is mono in the font and slightly wide here on purpose.

Listen in `.local\synth-research\round5\`: `tremolo-strings.wav`, `brass-section.wav`, `strings.wav`, `choir-ahs.wav`. Order: MuseScore General, single-player synth, section synth.

**Status: sound research finished.** The plan for turning it into a library is in [synth-library-plan.md](synth-library-plan.md). You decided the sound is good enough here, with no further work on glockenspiel, solo violin or organ. The synth is still a prototype outside the app. Before it could go in, it needs a limiter for loud passages, the sustain pedal, and a final data file fitted to all 128 sounds with the round 5 settings (projected at 3.3 to 4 MB). Legato would be a later extra.
