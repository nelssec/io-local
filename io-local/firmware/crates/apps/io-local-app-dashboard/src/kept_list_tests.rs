//! To-dos without the phone: added here, and the list over a restart.

use super::*;
use crate::tests::{Glasses, rows};
use io_local_layout::MAX_BYTES;
use io_local_layout::link::{Info, NotKept};

/// The one place of the store, which takes a page in two steps as a move to the next block would.
#[derive(Default)]
struct Store {
    bytes: std::vec::Vec<u8>,
    writes: usize,
    half: bool,
    refuses: Option<NotKept>,
}

impl Keep for Store {
    fn info(&mut self, _slot: u8) -> Info {
        Info::EMPTY
    }

    fn read(&mut self, _slot: u8, out: &mut [u8; MAX_BYTES]) -> Option<usize> {
        out[..self.bytes.len()].copy_from_slice(&self.bytes);
        (!self.bytes.is_empty()).then_some(self.bytes.len())
    }

    fn put(&mut self, slot: u8, what: Option<(&str, &[u8])>) -> Result<bool, NotKept> {
        assert_eq!(slot, 41);
        if let Some(why) = self.refuses {
            return Err(why);
        }
        self.half = !self.half;
        if self.half {
            return Ok(false);
        }
        self.bytes = what.unwrap().1.to_vec();
        self.writes += 1;
        Ok(true)
    }
}

const NOON: u32 = 200 * 86_400 + 12 * 3_600;

impl Store {
    /// The sensors task coming round for `ms`, with the clock at `clock` at the end of it.
    fn round(&mut self, ms: u32, clock: u32) {
        for _ in 0..ms / 1_000 {
            uptime(uptime_ms() + 1_000);
            match list_keeping(uptime_ms()) {
                Keeping::Nothing => {}
                Keeping::Load => load_list(self, 41, clock),
                Keeping::Save => keep_list(self, 41, clock),
            }
        }
    }

    fn restart(&mut self, glasses: &mut Glasses, clock: u32) {
        reset();
        glasses.sys.ble_connected = false;
        self.round(1_000, clock);
        open(glasses);
    }
}

fn open(glasses: &mut Glasses) {
    glasses.sys.launch_view = Some(DashboardView::Todos);
    glasses.app.on_enter(&glasses.sys);
    glasses.sys.launch_view = None;
}

fn screen(glasses: &Glasses) -> (std::string::String, std::vec::Vec<std::string::String>, std::string::String) {
    let screen = glasses.app.compose(&glasses.sys, &|text: &str| text.len() as f32 * 8.0);
    (screen.header.as_str().into(), screen.lines.iter().map(|line| line.text.as_str().into()).collect(), screen.footer.as_str().into())
}

fn quick(titles: &str) {
    update(FIELD_TODO_QUICK, 0, 0, 0, titles.as_bytes());
}

fn lose(glasses: &mut Glasses) {
    glasses.sys.ble_connected = false;
    link_lost();
}

#[test]
fn an_item_is_added_with_no_phone_and_told_when_it_is_back() {
    let mut glasses = Glasses::new();
    rows(FIELD_TODO, 1, &["Call Sam\x1f\x1f000102"]);
    quick("1\x1fMilk\x1fCall back");
    lose(&mut glasses);
    open(&mut glasses);
    glasses.down();
    assert_eq!(screen(&glasses).1, ["  Call Sam", "> Add"]);
    glasses.press();
    assert_eq!((glasses.app.view(), screen(&glasses).1), (View::Add, ["> Milk", "  Call back", "  Remind me later"].map(Into::into).to_vec()));
    glasses.press();
    let (header, lines, footer) = screen(&glasses);
    assert_eq!((header.as_str(), footer.as_str()), ("TO-DOS - 1 - 1 waiting", "Added, phone told later: Milk"));
    assert_eq!(lines, ["  Call Sam", "> + Milk", "  Add"]);
    glasses.down();
    glasses.press();
    glasses.down();
    glasses.down();
    glasses.press();
    assert!(screen(&glasses).1[2].starts_with("> + Remind me later 15:04"), "{:?}", screen(&glasses).1);
    assert_eq!(late_add(), None, "there is no phone");

    // It is back: once its list has come it is told of them one by one.
    glasses.sys.ble_connected = true;
    assert_eq!(late_add(), None);
    rows(FIELD_TODO, 1, &["Call Sam\x1f\x1f000102"]);
    let milk = late_add().unwrap();
    assert_eq!((milk.tag, late_add()), (quick_tag("Milk"), None));
    // The answer is lost with the link: it is told of again, by the same name.
    link_lost();
    rows(FIELD_TODO, 1, &["Call Sam\x1f\x1f000102"]);
    assert_eq!(late_add(), Some(milk));
    update(FIELD_TODO_ADDED, 0, 0, 0, std::format!("{}", milk.at).as_bytes());
    let later = late_add().unwrap();
    assert_eq!((later.tag, later.at), (0, milk.at + 1), "two in one second have two names");
    assert_eq!(board().waiting().len(), 1);
    update(FIELD_TODO_ADDED, 0, 0, 0, b"7");
    assert_eq!(late_add(), Some(later), "another name takes nothing away");
    update(FIELD_TODO_ADDED, 0, 0, 0, std::format!("{}", later.at).as_bytes());
    assert_eq!((late_add(), board().waiting().len()), (None, 0));
}

#[test]
fn with_the_phone_there_it_is_told_at_once_and_without_a_word_from_lens_there_is_no_add() {
    let mut glasses = Glasses::new();
    open(&mut glasses);
    assert_eq!(screen(&glasses).1, ["Nothing to do."]);
    glasses.press();
    assert_eq!(glasses.app.view(), View::Todos);
    quick("2\x1fMilk");
    assert!(!board().can_add(), "what a later Lens says with it is not known");
    quick("1");
    assert_eq!(screen(&glasses).1, ["Nothing to do.", "> Add"]);
    glasses.press();
    assert_eq!(screen(&glasses).1, ["> Remind me later"]);
    late_add();
    glasses.press();
    assert_eq!(late_add().map(|add| add.tag), Some(0));
    glasses.press();
    assert_eq!(board().waiting().len(), 1, "it may be on the phone already");
    quick("");
    assert!(!board().can_add());
}

#[test]
fn one_that_waits_can_be_taken_back_and_there_is_an_end_to_them() {
    let mut glasses = Glasses::new();
    quick("1\x1fMilk");
    lose(&mut glasses);
    open(&mut glasses);
    for _ in 0..9 {
        while board().todo_rows() > glasses.app.at as usize + 1 {
            glasses.down();
        }
        glasses.press();
        glasses.press();
    }
    assert_eq!((board().waiting().len(), screen(&glasses).2.as_str()), (MAX_ADDS, "Not added: too many wait for the phone."));
    open(&mut glasses);
    glasses.press();
    assert_eq!((board().waiting().len(), screen(&glasses).2.as_str()), (MAX_ADDS - 1, "Not added."));
}

#[test]
fn the_list_the_ticks_and_what_was_added_come_back_after_a_restart() {
    let mut glasses = Glasses::new();
    let mut store = Store::default();
    store.round(1_000, NOON);
    rows(FIELD_TODO, 1, &["Call Sam\x1f3:00 PM\x1f000102", "Pay\x1foverdue 3h\x1f000103", "Book\x1f\x1f000104"]);
    quick("1\x1fMilk");
    lose(&mut glasses);
    open(&mut glasses);
    glasses.down();
    glasses.down();
    glasses.press();
    glasses.down();
    glasses.down();
    glasses.press();
    glasses.press();
    assert_eq!(store.writes, 0);
    store.round(10_000, NOON);
    assert_eq!(store.writes, 1);

    store.restart(&mut glasses, NOON + 3 * 3_600);
    let (header, lines, _) = screen(&glasses);
    assert_eq!(header, "TO-DOS - 2 - 3 h old - 1 waiting");
    assert_eq!(lines, ["> Call Sam - 3:00 PM", "  Pay - overdue", "  + Milk", "  Add"]);
    // It can be ticked off with no phone, and the phone hears of both ticks and of the item.
    glasses.press();
    glasses.sys.ble_connected = true;
    assert_eq!(late_tick(), None);
    rows(FIELD_TODO, 1, &["Call Sam\x1f3:00 PM\x1f000102", "Pay\x1foverdue 6h\x1f000103", "Book\x1f\x1f000104"]);
    assert_eq!(late_tick().map(|tick| tick.arg), Some(4));
    assert_eq!(late_add().map(|add| add.tag), Some(quick_tag("Milk")));
    assert_eq!(board().todos().len(), 1);
}

#[test]
fn a_day_later_a_time_of_day_is_not_said_and_with_no_clock_the_list_is_old() {
    let mut glasses = Glasses::new();
    let mut store = Store::default();
    store.round(1_000, NOON);
    rows(FIELD_TODO, 1, &["Call Sam\x1f3:00 PM\x1f000102"]);
    store.round(70_000, NOON);
    store.restart(&mut glasses, NOON + 86_400);
    assert_eq!((screen(&glasses).0.as_str(), screen(&glasses).1), ("TO-DOS - 1 - 24 h old", ["> Call Sam"].map(Into::into).to_vec()));
    store.restart(&mut glasses, 0);
    assert_eq!((screen(&glasses).0.as_str(), screen(&glasses).1), ("TO-DOS - 1 - 1 h old", ["> Call Sam"].map(Into::into).to_vec()));
    // The phone is there: nothing is done to a list it has not sent.
    glasses.sys.ble_connected = true;
    assert_eq!(glasses.press(), []);
    assert_eq!(board().todos().len(), 1);
}

#[test]
fn the_phones_list_stands_when_the_store_comes_late() {
    let mut glasses = Glasses::new();
    let mut store = Store::default();
    store.round(1_000, NOON);
    rows(FIELD_TODO, 1, &["Old\x1f\x1f000001"]);
    lose(&mut glasses);
    open(&mut glasses);
    glasses.press();
    store.round(10_000, NOON);
    reset();
    rows(FIELD_TODO, 1, &["New\x1f\x1f000002"]);
    store.round(1_000, NOON);
    assert_eq!((board().todos()[0].title.as_str(), board().todo_rev()), ("New", Some(1)));
    assert_eq!(late_tick().map(|tick| tick.arg), Some(1));
}

#[test]
fn a_list_that_is_the_same_is_not_written_again_but_for_its_age() {
    let _glasses = Glasses::new();
    let mut store = Store::default();
    store.round(1_000, NOON);
    // A day with the phone near: the same list, told anew every five minutes, one line of it later and later.
    for five in 0..288u32 {
        rows(FIELD_TODO, 1, &[&std::format!("Pay\x1foverdue {}h\x1f000103", five / 12 + 1)]);
        update(FIELD_FRESH, 0, 0, 0, b"- - 0 - -");
        store.round(300_000, NOON + five * 300);
    }
    assert!((11..=13).contains(&store.writes), "{}", store.writes);
}

#[test]
fn a_store_that_refuses_is_not_asked_all_the_time_and_loses_nothing() {
    let _glasses = Glasses::new();
    let mut store = Store { refuses: Some(NotKept::Later), ..Store::default() };
    store.round(1_000, NOON);
    quick("1\x1fMilk");
    board_mut().add(Some("Milk"), NOON, false);
    store.round(20_000, NOON);
    assert_eq!(list_keeping(uptime_ms() + 1_000), Keeping::Save);
    store.refuses = Some(NotKept::Never);
    store.round(2_000, NOON);
    assert_eq!((list_keeping(uptime_ms() + 60_000), list_keeping(uptime_ms() + 600_000)), (Keeping::Nothing, Keeping::Save));
    store.refuses = None;
    store.round(610_000, NOON);
    assert_eq!(store.writes, 1);
}

#[test]
fn a_damaged_list_is_taken_as_far_as_it_reads() {
    let mut glasses = Glasses::new();
    let mut store = Store::default();
    store.round(1_000, NOON);
    let many: std::vec::Vec<_> = (0..12).map(|n| std::format!("{:80}\x1f{:24}\x1f{:06x}", n, n, n + 1)).collect();
    rows(FIELD_TODO, 1, &many.iter().map(|row| row.as_str()).collect::<std::vec::Vec<_>>());
    quick("1\x1fTwenty bytes long it\x1fTwenty bytes long i2\x1fTwenty bytes long i3\x1fTwenty bytes long i4\x1fTwenty bytes long i5\x1fTwenty bytes long i6");
    (0..8).for_each(|_| assert!(board_mut().add(None, NOON, false).is_some()));
    store.round(70_000, NOON);
    let whole = store.bytes.clone();
    assert!(whole.len() > 1_400 && whole.len() <= MAX_BYTES, "{}", whole.len());
    store.restart(&mut glasses, NOON);
    assert_eq!((board().todos().len(), board().quick().count(), board().waiting().len()), (12, 6, 8));
    for cut in (0..whole.len()).step_by(7) {
        store.bytes = whole[..cut].to_vec();
        store.restart(&mut glasses, NOON);
        let mut other = whole.clone();
        other[cut] ^= 0xFF;
        store.bytes = other;
        store.restart(&mut glasses, NOON);
        screen(&glasses);
    }
}
