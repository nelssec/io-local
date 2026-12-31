use super::tests::{Glasses, action};
use super::*;
use io_local_app_sdk::DashboardActionKind as Kind;

const ANSWER: &[u8] = b"Two things: standup at 10 and the roadmap review at 4.";

/// `ms` go by; what the page asks the phone for meanwhile.
fn wait(glasses: &mut Glasses, ms: u32) -> std::vec::Vec<DashboardAction> {
    let mut sent = std::vec::Vec::new();
    for _ in 0..ms / 50 {
        glasses.sys.now_ms = glasses.sys.now_ms.wrapping_add(50);
        let mut cmds = ShellCmdQueue::new();
        glasses.app.tick(0.05, &glasses.sys, &mut glasses.anim, &mut cmds);
        sent.extend(cmds.iter().filter_map(|cmd| match cmd {
            ShellCmd::SendDashboardAction(action) => Some(*action),
            _ => None,
        }));
    }
    sent
}

/// Ask is open, a question was asked, and its answer has just come.
fn answered() -> Glasses {
    let mut glasses = Glasses::new();
    glasses.open(6);
    assert_eq!(wait(&mut glasses, 1_000), [action(Kind::Listen, talk::SPOKEN, 0, 0)]);
    update_feed(FIELD_VOICE, b"listening");
    update_feed(FIELD_VOICE, b"thinking");
    update_feed(FIELD_LAST_QUESTION, b"What is on my calendar tomorrow?");
    update_feed(FIELD_LAST_ANSWER, b"");
    update_feed(FIELD_VOICE, b"asking");
    assert_eq!(wait(&mut glasses, 1_000), []);
    update_feed(FIELD_LAST_ANSWER, ANSWER);
    update_feed(FIELD_VOICE, b"answered");
    glasses
}

#[test]
fn choosing_ask_listens_without_a_second_press() {
    let mut glasses = Glasses::new();
    glasses.open(6);
    assert_eq!(wait(&mut glasses, 350), []);
    assert_eq!(wait(&mut glasses, 50), [action(Kind::Listen, talk::SPOKEN, 0, 0)]);
    assert_eq!(wait(&mut glasses, 60_000), [], "asked for once");
    update_feed(FIELD_VOICE, b"starting");
    assert_eq!(glasses.body(), ["Starting the microphone..."]);
    assert!(glasses.app.stays_awake());
    update_feed(FIELD_VOICE, b"listening");
    assert_eq!(glasses.body()[0], "Listening...");
    // Nobody spoke: it waits for a press, and the display may go dark.
    update_feed(FIELD_VOICE, b"idle");
    assert_eq!(wait(&mut glasses, 60_000), []);
    assert!(!glasses.app.stays_awake());
}

#[test]
fn a_press_or_leaving_comes_before_listening_by_itself() {
    let mut glasses = Glasses::new();
    glasses.open(6);
    assert_eq!(glasses.press(), [action(Kind::Listen, talk::SPOKEN, 0, 0)]);
    assert_eq!(wait(&mut glasses, 5_000), []);
    let mut glasses = {
        drop(glasses);
        Glasses::new()
    };
    glasses.open(6);
    assert!(glasses.app.go_home(&glasses.sys, &mut ShellCmdQueue::new()));
    assert_eq!(wait(&mut glasses, 5_000), []);
}

#[test]
fn while_the_answer_is_worked_out_the_page_says_so_and_a_turn_calls_it_off() {
    let mut glasses = Glasses::new();
    glasses.open(6);
    glasses.press();
    update_feed(FIELD_LAST_QUESTION, b"How far is the moon?");
    update_feed(FIELD_VOICE, b"asking");
    assert_eq!(glasses.screen().header, "ASK");
    assert_eq!(glasses.body(), ["How far is the moon?", "Thinking..."]);
    assert!(glasses.app.stays_awake());
    assert_eq!(glasses.press(), []);
    assert_eq!(glasses.down(), [action(Kind::DiscardDraft, 0, 0, 0)]);
    assert_eq!(glasses.footer(), "Stopped.");
    // Going home does not: the answer is shown there when it comes.
    let mut cmds = ShellCmdQueue::new();
    assert!(glasses.app.go_home(&glasses.sys, &mut cmds));
    assert!(cmds.is_empty());
}

#[test]
fn after_an_answer_has_been_read_it_listens_for_more_with_the_answer_still_there() {
    let mut glasses = answered();
    let read = talk::read_ms(ANSWER.len());
    assert_eq!(wait(&mut glasses, read - 100), []);
    assert!(glasses.app.stays_awake());
    assert_eq!(wait(&mut glasses, 200), [action(Kind::Listen, talk::FOLLOW, 0, 0)]);
    update_feed(FIELD_VOICE, b"listening");
    assert_eq!(glasses.screen().header, "ASK - LISTENING");
    assert_eq!(glasses.body()[1].as_bytes(), ANSWER);
    assert_eq!(glasses.footer(), "Listening for more - turn: stop");
    // Nobody says more: it stays readable, does not listen again, and may go dark.
    update_feed(FIELD_VOICE, b"idle");
    assert_eq!(wait(&mut glasses, 120_000), []);
    assert_eq!(glasses.body()[1].as_bytes(), ANSWER);
    assert_eq!(glasses.footer(), "Press: speak - hold: new topic");
    assert!(!glasses.app.stays_awake());
    assert_eq!(glasses.press(), [action(Kind::Listen, talk::SPOKEN, 0, 0)]);
}

#[test]
fn every_answer_is_followed_once_and_a_press_need_not_wait_for_that() {
    let mut glasses = answered();
    assert_eq!(glasses.press(), [action(Kind::Listen, talk::SPOKEN, 0, 0)]);
    assert_eq!(wait(&mut glasses, 20_000), []);
    for _ in 0..3 {
        for voice in ["listening", "thinking", "asking", "answered"] {
            update_feed(FIELD_VOICE, voice.as_bytes());
            wait(&mut glasses, 50);
        }
        assert_eq!(wait(&mut glasses, 20_000), [action(Kind::Listen, talk::FOLLOW, 0, 0)]);
    }
}

#[test]
fn a_turn_stops_listening_for_more_and_holding_the_crown_begins_a_new_topic() {
    let mut glasses = answered();
    wait(&mut glasses, 12_000);
    update_feed(FIELD_VOICE, b"listening");
    assert_eq!(glasses.down(), [action(Kind::DiscardDraft, 0, 0, 0)]);
    assert_eq!(glasses.footer(), "Stopped.");
    update_feed(FIELD_VOICE, b"idle");
    assert_eq!(glasses.app.hold_use(), HoldUse::NewTopic);
    assert!(glasses.app.held());
    assert_eq!(glasses.app.hold_use(), HoldUse::FirstScreen);
    assert_eq!(wait(&mut glasses, 100), [action(Kind::Listen, talk::AFRESH, 0, 0)]);
    // Held once more there is nothing to forget: the shell takes it home as from any page.
    assert!(!glasses.app.held());
}

#[test]
fn an_answer_nobody_waited_for_on_the_page_is_not_followed() {
    let mut glasses = answered();
    let mut cmds = ShellCmdQueue::new();
    assert!(glasses.app.go_home(&glasses.sys, &mut cmds));
    assert_eq!(wait(&mut glasses, 60_000), []);
    // Nor when it had failed: the phone says so and is idle.
    drop(glasses);
    let mut glasses = Glasses::new();
    glasses.open(6);
    glasses.press();
    update_feed(FIELD_VOICE, b"asking");
    update_feed(FIELD_STATUS, b"Can't reach your relay.");
    update_feed(FIELD_VOICE, b"idle");
    assert_eq!(glasses.body(), ["Can't reach your relay."]);
    assert_eq!(glasses.footer(), "Press: speak - turn: menu");
    assert_eq!(wait(&mut glasses, 60_000), []);
}

#[test]
fn a_link_that_drops_while_it_listens_does_not_leave_it_listening() {
    let mut glasses = Glasses::new();
    glasses.open(6);
    glasses.press();
    for voice in ["starting", "listening", "thinking", "asking"] {
        update_feed(FIELD_STATUS, b"");
        update_feed(FIELD_VOICE, voice.as_bytes());
        assert!(glasses.app.stays_awake());
        link_lost();
        assert_eq!(glasses.body(), ["Lost the phone. Ask again when it is back."], "{voice}");
        assert!(!glasses.app.stays_awake());
    }
    // With nothing under way there is nothing to say.
    update_feed(FIELD_STATUS, b"");
    link_lost();
    assert_eq!(glasses.body(), ["Ask a question out loud."]);
}

/// From the app menu it listens as it does from the dashboard's list, goes home where it came from, and holding the crown
/// begins a new topic in either.
#[test]
fn ask_from_the_app_menu_listens_and_leads_home() {
    let mut glasses = Glasses::new();
    glasses.sys.launch_view = Some(io_local_app_sdk::DashboardView::Ask);
    glasses.app.on_enter(&glasses.sys);
    glasses.sys.launch_view = None;
    let listens: std::vec::Vec<_> = wait(&mut glasses, 1_000).into_iter().filter(|sent| sent.kind == Kind::Listen).collect();
    assert_eq!(listens, [action(Kind::Listen, talk::SPOKEN, 0, 0)]);
    update_feed(FIELD_VOICE, b"idle");
    assert_eq!(glasses.footer(), "Press: speak - turn: home");
    // Nothing to forget yet: the shell takes it home.
    assert!(!glasses.app.held());
    update_feed(FIELD_VOICE, b"asking");
    wait(&mut glasses, 100);
    update_feed(FIELD_LAST_ANSWER, ANSWER);
    update_feed(FIELD_VOICE, b"answered");
    wait(&mut glasses, 100);
    assert_eq!(glasses.footer(), "Press: speak - hold: new topic");
    assert!(glasses.app.held());
    assert_eq!(wait(&mut glasses, 100), [action(Kind::Listen, talk::AFRESH, 0, 0)]);
    glasses.out();
    assert_eq!(glasses.app.view(), View::Glance);
}
