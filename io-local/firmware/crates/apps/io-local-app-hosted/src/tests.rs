use super::*;
use io_local_protocol::hosted::{FrameWriter, frame_part};

struct Rig {
    host: HostedAppHost,
    sys: SystemSnapshot,
    anim: DefaultAnimBank,
    sent: std::vec::Vec<HostedReply>,
    closed: bool,
}

impl Rig {
    fn new() -> Self {
        let sys = SystemSnapshot { ble_connected: true, ..Default::default() };
        let mut host = HostedAppHost::new();
        host.on_enter(&sys);
        Self { host, sys, anim: DefaultAnimBank::new(), sent: vec![], closed: false }
    }

    fn take(&mut self, cmds: ShellCmdQueue) {
        for cmd in cmds {
            match cmd {
                ShellCmd::SendHosted(reply) => self.sent.push(reply),
                ShellCmd::CloseApp => self.closed = true,
                other => panic!("{other:?}"),
            }
        }
    }

    fn input(&mut self, input: AppInput) {
        let mut cmds = ShellCmdQueue::new();
        self.host.on_input(input, &self.sys, &mut self.anim, &mut cmds);
        self.take(cmds);
    }

    fn say(&mut self, message: HostedMessage) {
        let mut cmds = ShellCmdQueue::new();
        self.host.on_protocol(&AppPayload::Hosted(message), &self.sys, &mut cmds);
        self.take(cmds);
    }

    fn wait(&mut self, ms: u32) {
        for _ in 0..ms / 10 {
            let mut cmds = ShellCmdQueue::new();
            self.host.tick(0.010, &self.sys, &mut self.anim, &mut cmds);
            self.take(cmds);
        }
    }

    fn offer(&mut self, ids: &[u16]) {
        let apps = ids.iter().map(|id| HostedApp { id: *id, icon: 0, name: "App".try_into().unwrap() }).collect();
        self.say(HostedMessage::Catalog(apps));
    }

    fn send(&mut self, session: u8, rev: u16, frame: &[u8]) {
        for index in 0.. {
            let Some(part) = frame_part(frame, session, rev, index) else { break };
            self.say(part);
        }
    }

    /// An app open and drawing.
    fn running() -> Self {
        let mut rig = Self::new();
        rig.offer(&[7]);
        rig.input(AppInput::CrownPress);
        rig.send(1, 1, &screen(1));
        rig.wait(10);
        rig.sent.clear();
        rig
    }

    fn hash(&self) -> u64 {
        let mut h = StateHasher::new();
        self.host.state_hash(&mut h);
        h.finish()
    }

    fn shown(&self) -> u16 {
        self.host.open_session().unwrap().1
    }
}

/// A screen of `dots` dots.
fn screen(dots: usize) -> std::vec::Vec<u8> {
    let mut buf = [0u8; 4096];
    let mut w = FrameWriter::new(&mut buf).unwrap();
    (0..dots).for_each(|_| w.push(Op::Dot { cx: 9, cy: 9, r: 2, tone: Tone::Peak }).unwrap());
    let n = w.finish();
    buf[..n].to_vec()
}

/// A screen that takes several parts.
fn long_screen() -> std::vec::Vec<u8> {
    let mut buf = [0u8; 4096];
    let mut w = FrameWriter::new(&mut buf).unwrap();
    for _ in 0..2 {
        w.push(Op::Bitmap { x: 0, y: 0, w: 64, h: 64, bits: 1, tone: Tone::Peak, data: &[0xFF; 512] }).unwrap();
    }
    let n = w.finish();
    buf[..n].to_vec()
}

fn status(shown: u16, gap_ms: u16, note: StatusNote) -> HostedReply {
    HostedReply::Status { session: 1, shown, gap_ms, note }
}

#[test]
fn the_list_opens_the_app_chosen_and_an_empty_list_opens_nothing() {
    let mut rig = Rig::new();
    rig.input(AppInput::CrownPress);
    assert!(rig.sent.is_empty());
    rig.offer(&[7, 8, 9]);
    rig.input(AppInput::CrownRotate(1));
    rig.input(AppInput::CrownRotate(5));
    assert_eq!(rig.host.selected(), 2);
    // A new list keeps the same app chosen, wherever it is now.
    rig.offer(&[9, 7]);
    assert_eq!(rig.host.selected(), 0);
    rig.input(AppInput::TempleTap);
    assert_eq!(rig.sent, [HostedReply::Open { id: 9, session: 1 }]);
    assert!(rig.host.frame().is_none());
}

#[test]
fn a_screen_is_shown_whole_or_not_at_all() {
    let mut rig = Rig::running();
    let before = rig.hash();
    let long = long_screen();
    assert!(long.len() > 2 * FRAME_PART_BYTES);
    rig.wait(200);
    rig.say(frame_part(&long, 1, 2, 0).unwrap());
    rig.say(frame_part(&long, 1, 2, 1).unwrap());
    rig.wait(200);
    assert_eq!((rig.shown(), rig.hash()), (1, before), "two parts of three change nothing");
    assert!(rig.sent.is_empty());
    rig.say(frame_part(&long, 1, 2, 2).unwrap());
    rig.wait(10);
    assert_eq!(rig.host.frame().unwrap(), long);
    assert_ne!(rig.hash(), before);
    assert_eq!(rig.sent, [status(2, GAP_FULL_MS, StatusNote::Fine)]);
}

#[test]
fn a_lost_part_is_asked_for_again_and_a_bad_screen_is_refused() {
    let mut rig = Rig::running();
    let long = long_screen();
    rig.say(frame_part(&long, 1, 2, 0).unwrap());
    rig.say(frame_part(&long, 1, 2, 2).unwrap());
    rig.wait(10);
    assert_eq!(rig.sent, [status(1, GAP_FULL_MS, StatusNote::Resend)]);
    // Parts of two screens never mix.
    rig.say(frame_part(&long, 1, 3, 0).unwrap());
    rig.say(frame_part(&long, 1, 4, 1).unwrap());
    rig.wait(10);
    assert_eq!(rig.sent.len(), 2);

    rig.send(1, 5, &[1, 99]);
    rig.wait(200);
    assert_eq!(rig.sent[2], status(1, GAP_FULL_MS, StatusNote::Refused));
    assert_eq!(rig.host.frame().unwrap(), screen(1), "the last good screen stays");
}

#[test]
fn at_most_ten_screens_a_second_two_while_motion_is_reduced_and_the_newest_wins() {
    for (motion, gap) in [(MotionPolicy::Full, GAP_FULL_MS), (MotionPolicy::Reduced, GAP_REDUCED_MS)] {
        let mut rig = Rig::running();
        rig.sys.motion = motion;
        rig.wait(600);
        rig.sent.clear();
        // A phone that pays no heed to the pace: a screen every 10 ms for two seconds.
        for rev in 0..200u16 {
            rig.send(1, 100 + rev, &screen(1 + rev as usize % 5));
            rig.wait(10);
        }
        let shown = rig.sent.len() as u32;
        assert!((1800 / gap as u32..=2000 / gap as u32 + 1).contains(&shown), "{shown} screens at {gap} ms");
        assert!(rig.sent.iter().all(|r| matches!(r, HostedReply::Status { gap_ms, note: StatusNote::Fine, .. } if *gap_ms == gap)));
        rig.wait(gap as u32);
        assert_eq!(rig.shown(), 299);
    }
}

#[test]
fn a_waiting_screen_has_the_next_look_in_when_its_turn_comes() {
    let mut rig = Rig::running();
    rig.wait(30);
    assert_eq!(rig.host.look_in_ms(), Some(LOOK_IN_MS));
    rig.send(1, 2, &screen(2));
    let next = rig.host.look_in_ms().unwrap();
    assert!((60..=70).contains(&next), "{next}");
    rig.host.on_exit();
    assert_eq!(rig.host.look_in_ms(), None);
}

#[test]
fn nothing_is_drawn_again_while_no_new_screen_comes() {
    let mut rig = Rig::running();
    let before = rig.hash();
    for _ in 0..20 {
        rig.say(HostedMessage::Keepalive { session: 1 });
        rig.wait(1000);
        rig.input(AppInput::CrownRotate(1));
        assert_eq!(rig.hash(), before);
    }
    assert!(!rig.host.capabilities().continuous_render && !rig.host.stays_awake());
}

#[test]
fn an_app_that_falls_silent_is_closed_and_one_that_says_so_is_kept() {
    let mut rig = Rig::running();
    for _ in 0..4 {
        rig.wait(9_000);
        rig.say(HostedMessage::Keepalive { session: 1 });
    }
    assert!(!rig.closed);
    // Asked every three seconds of silence, and an answer is not answered back.
    assert!(rig.sent.iter().all(|r| *r == status(1, GAP_FULL_MS, StatusNote::Asking)));
    assert!((8..=12).contains(&rig.sent.len()), "{}", rig.sent.len());
    // Signs of life for another opening do not count.
    rig.wait(6_000);
    rig.say(HostedMessage::Keepalive { session: 2 });
    rig.wait(3_900);
    assert!(!rig.closed);
    rig.wait(200);
    assert!(rig.closed);
    assert!(rig.host.open_session().is_none());

    // One that never draws is given up sooner.
    let mut rig = Rig::new();
    rig.offer(&[7]);
    rig.input(AppInput::CrownPress);
    rig.wait(7_900);
    assert!(!rig.closed);
    rig.wait(200);
    assert!(rig.closed);
}

#[test]
fn what_is_for_an_opening_that_is_over_is_ignored() {
    let mut rig = Rig::running();
    rig.host.on_exit();
    rig.host.on_enter(&rig.sys);
    rig.send(1, 9, &screen(3));
    rig.say(HostedMessage::Close { session: 1 });
    rig.wait(500);
    assert!(rig.host.open_session().is_none() && !rig.closed && rig.sent.is_empty());
    rig.input(AppInput::CrownPress);
    assert_eq!(rig.sent, [HostedReply::Open { id: 7, session: 2 }]);
    rig.send(1, 9, &screen(3));
    rig.wait(500);
    assert!(rig.host.frame().is_none(), "a screen of the opening before");
    rig.say(HostedMessage::Close { session: 2 });
    assert!(rig.closed);
}

#[test]
fn an_app_is_given_turns_and_presses_and_nothing_else() {
    let mut rig = Rig::running();
    rig.input(AppInput::CrownRotate(-3));
    rig.input(AppInput::CrownPress);
    rig.input(AppInput::TempleTap);
    rig.input(AppInput::NodConfirm);
    rig.input(AppInput::GlanceUp);
    rig.input(AppInput::ImuMotion { yaw_deg: 9.0, pitch_deg: 0.0, roll_deg: 0.0, yaw_rate_dps: 0.0, pitch_rate_dps: 0.0, dt_s: 0.02 });
    let input = |input| HostedReply::Input { session: 1, input };
    assert_eq!(rig.sent, [input(HostedInput::Turn(-3)), input(HostedInput::Press), input(HostedInput::Press)]);
    // While it is still opening the wearer is not talking to it yet.
    let mut rig = Rig::new();
    rig.offer(&[7]);
    rig.input(AppInput::CrownPress);
    rig.input(AppInput::CrownPress);
    rig.input(AppInput::CrownRotate(2));
    assert_eq!(rig.sent.len(), 1);
}

#[test]
fn an_app_is_told_only_of_the_movements_it_asked_for_and_only_while_it_is_open() {
    let input = |input| HostedReply::Input { session: 1, input };
    let both = |rig: &mut Rig| {
        rig.sent.clear();
        rig.input(AppInput::NodConfirm);
        rig.input(AppInput::GlanceUp);
        rig.sent.clone()
    };
    let mut rig = Rig::running();
    assert_eq!((rig.host.motion_events(), rig.host.capabilities().allow_nod_confirm), (0, false));
    // For another opening: not taken, and not answered.
    rig.say(HostedMessage::Motion { session: 2, events: 3, rate: 0 });
    assert_eq!((rig.host.motion_events(), rig.sent.len()), (0, 0));
    rig.say(HostedMessage::Motion { session: 1, events: hosted::NODS, rate: 0 });
    assert_eq!(rig.sent, [HostedReply::Motion { session: 1, events: hosted::NODS, rate: 0 }]);
    assert!(rig.host.capabilities().allow_nod_confirm);
    assert_eq!(both(&mut rig), [input(HostedInput::Nod)]);
    // What these glasses do not know is left out of the answer.
    rig.say(HostedMessage::Motion { session: 1, events: 0xF0 | hosted::GLANCES_UP, rate: 0 });
    assert_eq!(rig.sent.last(), Some(&HostedReply::Motion { session: 1, events: hosted::GLANCES_UP, rate: 0 }));
    assert!(!rig.host.capabilities().allow_nod_confirm);
    assert_eq!(both(&mut rig), [input(HostedInput::GlanceUp)]);
    rig.say(HostedMessage::Motion { session: 1, events: 0, rate: 0 });
    assert_eq!(both(&mut rig), []);

    // Closed or left: the next one has to ask for itself.
    rig.say(HostedMessage::Motion { session: 1, events: 3, rate: 0 });
    rig.host.on_exit();
    assert_eq!((rig.host.motion_events(), both(&mut rig).len()), (0, 0));
    rig.input(AppInput::CrownPress);
    rig.say(HostedMessage::Motion { session: 2, events: 3, rate: 0 });
    // Asked before its first screen: from when that is up.
    assert_eq!((rig.host.motion_events(), both(&mut rig).len()), (0, 0));
    rig.send(2, 1, &screen(1));
    rig.wait(10);
    assert_eq!((rig.host.motion_events(), both(&mut rig).len()), (3, 2));
    rig.say(HostedMessage::Close { session: 2 });
    assert_eq!(rig.host.motion_events(), 0);
}

#[test]
fn raw_samples_are_wanted_at_a_known_rate_for_the_open_app_alone() {
    let mut rig = Rig::running();
    for (asked, given) in [(0, 0), (10, 10), (25, 25), (50, 50), (51, 0), (200, 0)] {
        rig.say(HostedMessage::Motion { session: 1, events: 0, rate: asked });
        assert_eq!(rig.host.motion(), [1, 0, given, 0]);
        assert_eq!(rig.sent.last(), Some(&HostedReply::Motion { session: 1, events: 0, rate: given }));
    }
    rig.say(HostedMessage::Motion { session: 1, events: 1, rate: 50 });
    assert_eq!(rig.host.motion(), [1, 1, 50, 0]);
    rig.host.on_exit();
    assert_eq!(rig.host.motion(), [0; 4]);
    rig.input(AppInput::CrownPress);
    rig.send(2, 1, &screen(1));
    rig.wait(10);
    assert_eq!(rig.host.motion(), [2, 0, 0, 0], "the next one had not asked");
}

#[test]
fn session_numbers_never_come_to_nought() {
    let mut rig = Rig::new();
    rig.offer(&[7]);
    for _ in 0..300 {
        rig.input(AppInput::CrownPress);
        assert_ne!(rig.host.open_session().unwrap().0, 0);
        rig.host.on_exit();
    }
}

#[test]
fn turning_past_either_end_of_the_list_stays_on_the_list() {
    let mut rig = Rig::new();
    rig.offer(&[1, 2, 3]);
    for (step, end) in [(-1, 0), (1, 2)] {
        for gap in [0, 60, 500, 2_500] {
            for _ in 0..12 {
                rig.input(AppInput::CrownRotate(step));
                rig.wait(gap);
            }
            assert_eq!(rig.host.selected(), end);
            assert!(!rig.closed && rig.host.phase == Phase::List && rig.sent.is_empty());
        }
    }
}
