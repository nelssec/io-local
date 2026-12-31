//! The teleprompter with a real font and under the real shell: lines fit their column, the shell's
//! own inputs stay the shell's, and the display stays on while it scrolls.

use io_local_app_prompter::wrap::{Lines, SIZE, WIDTH};
use io_local_app_sdk::AppId;
use io_local_desktop_sim::IoLocalAppSet;
use io_local_desktop_sim::soft_backend::SoftBackend;
use io_local_shell::{IoLocalShell, ShellInput};
use io_local_ui::RenderBackend;

/// The glasses' font under another name.
const FONT: &str = "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc";

#[test]
fn lines_set_without_the_font_fit_the_column_in_the_font() {
    let Ok(backend) = SoftBackend::with_font_path(Some(FONT.as_ref())) else { return };
    let texts = [
        include_str!("../../../../README.md").replace('\u{2014}', "-"),
        "The quick brown fox jumps over the lazy dog. WHY WOULD MAMMOTHS WANT WARM WOOL? 0123456789 (42 %) @ $5 & \"so\" - it's fine; really: yes!\n".repeat(9),
        "Zo\u{eb} et Fran\u{e7}ois ont mang\u{e9} \u{e0} No\u{eb}l, \u{fc}ber \u{c4}pfel und \u{d8}l. ".repeat(20),
    ];
    let mut lines = Lines::new();
    let (mut widest, mut count) = (0.0f32, 0);
    for text in &texts {
        let mut end = text.len().min(15_000);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let text = &text[..end];
        lines.set(text);
        for at in 0..lines.len() {
            let line = lines.line(text, at);
            let width = backend.measure_text(line, SIZE).0;
            assert!(width <= WIDTH as f32 + 2.0, "{width} px: {line:?}");
            widest = widest.max(width);
            count += 1;
        }
    }
    println!("{count} lines, the widest {widest} px of {WIDTH}");
    assert!(widest > WIDTH as f32 - 12.0, "the column is not used: {widest}");
}

#[test]
fn the_menu_opens_it_and_a_long_press_leaves() {
    let mut apps = IoLocalAppSet::new();
    let mut shell = IoLocalShell::new_active(&mut apps);
    shell.set_home(AppId::Dashboard, &mut apps);
    let input = |shell: &mut IoLocalShell, apps: &mut IoLocalAppSet, input: ShellInput| {
        shell.handle_input(input, apps);
        (0..30).for_each(|_| shell.tick(0.02, apps));
    };
    for one in [ShellInput::CrownShortPress, ShellInput::CrownRotate(-3), ShellInput::CrownShortPress] {
        input(&mut shell, &mut apps, one);
    }
    assert_eq!(shell.active_app(), AppId::Prompter);
    shell.handle_input(ShellInput::CrownLongPressStart, &mut apps);
    (0..60).for_each(|_| shell.tick(0.02, &mut apps));
    shell.handle_input(ShellInput::CrownLongPressEnd, &mut apps);
    assert_eq!(shell.active_app(), AppId::Dashboard);
}

/// Opened by the phone over the dashboard, with the shell between: it scrolls three seconds later.
#[test]
fn the_phone_opens_it_from_the_dashboard_and_it_begins_by_itself() {
    use io_local_app_prompter::desk::{self, Desk, PAGE};
    use io_local_layout::link::{Info, Keep, NotKept};
    use io_local_protocol::alerts::{AlertKind, banner_id};
    use io_local_protocol::notify::{NotificationToast, NotifyAppKind, NotifyMessage};
    use io_local_protocol::{AppPayload, Follow, PrompterMessage};
    #[derive(Default)]
    struct Table(std::collections::BTreeMap<u8, Vec<u8>>);
    impl Keep for Table {
        fn info(&mut self, _slot: u8) -> Info {
            Info::EMPTY
        }
        fn read(&mut self, slot: u8, out: &mut [u8; PAGE]) -> Option<usize> {
            let bytes = self.0.get(&slot)?;
            out[..bytes.len()].copy_from_slice(bytes);
            Some(bytes.len())
        }
        fn put(&mut self, slot: u8, what: Option<(&str, &[u8])>) -> Result<bool, NotKept> {
            self.0.insert(slot, what.unwrap().1.to_vec());
            Ok(true)
        }
    }
    let text = b"Good evening, and thank you all for coming out on a night like this one, wherever you came from.";
    let (mut desk, mut table) = (Desk::new(), Table::default());
    desk.start(&mut table);
    let mut begin = vec![1, 7, desk::BEGIN, 1, 0, text.len() as u8, 0];
    begin.extend(desk::crc(0, text).to_le_bytes());
    begin.extend(b"Talk");
    desk.take(&begin).unwrap();
    desk.take(&[&[1, 7, desk::PART, 1, 0, 0][..], text].concat()).unwrap();
    while desk.waits() {
        desk.work(&mut table).unwrap();
    }
    let mut apps = IoLocalAppSet::new();
    let mut shell = IoLocalShell::new_active(&mut apps);
    shell.set_home(AppId::Dashboard, &mut apps);
    let mut go = |shell: &mut IoLocalShell, apps: &mut IoLocalAppSet, ms: u32| {
        for _ in 0..ms / 50 {
            shell.tick(0.05, apps);
            apps.prompter.look(&mut desk);
            while apps.prompter.loads() {
                apps.prompter.load(&desk, &mut table);
            }
        }
    };
    // At rest until the display went off, as when the phone is picked up to start it.
    go(&mut shell, &mut apps, 40_000);
    assert!(!shell.should_power_display());
    // Folded, they stay dark.
    shell.system_mut().temple_open = false;
    shell.on_app_payload(&AppPayload::Prompter(PrompterMessage::Show { slot: 1, run: true }), &mut apps);
    go(&mut shell, &mut apps, 200);
    assert!(!shell.should_power_display() && shell.active_app() == AppId::Dashboard);
    shell.system_mut().temple_open = true;
    shell.on_app_payload(&AppPayload::Prompter(PrompterMessage::Show { slot: 1, run: true }), &mut apps);
    go(&mut shell, &mut apps, 1_000);
    assert_eq!((apps.prompter.open_slot(), apps.prompter.running()), (Some(1), false));
    go(&mut shell, &mut apps, 3_000);
    assert!(apps.prompter.running() && shell.should_power_display());

    // It follows the voice line by line, and a message of the phone comes: a turn is still a line of the
    // script and does not open the message. A press puts the banner away, and the next one pauses at once.
    let turn = |shell: &mut IoLocalShell, apps: &mut IoLocalAppSet, steps| {
        shell.handle_input(ShellInput::CrownTurnBegins, apps);
        shell.handle_input(ShellInput::CrownRotate(steps), apps);
    };
    shell.system_mut().ble_connected = true;
    let follow = |how, word| AppPayload::Prompter(PrompterMessage::Follow { slot: 1, how, lines: true, word, pace: 0 });
    shell.on_app_payload(&AppPayload::Prompter(PrompterMessage::Place { slot: 1, word: 0 }), &mut apps);
    shell.on_app_payload(&follow(Follow::Begin, 0), &mut apps);
    go(&mut shell, &mut apps, 1_000);
    assert_eq!((apps.prompter.following(), apps.prompter.line().0), (Some(false), 0));
    let toast = NotificationToast { id: banner_id(7, AlertKind::Other), app: NotifyAppKind::Generic, ttl_ms: 5_000, sender: "Priya".try_into().unwrap(), preview: "Ten minutes".try_into().unwrap(), icon_16x16: None };
    shell.on_notify_message(NotifyMessage::Toast(toast));
    go(&mut shell, &mut apps, 300);
    assert!(shell.toast().is_presenting());
    turn(&mut shell, &mut apps, 1);
    go(&mut shell, &mut apps, 1_200);
    assert_eq!((shell.active_app(), apps.prompter.line().0, apps.prompter.following()), (AppId::Prompter, 1, Some(false)));
    shell.on_app_payload(&follow(Follow::Hears, 14), &mut apps);
    go(&mut shell, &mut apps, 1_200);
    assert!(apps.prompter.line().0 > 1 && shell.toast().is_presenting(), "the voice goes on under it");
    shell.handle_input(ShellInput::CrownShortPress, &mut apps);
    assert!(!shell.toast().is_presenting() && apps.prompter.following() == Some(true));
    go(&mut shell, &mut apps, 1_000);
    shell.handle_input(ShellInput::CrownShortPress, &mut apps);
    assert_eq!(apps.prompter.following(), None);
}
