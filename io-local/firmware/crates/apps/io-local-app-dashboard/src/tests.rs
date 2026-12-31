use std::sync::{Mutex, MutexGuard};

use super::*;
use io_local_app_sdk::DashboardActionKind as Kind;

// The board is one static, as on the glasses, so these tests take turns.
static TURN: Mutex<()> = Mutex::new(());

pub(crate) struct Glasses {
    pub app: DashboardApp,
    pub sys: SystemSnapshot,
    pub anim: DefaultAnimBank,
    _turn: MutexGuard<'static, ()>,
}

/// Eight pixels a character: 61 characters to a line.
fn measure(text: &str) -> f32 {
    text.chars().count() as f32 * 8.0
}

impl Glasses {
    pub(crate) fn new() -> Self {
        let turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        reset();
        let mut sys = SystemSnapshot::default();
        sys.ble_connected = true;
        sys.agents = true;
        sys.hour = 15;
        sys.minute = 4;
        Self {
            app: DashboardApp::new(),
            sys,
            anim: DefaultAnimBank::new(),
            _turn: turn,
        }
    }

    pub(crate) fn input(&mut self, input: AppInput) -> std::vec::Vec<DashboardAction> {
        let mut cmds = ShellCmdQueue::new();
        self.app.on_input(input, &self.sys, &mut self.anim, &mut cmds);
        cmds.iter()
            .filter_map(|cmd| match cmd {
                ShellCmd::SendDashboardAction(action) => Some(*action),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn press(&mut self) -> std::vec::Vec<DashboardAction> {
        self.input(AppInput::CrownPress)
    }

    /// One click down, as a turn of its own: the crown had stopped.
    pub(crate) fn down(&mut self) -> std::vec::Vec<DashboardAction> {
        self.rest(500);
        self.input(AppInput::CrownRotate(1))
    }

    /// `ms` go by, and the dashboard is looked in on.
    pub(crate) fn rest(&mut self, ms: u32) {
        self.sys.now_ms = self.sys.now_ms.wrapping_add(ms);
        self.app.tick(0.0, &self.sys, &mut self.anim, &mut ShellCmdQueue::new());
    }

    /// From the resting dashboard, turn down past the to-dos that have a row to the list of
    /// what else there is.
    fn more(&mut self) {
        while self.app.view() == View::Glance {
            self.down();
        }
    }

    pub(crate) fn up(&mut self) -> std::vec::Vec<DashboardAction> {
        self.rest(500);
        self.input(AppInput::CrownRotate(-1))
    }

    /// Out of a page at its top: one turn asks, a second leaves.
    pub(crate) fn out(&mut self) -> std::vec::Vec<DashboardAction> {
        let view = self.app.view();
        assert_eq!(self.up(), []);
        assert_eq!((self.app.view(), self.footer().as_str()), (view, "Turn again to go back"));
        self.up()
    }

    /// From the resting dashboard, open what was once row `row` of the dashboard's own menu:
    /// 1 Live, 2 To-dos, 3 the day and its meetings, 4 Agents as the app menu opens them, and
    /// 5 Translate, 6 Ask, 7 Notifications, 8 Pause from the list a turn of the crown brings up.
    pub(crate) fn open(&mut self, row: u8) {
        assert_eq!(self.app.view(), View::Glance);
        let view = match row {
            1 => DashboardView::Live,
            2 => DashboardView::Todos,
            3 => DashboardView::Day,
            4 => DashboardView::Agents,
            _ => {
                // Past the to-dos that have a row.
                while self.app.view() == View::Glance {
                    self.down();
                }
                for _ in 0..[2, 1, 0, 3][row as usize - 5] {
                    self.down();
                }
                self.press();
                return;
            }
        };
        self.sys.launch_view = Some(view);
        self.app.on_enter(&self.sys);
        self.sys.launch_view = None;
    }

    pub(crate) fn screen(&self) -> Screen {
        self.app.compose(&self.sys, &measure)
    }

    pub(crate) fn body(&self) -> std::vec::Vec<std::string::String> {
        self.screen().lines.iter().map(|line| line.text.as_str().into()).collect()
    }

    pub(crate) fn footer(&self) -> std::string::String {
        self.screen().footer.as_str().into()
    }
}

pub(crate) fn rows(field: u8, rev: u8, rows: &[&str]) {
    if rows.is_empty() {
        update(field, 0, 0, rev, b"");
    }
    for (index, row) in rows.iter().enumerate() {
        update(field, index as u8, rows.len() as u8, rev, row.as_bytes());
    }
}

pub(crate) fn action(kind: Kind, index: u8, rev: u8, arg: u8) -> DashboardAction {
    DashboardAction { kind, index, rev, arg }
}

#[test]
fn the_dashboard_shows_the_clock_what_lens_is_doing_and_the_top_todos() {
    let glasses = Glasses::new();
    update_feed(FIELD_MODE, b"REC 12m - Standup");
    update_feed(FIELD_TALLY, b"4 to-dos - 1 meeting written up today");
    update_feed(FIELD_AGENTS, b"Needs you: relay - 2 working");
    update_feed(FIELD_NEXT_EVENT, b"Roadmap review at 4:00 PM");
    rows(FIELD_TODO, 1, &["Send the deck\x1fTue 3:00 PM", "Call Sam\x1f", "Book flights\x1f", "Renew passport\x1f"]);
    let screen = glasses.screen();
    assert_eq!(screen.header, "3:04 - REC 12m - Standup");
    assert_eq!(
        glasses.body(),
        [
            "4 to-dos - 1 meeting written up today",
            "- Send the deck - Tue 3:00 PM",
            "- Call Sam",
            "- Book flights",
            "Roadmap review at 4:00 PM",
        ]
    );
    assert_eq!(screen.footer, "Needs you: relay - 2 working");
}

#[test]
fn something_fresh_takes_over_the_dashboard_and_midnight_reads_twelve() {
    let mut glasses = Glasses::new();
    glasses.sys.hour = 0;
    rows(FIELD_TODO, 1, &["Send the deck\x1f"]);
    update_feed(FIELD_HIGHLIGHT, b"Written up: Roadmap. We agreed to ship the relay first.");
    update_feed(FIELD_TALLY, b"1 to-do");
    assert_eq!(glasses.screen().header, "12:04 - BEACON");
    assert_eq!(
        glasses.body(),
        ["Written up: Roadmap. We agreed to ship the relay first.", "1 to-do"]
    );
}

#[test]
fn an_empty_dashboard_says_whether_the_phone_is_there() {
    let mut glasses = Glasses::new();
    assert_eq!(glasses.body(), ["Waiting for Lens on your phone."]);
    glasses.sys.ble_connected = false;
    assert_eq!(glasses.body(), ["Phone not connected. Open Lens."]);
}

#[test]
fn the_crown_reaches_every_view_and_turning_up_past_the_top_goes_back() {
    let mut glasses = Glasses::new();
    // One press from the resting dashboard asks the shell for the app menu, and stays put.
    let mut cmds = ShellCmdQueue::new();
    glasses.app.on_input(AppInput::CrownPress, &glasses.sys, &mut glasses.anim, &mut cmds);
    assert!(matches!(cmds.as_slice(), [ShellCmd::OpenMenu]), "{cmds:?}");
    assert_eq!(glasses.app.view(), View::Glance);
    // Something new from the phone does not change that.
    notified("Messages", "Jo", "Running late", 904);
    let mut cmds = ShellCmdQueue::new();
    glasses.app.on_input(AppInput::CrownPress, &glasses.sys, &mut glasses.anim, &mut cmds);
    assert!(matches!(cmds.as_slice(), [ShellCmd::OpenMenu]), "{cmds:?}");
    assert_eq!(glasses.app.view(), View::Glance);
    reset();

    // A turn brings up what the app menu has no item for.
    glasses.down();
    assert_eq!(glasses.app.view(), View::Menu);
    assert_eq!(glasses.screen().header, "MORE");
    assert_eq!(glasses.body(), ["> Notifications", "  Ask", "  Translate", "  Pause 30 min"]);
    glasses.press();
    assert_eq!(glasses.app.view(), View::Notices);
    assert_eq!(glasses.body(), ["Nothing from your phone yet."]);
    glasses.out();
    assert_eq!(glasses.app.view(), View::Menu);
    glasses.down();
    assert!(glasses.body().iter().any(|row| row == "> Ask"));
    glasses.up();
    assert_eq!(glasses.app.view(), View::Menu);
    glasses.out();
    assert_eq!(glasses.app.view(), View::Glance);

    // What the app menu opens goes home from its top; what the list opens goes back to the list.
    for (row, view, back) in [
        (2, View::Todos, View::Glance),
        (3, View::Meetings, View::Glance),
        (4, View::Agents, View::Glance),
        (5, View::Translate, View::Menu),
        (6, View::Ask, View::Menu),
    ] {
        glasses.open(row);
        assert_eq!(glasses.app.view(), view);
        glasses.out();
        assert_eq!(glasses.app.view(), back, "{view:?}");
        for _ in 0..5 {
            if glasses.app.view() != View::Glance {
                glasses.up();
            }
        }
        assert_eq!(glasses.app.view(), View::Glance);
    }
    // Ask and Translate opened from the app menu go home from it too, and say so; opened from
    // the list after that, they go back to the list again.
    for (view, row, shown) in [(DashboardView::Translate, 5, View::Translate), (DashboardView::Ask, 6, View::Ask)] {
        glasses.sys.launch_view = Some(view);
        glasses.app.on_enter(&glasses.sys);
        glasses.sys.launch_view = None;
        assert_eq!(glasses.app.view(), shown);
        assert!(glasses.footer().ends_with("turn: home"), "{}", glasses.footer());
        glasses.out();
        assert_eq!(glasses.app.view(), View::Glance);
        glasses.open(row);
        assert_eq!(glasses.app.view(), shown);
        assert!(glasses.footer().ends_with("turn: menu"), "{}", glasses.footer());
        glasses.out();
        assert_eq!(glasses.app.view(), View::Menu);
    }
    // The app menu's own view of the day is not the resting one.
    glasses.sys.launch_view = Some(DashboardView::Live);
    glasses.app.on_enter(&glasses.sys);
    assert_eq!(glasses.app.view(), View::Live);
    glasses.press();
    assert_eq!(glasses.app.view(), View::Glance);
}

#[test]
fn pressing_a_todo_reports_it_done_and_takes_it_off_the_list() {
    let mut glasses = Glasses::new();
    rows(FIELD_TODO, 7, &["Send the deck\x1f", "Call Sam\x1fWed", "Book flights\x1f"]);
    glasses.open(2);
    assert_eq!(glasses.screen().header, "TO-DOS - 3");
    assert_eq!(glasses.body(), ["> Send the deck", "  Call Sam - Wed", "  Book flights"]);
    glasses.down();
    assert_eq!(glasses.press(), [action(Kind::TodoDone, 1, 7, 0)]);
    assert_eq!(glasses.body(), ["  Send the deck", "> Book flights"]);
    assert_eq!(glasses.footer(), "Done: Call Sam");

    // The rows no longer match what the phone has, so a second press waits for its next list.
    assert_eq!(glasses.press(), []);
    assert_eq!(glasses.footer(), "Updating. Try again.");
    rows(FIELD_TODO, 8, &["Send the deck\x1f", "Book flights\x1f"]);
    assert_eq!(glasses.press(), [action(Kind::TodoDone, 1, 8, 0)]);
    assert_eq!(glasses.body(), ["> Send the deck"]);
}

#[test]
fn nothing_is_reported_while_a_new_list_is_still_arriving() {
    let mut glasses = Glasses::new();
    rows(FIELD_TODO, 1, &["a\x1f", "b\x1f"]);
    glasses.open(2);
    update(FIELD_TODO, 0, 2, 2, b"c\x1f");
    assert_eq!(glasses.press(), []);
    assert_eq!(glasses.body(), ["> c", "  b"]);
    update(FIELD_TODO, 1, 2, 2, b"d\x1f");
    assert_eq!(glasses.press(), [action(Kind::TodoDone, 0, 2, 0)]);
}

#[test]
fn without_the_phone_nothing_is_reported_or_changed() {
    let mut glasses = Glasses::new();
    rows(FIELD_TODO, 1, &["Send the deck\x1f"]);
    glasses.open(2);
    glasses.sys.ble_connected = false;
    assert_eq!(glasses.press(), []);
    assert_eq!(glasses.body(), ["> Send the deck"]);
    assert_eq!(glasses.footer(), "Phone not connected.");
}

#[test]
fn a_meeting_shows_its_summary_and_a_press_swaps_to_its_action_items() {
    let mut glasses = Glasses::new();
    rows(
        FIELD_MEETING,
        3,
        &["Tue 3:00 PM\x1fRoadmap\x1fWe agreed the plan.", "Mon 9:30 AM\x1fStandup\x1fNothing blocked."],
    );
    update(FIELD_MEETING_ACTIONS, 0, 2, 3, b"Send the deck. Book the room.");
    update_feed(FIELD_AGENDA, b"930 960 - Design review\n1020 1050 - Supplier call");
    glasses.open(3);
    // The day first: what is still to come, and that there is more a turn away.
    assert_eq!(glasses.screen().header, "TODAY");
    assert_eq!(glasses.body(), ["3:30 PM - Design review", "5:00 PM - Supplier call"]);
    assert_eq!(glasses.screen().footer, "Turn: the meetings written up");
    assert_eq!(glasses.press(), []);
    glasses.down();
    assert_eq!(glasses.screen().header, "MEETING 1/2 - Tue 3:00 PM");
    assert_eq!(glasses.body(), ["Roadmap", "We agreed the plan."]);
    assert_eq!(glasses.press(), []);
    assert_eq!(glasses.body(), ["Roadmap", "Send the deck. Book the room."]);
    glasses.down();
    assert_eq!(glasses.screen().header, "MEETING 2/2 - Mon 9:30 AM");
    assert_eq!(glasses.body(), ["Standup", "Nothing blocked."]);
    glasses.press();
    assert_eq!(glasses.body(), ["Standup", "No action items."]);
}

fn with_agents(glasses: &mut Glasses) {
    rows(FIELD_AGENT, 5, &["blocked\x1frelay", "working\x1fglasses firmware"]);
    update_feed(FIELD_QUICK_REPLIES, b"Yes\x1fContinue\x1fNo\x1fStop");
    glasses.open(4);
}

#[test]
fn opening_an_agent_asks_for_what_it_said_and_offers_ways_to_answer() {
    let mut glasses = Glasses::new();
    with_agents(&mut glasses);
    assert_eq!(glasses.body(), ["> relay - needs you", "  glasses firmware - working"]);
    glasses.down();
    assert_eq!(glasses.press(), [action(Kind::AgentOpen, 1, 5, 0)]);
    assert_eq!(glasses.screen().header, "glasses firmware - working");
    assert_eq!(glasses.body(), ["Reading what it said...", "[Speak]  Yes  Continue  No  Stop  Output"]);
    update(FIELD_AGENT_REPLY, 1, 2, 5, b"All 14 emulator tests pass.");
    assert_eq!(glasses.body()[0], "All 14 emulator tests pass.");

    glasses.down();
    glasses.down();
    assert_eq!(glasses.body()[1], "Speak  Yes  [Continue]  No  Stop  Output");
    assert_eq!(glasses.press(), [action(Kind::AgentReply, 1, 5, 1)]);
    assert_eq!(glasses.footer(), "Sent: Continue");
    for _ in 0..9 {
        glasses.down();
    }
    assert_eq!(glasses.body()[1], "Speak  Yes  Continue  No  Stop  [Output]");
    for _ in 0..5 {
        glasses.up();
    }
    assert_eq!(glasses.app.view(), View::Agent);
    glasses.out();
    assert_eq!(glasses.app.view(), View::Agents);
}

#[test]
fn speaking_to_an_agent_goes_listen_draft_send() {
    let mut glasses = Glasses::new();
    with_agents(&mut glasses);
    glasses.press();
    assert_eq!(glasses.press(), [action(Kind::Listen, 0, 5, 1)]);

    update_feed(FIELD_VOICE, b"listening");
    assert_eq!(glasses.screen().header, "SPEAK - relay");
    assert_eq!(glasses.body()[0], "Listening...");
    assert_eq!(glasses.press(), [action(Kind::StopListening, 0, 0, 0)]);

    update_feed(FIELD_VOICE, b"thinking");
    assert_eq!(glasses.press(), []);

    update_feed(FIELD_VOICE, b"idle");
    update_feed(FIELD_DRAFT, b"Yes, go ahead and merge it.");
    assert_eq!(glasses.body(), ["Yes, go ahead and merge it."]);
    assert_eq!(glasses.footer(), "Press: send - turn: discard");
    assert_eq!(glasses.press(), [action(Kind::SendDraft, 0, 0, 0)]);
    assert_eq!(glasses.footer(), "Sending...");

    update_feed(FIELD_DRAFT, b"");
    assert_eq!(glasses.screen().header, "relay - needs you");
}

#[test]
fn turning_the_crown_throws_a_draft_away_and_a_tap_on_the_temple_does_not() {
    let mut glasses = Glasses::new();
    glasses.open(6);
    assert_eq!(glasses.press(), [action(Kind::Listen, 1, 0, 0)]);
    update_feed(FIELD_DRAFT, b"What is on my calendar tomorrow?");
    assert_eq!(glasses.screen().header, "SPEAK - ASK");
    assert_eq!(glasses.down(), [action(Kind::DiscardDraft, 0, 0, 0)]);
    assert_eq!(glasses.app.view(), View::Ask);

    update_feed(FIELD_DRAFT, b"");
    update_feed(FIELD_VOICE, b"listening");
    let mut cmds = ShellCmdQueue::new();
    glasses.app.on_input(AppInput::TempleTap, &glasses.sys, &mut glasses.anim, &mut cmds);
    // A jolt taken for a tap on the temple (pressing the crown causes one) changes nothing.
    assert!(cmds.is_empty());
    assert_eq!(glasses.app.view(), View::Ask);

    // Nor does it stop a translation.
    update_feed(FIELD_VOICE, b"translating");
    glasses.app.on_input(AppInput::TempleTap, &glasses.sys, &mut glasses.anim, &mut cmds);
    assert!(cmds.is_empty());
}

#[test]
fn ask_shows_the_last_question_and_answer() {
    let mut glasses = Glasses::new();
    glasses.open(6);
    assert_eq!(glasses.body(), ["Ask a question out loud."]);
    update_feed(FIELD_LAST_QUESTION, b"What is on my calendar tomorrow?");
    update_feed(FIELD_LAST_ANSWER, b"Two things: standup at 10 and the roadmap review at 4.");
    assert_eq!(
        glasses.body(),
        ["What is on my calendar tomorrow?", "Two things: standup at 10 and the roadmap review at 4."]
    );
}

#[test]
fn translate_is_switched_on_and_off_by_a_press_and_off_by_leaving() {
    let mut glasses = Glasses::new();
    glasses.open(5);
    assert_eq!(glasses.screen().header, "TRANSLATE - off");
    assert_eq!(glasses.press(), [action(Kind::Translate, 0, 0, 1)]);
    update_feed(FIELD_VOICE, b"translating");
    update_feed(FIELD_TRANSLATION, b"Where is the station?");
    update_feed(FIELD_HEARD, b"Wo ist der Bahnhof?");
    assert_eq!(glasses.screen().header, "TRANSLATE - listening");
    assert_eq!(glasses.body(), ["Where is the station?", "Wo ist der Bahnhof?"]);
    assert_eq!(glasses.press(), [action(Kind::Translate, 0, 0, 0)]);
    // Still translating while it asks.
    assert_eq!(glasses.out(), [action(Kind::Translate, 0, 0, 0)]);
    assert_eq!(glasses.app.view(), View::Menu);
}

#[test]
fn what_is_being_said_shows_quietly_and_nothing_moves_when_its_translation_comes() {
    let say = |field: u8, interim: u8, words: &str| update(field, interim, 0, 0, words.as_bytes());
    let mut glasses = Glasses::new();
    glasses.open(5);
    update_feed(FIELD_TRANSLATION, b"");
    update_feed(FIELD_VOICE, b"translating");
    assert_eq!(glasses.body(), ["Waiting for speech..."]);
    let seen = |glasses: &mut Glasses| -> std::vec::Vec<(std::string::String, Tone)> {
        glasses.screen().lines.iter().map(|line| (line.text.as_str().into(), line.tone)).collect()
    };
    let row = |words: &str, tone: Tone| (std::string::String::from(words), tone);
    // Still being said, then said, then translated: one place for each of the two.
    say(FIELD_HEARD, 1, "Wo ist");
    assert_eq!(seen(&mut glasses)[2..], [row("Wo ist", Tone::Dim)]);
    say(FIELD_HEARD, 2, "Wo ist der Bahnhof?");
    assert_eq!(seen(&mut glasses)[2..], [row("Wo ist der Bahnhof?", Tone::Normal)]);
    say(FIELD_TRANSLATION, 0, "Where is the station?");
    say(FIELD_HEARD, 0, "Wo ist der Bahnhof?");
    let done = [row("Where is the station?", Tone::Bright), row("", Tone::Bright), row("Wo ist der Bahnhof?", Tone::Dim)];
    assert_eq!(seen(&mut glasses), done);
    // The next one begins beneath it, and the translation stays to be read.
    say(FIELD_HEARD, 1, "Und das");
    assert_eq!(seen(&mut glasses)[0], done[0]);
    assert_eq!(seen(&mut glasses)[2], row("Und das", Tone::Dim));
    // English so far is quieter than English that is finished.
    say(FIELD_TRANSLATION, 1, "And the");
    assert_eq!(seen(&mut glasses)[0], row("And the", Tone::Normal));
    // Over: the page is as an older Lens has it.
    update_feed(FIELD_VOICE, b"idle");
    update_feed(FIELD_TRANSLATION, b"Where is the station?");
    update_feed(FIELD_HEARD, b"Wo ist der Bahnhof?");
    assert_eq!(glasses.body(), ["Where is the station?", "Wo ist der Bahnhof?"]);
}

#[test]
fn the_phone_status_line_shows_until_the_glasses_have_something_to_say() {
    let mut glasses = Glasses::new();
    rows(FIELD_TODO, 1, &["a\x1f"]);
    glasses.open(2);
    update_feed(FIELD_STATUS, b"Can't reach the desktop.");
    assert_eq!(glasses.footer(), "Can't reach the desktop.");
    glasses.press();
    assert_eq!(glasses.footer(), "Done: a");
    let mut cmds = ShellCmdQueue::new();
    glasses.app.tick(3.5, &glasses.sys, &mut glasses.anim, &mut cmds);
    assert_eq!(glasses.footer(), "Can't reach the desktop.");
}

#[test]
fn opening_the_app_asks_the_phone_for_everything_once_it_is_connected() {
    let mut glasses = Glasses::new();
    glasses.sys.ble_connected = false;
    glasses.app.on_enter(&glasses.sys);
    let mut cmds = ShellCmdQueue::new();
    glasses.app.tick(0.1, &glasses.sys, &mut glasses.anim, &mut cmds);
    assert!(cmds.is_empty());
    glasses.sys.ble_connected = true;
    glasses.app.tick(0.1, &glasses.sys, &mut glasses.anim, &mut cmds);
    glasses.app.tick(0.1, &glasses.sys, &mut glasses.anim, &mut cmds);
    assert!(matches!(
        cmds.as_slice(),
        [ShellCmd::SendDashboardAction(DashboardAction { kind: Kind::Refresh, .. })]
    ));
}

#[test]
fn long_text_wraps_at_words_and_ends_with_dots_when_it_runs_out_of_room() {
    let mut glasses = Glasses::new();
    with_agents(&mut glasses);
    glasses.press();
    update(FIELD_AGENT_REPLY, 0, 2, 5, "word ".repeat(60).as_bytes());
    let body = glasses.body();
    assert_eq!(body.len(), 5);
    for line in &body {
        assert!(measure(line) <= TEXT_WIDTH, "{line:?}");
        assert!(!line.starts_with(' ') && !line.ends_with(' '));
    }
    assert_eq!(body[0], "word ".repeat(12).trim_end());
    assert!(body[3].starts_with("word word") && body[3].ends_with("..."));
    assert!(body[4].starts_with("[Speak]"));

    // One unbroken run wider than the screen is cut, not dropped.
    update(FIELD_AGENT_REPLY, 0, 2, 5, "x".repeat(200).as_bytes());
    let body = glasses.body();
    assert!(body[0].ends_with("...") && measure(&body[0]) <= TEXT_WIDTH);
    assert_eq!(body.len(), 2);
}

#[test]
fn rows_wider_than_the_screen_are_cut_with_dots_and_multibyte_text_is_safe() {
    let mut glasses = Glasses::new();
    let long = "é".repeat(40) + "\x1fTue";
    rows(FIELD_TODO, 1, &[&long, "ok\x1f"]);
    glasses.open(2);
    let body = glasses.body();
    assert!(body[0].starts_with("> ééé"));
    assert!(measure(&body[0]) <= TEXT_WIDTH);
    update_feed(FIELD_STATUS, "status ".repeat(20).as_bytes());
    assert!(glasses.footer().ends_with("..."));
    assert!(measure(&glasses.footer()) <= TEXT_WIDTH);
}

#[test]
fn the_weather_icon_follows_the_words_and_the_time_of_day() {
    use super::Sky;
    for (words, hour, sky) in [
        ("Clear", 12, Sky::Sun),
        ("Clear", 23, Sky::Moon),
        ("Mostly Clear", 5, Sky::PartCloud),
        ("Partly Cloudy", 12, Sky::PartCloud),
        ("Mostly Cloudy", 12, Sky::Cloud),
        ("Heavy Rain", 12, Sky::Rain),
        ("Rain in 12 min", 12, Sky::Rain),
        ("Thunderstorms", 12, Sky::Storm),
        ("Snow", 12, Sky::Snow),
        ("Foggy", 12, Sky::Fog),
        ("", 12, Sky::Sun),
    ] {
        assert_eq!(Sky::of(words, hour), sky, "{words} at {hour}");
    }
}

#[test]
fn an_agents_output_opens_at_its_newest_lines_and_the_crown_scrolls_it() {
    let mut glasses = Glasses::new();
    with_agents(&mut glasses);
    glasses.press();
    for _ in 0..5 {
        glasses.down();
    }
    assert!(glasses.press().is_empty(), "the output is already on its way; opening it asks for nothing");
    assert_eq!(glasses.app.view(), View::Output);
    assert_eq!(glasses.body(), ["Reading its window..."]);

    let lines: std::vec::Vec<std::string::String> = (1..=12).map(|n| format!("line {n}")).collect();
    let borrowed: std::vec::Vec<&str> = lines.iter().map(|line| line.as_str()).collect();
    rows(FIELD_AGENT_OUTPUT, 1, &borrowed);
    assert_eq!(glasses.screen().header, "relay - lines 8-12 of 12");
    assert_eq!(glasses.body(), ["line 8", "line 9", "line 10", "line 11", "line 12"]);
    glasses.up();
    assert_eq!(glasses.body()[0], "line 5");
    for _ in 0..5 {
        glasses.up();
    }
    assert_eq!(glasses.body()[0], "line 1");
    assert_eq!(glasses.app.view(), View::Output, "turning up past the top stays put");
    for _ in 0..9 {
        glasses.down();
    }
    assert_eq!(glasses.body()[4], "line 12");

    // A newer, shorter window replaces the old one whole.
    rows(FIELD_AGENT_OUTPUT, 2, &["only line"]);
    assert_eq!(glasses.body(), ["only line"]);
    glasses.press();
    assert_eq!(glasses.app.view(), View::Agent);
}

#[test]
fn a_route_puts_the_map_data_on_the_board_and_bad_data_is_dropped() {
    let _glasses = Glasses::new();
    assert_eq!(board().nav(), "");
    update_feed(FIELD_NAV, b"670 ft\x1fTurn left\x1f2.7 mi\x1f\x1fto Costco\x1fleft");
    update_feed(FIELD_NAV_POSE, b"8090007f");
    assert_eq!(board().pose(), Some(Pose { at: (0x80, 0x90), cos: 0, sin: 127 }));
    update_feed(FIELD_NAV_POSE, b"80zz007f");
    assert_eq!(board().pose(), None, "a pose that is not hex is no pose");
    update_feed(FIELD_NAV_ROUTE, b"80808090ff00zzzz1234");
    assert_eq!(board().route(), [(0x80, 0x80), (0x80, 0x90), (0xff, 0x00)], "stops at the first bad point");
    rows(FIELD_NAV_ROAD, 1, &["080809080", "3101020", "9"]);
    let roads = board().roads();
    assert_eq!(roads.len(), 3);
    assert_eq!((roads[0].kind, roads[0].points.as_slice()), (0, &[(0x80, 0x80), (0x90, 0x80)][..]));
    assert_eq!((roads[1].kind, roads[1].points.len()), (3, 1));
    assert_eq!((roads[2].kind, roads[2].points.len()), (3, 0), "an unknown size counts as the smallest");
    update(FIELD_NAV_ROAD, 0, 0, 2, b"");
    assert!(board().roads().is_empty());
}

#[test]
fn the_map_turns_so_the_way_the_wearer_faces_is_up() {
    let here = (128, 128);
    let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 0.2 && (a.1 - b.1).abs() < 0.2;
    // Facing north: a point 50 m north is straight up, one 50 m east is to the right.
    let north = Pose { at: here, cos: 127, sin: 0 };
    assert!(near(map::on_lens((128, 138), north.at, north.way(), MAP_SCALE, (100.0, 100.0)), (100.0, 88.0)));
    assert!(near(map::on_lens((138, 128), north.at, north.way(), MAP_SCALE, (100.0, 100.0)), (112.0, 100.0)));
    // Facing east: the point to the east is now straight up, and north is to the left.
    let east = Pose { at: here, cos: 0, sin: 127 };
    assert!(near(map::on_lens((138, 128), east.at, east.way(), MAP_SCALE, (100.0, 100.0)), (100.0, 88.0)));
    assert!(near(map::on_lens((128, 138), east.at, east.way(), MAP_SCALE, (100.0, 100.0)), (88.0, 100.0)));
}

/// Draw the current view through the glasses' own command encoder and report how many of the
/// command buffer's words one eye takes, and whether it ran out.
fn encoded(glasses: &mut Glasses, font: &[u8]) -> (usize, bool) {
    encoded_page(font, |painter| {
        let mut hits = HitTable::<32>::new();
        glasses.app.render(painter, &glasses.sys, &mut glasses.anim, &mut hits);
    })
}

type Encoder<'a, 'b> = io_local_gpu_backend::Gc265Backend<'a, 'b, [u8], 512, 512, 512>;

fn encoded_page(font: &[u8], draw: impl FnOnce(&mut StereoPainter<'_, Encoder<'_, '_>>)) -> (usize, bool) {
    use io_local_font::{GlyphAtlas, TtfFont};
    use io_local_gpu::cmdbuf::{CommandBuffer, StereoTrack, TessConfig};
    use io_local_gpu::{GPU_CMD_WORDS, GPU_GRAD_SLOTS, GPU_L8_STRIDE, GPU_VIEWPORT_H, GPU_VIEWPORT_W, Gpu25DRecorder, SurfaceDesc, TargetFormat};
    use io_local_gpu_backend::{Gc265Backend, GpuMaskTextures};
    let ttf = TtfFont::parse(font).unwrap();
    let mut cmd_buf = Box::new(CommandBuffer::<GPU_CMD_WORDS>::new());
    let mut ramps = [[0u8; 256]; GPU_GRAD_SLOTS];
    let mut atlas = Box::new(GlyphAtlas::<512, 512, 512>::new());
    let masks = Box::new(GpuMaskTextures::new_populated());
    let mut stereo = StereoTrack::new();
    stereo.reset(true);
    let tess = TessConfig::for_dimensions(GPU_VIEWPORT_W as u16, GPU_VIEWPORT_H as u16);
    let target = SurfaceDesc {
        bus_addr: 0x2110_0000,
        width: GPU_VIEWPORT_W as u16,
        height: GPU_VIEWPORT_H as u16,
        stride: GPU_L8_STRIDE as u32,
        format: TargetFormat::L8,
    };
    let addrs: [u32; GPU_GRAD_SLOTS] = core::array::from_fn(|i| 0x2113_0000 + (i as u32) * 0x100);
    let mut rec = Gpu25DRecorder::new(&mut cmd_buf, &mut ramps, addrs, target, tess).with_stereo_track(&mut stereo);
    rec.begin_frame(0.0, 0.0);
    let overflow = {
        let mut backend = Gc265Backend::new(
            &mut rec,
            &mut atlas,
            0x2114_0000,
            masks.radial.source_desc(0x2118_0000),
            masks.edge_fade.source_desc(0x2118_1000),
        )
        .with_font(&ttf, font);
        backend.clear(0);
        {
            draw(&mut StereoPainter::new(&mut backend));
        }
        backend.had_overflow()
    };
    let _ = rec.finish_commands();
    (rec.cmd_buf().len_words(), overflow)
}

#[test]
fn the_map_with_no_route_is_not_a_route() {
    let mut glasses = Glasses::new();
    assert_eq!((map::mark(&glasses.sys, map::Look::Flat), map::heading(&glasses.sys), map::problem(&glasses.sys)), (Some(0), None, None));
    rows(FIELD_NAV_ROAD, 1, &["180809080", "380808090"]);
    update_feed(FIELD_NAV_POSE, b"8090007f");
    // The road lines alone are not a map: the words that say so come last.
    assert_eq!((map::mark(&glasses.sys, map::Look::Flat), map::heading(&glasses.sys)), (Some(0), None));
    update_feed(FIELD_NAV, b"\x1fMain St\x1f\x1f\x1f\x1fmap");
    assert_eq!(board().nav(), "", "the dashboard shows no driving screen for it");
    assert_eq!(doing(&glasses.sys) & io_local_protocol::alerts::HOLD_NAVIGATION, 0);
    assert_eq!(glasses.screen().header, "3:04 - BEACON");
    let first = map::mark(&glasses.sys, map::Look::Flat);
    assert!(first > Some(0));
    // As the phone says they go, and as the head faces once the compass counts from true north.
    assert_eq!(map::heading(&glasses.sys), Some(90.0));
    glasses.sys.compass_deg = Some(200);
    assert_eq!(map::heading(&glasses.sys), Some(90.0));
    glasses.sys.compass_true = true;
    assert_eq!(map::heading(&glasses.sys), Some(200.0));
    assert_ne!(map::mark(&glasses.sys, map::Look::Flat), first, "what turns it is said on the page");
    // Neither known: north is up. And back.
    update_feed(FIELD_NAV_POSE, b"80900000");
    assert_eq!(map::heading(&glasses.sys), Some(200.0));
    glasses.sys.compass_deg = None;
    assert_eq!(map::heading(&glasses.sys), Some(0.0));
    update_feed(FIELD_NAV_POSE, b"8090007f");
    glasses.sys.compass_deg = Some(200);
    // A new set of roads is not looked at until all of it is there.
    update(FIELD_NAV_ROAD, 0, 2, 2, b"180809080");
    assert_eq!(map::mark(&glasses.sys, map::Look::Flat), None);
    update(FIELD_NAV_ROAD, 1, 2, 2, b"180809080");
    assert!(map::mark(&glasses.sys, map::Look::Flat).is_some_and(|mark| Some(mark) != first && mark != 0));
    // Why there is none, in place of a map.
    update_feed(FIELD_NAV_POSE, b"");
    update_feed(FIELD_NAV, b"\x1fOpen Lens\x1f\x1f\x1f\x1fmap");
    assert_eq!((map::heading(&glasses.sys), map::problem(&glasses.sys)), (None, Some("Open Lens")));
    glasses.sys.ble_connected = false;
    assert_eq!((map::mark(&glasses.sys, map::Look::Flat), map::problem(&glasses.sys)), (Some(0), None));
}

#[test]
fn every_view_at_its_fullest_fits_the_glasses_command_buffer() {
    let Some(font) = std::env::var_os("IO_LOCAL_TEST_FONT").and_then(|path| std::fs::read(path).ok()) else {
        eprintln!("skipped: set IO_LOCAL_TEST_FONT to a .ttf file");
        return;
    };
    let wide = "The quick brown fox jumps over the lazy dog and keeps going for a while longer";
    let mut glasses = Glasses::new();
    update_feed(FIELD_MODE, b"All-day listening on");
    // Every mark of something old as well.
    update_feed(FIELD_FRESH, b"9000 9000 9000 9000 9000");
    update_feed(FIELD_WEATHER, b"Thunderstorms 58 - high 61 low 49");
    update_feed(FIELD_NEXT_EVENT, wide.as_bytes());
    update_feed(FIELD_AGENTS, b"3 agents need you - 4 done - 2 working");
    let many: std::vec::Vec<std::string::String> = (0..12).map(|n| format!("{wide} {n}")).collect();
    let many: std::vec::Vec<&str> = many.iter().map(|row| &row[..60]).collect();
    rows(FIELD_TODO, 1, &many[..8]);
    let long_note = format!("{wide} {wide} {wide}");
    let mut worst = (0usize, "");
    let mut check = |glasses: &mut Glasses, name: &'static str| {
        let (words, overflow) = encoded(glasses, &font);
        eprintln!("{name}: {words} of {} words", io_local_gpu::GPU_CMD_WORDS);
        assert!(!overflow, "{name} overflowed the command buffer");
        if words > worst.0 {
            worst = (words, name);
        }
    };
    // The resting dashboard with everything on it at once: a meeting on, six more on the day
    // bar, rain in every slot of the hour, two long rows, a long note and a low battery.
    glasses.sys.hour = 15;
    glasses.sys.battery_left_pct = 9;
    let agenda: std::vec::Vec<std::string::String> = (0..6).map(|n| format!("{} {} 899 {}", 890 + n * 40, 929 + n * 40, &wide[..40])).collect();
    update_feed(FIELD_AGENDA, agenda.join("\n").as_bytes());
    update_feed(FIELD_RAIN, b"900 999999999999");
    update_feed(FIELD_SUN, b"1200");
    update_feed(FIELD_PLACE, b"A Town With A Very Long Name Here");
    update_feed(FIELD_HIGHLIGHT, long_note.as_bytes());
    check(&mut glasses, "home");
    for n in 0..8 {
        notified("Outlook", "Somebody With A Long Name", wide, 890 + n);
    }
    check(&mut glasses, "home with notifications");
    glasses.more();
    glasses.press();
    assert_eq!(glasses.app.view(), View::Notices);
    check(&mut glasses, "notifications");
    drop(glasses);
    let mut glasses = Glasses::new();
    rows(FIELD_TODO, 1, &many[..8]);
    glasses.press();
    check(&mut glasses, "menu");
    drop(glasses);
    let mut glasses = Glasses::new();
    rows(FIELD_TODO, 1, &many[..8]);
    glasses.open(2);
    assert_eq!(glasses.app.view(), View::Todos);
    check(&mut glasses, "todos");
    drop(glasses);
    let mut glasses = Glasses::new();
    let agents: std::vec::Vec<std::string::String> = (0..11).map(|n| format!("working\x1fAgent number {n} with a long name")).collect();
    let agents: std::vec::Vec<&str> = agents.iter().map(|row| row.as_str()).collect();
    rows(FIELD_AGENT, 5, &agents);
    update_feed(FIELD_QUICK_REPLIES, b"Yes\x1fContinue\x1fNo\x1fStop");
    glasses.open(4);
    check(&mut glasses, "agents");
    glasses.press();
    let long: std::string::String = core::iter::repeat(wide).take(4).collect::<std::vec::Vec<_>>().join(" ");
    update_feed(FIELD_AGENT_REPLY, &long.as_bytes()[..230]);
    check(&mut glasses, "agent");
    let command: std::string::String = core::iter::repeat("cargo build --release && ./deploy.sh --force").take(6).collect::<std::vec::Vec<_>>().join(" ");
    update(FIELD_AGENT, 0, 11, 5, b"blocked\x1fAgent number 0 with a long name");
    update(FIELD_AGENT_NEEDS, 0, 11, 5, format!("9\x1fyes,continue,no,stop\x1f{}", &command[..240]).as_bytes());
    update_feed(FIELD_PAUSE, b"1000");
    glasses.tick(0.5);
    assert_eq!(glasses.body().len(), 5);
    check(&mut glasses, "agent waiting on an answer, paused");
    update(FIELD_AGENT_NEEDS, 0, 11, 5, b"");
    update_feed(FIELD_PAUSE, b"");
    glasses.tick(0.5);
    for _ in 0..5 {
        glasses.down();
    }
    glasses.press();
    let output: std::vec::Vec<&str> = (0..60).map(|_| &wide[..64]).collect();
    rows(FIELD_AGENT_OUTPUT, 1, &output);
    assert_eq!(glasses.app.view(), View::Output);
    check(&mut glasses, "output");

    drop(glasses);
    let mut glasses = Glasses::new();
    update_feed(FIELD_NAV, b"670 ft\x1fTurn left onto Northwest Something Boulevard\x1f2.7 mi - 8 min - ETA 10:53 PM\x1fright onto Oak Ave\x1fto City Library\x1fleft\x1f\x1fd88 km/h");
    update_feed(FIELD_NAV_POSE, b"80807f00");
    let zigzag = |kind: char, row: usize, points: usize| -> std::string::String {
        let mut text = std::string::String::from(kind);
        for point in 0..points {
            text.push_str(&format!("{:02x}{:02x}", 96 + point * 2, 100 + row + (point % 2) * 3));
        }
        text
    };
    let roads: std::vec::Vec<std::string::String> = (0..60).map(|row| zigzag('3', row, 32)).collect();
    let roads: std::vec::Vec<&str> = roads.iter().map(|row| row.as_str()).collect();
    rows(FIELD_NAV_ROAD, 1, &roads);
    let route = zigzag(' ', 20, 64);
    update_feed(FIELD_NAV_ROUTE, route.trim().as_bytes());
    check(&mut glasses, "driving, 60 roads of 32 points");
    // The Navigation page with the same, and without the route.
    update_feed(FIELD_NAV_MARKS, b"f7070h7780t8870e9080t9a70f7090h8890f9890");
    update_feed(FIELD_NAV_AHEAD, b"r3 300 ft\x1fl3 1000 ft");
    for text in ["670 ft\x1fTurn left onto Northwest Something Boulevard\x1f2.7 mi - 8 min - ETA 10:53 PM\x1f\x1f\x1fleft\x1f\x1fd88 km/h", "d88 km/h\x1fNorthwest Something Boulevard Extension\x1f\x1f\x1f\x1fmap"] {
        update_feed(FIELD_NAV, text.as_bytes());
        for (look, zoom) in [(map::Look::Flat, 0), (map::Look::Flat, 1), (map::Look::Flat, 4), (map::Look::Speed, 0), (map::Look::Road, 0), (map::Look::Road, 1), (map::Look::Road, 4)] {
            let (words, overflow) = encoded_page(&font, |painter| assert!(map::draw(painter, &glasses.sys, 37.0, look, zoom)));
            eprintln!("map, {look:?} {zoom}: {words} words");
            assert!(!overflow, "the map overflowed the command buffer");
        }
    }
    eprintln!("fullest: {} at {} words", worst.1, worst.0);
}

fn at(glasses: &mut Glasses, hour: u8, minute: u8) -> home::Home {
    glasses.sys.hour = hour;
    glasses.sys.minute = minute;
    home::home(board(), &glasses.sys)
}

#[test]
fn the_home_screen_counts_down_to_the_next_meeting_from_its_own_clock() {
    let mut glasses = Glasses::new();
    glasses.sys.battery_left_pct = 80;
    glasses.sys.battery_right_pct = 80;
    update_feed(FIELD_AGENDA, b"870 900 - Standup\n960 1020 935 Roadmap review\nnot an entry\n1100 1130 - Late one");
    update_feed(FIELD_MODE, b"REC 12m");

    let home = at(&mut glasses, 15, 4);
    assert_eq!((home.clock.as_str(), home.half), ("3:04", "PM"));
    assert_eq!((home.label, home.title.as_str()), ("NEXT", "Roadmap review"));
    assert_eq!(home.sub, "in 56 min - leave by 3:35");
    assert!((home.progress.unwrap() - 4.0 / 60.0).abs() < 0.001);
    assert_eq!(home.corner, "REC 12m");
    // The working day runs 8 to 6: 3:04 is 424 of its 600 minutes, and the meetings are marked.
    assert!((home.day.unwrap() - 424.0 / 600.0).abs() < 0.001);
    assert_eq!(home.ticks.len(), 2);

    assert_eq!(at(&mut glasses, 15, 40).sub, "in 20 min - leave now");
    assert_eq!(at(&mut glasses, 14, 40).label, "NOW");
    let home = at(&mut glasses, 14, 52);
    assert_eq!((home.label, home.title.as_str(), home.sub.as_str()), ("NOW", "Standup", "ends in 8 min - then Roadmap review"));
    assert!((home.progress.unwrap() - 22.0 / 30.0).abs() < 0.001);
    let home = at(&mut glasses, 17, 10);
    assert_eq!((home.title.as_str(), home.sub.as_str(), home.progress), ("Late one", "in 1h 10m - at 6:20 PM", None));

    // After the last one, the phone's own line (which may be about tomorrow), then nothing.
    update_feed(FIELD_NEXT_EVENT, "Next: Dentist \u{b7} Wed 9:00 AM".as_bytes());
    let home = at(&mut glasses, 19, 0);
    assert_eq!((home.label, home.title.as_str(), home.sub.as_str(), home.day), ("NEXT", "Dentist", "Wed 9:00 AM", None));
    update_feed(FIELD_NEXT_EVENT, b"");
    assert_eq!(at(&mut glasses, 19, 0).title, "Nothing scheduled");
    glasses.sys.ble_connected = false;
    assert_eq!(at(&mut glasses, 19, 0).title, "Not connected");
}

#[test]
fn the_home_screen_leaves_out_what_is_as_usual() {
    let mut glasses = Glasses::new();
    glasses.sys.battery_left_pct = 80;
    glasses.sys.battery_right_pct = 15;
    update_feed(FIELD_MODE, b"REC 12m");
    update_feed(FIELD_WEATHER, "64\u{b0}F Clear \u{b7} H 68\u{b0} L 54\u{b0}".as_bytes());
    update_feed(FIELD_SUN, b"991");
    update_feed(FIELD_PLACE, "Z\u{fc}rich".as_bytes());
    let home = at(&mut glasses, 15, 4);
    assert_eq!(home.place, "Zrich");
    // A low battery takes the corner from what the phone is doing.
    assert_eq!((home.corner.as_str(), home.corner_bright), ("Battery 15%", true));
    assert_eq!((home.degrees.as_str(), home.sky.as_str(), home.range.as_str()), ("64", "Clear", "H 68 L 54"));
    assert_eq!((home.rain.clone(), home.sunset.as_str()), (None, "Sunset 4:31 PM"));
    assert_eq!(at(&mut glasses, 17, 0).sunset, "");
    assert!(home.rows.is_empty() && home.foot.is_empty());

    // Rain: forecast at 2:50 for the hour after. By 3:04 two slots of it have gone by.
    update_feed(FIELD_WEATHER, "Rain in 20 min \u{b7} 58\u{b0}F".as_bytes());
    update_feed(FIELD_RAIN, b"890 000000257986");
    let home = at(&mut glasses, 15, 4);
    let rain = home.rain.unwrap();
    assert_eq!((home.degrees.as_str(), rain.words.as_str()), ("58", "Rain in 20 min"));
    // The same line with the mark turned into a dash, as an older Lens sends it.
    update_feed(FIELD_WEATHER, "Rain in 20 min - 58\u{b0}F".as_bytes());
    assert_eq!(at(&mut glasses, 15, 4).degrees.as_str(), "58");
    assert_eq!(rain.bars, [0, 0, 0, 0, 2, 5, 7, 9, 8, 6, 0, 0]);
    assert_eq!(at(&mut glasses, 15, 31).rain.unwrap().words, "Rain for 20 min");
    assert_eq!(at(&mut glasses, 16, 0).rain, None);
}

#[test]
fn an_agent_that_is_waiting_comes_before_the_todos_and_new_notifications_before_notes() {
    let mut glasses = Glasses::new();
    rows(FIELD_TODO, 1, &["Send the deck\x1foverdue 2h", "Call Sam\x1ftmrw", "Book flights\x1f"]);
    update_feed(FIELD_HIGHLIGHT, b"Written up: Standup.");
    let home = at(&mut glasses, 15, 4);
    assert_eq!(home.section, "REMINDERS");
    assert_eq!(home.rows.iter().map(|row| (row.text.as_str(), row.when.as_str())).collect::<std::vec::Vec<_>>(), [("Send the deck", "overdue 2h"), ("Call Sam", "tmrw")]);
    assert_eq!((home.foot_label.as_str(), home.foot.as_str()), ("JUST NOW", "Written up: Standup."));

    update_feed(FIELD_AGENTS, b"Needs you: relay - 2 working");
    notified("Outlook", "Dana Wu", "Re: budget", 890);
    notified("Teams", "Priya", "Can you join the 4pm early?", 902);
    let home = at(&mut glasses, 15, 4);
    assert_eq!(home.section, "NEEDS YOU");
    assert_eq!((home.rows[0].urgent, home.rows[0].text.as_str(), home.rows[1].text.as_str()), (true, "relay is waiting for you", "Send the deck"));
    assert_eq!((home.foot_label.as_str(), home.foot.as_str()), ("2 NEW", "Teams: Priya, Outlook: Dana Wu"));

    // The history is the first thing past the to-dos: newest first, and counted read.
    glasses.more();
    assert_eq!(glasses.body()[0], "> Notifications (2)");
    glasses.press();
    assert_eq!(glasses.screen().header, "NOTIFICATIONS - 2");
    assert_eq!(glasses.body(), ["> Teams - Priya - 2 min", "Can you join the 4pm early?", "  Outlook - Dana Wu - 14 min", "  Clear all"]);
    glasses.down();
    assert_eq!(glasses.body(), ["  Teams - Priya - 2 min", "> Outlook - Dana Wu - 14 min", "Re: budget", "  Clear all"]);
    glasses.press();
    assert_eq!(glasses.app.view(), View::Notice);
    let sys = glasses.sys.clone();
    assert!(glasses.app.go_home(&sys, &mut ShellCmdQueue::new()));
    assert_eq!(glasses.app.view(), View::Glance);
    assert_eq!(at(&mut glasses, 15, 4).foot_label, "JUST NOW");
    glasses.more();
    assert_eq!(glasses.app.view(), View::Menu);
}

#[test]
fn only_the_newest_twenty_notifications_are_kept() {
    let _glasses = Glasses::new();
    for n in 0..23u16 {
        notified("Mail", &format!("Sender {n}"), "", n);
    }
    assert_eq!(board().notices().len(), 20);
    assert_eq!((board().notices()[0].from.as_str(), board().notices()[19].from.as_str()), ("Sender 22", "Sender 3"));
    assert_eq!(board().unread(), 20);
}

#[test]
fn a_long_press_goes_back_to_the_dashboard_and_only_there_lets_the_display_sleep() {
    let mut glasses = Glasses::new();
    let mut cmds = ShellCmdQueue::new();
    // Already on the dashboard: nothing to go back to.
    assert_eq!(glasses.app.hold_use(), HoldUse::Sleep);
    assert!(!glasses.app.go_home(&glasses.sys.clone(), &mut cmds));

    glasses.open(5);
    glasses.press();
    update_feed(FIELD_VOICE, b"translating");
    let sys = glasses.sys.clone();
    assert_eq!(glasses.app.hold_use(), HoldUse::FirstScreen);
    assert!(glasses.app.go_home(&sys, &mut cmds));
    assert_eq!(glasses.app.hold_use(), HoldUse::Sleep);
    assert_eq!(glasses.app.view(), View::Glance);
    // Leaving Translate this way stops the phone listening, as leaving it any other way does.
    assert_eq!(cmds.len(), 1);
    assert!(!glasses.app.go_home(&sys, &mut cmds));
}

fn hear(seq: u8, kind: &str, time: u32, words: &str) {
    update_feed(FIELD_LIVE, format!("{seq}\x1f{kind}\x1f{time}\x1f{words}").as_bytes());
}

/// Forty seconds of talk, a line every five, with a card in the middle of it.
fn talk() {
    for n in 0..9u32 {
        hear(n as u8, "h", 54_000 + n * 5, &format!("heard at {}", n * 5));
        if n == 4 {
            hear(100, "c", 54_021, "A card at 21");
        }
    }
}

impl Glasses {
    /// Go on by `seconds`. What the dashboard told the phone meanwhile.
    fn tick(&mut self, seconds: f32) -> std::vec::Vec<DashboardAction> {
        let mut sent = std::vec::Vec::new();
        let mut left = seconds;
        while left > 0.0 {
            let mut cmds = ShellCmdQueue::new();
            self.app.tick(left.min(0.5), &self.sys, &mut self.anim, &mut cmds);
            sent.extend(cmds.iter().filter_map(|cmd| match cmd {
                ShellCmd::SendDashboardAction(action) => Some(*action),
                _ => None,
            }));
            left -= 0.5;
        }
        sent
    }
}

#[test]
fn an_empty_live_page_says_what_will_show_there_and_how_to_leave() {
    let mut glasses = Glasses::new();
    glasses.open(1);
    assert_eq!(glasses.app.view(), View::Live);
    let screen = glasses.screen();
    assert_eq!(screen.header, "LIVE");
    assert_eq!(
        glasses.body(),
        ["Nothing heard yet.", "What the glasses hear shows here, and cards as they come up."]
    );
    assert_eq!(screen.footer, "Press: home");
    // Nothing to go back through: the crown does nothing, and a press leaves.
    glasses.up();
    glasses.down();
    assert_eq!((glasses.app.view(), glasses.app.rewound_s()), (View::Live, 0));
    glasses.press();
    assert_eq!(glasses.app.view(), View::Glance);
}

#[test]
fn the_live_page_shows_the_newest_lines_and_marks_the_cards() {
    let mut glasses = Glasses::new();
    glasses.open(1);
    hear(0, "h", 54_000, "so the plan is to ship the relay first");
    hear(1, "c", 54_002, "Idempotent: doing it twice is the same as doing it once.");
    hear(2, "t", 54_003, "Sam: send the deck by Thursday");
    hear(3, "r", 54_004, "Dentist at 4");
    assert_eq!(
        glasses.body(),
        [
            "so the plan is to ship the relay first",
            "* Idempotent: doing it twice is the same as doing it once.",
            "[ ] Sam: send the deck by Thursday",
            "(!) Dentist at 4",
        ]
    );
    let tones: std::vec::Vec<Tone> = glasses.screen().lines.iter().map(|line| line.tone).collect();
    assert_eq!(tones, [Tone::Dim, Tone::Bright, Tone::Bright, Tone::Bright]);
    assert_eq!(glasses.footer(), "Turn up: rewind 15 s - press: home");
    // More than the page holds: the oldest go off the top, whole lines at a time.
    talk();
    assert_eq!(glasses.body().last().unwrap(), "heard at 40");
    assert!(!glasses.body().iter().any(|row| row.contains("Dentist")));
}

#[test]
fn the_crown_rewinds_the_live_page_fifteen_seconds_a_click_and_comes_back() {
    let mut glasses = Glasses::new();
    talk();
    glasses.open(1);
    let last = |glasses: &Glasses| glasses.body().last().unwrap().clone();
    assert_eq!((last(&glasses), glasses.app.rewound_s()), ("heard at 40".into(), 0));
    // Forward from now is nowhere to go.
    glasses.down();
    assert_eq!(glasses.app.rewound_s(), 0);

    assert!(glasses.up().is_empty(), "rewinding asks the phone for nothing");
    assert_eq!((last(&glasses), glasses.app.rewound_s()), ("heard at 25".into(), 15));
    assert_eq!(glasses.screen().header, "LIVE - REWIND -15s");
    assert_eq!(glasses.footer(), "Turn: 15 s steps - press: back to live");
    glasses.up();
    assert_eq!((last(&glasses), glasses.app.rewound_s()), ("heard at 10".into(), 30));
    // What arrives meanwhile does not move the page.
    hear(50, "h", 54_047, "said while looking back");
    assert_eq!(last(&glasses), "heard at 10");
    glasses.down();
    assert_eq!((last(&glasses), glasses.app.rewound_s()), ("heard at 25".into(), 15));
    glasses.down();
    assert_eq!((last(&glasses), glasses.app.rewound_s()), ("said while looking back".into(), 0));
    assert_eq!(glasses.screen().header, "LIVE");

    // No further back than the oldest line kept: 47 seconds is four clicks, the last a short one.
    for _ in 0..5 {
        glasses.up();
    }
    assert_eq!(glasses.app.rewound_s(), 60);
    assert_eq!(glasses.body(), ["heard at 0"]);
    assert_eq!(glasses.screen().header, "LIVE - REWIND -1m");
    assert_eq!(glasses.footer(), "That is as far back as it goes.");
    assert_eq!(glasses.app.view(), View::Live);
}

#[test]
fn a_rewound_live_page_goes_back_to_now_by_a_press_or_by_itself() {
    let mut glasses = Glasses::new();
    talk();
    glasses.open(1);
    glasses.up();
    glasses.up();
    assert_eq!(glasses.app.rewound_s(), 30);
    glasses.press();
    assert_eq!((glasses.app.view(), glasses.app.rewound_s()), (View::Live, 0));
    assert_eq!(glasses.body().last().unwrap(), "heard at 40");

    glasses.up();
    glasses.tick(19.0);
    assert_eq!(glasses.app.rewound_s(), 15);
    // A click starts the wait again.
    glasses.up();
    glasses.tick(19.0);
    assert_eq!(glasses.app.rewound_s(), 30);
    glasses.tick(1.5);
    assert_eq!(glasses.app.rewound_s(), 0);
    assert_eq!(glasses.body().last().unwrap(), "heard at 40");
    // Following, a press leaves for home.
    glasses.press();
    assert_eq!(glasses.app.view(), View::Glance);
    // Opened again it follows, whatever it was left at.
    glasses.open(1);
    glasses.up();
    assert_eq!(glasses.app.rewound_s(), 15);
    let sys = glasses.sys.clone();
    assert!(glasses.app.go_home(&sys, &mut ShellCmdQueue::new()));
    glasses.open(1);
    assert_eq!(glasses.app.rewound_s(), 0);
}

#[test]
fn a_card_that_arrives_on_another_page_leaves_the_wearer_where_they_are() {
    let mut glasses = Glasses::new();
    rows(FIELD_TODO, 1, &["Send the deck\x1f"]);
    glasses.open(2);
    let before = glasses.body();
    hear(0, "c", 54_000, "A card nobody asked for");
    glasses.tick(1.0);
    assert_eq!(glasses.app.view(), View::Todos);
    assert_eq!(glasses.body(), before);
    assert!(!glasses.app.stays_awake());
}

#[test]
fn the_live_page_keeps_the_display_on_while_lines_arrive_and_lets_it_sleep_after() {
    let mut glasses = Glasses::new();
    talk();
    glasses.open(1);
    // What was said before the page was opened is not people talking now.
    glasses.app.on_enter(&glasses.sys.clone());
    glasses.open(1);
    glasses.tick(1.0);
    assert!(!glasses.app.stays_awake());
    hear(60, "h", 54_050, "and another thing");
    glasses.tick(1.0);
    assert!(glasses.app.stays_awake());
    glasses.tick(LIVE_AWAKE_S - 2.0);
    assert!(glasses.app.stays_awake());
    glasses.tick(2.0);
    assert!(!glasses.app.stays_awake());
}

#[test]
fn the_live_page_draws_empty_full_and_rewound_within_the_command_buffer() {
    let Some(font) = std::env::var_os("IO_LOCAL_TEST_FONT").and_then(|path| std::fs::read(path).ok()) else {
        eprintln!("skipped: set IO_LOCAL_TEST_FONT to a .ttf file");
        return;
    };
    let mut glasses = Glasses::new();
    glasses.open(1);
    let (empty, overflow) = encoded(&mut glasses, &font);
    assert!(empty > 0 && !overflow, "empty: {empty} words");
    // Every line as long as a line can be, cards and heard by turns.
    let wide = "The quick brown fox jumps over the lazy dog and keeps going for a while longer than anyone would say in one breath, truly";
    for n in 0..MAX_LIVE as u32 {
        hear(n as u8, ["h", "c", "t", "r"][n as usize % 4], 54_000 + n * 6, &wide[..120]);
    }
    let (full, overflow) = encoded(&mut glasses, &font);
    eprintln!("live: {empty} words empty, {full} full, of {}", io_local_gpu::GPU_CMD_WORDS);
    assert!(full > empty && !overflow, "full: {full} words");
    for _ in 0..4 {
        glasses.up();
    }
    assert_eq!(glasses.app.rewound_s(), 60);
    let (rewound, overflow) = encoded(&mut glasses, &font);
    assert!(rewound > empty && !overflow, "rewound: {rewound} words");
}

#[test]
fn the_menu_pauses_listening_for_half_an_hour_and_resumes_it() {
    let mut glasses = Glasses::new();
    for _ in 0..4 {
        glasses.down();
    }
    assert_eq!(glasses.body().last().unwrap(), "> Pause 30 min");
    assert_eq!(glasses.footer(), "Press: keep nothing heard for 30 min");
    // Turning further does nothing and sends nothing: only a press does.
    assert_eq!(glasses.down(), []);
    assert_eq!(glasses.press(), [action(Kind::Pause, 0, 0, PAUSE_MINUTES)]);
    assert_eq!((glasses.app.view(), glasses.footer().as_str()), (View::Menu, "Press: keep nothing heard for 30 min"));
    // Nothing says "paused" until the phone does: it is the phone that stops keeping what it hears.
    assert_eq!(glasses.screen().header, "MORE");
    update_feed(FIELD_PAUSE, b"934");
    assert_eq!(glasses.screen().header, "MORE - PAUSED 30m");
    assert_eq!(glasses.body().last().unwrap(), "> Resume listening");
    glasses.down();
    assert_eq!(glasses.footer(), "Press: listen again now");
    assert_eq!(glasses.press(), [action(Kind::Pause, 0, 0, 0)]);
    // What the phone says next ("Listening again") is not hidden behind words of the glasses' own.
    update_feed(FIELD_STATUS, b"Listening again");
    assert_eq!(glasses.footer(), "Listening again");
    update_feed(FIELD_STATUS, b"");
    update_feed(FIELD_PAUSE, b"");
    assert_eq!(glasses.screen().header, "MORE");
    assert_eq!(glasses.body().last().unwrap(), "> Pause 30 min");

    // Without the phone there is nobody to tell.
    glasses.sys.ble_connected = false;
    assert_eq!(glasses.press(), []);
    assert_eq!(glasses.footer(), "Phone not connected.");
}

#[test]
fn every_page_counts_a_pause_down_by_the_glasses_own_clock() {
    let mut glasses = Glasses::new();
    update_feed(FIELD_PAUSE, b"934");
    assert_eq!(glasses.screen().header, "3:04 - PAUSED 30m");
    glasses.sys.minute = 5;
    assert_eq!(glasses.screen().header, "3:05 - PAUSED 29m");
    // A meeting recorded by hand goes on through a pause, and both are said.
    update_feed(FIELD_MODE, b"REC 12m - Standup");
    assert_eq!(glasses.screen().header, "3:05 - REC 12m - Standup - PAUSED 29m");
    let home = home::home(board(), &glasses.sys);
    assert_eq!((home.corner.as_str(), home.corner_bright), ("PAUSED 29m - REC 12m - Standup", true));
    update_feed(FIELD_MODE, b"");
    for (row, header) in [(2, "TO-DOS - 0 - PAUSED 29m"), (3, "TODAY - PAUSED 29m"), (4, "AGENTS - 0 - PAUSED 29m"), (6, "ASK - PAUSED 29m")] {
        glasses.open(row);
        assert_eq!(glasses.screen().header, header);
        glasses.up();
        for _ in 0..=row {
            glasses.up();
        }
    }
    // The last minute, then the end: over by the glasses' clock even if the phone never says so.
    glasses.sys.minute = 33;
    assert_eq!(glasses.screen().header, "3:33 - PAUSED 1m");
    glasses.sys.minute = 34;
    assert_eq!(glasses.screen().header, "3:34 - BEACON");
    glasses.sys.hour = 22;
    assert_eq!(glasses.screen().header, "10:34 - BEACON");
    assert_eq!(home::home(board(), &glasses.sys).corner_bright && home::home(board(), &glasses.sys).corner.starts_with("PAUSED"), false);

    // A pause that ends after midnight.
    update_feed(FIELD_PAUSE, b"10");
    (glasses.sys.hour, glasses.sys.minute) = (23, 50);
    assert_eq!(glasses.screen().header, "11:50 - PAUSED 20m");
    (glasses.sys.hour, glasses.sys.minute) = (0, 5);
    assert_eq!(glasses.screen().header, "12:05 - PAUSED 5m");
    glasses.sys.minute = 10;
    assert_eq!(glasses.screen().header, "12:10 - BEACON");
    glasses.sys.minute = 11;
    assert_eq!(glasses.screen().header, "12:11 - BEACON");

    // The phone ends it, or says something that is not a time of day.
    (glasses.sys.hour, glasses.sys.minute) = (23, 50);
    assert_eq!(glasses.screen().header, "11:50 - PAUSED 20m");
    update_feed(FIELD_PAUSE, b"");
    assert_eq!(glasses.screen().header, "11:50 - BEACON");
    for bad in ["soon", "1440", "-5", "12:30"] {
        update_feed(FIELD_PAUSE, b"10");
        update_feed(FIELD_PAUSE, bad.as_bytes());
        assert_eq!(glasses.screen().header, "11:50 - BEACON", "{bad}");
    }
    // The longest pause is twelve hours: an end further off than that is one already gone by.
    update_feed(FIELD_PAUSE, b"710");
    assert_eq!(glasses.screen().header, "11:50 - PAUSED 720m");
    update_feed(FIELD_PAUSE, b"711");
    assert_eq!(glasses.screen().header, "11:50 - BEACON");
}

#[test]
fn the_live_page_says_listening_is_paused_and_still_rewinds() {
    let mut glasses = Glasses::new();
    glasses.open(1);
    update_feed(FIELD_PAUSE, b"934");
    assert_eq!(glasses.screen().header, "LIVE - PAUSED 30m");
    assert_eq!(
        glasses.body(),
        ["Listening is paused.", "Nothing heard is kept or sent until 3:34 PM. Resume from the", "menu."]
    );
    assert_eq!(glasses.footer(), "Press: home");
    // What was heard before the pause can still be gone back through.
    talk();
    assert_eq!(glasses.body()[0], "Listening is paused.");
    assert_eq!(glasses.footer(), "Turn up: rewind 15 s - press: home");
    glasses.up();
    assert_eq!(glasses.screen().header, "LIVE - REWIND -15s - PAUSED 30m");
    assert!(glasses.body().iter().any(|row| row == "heard at 25"), "{:?}", glasses.body());
    glasses.press();
    assert_eq!(glasses.body()[0], "Listening is paused.");
    update_feed(FIELD_PAUSE, b"");
    assert_eq!(glasses.screen().header, "LIVE");
    assert_eq!(glasses.body().last().unwrap(), "heard at 40");
}

/// The relay agent, open, and waiting on this.
fn waiting_on(glasses: &mut Glasses, needs: &str) {
    with_agents(glasses);
    assert_eq!(glasses.press(), [action(Kind::AgentOpen, 0, 5, 0)]);
    update(FIELD_AGENT_NEEDS, 0, 2, 5, needs.as_bytes());
    glasses.tick(NEEDS_SETTLE_S + 0.5);
}

#[test]
fn an_agent_that_needs_an_answer_shows_what_it_asks_and_rests_on_no() {
    let mut glasses = Glasses::new();
    with_agents(&mut glasses);
    assert_eq!(glasses.press(), [action(Kind::AgentOpen, 0, 5, 0)]);
    update(FIELD_AGENT_REPLY, 0, 2, 5, b"Wants to rebuild.");
    assert_eq!(glasses.body(), ["Wants to rebuild.", "[Speak]  Yes  Continue  No  Stop  Output"]);
    glasses.down();
    assert_eq!(glasses.body()[1], "Speak  [Yes]  Continue  No  Stop  Output");
    update(FIELD_AGENT_NEEDS, 0, 2, 5, b"7\x1fyes,no,stop\x1fBash: rm -rf build/ && cargo build --release");
    // At once, before the app has had a tick: the selection is never left where it was, on Yes.
    assert_eq!(glasses.screen().header, "relay - Needs you:");
    assert_eq!(glasses.body(), ["Bash: rm -rf build/ && cargo build --release", "Yes  [No]  Stop  Output"]);
    glasses.tick(0.1);
    assert_eq!(glasses.body()[1], "Yes  [No]  Stop  Output");
    assert_eq!(glasses.footer(), "Turn: choose - press: send it");
    // A press that lands as it comes up was meant for what was there before: nothing is sent.
    assert_eq!(glasses.press(), []);
    assert_eq!(glasses.footer(), "Read it, then press again.");
    glasses.tick(NEEDS_SETTLE_S);

    // Turning chooses and never sends.
    assert_eq!(glasses.up(), []);
    assert_eq!(glasses.body()[1], "[Yes]  No  Stop  Output");
    assert_eq!(glasses.down(), []);
    assert_eq!(glasses.down(), []);
    assert_eq!(glasses.body()[1], "Yes  No  [Stop]  Output");
    assert_eq!(glasses.up(), []);
    // A tap on the temple shuts the app, as on any page; it answers nothing.
    assert_eq!(glasses.input(AppInput::TempleTap), []);
    assert_eq!(glasses.body()[1], "Yes  [No]  Stop  Output");
    // The press sends the answer with the number the phone gave what was asked: 7, and 2 for no.
    assert_eq!(glasses.press(), [action(Kind::AgentApprove, 0, 5, 7 << 2 | 2)]);
    assert_eq!(glasses.body()[1], "Sent: no");
    assert_eq!(glasses.footer(), "Waiting for the agent - turn up: agents");
    // Once only, whatever the crown does next.
    assert_eq!(glasses.press(), []);
    assert_eq!(glasses.down(), []);
    assert_eq!(glasses.press(), []);
    assert_eq!(glasses.body()[1], "Sent: no");

    // The phone says again what it is waiting on (the answer did not go through): back to No.
    update(FIELD_AGENT_NEEDS, 0, 2, 5, b"8\x1fyes,no,stop\x1fBash: rm -rf build/ && cargo build --release");
    glasses.tick(NEEDS_SETTLE_S + 0.5);
    assert_eq!(glasses.body()[1], "Yes  [No]  Stop  Output");
    glasses.up();
    assert_eq!(glasses.press(), [action(Kind::AgentApprove, 0, 5, 8 << 2)]);
    assert_eq!(glasses.body()[1], "Sent: yes");
    // Answered: the agent is working again and its page is as it always was.
    rows(FIELD_AGENT, 5, &["working\x1frelay", "working\x1fglasses firmware"]);
    glasses.tick(0.1);
    assert_eq!(glasses.screen().header, "relay - working");
    assert_eq!(glasses.body(), ["Wants to rebuild.", "[Speak]  Yes  Continue  No  Stop  Output"]);
}

#[test]
fn only_the_answers_the_agent_can_take_are_offered() {
    for (answers, row, sent) in [
        ("yes,no", "Yes  [No]  Output", Some(2)),
        ("no,yes,maybe,YES", "Yes  [No]  Output", Some(2)),
        ("yes,continue,no,stop", "Yes  Continue  [No]  Stop  Output", Some(2)),
        // With no No to rest on: Stop, and failing that nothing that answers at all.
        ("yes,stop", "Yes  [Stop]  Output", Some(3)),
        ("yes,continue", "Yes  Continue  [Output]", None),
        ("", "[Output]", None),
    ] {
        let mut glasses = Glasses::new();
        waiting_on(&mut glasses, &format!("63\x1f{answers}\x1fAllow fetching example.com?"));
        assert_eq!(glasses.body(), ["Allow fetching example.com?", row], "{answers}");
        let pressed = glasses.press();
        match sent {
            Some(answer) => assert_eq!(pressed, [action(Kind::AgentApprove, 0, 5, 63 << 2 | answer)], "{answers}"),
            None => assert_eq!((pressed.len(), glasses.app.view()), (0, View::Output), "{answers}"),
        }
    }
    let mut glasses = Glasses::new();
    waiting_on(&mut glasses, "1\x1f\x1fPick a plan in the terminal");
    assert_eq!(glasses.footer(), "Answer it on the desktop - turn up: agents");
}

#[test]
fn what_an_agent_asks_is_shown_whole_and_bad_or_stale_rows_ask_nothing() {
    let mut glasses = Glasses::new();
    let command = "Bash: find . -name '*.log' -mtime +30 -delete && rsync -a --delete build/ deploy@prod.example.com:/srv/app/ && ssh deploy@prod.example.com 'systemctl restart app && systemctl status app --no-pager'";
    assert!((180..=NEEDS_BYTES).contains(&command.len()), "{}", command.len());
    waiting_on(&mut glasses, &format!("3\x1fyes,no\x1f{command}"));
    let body = glasses.body();
    assert_eq!(body.len(), 5);
    assert_eq!(body[..4].join(" "), command);
    assert_eq!(body[4], "Yes  [No]  Output");

    let plain = ["Reading what it said...", "[Speak]  Yes  Continue  No  Stop  Output"];
    // Emptied by the phone.
    update(FIELD_AGENT_NEEDS, 0, 2, 5, b"");
    glasses.tick(0.1);
    assert_eq!(glasses.body(), plain);
    // For a list the glasses no longer hold, a row that is not there, a number that is none, no words.
    for (index, rev, value) in [(0, 4, "3\x1fyes,no\x1fold list"), (2, 5, "3\x1fyes,no\x1fno such row"), (0, 5, "x\x1fyes\x1fbad number"), (0, 5, "64\x1fyes\x1ftoo big"), (0, 5, "3\x1fyes,no\x1f"), (0, 5, "3")] {
        update(FIELD_AGENT_NEEDS, index, 2, rev, value.as_bytes());
        glasses.tick(0.1);
        assert_eq!(glasses.body(), plain, "{value}");
    }
    // Another agent takes the row: what the first was waiting on is not asked of it.
    update(FIELD_AGENT_NEEDS, 0, 2, 5, b"3\x1fyes,no\x1fDelete the branch?");
    glasses.tick(0.1);
    assert_eq!(glasses.body()[0], "Delete the branch?");
    rows(FIELD_AGENT, 6, &["blocked\x1fother", "working\x1fglasses firmware"]);
    glasses.tick(0.1);
    assert_eq!(glasses.body(), plain);
}

#[test]
fn an_agent_that_needs_nothing_keeps_the_choice_the_wearer_made() {
    let mut glasses = Glasses::new();
    with_agents(&mut glasses);
    glasses.down();
    assert_eq!(glasses.press(), [action(Kind::AgentOpen, 1, 5, 0)]);
    glasses.down();
    glasses.down();
    // The phone saying "nothing is asked", as it does with every summary, moves nothing.
    update(FIELD_AGENT_NEEDS, 1, 2, 5, b"");
    glasses.tick(0.1);
    assert_eq!(glasses.body()[1], "Speak  Yes  [Continue]  No  Stop  Output");
    assert_eq!(glasses.press(), [action(Kind::AgentReply, 1, 5, 1)]);
    assert_eq!(glasses.footer(), "Sent: Continue");
    // And something asked of an agent that is not waiting is not shown.
    update(FIELD_AGENT_NEEDS, 1, 2, 5, b"3\x1fyes,no\x1fDelete the branch?");
    glasses.tick(0.1);
    assert_eq!(glasses.screen().header, "glasses firmware - working");
}

#[test]
fn a_live_line_as_long_as_the_phone_sends_is_shown_whole() {
    let _glasses = Glasses::new();
    let said = "Professor Flitwick taught charms and hexes and a good deal more besides to anyone who would sit still for an hour, truly";
    assert_eq!(said.len(), 120);
    // Wider letters than the lens ever draws: 12 px each at the size of what is heard, 14 px for a card.
    let heard = |text: &str| text.chars().count() as f32 * 12.0;
    let card = |text: &str| text.chars().count() as f32 * 14.0;
    for kind in ["h", "c"] {
        reset();
        hear(0, "h", 54_000, "an older line");
        hear(1, kind, 54_005, said);
        let rows = live::rows(board().live(), &heard, &card, TEXT_WIDTH, TEXT_WIDTH - 18.0);
        let shown: std::vec::Vec<&str> = rows.iter().filter(|row| row.text != "an older line").map(|row| row.text.as_str()).collect();
        assert_eq!(shown.join(" "), said, "{kind}: {shown:?}");
        let width = if kind == "h" { heard(shown[0]) } else { card(shown[0]) + 18.0 };
        assert!(shown.len() > 3 && width <= TEXT_WIDTH, "{kind}: {shown:?}");
    }
    // Only a single word wider than the page is cut.
    reset();
    hear(0, "h", 54_000, &"x".repeat(100));
    let rows = live::rows(board().live(), &heard, &card, TEXT_WIDTH, TEXT_WIDTH - 18.0);
    assert_eq!((rows.len(), rows[0].text.len()), (1, 41));
}

#[test]
fn hey_claude_gets_a_box_that_is_no_line_of_the_live_page() {
    let _glasses = Glasses::new();
    let live = |seq: u8, kind: &str, words: &str| {
        update_for_banner(FIELD_LIVE, 0, 0, 0, format!("{seq}\x1f{kind}\x1f54000\x1f{words}").as_bytes())
    };
    live(0, "h", "so anyway");
    let before = board().revision();
    let banner = live(1, "w", "Listening...").unwrap();
    assert_eq!((banner.title, banner.words.as_str(), banner.ms), ("Ask", "Listening...", CALLED_MS));
    let banner = live(2, "q", "how far is the moon?").unwrap();
    assert_eq!((banner.words.as_str(), banner.ms), ("how far is the moon? \n Thinking...", ASKED_MS));
    // The longest question the phone sends has room for what goes under it.
    assert!(live(3, "q", &"x".repeat(120)).unwrap().words.ends_with(" \n Thinking..."));
    assert_eq!((board().live().len(), board().revision()), (1, before));
    // The answer is a card like any other, and is kept.
    assert_eq!(live(4, "c", "384,400 km.").unwrap().title, "Card");
    assert_eq!(board().live().len(), 2);
}

#[test]
fn the_microphone_mark_stays_on_home_for_as_long_as_the_phone_says_that_it_listens() {
    let mut glasses = Glasses::new();
    let mut cmds = ShellCmdQueue::new();
    glasses.app.on_enter(&glasses.sys);
    update_feed(FIELD_MODE, b"LISTENING");
    // With nobody speaking, for an hour, and with speech and after it: it goes by this line and by no sound.
    for minute in 0..60 {
        glasses.sys.minute = minute;
        glasses.sys.speech_level = if minute == 30 { 200 } else { 0 };
        glasses.app.tick(1.0, &glasses.sys, &mut glasses.anim, &mut cmds);
        assert_eq!(focus::focus(board(), &glasses.sys, focus::Ticked::None).listening, Some(false));
    }
    let with = hash(&glasses.app);
    update_feed(FIELD_MODE, b"");
    glasses.app.tick(1.0, &glasses.sys, &mut glasses.anim, &mut cmds);
    assert_ne!(hash(&glasses.app), with, "it is drawn again without the mark");
}

#[test]
fn a_card_and_the_rest_of_it_are_wrapped_as_one_and_get_one_banner() {
    let _glasses = Glasses::new();
    let live = |seq: u8, kind: &str, words: &str| {
        update_for_banner(FIELD_LIVE, 0, 0, 0, format!("{seq}\x1f{kind}\x1f54000\x1f{words}").as_bytes())
    };
    // What is merely heard never gets a banner, and neither does anything that is not a line.
    assert_eq!(live(0, "h", "what is the longest river here"), None);
    assert_eq!(update_for_banner(FIELD_MODE, 0, 0, 0, b"LISTENING 2h"), None);
    // A card of one line, as before.
    let banner = live(1, "c", "Claude: thinking...").unwrap();
    assert_eq!((banner.title, banner.words.as_str(), banner.ms), ("Card", "Claude: thinking...", 8_000));
    // The same line again is a repeat: nothing new to put up.
    assert_eq!(live(1, "c", "Claude: thinking..."), None);
    // The answer, in two lines: a banner for the first, then one for the whole of it.
    let first = "Claude: The Columbia River is about 1,243 miles long. It starts in the Rocky Mountains of British";
    let rest = "Columbia, runs through Washington, and reaches the Pacific at Astoria, Oregon.";
    assert_eq!(live(2, "c", first).unwrap().words.as_str(), first);
    let banner = live(3, "+", rest).unwrap();
    let whole = format!("{first} {rest}");
    assert_eq!((banner.title, banner.words.as_str()), ("Card", whole.as_str()));
    assert!(banner.ms > 8_000 && banner.ms <= 16_000, "{}", banner.ms);
    assert_eq!(live(4, "t", "Sam: send the deck").unwrap().title, "To-do");
    assert_eq!(live(5, "r", "Dentist at 4").unwrap().title, "Reminder");

    // On the page the answer is one card: one mark, and rows broken where the page is full,
    // not where the phone cut it in two.
    reset();
    live(0, "h", "what is the longest river here");
    live(1, "c", first);
    live(2, "+", rest);
    let heard = |text: &str| text.chars().count() as f32 * 8.0;
    let card = |text: &str| text.chars().count() as f32 * 10.0;
    let rows = live::rows(board().live(), &heard, &card, TEXT_WIDTH, TEXT_WIDTH - 18.0);
    let cards: std::vec::Vec<&live::Row> = rows.iter().filter(|row| row.kind == LiveKind::Card).collect();
    assert_eq!(cards.iter().map(|row| row.text.as_str()).collect::<std::vec::Vec<_>>().join(" "), whole);
    assert_eq!(cards.iter().filter(|row| row.first).count(), 1);
    assert!(cards[0].first && cards.len() >= 3 && rows.iter().all(|row| row.kind != LiveKind::More), "{rows:?}");
    // The rows end where the page is full, not where the phone ended its first line.
    assert!(cards.iter().all(|row| !first.ends_with(row.text.as_str())), "{rows:?}");
}

#[test]
fn a_timer_counts_down_beside_the_top_line_of_every_page() {
    let mut glasses = Glasses::new();
    assert_eq!(glasses.screen().timer, "");
    assert_eq!(timer_wait_ms(true), u32::MAX);
    uptime(5_000);
    // Ten minutes, of which two seconds had gone by the phone's clock when it said so.
    update_feed(FIELD_TIMERS, b"54002\x1f54600 pasta");
    assert_eq!(glasses.screen().timer, "TIMER 9:58");
    assert_eq!(glasses.screen().header, "3:04 - BEACON");
    uptime(5_400);
    assert_eq!(glasses.screen().timer, "TIMER 9:58");
    // The firmware is to come back as the next second shows, or asleep, when the timer ends.
    assert_eq!((timer_wait_ms(true), timer_wait_ms(false)), (600, 597_600));
    uptime(6_001);
    assert_eq!(glasses.screen().timer, "TIMER 9:57");
    // A pause keeps the corner; the timer is beside it, and both are on every other page.
    update_feed(FIELD_PAUSE, b"934");
    let home = home::home(board(), &glasses.sys);
    assert_eq!((home.corner.as_str(), glasses.screen().timer.as_str()), ("PAUSED 30m", "TIMER 9:57"));
    glasses.down();
    let screen = glasses.screen();
    assert_eq!((screen.header.as_str(), screen.timer.as_str()), ("MORE - PAUSED 30m", "TIMER 9:57"));
    // A second and a third: the soonest is the one counted, the others are said to be there.
    update_feed(FIELD_TIMERS, b"54003\x1f54600 pasta\x1f54063 tea\x1f58203 1h 10 min");
    assert_eq!(glasses.screen().timer, "TIMER 1:00 +2");
    update_feed(FIELD_TIMERS, b"54003\x1f58203 1h 10 min");
    assert_eq!(glasses.screen().timer, "TIMER 1:10:00");
    // None left, or words that are no timers: nothing shown.
    for none in ["", "54003", "noon\x1f54600 pasta", "54003\x1f90000 pasta", "54003\x1fsoon pasta"] {
        update_feed(FIELD_TIMERS, b"54003\x1f54600 pasta");
        update_feed(FIELD_TIMERS, none.as_bytes());
        assert_eq!(glasses.screen().timer, "", "{none:?}");
    }
}

#[test]
fn a_timer_that_runs_out_is_told_of_once_and_not_started_again() {
    let glasses = Glasses::new();
    uptime(1_000);
    update_feed(FIELD_TIMERS, b"86390\x1f5 10 min\x1f86395 tea");
    // Past midnight on the phone's clock: fifteen seconds, and five for the tea.
    assert_eq!(glasses.screen().timer, "TIMER 0:05 +1");
    assert_eq!(timer_rings(), None);
    uptime(5_999);
    assert_eq!((timer_rings(), timer_wait_ms(false)), (None, 20));
    uptime(6_000);
    assert_eq!(timer_rings().as_deref(), Some("tea"));
    assert_eq!(timer_rings(), None);
    assert_eq!(glasses.screen().timer, "TIMER 0:10");
    // The phone, a moment behind, names the tea once more: it is not started again.
    update_feed(FIELD_TIMERS, b"86394\x1f5 10 min\x1f86395 tea");
    assert_eq!(glasses.screen().timer, "TIMER 0:10");
    // Told again of one already counting, later than it really is, the earlier end stands.
    uptime(9_000);
    update_feed(FIELD_TIMERS, b"86397\x1f5 10 min");
    assert_eq!(timer_wait_ms(false), 7_000);
    uptime(16_000);
    assert_eq!(timer_rings().as_deref(), Some("10 min"));
    assert_eq!((glasses.screen().timer.as_str(), timer_wait_ms(false)), ("", u32::MAX));
    // The phone's clock got there first and it names the timer no more: it still rings here. One
    // dropped with longer to go was cancelled, and does not.
    uptime(20_000);
    update_feed(FIELD_TIMERS, b"200\x1f210 rice\x1f260 bread");
    uptime(28_500);
    update_feed(FIELD_TIMERS, b"210");
    assert_eq!((glasses.screen().timer.as_str(), timer_rings()), ("TIMER 0:02", None));
    uptime(30_000);
    assert_eq!(timer_rings().as_deref(), Some("rice"));
    assert_eq!((timer_rings(), glasses.screen().timer.as_str()), (None, ""));
    // The clock the glasses count by may wrap round.
    uptime(u32::MAX - 500);
    update_feed(FIELD_TIMERS, b"100\x1f102 egg");
    assert_eq!(glasses.screen().timer, "TIMER 0:02");
    uptime(1_499);
    assert_eq!(timer_rings().as_deref(), Some("egg"));
}

/// Turn the head `deg` to the right (left if negative) at `dps`, then hold it still for `rest_s`.
fn turn_head(glasses: &mut Glasses, yaw: &mut f32, deg: f32, dps: f32, rest_s: f32) {
    const DT: f32 = 1.0 / 60.0;
    let frames = (deg.abs() / dps / DT).round() as usize;
    let mut cmds = ShellCmdQueue::new();
    for frame in 0..frames + (rest_s / DT) as usize {
        if frame < frames {
            // Yaw grows to the left.
            let rate = -dps * deg.signum();
            *yaw += rate * DT;
            let motion = AppInput::ImuMotion { yaw_deg: *yaw, pitch_deg: 0.0, roll_deg: 0.0, yaw_rate_dps: rate, pitch_rate_dps: 0.0, dt_s: DT };
            glasses.input(motion);
        }
        glasses.app.tick(DT, &glasses.sys, &mut glasses.anim, &mut cmds);
    }
}

fn hash(app: &DashboardApp) -> u64 {
    let mut hasher = StateHasher::new();
    app.state_hash(&mut hasher);
    hasher.finish()
}

#[test]
fn look_around_is_off_until_switched_on_and_then_a_glance_shows_what_is_beside_home() {
    let mut glasses = Glasses::new();
    hear(1, "c", 54000, "The Treaty of Ghent ended the War of 1812.");
    let mut yaw = 0.0;

    // It comes switched on. Switched off, the head is not followed and nothing moves.
    assert!(glasses.sys.look_around);
    glasses.sys.look_around = false;
    turn_head(&mut glasses, &mut yaw, 0.0, 1.0, 1.0);
    let before = hash(&glasses.app);
    assert!(!glasses.app.capabilities().uses_imu_spatial);
    turn_head(&mut glasses, &mut yaw, 18.0, 80.0, 0.5);
    assert_eq!((glasses.app.look_page(), hash(&glasses.app)), (None, before));
    turn_head(&mut glasses, &mut yaw, -18.0, 80.0, 0.5);

    // On: the head is followed on the resting dashboard, and no frames are drawn for it at rest.
    glasses.sys.look_around = true;
    turn_head(&mut glasses, &mut yaw, 1.0, 10.0, 1.5);
    let caps = glasses.app.capabilities();
    assert!(caps.uses_imu_spatial && !caps.continuous_render);
    let resting = hash(&glasses.app);
    // A glance to the right: the newest card, whole. Nothing is to the left.
    turn_head(&mut glasses, &mut yaw, 18.0, 80.0, 0.5);
    assert_eq!(glasses.app.look_page(), Some(look::Page::Card));
    assert!(glasses.app.capabilities().continuous_render && hash(&glasses.app) != resting);
    let page = sides::screen(look::Page::Card, &glasses.sys, &measure);
    assert_eq!(page.header, "LAST CARD");
    assert_eq!(page.lines[0].text, "The Treaty of Ghent ended the War of 1812.");
    // Looking back is home, as it was.
    turn_head(&mut glasses, &mut yaw, -18.0, 80.0, 0.5);
    assert_eq!((glasses.app.look_page(), hash(&glasses.app)), (None, resting));
    turn_head(&mut glasses, &mut yaw, -18.0, 80.0, 0.5);
    assert_eq!(glasses.app.look_page(), None);
    turn_head(&mut glasses, &mut yaw, 18.0, 80.0, 0.5);

    // Under a banner the view is home, whatever the head does.
    glasses.sys.hold_still = true;
    turn_head(&mut glasses, &mut yaw, 18.0, 80.0, 0.5);
    assert_eq!((glasses.app.look_page(), hash(&glasses.app)), (None, resting));
    glasses.sys.hold_still = false;
    turn_head(&mut glasses, &mut yaw, -18.0, 80.0, 1.5);

    // A press on the side page opens what it shows; on another page the head is not followed.
    turn_head(&mut glasses, &mut yaw, 18.0, 80.0, 0.5);
    glasses.press();
    assert_eq!(glasses.app.view(), View::Live);
    turn_head(&mut glasses, &mut yaw, 0.0, 1.0, 0.1);
    assert!(!glasses.app.capabilities().uses_imu_spatial);
}

#[test]
fn look_around_switched_off_from_the_phone_with_a_side_page_in_front_goes_home_and_stays() {
    let mut glasses = Glasses::new();
    hear(1, "c", 54000, "The Treaty of Ghent ended the War of 1812.");
    let mut yaw = 0.0;
    turn_head(&mut glasses, &mut yaw, 1.0, 10.0, 1.5);
    turn_head(&mut glasses, &mut yaw, 18.0, 80.0, 0.5);
    assert_eq!(glasses.app.look_page(), Some(look::Page::Card));
    glasses.sys.look_around = false;
    turn_head(&mut glasses, &mut yaw, 0.0, 1.0, 0.1);
    assert_eq!((glasses.app.look_page(), glasses.app.look_px()), (None, 0.0));
    let caps = glasses.app.capabilities();
    assert!(!caps.uses_imu_spatial && !caps.continuous_render);
    // On again: home is where the head points now, and a glance works as before.
    glasses.sys.look_around = true;
    turn_head(&mut glasses, &mut yaw, 0.0, 1.0, 1.0);
    assert_eq!(glasses.app.look_page(), None);
    turn_head(&mut glasses, &mut yaw, 18.0, 80.0, 0.5);
    assert_eq!(glasses.app.look_page(), Some(look::Page::Card));
}

#[test]
fn the_side_pages_hold_what_home_has_no_room_for() {
    let mut glasses = Glasses::new();
    glasses.sys.look_around = true;
    uptime(1_000);
    let mut yaw = 0.0;
    // 3:04 PM. A meeting on now, two to come, and a timer.
    update_feed(FIELD_AGENDA, b"870 930 - Standup\n960 990 - Roadmap review\n1020 1080 - Dentist");
    update_feed(FIELD_TIMERS, b"100\x1f700 tea");
    rows(FIELD_TODO, 1, &["Send the deck\x1fTue 3:00 PM", "Call Sam\x1f", "Book flights\x1f"]);
    assert_eq!(
        look::neighbours(&sides::context(&glasses.sys)),
        [Some(look::Page::Today), None],
    );
    let today = sides::screen(look::Page::Today, &glasses.sys, &measure);
    let lines: std::vec::Vec<&str> = today.lines.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(
        lines,
        ["Timer 10:00 - tea", "Now - Standup - ends in 26 min", "4:00 PM - Roadmap review", "5:00 PM - Dentist"]
    );
    // A glance to the left shows it. A press there does what it does on home: the menu.
    turn_head(&mut glasses, &mut yaw, 1.0, 10.0, 1.5);
    turn_head(&mut glasses, &mut yaw, -18.0, 80.0, 0.5);
    assert_eq!(glasses.app.look_page(), Some(look::Page::Today));
    // What is beside home does not change under the wearer's eyes.
    update_feed(FIELD_TIMERS, b"101");
    update_feed(FIELD_AGENDA, b"");
    turn_head(&mut glasses, &mut yaw, 0.0, 1.0, 0.5);
    assert_eq!(glasses.app.look_page(), Some(look::Page::Today));
    // Back home, the left is now the to-dos: three, and home shows two.
    turn_head(&mut glasses, &mut yaw, 18.0, 80.0, 0.5);
    turn_head(&mut glasses, &mut yaw, -18.0, 80.0, 0.5);
    assert_eq!(glasses.app.look_page(), Some(look::Page::Todos));
    glasses.press();
    assert_eq!(glasses.app.view(), View::Todos);
}

fn focus_at(glasses: &mut Glasses, hour: u8, minute: u8) -> focus::Focus {
    glasses.sys.hour = hour;
    glasses.sys.minute = minute;
    focus::focus(board(), &glasses.sys, focus::Ticked::None)
}

#[test]
fn the_resting_dashboard_says_the_one_thing_that_matters_now() {
    use focus::{Big, Rule};
    use io_local_ui::stroke::{Glyph, tier};
    let mut glasses = Glasses::new();
    (glasses.sys.month, glasses.sys.day, glasses.sys.weekday) = (10, 14, 2);
    update_feed(FIELD_AGENDA, b"540 570 - Stand-up\n690 750 - Design review\n840 900 815 Supplier call");
    let said = |home: &focus::Focus| (home.title.as_str().to_string(), home.detail.as_str().to_string(), home.peak);
    let time = |time: &str| Big::Time(String::try_from(time).unwrap());
    let count = |number: &str, peak: bool| Big::Count { number: String::try_from(number).unwrap(), peak };

    // Nothing presses: the clock, the date, and the next event with when it starts.
    let home = focus_at(&mut glasses, 9, 41);
    assert_eq!((home.rule, home.clock.as_str(), home.date.as_str()), (Rule::Next, "9:41", "Tue 14 Oct"));
    assert_eq!((said(&home), home.big.clone()), (("Design review".into(), "in 1 h 49 min".into(), false), time("11:30")));
    // The one after it is the first row, and is not said twice.
    assert_eq!(home.rows.iter().map(|row| (row.title.as_str(), row.due.as_str())).collect::<std::vec::Vec<_>>(), [("Supplier call", "2:00")]);
    let home = focus_at(&mut glasses, 10, 45);
    assert_eq!(said(&home).1, "in 45 min");

    // Within ten minutes: the count in place of the time, and the title at full brightness.
    let home = focus_at(&mut glasses, 11, 22);
    assert_eq!((home.rule, said(&home), home.big.clone()), (Rule::Soon, ("Design review".into(), "11:30".into(), true), count("8", true)));

    // In it: how long is left, a tier down, when it ends and what comes then.
    let home = focus_at(&mut glasses, 11, 48);
    assert_eq!((home.rule, home.big.clone()), (Rule::Meeting, count("42", false)));
    assert_eq!(said(&home), ("Design review".into(), "ends 12:30 \u{b7} then Supplier call".into(), false));

    // Time to leave comes before the event itself: the minutes until then, and then "leave now".
    let home = focus_at(&mut glasses, 13, 27);
    assert_eq!((home.rule, said(&home), home.big.clone()), (Rule::Leave, ("Supplier call".into(), "leave by 1:35".into(), true), count("8", true)));
    let home = focus_at(&mut glasses, 13, 40);
    assert_eq!((home.rule, said(&home), home.big.clone()), (Rule::Leave, ("Supplier call".into(), "leave now".into(), true), time("2:00")));

    // An agent that waits takes the focus when nothing nearer does, and the next event is then
    // the first row. Nearer things keep the focus, and the agent is a line beside them. Never
    // away from the phone, or in the evening with the day's events over.
    update_feed(FIELD_AGENTS, b"Needs you: relay - 2 working");
    let home = focus_at(&mut glasses, 9, 41);
    assert_eq!((home.rule, said(&home), home.big.clone()), (Rule::Agent, ("relay needs you".into(), "waiting for your answer".into(), true), Big::Icon(Glyph::Spark)));
    assert_eq!((home.rows[0].title.as_str(), home.live.len()), ("Design review", 0));
    for (hour, minute, rule) in [(11, 48, Rule::Meeting), (11, 22, Rule::Soon)] {
        let home = focus_at(&mut glasses, hour, minute);
        assert_eq!(home.rule, rule);
        assert_eq!((home.live[0].icon, home.live[0].words.as_str(), home.live[0].peak), (Glyph::Spark, "relay needs you", true));
    }
    let home = focus_at(&mut glasses, 19, 0);
    assert_eq!((home.rule, home.live.len()), (Rule::Quiet, 0));
    glasses.sys.ble_connected = false;
    assert_eq!(focus_at(&mut glasses, 9, 41).rule, Rule::Next);
    glasses.sys.ble_connected = true;

    // Rain on the way comes after the agent and before an event that is not near.
    update_feed(FIELD_RAIN, b"575 000233455420");
    assert_eq!(focus_at(&mut glasses, 9, 41).rule, Rule::Agent);
    update_feed(FIELD_AGENTS, b"2 working");
    let home = focus_at(&mut glasses, 9, 41);
    assert_eq!((home.rule, said(&home), home.big.clone()), (Rule::Rain, ("Rain in 10 min".into(), "for 40 min".into(), false), Big::Icon(Glyph::Rain)));
    update_feed(FIELD_RAIN, b"");

    // The day's events over: so it says, with the phone's own line about what is next if any.
    let home = focus_at(&mut glasses, 15, 4);
    assert_eq!((home.rule, said(&home), home.big.clone(), home.all_done), (Rule::Quiet, ("Nothing more today".into(), "".into(), false), Big::None, true));
    update_feed(FIELD_NEXT_EVENT, "Next: Standup \u{b7} Wed 9:00 AM".as_bytes());
    assert_eq!(said(&focus_at(&mut glasses, 15, 4)).1, "Standup - Wed 9:00 AM");
    update_feed(FIELD_AGENDA, b"");
    let home = focus_at(&mut glasses, 9, 41);
    assert_eq!(home.title.as_str(), "No events today");

    // The day line, now on the page to the left: 7:00 to 21:00, the meeting gone by dim, the
    // ones to come lit, the one that is near or on at full brightness, and now on it.
    update_feed(FIELD_AGENDA, b"540 570 - Stand-up\n690 750 - Design review\n840 900 815 Supplier call");
    glasses.sys.hour = 9;
    glasses.sys.minute = 41;
    let day = horizon::day(board(), &glasses.sys);
    assert_eq!(day.marks.iter().map(|mark| mark.tone).collect::<std::vec::Vec<u8>>(), [tier::TRACE, tier::TEXT, tier::TEXT]);
    assert!((day.now.unwrap() - (9.0 * 60.0 + 41.0 - 420.0) / 840.0).abs() < 1e-4);
    assert!((day.marks[1].from - (690.0 - 420.0) / 840.0).abs() < 1e-4);
    glasses.sys.hour = 11;
    glasses.sys.minute = 48;
    let day = horizon::day(board(), &glasses.sys);
    assert_eq!(day.marks.iter().map(|mark| mark.tone).collect::<std::vec::Vec<u8>>(), [tier::TRACE, tier::TRACE, tier::PEAK, tier::TEXT]);
    glasses.sys.hour = 22;
    let day = horizon::day(board(), &glasses.sys);
    assert_eq!((day.now, day.over), (None, true));
}

#[test]
fn the_top_line_of_the_resting_dashboard_holds_the_weather_and_what_is_not_as_usual() {
    use io_local_ui::stroke::Glyph;
    let mut glasses = Glasses::new();
    let chips = |home: &focus::Focus| -> std::vec::Vec<(Glyph, std::string::String)> {
        home.chips.iter().map(|chip| (chip.icon, chip.words.as_str().to_string())).collect()
    };
    // Listening, connected, a full battery: only the listening mark. The weather is not made up.
    update_feed(FIELD_MODE, b"LISTENING 2h");
    update_feed(FIELD_TALLY, b"4 to-dos - 1 meeting written up today");
    let home = focus_at(&mut glasses, 9, 41);
    assert_eq!((chips(&home), home.sky, home.listening, home.live.len()), (std::vec![], None, Some(false), 0));

    update_feed(FIELD_WEATHER, "64\u{b0}F Clear \u{b7} H 68\u{b0} L 54\u{b0}".as_bytes());
    let home = focus_at(&mut glasses, 9, 41);
    assert_eq!((home.sky, home.degrees.as_str(), home.phrase.as_str()), (Some(Glyph::Sun), "64", "clear"));
    assert_eq!(focus_at(&mut glasses, 22, 0).sky, Some(Glyph::Moon));
    // Rain within the hour is the weather's few words.
    update_feed(FIELD_RAIN, b"575 000233455420");
    let home = focus_at(&mut glasses, 9, 41);
    assert_eq!((home.sky, home.phrase.as_str()), (Some(Glyph::Rain), "rain in 10 min"));
    update_feed(FIELD_RAIN, b"");

    // Everything at once: the exceptions rightmost first, and what is going on beside the focus.
    glasses.sys.battery_right_pct = 14;
    glasses.sys.ble_connected = false;
    update_feed(FIELD_PAUSE, b"605");
    uptime(0);
    update_feed(FIELD_TIMERS, b"34860\x1f35132 tea\x1f39000 bread");
    update_feed(FIELD_MODE, b"REC 12m - Standup");
    notified("Messages", "Jo", "Running late", 575);
    let home = focus_at(&mut glasses, 9, 41);
    assert_eq!(chips(&home), [(Glyph::Battery, "14%".into()), (Glyph::LinkLost, "".into()), (Glyph::Pause, "24m".into())]);
    assert_eq!(home.listening, None, "paused: nothing is listening");
    let live: std::vec::Vec<_> = home.live.iter().map(|line| (line.icon, line.words.as_str().to_string())).collect();
    assert_eq!(live, [(Glyph::Timer, "tea 5m +1".into()), (Glyph::Bell, "1 new".into())]);
}

#[test]
fn the_rows_are_what_is_late_then_events_then_the_reminder_then_to_dos() {
    use focus::RowKind::{Event, Reminder, Todo};
    let mut glasses = Glasses::new();
    (glasses.sys.month, glasses.sys.day, glasses.sys.weekday) = (10, 14, 2);
    update_feed(FIELD_AGENDA, b"690 750 - Design review\n840 900 - Supplier call\n990 1020 - Walk-through\n1080 1110 - Dinner");
    update_feed(FIELD_NEXT_REMINDER, "Next: Call the dentist \u{b7} Tue, 1:00 PM (+2)".as_bytes());
    rows(FIELD_TODO, 1, &["Send the drawing\x1f", "Book flights\x1fFri", "Renew the permit\x1f3:00 PM"]);
    let shown = |home: &focus::Focus| -> std::vec::Vec<_> {
        home.rows.iter().map(|row| (row.kind, row.title.as_str().to_string(), row.due.as_str().to_string(), row.late, row.todo)).collect()
    };
    // Two events after the one in the focus, the reminder, one to-do; the rest is counted:
    // two to-dos and the two reminders the phone says come after this one.
    let home = focus_at(&mut glasses, 9, 41);
    assert_eq!(
        shown(&home),
        [
            (Event, "Supplier call".into(), "2:00".into(), false, None),
            (Event, "Walk-through".into(), "4:30".into(), false, None),
            (Reminder, "Call the dentist".into(), "1:00".into(), false, None),
            (Todo, "Send the drawing".into(), "".into(), false, Some(0)),
        ]
    );
    assert_eq!((home.more, home.choosable().as_slice()), (4, &[0u8][..]));

    // The reminder's time gone by: it is late, first, and one event gives way to it.
    let home = focus_at(&mut glasses, 13, 20);
    assert_eq!(shown(&home)[0], (Reminder, "Call the dentist".into(), "late 20m".into(), true, None));
    assert_eq!(shown(&home)[1], (Event, "Walk-through".into(), "4:30".into(), false, None));
    assert_eq!(home.rows.iter().filter(|row| row.late).count(), 1);
    // A reminder for another day says the day; a to-do that is overdue is late in its place.
    update_feed(FIELD_NEXT_REMINDER, "Next: Pay the invoice \u{b7} Fri, 9:00 AM".as_bytes());
    rows(FIELD_TODO, 2, &["Send the drawing\x1f", "Book flights\x1foverdue 2h"]);
    let home = focus_at(&mut glasses, 17, 0);
    assert_eq!(
        shown(&home),
        [
            (Todo, "Book flights".into(), "late 2h".into(), true, Some(1)),
            (Reminder, "Pay the invoice".into(), "Fri".into(), false, None),
            (Todo, "Send the drawing".into(), "".into(), false, Some(0)),
        ]
    );
    assert_eq!((home.more, home.all_done), (0, false));
    assert_eq!(home.choosable().as_slice(), &[1, 0]);

    // No events: only the to-dos. Nothing at all: all done.
    update_feed(FIELD_AGENDA, b"");
    update_feed(FIELD_NEXT_REMINDER, b"");
    rows(FIELD_TODO, 3, &["a\x1f", "b\x1f", "c\x1f", "d\x1f", "e\x1f", "f\x1f"]);
    let home = focus_at(&mut glasses, 9, 41);
    assert_eq!((home.rows.len(), home.more, home.all_done), (4, 2, false));
    update(FIELD_TODO, 0, 0, 4, b"");
    let home = focus_at(&mut glasses, 9, 41);
    assert_eq!((home.rows.len(), home.more, home.all_done), (0, 0, true));
}

#[test]
fn a_to_do_is_ticked_off_on_the_resting_dashboard_and_can_be_had_back() {
    let mut glasses = Glasses::new();
    rows(FIELD_TODO, 7, &["Send the drawing\x1f", "Book flights\x1fFri", "Renew the permit\x1f"]);
    let titles = |glasses: &Glasses| -> std::vec::Vec<std::string::String> {
        let shown = glasses.app.tick_off.shown(glasses.app.policy);
        focus::focus(board(), &glasses.sys, shown).rows.iter().filter(|row| !row.done).map(|row| row.title.as_str().to_string()).collect()
    };
    let chosen = |glasses: &Glasses| glasses.app.tick_off.chosen(&[0, 1, 2]);
    let menu = |glasses: &mut Glasses| {
        let mut cmds = ShellCmdQueue::new();
        glasses.app.on_input(AppInput::CrownPress, &glasses.sys, &mut glasses.anim, &mut cmds);
        cmds.iter().any(|cmd| matches!(cmd, ShellCmd::OpenMenu))
    };

    // Nothing chosen: a press is the app menu, and a turn up does nothing.
    glasses.up();
    assert_eq!((chosen(&glasses), glasses.app.view()), (None, View::Glance));
    assert!(menu(&mut glasses));
    // The crown goes down the to-dos and back up to rest.
    glasses.down();
    glasses.down();
    assert_eq!(chosen(&glasses), Some(1));
    glasses.up();
    glasses.up();
    assert_eq!(chosen(&glasses), None);
    // Left alone for eight seconds the choice is let go, and a press is the menu again.
    glasses.down();
    glasses.tick(7.0);
    assert_eq!(chosen(&glasses), Some(0));
    glasses.tick(1.5);
    assert_eq!(chosen(&glasses), None);
    assert!(menu(&mut glasses));

    // A press on the chosen one ticks it off here only; a press within three seconds has it back.
    glasses.down();
    glasses.down();
    assert!(!menu(&mut glasses));
    glasses.tick(1.0);
    assert_eq!(titles(&glasses), ["Send the drawing", "Renew the permit"]);
    glasses.tick(1.5);
    assert_eq!(glasses.press(), []);
    assert_eq!(titles(&glasses), ["Send the drawing", "Book flights", "Renew the permit"]);
    glasses.tick(5.0);
    assert_eq!(board().todos().len(), 3, "taken back: the phone is never told");

    // Left alone, the phone is told once, three seconds on, and the row is gone.
    glasses.down();
    glasses.down();
    glasses.press();
    let mut sent = glasses.tick(2.9);
    assert_eq!(sent, []);
    sent.extend(glasses.tick(0.2));
    sent.extend(glasses.tick(3.0));
    assert_eq!(sent, [DashboardAction { kind: Kind::TodoDone, index: 1, rev: 7, arg: 0 }]);
    assert_eq!(titles(&glasses), ["Send the drawing", "Renew the permit"]);

    // The list changes while it can still be had back: what is sent is the row the to-do has
    // in the new list, with the new list's revision; never the row it had.
    rows(FIELD_TODO, 8, &["Send the drawing\x1f", "Book flights\x1fFri", "Renew the permit\x1f"]);
    glasses.down();
    glasses.down();
    glasses.down();
    glasses.press();
    glasses.tick(1.0);
    rows(FIELD_TODO, 9, &["Call the bank\x1f", "Send the drawing\x1f", "Book flights\x1fFri", "Renew the permit\x1f"]);
    assert_eq!(glasses.tick(2.5), [DashboardAction { kind: Kind::TodoDone, index: 3, rev: 9, arg: 0 }]);
    // Gone from the new list (done on the phone meanwhile): nothing is sent.
    rows(FIELD_TODO, 10, &["Call the bank\x1f", "Send the drawing\x1f"]);
    glasses.down();
    glasses.down();
    glasses.press();
    rows(FIELD_TODO, 11, &["Call the bank\x1f"]);
    assert_eq!(glasses.tick(3.5), []);
    assert_eq!(board().todos().len(), 1);
    // A new list half arrived at the three seconds: it waits for the whole of it.
    rows(FIELD_TODO, 12, &["Call the bank\x1f", "Water the plants\x1f"]);
    glasses.down();
    glasses.press();
    glasses.tick(2.0);
    update(FIELD_TODO, 0, 2, 13, b"Water the plants\x1f");
    assert_eq!(glasses.tick(1.5), []);
    update(FIELD_TODO, 1, 2, 13, b"Call the bank\x1f");
    assert_eq!(glasses.tick(0.5), [DashboardAction { kind: Kind::TodoDone, index: 1, rev: 13, arg: 0 }]);

    // Past the last to-do is the list of what else there is; with no to-dos it is one turn.
    rows(FIELD_TODO, 14, &["Water the plants\x1f"]);
    glasses.down();
    assert_eq!(glasses.app.view(), View::Glance);
    glasses.down();
    assert_eq!(glasses.app.view(), View::Menu);
}

#[test]
fn the_resting_dashboard_is_drawn_again_only_when_what_it_shows_changes() {
    let mut glasses = Glasses::new();
    (glasses.sys.month, glasses.sys.day, glasses.sys.weekday) = (10, 14, 2);
    let feed = |second: u32| {
        // What the phone goes on saying all day: the same things again, and what it hears.
        update_feed(FIELD_AGENDA, b"540 570 - Stand-up\n990 1020 - Walk-through");
        update_feed(FIELD_WEATHER, "54\u{b0}F Partly Cloudy \u{b7} H 60\u{b0} L 47\u{b0}".as_bytes());
        update_feed(FIELD_MODE, b"LISTENING 2h");
        update_feed(FIELD_TALLY, b"4 to-dos - 1 meeting written up today");
        hear(second as u8, "h", 54_000 + second, "people go on talking");
    };
    feed(0);
    glasses.tick(0.5);
    // Two minutes, a second at a time, the minute turning over once on the way.
    let run = |glasses: &mut Glasses, from: u32| {
        let (mut last, mut drawn) = (hash(&glasses.app), 0);
        for second in from + 1..=from + 120 {
            uptime(second * 1000);
            if second % 120 == 60 {
                glasses.sys.minute += 1;
            }
            feed(second);
            glasses.tick(1.0);
            let now = hash(&glasses.app);
            drawn += u32::from(now != last);
            last = now;
        }
        drawn
    };
    let drawn = run(&mut glasses, 0);
    assert!(drawn <= 2, "drawn {drawn} times in two minutes with nothing new to show");
    assert_eq!(drawn, 1, "the minute turned over once");

    // A timer with minutes to go is shown in whole minutes: once a minute more, not each second.
    update_feed(FIELD_TIMERS, b"54120\x1f54540 pasta");
    glasses.tick(0.5);
    let drawn = run(&mut glasses, 120);
    assert!(drawn <= 4, "drawn {drawn} times in two minutes with a timer minutes from its end");
    // In its last minute it counts the seconds.
    uptime(495_000);
    glasses.tick(0.5);
    let before = hash(&glasses.app);
    uptime(496_000);
    glasses.tick(0.5);
    assert_ne!(hash(&glasses.app), before);
    let home = focus::focus(board(), &glasses.sys, focus::Ticked::None);
    assert_eq!(home.live[0].words.as_str(), "pasta 0:44");
    // Something that is on it changing is drawn at once.
    let before = hash(&glasses.app);
    update_feed(FIELD_AGENTS, b"Needs you: relay - 2 working");
    glasses.tick(0.1);
    assert_ne!(hash(&glasses.app), before);
}

#[test]
fn what_moves_on_the_dashboard_is_not_in_what_says_it_must_be_drawn_again() {
    let mut glasses = Glasses::new();
    let mut cmds = ShellCmdQueue::new();
    glasses.app.on_enter(&glasses.sys);
    glasses.app.tick(1.0 / 60.0, &glasses.sys, &mut glasses.anim, &mut cmds);
    // It comes up whole: nothing writes itself, and no frame is wanted after the first.
    assert!(!glasses.app.capabilities().continuous_render);
    // The minute turns. The clock rolls: frames are wanted, and what the page shows is the same.
    glasses.sys.minute += 1;
    glasses.app.tick(1.0 / 60.0, &glasses.sys, &mut glasses.anim, &mut cmds);
    assert!(glasses.app.capabilities().continuous_render);
    let shown = hash(&glasses.app);
    for _ in 0..40 {
        glasses.app.tick(1.0 / 60.0, &glasses.sys, &mut glasses.anim, &mut cmds);
        assert_eq!(hash(&glasses.app), shown);
    }
    // It has stopped. One frame more is owed (the one at rest), until it is drawn.
    assert!(glasses.app.capabilities().continuous_render);

    // Speech heard: the listening mark's bars are part of what is shown, and change ten
    // times a second at most; they are not a reason for frames one after another.
    drop(glasses);
    let mut glasses = Glasses::new();
    glasses.app.tick(0.5, &glasses.sys, &mut glasses.anim, &mut cmds);
    let quiet = hash(&glasses.app);
    glasses.sys.speech_level = 200;
    let mut changes = 0;
    let mut last = quiet;
    for _ in 0..60 {
        glasses.app.tick(1.0 / 60.0, &glasses.sys, &mut glasses.anim, &mut cmds);
        let now = hash(&glasses.app);
        changes += u32::from(now != last);
        last = now;
    }
    assert!((8..=11).contains(&changes), "{changes} changes in a second of speech");
    // Silence: half a second on the bars are gone and the page is as it was.
    glasses.sys.speech_level = 0;
    glasses.app.tick(0.3, &glasses.sys, &mut glasses.anim, &mut cmds);
    assert_ne!(hash(&glasses.app), quiet);
    glasses.app.tick(0.3, &glasses.sys, &mut glasses.anim, &mut cmds);
    assert_eq!(hash(&glasses.app), quiet);

    // With motion reduced nothing is ever on its way: not at the start, not on the minute.
    drop(glasses);
    let mut glasses = Glasses::new();
    glasses.sys.motion = io_local_ui::motion::MotionPolicy::Reduced;
    glasses.app.on_enter(&glasses.sys);
    for minute in 5..8 {
        glasses.sys.minute = minute;
        glasses.app.tick(1.0 / 60.0, &glasses.sys, &mut glasses.anim, &mut cmds);
        assert!(!glasses.app.capabilities().continuous_render);
    }
}

#[test]
fn the_walking_arrow_is_only_for_a_route_on_foot_with_a_heading_that_can_be_believed() {
    let mut sys = SystemSnapshot::default();
    let driving = "670 ft\x1fTurn left\x1f2.7 mi\x1f\x1fto Costco\x1fleft";
    let walking = "670 ft\x1fTurn left\x1f2.7 mi\x1f\x1fto Costco\x1fleft\x1f90";
    // No heading: the compass is not set up, or was not read in the last seconds.
    assert_eq!(walking_arrow(walking, &sys), None);
    // A heading from magnetic north is not set against a bearing from true north.
    sys.compass_deg = Some(60);
    assert_eq!(walking_arrow(walking, &sys), None);
    sys.compass_true = true;
    // The way to go is 90, the head faces 60: thirty degrees to the right.
    assert_eq!(walking_arrow(walking, &sys), Some(30.0));
    // In a car the phone sends no bearing, and the turn's own arrow stays.
    assert_eq!(walking_arrow(driving, &sys), None);
    assert_eq!(walking_arrow("670 ft\x1fTurn left\x1f2.7 mi\x1f\x1fto Costco\x1fleft\x1f", &sys), None);
    // The short way round, either side of north.
    sys.compass_deg = Some(350);
    assert_eq!(walking_arrow("a\x1fb\x1fc\x1f\x1fe\x1fstraight\x1f10", &sys), Some(20.0));
    sys.compass_deg = Some(10);
    assert_eq!(walking_arrow("a\x1fb\x1fc\x1f\x1fe\x1fstraight\x1f350", &sys), Some(-20.0));
    // At the destination the mark for arriving is drawn; a bearing that is not one is none.
    assert_eq!(walking_arrow("a\x1fb\x1fc\x1f\x1fe\x1farrive\x1f90", &sys), None);
    for bad in ["360", "-10", "9x", "1000", "9.5"] {
        let nav = format!("a\x1fb\x1fc\x1f\x1fe\x1fleft\x1f{bad}");
        assert_eq!(walking_arrow(&nav, &sys), None, "{bad}");
    }
}

#[test]
fn the_walking_arrow_turns_in_half_a_second_and_only_for_more_than_ten_degrees() {
    let mut glasses = Glasses::new();
    let mut cmds = ShellCmdQueue::new();
    update_feed(FIELD_NAV, b"670 ft\x1fTurn left\x1f2.7 mi\x1f\x1fto Costco\x1fleft\x1f90");
    glasses.sys.compass_deg = Some(60);
    glasses.sys.compass_true = true;
    glasses.app.on_enter(&glasses.sys);
    let mut settle = |glasses: &mut Glasses| {
        // Let whatever is on its way arrive, drawing as the display would.
        for _ in 0..90 {
            glasses.app.tick(1.0 / 60.0, &glasses.sys, &mut glasses.anim, &mut cmds);
            glasses.app.moves.drew(glasses.app.policy);
        }
    };
    settle(&mut glasses);
    // It comes up where it belongs, without turning there.
    assert_eq!(glasses.app.moves.arrow_mark(), Some(30));
    assert_eq!(glasses.app.moves.frame(glasses.app.policy).arrow, Some(30.0));
    assert!(!glasses.app.capabilities().continuous_render);
    let shown = hash(&glasses.app);

    // The head moves a little, as heads do: nothing is drawn again.
    for heading in [64, 55, 68, 52] {
        glasses.sys.compass_deg = Some(heading);
        glasses.app.tick(1.0, &glasses.sys, &mut glasses.anim, &mut ShellCmdQueue::new());
        assert_eq!(hash(&glasses.app), shown, "heading {heading}");
        assert!(!glasses.app.capabilities().continuous_render);
    }

    // The head turns well to the right: the arrow swings left, once, in about half a second.
    glasses.sys.compass_deg = Some(130);
    let tick = |glasses: &mut Glasses, seconds: f32| glasses.app.tick(seconds, &glasses.sys, &mut glasses.anim, &mut ShellCmdQueue::new());
    tick(&mut glasses, 1.0 / 60.0);
    assert_ne!(hash(&glasses.app), shown);
    let turning = hash(&glasses.app);
    assert_eq!(glasses.app.moves.arrow_mark(), Some(-40));
    assert!(glasses.app.capabilities().continuous_render);
    tick(&mut glasses, 0.2);
    let part_way = glasses.app.moves.frame(glasses.app.policy).arrow.unwrap();
    assert!(part_way < 30.0 && part_way > -40.0, "{part_way}");
    // What says "draw again" does not change while it turns: the frames come from the motion.
    assert_eq!(hash(&glasses.app), turning);
    tick(&mut glasses, 0.45);
    assert_eq!(glasses.app.moves.frame(glasses.app.policy).arrow, Some(-40.0));
    glasses.app.moves.drew(glasses.app.policy);
    tick(&mut glasses, 1.0 / 60.0);
    glasses.app.moves.drew(glasses.app.policy);
    assert!(!glasses.app.capabilities().continuous_render);

    // Past straight behind it goes the short way: from -40 on round to -190, not back to 170.
    glasses.sys.compass_deg = Some(280);
    tick(&mut glasses, 1.0 / 60.0);
    tick(&mut glasses, 0.25);
    let part_way = glasses.app.moves.frame(glasses.app.policy).arrow.unwrap();
    assert!(part_way < -40.0 && part_way > -190.0, "{part_way}");
    assert_eq!(glasses.app.moves.arrow_mark(), Some(170));

    // The heading goes stale (the compass stopped, or was never true): the turn's arrow is back.
    glasses.sys.compass_deg = None;
    tick(&mut glasses, 1.0 / 60.0);
    assert_eq!(glasses.app.moves.arrow_mark(), None);
    assert_eq!(glasses.app.moves.frame(glasses.app.policy).arrow, None);

    // With motion reduced it is simply where it belongs.
    drop(glasses);
    let mut glasses = Glasses::new();
    update_feed(FIELD_NAV, b"670 ft\x1fTurn left\x1f2.7 mi\x1f\x1fto Costco\x1fleft\x1f90");
    glasses.sys.motion = io_local_ui::motion::MotionPolicy::Reduced;
    glasses.sys.compass_true = true;
    glasses.sys.compass_deg = Some(60);
    glasses.app.on_enter(&glasses.sys);
    let tick = |glasses: &mut Glasses, seconds: f32| glasses.app.tick(seconds, &glasses.sys, &mut glasses.anim, &mut ShellCmdQueue::new());
    tick(&mut glasses, 0.1);
    glasses.sys.compass_deg = Some(130);
    tick(&mut glasses, 0.1);
    assert_eq!(glasses.app.moves.frame(glasses.app.policy).arrow, Some(-40.0));
}

/// A page that a turn past its top leaves, with the selection a few rows down where it has
/// rows; and where that turn goes.
const WAYS_OUT: [(View, View); 9] = [
    (View::Menu, View::Glance),
    (View::Todos, View::Glance),
    (View::Meetings, View::Glance),
    (View::Agents, View::Glance),
    (View::Agent, View::Agents),
    (View::Notices, View::Menu),
    (View::Notice, View::Notices),
    (View::Ask, View::Menu),
    (View::Translate, View::Menu),
];

/// The page, with things on it, four rows down where there are so many.
fn page(view: View) -> Glasses {
    let mut glasses = Glasses::new();
    rows(FIELD_TODO, 1, &["a\x1f", "b\x1f", "c\x1f", "d\x1f", "e\x1f"]);
    rows(FIELD_MEETING, 1, &["Tue\x1fOne\x1fSaid.", "Mon\x1fTwo\x1fSaid."]);
    rows(FIELD_AGENT, 5, &["working\x1frelay", "working\x1ffirmware", "idle\x1fsite"]);
    update_feed(FIELD_QUICK_REPLIES, b"Yes\x1fContinue\x1fNo\x1fStop");
    for uid in 0..5 {
        from_phone(FromPhone::New(Seen { uid: Some(uid), app: "Messages", from: "Jo", body: &format!("Hello {uid}"), positive: "Answer", negative: "Clear" }));
    }
    match view {
        View::Menu => glasses.more(),
        View::Todos => glasses.open(2),
        View::Meetings => glasses.open(3),
        View::Agents => glasses.open(4),
        View::Agent => {
            glasses.open(4);
            glasses.press();
        }
        View::Notices => glasses.open(7),
        View::Notice => {
            glasses.open(7);
            glasses.press();
        }
        View::Ask => glasses.open(6),
        View::Translate => glasses.open(5),
        _ => unreachable!(),
    }
    // (Down from a page with no rows would only ask.)
    if !matches!(view, View::Ask | View::Translate) {
        for _ in 0..4 {
            glasses.down();
        }
    }
    glasses.rest(500);
    assert_eq!(glasses.app.view(), view);
    glasses
}

/// Clicks up, 60 ms apart: one quick turn.
fn spin(glasses: &mut Glasses, clicks: u32) {
    for _ in 0..clicks {
        glasses.rest(60);
        glasses.input(AppInput::CrownRotate(-1));
    }
}

#[test]
fn a_quick_turn_to_the_top_never_leaves_a_page() {
    for (view, _) in WAYS_OUT {
        let mut glasses = page(view);
        spin(&mut glasses, 60);
        assert_eq!(glasses.app.view(), view);
        // Where there are rows the turn began on them: it has not even asked.
        let asked = glasses.footer() == "Turn again to go back";
        assert_eq!(asked, matches!(view, View::Ask | View::Translate), "{view:?}");
        // The first turn from the top asks, and goes on for as long as it likes.
        glasses.rest(2_000);
        spin(&mut glasses, 60);
        assert_eq!((glasses.app.view(), glasses.footer().as_str()), (view, "Turn again to go back"));
    }
}

#[test]
fn a_second_turn_leaves_and_that_turn_leaves_nothing_more() {
    for (view, back) in WAYS_OUT {
        let mut glasses = page(view);
        spin(&mut glasses, 60);
        glasses.rest(2_100);
        glasses.out();
        assert_eq!(glasses.app.view(), back, "{view:?}");
        // The page it goes to is not left by the end of the same turn.
        spin(&mut glasses, 60);
        assert_eq!(glasses.app.view(), back, "{view:?}");
        assert_ne!(glasses.footer(), "Turn again to go back");
    }
}

#[test]
fn turning_the_other_way_waiting_and_pressing_each_call_it_off() {
    for (view, _) in WAYS_OUT {
        let mut glasses = page(view);
        spin(&mut glasses, 60);
        glasses.rest(2_100);
        let quiet = glasses.footer();
        glasses.up();
        assert_eq!(glasses.footer(), "Turn again to go back");
        // The other way: the hint goes, and nothing is left.
        glasses.down();
        assert_eq!(glasses.app.view(), view);
        assert_ne!(glasses.footer(), "Turn again to go back");
        spin(&mut glasses, 9);
        glasses.rest(2_100);

        // Time: the hint goes by itself, the glasses having been told when to look.
        glasses.up();
        let mut hash = StateHasher::new();
        glasses.app.state_hash(&mut hash);
        let asking = hash.finish();
        glasses.rest(300);
        assert_eq!(glasses.app.look_in_ms(), Some(1_700));
        glasses.rest(1_700);
        assert_eq!((glasses.app.look_in_ms(), glasses.footer()), (None, quiet));
        let mut hash = StateHasher::new();
        glasses.app.state_hash(&mut hash);
        assert_ne!(hash.finish(), asking, "drawn again");
        // Too late to be the second: it asks again.
        glasses.up();
        assert_eq!((glasses.app.view(), glasses.footer().as_str()), (view, "Turn again to go back"));
        // A press does what it always did, and the hint is gone.
        glasses.press();
        assert_ne!(glasses.footer(), "Turn again to go back");
    }
}

#[test]
fn the_hint_comes_before_what_the_phone_says() {
    let mut glasses = page(View::Notices);
    spin(&mut glasses, 9);
    update_feed(FIELD_STATUS, b"Can't reach the desktop.");
    glasses.rest(500);
    assert_eq!(glasses.footer(), "Can't reach the desktop.");
    glasses.up();
    assert_eq!(glasses.footer(), "Turn again to go back");
    glasses.rest(2_000);
    assert_eq!(glasses.footer(), "Can't reach the desktop.");
}

#[test]
fn a_quick_turn_down_the_to_dos_at_home_stops_at_the_last_and_a_new_one_opens_more() {
    let mut glasses = Glasses::new();
    rows(FIELD_TODO, 1, &["a\x1f", "b\x1f"]);
    glasses.app.on_enter(&glasses.sys);
    let quick = |glasses: &mut Glasses| {
        for _ in 0..40 {
            glasses.rest(60);
            glasses.input(AppInput::CrownRotate(1));
        }
    };
    quick(&mut glasses);
    assert_eq!(glasses.app.view(), View::Glance);
    // The brackets stay on the last one: a press would tick that one off.
    let choosable = focus::focus(board(), &glasses.sys, focus::Ticked::None).choosable();
    assert_eq!(glasses.app.tick_off.chosen(&choosable), choosable.last().copied());
    assert_ne!(glasses.footer(), "Turn again to go back");
    glasses.down();
    assert_eq!(glasses.app.view(), View::Menu);

    // With no to-dos: the turn that woke the display does not run on into it either.
    rows(FIELD_TODO, 2, &[]);
    glasses.app.on_enter(&glasses.sys);
    quick(&mut glasses);
    assert_eq!(glasses.app.view(), View::Glance);
    glasses.down();
    assert_eq!(glasses.app.view(), View::Menu);
}

#[test]
fn the_agents_page_is_not_opened_where_there_are_no_agents_to_show() {
    let mut glasses = Glasses::new();
    with_agents(&mut glasses);
    assert_eq!(glasses.app.view(), View::Agents);
    glasses.sys.agents = false;
    for (view, shown) in [
        (DashboardView::Agents, View::Glance),
        (DashboardView::Todos, View::Todos),
        (DashboardView::Live, View::Live),
        (DashboardView::Day, View::Meetings),
        (DashboardView::Ask, View::Ask),
        (DashboardView::Translate, View::Translate),
    ] {
        glasses.sys.launch_view = Some(view);
        glasses.app.on_enter(&glasses.sys);
        assert_eq!(glasses.app.view(), shown);
    }
}

#[test]
fn the_phone_says_whether_there_are_agents_to_show() {
    let _glasses = Glasses::new();
    assert_eq!(board().has_agents(), None, "not told since the start");
    for (said, taken) in [(&b"1"[..], Some(true)), (b"", Some(true)), (b"yes", Some(true)), (b"0", Some(false)), (b"1", Some(true))] {
        update_feed(FIELD_HAS_AGENTS, said);
        assert_eq!(board().has_agents(), taken, "{said:?}");
    }
}

#[test]
fn a_timer_that_ends_with_the_glasses_folded_is_said_as_they_are_opened() {
    let _glasses = Glasses::new();
    let say = |words: &str| Some(TimerOver::Say(words.try_into().unwrap()));
    uptime(1_000);
    update_feed(FIELD_TIMERS, b"100\x1f110 tea\x1f120 rice\x1f130");
    uptime(11_000);
    assert_eq!((timer_over(false), timer_over(false)), (Some(TimerOver::Held), None));
    // Opened: said, once. The others still run.
    assert_eq!((timer_over(true), timer_over(true)), (say("tea"), None));
    // Two of them, one with no name: said together.
    uptime(31_000);
    assert_eq!((timer_over(false), timer_over(false), timer_over(false)), (Some(TimerOver::Held), Some(TimerOver::Held), None));
    assert_eq!((timer_over(true), timer_over(true)), (say("rice"), None));
    // After half an hour nobody is told any more.
    update_feed(FIELD_TIMERS, b"100\x1f101 egg");
    uptime(32_000);
    assert_eq!(timer_over(false), Some(TimerOver::Held));
    uptime(32_000 + TIMER_HELD_MS + 1);
    assert_eq!(timer_over(true), None);
}

#[test]
fn timers_saved_before_a_restart_run_on() {
    let glasses = Glasses::new();
    uptime(500_000);
    update_feed(FIELD_TIMERS, b"100\x1f160 tea\x1f700 bread");
    let saved: std::vec::Vec<_> = board().timers_to_save().collect();
    assert_eq!(saved, [(560_000, 160), (1_100_000, 700)]);
    // The glasses start again: twenty seconds later by the calendar, their own clock at 5 s.
    reset();
    uptime(5_000);
    let moved = |(ends, number): SavedTimer| (ends.wrapping_sub(500_000 + 20_000 - 5_000), number);
    restore_timers(saved.iter().copied().map(moved));
    assert_eq!(glasses.screen().timer, "TIMER 0:40 +1");
    // The phone names them again: their words are back, and neither is there twice.
    update_feed(FIELD_TIMERS, b"121\x1f160 tea\x1f700 bread");
    assert_eq!((glasses.screen().timer.as_str(), board().timer(5_000)), ("TIMER 0:39 +1", Some((39, "tea", 2))));
    restore_timers(saved.iter().copied().map(moved));
    assert_eq!(board().timers_to_save().count(), 2);
    // One that ended while the glasses were off is over at once.
    reset();
    uptime(5_000);
    restore_timers([(5_000u32.wrapping_sub(60_000), 160)].into_iter());
    assert_eq!(timer_rings().as_deref(), Some(""));
}

#[test]
fn a_time_that_is_not_known_is_shown_as_such() {
    let mut glasses = Glasses::new();
    let shown = |glasses: &Glasses| {
        let focus = focus::focus(board(), &glasses.sys, focus::Ticked::None);
        (focus.clock.to_string(), focus.date.to_string())
    };
    assert_eq!(shown(&glasses).0, "3:04");
    let sys = &mut glasses.sys;
    (sys.clock_known, sys.month, sys.day, sys.weekday, sys.hour, sys.minute) = (false, 0, 0, 0, 0, 0);
    assert_eq!(shown(&glasses), ("--:--".into(), "".into()));
    let home = home::home(board(), &glasses.sys);
    assert_eq!((home.clock.as_str(), home.half, home.date.as_str()), ("--:--", "", ""));
    assert!(glasses.screen().header.starts_with("--:--"));
    // A notification that came before the time was known has the age the glasses have run since.
    uptime(60_000);
    notified("Teams", "Sam", "hello", NO_TIME);
    uptime(60_000 + 5 * 60_000);
    assert_eq!((board().notices()[0].age_min(0), board().notices()[0].age_min(777)), (5, 5));
}

#[test]
fn the_next_alarm_is_a_bell_and_a_missed_one_a_line() {
    let mut glasses = Glasses::new();
    let mark = |glasses: &Glasses| {
        let focus = focus::focus(board(), &glasses.sys, focus::Ticked::None);
        let mut hasher = StateHasher::new();
        focus.mark(&mut hasher);
        (focus, hasher.finish())
    };
    let (focus, plain) = mark(&glasses);
    assert!(focus.chips.is_empty() && focus.live.is_empty());
    glasses.sys.alarm_next = Some(420);
    let (focus, next) = mark(&glasses);
    assert_eq!((focus.chips[0].icon, focus.chips[0].words.as_str()), (io_local_ui::stroke::Glyph::Bell, "7:00"));
    glasses.sys.alarm_missed = Some(1260);
    let (focus, missed) = mark(&glasses);
    assert_eq!((focus.live[0].words.as_str(), focus.live[0].peak), ("Missed 9:00", true));
    assert!(plain != next && next != missed);
    // With every other sign there too, there is still room.
    (glasses.sys.battery_left_pct, glasses.sys.ble_connected) = (5, false);
    update_feed(FIELD_PAUSE, b"920");
    assert_eq!(mark(&glasses).0.chips.len(), 4);
}

#[test]
fn what_the_phone_said_long_ago_has_a_quiet_mark_and_what_it_still_vouches_for_has_none() {
    const MIN: u32 = 60_000;
    let mut glasses = Glasses::new();
    uptime(0);
    let feed = || {
        update_feed(FIELD_WEATHER, "54\u{b0}F Partly Cloudy".as_bytes());
        update_feed(FIELD_AGENDA, b"990 1020 - Walk-through\n1100 1130 - Late call");
        rows(FIELD_TODO, 1, &["Send the drawing\x1f", "Book the van\x1f"]);
        rows(FIELD_AGENT, 1, &["working\x1fAtlas"]);
    };
    feed();
    let stale = |glasses: &Glasses| focus::focus(board(), &glasses.sys, focus::Ticked::None).stale;
    glasses.tick(0.5);
    let fresh = hash(&glasses.app);
    assert_eq!(stale(&glasses), focus::Stale::default());

    // An older Lens says nothing of ages: the time things came counts.
    uptime(59 * MIN);
    glasses.tick(0.5);
    assert_eq!((stale(&glasses), hash(&glasses.app)), (focus::Stale::default(), fresh));
    uptime(60 * MIN);
    glasses.tick(0.5);
    // The event in the middle, and the first of the to-dos, not of the events among the rows.
    let at = focus::focus(board(), &glasses.sys, focus::Ticked::None).rows.iter().position(|row| row.kind != focus::RowKind::Event).unwrap();
    assert_eq!(stale(&glasses), focus::Stale { sky: false, focus: true, agent: false, rows: 1 << at });
    assert_ne!(hash(&glasses.app), fresh, "the mark is drawn when its time comes, with nothing new from the phone");
    uptime(90 * MIN);
    assert!(stale(&glasses).sky);

    // The phone says that all of it is still so: nothing changed, and the marks go.
    let revision = board().revision();
    update_feed(FIELD_FRESH, b"3 0 0 0 0");
    glasses.tick(0.5);
    assert_eq!((stale(&glasses), hash(&glasses.app), board().revision()), (focus::Stale::default(), fresh, revision));
    // It counts on from the age the phone gave.
    uptime(176 * MIN);
    assert!(!stale(&glasses).sky);
    uptime(177 * MIN);
    assert!(stale(&glasses).sky);
    // From then on a field that only arrives again is no proof: the relay may hold old weather.
    feed();
    assert!(stale(&glasses).sky && stale(&glasses).focus);
    // `-` says nothing about a part, and what makes no sense changes nothing.
    update_feed(FIELD_FRESH, b"- 0 x 0");
    assert!(stale(&glasses).sky && !stale(&glasses).focus && stale(&glasses).rows != 0);
}

#[test]
fn a_page_of_old_things_says_how_old_they_are() {
    let mut glasses = Glasses::new();
    rows(FIELD_TODO, 1, &["Send the drawing\x1f"]);
    rows(FIELD_AGENT, 1, &["working\x1fAtlas"]);
    update_feed(FIELD_FRESH, b"0 0 0 0 0");
    glasses.open(2);
    assert_eq!(glasses.screen().header.as_str(), "TO-DOS - 1");
    update_feed(FIELD_FRESH, b"0 0 125 34 0");
    assert_eq!(glasses.screen().header.as_str(), "TO-DOS - 1 - 2 h old");
    glasses.sys.launch_view = Some(DashboardView::Agents);
    glasses.app.on_enter(&glasses.sys);
    assert_eq!(glasses.screen().header.as_str(), "AGENTS - 1 - 30 min old");
}

#[test]
fn a_route_goes_on_while_the_wearer_is_back_on_the_dashboard_and_its_turns_come_as_banners() {
    let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    reset();
    let nav = |near: &str, words: &str| std::format!("670 ft\x1f{words}\x1f2.7 mi\x1f\x1fto Costco\x1fleft\x1f\x1fd{near}");
    let come = |near: &str, words: &str| update_for_banner(FIELD_NAV, 0, 0, 0, nav(near, words).as_bytes());
    assert_eq!(come("", "Turn left"), None);
    let mut app = DashboardApp::new();
    let sys = SystemSnapshot { ble_connected: true, ..SystemSnapshot::default() };
    assert!(app.drives() && app.stays_awake());
    // Held once it is the dashboard; held again there it is what it always was.
    assert_eq!(app.hold_use(), HoldUse::FirstScreen);
    assert!(app.held() && !app.held());
    assert_eq!(app.hold_use(), HoldUse::Sleep);
    assert!(!app.drives() && !app.stays_awake() && !app.go_home(&sys, &mut ShellCmdQueue::new()));
    assert!(!board().nav().is_empty(), "the route goes on");
    // A banner for each turn that comes near, once.
    let banner = come("\x1f1", "Turn left").unwrap();
    assert_eq!((banner.title, banner.words.as_str()), ("670 ft", "Turn left"));
    assert_eq!(come("\x1f1", "Turn left"), None);
    assert_eq!(come("", "Turn right"), None);
    assert!(come("\x1f1", "Turn right").is_some() && !app.drives());
    // The route over, and another begun: that one is in front again.
    assert_eq!(update_for_banner(FIELD_NAV, 0, 0, 0, b""), None);
    assert_eq!(come("", "Turn left"), None);
    assert!(app.drives());
    // Two turns of the crown back are the way back too, and turns on are not.
    let mut turn = |step: i16, at: u32| {
        let sys = SystemSnapshot { now_ms: at, ble_connected: true, ..SystemSnapshot::default() };
        app.on_input(AppInput::CrownRotate(step), &sys, &mut DefaultAnimBank::new(), &mut ShellCmdQueue::new());
        app.drives()
    };
    assert!(turn(-1, 5_000));
    assert!(!turn(-1, 5_600));
    reset();
}
