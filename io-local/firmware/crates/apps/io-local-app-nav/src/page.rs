//! The Navigation page on the glasses: what of the phone's map it shows, and the menu a press of the
//! crown puts in its place. One press does everything; nothing waits for a second.

use io_local_app_dashboard::Voice;
use io_local_app_dashboard::map::{self, Look};
use io_local_app_dashboard::{FIELD_NAV_NEAR, LISTEN_PLACE, board, put_route_aside, update_feed};
use io_local_app_sdk::{DashboardAction, DashboardActionKind, ShellCmd, ShellCmdQueue, SystemSnapshot};
use io_local_ui::{RectF, RenderBackend, StateHasher, StereoPainter, TextAlign, luma};

/// The most rows of a list on the page.
pub(crate) const ROWS: usize = 7;
const ROW_H: f32 = 23.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Open {
    #[default]
    Map,
    /// The menu, on the row so many down.
    Menu(u8),
    /// What was asked for and the places found, on the one so many down.
    Find(u8),
}

/// What a row of the menu does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Does {
    Find,
    Look(Look),
    /// On foot, or in a car.
    Travel,
    EndRoute,
    Home,
}

pub(crate) type Rows<T> = heapless::Vec<T, ROWS>;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Page {
    open: Open,
    /// What the wearer chose for a car. On foot it is always the map.
    look: Look,
    /// How close the map is on foot and in a car, each until the glasses start again.
    zoom: [u8; 2],
    /// What the menu was opened on ([`stand`]): its rows stay as they are until it is closed.
    stand: u8,
}

const TOLD: u8 = 1;
const DRIVES: u8 = 2;
const ROUTED: u8 = 4;

/// What the phone says now, as far as the menu goes by it.
fn stand() -> u8 {
    let bit = |is: bool, bit: u8| if is { bit } else { 0 };
    bit(!map::travel().is_empty(), TOLD) | bit(drives(), DRIVES) | bit(map::routed(), ROUTED)
}

/// Tells the phone, with the action it has for the map (see [`DashboardActionKind::Map`]).
fn tell(cmds: &mut ShellCmdQueue, arg: u8, index: u8) {
    send(cmds, DashboardActionKind::Map, arg, index);
}

fn send(cmds: &mut ShellCmdQueue, kind: DashboardActionKind, arg: u8, index: u8) {
    let _ = cmds.push(ShellCmd::SendDashboardAction(DashboardAction { kind, index, rev: 0, arg }));
}

/// The phone listens, or writes down what it heard.
fn hears() -> bool {
    matches!(board().voice(), Voice::Listening | Voice::Thinking)
}

/// The places found, and a way back after them.
fn found() -> Rows<&'static str> {
    let mut rows: Rows<&str> = board().nav_near().split('\u{1f}').skip(1).take(ROWS - 1).collect();
    if !rows.is_empty() {
        let _ = rows.push("Back to the map");
    }
    rows
}

fn drives() -> bool {
    map::travel().starts_with('d')
}

impl Default for Page {
    fn default() -> Self {
        Self { open: Open::Map, look: Look::Flat, zoom: [1; 2], stand: 0 }
    }
}

impl Page {
    /// How close the map is now.
    pub fn zoom(&self) -> u8 {
        self.zoom[usize::from(drives())]
    }

    /// What the page shows now.
    pub fn look(&self) -> Look {
        if drives() { self.look } else { Look::Flat }
    }

    /// The map, or what is in its place, is in front, and not the menu.
    pub fn on_map(&self) -> bool {
        self.open == Open::Map
    }

    /// What the phone is told of the page (see `AppRegistry::map_page`): that it is the page, and
    /// from the fifth bit on what it shows.
    pub fn told(&self) -> u8 {
        1 | (self.look() as u8 + 1) << 4
    }

    pub fn enter(&mut self) {
        self.open = Open::Map;
    }

    /// The menu as things were when it was opened.
    fn menu(&self) -> Rows<Does> {
        let mut rows = Rows::new();
        let _ = rows.push(Does::Find);
        if self.stand & DRIVES != 0 {
            for look in [Look::Flat, Look::Road, Look::Speed] {
                if look != self.look {
                    let _ = rows.push(Does::Look(look));
                }
            }
        }
        if self.stand & TOLD != 0 {
            let _ = rows.push(Does::Travel);
        }
        if self.stand & ROUTED != 0 {
            let _ = rows.push(Does::EndRoute);
        }
        let _ = rows.push(Does::Home);
        rows
    }

    /// A turn of the crown brings what shows closer.
    pub fn zooms(&self) -> bool {
        self.look() != Look::Speed
    }

    pub fn turn(&mut self, steps: i16) {
        let moved = |at: u8, rows: usize| (i16::from(at) + steps.signum()).clamp(0, rows as i16 - 1) as u8;
        match self.open {
            // Up is closer.
            Open::Map => {
                if self.zooms() {
                    let zoom = &mut self.zoom[usize::from(drives())];
                    *zoom = (i16::from(*zoom) - steps.signum()).clamp(0, map::ZOOMS as i16 - 1) as u8;
                }
            }
            Open::Menu(at) => self.open = Open::Menu(moved(at, self.menu().len())),
            Open::Find(at) => self.open = Open::Find(moved(at, found().len().max(1))),
        }
    }

    pub fn press(&mut self, cmds: &mut ShellCmdQueue) {
        self.open = match self.open {
            Open::Map => {
                self.stand = stand();
                Open::Menu(0)
            }
            Open::Menu(at) => {
                match self.menu().get(usize::from(at)) {
                    Some(Does::Find) => {
                        // What was found before goes at once.
                        update_feed(FIELD_NAV_NEAR, b"");
                        send(cmds, DashboardActionKind::Listen, LISTEN_PLACE, 0);
                        self.open = Open::Find(0);
                        return;
                    }
                    Some(Does::Look(look)) => self.look = *look,
                    Some(Does::Travel) => tell(cmds, 2, 0),
                    Some(Does::EndRoute) => tell(cmds, 4, 0),
                    Some(Does::Home) => {
                        // To the dashboard, and not to the driving screen in its place.
                        put_route_aside();
                        let _ = cmds.push(ShellCmd::CloseApp);
                    }
                    None => {}
                }
                Open::Map
            }
            // That was all of it.
            Open::Find(at) if board().voice() == Voice::Listening => {
                send(cmds, DashboardActionKind::StopListening, 0, 0);
                Open::Find(at)
            }
            Open::Find(at) => {
                if hears() {
                    send(cmds, DashboardActionKind::DiscardDraft, 0, 0);
                } else if usize::from(at) + 1 < found().len() {
                    tell(cmds, 5, at);
                }
                Open::Map
            }
        };
    }

    /// Whether what a press does now stays done: a second one right after it then does nothing.
    pub fn press_stays(&self) -> bool {
        match self.open {
            Open::Map => false,
            Open::Find(_) => true,
            Open::Menu(at) => !matches!(self.menu().get(usize::from(at)), Some(Does::Look(_))),
        }
    }

    /// It is being listened to, or written down: the display stays on.
    pub fn listens(&self) -> bool {
        matches!(self.open, Open::Find(_)) && hears()
    }

    pub fn mark(&self, hasher: &mut StateHasher) {
        let (open, at) = match self.open {
            Open::Map => (0, 0),
            Open::Menu(at) => (1, at),
            Open::Find(at) => (2 + board().voice() as u8, at),
        };
        if open > 1 {
            hasher.write_str(board().nav_near());
            hasher.write_str(map::status());
        }
        hasher.write_u32(u32::from_le_bytes([open, at, self.look as u8 | self.zoom() << 4, self.stand]));
    }

    /// The words of the menu.
    pub fn rows(&self) -> Rows<&'static str> {
        let mut rows = Rows::new();
        for does in self.menu() {
            let _ = rows.push(match does {
                Does::Find => "Find a place",
                Does::Look(Look::Flat) => "Map",
                Does::Look(Look::Road) => "Road ahead",
                Does::Look(Look::Speed) => "Speed and bends",
                Does::Travel if self.stand & DRIVES != 0 => "I am on foot",
                Does::Travel => "I am in a car",
                Does::EndRoute => "End the route",
                Does::Home => "Dashboard",
            });
        }
        rows
    }

    /// Draws what is in place of the map.
    pub fn draw<B: RenderBackend>(&self, painter: &mut StereoPainter<'_, B>, sys: &SystemSnapshot) {
        match self.open {
            Open::Map => {}
            Open::Menu(at) => {
                list(painter, "Navigation", &self.rows(), at);
            }
            Open::Find(at) => {
                let says = [board().nav_near().split('\u{1f}').next().unwrap_or(""), map::status(), "One moment"];
                let (title, press) = if !sys.ble_connected {
                    ("The phone is not connected", "back")
                } else {
                    match board().voice() {
                        Voice::Listening => ("Say a place, or a kind of place", "that is all"),
                        Voice::Thinking => ("Writing it down", "back"),
                        _ => (says.into_iter().find(|words| !words.is_empty()).unwrap_or(""), "back"),
                    }
                };
                let rows = found();
                if !hears() && !rows.is_empty() {
                    return list(painter, title, &rows, at);
                }
                painter.draw_text(title, 270.0, 96.0, 22, luma::BRIGHT, 255, TextAlign::Center);
                painter.draw_text("Press:", 262.0, 132.0, 13, luma::DIM, 255, TextAlign::Right);
                painter.draw_text(press, 268.0, 132.0, 13, luma::DIM, 255, TextAlign::Left);
            }
        }
    }
}

/// A title and rows under it, the one that is chosen bright with a bar before it.
fn list<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, title: &str, rows: &[&str], at: u8) {
    painter.draw_text(title, 24.0, 14.0, 13, luma::DIM, 255, TextAlign::Left);
    painter.with_clip(RectF::from_min_max(0.0, 26.0, 520.0, 212.0), |painter| {
        for (nth, row) in rows.iter().enumerate() {
            let (y, chosen) = (44.0 + nth as f32 * ROW_H, nth == usize::from(at));
            if chosen {
                painter.fill_rect(RectF::from_min_max(24.0, y - 8.0, 27.0, y + 8.0), 1.5, luma::BRIGHT, 255);
            }
            painter.draw_text(row, 38.0, y, 16, if chosen { luma::BRIGHT } else { luma::DIM }, 255, TextAlign::Left);
        }
    });
}
