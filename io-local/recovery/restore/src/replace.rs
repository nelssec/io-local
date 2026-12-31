//! One recovery copy writes the other, in an order in which a power cut at any moment leaves the one
//! that writes whole and startable, and the other one either whole or refused by the switcher.
//!
//! The first sector of the old copy goes first, and with it the mark the switcher looks for. Then all the
//! others, then the first one again from its last page to its first, so the mark is the last thing written.
//! The checksum covers all of it as well. What the copy that writes needs to stand alone is asked before,
//! by `recovery_choice::allowed`.
use crate::{Flash, Now, S, Why, write};
use recovery_choice::{Copy, Program, place::SECTOR};
use recovery_plan::{Approval, COPY_B, Checker, REPLACE, Step};

/// The approval for the place of copy B. `words` are the owner's, with a date. Copy A needs none.
pub const fn approval(words: &str) -> Approval<'_> {
    Approval { place: COPY_B, words }
}

pub struct Replace<'a> {
    plan: Checker<'a>,
    image: &'a [u8],
    base: u32,
    round: u32,
    sector: &'a mut [u8; S],
}

/// Whether `image` is a whole recovery program made for the place of `copy`. A program for the other
/// place would be started where it was not linked, and never work.
pub fn made_for(copy: Copy, image: &[u8]) -> bool {
    let wanted = Program::Recovery(copy).image();
    let word = |at: usize| image.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    (0x400..=wanted.size as usize).contains(&image.len())
        && image.len().is_multiple_of(4)
        && word(0) == wanted.magic
        && word(8) as usize == image.len()
        && word(0x64) == 0x1000_0000 + wanted.base + 0x15
        && word(0x20) == sum(image)
}

/// CRC-32 over all but the sum itself, as the switcher takes it.
fn sum(image: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in image[..0x20].iter().chain(&image[0x24..]) {
        crc ^= *byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { crc >> 1 ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

impl<'a> Replace<'a> {
    pub fn new(copy: Copy, image: &'a [u8], approvals: &'a [Approval<'a>], sector: &'a mut [u8; S]) -> Result<Self, Why> {
        if !made_for(copy, image) {
            return Err(Why::Size);
        }
        let mut plan = Checker::new(REPLACE, approvals).map_err(Why::Plan)?;
        let base = Program::Recovery(copy).image().base;
        // Ask for all of it now: a refusal half way would leave the other copy half written.
        for at in (base..base + image.len() as u32).step_by(S) {
            plan.step(Step::NorErase { at, size: SECTOR }).map_err(Why::Plan)?;
            plan.step(Step::NorProgram { at, size: SECTOR }).map_err(Why::Plan)?;
        }
        Ok(Self { plan, image, base, round: 0, sector })
    }

    /// Calls of [`Self::next`] in all.
    pub fn rounds(&self) -> u32 {
        self.image.len().div_ceil(S) as u32 + 1
    }

    /// One sector. After an error the other copy is not whole and has to be sent again.
    pub fn next(&mut self, flash: &mut impl Flash) -> Result<Now, Why> {
        flash.alive();
        let last = self.rounds() - 1;
        let number = if self.round == last { 0 } else { self.round };
        self.sector.fill(0xFF);
        // In round 0 the first sector is only erased.
        if self.round > 0 {
            let piece = &self.image[number as usize * S..];
            let piece = &piece[..piece.len().min(S)];
            self.sector[..piece.len()].copy_from_slice(piece);
        }
        write(&mut self.plan, flash, self.base + number * SECTOR, self.sector, number == 0)?;
        self.round += 1;
        if self.round <= last {
            return Ok(Now::More);
        }
        flash.alive();
        if flash.is(self.base, self.image) { Ok(Now::Done) } else { Err(Why::Sum) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recovery_plan::Refusal;

    const WORDS: &str = "nobody, a test on the PC";

    fn image(copy: Copy, seed: u8, size: usize) -> Vec<u8> {
        let place = Program::Recovery(copy).image();
        let mut out: Vec<u8> = (0..size).map(|n| (n as u32).wrapping_mul(0x9E37_79B1).to_be_bytes()[0] ^ seed).collect();
        for (at, word) in [(0, place.magic), (8, size as u32), (0x64, 0x1000_0000 + place.base + 0x15)] {
            out[at..at + 4].copy_from_slice(&u32::to_le_bytes(word));
        }
        seal(&mut out);
        out
    }

    fn seal(image: &mut [u8]) {
        let sum = sum(image);
        image[0x20..0x24].copy_from_slice(&sum.to_le_bytes());
    }

    struct Chip {
        nor: Vec<u8>,
        changes: Vec<(bool, u32)>,
        /// At this change half of it happens, and then nothing more.
        cut: usize,
        bad: Option<u32>,
    }

    impl Chip {
        fn change(&mut self, erase: bool, at: u32, data: &[u8]) -> bool {
            if self.changes.len() >= self.cut {
                return false;
            }
            self.changes.push((erase, at));
            let half = self.cut == self.changes.len();
            for (n, new) in data.iter().enumerate().filter(|(n, _)| !half || n % 2 == 0) {
                let old = &mut self.nor[at as usize + n];
                *old = if erase { 0xFF } else { *old & new };
            }
            if !erase && self.bad == Some(at & !(SECTOR - 1)) {
                self.nor[at as usize + 5] ^= 1;
            }
            !half
        }
        /// What the switcher would make of a copy.
        fn whole(&self, copy: Copy) -> bool {
            let place = Program::Recovery(copy).image();
            let here = &self.nor[place.base as usize..][..place.size as usize];
            let size = u32::from_le_bytes(here[8..12].try_into().unwrap()) as usize;
            size <= here.len() && made_for(copy, &here[..size])
        }
    }

    impl Flash for Chip {
        fn erase(&mut self, sector: u32) -> bool {
            self.change(true, sector, &[0xFF; S])
        }
        fn program(&mut self, at: u32, data: &[u8]) -> bool {
            self.change(false, at, data)
        }
        fn is(&self, at: u32, data: &[u8]) -> bool {
            self.nor[at as usize..][..data.len()] == *data
        }
        fn read(&self, at: u32, to: &mut [u8]) {
            to.copy_from_slice(&self.nor[at as usize..][..to.len()]);
        }
        fn alive(&mut self) {}
    }

    fn glasses() -> Chip {
        let mut nor = vec![0x5A; 0x100_0000];
        for copy in [Copy::A, Copy::B] {
            let old = image(copy, 1, 50_000);
            nor[Program::Recovery(copy).image().base as usize..][..old.len()].copy_from_slice(&old);
        }
        Chip { nor, changes: vec![], cut: usize::MAX, bad: None }
    }

    fn run(chip: &mut Chip, copy: Copy, new: &[u8]) -> Result<Now, Why> {
        let (approvals, mut sector) = ([approval(WORDS)], [0; S]);
        let mut replace = Replace::new(copy, new, &approvals, &mut sector)?;
        for round in 1.. {
            if replace.next(chip)? == Now::Done {
                assert_eq!(round, replace.rounds());
                return Ok(Now::Done);
            }
        }
        unreachable!()
    }

    #[test]
    fn all_of_it_and_nothing_beside_it() {
        for copy in [Copy::A, Copy::B] {
            for size in [0x400, 8192, 8196, 30_000, 70_004, 0x4_0000] {
                let (mut chip, before, new) = (glasses(), glasses(), image(copy, 9, size));
                assert_eq!(run(&mut chip, copy, &new), Ok(Now::Done));
                let base = Program::Recovery(copy).image().base as usize;
                assert_eq!(chip.nor[base..base + size], new);
                assert!(chip.whole(copy) && chip.whole(copy.other()));
                assert!(chip.nor[..base] == before.nor[..base]);
                let end = base + size.next_multiple_of(S);
                assert!(chip.nor[end..] == before.nor[end..]);
                assert_eq!(chip.changes[0], (true, base as u32), "the old mark goes first");
                assert_eq!(*chip.changes.last().unwrap(), (false, base as u32), "the new one comes last");
            }
        }
    }

    #[test]
    fn a_cut_at_every_change_leaves_the_writer_and_no_half_copy() {
        for copy in [Copy::A, Copy::B] {
            let new = image(copy, 9, 60_000);
            let mut all = glasses();
            run(&mut all, copy, &new).unwrap();
            for cut in 1..=all.changes.len() {
                let mut chip = Chip { cut, ..glasses() };
                let _ = run(&mut chip, copy, &new);
                assert!(chip.whole(copy.other()));
                assert!(!chip.whole(copy) || chip.is(Program::Recovery(copy).image().base, &new), "{cut}");
                // Sent once more, it goes through.
                chip.cut = usize::MAX;
                assert_eq!(run(&mut chip, copy, &new), Ok(Now::Done));
                assert!(chip.whole(copy));
            }
        }
    }

    #[test]
    fn only_a_program_made_for_that_place() {
        for copy in [Copy::A, Copy::B] {
            let good = image(copy, 9, 20_000);
            assert!(made_for(copy, &good));
            assert!(!made_for(copy.other(), &good), "the other place");
            for (at, word) in [(0, 0x4F52_4E47), (0, u32::MAX), (8, 19_996), (0x64, 0x10A9_C015)] {
                let mut bad = good.clone();
                bad[at..at + 4].copy_from_slice(&u32::to_le_bytes(word));
                seal(&mut bad);
                assert!(!made_for(copy, &bad), "{at:x}");
            }
            for at in (0..good.len()).step_by(977).chain([0x20]) {
                let mut bad = good.clone();
                bad[at] ^= 8;
                assert!(!made_for(copy, &bad), "{at:x}");
            }
            for size in [0, 4, 0x3FC, 19_996, 19_998] {
                assert!(!made_for(copy, &good[..size]), "{size}");
            }
            assert!(!made_for(copy, &image(copy, 9, 0x4_0004)), "too long");
            let mut chip = glasses();
            assert_eq!(run(&mut chip, copy.other(), &good), Err(Why::Size));
            assert!(chip.changes.is_empty());
        }
    }

    #[test]
    fn copy_b_needs_the_owners_word_and_copy_a_does_not() {
        let mut sector = [0; S];
        let (a, b) = (image(Copy::A, 9, 20_000), image(Copy::B, 9, 20_000));
        assert!(Replace::new(Copy::A, &a, &[], &mut sector).is_ok());
        assert!(matches!(Replace::new(Copy::B, &b, &[], &mut sector), Err(Why::Plan(Refusal::Protected(_)))));
        for words in ["", "  "] {
            assert!(matches!(Replace::new(Copy::B, &b, &[approval(words)], &mut sector), Err(Why::Plan(Refusal::Approval))));
        }
        assert!(Replace::new(Copy::B, &b, &[approval(WORDS)], &mut sector).is_ok());
    }

    #[test]
    fn a_broken_sector_leaves_no_copy_that_looks_right() {
        for at in [0, 2, 7] {
            let bad = Program::Recovery(Copy::A).image().base + at * SECTOR;
            let mut chip = Chip { bad: Some(bad), ..glasses() };
            assert_eq!(run(&mut chip, Copy::A, &image(Copy::A, 9, 60_000)), Err(Why::Broken(bad)));
            assert!(!chip.whole(Copy::A) && chip.whole(Copy::B));
        }
    }
}
