//! Answering a message with a ready reply: the menu, what is sent, and what is said of it.

use crate::tests::Glasses;
use crate::*;
use io_local_app_sdk::DashboardActionKind as Kind;
use io_local_bt::ancs::{PhoneAlert, PhoneNotification};
use io_local_protocol::alerts::{AlertKind, banner_id};
use std::vec::Vec as List;

fn message(uid: u32, app: &str, title: &str) -> PhoneAlert {
    PhoneAlert::New(PhoneNotification {
        uid,
        category: 4,
        app: app.try_into().unwrap(),
        title: title.try_into().unwrap(),
        message: "Are you coming?".try_into().unwrap(),
        negative: "Clear".try_into().unwrap(),
        ..Default::default()
    })
}

fn sam(uid: u32) -> PhoneNotification {
    PhoneNotification { uid, app: "com.apple.MobileSMS".try_into().unwrap(), title: "Sam".try_into().unwrap(), ..Default::default() }
}

/// The glasses with one message, opened.
fn opened(app: &str) -> Glasses {
    let mut glasses = Glasses::new();
    clock(glasses.sys.hour, glasses.sys.minute);
    crate::tests::rows(FIELD_NOTIFY_APP, 1, &["com.apple.MobileSMS\u{1f}Messages", "*"]);
    assert!(phone_alert(&message(7, app, "Sam")).is_some());
    glasses.app.open_notices(0);
    glasses.rest(500);
    glasses.press();
    glasses
}

/// And its reply menu, with three replies from Lens.
fn menu() -> Glasses {
    let mut glasses = opened("com.apple.MobileSMS");
    glasses.down();
    let asked = glasses.press();
    assert_eq!(asked.iter().map(|act| (act.kind, act.arg)).collect::<List<_>>(), [(Kind::ReplyOpen, 1)]);
    update_feed(FIELD_REPLIES, "1\u{1f}Yes\u{1f}No\u{1f}On my way".as_bytes());
    glasses.rest(100);
    glasses
}

impl Glasses {
    fn chosen(&mut self) -> Option<(u32, u8, u8)> {
        let mut cmds = ShellCmdQueue::new();
        let sys = self.sys.clone();
        self.app.on_input(AppInput::CrownPress, &sys, &mut self.anim, &mut cmds);
        cmds.iter().find_map(|cmd| match cmd {
            ShellCmd::Reply { uid, index, tag } => Some((*uid, *index, *tag)),
            _ => None,
        })
    }
    fn lines(&self) -> List<std::string::String> {
        self.screen().lines.iter().map(|line| line.text.as_str().into()).collect()
    }
}

fn said(text: &str) -> Option<std::string::String> {
    update_for_banner(FIELD_REPLIED, 0, 0, 0, text.as_bytes()).map(|banner| std::format!("{}: {}", banner.title, banner.words))
}

#[test]
fn a_ready_reply_is_chosen_sent_once_and_its_outcome_is_a_banner() {
    let mut glasses = menu();
    assert_eq!(glasses.lines(), ["Are you coming?", "> Back", "  Yes", "  No", "  On my way"]);
    assert_eq!((glasses.screen().header.as_str(), glasses.footer().as_str()), ("REPLY - Sam", "Press: back - turn: replies"));
    for _ in 0..4 {
        glasses.down();
    }
    assert_eq!((glasses.lines()[4].as_str(), glasses.footer().as_str()), ("> On my way", "Press: send this"));
    assert_eq!(glasses.chosen(), Some((7, 2, 1)));
    assert_eq!(glasses.chosen(), None, "once");
    assert_eq!(glasses.lines()[1], "Passing it to your iPhone...");
    // Only the message that was answered, and only once.
    let mut out = [0u8; 224];
    assert_eq!((reply_asks(), reply_from(&sam(8)), reply_frame(&mut out)), (true, false, 0));
    assert_eq!((reply_from(&sam(7)), reply_from(&sam(7)), reply_asks()), (true, false, false));
    let len = reply_frame(&mut out);
    let sent = std::string::String::from_utf8_lossy(&out[..len]).into_owned();
    assert!(sent.contains(r#""index":2,"rev":0,"arg":1,"group":0}"#) && sent.ends_with("com.apple.MobileSMS\u{1f}Sam"), "{sent}");
    // The phone takes the message away as it is answered; the outcome is still told.
    phone_alert(&PhoneAlert::Removed(7));
    glasses.rest(100);
    assert_ne!(glasses.footer(), "It is gone from the phone.");
    assert_eq!(said("9\u{1f}Another's"), None);
    assert_eq!(said("1\u{1f}Given to Messages for Sam."), Some("Reply: Given to Messages for Sam.".into()));
    assert_eq!(said("1\u{1f}Given to Messages for Sam."), None, "once");
    assert_eq!(reply_overdue(), None);
}

#[test]
fn only_messages_of_apps_with_a_way_to_answer_offer_it() {
    let glasses = opened("com.apple.MobileSMS");
    assert_eq!(glasses.lines().last().unwrap(), "[Back]  Reply  Clear  Remove from the list");
    drop(glasses);
    let mut glasses = opened("com.example.game");
    assert_eq!(glasses.lines().last().unwrap(), "[Back]  Clear  Remove from the list");
    glasses.down();
    let mut cmds = ShellCmdQueue::new();
    let sys = glasses.sys.clone();
    glasses.app.on_input(AppInput::CrownPress, &sys, &mut glasses.anim, &mut cmds);
    assert!(matches!(cmds.as_slice(), [ShellCmd::PressNotification { uid: 7, positive: false }]));
    // With the phone gone there is nobody to give it to.
    drop(glasses);
    let mut glasses = opened("com.apple.MobileSMS");
    from_phone(FromPhone::Lost);
    glasses.rest(100);
    assert_eq!(glasses.lines().last().unwrap(), "[Back]  Remove from the list");
}

#[test]
fn the_buttons_of_the_phone_are_where_they_were_behind_reply() {
    let mut glasses = opened("com.apple.MobileSMS");
    glasses.down();
    glasses.down();
    assert_eq!(glasses.lines().last().unwrap(), "Back  Reply  [Clear]  Remove from the list");
    let mut cmds = ShellCmdQueue::new();
    let sys = glasses.sys.clone();
    glasses.app.on_input(AppInput::CrownPress, &sys, &mut glasses.anim, &mut cmds);
    assert!(matches!(cmds.as_slice(), [ShellCmd::PressNotification { uid: 7, positive: false }]));
}

#[test]
fn removing_it_from_the_list_stays_the_last_choice_behind_reply_and_the_buttons() {
    let mut glasses = opened("com.apple.MobileSMS");
    for _ in 0..3 {
        glasses.down();
    }
    assert!(glasses.lines().last().unwrap().ends_with("Clear  [Remove from the list]"));
    assert_eq!(glasses.chosen(), None);
    assert!(board().notices().is_empty());
}

#[test]
fn silence_is_never_told_as_sent() {
    // Lens does not answer for the menu.
    let mut glasses = opened("com.apple.MobileSMS");
    glasses.down();
    glasses.press();
    glasses.rest(6_100);
    assert_eq!((glasses.footer().as_str(), glasses.lines().last().unwrap().as_str()), ("No answer from Lens.", "Back  [Reply]  Clear  Remove from the list"));
    // Too late: that menu is closed.
    update_feed(FIELD_REPLIES, "1\u{1f}Yes".as_bytes());
    glasses.rest(100);
    assert_eq!(glasses.lines().last().unwrap(), "Back  [Reply]  Clear  Remove from the list");
    drop(glasses);
    // The phone does not say who it is from: not sent, and a late word from it sends nothing.
    let mut glasses = menu();
    glasses.down();
    assert!(glasses.chosen().is_some());
    uptime(7_900);
    assert_eq!(reply_overdue(), None);
    uptime(8_100);
    assert_eq!(reply_overdue().unwrap().words, "Not sent. The iPhone did not answer.");
    assert_eq!((reply_from(&sam(7)), reply_overdue()), (false, None));
    drop(glasses);
    // Lens has it and says nothing more: neither sent nor not sent. A late word still counts.
    let mut glasses = menu();
    glasses.down();
    assert!(glasses.chosen().is_some());
    assert!(reply_from(&sam(7)));
    uptime(60_100);
    assert_eq!(reply_overdue().unwrap().words, "No answer from Lens. Look on the iPhone if it was sent.");
    assert_eq!(said("1\u{1f}Not sent."), Some("Reply: Not sent.".into()));
    drop(glasses);
    let mut glasses = menu();
    glasses.down();
    assert!(glasses.chosen().is_some());
    assert_eq!(reply_failed().unwrap().words, "Not sent. The iPhone did not answer.");
    assert_eq!((reply_failed(), reply_from(&sam(7)), said("1\u{1f}x")), (None, false, None));
}

#[test]
fn lens_can_say_why_there_is_no_menu_and_back_sends_nothing() {
    let mut glasses = opened("com.apple.MobileSMS");
    glasses.down();
    glasses.press();
    assert!(said("1\u{1f}There are no ready replies. Add some in Lens.").is_some());
    glasses.rest(100);
    assert_eq!(glasses.lines().last().unwrap(), "Back  [Reply]  Clear  Remove from the list");
    drop(glasses);
    let mut glasses = menu();
    assert_eq!(glasses.chosen(), None);
    assert_eq!(glasses.lines().last().unwrap(), "Back  [Reply]  Clear  Remove from the list");
    // Said more meanwhile: the reply was to other words, so the menu closes.
    drop(glasses);
    let mut glasses = menu();
    glasses.down();
    let PhoneAlert::New(mut more) = message(7, "com.apple.MobileSMS", "Sam") else { panic!() };
    more.message = "Never mind".try_into().unwrap();
    phone_alert(&PhoneAlert::Changed(more));
    assert_eq!(glasses.chosen(), None);
}

#[test]
fn a_turn_on_a_banner_opens_what_it_is_about_and_presses_nothing_unseen() {
    let mut glasses = Glasses::new();
    crate::tests::rows(FIELD_NOTIFY_APP, 1, &["*"]);
    phone_alert(&message(7, "com.apple.MobileSMS", "Sam"));
    phone_alert(&message(8, "com.example.game", "Game"));
    for (uid, options) in [(7, "Back  [Reply]  Clear  Remove from the list"), (8, "[Back]  Clear  Remove from the list")] {
        glasses.sys.launch_view = Some(DashboardView::Notice(banner_id(uid, AlertKind::Other)));
        let sys = glasses.sys.clone();
        glasses.app.on_enter(&sys);
        glasses.rest(100);
        assert_eq!((glasses.app.view(), glasses.lines().last().unwrap().as_str()), (View::Notice, options));
    }
    glasses.sys.launch_view = Some(DashboardView::Notice(banner_id(99, AlertKind::Other)));
    let sys = glasses.sys.clone();
    glasses.app.on_enter(&sys);
    assert_eq!(glasses.app.view(), View::Notices);
}

#[test]
fn what_lens_says_of_a_reply_on_the_phone_does_not_come_back_as_news() {
    let _glasses = Glasses::new();
    crate::tests::rows(FIELD_NOTIFY_APP, 1, &["*"]);
    assert_eq!(phone_alert(&message(1, "org.example.glasses", "Reply from the glasses")), None);
    assert_eq!(phone_alert(&message(2, "org.example.glasses", "Reply to Sam")), None);
    assert!(board().notices().is_empty());
    assert!(phone_alert(&message(3, "org.example.glasses", "Glasses left behind")).is_some());
}
