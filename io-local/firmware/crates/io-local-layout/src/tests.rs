use super::*;
use std::format;
use std::io::Write;
use std::process::{Command, Stdio};
use std::string::String;
use std::vec::Vec;

const CREATOR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../creator");

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap()).collect()
}

/// The golden layouts: name, CRC-32, bytes.
pub(crate) fn golden() -> Vec<(String, u32, Vec<u8>)> {
    let text = std::fs::read_to_string(format!("{CREATOR}/test/golden.json")).unwrap();
    let after = |line: &str| line.split('"').nth(3).map(String::from);
    let (mut out, mut name, mut crc) = (Vec::new(), String::new(), 0);
    for line in text.lines() {
        if line.starts_with(" \"") {
            name = line.split('"').nth(1).unwrap().into();
        } else if line.contains("\"crc32\"") {
            crc = u32::from_str_radix(&after(line).unwrap(), 16).unwrap();
        } else if line.contains("\"hex\"") {
            out.push((name.clone(), crc, unhex(&after(line).unwrap())));
        }
    }
    out
}

/// The same numbers each run.
struct Dice(u64);

impl Dice {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % below.max(1)
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.next(from.len())]
    }
}

/// Everything there is to read, whether or not the bytes are a layout.
fn read_all(bytes: &[u8]) {
    let layout = Layout::checked(bytes);
    let _ = (layout.name().len(), layout.pages());
    for which in 0..4 {
        if let Some(page) = layout.page(which) {
            layout.follows_route(page);
        }
    }
    for index in 0..=255 {
        if let Some(widget) = layout.widget(index) {
            if let Some(text) = widget.text {
                layout.pieces(text).count();
            }
            if let Some(when) = widget.when {
                layout.holds(when, &mut |field| Known::Number(field as i32));
            }
        }
        layout.pieces(index).count();
    }
}

#[test]
fn the_golden_layouts_are_taken_and_read() {
    let all = golden();
    assert_eq!(all.len(), 11);
    for (name, crc, bytes) in &all {
        assert_eq!(crc32(bytes), *crc, "{name}");
        let layout = check(bytes).unwrap_or_else(|refused| panic!("{name}: {refused:?}"));
        assert!(layout.page(0).is_some());
        read_all(bytes);
    }
    let (_, _, bytes) = all.iter().find(|(name, ..)| name == "focus-list").unwrap();
    let layout = check(bytes).unwrap();
    assert_eq!(layout.name(), "Focus + list");
    let home = layout.page(0).unwrap();
    assert_eq!((home.first, home.count), (0, 6));
    let list = layout.widget(5).unwrap();
    assert_eq!((list.kind, list.x, list.y, list.w, list.h, list.rows), (Kind::List, 56, 116, 428, 96, 4));
    assert_eq!((list.field, list.skip_next, list.press, list.size, list.tier), (field::TODAY, true, Press::Tick, 1, Tier::Text));
    let right = layout.page(2).unwrap();
    let card = layout.widget(right.first + 2).unwrap();
    assert_eq!(layout.pieces(card.text.unwrap()).collect::<Vec<_>>(), [Piece::Field(field::CARD)]);
    assert_eq!(card.press, Press::Cards);
}

#[test]
fn a_layout_can_be_renamed_and_nothing_else_changes() {
    let (_, _, bytes) = golden().remove(0);
    let mut other = bytes.clone();
    assert!(!rename(&mut other, "") && !rename(&mut other, "   ") && !rename(&mut other, "123456789012345678901") && !rename(&mut other, "caf\u{e9}"));
    assert_eq!(other, bytes);
    assert!(rename(&mut other, "Mine"));
    assert_eq!(check(&other).unwrap().name(), "Mine");
    assert_eq!(other[HEAD..], bytes[HEAD..]);
}

#[test]
fn music_is_for_version_2_and_data_cards_for_3_and_only_a_layout_with_them_asks_for_it() {
    for (name, _, mut bytes) in golden() {
        let (music, data) = (name == "music-parts", name == "data-parts");
        let needs = if data { 3 } else { 1 + music as u8 };
        let layout = check(&bytes).unwrap();
        assert_eq!((bytes[2], layout.follows_music(), layout.has_data()), (needs, music, data), "{name}");
        // Another version: more than is needed is fine, less is not.
        for version in 0..=4 {
            bytes[2] = version;
            let good = version >= needs && version <= VERSION;
            assert_eq!(check(&bytes).map(|_| ()).map_err(|refused| refused.why), if good { Ok(()) } else { Err(Why::Version) }, "{name} as {version}");
        }
    }
}

#[test]
fn conditions_hold_as_the_reference_says() {
    let mut bytes = golden().remove(0).2;
    // One condition put in by hand: battery <= 20 and linked == 1.
    let at = Layout::checked(&bytes).conditions_at();
    bytes[6] = 1;
    bytes.splice(at..at + 8 * golden()[0].2[6] as usize, [field::BATTERY, 1, 20, 0, field::LINKED, 4, 1, 0]);
    let layout = Layout::checked(&bytes);
    let with = |battery: Known, linked: Known| layout.holds(0, &mut |field| if field == field::BATTERY { battery } else { linked });
    assert!(with(Known::Number(20), Known::Number(1)));
    assert!(!with(Known::Number(21), Known::Number(1)));
    assert!(!with(Known::No, Known::Number(1)));
    assert!(!with(Known::Number(1), Known::Yes));
}

/// One damaged layout, or one made up of likely parts.
fn damaged(dice: &mut Dice, all: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = all[dice.next(all.len())].clone();
    let layout = Layout::checked(&bytes);
    let (widgets_at, widgets, conditions_at, conditions) = (layout.widgets_at(), layout.widgets(), layout.conditions_at(), layout.conditions());
    match dice.next(12) {
        0 => bytes.truncate(dice.next(bytes.len() + 1)),
        1 => {
            for _ in 0..1 + dice.next(8) {
                bytes.push(dice.next(256) as u8);
            }
        }
        2 => {
            let at = dice.next(bytes.len());
            bytes.remove(at);
        }
        3 => {
            let at = dice.next(HEAD + 12);
            bytes[at] = dice.next(256) as u8;
        }
        4 => {
            for _ in 0..1 + dice.next(3) {
                let at = dice.next(bytes.len());
                bytes[at] = dice.next(256) as u8;
            }
        }
        5 if conditions > 0 => {
            let at = conditions_at + dice.next(8 * conditions);
            bytes[at] = dice.pick(&[0, 1, 2, 3, 4, 5, 6, 7, 10, 12, 15, 23, 32, 50, 52, 96, 100, 110, 120, 124, 130, 255]);
        }
        // One byte of a widget, to a likely value.
        6 | 7 => {
            let at = widgets_at + dice.next(16 * widgets);
            bytes[at] = dice.pick(&[0, 1, 2, 3, 4, 5, 6, 8, 9, 16, 20, 24, 28, 40, 52, 64, 88, 96, 100, 101, 102, 110, 120, 200, 255]);
        }
        // A widget made up afresh, mostly of what its kind can have.
        _ => {
            let kind = 1 + dice.next(19);
            let known = [1, 2, 10, 11, 12, 15, 20, 23, 30, 32, 40, 50, 52, 60, 90, 96, 100, 101, 102, 103, 110, 111, 120, 124, 125, 130, 132];
            let size = dice.next(3);
            let rows = dice.next(6);
            let sized = matches!(kind, 1 | 9 | 16 | 18 | 19);
            let shows = dice.next(2);
            let high = match kind {
                1 | 9 | 18 => LINE[size] as usize * rows,
                16 => LINE[size] as usize * (rows + shows),
                10 => 20 * rows,
                2..=4 => 20 + dice.next(102),
                5 => 15 + dice.next(51),
                6 => 2,
                7 => 8,
                8 => 31 + dice.next(91),
                11 => 44,
                12 => 23 + dice.next(43),
                13 => 88,
                15 => 24,
                19 => 20 + LINE[size] as usize,
                _ => 52,
            };
            let wide = if matches!(kind, 5 | 8) && dice.next(8) > 0 { high } else { 10 + dice.next(420) };
            let x = 50 + dice.next(440usize.saturating_sub(wide).max(1));
            let y = 10 + dice.next(204usize.saturating_sub(high).max(1));
            let mut style = (dice.next(4) << 2) as u8;
            if sized || dice.next(10) == 0 {
                style |= size as u8;
            }
            if matches!(kind, 1..=4 | 15) || dice.next(10) == 0 {
                style |= (dice.next(3) << 4) as u8;
            }
            let odd = |dice: &mut Dice, good: bool, value: u8| if good || dice.next(12) == 0 { value } else { 0 };
            let flags = match kind {
                2 => dice.next(2) as u8,
                14 | 15 => 2 * dice.next(2) as u8,
                9 => 4 * dice.next(2) as u8,
                16 => 4 * dice.next(2) as u8 | 8 * shows as u8,
                17 => 8 * shows as u8,
                18 => 16 * dice.next(2) as u8,
                _ => 0,
            };
            let text = if kind == 1 { dice.next(layout.strings() + 1) as u8 } else { 0xFF };
            let field = dice.pick(&known);
            let press = match dice.next(4) {
                0 => 0,
                1 => dice.next(10) as u8,
                _ if kind == 1 => 3 + dice.next(6) as u8,
                _ => 1 + dice.next(2) as u8,
            };
            let icon = dice.pick(&[0, 1, 2, 9, 17, 18, 63, 64]);
            // Music is from version 2 on, data cards from 3.
            if dice.next(4) > 0 {
                bytes[2] = if kind == 19 { 3 } else { 1 + (kind == 18 || field >= 120) as u8 };
            }
            let extra = dice.pick(&[0, 1, 2, 11, 12, 34, 100, 255]);
            let when = if dice.next(4) == 0 { dice.next(conditions + 1) as u8 } else { 0xFF };
            let new = [
                kind as u8, style, x as u8, (x >> 8) as u8, y as u8, high as u8, wide as u8, (wide >> 8) as u8, text,
                odd(dice, matches!(kind, 3 | 4 | 7..=10 | 19), field), when,
                odd(dice, matches!(kind, 1 | 9 | 10 | 16..=18), press),
                odd(dice, matches!(kind, 1 | 5), icon), flags,
                odd(dice, matches!(kind, 1 | 9 | 10 | 16 | 18), rows as u8),
                odd(dice, matches!(kind, 4 | 7 | 8 | 9 | 16 | 17), extra),
            ];
            let at = widgets_at + 16 * dice.next(widgets);
            bytes[at..at + 16].copy_from_slice(&new);
        }
    }
    bytes
}

#[test]
fn no_bytes_at_all_make_the_reader_panic() {
    let mut dice = Dice(0x5EED_1234_5678_9ABC);
    let all: Vec<_> = golden().into_iter().map(|(_, _, bytes)| bytes).collect();
    for round in 0..200_000 {
        let bytes: Vec<u8> = if round % 4 == 0 {
            // Noise, with a true beginning half of the time.
            let mut bytes: Vec<u8> = (0..dice.next(2100)).map(|_| dice.next(256) as u8).collect();
            if round % 8 == 0 {
                for (to, from) in bytes.iter_mut().zip([0x44, 0x4C, 1 + (round % 16 == 0) as u8, 0]) {
                    *to = from;
                }
            }
            bytes
        } else {
            let mut bytes = damaged(&mut dice, &all);
            for _ in 0..dice.next(4) {
                if !bytes.is_empty() {
                    let at = dice.next(bytes.len());
                    bytes[at] = dice.next(256) as u8;
                }
            }
            bytes
        };
        let _ = check(&bytes);
        if round % 8 < 3 {
            read_all(&bytes);
        }
    }
}

/// The reference reader and this one, over the same damaged layouts.
#[test]
fn takes_and_refuses_exactly_what_the_reference_does() {
    let mut dice = Dice(0x1CE_B00DA);
    let all: Vec<_> = golden().into_iter().map(|(_, _, bytes)| bytes).collect();
    let tried: Vec<Vec<u8>> = (0..40_000).map(|_| damaged(&mut dice, &all)).collect();
    let script = format!(
        "import * as L from {:?}; import {{ readFileSync }} from 'node:fs'; process.stdout.write(readFileSync(0, 'utf8').trimEnd().split('\\n').map((h) => {{ try {{ L.unpack(Uint8Array.from(Buffer.from(h.slice(1), 'hex'))); return '1'; }} catch (e) {{ return '0'; }} }}).join(''));",
        std::fs::canonicalize(format!("{CREATOR}/layout.mjs")).unwrap()
    );
    let Ok(mut node) = Command::new("node").args(["--input-type=module", "-e", &script]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn() else {
        std::eprintln!("skipped: there is no node here");
        return;
    };
    let mut lines = String::new();
    for bytes in &tried {
        lines.push('x');
        for byte in bytes {
            lines.push_str(&format!("{byte:02x}"));
        }
        lines.push('\n');
    }
    node.stdin.take().unwrap().write_all(lines.as_bytes()).unwrap();
    let said = node.wait_with_output().unwrap().stdout;
    assert_eq!(said.len(), tried.len(), "the reference did not answer for each");
    let mut taken = 0;
    for (bytes, said) in tried.iter().zip(said) {
        let here = check(bytes);
        taken += here.is_ok() as usize;
        assert_eq!(here.is_ok(), said == b'1', "{here:?} for {bytes:02x?}");
    }
    // Enough of both, or the comparison says little.
    assert!(taken > 2_000 && taken < tried.len() - 2_000, "{taken} of {} taken", tried.len());
    std::eprintln!("{taken} of {} taken by both", tried.len());
}
