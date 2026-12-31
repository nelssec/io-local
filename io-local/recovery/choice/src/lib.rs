//! Which program starts next, and where the records it is decided from lie on the flash.
//!
//! Used by the switcher (to choose) and by the recovery program (to know what it may change).
//! No hardware here: everything is asked through [`Facts`], so the rules are tested on a PC.
//!
//! The rule for every record: it only ever goes from blank to used by programming, and back to
//! blank by an erase. A power cut in the middle leaves something that is not blank, which counts
//! as used. So an interrupted write can cost a try, and never grants one.
#![cfg_attr(not(test), no_std)]

/// Offsets on the flash. All in regions io-local and stock leave alone, except where noted.
pub mod place {
    /// The maker's program area: its first word is what BOOT2 looks at.
    pub const FIRST_SECTOR: u32 = 0x19_0000;
    pub const SWITCHER: u32 = 0xA9_8000;
    pub const SWITCHER_SIZE: u32 = 0x2000;
    pub const IO_LOCAL: u32 = 0xA9_C000;
    pub const IO_LOCAL_SIZE: u32 = 0xB_E000;
    /// io-local's own record: it erases this 8 KiB sector once it has run well.
    pub const IO_LOCAL_TRIES: u32 = 0xBF_A000;
    pub const RECOVERY_A: u32 = 0xD0_0000;
    /// Inside the area of stock's program: this copy is gone after stock has been put back.
    pub const RECOVERY_B: u32 = 0x19_2000;
    pub const RECOVERY_SIZE: u32 = 0x4_0000;
    pub const STARTS_A: u32 = 0xD4_0000;
    pub const STARTS_B: u32 = 0xD4_2000;
    /// Says that a stock package lies on the NAND and has been read back and checked.
    pub const PACKAGE: u32 = 0xD4_4000;
    /// Says that recovery A is writing stock back and has to go on with it after a restart. In the
    /// sector of the record above: a package that is not right any more takes this one with it.
    pub const RESTORING: u32 = PACKAGE + 0x10;
    /// Says which recovery copy gets the next start, once. In a sector of its own.
    pub const TURN: u32 = 0xD4_6000;
    /// Smallest piece the flash erases.
    pub const SECTOR: u32 = 0x2000;
}

pub const BLANK: u32 = 0xFFFF_FFFF;
/// Starts io-local gets without a good minute in between.
pub const IO_LOCAL_LIMIT: u32 = 2;
/// Failed starts of one recovery copy before the next possibility is taken.
pub const START_LIMIT: u32 = 8;
/// Records of 16 bytes in one sector of starts.
pub const MARKS: u32 = place::SECTOR / 16;
/// The two words that say a package is ready. Two, so a half-finished write is not one.
pub const PACKAGE_READY: [u32; 2] = [0x4B4F_5453, !0x4B4F_5453]; // "STOK"
/// The same for "stock is being written back".
pub const RESTORING: [u32; 2] = [0x5453_4552, !0x5453_4552]; // "REST"
/// The stock package lies in the NAND's blocks from 465 up to here, and nowhere else: the plan
/// checker refuses the rest, and io-local keeps its sound above it while the package is there.
pub const PACKAGE_END_BLOCK: u32 = 657;

/// Shown by whoever writes the "package checked" record: only the finished check has one.
pub trait PackageIsRight {}

/// NOT YET CONFIRMED BY THE OWNER. When nothing of ours starts any more, go to the maker's updater:
/// `true`, only with a "package checked" record (without one the updater only charges, and has no
/// radio); `false`, always, as the study says. The one place to change it; the tests follow it.
pub const UPDATER_NEEDS_PACKAGE: bool = true;

/// NOT YET DECIDED BY THE OWNER. Whether the switch to the new switcher (stage 5) also writes PEND to
/// the maker's `ota_flag`: `false`, as proposed, it stays idle and nothing of ours ever writes it;
/// `true`, as the study says, BOOT2 gives the new switcher one start and puts stock back at the next
/// one, unless somebody confirms in between. The recovery then does so once a phone has connected.
/// io-local does not know about it: with `true` it has to learn that first.
/// The one place to change it; the tests follow it. The plan checker wants an approval either way.
pub const NEW_SWITCHER_ON_TRIAL: bool = false;

/// The maker's `ota_flag` record, and the words BOOT2 and the updater use in it.
pub mod flag {
    pub const SECTOR: u32 = 0x18_8000;
    pub const RECORD: u32 = 0x18_8020;
    pub const MAGIC: u32 = 0x4F54_4156; // "OTAV" as a number, the last letter first on the flash
    pub const PEND: u32 = 0x5045_4E44; // "PEND", the same way round

    /// The 16 bytes at `RECORD` for a program on trial. The number of starts, at +0x18, stays blank.
    pub const TRIAL: [u32; 4] = [MAGIC, PEND, super::BLANK, super::BLANK];
    /// Programmed over them it reads as confirmed: BOOT2 takes a state of 0 for no trial.
    pub const CONFIRMED: [u32; 4] = [super::BLANK, 0, super::BLANK, super::BLANK];
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Copy {
    A,
    B,
}

impl Copy {
    pub const fn other(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }
    pub const fn starts_at(self) -> u32 {
        match self {
            Self::A => place::STARTS_A,
            Self::B => place::STARTS_B,
        }
    }
    /// What `place::TURN` holds when this copy has the next start.
    pub const fn turn(self) -> [u32; 2] {
        match self {
            Self::A => [0x414E_5254, !0x414E_5254], // "TRNA"
            Self::B => [0x424E_5254, !0x424E_5254], // "TRNB"
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Program {
    IoLocal,
    Recovery(Copy),
}

/// Where a program lies and how its header has to look.
pub struct Image {
    pub base: u32,
    pub size: u32,
    pub magic: u32,
}

impl Program {
    pub const fn image(self) -> Image {
        match self {
            // "ORNG", io-local's old name; the letters stay.
            Self::IoLocal => Image { base: place::IO_LOCAL, size: place::IO_LOCAL_SIZE, magic: 0x4F52_4E47 },
            Self::Recovery(copy) => Image {
                base: match copy {
                    Copy::A => place::RECOVERY_A,
                    Copy::B => place::RECOVERY_B,
                },
                size: place::RECOVERY_SIZE,
                magic: 0x5956_4352, // "RCVY"
            },
        }
    }
}

/// What has been found out about the flash and the last start.
pub trait Facts {
    fn word(&self, offset: u32) -> u32;
    /// The image is whole: header, length, start address and checksum. Slow, so asked last.
    fn whole(&mut self, program: Program) -> bool;
    /// The last start hung while the switcher was writing to the flash, or a write just failed.
    fn writing_fails(&self) -> bool;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Choice {
    /// Start it, after using up the record at `mark` (none: start it as it is).
    Start { program: Program, mark: Option<u32> },
    /// Make the maker's word at the start of the program area invalid and restart: BOOT2 then
    /// starts the updater, which installs the stock package from the NAND.
    Updater,
}

fn blank(facts: &impl Facts, at: u32) -> bool {
    (0..4).all(|i| facts.word(at + 4 * i) == BLANK)
}

/// The next unused record for a start of io-local. The first is the one io-local itself reads.
pub fn io_local_try(facts: &impl Facts) -> Option<u32> {
    (0..IO_LOCAL_LIMIT).map(|n| place::IO_LOCAL_TRIES + n * 0x200).find(|&at| blank(facts, at))
}

/// Tries used since io-local last ran well for a minute. A half-written record counts.
pub fn io_local_tries_used(facts: &impl Facts) -> u32 {
    (0..IO_LOCAL_LIMIT).filter(|n| !blank(facts, place::IO_LOCAL_TRIES + n * 0x200)).count() as u32
}

/// Starts of this copy since it last reported itself well, and the next unused record.
pub fn starts(facts: &impl Facts, copy: Copy) -> (u32, Option<u32>) {
    let used = (0..MARKS).find(|n| blank(facts, copy.starts_at() + n * 16)).unwrap_or(MARKS);
    (used, (used < MARKS).then(|| copy.starts_at() + used * 16))
}

pub fn package_ready(facts: &impl Facts) -> bool {
    facts.word(place::PACKAGE) == PACKAGE_READY[0] && facts.word(place::PACKAGE + 4) == PACKAGE_READY[1]
}

pub fn restoring(facts: &impl Facts) -> bool {
    facts.word(place::RESTORING) == RESTORING[0] && facts.word(place::RESTORING + 4) == RESTORING[1]
}

/// The copy that was given the next start.
pub fn turn(facts: &impl Facts) -> Option<Copy> {
    [Copy::A, Copy::B].into_iter().find(|copy| [facts.word(place::TURN), facts.word(place::TURN + 4)] == copy.turn())
}

pub fn choose(facts: &mut impl Facts) -> Choice {
    // 0. The recovery gave the next start away: one start, whatever comes of it. The record is used
    //    up before, so a copy that does not work costs this one start and the rules below go on.
    if !facts.writing_fails()
        && let Some(copy) = turn(facts)
        && facts.whole(Program::Recovery(copy))
    {
        return Choice::Start { program: Program::Recovery(copy), mark: Some(place::TURN) };
    }
    // 1. io-local, while it has a try left. Without a working record it could fail for ever.
    if !facts.writing_fails()
        && let Some(mark) = io_local_try(facts)
        && facts.whole(Program::IoLocal)
    {
        return Choice::Start { program: Program::IoLocal, mark: Some(mark) };
    }
    // 2. A recovery copy that has not failed too often.
    let start = |facts: &mut _, copy| {
        let mark = if Facts::writing_fails(facts) { None } else { starts(facts, copy).1 };
        Choice::Start { program: Program::Recovery(copy), mark }
    };
    let (a, b) = (starts(facts, Copy::A).0, starts(facts, Copy::B).0);
    for (copy, used) in [(Copy::A, a), (Copy::B, b)] {
        if used < START_LIMIT && facts.whole(Program::Recovery(copy)) {
            return start(facts, copy);
        }
    }
    // 3. Back to stock, if there is a stock to go back to.
    if !UPDATER_NEEDS_PACKAGE || package_ready(facts) {
        return Choice::Updater;
    }
    // 4. The updater without a package only charges, for good. Anything whole is better than that,
    //    the copy with the fewest starts first, so the two take turns.
    let first = if b < a { Copy::B } else { Copy::A };
    for copy in [first, first.other()] {
        if facts.whole(Program::Recovery(copy)) {
            return start(facts, copy);
        }
    }
    if facts.whole(Program::IoLocal) {
        return Choice::Start { program: Program::IoLocal, mark: None };
    }
    Choice::Updater
}

/// What the recovery program may do next, for each thing it can be asked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Request {
    /// Try io-local again.
    StartIoLocal,
    /// Install the stock package that lies on the NAND.
    BackToStock,
    /// Write that package to the program area ourselves.
    WriteStock,
    /// Write a new copy of the recovery program.
    Replace(Copy),
    /// Give the other copy the next start: the way to prove a new one, and to have this one replaced.
    StartOther,
}

/// `running` is the copy that asks; `proven` says it has reached the phone during this start.
pub fn allowed(facts: &mut impl Facts, running: Copy, proven: bool, request: Request) -> bool {
    match request {
        Request::StartIoLocal => facts.whole(Program::IoLocal),
        Request::BackToStock => package_ready(facts),
        // Copy B lies where stock goes.
        Request::WriteStock => running == Copy::A && package_ready(facts),
        // Never the copy that runs, and never the other one before this one is known to work, whole on
        // the flash, and has all its starts: from the first erase on it is the only one there is.
        // Not while stock is being written back: that goes over copy B, and is copy A's to finish.
        Request::Replace(copy) => {
            copy != running && proven && !restoring(facts) && starts(facts, running).0 == 0 && facts.whole(Program::Recovery(running))
        }
        Request::StartOther => proven && !restoring(facts) && facts.whole(Program::Recovery(running.other())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default, Clone)]
    struct Flash {
        words: HashMap<u32, u32>,
        whole: Vec<Program>,
        failing: bool,
    }

    impl Facts for Flash {
        fn word(&self, offset: u32) -> u32 {
            *self.words.get(&offset).unwrap_or(&BLANK)
        }
        fn whole(&mut self, program: Program) -> bool {
            self.whole.contains(&program)
        }
        fn writing_fails(&self) -> bool {
            self.failing
        }
    }

    const A: Program = Program::Recovery(Copy::A);
    const B: Program = Program::Recovery(Copy::B);
    const IO: Program = Program::IoLocal;

    impl Flash {
        fn with(whole: &[Program]) -> Self {
            Self { whole: whole.to_vec(), ..Self::default() }
        }
        fn package(mut self) -> Self {
            self.words.extend([(place::PACKAGE, PACKAGE_READY[0]), (place::PACKAGE + 4, PACKAGE_READY[1])]);
            self
        }
        /// Starts what is chosen, over and over, as if none of it ever reported itself well.
        fn run(&mut self, times: usize) -> Vec<Option<Program>> {
            (0..times)
                .map(|_| match choose(self) {
                    Choice::Start { program, mark } => {
                        if let Some(at) = mark {
                            assert_eq!(self.word(at), BLANK);
                            self.words.insert(at, 0);
                        }
                        Some(program)
                    }
                    Choice::Updater => None,
                })
                .collect()
        }
    }

    #[test]
    fn everything_fails_in_turn_and_stock_comes_last() {
        let seen = Flash::with(&[IO, A, B]).package().run(20);
        assert!(seen[..2].iter().all(|p| *p == Some(IO)));
        assert!(seen[2..10].iter().all(|p| *p == Some(A)));
        assert!(seen[10..18].iter().all(|p| *p == Some(B)));
        assert_eq!(seen[18], None);
    }

    #[test]
    fn without_a_package_the_two_copies_take_turns_for_ever() {
        let mut flash = Flash::with(&[IO, A, B]);
        flash.run(18);
        if !UPDATER_NEEDS_PACKAGE {
            return assert_eq!(flash.run(4), [None; 4]);
        }
        assert_eq!(flash.run(4), [Some(A), Some(B), Some(A), Some(B)]);
        assert!(flash.run(3000).iter().all(|p| *p == Some(A) || *p == Some(B)));
    }

    #[test]
    fn a_damaged_image_is_never_started() {
        for bits in 0..8 {
            for package in [false, true] {
                let whole: Vec<_> = [IO, A, B].into_iter().enumerate().filter(|(i, _)| bits >> i & 1 == 1).map(|p| p.1).collect();
                let mut flash = Flash::with(&whole);
                if package {
                    flash = flash.package();
                }
                for start in flash.run(1200) {
                    match start {
                        Some(program) => assert!(whole.contains(&program)),
                        None => assert!(package || !UPDATER_NEEDS_PACKAGE || whole.is_empty()),
                    }
                }
            }
        }
    }

    #[test]
    fn a_half_written_record_counts_as_used() {
        for torn in [0, 1, 0x7FFF_FFFF, 0xFFFF_0000] {
            let mut flash = Flash::with(&[IO, A, B]);
            flash.words.insert(place::IO_LOCAL_TRIES + 4, torn);
            assert_eq!(io_local_try(&flash), Some(place::IO_LOCAL_TRIES + 0x200));
            flash.words.insert(place::IO_LOCAL_TRIES + 0x20C, torn);
            assert_eq!(flash.run(1), [Some(A)]);
        }
    }

    #[test]
    fn a_half_written_package_record_is_none() {
        for words in [[PACKAGE_READY[0], BLANK], [BLANK, PACKAGE_READY[1]], [0, PACKAGE_READY[1]], [PACKAGE_READY[0], 0]] {
            let mut flash = Flash::with(&[]);
            flash.words.extend([(place::PACKAGE, words[0]), (place::PACKAGE + 4, words[1])]);
            assert!(!package_ready(&flash));
        }
    }

    #[test]
    fn a_half_written_mark_for_the_restore_is_none() {
        for (words, is) in [(RESTORING, true), ([RESTORING[0], BLANK], false), ([BLANK, RESTORING[1]], false), ([0, 0], false)] {
            let mut flash = Flash::with(&[A]);
            flash.words.extend([(place::RESTORING, words[0]), (place::RESTORING + 4, words[1])]);
            assert_eq!(restoring(&flash), is);
            assert!(!package_ready(&flash));
        }
    }

    #[test]
    fn when_writing_fails_the_recovery_starts_without_a_record() {
        let mut flash = Flash { failing: true, ..Flash::with(&[IO, A, B]) };
        assert_eq!(choose(&mut flash), Choice::Start { program: A, mark: None });
    }

    #[test]
    fn a_well_start_gives_the_tries_back() {
        let mut flash = Flash::with(&[IO, A, B]);
        flash.run(2);
        flash.words.retain(|at, _| !(place::IO_LOCAL_TRIES..place::IO_LOCAL_TRIES + place::SECTOR).contains(at));
        assert_eq!(flash.run(1), [Some(IO)]);
    }

    #[test]
    fn nothing_overlaps() {
        let mut areas = vec![
            (place::SWITCHER, place::SWITCHER_SIZE), (place::IO_LOCAL_TRIES, place::SECTOR), (place::STARTS_A, place::SECTOR),
            (place::STARTS_B, place::SECTOR), (place::PACKAGE, place::SECTOR), (place::FIRST_SECTOR, place::SECTOR),
            (place::TURN, place::SECTOR),
            (0xA9_A000, 0x2000),  // the switcher of today
            (0xB5_A000, 0x96000), // the radio firmware
            (0xBF_C000, 0x4000),  // the end of the maker's program area
            (0xD5_0000, 0x2B_0000), // the maker's logs, data and factory areas
        ];
        for program in [IO, A, B] {
            areas.push((program.image().base, program.image().size));
        }
        areas.sort();
        for pair in areas.windows(2) {
            assert!(pair[0].0 + pair[0].1 <= pair[1].0, "{:#x?}", pair);
        }
        assert!(areas.iter().all(|a| a.0 % place::SECTOR == 0));
    }

    #[test]
    fn a_copy_is_only_replaced_by_the_other_one_once_that_one_works() {
        let mut flash = Flash::with(&[A, B]);
        assert!(!allowed(&mut flash, Copy::A, true, Request::Replace(Copy::A)));
        assert!(!allowed(&mut flash, Copy::A, false, Request::Replace(Copy::B)));
        assert!(allowed(&mut flash, Copy::A, true, Request::Replace(Copy::B)));
        assert!(!allowed(&mut flash, Copy::A, true, Request::BackToStock));
        assert!(!allowed(&mut flash, Copy::A, true, Request::StartIoLocal));
        let mut flash = Flash::with(&[IO]).package();
        assert!(allowed(&mut flash, Copy::B, false, Request::BackToStock));
        assert!(allowed(&mut flash, Copy::B, false, Request::StartIoLocal));
        assert!(allowed(&mut flash, Copy::A, false, Request::WriteStock));
        assert!(!allowed(&mut flash, Copy::B, true, Request::WriteStock), "it would write over itself");
        assert!(!allowed(&mut Flash::with(&[A, B]), Copy::A, true, Request::WriteStock));
    }

    #[test]
    fn a_copy_is_not_replaced_by_one_that_could_not_take_over() {
        for running in [Copy::A, Copy::B] {
            let replace = Request::Replace(running.other());
            let me = Program::Recovery(running);
            assert!(allowed(&mut Flash::with(&[me]), running, true, replace), "the other one may be missing");
            assert!(!allowed(&mut Flash::with(&[Program::Recovery(running.other())]), running, true, replace), "not whole on the flash");
            let mut flash = Flash::with(&[me]);
            flash.words.insert(running.starts_at() + 12, 0);
            assert!(!allowed(&mut flash, running, true, replace), "a start of its own is used up");
            for request in [replace, Request::StartOther] {
                let mut flash = Flash::with(&[A, B]);
                assert!(allowed(&mut flash, running, true, request));
                assert!(!allowed(&mut flash, running, false, request));
                flash.words.extend([(place::RESTORING, RESTORING[0]), (place::RESTORING + 4, RESTORING[1])]);
                assert!(!allowed(&mut flash, running, true, request), "stock is being written back");
            }
            assert!(!allowed(&mut Flash::with(&[me, IO]), running, true, Request::StartOther));
        }
    }

    #[test]
    fn a_start_given_away_is_for_one_start_only() {
        for copy in [Copy::A, Copy::B] {
            for io_local in [false, true] {
                let mut flash = Flash::with(if io_local { &[IO, A, B] } else { &[A, B] });
                let usual = flash.clone().run(4);
                flash.words.extend([(place::TURN, copy.turn()[0]), (place::TURN + 4, copy.turn()[1])]);
                // `run` wants a blank record: this one is not, so the first start is made by hand.
                let given = Choice::Start { program: Program::Recovery(copy), mark: Some(place::TURN) };
                assert_eq!(choose(&mut flash), given);
                let mut failing = Flash { failing: true, ..flash.clone() };
                assert_eq!(choose(&mut failing), Choice::Start { program: A, mark: None }, "it cannot be used up");
                let mut damaged = flash.clone();
                damaged.whole.retain(|p| *p != Program::Recovery(copy));
                assert_ne!(choose(&mut damaged), given);
                flash.words.insert(place::TURN, 0);
                assert_eq!(flash.run(4), usual, "and then as if it had not been");
            }
        }
        for words in [[Copy::B.turn()[0], BLANK], [BLANK, Copy::B.turn()[1]], [0, Copy::B.turn()[1]], [Copy::A.turn()[0], Copy::B.turn()[1]]] {
            let mut flash = Flash::with(&[A, B]);
            flash.words.extend([(place::TURN, words[0]), (place::TURN + 4, words[1])]);
            assert_eq!(turn(&flash), None);
        }
    }

    #[test]
    fn a_new_copy_that_never_works_hands_back_to_the_old_one() {
        // A wrote a new B and gave it the next start. B is whole and does nothing right.
        for package in [false, true] {
            let mut flash = Flash::with(&[A, B]);
            if package {
                flash = flash.package();
            }
            flash.words.extend([(place::TURN, 0), (place::TURN + 4, Copy::B.turn()[1])]);
            assert_eq!(flash.run(8), [Some(A); 8]);
        }
    }

    #[test]
    fn io_locals_tries_are_counted_as_the_switcher_takes_them() {
        let mut flash = Flash::with(&[IO, A]);
        for used in 0..3 {
            assert_eq!(io_local_tries_used(&flash), used);
            assert_eq!(io_local_try(&flash).is_none(), used == IO_LOCAL_LIMIT);
            flash.run(1);
        }
        let mut flash = Flash::with(&[IO]);
        flash.words.insert(place::IO_LOCAL_TRIES + 8, 0x7FFF_FFFF);
        assert_eq!(io_local_tries_used(&flash), 1, "a half-written one counts");
        flash.words.insert(place::IO_LOCAL_TRIES + 0x100, 0);
        assert_eq!(io_local_tries_used(&flash), 1, "io-local's notes in the same sector do not");
    }
}
