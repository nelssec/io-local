//! A small stand-in for the recovery program (../program): start, faults, watchdog, records, and what
//! it may do next. The tests of the switcher start it hundreds of times. It is never for a pair:
//! it has no radio, no charger and no display.
#![no_std]

use core::arch::global_asm;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use recovery_chip::*;
use recovery_choice::{Program, Request, allowed, place};

global_asm!(
    r#"
    .section .header, "ax"
    .global _start
    .word 0x59564352            // "RCVY"
    .word 1                     // layout of this header
    .word 0                     // length, set by build.py
    .word 1                     // version of the program
    .word 0xFFFFFFFF
    .thumb_func
_start:                         // at 0x14
    b.w  _begin
    .org 0x20
    .word 0                     // checksum, set by build.py
    .org 0x64
    .word _start
    .org 0x80

    .thumb_func
_begin:
    cpsid i
    ldr  r0, =0x40082000        // watchdog: 8 s, then 8 s more to the restart
    ldr  r1, =0x1ACCE551
    str  r1, [r0, #0xC00]
    ldr  r1, =131072
    str  r1, [r0]
    movs r1, #1
    str  r1, [r0, #0x0C]
    movs r1, #3
    str  r1, [r0, #0x08]
    movs r1, #1
    str  r1, [r0, #0xC00]
    ldr  r0, =0xE000ED08
    ldr  r1, =__vectors
    str  r1, [r0]
    dsb
    ldr  r0, =_stack_limit
    movs r1, #0
    msr  msplim, r1
    ldr  r1, =_stack_top
    msr  msp, r1
    msr  msplim, r0
    ldr  r0, =__sdata
    ldr  r1, =__edata
    ldr  r2, =__sidata
1:  cmp  r0, r1
    bhs  2f
    ldr  r3, [r2], #4
    str  r3, [r0], #4
    b    1b
2:  ldr  r0, =__sbss
    ldr  r1, =__ebss
    movs r2, #0
3:  cmp  r0, r1
    bhs  4f
    str  r2, [r0], #4
    b    3b
4:  b    {main}
    .ltorg

    .section .vectors, "a"
    .word _stack_top
    .word _start
    .rept 14
    .word {fault}
    .endr
    "#,
    main = sym main,
    fault = sym fault,
);

/// Not proven until there is a radio. The rule then: a phone has been connected in this start.
/// Until that exists it is a quiet minute, which is only good enough for the emulator.
const QUIET: u32 = 60 * 6_000_000;

/// How long the program has to be fine between two rounds. The watchdog has 16 s.
const ROUND: u32 = 6_000_000 / 2;

/// Stands in for the messages from the phone. 1: start io-local again. 2: back to stock.
#[unsafe(no_mangle)]
pub static RECOVERY_REQUEST: AtomicU32 = AtomicU32::new(0);
/// Rounds since the start, for a look from outside.
#[unsafe(no_mangle)]
pub static RECOVERY_ROUNDS: AtomicU32 = AtomicU32::new(0);

extern "C" fn main() -> ! {
    unsafe { load_fast_code() };
    let running = running_copy();
    let mut now = Now { writing_fails: false };
    let (start, mut last) = (ticks(), ticks());
    let mut proven = false;
    loop {
        watchdog(131_072);
        RECOVERY_ROUNDS.store(RECOVERY_ROUNDS.load(Relaxed) + 1, Relaxed);
        if !proven && ticks().wrapping_sub(start) > QUIET {
            proven = true;
            let _ = forget(running.starts_at());
        }
        let request = match RECOVERY_REQUEST.swap(0, Relaxed) {
            1 => Some(Request::StartIoLocal),
            2 => Some(Request::BackToStock),
            _ => None,
        };
        if let Some(request) = request
            && allowed(&mut now, running, proven, request)
        {
            // The erase or the one word is all there is to do: the switcher and BOOT2 read them.
            let done = match request {
                Request::StartIoLocal => forget(place::IO_LOCAL_TRIES),
                Request::BackToStock => give_up_program_area(),
                Request::WriteStock | Request::Replace(_) | Request::StartOther => false,
            };
            if done {
                restart()
            }
        }
        while ticks().wrapping_sub(last) < ROUND {}
        last = last.wrapping_add(ROUND);
    }
}

/// Any fault: restart. The start was noted before we began, so a program that always faults runs
/// out of starts and the other copy gets its turn.
extern "C" fn fault() -> ! {
    restart()
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    restart()
}

const _: () = assert!(entry(Program::IoLocal) == 0x10A9_C015);
