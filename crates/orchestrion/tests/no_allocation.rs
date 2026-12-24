//! Allocating memory can take long enough to interrupt the sound, so playing must not do it.
#![cfg(feature = "built-in")]

use orchestrion::{Bank, Program, Synth};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;

thread_local!(static ALLOCATIONS: Cell<usize> = const { Cell::new(0) });

// SAFETY: everything is passed on to the system's allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.with(|n| n.set(n.get() + 1));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, memory: *mut u8, layout: Layout) {
        ALLOCATIONS.with(|n| n.set(n.get() + 1));
        unsafe { System.dealloc(memory, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

#[test]
fn playing_does_not_allocate() {
    let mut synth = Synth::new(Bank::built_in(), 4);
    let (mut left, mut right) = ([0.0; 441], [0.0; 441]);
    let before = ALLOCATIONS.with(Cell::get);
    assert!(before > 0, "nothing is counted");
    for round in 0..40_u8 {
        synth.set_program(0, Program::Melodic(round * 3));
        synth.set_program(1, Program::Melodic(48));
        synth.set_program(2, Program::Drums);
        synth.set_volume(1, 60 + round);
        synth.set_pan(1, round);
        synth.set_pedal(3, round % 8 < 4);
        for key in 40..70 {
            synth.note_on(usize::from(key % 4), key, 90);
        }
        synth.render(&mut left, &mut right);
        for key in 40..60 {
            synth.note_off(usize::from(key % 4), key);
        }
    }
    synth.release_all();
    synth.render(&mut left, &mut right);
    synth.silence();
    assert!(synth.active_voices() == 0);
    assert_eq!(ALLOCATIONS.with(Cell::get), before);
}
