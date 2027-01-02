// The coding agents the relay knows, and what may be done with each. Which panes hold an agent, and whether it
// works or waits, is Herdr's to say: it has rules for each agent. Nothing here guesses that. What is here is the
// name to show, and which keys may be pressed for the wearer. This file starts no program.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

// How a yes or no may be given to an agent that waits:
//   "numbers"  a choice in a menu is taken by its number, or by the key it names for itself
//   "named"    only by the key the screen itself names, as in "Yes, proceed (y)" or "[y/n]"
//   "none"     by no key: what it asks is shown, and it is answered on the desktop
// A new entry is "none" until somebody has seen what each key does.
const agent = (name, keys = "named", more = {}) => ({ name, keys, ...more });
export const KNOWN = {
  claude: agent("Claude Code", "numbers"),
  codex: agent("Codex"),
  // Its choices are buttons in a row. Which one is picked shows only in its colour, which the text does not have.
  opencode: agent("OpenCode", "none", { asks: /^\W*Permission required\s*$/i }),
  gemini: agent("Gemini CLI"),
  cursor: agent("Cursor"),
  copilot: agent("Copilot"),
  pi: agent("Pi"),
  cline: agent("Cline"),
  hermes: agent("Hermes"),
  devin: agent("Devin"),
  agy: agent("Antigravity"),
  omp: agent("omp"),
  mastracode: agent("Mastra Code"),
  kimi: agent("Kimi"),
  kiro: agent("Kiro"),
  droid: agent("Droid"),
  amp: agent("Amp"),
  grok: agent("Grok"),
  kilo: agent("Kilo"),
  qodercli: agent("Qoder"),
  qwen: agent("Qwen Code"),
  letta: agent("Letta"),
  maki: agent("Maki"),
  muse: agent("Muse"),
};
const ALSO = { "claude-code": "claude", "open-code": "opencode", "cursor-agent": "cursor", "qwen-code": "qwen", "grok-build": "grok" };

// What is known of an agent by the name Herdr gives it. A program not in the table keeps its own name, and no
// key is pressed for it.
export function known(kind) {
  const key = String(kind || "").toLowerCase().replace(/^herdr:/, "");
  const found = Object.hasOwn(ALSO, key) ? ALSO[key] : key;
  return Object.hasOwn(KNOWN, found) ? { listed: true, ...KNOWN[found] } : { listed: false, name: String(kind || "") || "agent", keys: "none" };
}

// Where the installers of Herdr put it. A service is started with a short PATH, so these are looked at as well.
export function findHerdr(env = process.env, home = os.homedir(), system = ["/opt/homebrew/bin", "/usr/local/bin", ["", "home", "linuxbrew", ".linuxbrew", "bin"].join("/")]) {
  if (env.GLASSES_HERDR) return env.GLASSES_HERDR;
  const usual = path.join(home, ".local/bin");
  const folders = [usual, ...String(env.PATH || "").split(path.delimiter).filter((folder) => path.isAbsolute(folder)),
    ...system, path.join(home, ".local/share/mise/shims"), path.join(home, ".nix-profile/bin")];
  for (const folder of folders) {
    const file = path.join(folder, "herdr");
    try {
      fs.accessSync(file, fs.constants.X_OK);
      if (fs.statSync(file).isFile()) return file;
    } catch {}
  }
  return path.join(usual, "herdr");
}

// Pane ids as Herdr writes them: "w1:p1".
export const PANE = /^w[0-9A-Za-z]+:p[0-9A-Za-z]+$/;

const line = (text, max) => String(text ?? "").replace(/\s+/g, " ").trim().slice(0, max);

// The rows for the glasses, from what `herdr agent list` and `herdr tab list` say. Throws when the first is not
// JSON; the tabs only give names.
export function agentRows(list, tabs = "{}") {
  const labels = new Map();
  try {
    for (const tab of JSON.parse(tabs).result?.tabs || []) if (tab.tab_id && tab.label) labels.set(tab.tab_id, tab.label);
  } catch {}
  const found = (JSON.parse(list).result?.agents || []).filter((a) => typeof a.pane_id === "string" && PANE.test(a.pane_id));
  const rows = found.map((a) => {
    const folder = path.basename(String(a.cwd || "").replace(/\/+$/, ""));
    return {
      pane: a.pane_id,
      agent: a.agent || "agent",
      name: line(known(a.agent).listed ? known(a.agent).name : a.display_agent || a.agent || "agent", 30),
      // Herdr says "unknown" of an agent that is there and whose state it cannot tell.
      status: !a.agent_status || a.agent_status === "unknown" ? "running" : a.agent_status,
      title: line(labels.get(a.tab_id) || a.terminal_title_stripped || a.terminal_title || folder, 60),
      folder,
      seq: a.state_change_seq || 0,
    };
  });
  // With more than one kind of agent, each row says which it is.
  const mixed = new Set(rows.map((row) => row.name)).size > 1;
  return rows.map(({ name, ...row }) => {
    if (!row.title) return { ...row, title: name };
    return mixed && !row.title.toLowerCase().includes(name.toLowerCase()) ? { ...row, title: line(`${name} ${row.title}`, 60) } : row;
  });
}

// The glasses hold sixteen agents. With more, the first sixteen are to have every one that waits for the wearer, if
// there is room. Both parts keep their order, so that the servers' tabs on the glasses keep theirs.
const AGENT_ROWS = 16;
export function firstRows(rows) {
  if (rows.length <= AGENT_ROWS) return rows;
  const waiting = rows.filter((row) => row.status === "blocked").slice(0, AGENT_ROWS);
  const others = rows.filter((row) => !waiting.includes(row)).slice(0, AGENT_ROWS - waiting.length);
  const first = new Set([...waiting, ...others]);
  return [...rows.filter((row) => first.has(row)), ...rows.filter((row) => !first.has(row))];
}

// How many there are, for Lens. Numbers only: no title, folder or word from a terminal.
export function agentCounts(rows) {
  const count = (status) => rows.filter((row) => row.status === status).length;
  return { agents: rows.length, needsYou: count("blocked"), working: count("working") };
}

// The last lines of a terminal, as they are.
export function tailOf(text, count = 4) {
  return line(String(text ?? "").split("\n").map((one) => one.trim()).filter(Boolean).slice(-count).join(" · "), 280);
}
