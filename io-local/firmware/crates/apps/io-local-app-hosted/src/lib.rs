#![cfg_attr(not(test), no_std)]
//! Hosted apps (`AppId::Hosted`): apps whose code runs on the phone, inside Lens. The glasses
//! list the ones the phone offers, open one, draw the screens it sends and say what the wearer
//! did. No code from the phone ever runs here; a screen is a checked list of drawing commands
//! ([`io_local_protocol::hosted`]).
//!
//! The glasses stay in charge:
//! - an app is given turns of the crown and single presses, and nods or glances up if it asked
//!   (Lens lets it ask only when its owner allowed that). Nothing else exists to give it: double
//!   press, long press and shake never leave the shell;
//! - banners are drawn over an app by the shell, as over any other;
//! - an app that says nothing for [`SILENCE_S`] is closed, and the display's own idle time-out
//!   runs as ever, so a forgotten app cannot hold the display on;
//! - screens come at most every [`GAP_FULL_MS`], or [`GAP_REDUCED_MS`] while motion is reduced
//!   (the setting, walking, or a low battery). One that comes sooner waits, and a newer one
//!   takes its place. Nothing is drawn again unless a new screen has come.

use heapless::Vec;
use io_local_anim::DefaultAnimBank;
use io_local_app_sdk::{
    AppCapabilities, AppId, AppInput, IoLocalApp, ShellCmd, ShellCmdQueue, SystemSnapshot,
};
use io_local_protocol::AppPayload;
use io_local_protocol::hosted::{
    self, Align, FRAME_PART_BYTES, HostedApp, HostedInput, HostedMessage, HostedReply, MAX_APPS,
    MAX_FRAME_BYTES, Op, Ops, StatusNote, Tone,
};
use io_local_protocol::hosted_motion::RATES;
use io_local_ui::motion::MotionPolicy;
use io_local_ui::stroke::{draw_numerals, numeral_stroke};
use io_local_ui::{
    HitTable, MenuIcon, RectF, RenderBackend, StateHasher, StereoPainter, TextAlign, VIEWPORT_CX,
    VIEWPORT_H, VIEWPORT_W, draw_menu_icon, draw_round_brackets, luma,
};

/// The least time between two screens: 10 a second, or 2 while motion is reduced.
pub const GAP_FULL_MS: u16 = 100;
pub const GAP_REDUCED_MS: u16 = 500;
/// An open app that has sent no screen and no sign of life for this long is closed.
pub const SILENCE_S: f32 = 10.0;
/// An open app is asked for a sign of life when this long has passed without one, and again
/// each time as much has.
pub const ASK_S: f32 = 3.0;
/// How long the phone may take to bring up an app's first screen.
pub const OPENING_S: f32 = 8.0;
/// How often an open app is looked in on when nothing happens.
const LOOK_IN_MS: u32 = 250;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    List,
    /// Chosen; its first screen has not come.
    Opening,
    Running,
}

/// A whole screen that has come and waits for its turn, or parts of one still coming.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Coming {
    Nothing,
    /// Parts so far, of which revision, and the length of the whole.
    Parts { got: u8, rev: u16, total: u16 },
    Whole { rev: u16, total: u16 },
}

#[derive(Debug, Clone)]
pub struct HostedAppHost {
    apps: Vec<HostedApp, MAX_APPS>,
    selected: u8,
    phase: Phase,
    session: u8,
    /// Two screens' worth: one is on the display, the other takes the next one's parts.
    frames: [[u8; MAX_FRAME_BYTES]; 2],
    front: u8,
    shown_len: u16,
    shown_rev: u16,
    coming: Coming,
    since_shown_s: f32,
    silent_s: f32,
    /// How often it has been asked since it last said anything.
    asked: u8,
    gap_ms: u16,
    /// The phone is owed an answer.
    owes: Option<StatusNote>,
    connected: bool,
    /// The movements of the head the open app asked to be told of ([`hosted::NODS`] and so on).
    events: u8,
    /// Raw samples a second it asked for: one of `hosted_motion::RATES`, or 0.
    rate: u8,
}

impl Default for HostedAppHost {
    fn default() -> Self {
        Self::new()
    }
}

impl HostedAppHost {
    pub const fn new() -> Self {
        Self {
            apps: Vec::new(),
            selected: 0,
            phase: Phase::List,
            session: 0,
            frames: [[0; MAX_FRAME_BYTES]; 2],
            front: 0,
            shown_len: 0,
            shown_rev: 0,
            coming: Coming::Nothing,
            since_shown_s: 0.0,
            silent_s: 0.0,
            asked: 0,
            gap_ms: GAP_FULL_MS,
            owes: None,
            connected: false,
            events: 0,
            rate: 0,
        }
    }

    /// The names on offer, and the one chosen in the list.
    pub fn offered(&self) -> impl Iterator<Item = &str> {
        self.apps.iter().map(|app| app.name.as_str())
    }

    pub const fn selected(&self) -> usize {
        self.selected as usize
    }

    /// The display list being shown, if an app is open and has drawn.
    pub fn frame(&self) -> Option<&[u8]> {
        (self.phase == Phase::Running).then(|| &self.frames[self.front as usize][..self.shown_len as usize])
    }

    /// The open app's session and the revision on the display.
    pub fn open_session(&self) -> Option<(u8, u16)> {
        (self.phase != Phase::List).then_some((self.session, self.shown_rev))
    }

    /// How soon this app must be ticked again, if sooner than the display needs anything.
    pub fn look_in_ms(&self) -> Option<u32> {
        match (self.phase, self.coming) {
            (Phase::List, _) => None,
            // A screen is waiting for its turn.
            (_, Coming::Whole { .. }) => {
                let since = (self.since_shown_s * 1000.0) as u32;
                Some((self.gap_ms as u32).saturating_sub(since).clamp(5, LOOK_IN_MS))
            }
            _ => Some(LOOK_IN_MS),
        }
    }

    /// The movements of the head to look out for while this is in front.
    pub fn motion_events(&self) -> u8 {
        self.motion()[1]
    }

    /// `session, events, raw samples a second, 0`: what is wanted while this is in front.
    pub fn motion(&self) -> [u8; 4] {
        if self.phase == Phase::Running { [self.session, self.events, self.rate, 0] } else { [0; 4] }
    }

    fn to_list(&mut self) {
        (self.events, self.rate) = (0, 0);
        self.phase = Phase::List;
        self.coming = Coming::Nothing;
        self.shown_len = 0;
        self.shown_rev = 0;
        self.owes = None;
    }

    fn open(&mut self, cmds: &mut ShellCmdQueue) {
        let Some(app) = self.apps.get(self.selected as usize) else { return };
        self.session = if self.session == u8::MAX { 1 } else { self.session + 1 };
        let reply = HostedReply::Open { id: app.id, session: self.session };
        self.to_list();
        self.phase = Phase::Opening;
        self.heard();
        // The first screen is shown as soon as it is here.
        self.since_shown_s = 1.0;
        let _ = cmds.push(ShellCmd::SendHosted(reply));
    }

    fn heard(&mut self) {
        self.silent_s = 0.0;
        self.asked = 0;
    }

    fn part(&mut self, rev: u16, index: u8, count: u8, total: u16, data: &[u8]) {
        self.heard();
        // Parts come in order. One that does not follow the last means some were lost.
        let follows = match self.coming {
            _ if index == 0 => true,
            Coming::Parts { got, rev: r, total: t } => got == index && r == rev && t == total,
            _ => false,
        };
        if !follows {
            self.coming = Coming::Nothing;
            self.owes = Some(StatusNote::Resend);
            return;
        }
        let at = index as usize * FRAME_PART_BYTES;
        let back = &mut self.frames[1 - self.front as usize];
        let Some(room) = back.get_mut(at..at + data.len()) else { return };
        room.copy_from_slice(data);
        self.coming = if index + 1 < count {
            Coming::Parts { got: index + 1, rev, total }
        } else if hosted::check_frame(&back[..total as usize]).is_ok() {
            Coming::Whole { rev, total }
        } else {
            self.owes = Some(StatusNote::Refused);
            Coming::Nothing
        };
    }

    /// Put the waiting screen on the display if its turn has come.
    fn turn_page(&mut self) {
        if let Coming::Whole { rev, total } = self.coming
            && self.since_shown_s * 1000.0 >= self.gap_ms as f32
        {
            self.front = 1 - self.front;
            (self.shown_rev, self.shown_len) = (rev, total);
            self.coming = Coming::Nothing;
            self.since_shown_s = 0.0;
            self.phase = Phase::Running;
            self.owes = Some(StatusNote::Fine);
        }
    }

    fn render_list<B: RenderBackend>(&self, p: &mut StereoPainter<'_, B>) {
        let centre = TextAlign::Center;
        if self.apps.is_empty() {
            draw_menu_icon(p, MenuIcon::Apps, VIEWPORT_CX, 62.0, 48.0, 2.4, luma::TEXT, 255);
            let (title, line) = if self.connected {
                ("No apps yet", "Add one in Lens: Glasses, Apps")
            } else {
                ("Phone not connected", "Apps run on the phone, in Lens")
            };
            p.draw_text(title, VIEWPORT_CX, 122.0, 22, luma::BRIGHT, 255, centre);
            p.draw_text(line, VIEWPORT_CX, 152.0, 16, luma::TEXT, 255, centre);
            p.draw_text("Hold: dashboard", VIEWPORT_CX, 210.0, 16, luma::TEXT, 255, centre);
            return;
        }
        // Three rows in view, the chosen one in the middle while there are more either way.
        let count = self.apps.len();
        let first = (self.selected as usize).saturating_sub(1).min(count.saturating_sub(3));
        for (row, app) in self.apps.iter().enumerate().skip(first).take(3) {
            let y = 38.0 + 58.0 * (row - first) as f32;
            let on = row == self.selected as usize;
            let tone = if on { luma::BRIGHT } else { luma::TEXT };
            draw_menu_icon(p, icon(app.icon), 150.0, y, 32.0, if on { 2.6 } else { 2.2 }, tone, 255);
            p.draw_text(app.name.as_str(), 184.0, y, if on { 22 } else { 19 }, tone, 255, TextAlign::Left);
            if on {
                draw_round_brackets(p, 118.0, y - 25.0, 422.0, y + 25.0, 10.0, 5.0, 2.0, luma::BRIGHT, 255);
            }
        }
        // Which of how many, when not all are in view.
        if count > 3 {
            for row in 0..count {
                let y = 96.0 + (row as f32 - (count - 1) as f32 * 0.5) * 12.0;
                let on = row == self.selected as usize;
                p.fill_circle(450.0, y, if on { 3.5 } else { 2.2 }, if on { luma::BRIGHT } else { luma::DIM }, 255);
            }
        }
        p.draw_text("Press: open  \u{b7}  hold: dashboard", VIEWPORT_CX, 210.0, 16, luma::TEXT, 255, centre);
    }
}

/// The icon with this number on the wire. The numbers never change; one not known here gets
/// the general icon of an app.
pub const fn icon(id: u8) -> MenuIcon {
    const ICONS: [MenuIcon; 23] = [
        MenuIcon::Apps,
        MenuIcon::Dashboard,
        MenuIcon::Todos,
        MenuIcon::Live,
        MenuIcon::Agents,
        MenuIcon::Day,
        MenuIcon::Navigation,
        MenuIcon::Reader,
        MenuIcon::Settings,
        MenuIcon::Brightness,
        MenuIcon::Focus,
        MenuIcon::LookAround,
        MenuIcon::Tap,
        MenuIcon::Wake,
        MenuIcon::Hold,
        MenuIcon::Quiet,
        MenuIcon::Parallax,
        MenuIcon::Debug,
        MenuIcon::About,
        MenuIcon::RollBack,
        MenuIcon::Motion,
        MenuIcon::ChevronLeft,
        MenuIcon::ChevronRight,
    ];
    if (id as usize) < ICONS.len() { ICONS[id as usize] } else { MenuIcon::Apps }
}

const fn tone_luma(tone: Tone) -> u8 {
    match tone {
        Tone::Trace => luma::SUBTLE,
        Tone::Quiet => luma::DIM,
        Tone::Text => luma::TEXT,
        Tone::Peak => luma::BRIGHT,
    }
}

const fn text_align(align: Align) -> TextAlign {
    match align {
        Align::Left => TextAlign::Left,
        Align::Center => TextAlign::Center,
        Align::Right => TextAlign::Right,
    }
}

/// Draw a display list that has passed [`hosted::check_frame`].
pub fn draw_frame<B: RenderBackend>(p: &mut StereoPainter<'_, B>, frame: &[u8]) {
    const RAD: f32 = core::f32::consts::PI / 180.0;
    let rect = |x: i16, y: i16, w: i16, h: i16| RectF::new(x as f32, y as f32, w as f32, h as f32);
    let mut clipped = false;
    for op in Ops::new(frame) {
        match op {
            Op::Text { x, y, size, align, tone, text } => {
                p.draw_text(text, x as f32, y as f32, size, tone_luma(tone), 255, text_align(align));
            }
            Op::Numerals { x, y, height, align, tone, text } => {
                let height = height as f32;
                draw_numerals(p, text, x as f32, y as f32, height, numeral_stroke(height), tone_luma(tone), text_align(align));
            }
            Op::Line { x0, y0, x1, y1, width, tone } => {
                p.stroke_line(x0 as f32, y0 as f32, x1 as f32, y1 as f32, width as f32, true, tone_luma(tone), 255);
            }
            Op::Rect { x, y, w, h, radius, width, tone } => {
                let most = w.min(h) as f32 * 0.5;
                p.stroke_rect(rect(x, y, w, h), (radius as f32).min(most), width as f32, tone_luma(tone), 255);
            }
            Op::Arc { cx, cy, r, start, sweep, width, tone } => {
                let (cx, cy, r, width) = (cx as f32, cy as f32, r as f32, width as f32);
                if sweep.unsigned_abs() >= 360 {
                    p.stroke_circle(cx, cy, r, width, tone_luma(tone), 255);
                } else {
                    p.stroke_arc(cx, cy, r, start as f32 * RAD, sweep as f32 * RAD, width, tone_luma(tone), 255);
                }
            }
            Op::Dot { cx, cy, r, tone } => p.fill_circle(cx as f32, cy as f32, r as f32, tone_luma(tone), 255),
            Op::Icon { cx, cy, size, id, tone } => {
                let size = size as f32;
                draw_menu_icon(p, icon(id), cx as f32, cy as f32, size, size / 20.0, tone_luma(tone), 255);
            }
            Op::Bitmap { x, y, w, h, bits, tone, data } => {
                hosted::bitmap_runs(w, h, bits, data, &mut |px, py, n, level| {
                    let tone = match (bits, level) {
                        (1, _) => tone,
                        (_, 1) => Tone::Quiet,
                        (_, 2) => Tone::Text,
                        _ => Tone::Peak,
                    };
                    p.fill_rect(rect(x + px as i16, y + py as i16, n as i16, 1), 0.0, tone_luma(tone), 255);
                });
            }
            Op::Clip { x, y, w, h } => {
                if clipped {
                    p.pop_clip();
                }
                p.push_clip(rect(x, y, w, h));
                clipped = true;
            }
            Op::Unclip => {
                if clipped {
                    p.pop_clip();
                }
                clipped = false;
            }
            Op::Brackets { x, y, w, h, tone } => {
                let (x, y, w, h) = (x as f32, y as f32, w as f32, h as f32);
                draw_round_brackets(p, x, y, x + w, y + h, 10.0, 5.0, 2.0, tone_luma(tone), 255);
            }
        }
    }
    if clipped {
        p.pop_clip();
    }
}

impl IoLocalApp for HostedAppHost {
    fn id(&self) -> AppId {
        AppId::Hosted
    }

    fn capabilities(&self) -> AppCapabilities {
        AppCapabilities { allow_nod_confirm: self.motion_events() & hosted::NODS != 0, ..Default::default() }
    }

    /// What an app on the phone does with a press cannot be taken back, and opening one tells the
    /// phone to start it. Of two quick presses it is given the first.
    fn press_stays(&self, _sys: &SystemSnapshot) -> bool {
        true
    }

    fn on_enter(&mut self, sys: &SystemSnapshot) {
        self.connected = sys.ble_connected;
        self.to_list();
    }

    fn on_exit(&mut self) {
        // The phone is told by the glasses' status, which names the app now on the display.
        self.to_list();
    }

    fn on_input(
        &mut self,
        input: AppInput,
        _sys: &SystemSnapshot,
        _anim: &mut DefaultAnimBank,
        cmds: &mut ShellCmdQueue,
    ) {
        let input = match input {
            AppInput::CrownRotate(steps) if steps != 0 => HostedInput::Turn(steps.clamp(-100, 100) as i8),
            AppInput::CrownPress | AppInput::TempleTap => HostedInput::Press,
            AppInput::NodConfirm if self.events & hosted::NODS != 0 => HostedInput::Nod,
            AppInput::GlanceUp if self.events & hosted::GLANCES_UP != 0 => HostedInput::GlanceUp,
            _ => return,
        };
        match (self.phase, input) {
            (Phase::List, HostedInput::Turn(steps)) => {
                let last = self.apps.len().saturating_sub(1) as i32;
                self.selected = (self.selected as i32 + steps as i32).clamp(0, last) as u8;
            }
            (Phase::List, HostedInput::Press) => self.open(cmds),
            (Phase::List | Phase::Opening, _) => {}
            (Phase::Running, input) => {
                let _ = cmds.push(ShellCmd::SendHosted(HostedReply::Input { session: self.session, input }));
            }
        }
    }

    fn on_protocol(&mut self, payload: &AppPayload, _sys: &SystemSnapshot, cmds: &mut ShellCmdQueue) {
        let AppPayload::Hosted(message) = payload else { return };
        let mine = |session: &u8| self.phase != Phase::List && *session == self.session;
        match message {
            HostedMessage::Catalog(apps) => {
                // The same app stays chosen wherever it is in the new list.
                let was = self.apps.get(self.selected as usize).map(|app| app.id);
                self.apps.clone_from(apps);
                let at = self.apps.iter().position(|app| Some(app.id) == was);
                self.selected = at.unwrap_or(0) as u8;
            }
            HostedMessage::FramePart { session, rev, index, count, total, data } if mine(session) => {
                self.part(*rev, *index, *count, *total, data);
            }
            HostedMessage::Keepalive { session } if mine(session) => self.heard(),
            HostedMessage::Motion { session, events, rate } if mine(session) => {
                self.heard();
                self.events = events & (hosted::NODS | hosted::GLANCES_UP);
                self.rate = if RATES.contains(rate) { *rate } else { 0 };
                let _ = cmds.push(ShellCmd::SendHosted(HostedReply::Motion { session: *session, events: self.events, rate: self.rate }));
            }
            HostedMessage::Close { session } if mine(session) => {
                self.to_list();
                let _ = cmds.push(ShellCmd::CloseApp);
            }
            // For an opening that is over.
            _ => {}
        }
    }

    fn tick(
        &mut self,
        dt_s: f32,
        sys: &SystemSnapshot,
        _anim: &mut DefaultAnimBank,
        cmds: &mut ShellCmdQueue,
    ) {
        self.connected = sys.ble_connected;
        self.gap_ms = if sys.motion == MotionPolicy::Reduced { GAP_REDUCED_MS } else { GAP_FULL_MS };
        if self.phase == Phase::List {
            return;
        }
        self.since_shown_s += dt_s;
        self.silent_s += dt_s;
        self.turn_page();
        let patience = if self.phase == Phase::Opening { OPENING_S } else { SILENCE_S };
        if self.silent_s >= patience {
            self.to_list();
            let _ = cmds.push(ShellCmd::CloseApp);
            return;
        }
        if self.phase == Phase::Running && self.silent_s >= ASK_S * (self.asked + 1) as f32 {
            self.asked += 1;
            self.owes = self.owes.or(Some(StatusNote::Asking));
        }
        if let Some(note) = self.owes.take() {
            let _ = cmds.push(ShellCmd::SendHosted(HostedReply::Status {
                session: self.session,
                shown: self.shown_rev,
                gap_ms: self.gap_ms,
                note,
            }));
        }
    }

    fn state_hash(&self, hasher: &mut StateHasher) {
        hasher.write_u8(AppId::Hosted.as_u8());
        hasher.write_u8(self.phase as u8);
        match self.phase {
            Phase::List => {
                hasher.write_u8(self.selected);
                hasher.write_bool(self.connected);
                for app in &self.apps {
                    hasher.write_u8(app.icon);
                    hasher.write_str(app.name.as_str());
                }
            }
            Phase::Opening => {}
            Phase::Running => {
                hasher.write_u8(self.session);
                hasher.write_u16(self.shown_rev);
            }
        }
    }

    fn render<B: RenderBackend>(
        &mut self,
        painter: &mut StereoPainter<'_, B>,
        _sys: &SystemSnapshot,
        _anim: &mut DefaultAnimBank,
        _hits: &mut HitTable<32>,
    ) {
        match self.phase {
            Phase::List => self.render_list(painter),
            Phase::Opening => {
                if let Some(app) = self.apps.get(self.selected as usize) {
                    draw_menu_icon(painter, icon(app.icon), VIEWPORT_CX, 70.0, 48.0, 2.4, luma::TEXT, 255);
                    painter.draw_text(app.name.as_str(), VIEWPORT_CX, 124.0, 22, luma::BRIGHT, 255, TextAlign::Center);
                }
                painter.draw_text("Waiting for the phone", VIEWPORT_CX, 154.0, 16, luma::TEXT, 255, TextAlign::Center);
            }
            Phase::Running => {
                painter.with_clip(RectF::new(0.0, 0.0, VIEWPORT_W, VIEWPORT_H), |p| {
                    draw_frame(p, &self.frames[self.front as usize][..self.shown_len as usize]);
                });
            }
        }
    }
}

#[cfg(test)]
mod tests;
