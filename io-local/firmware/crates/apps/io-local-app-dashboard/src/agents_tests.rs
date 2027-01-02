use super::tests::{Glasses, action, rows};
use super::*;
use io_local_app_sdk::DashboardActionKind as Kind;

const ON_TWO: [&str; 5] = [
    "working\x1ffirmware\x1fThis computer",
    "idle\x1foffice: site\x1foffice",
    "blocked\x1foffice: relay\x1foffice",
    "idle\x1fnotes\x1fThis computer",
    "done\x1foffice: docs\x1foffice",
];

fn with(agents: &[&str]) -> Glasses {
    let mut glasses = Glasses::new();
    rows(FIELD_AGENT, 5, agents);
    update_feed(FIELD_QUICK_REPLIES, b"Yes\x1fNo");
    glasses.open(4);
    glasses
}

#[test]
fn each_server_has_a_tab_and_the_page_opens_on_who_waits() {
    let glasses = with(&ON_TWO);
    assert_eq!(glasses.screen().header, "AGENTS - 5");
    assert_eq!(glasses.body(), ["This computer 2  [office 3!]", "> relay - needs you", "  docs - done", "  site - idle"]);
}

#[test]
fn the_crown_goes_on_from_one_server_to_the_next_and_leaves_only_at_the_very_top() {
    let mut glasses = with(&ON_TWO);
    glasses.up();
    assert_eq!(glasses.body(), ["[This computer 2]  office 3!", "  firmware - working", "> notes - idle"]);
    glasses.up();
    assert_eq!(glasses.body()[1], "> firmware - working");
    for row in ["> notes - idle", "> relay - needs you", "> docs - done", "> site - idle", "> site - idle"] {
        glasses.down();
        assert!(glasses.body().iter().any(|line| line == row), "{row}: {:?}", glasses.body());
    }
    for _ in 0..4 {
        glasses.up();
    }
    glasses.out();
    assert_eq!(glasses.app.view(), View::Glance);
}

#[test]
fn what_is_opened_is_what_is_shown() {
    let mut glasses = with(&ON_TWO);
    glasses.down();
    // "docs" is the second shown there, and the fifth of the phone's list.
    assert_eq!(glasses.press(), [action(Kind::AgentOpen, 4, 5, 0)]);
    assert_eq!(glasses.screen().header, "office: docs - done");
}

#[test]
fn one_server_or_an_older_phone_has_no_tabs() {
    for agents in [["working\x1frelay", "idle\x1foffice: site"], ["working\x1frelay\x1fThis computer", "idle\x1foffice: site\x1fThis computer"]] {
        let glasses = with(&agents);
        assert_eq!(glasses.body(), ["> relay - working", "  office: site - idle"]);
    }
}

#[test]
fn the_open_tab_is_always_in_view() {
    let servers: std::vec::Vec<std::string::String> = (0..16).map(|n| format!("idle\x1fsite\x1fa long server name {n}")).collect();
    let mut glasses = with(&servers.iter().map(|row| row.as_str()).collect::<std::vec::Vec<_>>());
    for n in 0..16 {
        let strip = &glasses.body()[0];
        assert!(strip.contains(&format!("[a long server name {n} 1]")) && strip.len() <= 64, "{strip}");
        glasses.down();
    }
}
