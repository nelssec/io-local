//! May this list of flash writes be carried out?
//!
//! For each stage of `study-recovery-program.md` (section 4) there is a list of places it may
//! change. Everything else is refused, most of all what cannot be brought back: the bootloader, the
//! maker's updater, the factory's data. The owner can open one place at a time, by name.
//!
//! The same code runs on the PC over a whole plan and in the program that writes, step by step.
//! It says where a plan writes. It does not say that what is written there is right.
#![cfg_attr(not(test), no_std)]

/// Bytes on the NOR or blocks on the NAND, `from..to`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    Nor(u32, u32),
    Nand(u32, u32),
}

impl Place {
    const fn covers(self, other: Self) -> bool {
        match (self, other) {
            (Self::Nor(a, b), Self::Nor(c, d)) | (Self::Nand(a, b), Self::Nand(c, d)) => a <= c && d <= b,
            _ => false,
        }
    }
    const fn touches(self, other: Self) -> bool {
        match (self, other) {
            (Self::Nor(a, b), Self::Nor(c, d)) | (Self::Nand(a, b), Self::Nand(c, d)) => a < d && c < b,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    NorErase { at: u32, size: u32 },
    NorProgram { at: u32, size: u32 },
    NandErase { block: u32 },
    NandProgram { page: u32 },
}

pub const NOR_SIZE: u32 = 0x100_0000;
pub const NAND_BLOCKS: u32 = 1024;
/// The two flash chips side by side erase this much at least, whatever was asked for.
pub const SECTOR: u32 = 0x2000;

impl Step {
    /// What it changes, `None` if there is no such place. An erase is taken as the whole sectors.
    pub const fn place(self) -> Option<Place> {
        match self {
            Self::NorErase { at, size } | Self::NorProgram { at, size } => {
                if size == 0 || at >= NOR_SIZE || size > NOR_SIZE - at {
                    return None;
                }
                let end = at + size;
                Some(match self {
                    Self::NorErase { .. } => Place::Nor(at / SECTOR * SECTOR, end.div_ceil(SECTOR) * SECTOR),
                    _ => Place::Nor(at, end),
                })
            }
            Self::NandErase { block } if block < NAND_BLOCKS => Some(Place::Nand(block, block + 1)),
            Self::NandProgram { page } if page < NAND_BLOCKS * 64 => Some(Place::Nand(page / 64, page / 64 + 1)),
            _ => None,
        }
    }
}

/// Never, in any plan, and no approval opens it: nothing we have could put it right again.
pub const NEVER: [(&str, Place); 5] = [
    ("the bootloader", Place::Nor(0, 0x4_0000)),
    ("the maker's updater, slot A (BOOT2)", Place::Nor(0x4_0000, 0xE_0000)),
    ("the maker's updater, slot B (BOOT2)", Place::Nor(0xE_0000, 0x18_0000)),
    ("the factory calibration", Place::Nor(0xFF_2000, 0xFF_4000)),
    ("the pairing keys and the maker's factory data", Place::Nor(0xFF_8000, NOR_SIZE)),
];

/// Never without the owner's word for exactly this place.
pub const PROTECTED: [(&str, Place); 4] = [
    // Also where recovery B, the new switcher and the start word go: each needs its own approval.
    ("the maker's main program", MAKERS_PROGRAM),
    ("the NAND's block table", Place::Nand(0, 1)),
    ("stock's own files on the NAND", Place::Nand(1, 465)),
    ("the NAND's spare blocks", Place::Nand(1004, NAND_BLOCKS)),
];

const IO_LOCAL: Place = Place::Nor(0xA9_C000, 0xB5_A000);
const IO_LOCAL_TRIES: Place = Place::Nor(0xBF_A000, 0xBF_C000);
/// Above it io-local keeps sound, and in blocks 996 to 1003 its settings and dashboards.
pub const STAGED: Place = Place::Nand(465, 657);
/// What the maker's updater erases and writes for its main program: seen in the emulator.
pub const MAKERS_PROGRAM: Place = Place::Nor(0x19_0000, 0xA9_A000);
const MAKERS_FLAG: Place = Place::Nor(0x18_8000, 0x19_0000);
/// Recovery B, in the maker's area.
pub const COPY_B: Place = Place::Nor(0x19_2000, 0x1D_2000);

/// The stage in which recovery A writes stock back itself.
pub const RESTORE: u8 = 7;
/// The stage in which one recovery copy writes the other. Copy B needs the owner's word: [`COPY_B`].
pub const REPLACE: u8 = 8;
pub const LAST_STAGE: u8 = REPLACE;

/// What each stage may change without a word for the single place.
const fn stage(number: u8) -> &'static [Place] {
    match number {
        // 1: the recovery in io-local's own place.
        1 => &[IO_LOCAL, IO_LOCAL_TRIES],
        // 2: the stock package on the NAND.
        2 => &[STAGED],
        // 3 and 4: what the maker's updater does, next to its main program.
        3 | 4 => &[MAKERS_FLAG],
        // 5: the switch. Recovery B, the new switcher and the start word lie in the maker's area.
        5 => &[
            IO_LOCAL_TRIES,
            Place::Nor(0xD0_0000, 0xD5_0000), // recovery A, its records, a spare sector for the one-bit test
        ],
        // 6: io-local. The room stock leaves needs an approval too.
        6 => &[IO_LOCAL, IO_LOCAL_TRIES],
        // 8: recovery A by recovery B, and the records of both.
        8 => &[Place::Nor(0xD0_0000, 0xD4_8000)],
        // 7: recovery A writes stock back itself. Nothing but what the owner approved.
        // 0: at the desk, nothing.
        _ => &[],
    }
}

/// The word through which the maker's first sector starts a switcher.
pub const START_WORD: Place = Place::Nor(0x19_0064, 0x19_0068);

/// The owner allowed one place, for one plan.
#[derive(Clone, Copy, Debug)]
pub struct Approval<'a> {
    pub place: Place,
    /// When and in which words, for whoever reads the plan later.
    pub words: &'a str,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refusal {
    NoSuchStage,
    /// No such address on the chip, or nothing to write.
    NoSuchPlace,
    /// Protected, and no approval names it, or none could.
    Protected(&'static str),
    /// Not on the list of this stage.
    NotInThisStage,
    /// The sector with the start word: in stage 5 it is only programmed, whatever the owner approved.
    EraseNotAllowed,
    /// An approval without words, for nothing, for a place in [`NEVER`], or across the border of a
    /// protected place: it has to name one place, so that "everything" cannot be approved by accident.
    Approval,
    /// The start word changed before the last step of stage 5.
    StartWordNotLast,
}

pub struct Checker<'a> {
    stage: u8,
    approvals: &'a [Approval<'a>],
    switched: bool,
}

impl<'a> Checker<'a> {
    pub fn new(stage: u8, approvals: &'a [Approval<'a>]) -> Result<Self, Refusal> {
        if stage > LAST_STAGE {
            return Err(Refusal::NoSuchStage);
        }
        for approval in approvals {
            let (from, to, end) = match approval.place {
                Place::Nor(from, to) => (from, to, NOR_SIZE),
                Place::Nand(from, to) => (from, to, NAND_BLOCKS),
            };
            let across = PROTECTED.iter().any(|(_, p)| p.touches(approval.place) && !p.covers(approval.place));
            let never = NEVER.iter().any(|(_, p)| p.touches(approval.place));
            if approval.words.trim().is_empty() || from >= to || to > end || across || never {
                return Err(Refusal::Approval);
            }
        }
        Ok(Self { stage, approvals, switched: false })
    }

    /// Ask before each step, in order. After a refusal nothing more may be written.
    pub fn step(&mut self, step: Step) -> Result<(), Refusal> {
        let place = step.place().ok_or(Refusal::NoSuchPlace)?;
        if let Some((name, _)) = NEVER.iter().find(|(_, p)| p.touches(place)) {
            return Err(Refusal::Protected(name));
        }
        if self.switched {
            return Err(Refusal::StartWordNotLast);
        }
        self.switched = self.stage == 5 && START_WORD.touches(place);
        if self.switched && matches!(step, Step::NorErase { .. }) {
            return Err(Refusal::EraseNotAllowed);
        }
        if self.approvals.iter().any(|a| a.place.covers(place)) {
            return Ok(());
        }
        if let Some((name, _)) = PROTECTED.iter().find(|(_, p)| p.touches(place)) {
            return Err(Refusal::Protected(name));
        }
        if stage(self.stage).iter().any(|p| p.covers(place)) { Ok(()) } else { Err(Refusal::NotInThisStage) }
    }
}

/// A whole plan. The number is the step that was refused, from 0; none if it is the plan itself.
pub fn check(stage: u8, approvals: &[Approval], steps: impl IntoIterator<Item = Step>) -> Result<(), (Option<usize>, Refusal)> {
    let mut checker = Checker::new(stage, approvals).map_err(|why| (None, why))?;
    steps.into_iter().enumerate().try_for_each(|(n, step)| checker.step(step).map_err(|why| (Some(n), why)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use Step::*;

    const WORDS: &str = "owner, 2026-12-29: test";

    fn one(stage: u8, step: Step) -> Result<(), Refusal> {
        check(stage, &[], [step]).map_err(|(_, why)| why)
    }

    /// The first and last byte, the whole, and one byte or sector over each border, in every stage.
    fn refused_everywhere(name: &'static str, from: u32, to: u32) {
        for stage in 0..=LAST_STAGE {
            for (at, size) in [(from, 1), (to - 1, 1), (from, to - from), (from.saturating_sub(4), 8), (to - 4, 8.min(NOR_SIZE - to + 4))] {
                for step in [NorErase { at, size }, NorProgram { at, size }] {
                    let said = one(stage, step);
                    let start_word = stage == 5 && step.place().unwrap().touches(START_WORD) && said == Err(Refusal::EraseNotAllowed);
                    assert!(said.is_err());
                    assert!(start_word || matches!(said, Err(Refusal::Protected(_))), "{stage} {step:x?}");
                }
            }
            assert_eq!(one(stage, NorProgram { at: from, size: 4 }), Err(Refusal::Protected(name)));
            let approval = [Approval { place: Place::Nor(from, to), words: WORDS }];
            if NEVER.iter().any(|p| p.0 == name) {
                // Not with the owner's word either, for all of it or a piece.
                for (at, end) in [(from, to), (from, from + 4), (to - 4, to), (from.max(SECTOR) - SECTOR, from + SECTOR)] {
                    let approval = [Approval { place: Place::Nor(at, end), words: WORDS }];
                    assert_eq!(check(stage, &approval, []), Err((None, Refusal::Approval)), "{stage} {at:x}");
                }
                continue;
            }
            // With the owner's word for exactly this place it passes, and only there.
            let all = check(stage, &approval, [NorErase { at: from, size: to - from }]);
            let start_word = stage == 5 && START_WORD.touches(Place::Nor(from, to));
            assert_eq!(all, if start_word { Err((Some(0), Refusal::EraseNotAllowed)) } else { Ok(()) });
            for other in NEVER.iter().chain(&PROTECTED).filter(|p| p.0 != name) {
                let step = match other.1 {
                    Place::Nor(at, _) => NorProgram { at, size: 4 },
                    Place::Nand(block, _) => NandErase { block },
                };
                assert_eq!(check(stage, &approval, [step]), Err((Some(0), Refusal::Protected(other.0))));
            }
        }
    }

    #[test]
    fn the_bootloader() {
        refused_everywhere("the bootloader", 0, 0x4_0000);
    }

    #[test]
    fn both_slots_of_the_makers_updater() {
        refused_everywhere("the maker's updater, slot A (BOOT2)", 0x4_0000, 0xE_0000);
        refused_everywhere("the maker's updater, slot B (BOOT2)", 0xE_0000, 0x18_0000);
    }

    #[test]
    fn the_factory_calibration() {
        refused_everywhere("the factory calibration", 0xFF_2000, 0xFF_4000);
    }

    #[test]
    fn the_end_of_the_flash() {
        refused_everywhere("the pairing keys and the maker's factory data", 0xFF_8000, 0x100_0000);
    }

    #[test]
    fn the_nand_outside_465_to_1003() {
        for stage in 0..=LAST_STAGE {
            for block in 0..NAND_BLOCKS {
                for step in [NandErase { block }, NandProgram { page: block * 64 }, NandProgram { page: block * 64 + 63 }] {
                    let said = one(stage, step);
                    if !(465..=1003).contains(&block) {
                        assert!(matches!(said, Err(Refusal::Protected(_))), "{stage} {step:?}");
                    } else {
                        assert_eq!(said.is_ok(), stage == 2 && block < 657, "{stage} {step:?}");
                    }
                }
            }
        }
        for (block, next, place) in [(0, 1, Place::Nand(0, 1)), (464, 463, Place::Nand(464, 465)), (1004, 1005, Place::Nand(1004, 1005))] {
            let approval = [Approval { place, words: WORDS }];
            assert_eq!(check(2, &approval, [NandErase { block }, NandProgram { page: block * 64 }]), Ok(()));
            assert!(check(2, &approval, [NandErase { block: next }]).is_err());
        }
    }

    #[test]
    fn every_sector_that_no_list_names() {
        for stage in 0..=LAST_STAGE {
            for at in (0..NOR_SIZE).step_by(SECTOR as usize) {
                let place = Place::Nor(at, at + SECTOR);
                let listed = super::stage(stage).iter().any(|p| p.covers(place));
                assert_eq!(one(stage, NorErase { at, size: SECTOR }).is_ok(), listed, "{stage} {at:x}");
            }
        }
        assert_eq!(one(1, NorErase { at: 0xD0_0000, size: SECTOR }), Err(Refusal::NotInThisStage));
        assert_eq!(one(5, NorErase { at: 0xB5_A000, size: SECTOR }), Err(Refusal::NotInThisStage), "the radio firmware");
        assert_eq!(one(5, NorErase { at: 0xA9_A000, size: SECTOR }), Err(Refusal::NotInThisStage), "today's switcher");
        assert_eq!(one(4, NorProgram { at: 0x18_7FFC, size: 8 }), Err(Refusal::NotInThisStage), "across the start");
    }

    #[test]
    fn no_list_reaches_into_a_protected_place() {
        for number in 0..=LAST_STAGE {
            for place in super::stage(number) {
                assert!(NEVER.iter().chain(&PROTECTED).all(|(_, p)| !p.touches(*place)), "{number} {place:x?}");
            }
        }
    }

    #[test]
    fn an_erase_counts_as_the_whole_sector() {
        // 4 KiB asked for at 0x191000: the first sector goes with it, whatever is approved.
        let all = [Approval { place: MAKERS_PROGRAM, words: WORDS }];
        assert_eq!(check(5, &all, [NorErase { at: 0x19_1000, size: 0x1000 }]), Err((Some(0), Refusal::EraseNotAllowed)));
        assert_eq!(NorErase { at: 0x18_1000, size: 1 }.place(), Some(Place::Nor(0x18_0000, 0x18_2000)));
        let approval = [Approval { place: Place::Nor(0x19_2000, 0x19_3000), words: WORDS }];
        assert!(check(5, &approval, [NorErase { at: 0x19_2000, size: 0x1000 }]).is_err());
    }

    #[test]
    fn no_such_place() {
        for step in [
            NorErase { at: NOR_SIZE, size: 4 }, NorProgram { at: NOR_SIZE - 4, size: 8 }, NorProgram { at: 0xD0_0000, size: 0 },
            NorProgram { at: 0xD0_0000, size: u32::MAX }, NorErase { at: u32::MAX, size: u32::MAX }, NandErase { block: 1024 },
            NandErase { block: u32::MAX }, NandProgram { page: 65536 }, NandProgram { page: u32::MAX },
        ] {
            assert_eq!(one(5, step), Err(Refusal::NoSuchPlace), "{step:x?}");
        }
        assert_eq!(one(9, NandErase { block: 465 }), Err(Refusal::NoSuchStage));
    }

    #[test]
    fn an_approval_names_one_place_and_says_who() {
        let bad = |place, words| check(5, &[Approval { place, words }], []) == Err((None, Refusal::Approval));
        assert!(bad(Place::Nor(0, NOR_SIZE), WORDS), "everything");
        assert!(bad(Place::Nor(0, 0xE_0000), WORDS), "the bootloader and the updater");
        assert!(bad(Place::Nor(0x17_0000, 0x19_0000), WORDS), "over a border");
        assert!(bad(Place::Nor(0xFF_4000, NOR_SIZE), WORDS));
        assert!(bad(Place::Nand(0, NAND_BLOCKS), WORDS));
        assert!(bad(Place::Nand(1003, 1005), WORDS));
        assert!(bad(Place::Nor(0x19_2000, 0x19_2000), WORDS), "nothing");
        assert!(bad(Place::Nor(0xFF_8000, NOR_SIZE + 1), WORDS));
        for words in ["", "  "] {
            assert!(bad(COPY_B, words));
        }
        assert!(!bad(COPY_B, WORDS));
    }

    #[test]
    fn an_approval_opens_other_places_too() {
        // The one write to ota_flag the study may want in stage 5.
        let step = NorProgram { at: 0x18_8020, size: 32 };
        assert_eq!(one(5, step), Err(Refusal::NotInThisStage));
        let approval = [Approval { place: Place::Nor(0x18_8020, 0x18_8040), words: WORDS }];
        assert_eq!(check(5, &approval, [step]), Ok(()));
        assert!(check(5, &approval, [NorErase { at: 0x18_8000, size: SECTOR }]).is_err());
    }

    #[test]
    fn the_makers_main_program() {
        refused_everywhere("the maker's main program", 0x19_0000, 0xA9_A000);
    }

    #[test]
    fn writing_stock_back_needs_the_owners_word_for_all_of_it() {
        let name = PROTECTED.iter().find(|p| p.1 == MAKERS_PROGRAM).unwrap().0;
        for at in (0x19_0000..0xA9_A000).step_by(SECTOR as usize) {
            for step in [NorErase { at, size: SECTOR }, NorProgram { at, size: 512 }] {
                assert_eq!(one(RESTORE, step), Err(Refusal::Protected(name)));
            }
        }
        let approval = [Approval { place: MAKERS_PROGRAM, words: WORDS }];
        assert_eq!(check(RESTORE, &approval, [NorErase { at: 0x19_0000, size: 0x90_A000 }]), Ok(()));
        // And with it nothing else: not the flag, today's switcher, io-local, the second core, our own places.
        for at in [0x18_8000, 0xA9_A000, 0xA9_C000, 0xBF_A000, 0xD0_0000, 0xD4_4000, 0xDE_0000] {
            assert_eq!(check(RESTORE, &approval, [NorProgram { at, size: 16 }]), Err((Some(0), Refusal::NotInThisStage)), "{at:x}");
        }
    }

    #[test]
    fn one_recovery_copy_writing_the_other() {
        let all = |at| [NorErase { at, size: 0x4_0000 }, NorProgram { at, size: 0x4_0000 }];
        assert_eq!(check(REPLACE, &[], all(0xD0_0000)), Ok(()));
        for step in all(0x19_2000) {
            assert_eq!(one(REPLACE, step), Err(Refusal::Protected("the maker's main program")));
        }
        let approval = [Approval { place: COPY_B, words: WORDS }];
        assert_eq!(check(REPLACE, &approval, all(0x19_2000)), Ok(()));
        // And with it not a sector beside it.
        for at in [0x19_0000, 0x1D_2000, 0xA9_8000] {
            assert!(matches!(check(REPLACE, &approval, [NorErase { at, size: SECTOR }]), Err((_, Refusal::Protected(_)))), "{at:x}");
        }
        for at in [0x18_8000, 0xA9_A000, 0xA9_C000, 0xB5_A000, 0xBF_A000, 0xD4_8000, 0xDE_0000] {
            assert_eq!(check(REPLACE, &approval, [NorErase { at, size: SECTOR }]), Err((Some(0), Refusal::NotInThisStage)), "{at:x}");
        }
    }

    #[test]
    fn the_start_word_is_only_programmed_and_comes_last() {
        let (switch, line) = (NorProgram { at: 0x19_0064, size: 4 }, NorProgram { at: 0x19_0060, size: 16 });
        let copy = NorErase { at: 0x19_2000, size: 0x4_0000 };
        let approvals = [
            Approval { place: Place::Nor(0x19_2000, 0x1D_2000), words: WORDS },
            Approval { place: Place::Nor(0xA9_8000, 0xA9_A000), words: WORDS },
            Approval { place: Place::Nor(0x19_0060, 0x19_0070), words: WORDS },
        ];
        let ask = |steps: [Step; 2]| check(5, &approvals, steps);
        assert_eq!(ask([copy, line]), Ok(()));
        assert_eq!(ask([line, copy]), Err((Some(1), Refusal::StartWordNotLast)));
        assert_eq!(ask([copy, switch]), Ok(()));
        assert_eq!(ask([switch, copy]), Err((Some(1), Refusal::StartWordNotLast)));
        let erase = NorErase { at: 0x19_0000, size: SECTOR };
        assert_eq!(ask([copy, erase]), Err((Some(1), Refusal::EraseNotAllowed)));
        assert!(matches!(ask([copy, NorProgram { at: 0x19_0000, size: 4 }]), Err((Some(1), Refusal::Protected(_)))), "the maker's word");
        for step in [copy, line, switch, NorErase { at: 0xA9_8000, size: SECTOR }] {
            assert!(matches!(one(5, step), Err(Refusal::Protected(_))), "{step:x?} without a word");
        }
    }
}
