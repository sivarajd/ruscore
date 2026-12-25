use super::*;
use crate::bank::Workspace;
use crate::limiter::{Limiter, CEILING};
use crate::reverb::Reverb;
use crate::section::Section;
use crate::voice::{Start, Voice, SILENCE};
use std::sync::{Arc, OnceLock};

fn bank() -> Arc<Bank> {
    static BANK: OnceLock<Arc<Bank>> = OnceLock::new();
    BANK.get_or_init(Bank::built_in).clone()
}

fn synth(programs: &[u8]) -> Synth {
    let mut synth = Synth::new(bank(), programs.len());
    for (channel, program) in programs.iter().enumerate() {
        synth.set_program(channel, Program::Melodic(*program));
    }
    synth
}

fn render(synth: &mut Synth, frames: usize) -> [Vec<f32>; 2] {
    let (mut left, mut right) = (vec![0.0; frames], vec![0.0; frames]);
    synth.render(&mut left, &mut right);
    [left, right]
}

fn level(sound: &[f32]) -> f32 {
    (sound.iter().map(|v| v * v).sum::<f32>() / sound.len() as f32).sqrt()
}

fn peak(sound: &[Vec<f32>; 2]) -> f32 {
    sound.iter().flatten().fold(0.0, |most, v| most.max(v.abs()))
}

/// Levels of single notes from the experiments that were judged by ear, without reverb.
#[test]
fn notes_are_as_loud_as_in_the_experiments() {
    for line in include_str!("../tests/reference.txt").lines() {
        let n: Vec<f32> = line.split(' ').map(|v| v.parse().unwrap()).collect();
        let (program, key, velocity) = (n[0], n[1] as u8, n[2] as u8);
        let mut room = Workspace::new();
        let (is_drum, section) = (program < 0.0, Section::of(program.max(0.0) as u8));
        let (hz, loudness) = if is_drum {
            assert!(bank().drum(key, &mut room));
            (100.0, (f32::from(velocity) / 100.0).powi(2))
        } else {
            bank().melodic(program as u8, key, velocity, &mut room);
            (440.0 * ((f32::from(key) - 69.0) / 12.0).exp2(), 1.0)
        };
        let start = Start { channel: 0, key, hz, level: loudness, send: 0.0, is_drum, section, seed: 2_654_435_761 };
        let mut voice = Voice::EMPTY;
        voice.start(&start, &room.tone, 1);
        let mut sound = [vec![], vec![]];
        for i in 0..110_250 / BLOCK {
            if i * BLOCK >= 66_150 && voice.held {
                voice.release();
            }
            let mut block = SILENCE;
            if voice.active {
                voice.mix(1.0, &mut block, 0, BLOCK, &bank().noise);
            }
            sound[0].extend(block[0]);
            sound[1].extend(block[1]);
        }
        for (side, expected) in sound.iter().zip(&n[3..]) {
            let off = 20.0 * (level(side) / expected).log10();
            assert!(off.abs() < 1.0, "{line}: {off:+.2} dB");
        }
    }
}

#[test]
fn every_instrument_and_drum_sounds() {
    for program in 0..128 {
        for key in [0, 21, 60, 108, 127] {
            let mut synth = synth(&[program]);
            synth.note_on(0, key, 100);
            let sound = render(&mut synth, 9000);
            assert!(sound.iter().flatten().all(|v| v.is_finite()), "{program} {key}");
            assert!(peak(&sound) <= 1.0, "{program} {key}");
            assert!(key != 60 || level(&sound[0]) > 1e-5, "{program} is silent");
        }
    }
    for key in 35..=81 {
        let mut synth = synth(&[0]);
        synth.set_program(0, Program::Drums);
        synth.note_on(0, key, 100);
        assert!(level(&render(&mut synth, 20_000)[0]) > 1e-5, "drum {key}");
    }
}

/// The size of the pieces that sound is asked for in must not matter, nor where a note starts.
#[test]
fn notes_start_and_end_at_the_exact_frame() {
    let play = |start: usize, pieces: &[usize]| {
        let mut synth = synth(&[56]);
        render(&mut synth, start);
        synth.note_on(0, 60, 90);
        let mut left: Vec<f32> = pieces.iter().flat_map(|n| render(&mut synth, *n)[0].clone()).collect();
        synth.note_off(0, 60);
        left.extend(&render(&mut synth, 20_000)[0]);
        left
    };
    let whole = play(0, &[10_007]);
    assert!(whole[..Synth::LATENCY].iter().all(|v| *v == 0.0));
    assert!(level(&whole[Synth::LATENCY..600]) > 0.0);
    assert_eq!(whole, play(0, &[1, 63, 64, 65, 441, 9000, 373]));
    // Reverb and limiter work in fixed blocks and by whole frames, so this differs by rounding.
    let later = play(37, &[10_007]);
    assert!(whole.iter().zip(&later).all(|(a, b)| (a - b).abs() < 1e-3));
}

#[test]
fn a_released_note_dies_away_and_the_pedal_holds_it() {
    let after = |pedal: bool, lift: bool| {
        let mut synth = synth(&[73]);
        synth.set_pedal(0, pedal);
        synth.note_on(0, 72, 90);
        render(&mut synth, 22_050);
        synth.note_off(0, 72);
        render(&mut synth, 22_050);
        if lift {
            synth.set_pedal(0, false);
        }
        render(&mut synth, 66_150);
        synth.active_voices()
    };
    assert_eq!(after(false, false), 0);
    assert_eq!(after(true, false), 1);
    assert_eq!(after(true, true), 0);
}

#[test]
fn each_release_ends_one_note() {
    let mut synth = synth(&[19]);
    synth.note_on(0, 60, 90);
    render(&mut synth, 1000);
    synth.note_on(0, 60, 90);
    synth.note_off(0, 60);
    render(&mut synth, 88_200);
    assert_eq!(synth.active_voices(), 1);
    // A velocity of 0 also ends a note.
    synth.note_on(0, 60, 0);
    render(&mut synth, 88_200);
    assert_eq!(synth.active_voices(), 0);
}

#[test]
fn volume_and_pan_act_on_their_own_channel() {
    let play = |volume: u8, pan: u8| {
        let mut synth = synth(&[73, 73]);
        synth.set_volume(1, volume);
        synth.set_pan(1, pan);
        synth.note_on(1, 72, 90);
        render(&mut synth, 22_050).map(|side| level(&side))
    };
    let [left, right] = play(100, 64);
    assert!((left / right - 1.0).abs() < 0.05);
    let half = play(71, 64)[0] / left;
    assert!((half - 0.504).abs() < 0.01, "{half}");
    let [far_left, other] = play(100, 0);
    // The reverb still reaches the other side.
    assert!(far_left > left * 1.2 && other < far_left * 0.5);
    assert!(play(0, 64).iter().all(|v| *v < 1e-12));
    let mut synth = synth(&[73, 73]);
    synth.set_volume(0, 0);
    synth.note_on(1, 72, 90);
    assert_eq!(level(&render(&mut synth, 22_050)[0]), left);
}

/// A sudden step in the sound would be heard as a click.
#[test]
fn levels_glide() {
    let steepest = |change: bool| {
        let mut synth = synth(&[73]);
        synth.note_on(0, 60, 90);
        render(&mut synth, 22_050);
        if change {
            synth.set_volume(0, 0);
        }
        let left = &render(&mut synth, 4410)[0];
        left.windows(2).fold(0.0_f32, |most, w| most.max((w[1] - w[0]).abs()))
    };
    assert!(steepest(true) < steepest(false) * 1.3);
}

#[test]
fn too_many_notes_make_room_and_stay_below_the_limit() {
    let mut synth = synth(&[0, 48, 52, 56, 40, 61]);
    for round in 0..4 {
        for key in 20..110 {
            synth.note_on(usize::from(key) % 6, key, 127);
        }
        let sound = render(&mut synth, 1000 + round);
        assert!(peak(&sound) <= CEILING + 1e-3, "{}", peak(&sound));
        let sounding = synth.active_voices();
        assert!((90..=MAX_VOICES + 32).contains(&sounding), "{sounding}");
    }
    render(&mut synth, 2000);
    assert!(synth.active_voices() <= MAX_VOICES);
    synth.release_all();
    render(&mut synth, 44_100 * 4);
    assert_eq!(synth.active_voices(), 0);
}

#[test]
fn the_quietest_note_makes_room() {
    let mut synth = synth(&[19, 19]);
    synth.set_volume(1, 10);
    synth.note_on(1, 60, 60);
    for key in 0..MAX_VOICES as u8 - 1 {
        synth.note_on(0, 24 + key % 72, 100);
    }
    render(&mut synth, 22_050);
    synth.note_on(0, 50, 100);
    render(&mut synth, 1000);
    assert_eq!(synth.active_voices(), MAX_VOICES);
    // Only the quiet note on channel 1 went.
    synth.set_volume(0, 0);
    render(&mut synth, 88_200);
    assert!(level(&render(&mut synth, 4410)[0]) < 1e-6);
}

#[test]
fn silence_stops_everything_at_once() {
    let mut synth = synth(&[48]);
    synth.note_on(0, 60, 100);
    render(&mut synth, 10_000);
    synth.silence();
    assert_eq!(peak(&render(&mut synth, 1000)), 0.0);
    synth.note_on(0, 60, 100);
    assert!(peak(&render(&mut synth, 10_000)) > 0.0);
}

#[test]
fn unknown_channels_and_keys_are_ignored() {
    let mut synth = synth(&[0]);
    synth.set_program(0, Program::Melodic(255));
    synth.note_on(1, 60, 100);
    synth.note_on(0, 128, 100);
    synth.note_off(7, 60);
    synth.set_pedal(7, true);
    synth.set_program(0, Program::Drums);
    synth.note_on(0, 0, 100);
    let (mut left, mut right) = ([1.0; 100], [1.0; 40]);
    synth.render(&mut left, &mut right);
    assert_eq!((left, right), ([0.0; 100], [0.0; 40]));
}

#[test]
fn damaged_data_is_refused() {
    let good = include_bytes!("../data/sounds.bin");
    assert!(Bank::from_bytes(good.to_vec()).is_ok());
    for length in [0, 4, 5, 500, 521, 522, 4000, good.len() - 1] {
        assert_eq!(Bank::from_bytes(good[..length].to_vec()).unwrap_err(), BankError);
    }
    let mut longer = good.to_vec();
    longer.push(0);
    assert!(Bank::from_bytes(longer).is_err());
    for (at, value) in [(0, b'X'), (521, 81), (522, 80), (523, 255), (524, 255)] {
        let mut bad = good.to_vec();
        bad[at] = value;
        assert!(Bank::from_bytes(bad).is_err(), "byte {at}");
    }
}

/// Dies away by 60 decibels in 0.82 seconds, without ringing on or growing.
#[test]
fn the_room_dies_away() {
    let mut reverb = Reverb::new();
    let sound: Vec<f32> = (0..88_200).map(|i| reverb.next(if i == 0 { 1.0 } else { 0.0 }).0).collect();
    assert!(sound[..1103].iter().all(|v| v.abs() < 1e-9));
    let power = |from: usize| level(&sound[from..from + 8820]);
    let fall = 20.0 * (power(8820) / power(8820 + 22_050)).log10();
    assert!((fall - 36.6).abs() < 3.0, "{fall} dB in half a second");
}

#[test]
fn the_limiter_only_acts_on_peaks() {
    let mut limiter = Limiter::new();
    let quiet: Vec<f32> = (0..1000).map(|i| (i as f32 * 0.1).sin() * 0.5).collect();
    let out: Vec<f32> = quiet.iter().map(|v| limiter.next(*v, -v).0).collect();
    assert_eq!(quiet[..1000 - Synth::LATENCY], out[Synth::LATENCY..]);
    let loud = (0..10_000).map(|i| limiter.next((i as f32 * 0.1).sin() * 5.0, 0.0).0);
    assert!(loud.fold(0.0_f32, |most, v| most.max(v.abs())) <= CEILING + 1e-6);
}
