//! The switcher: started at every power-on, it picks io-local, a recovery copy or the updater
//! (the rules are in `recovery-choice`), notes the start on the flash, and jumps.
//!
//! It calls nothing of the maker's and keeps no variables. Once on the glasses it is never
//! replaced, so what it can do is kept small.
#![no_std]
#![no_main]

use core::arch::{asm, global_asm};
use recovery_chip::*;
use recovery_choice::{Choice, Program, choose, place};

global_asm!(
    r#"
    .section .start, "ax"
    .thumb_func
    .global _start
_start:
    cpsid i
    movs r0, #0
    msr  msplim, r0
    ldr  r0, =0x23040000        // always-on memory: the rest is not on yet
    msr  msp, r0
    ldr  r0, =0x23020000
    msr  msplim, r0
    isb
    bl   {power}
    movs r1, #0
    msr  msplim, r1
    ldr  r1, =0x202FF800
    msr  msp, r1
    isb
    b    {main}
    .ltorg
    "#,
    power = sym power,
    main = sym main,
);

/// Returns the guard word as the last start left it.
extern "C" fn power() -> u32 {
    watchdog(65_535);
    let guard = r32(GUARD);
    memory_on();
    guard
}

extern "C" fn main(guard: u32) -> ! {
    unsafe { load_fast_code() };
    let mut now = Now { writing_fails: guard == GUARD_WRITING };
    // Whoever gets the guard next sees a hang of its own only.
    w32(GUARD, GUARD_DONE);
    barrier();
    w32(0xE000_EF68, GUARD & !0x1F);
    barrier();
    loop {
        watchdog(65_535);
        match choose(&mut now) {
            Choice::Start { program, mark } => {
                let given = mark == Some(place::TURN);
                let noted = mark.is_none_or(|at| if given { turn_is_over() } else { use_up(at, [r32(0x4019_0004), r32(0x4019_0204), 0x4F4D_5558]) });
                if !noted && (given || program == Program::IoLocal) {
                    // They may never start without their record: the choice without writing is a recovery.
                    now.writing_fails = true;
                    continue;
                }
                watchdog(65_535);
                start(entry(program))
            }
            Choice::Updater => {
                if !magic_is_gone() {
                    let _ = give_up_program_area();
                }
                restart()
            }
        }
    }
}

fn start(entry: u32) -> ! {
    barrier();
    unsafe { asm!("bx {0}", in(reg) entry, options(noreturn, nostack)) }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    restart()
}
