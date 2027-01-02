//! The Agents page: the agents by the server they run on, and a tab for each server.
//!
//! The crown goes through all of them, from the last agent of one server to the first of the next.
//! With one server there are no tabs.

use super::*;

/// The tab of agents whose server the phone did not name, beside others whose it did.
const UNNAMED: &str = "Other";
/// Between two tabs.
const TAB_GAP: f32 = 22.0;

/// What stands first among the agents of one server: what is for the wearer to do.
fn rank(status: &str) -> u8 {
    match status {
        "blocked" => 0,
        "done" => 1,
        "idle" | "" => 3,
        _ => 2,
    }
}

/// The servers, in the order the phone first names them.
fn servers(agents: &[Agent]) -> Vec<&str, MAX_AGENTS> {
    let mut all = Vec::new();
    for agent in agents {
        if !all.contains(&agent.server.as_str()) {
            let _ = all.push(agent.server.as_str());
        }
    }
    all
}

/// The agents' places in the phone's list, in the order they are shown.
pub(crate) fn order(agents: &[Agent]) -> Vec<u8, MAX_AGENTS> {
    let mut all = Vec::new();
    for server in servers(agents) {
        for wanted in 0..=3 {
            for (at, agent) in agents.iter().enumerate() {
                if agent.server.as_str() == server && rank(&agent.status) == wanted {
                    let _ = all.push(at as u8);
                }
            }
        }
    }
    all
}

/// Where the page opens: on the first agent that waits for the wearer, on whichever server, else on
/// the first there is.
pub(crate) fn first() -> u8 {
    let agents = board().agents();
    let order = order(agents);
    let waits = order.iter().find(|at| agents[**at as usize].status.as_str() == "blocked");
    waits.or(order.first()).copied().unwrap_or(0)
}

/// An agent's title, with its server where there is more than one: an answer must not go to the
/// wrong computer because two agents have the same name.
pub(crate) fn whole_title(at: u8) -> String<64> {
    let agents = board().agents();
    let mut out = String::new();
    let Some(agent) = agents.get(at as usize) else {
        push_clipped(&mut out, "AGENT");
        return out;
    };
    if servers(agents).len() > 1 && !agent.server.is_empty() {
        push_clipped(&mut out, &agent.server);
        push_clipped(&mut out, ": ");
    }
    push_clipped(&mut out, &agent.title);
    out
}

struct Tab {
    words: String<32>,
    open: bool,
    /// An agent there waits for the wearer.
    waits: bool,
}

/// The tabs there is room for, the open one always among them; none where there is one server.
fn tabs(agents: &[Agent], at: u8, measure: &dyn Fn(&str) -> f32) -> Vec<Tab, MAX_AGENTS> {
    use core::fmt::Write;
    let servers = servers(agents);
    let mut all: Vec<Tab, MAX_AGENTS> = Vec::new();
    if servers.len() < 2 {
        return all;
    }
    let on = agents.get(at as usize).map_or("", |agent| agent.server.as_str());
    for server in &servers {
        let of = || agents.iter().filter(|agent| agent.server.as_str() == *server);
        let waits = of().any(|agent| agent.status.as_str() == "blocked");
        let mut words = String::new();
        push_clipped(&mut words, if server.is_empty() { UNNAMED } else { server });
        let _ = write!(words, " {}{}", of().count(), if waits { "!" } else { "" });
        let _ = all.push(Tab { words, open: *server == on, waits });
    }
    let wide = |tabs: &[Tab]| tabs.iter().map(|tab| measure(&tab.words) + TAB_GAP).sum::<f32>() - TAB_GAP;
    // Those before the open one go first, so that what comes next can be seen.
    while all.len() > 1 && !all[0].open && wide(&all[..=all.iter().position(|tab| tab.open).unwrap_or(0)]) > TEXT_WIDTH * 0.75 {
        all.remove(0);
    }
    while all.len() > 1 && wide(&all) > TEXT_WIDTH && !all[all.len() - 1].open {
        all.pop();
    }
    all
}

/// The agents of the open tab that there is room for, and how many rows that is.
fn shown(agents: &[Agent], at: u8, room: usize) -> Vec<u8, BODY_LINES> {
    let on = agents.get(at as usize).map_or("", |agent| agent.server.as_str());
    let mut all = order(agents);
    all.retain(|one| agents[*one as usize].server.as_str() == on);
    let chosen = all.iter().position(|one| *one == at).unwrap_or(0);
    let first = chosen.saturating_sub(room / 2).min(all.len().saturating_sub(room));
    all.iter().skip(first).take(room).copied().collect()
}

/// The page in words, and the line at the foot of it.
pub(crate) fn compose(lines: &mut Vec<Line, BODY_LINES>, at: u8, measure: &dyn Fn(&str) -> f32) -> &'static str {
    let agents = board().agents();
    if agents.is_empty() {
        wrap(lines, "No agents running.", Tone::Dim, 1, measure);
        return "Turn up: home";
    }
    let at = at.min(agents.len() as u8 - 1);
    let tabs = tabs(agents, at, measure);
    if !tabs.is_empty() {
        let mut text = String::<96>::new();
        for (index, tab) in tabs.iter().enumerate() {
            push_clipped(&mut text, if index > 0 { "  " } else { "" });
            push_clipped(&mut text, if tab.open { "[" } else { "" });
            push_clipped(&mut text, &tab.words);
            push_clipped(&mut text, if tab.open { "]" } else { "" });
        }
        let _ = lines.push(Line { text, tone: Tone::Normal });
    }
    let shown = shown(agents, at, BODY_LINES - lines.len());
    let chosen = shown.iter().position(|one| *one == at).unwrap_or(0);
    list(lines, shown.len(), chosen, measure, |row, out| {
        let agent = &agents[shown[row] as usize];
        push_clipped(out, &agent.title);
        push_clipped(out, " - ");
        push_clipped(out, status_words(&agent.status));
    });
    "Press: open - turn up: home"
}

/// The same page drawn: the open tab underlined, and the states in a column of their own.
pub(crate) fn draw<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, at: u8) {
    let agents = board().agents();
    if agents.is_empty() {
        return;
    }
    let at = at.min(agents.len() as u8 - 1);
    let tabs = tabs(agents, at, &|text| painter.measure_text(text, BODY_SIZE).0);
    let mut y = BODY_Y;
    let mut x = TEXT_X;
    for tab in &tabs {
        let wide = painter.measure_text(&tab.words, BODY_SIZE).0;
        let tone = if tab.open { luma::BRIGHT } else if tab.waits { luma::TEXT } else { luma::DIM };
        painter.draw_text(&tab.words, x, y, BODY_SIZE, tone, 255, TextAlign::Left);
        if tab.open {
            painter.stroke_line(x, y + 11.0, x + wide, y + 11.0, 2.0, false, luma::BRIGHT, 255);
        }
        x += wide + TAB_GAP;
    }
    let room = if tabs.is_empty() { BODY_LINES } else { BODY_LINES - 1 };
    if !tabs.is_empty() {
        y += LINE_HEIGHT;
    }
    for one in shown(agents, at, room) {
        let agent = &agents[one as usize];
        let state = status_words(&agent.status);
        let state_wide = painter.measure_text(state, BODY_SIZE).0;
        let title = fitted(painter, &agent.title, BODY_SIZE, TEXT_WIDTH - state_wide - 24.0);
        if one == at {
            let frame = RectF::from_min_max(TEXT_X - 8.0, y - 12.0, TEXT_X + TEXT_WIDTH + 8.0, y + 12.0);
            painter.stroke_rect(frame, 6.0, 1.5, luma::BRIGHT, 255);
        }
        let tone = if one == at { luma::BRIGHT } else { luma::TEXT };
        painter.draw_text(&title, TEXT_X + 4.0, y, BODY_SIZE, tone, 255, TextAlign::Left);
        let tone = match rank(&agent.status) {
            0 => luma::BRIGHT,
            1 => luma::TEXT,
            _ => luma::DIM,
        };
        painter.draw_text(state, TEXT_X + TEXT_WIDTH - 4.0, y, BODY_SIZE, tone, 255, TextAlign::Right);
        y += LINE_HEIGHT;
    }
}

impl DashboardApp {
    /// Whether the crown is on the first agent shown, or there is none.
    pub(crate) fn on_first_agent(&self) -> bool {
        order(board().agents()).iter().position(|at| *at == self.at).unwrap_or(0) == 0
    }

    /// One click of the crown down or up the agents, from server to server.
    pub(crate) fn turn_agents(&mut self, back: bool) {
        let order = order(board().agents());
        let now = order.iter().position(|at| *at == self.at).unwrap_or(0);
        if let Some(at) = order.get(stepped(now as u8, back, order.len()) as usize) {
            self.at = *at;
        }
    }
}
