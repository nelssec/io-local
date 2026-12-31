#![cfg_attr(not(test), no_std)]
//! The Navigation page (`AppId::Nav`): the streets around the wearer, or the route, as Lens sends
//! them for the dashboard (`io_local_app_dashboard::map`), its other looks for a car, and the menu
//! a press of the crown opens ([`page`]). The page itself is sent nothing.

mod page;

#[cfg(test)]
mod tests;

use io_local_anim::{DefaultAnimBank, Spring1D, SpringPreset, clamp};
use io_local_app_dashboard::map;
use io_local_app_sdk::edge::{Edge, EdgeGuard};
use io_local_app_sdk::{
    AppCapabilities, AppId, AppInput, IoLocalApp, ShellCmd, ShellCmdQueue, SystemSnapshot,
};
use io_local_icons::Icon;
use io_local_ui::motion::MotionPolicy;
use io_local_ui::{HitTable, RenderBackend, StateHasher, StereoPainter, TextAlign, VIEWPORT_CX, depth, luma, wrap_deg_180};

/// The map is turned again once the head has turned this far.
const MAP_TURN_DEG: f32 = 5.0;

/// How long the speed stays lit once the car stands, on a route (a long red light) and without
/// one (as long as any page that is left alone).
const STANDS_ROUTE_MS: u32 = 120_000;
const STANDS_MS: u32 = 30_000;

/// The Navigation page.
#[derive(Debug, Clone)]
pub struct NavApp {
    /// A mark of the map the phone sends, 0 when it sends none.
    map_mark: u32,
    /// The way the map is turned, in degrees.
    turned: Spring1D,
    edge: EdgeGuard,
    /// The compass turns the map, and is to be looked at again.
    map_compass: bool,
    /// What of it is shown, and the page's menu.
    page: page::Page,
    /// When the car last moved with the speed shown, or the speed was opened; and how long that is ago.
    moved_ms: u32,
    stands_ms: u32,
}

impl Default for NavApp {
    fn default() -> Self {
        Self::new_standby()
    }
}

impl NavApp {
    pub fn new_standby() -> Self {
        Self {
            map_mark: 0,
            turned: Spring1D::new(0.0, SpringPreset::Gentle),
            edge: EdgeGuard::new(),
            map_compass: false,
            page: page::Page::default(),
            moved_ms: 0,
            stands_ms: 0,
        }
    }

    /// The way the map is turned, in degrees.
    pub const fn turned_deg(&self) -> f32 {
        self.turned.value()
    }

    /// The map with no route follows the phone and the way the head faces: turned when that has
    /// changed by more than a compass wavers, gliding there unless things are to hold still.
    fn follow_map(&mut self, dt_s: f32, sys: &SystemSnapshot) {
        let look = self.page.look();
        let Some(mark) = map::mark(sys, look) else { return };
        let was = core::mem::replace(&mut self.map_mark, mark);
        // Nothing turns but a map that is in front.
        let turns = self.map_turns();
        self.map_compass = turns && mark != 0 && sys.compass_deg.is_some();
        if !turns {
            return;
        }
        let spring = &mut self.turned;
        let Some(heading) = map::heading(sys) else { return };
        let turn = wrap_deg_180(heading - spring.target());
        if was == 0 {
            spring.snap(heading);
        } else if turn.abs() >= MAP_TURN_DEG {
            spring.set_target(spring.target() + turn);
        }
        spring.step(clamp(dt_s, 0.0, 0.1));
        if sys.motion == MotionPolicy::Reduced || spring.is_settled(0.5) {
            let there = spring.target();
            // Kept near nought: it goes round and round with the wearer.
            spring.snap(wrap_deg_180(there));
        }
    }

    /// The map itself is in front, seen from above: the others do not turn with the head.
    fn map_turns(&self) -> bool {
        self.page.on_map() && self.page.look() == map::Look::Flat
    }

    /// How soon the page wants its next tick: the compass is read once a second.
    pub fn look_in_ms(&self) -> Option<u32> {
        self.map_compass.then_some(1000)
    }

    /// The words of the page's menu, for tests and for the stand-in for the glasses.
    pub fn menu_rows(&self) -> heapless::Vec<&'static str, { page::ROWS }> {
        self.page.rows()
    }

    /// What the phone is told of this page: see `AppRegistry::map_page`.
    pub fn map_page(&self) -> u8 {
        self.page.told()
    }

    /// How long the car has stood with the speed shown. (Without a speed it counts as standing.)
    fn watch_car(&mut self, sys: &SystemSnapshot) {
        let moves = map::travel().bytes().any(|c| (b'1'..=b'9').contains(&c));
        if moves || self.page.look() != map::Look::Speed {
            self.moved_ms = sys.now_ms;
        }
        self.stands_ms = sys.now_ms.wrapping_sub(self.moved_ms);
    }

    /// The display stays on while the page is spoken to, on a map while a route is followed, as on
    /// the dashboard, and with the speed shown until the car has stood for a while. Otherwise it
    /// goes dark like any page that is left alone.
    pub fn stays_awake(&self) -> bool {
        self.page.listens()
            || self.map_mark != 0
                && match (self.page.look(), map::guides()) {
                    (map::Look::Speed, route) => self.stands_ms < if route { STANDS_ROUTE_MS } else { STANDS_MS },
                    (_, route) => route,
                }
    }
}

impl IoLocalApp for NavApp {
    fn id(&self) -> AppId {
        AppId::Nav
    }

    fn capabilities(&self) -> AppCapabilities {
        AppCapabilities {
            imu_pointer: false,
            uses_imu_spatial: false,
            continuous_render: self.map_mark != 0 && !self.turned.is_settled(0.5),
            allow_nod_confirm: false,
        }
    }

    fn press_stays(&self, _sys: &SystemSnapshot) -> bool {
        self.page.press_stays()
    }

    /// Back from here is to the dashboard, not to the route's driving screen in its place.
    fn held(&mut self) -> bool {
        io_local_app_dashboard::put_route_aside();
        false
    }

    fn on_enter(&mut self, sys: &SystemSnapshot) {
        self.edge.entered(sys.now_ms);
        self.turned.snap(0.0);
        self.map_mark = 0;
        self.page.enter();
        (self.moved_ms, self.stands_ms) = (sys.now_ms, 0);
    }

    fn on_input(&mut self, input: AppInput, sys: &SystemSnapshot, _anim: &mut DefaultAnimBank, cmds: &mut ShellCmdQueue) {
        // With nothing to bring closer two turns either way are the way back, as on every page with nothing to move on.
        if matches!(input, AppInput::CrownRotate(steps) if steps != 0) && self.page.on_map() && !(self.map_mark != 0 && self.page.zooms()) {
            self.edge.seen(sys.crown_moved_ms, sys.crown_new_turn);
            let back = matches!(input, AppInput::CrownRotate(..=-1));
            if self.edge.past(back, sys.now_ms) == Edge::Leave {
                self.held();
                let _ = cmds.push(ShellCmd::CloseApp);
            }
            return;
        }
        match input {
            AppInput::CrownRotate(steps) => self.page.turn(steps),
            AppInput::CrownPress => self.page.press(cmds),
            _ => {}
        }
    }

    fn tick(&mut self, dt_s: f32, sys: &SystemSnapshot, _anim: &mut DefaultAnimBank, _cmds: &mut ShellCmdQueue) {
        self.watch_car(sys);
        self.follow_map(dt_s, sys);
    }

    fn state_hash(&self, hasher: &mut StateHasher) {
        self.page.mark(hasher);
        // The menu stands still while the map under it goes on.
        if self.page.on_map() && self.map_mark != 0 {
            hasher.write_u32(self.map_mark);
            hasher.write_f32_quantized(if self.map_turns() { self.turned.value() } else { 0.0 }, 0.5);
        }
    }

    fn render<B: RenderBackend>(
        &mut self,
        painter: &mut StereoPainter<'_, B>,
        sys: &SystemSnapshot,
        _anim: &mut DefaultAnimBank,
        _hits: &mut HitTable<32>,
    ) {
        if !self.page.on_map() {
            painter.with_opacity(map::dim(sys), |painter| self.page.draw(painter, sys));
        } else if !map::draw(painter, sys, self.turned.value(), self.page.look(), self.page.zoom()) {
            standby(painter, map::problem(sys).unwrap_or("Syncs when navigation starts on your phone"));
        }
    }
}

/// With nothing from the phone to show.
fn standby<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, words: &str) {
    painter.with_abs_depth(depth::SURFACE, |p| {
        p.draw_icon(Icon::NavCompass, VIEWPORT_CX, 92.0, 28.0, 0.0, luma::DIM, 200);
        p.draw_text("Not navigating", VIEWPORT_CX, 126.0, 16, luma::TEXT, 215, TextAlign::Center);
        p.draw_text(words, VIEWPORT_CX, 148.0, 12, luma::DIM, 170, TextAlign::Center);
    });
}
