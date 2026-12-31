//! Recovery A writes stock's program back itself, in an order in which a power cut at any moment
//! leaves something that starts and goes on.
//!
//! First everything but the first sector and the switcher's: the maker's word still stands, so
//! BOOT2 starts the first sector, that the switcher, that recovery A, and that this again. Sectors
//! that are right already are passed over. Then the word is cleared: from here a cut leads to the
//! maker's updater, which installs the same package. Then the last two sectors, a look at all of it,
//! and the word.
//!
//! Every step is put to the plan checker, and it refuses them all without the owner's approval for
//! the maker's program area.
#![cfg_attr(not(test), no_std)]

/// One recovery copy writes the other.
pub mod replace;

use recovery_choice::place::{FIRST_SECTOR, SECTOR, SWITCHER};
use recovery_package::{Known, md5::Md5};
use recovery_plan::{Approval, Checker, MAKERS_PROGRAM, RESTORE, Refusal, Step};

const S: usize = SECTOR as usize;
const PAGE: usize = 512;
const MAGIC: u32 = 0xBE57_EC1C;
/// What a sector gets before it counts as broken.
const TRIES: u32 = 3;

pub trait Flash {
    fn erase(&mut self, sector: u32) -> bool;
    /// At most one page of 512 bytes. Only ever clears bits.
    fn program(&mut self, at: u32, data: &[u8]) -> bool;
    fn is(&self, at: u32, data: &[u8]) -> bool;
    fn read(&self, at: u32, to: &mut [u8]);
    /// Called for every sector: the watchdog and the charger want their share.
    fn alive(&mut self);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    /// Not a program that ends in the switcher's sector, as stock's does.
    Size,
    /// The pieces were not whole sectors in order, or the program does not start blank.
    Pieces,
    Plan(Refusal),
    /// This sector does not take what is written to it.
    Broken(u32),
    /// What was read from the package is not what was checked.
    Sum,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Now {
    More,
    /// All of stock is there, and its word: a restart starts it.
    Done,
}

/// `cleared`: the maker's word is gone already, so a restart starts the updater.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Stopped {
    pub why: Why,
    pub cleared: bool,
}

/// Memory for the job: too much for a stack.
pub struct Space {
    first: [u8; S],
    sector: [u8; S],
}

impl Space {
    pub const fn new() -> Self {
        Self { first: [0; S], sector: [0; S] }
    }
}

impl Default for Space {
    fn default() -> Self {
        Self::new()
    }
}

pub struct Restore<'a> {
    known: Known<'a>,
    plan: Checker<'a>,
    space: &'a mut Space,
    sum: Md5,
    have: u32,
    cleared: bool,
}

/// The approval without which nothing here runs. `words` are the owner's, with a date.
pub const fn approval(words: &str) -> Approval<'_> {
    Approval { place: MAKERS_PROGRAM, words }
}

impl<'a> Restore<'a> {
    pub fn new(known: Known<'a>, approvals: &'a [Approval<'a>], space: &'a mut Space) -> Result<Self, Why> {
        let last = SWITCHER - FIRST_SECTOR;
        if known.size <= last || known.size > last + SECTOR {
            return Err(Why::Size);
        }
        let mut plan = Checker::new(RESTORE, approvals).map_err(Why::Plan)?;
        // Ask for all of it now: a refusal half way would leave half of it written.
        for at in (FIRST_SECTOR..=SWITCHER).step_by(S) {
            plan.step(Step::NorErase { at, size: SECTOR }).map_err(Why::Plan)?;
            plan.step(Step::NorProgram { at, size: SECTOR }).map_err(Why::Plan)?;
        }
        Ok(Self { known, plan, space, sum: Md5::default(), have: 0, cleared: false })
    }

    /// The next sector of the file; the last one may be shorter.
    pub fn next(&mut self, flash: &mut impl Flash, piece: &[u8]) -> Result<Now, Stopped> {
        self.take(flash, piece).map_err(|why| Stopped { why, cleared: self.cleared })
    }

    fn take(&mut self, flash: &mut impl Flash, piece: &[u8]) -> Result<Now, Why> {
        flash.alive();
        if piece.is_empty() || piece.len() != (self.known.size - self.have).min(SECTOR) as usize {
            return Err(Why::Pieces);
        }
        self.sum.add(piece);
        let at = FIRST_SECTOR + self.have;
        self.have += piece.len() as u32;
        if at == FIRST_SECTOR {
            self.space.first.copy_from_slice(piece);
            return if piece[..4] == [0xFF; 4] { Ok(Now::More) } else { Err(Why::Pieces) };
        }
        self.space.sector.fill(0xFF);
        self.space.sector[..piece.len()].copy_from_slice(piece);
        if at < SWITCHER {
            write(&mut self.plan, flash, at, &self.space.sector, false)?;
            return Ok(Now::More);
        }
        // The last piece. Until here nothing was lost; from here on the updater is the way back.
        if core::mem::take(&mut self.sum).end() != self.known.md5 {
            return Err(Why::Sum);
        }
        self.word(flash, 0)?;
        write(&mut self.plan, flash, SWITCHER, &self.space.sector, false)?;
        write(&mut self.plan, flash, FIRST_SECTOR, &self.space.first, false)?;
        self.look(flash)?;
        self.word(flash, MAGIC)?;
        Ok(Now::Done)
    }

    /// The maker's word: cleared before the last sectors, set when all is right.
    fn word(&mut self, flash: &mut impl Flash, word: u32) -> Result<(), Why> {
        let line = [word.to_le_bytes(), [0xFF; 4], [0xFF; 4], [0xFF; 4]];
        self.plan.step(Step::NorProgram { at: FIRST_SECTOR, size: 16 }).map_err(Why::Plan)?;
        let written = flash.program(FIRST_SECTOR, line.as_flattened());
        // Even a failed write may have cleared a bit of it.
        self.cleared = !(written && word == MAGIC);
        if written && flash.is(FIRST_SECTOR, &line[0]) { Ok(()) } else { Err(Why::Broken(FIRST_SECTOR)) }
    }

    /// All of it as it lies on the flash, once more.
    fn look(&mut self, flash: &mut impl Flash) -> Result<(), Why> {
        let mut sum = Md5::default();
        for at in (0..self.known.size).step_by(S) {
            flash.alive();
            let piece = &mut self.space.sector[..(self.known.size - at).min(SECTOR) as usize];
            flash.read(FIRST_SECTOR + at, piece);
            sum.add(piece);
        }
        if sum.end() == self.known.md5 { Ok(()) } else { Err(Why::Sum) }
    }
}

/// `backwards`: the last page of the sector first.
fn write(plan: &mut Checker, flash: &mut impl Flash, at: u32, data: &[u8; S], backwards: bool) -> Result<(), Why> {
    let mut tries = 0;
    while !flash.is(at, data) {
        if tries == TRIES {
            return Err(Why::Broken(at));
        }
        tries += 1;
        plan.step(Step::NorErase { at, size: SECTOR }).map_err(Why::Plan)?;
        if !flash.erase(at) {
            continue;
        }
        for n in 0..S / PAGE {
            let from = if backwards { S - PAGE - n * PAGE } else { n * PAGE };
            let (page, at) = (&data[from..from + PAGE], at + from as u32);
            if page.iter().any(|byte| *byte != 0xFF) {
                plan.step(Step::NorProgram { at, size: PAGE as u32 }).map_err(Why::Plan)?;
                if !flash.program(at, page) {
                    break; // the look at the sector decides
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_package_and_io_locals_sound_agree_where_they_meet() {
        assert_eq!(recovery_plan::STAGED, recovery_plan::Place::Nand(465, recovery_choice::PACKAGE_END_BLOCK));
    }

    const SIZE: usize = 0x90_8A40; // stock 1.0.8.22's
    const WORDS: &str = "nobody, a test on the PC";

    /// Stops for good at change number `cut`, which only half happens.
    struct Chip {
        nor: Vec<u8>,
        changes: Vec<(bool, u32)>,
        cut: Option<usize>,
        /// A sector that loses a bit of whatever is written to it.
        bad: Option<u32>,
    }

    impl Chip {
        fn new() -> Self {
            let mut nor = vec![0x5A; 0x100_0000];
            nor[FIRST_SECTOR as usize..][..4].copy_from_slice(&MAGIC.to_le_bytes());
            Self { nor, changes: vec![], cut: None, bad: None }
        }
        fn change(&mut self, erase: bool, at: u32, data: &[u8]) -> bool {
            if self.cut.is_some_and(|cut| self.changes.len() >= cut) {
                return false;
            }
            self.changes.push((erase, at));
            let half = self.cut == Some(self.changes.len());
            let to = &mut self.nor[at as usize..][..data.len()];
            for (n, (old, new)) in to.iter_mut().zip(data).enumerate() {
                if !half || n < data.len() / 2 {
                    *old = if erase { 0xFF } else { *old & new };
                }
            }
            if !erase && self.bad == Some(at & !(SECTOR - 1)) {
                to[5] ^= 1;
            }
            !half
        }
    }

    impl Flash for Chip {
        fn erase(&mut self, sector: u32) -> bool {
            assert_eq!(sector % SECTOR, 0);
            self.change(true, sector, &[0; S])
        }
        fn program(&mut self, at: u32, data: &[u8]) -> bool {
            assert!(at as usize % PAGE + data.len() <= PAGE);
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

    /// Mostly blank, so that the changes can be counted off one by one.
    fn stock() -> Vec<u8> {
        let mut out = vec![0xFF; SIZE];
        for sector in [0, 1, 2, 500, 0x483, 0x484] {
            for (n, byte) in out[sector * S..].iter_mut().take(1700).enumerate().skip(4) {
                *byte = (n * 7 + sector) as u8;
            }
        }
        out
    }

    fn known(stock: &[u8]) -> Known<'static> {
        let mut sum = Md5::default();
        sum.add(stock);
        Known { name: "nuttx_ap.bin", size: stock.len() as u32, md5: sum.end() }
    }

    fn run(chip: &mut Chip, stock: &[u8], known: Known) -> Result<Now, Stopped> {
        let approvals = [approval(WORDS)];
        let mut space = Space::new();
        let mut restore = Restore::new(known, &approvals, &mut space).map_err(|why| Stopped { why, cleared: false })?;
        for piece in stock.chunks(S) {
            if restore.next(chip, piece)? == Now::Done {
                return Ok(Now::Done);
            }
        }
        Ok(Now::More)
    }

    fn word(chip: &Chip) -> u32 {
        u32::from_le_bytes(chip.nor[FIRST_SECTOR as usize..][..4].try_into().unwrap())
    }

    fn is_stock(chip: &Chip, stock: &[u8]) -> bool {
        word(chip) == MAGIC && chip.nor[FIRST_SECTOR as usize + 4..][..SIZE - 4] == stock[4..]
    }

    #[test]
    fn the_whole_of_it_and_nothing_else() {
        let (stock, mut chip) = (stock(), Chip::new());
        assert_eq!(run(&mut chip, &stock, known(&stock)), Ok(Now::Done));
        assert!(is_stock(&chip, &stock));
        assert!(chip.nor[..FIRST_SECTOR as usize].iter().all(|b| *b == 0x5A));
        assert!(chip.nor[0xA9_A000..].iter().all(|b| *b == 0x5A));
        // The word goes when all but the last two sectors are written, and comes back last.
        let word_changes: Vec<_> = chip.changes.iter().enumerate().filter(|(_, c)| **c == (false, FIRST_SECTOR)).map(|c| c.0).collect();
        assert_eq!(*word_changes.last().unwrap(), chip.changes.len() - 1);
        assert!(chip.changes[..word_changes[0]].iter().all(|c| (0x19_2000..0xA9_8000).contains(&c.1)));
        assert!(chip.changes[word_changes[0]..].iter().all(|c| c.1 < 0x19_2000 || c.1 >= 0xA9_8000));
    }

    #[test]
    fn a_cut_at_every_change_goes_on_from_there() {
        let stock = stock();
        let mut start = Chip::new();
        start.nor[FIRST_SECTOR as usize + S..0xA9_8000].fill(0xFF); // only the sectors with something in them change
        start.nor[0x19_2000..0x19_6000].fill(0); // recovery B
        let mut whole = Chip { nor: start.nor.clone(), ..Chip::new() };
        run(&mut whole, &stock, known(&stock)).unwrap();
        let clear = whole.changes.iter().position(|c| *c == (false, FIRST_SECTOR)).unwrap();
        for cut in 1..=whole.changes.len() {
            let mut chip = Chip { nor: start.nor.clone(), cut: Some(cut), ..Chip::new() };
            let _ = run(&mut chip, &stock, known(&stock));
            if cut <= clear {
                assert_eq!(word(&chip), MAGIC);
                assert_eq!(chip.nor[0x19_0004..0x19_2000], start.nor[0x19_0004..0x19_2000], "the first sector");
                assert_eq!(chip.nor[0xA9_8000..0xA9_A000], start.nor[0xA9_8000..0xA9_A000], "the switcher");
                chip.cut = None;
                assert_eq!(run(&mut chip, &stock, known(&stock)), Ok(Now::Done));
                assert!(is_stock(&chip, &stock));
            } else {
                assert!(word(&chip) != MAGIC || is_stock(&chip, &stock), "{cut}: the word stands over half a program");
            }
        }
    }

    #[test]
    fn nothing_without_the_owners_word() {
        let stock = stock();
        let mut space = Space::new();
        let refused = |approvals: &[Approval], space: &mut Space| matches!(Restore::new(known(&stock), approvals, space), Err(Why::Plan(_)));
        assert!(refused(&[], &mut space));
        assert!(refused(&[approval("")], &mut space));
        // For less than all of it.
        let less = Approval { place: recovery_plan::Place::Nor(0x19_2000, 0xA9_A000), words: WORDS };
        assert!(refused(&[less], &mut space));
        assert!(!refused(&[approval(WORDS)], &mut space));
    }

    #[test]
    fn another_file_stops_before_the_word_is_cleared() {
        let stock = stock();
        let mut other = stock.clone();
        other[SIZE - 9000] ^= 1;
        let mut chip = Chip::new();
        assert_eq!(run(&mut chip, &other, known(&stock)), Err(Stopped { why: Why::Sum, cleared: false }));
        assert_eq!(word(&chip), MAGIC);
        let started = [MAGIC.to_le_bytes().as_slice(), &stock[4..]].concat();
        assert_eq!(run(&mut Chip::new(), &started, known(&started)), Err(Stopped { why: Why::Pieces, cleared: false }));
        assert_eq!(run(&mut Chip::new(), &stock[..9000], known(&stock[..9000])), Err(Stopped { why: Why::Size, cleared: false }));
    }

    #[test]
    fn a_broken_sector_is_tried_three_times() {
        let stock = stock();
        for (bad, cleared) in [(0x19_2000, false), (0xA9_8000, true), (0x19_0000, true)] {
            let mut chip = Chip { bad: Some(bad), ..Chip::new() };
            assert_eq!(run(&mut chip, &stock, known(&stock)), Err(Stopped { why: Why::Broken(bad), cleared }));
            assert_ne!(word(&chip) == MAGIC, cleared);
            assert!(chip.changes.iter().filter(|c| **c == (true, bad)).count() <= 3);
        }
    }
}
