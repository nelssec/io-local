// Coding agents in Orca: on this computer, and on each Orca server this computer is paired with. Everything goes
// through the `orca` command, run directly with an argument list (no shell). Orca itself keeps the list of servers
// and the keys to them; nothing of a pairing link is kept or written to the journal here.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { known } from "./agents.mjs";

// "orca:<server>:<terminal handle>", or "orca:<server>:chat_<session>" for an agent that is a chat and has no terminal.
const ORCA_PANE = /^orca:([0-9A-Za-z][0-9A-Za-z-]{0,63}):(term_[0-9A-Za-z-]{1,80}|chat_[0-9A-Za-z-]{1,80})$/;
const SERVER = /^[0-9A-Za-z][0-9A-Za-z-]{0,63}$/;
const SESSION = "orca_session_id:";
const LINK = /^(?:orca:\/\/pair\?|[0-9A-Za-z])[\x21-\x7e]{7,8000}$/;
export const LOCAL = "local";
export const HERE = "This computer"; // what this computer is called among the servers; the agents of Herdr are on it too

const FRESH_MS = 3000;      // what a server said this long ago is still good for a list
const PATIENCE_MS = 2500;   // how long a list waits for a slow server before it goes out without it
const KEPT_MS = 60000;      // how long the last answer of a server that is silent still stands
const AWAY_MS = 30000;      // how long a server that did not answer is left alone
const SERVERS_MS = 15000;   // how long the list of servers is good
const LOOK_MS = 600000;     // how often the program itself is looked for

export const isOrca = (pane) => ORCA_PANE.test(pane);
export const isChat = (pane) => ORCA_PANE.exec(pane)?.[2].startsWith("chat_") ?? false;

const line = (text, max) => String(text ?? "").replace(/\s+/g, " ").trim().slice(0, max);

// Every place the command may be on this kind of computer, the likeliest first. A service is started with a short
// PATH, so the places where Orca's installers put it are looked at as well.
//   Linux    `orca-ide`, because `orca` is often the screen reader of GNOME. A server without a screen has `orca`.
//   Windows  `orca.exe` only. A .cmd file runs through a shell, and what the wearer says must never reach one.
export function orcaCandidates(env = process.env, home = os.homedir(), platform = process.platform) {
  const windows = platform === "win32";
  const { join, isAbsolute, delimiter } = windows ? path.win32 : path.posix;
  if (env.GLASSES_ORCA) return windows && !/\.exe$/i.test(env.GLASSES_ORCA) ? [] : [env.GLASSES_ORCA];
  const usual = {
    win32: [join(env.LOCALAPPDATA || join(home, "AppData", "Local"), "Programs"), env.ProgramFiles].filter(Boolean).map((folder) => join(folder, "Orca", "resources", "bin")),
    linux: [join(home, ".local/bin"), "/usr/local/bin", "/usr/bin", ...["Orca", "orca-ide", "orca"].map((name) => `/opt/${name}/resources/bin`)],
  }[platform] || [join(home, ".local/bin"), "/opt/homebrew/bin", "/usr/local/bin", "/Applications/Orca.app/Contents/Resources/bin"];
  const folders = [...String(env.PATH || "").split(delimiter).filter((folder) => isAbsolute(folder)), ...usual];
  const names = { win32: ["orca.exe"], linux: ["orca-ide", "orca"] }[platform] || ["orca"];
  return [...new Set(names.flatMap((name) => folders.map((folder) => join(folder, name))))];
}

// Those that are there and can be run. Whether one is the right program is for `isOrcaHelp` to say.
export function orcaPlaces(...where) {
  return orcaCandidates(...where).filter((file) => {
    try {
      fs.accessSync(file, fs.constants.X_OK);
      return fs.statSync(file).isFile();
    } catch {
      return false;
    }
  });
}

export const isOrcaHelp = (text) => /^\s+environment add\b/m.test(text) && /^\s+worktree ps\b/m.test(text);

// The rows for the glasses, from what `orca worktree ps --json` holds. `said` is kept apart: it is not for the list.
export function orcaRows(result, server) {
  const rows = [];
  for (const tree of result?.worktrees || []) {
    for (const one of tree.agents || []) {
      const at = String(one.address || "");
      const session = String(one.orcaSessionId || "").replace(SESSION, "");
      const terminal = at.startsWith("term_");
      // A terminal that is closed or asleep cannot be read or answered.
      if (terminal ? !one.hasLivePty : !at || !session) continue;
      const pane = `orca:${server.id}:${terminal ? at : "chat_" + session}`;
      if (!isOrca(pane)) continue;
      const kind = known(one.agentType);
      rows.push({
        row: {
          pane,
          agent: line(one.agentType, 30) || "agent",
          status: { blocked: "blocked", waiting: "blocked", working: "working", done: "done", idle: "idle" }[one.state] || "running",
          title: line(one.conversationName || one.displayName || one.taskTitle || tree.displayName || tree.repo || kind.name, 60),
          // The server may be Windows when this computer is not: the Windows rules split at both kinds of slash.
          folder: line(tree.repo || path.win32.basename(String(tree.path || "")), 60),
          server: server.name,
          seq: one.stateStartedAt || 0,
        },
        kind: kind.name,
        said: String(one.lastAssistantMessage || ""),
      });
    }
  }
  return rows;
}

// Each title says which agent it is once there is more than one kind, and which server unless it is this computer.
export function titled(found) {
  const mixed = new Set(found.map((one) => one.kind)).size > 1;
  return found.map(({ row, kind }) => {
    const title = mixed && !row.title.toLowerCase().includes(kind.toLowerCase()) ? `${kind} ${row.title}` : row.title;
    return { ...row, title: line(row.pane.startsWith(`orca:${LOCAL}:`) ? title : `${row.server}: ${title}`, 60) };
  });
}

// `run` is the relay's: (file, args, options) -> { ok, out }. `problem` makes an error with a status.
export function orcaDesk({ run, problem, places = orcaPlaces, now = Date.now }) {
  let program = "";
  const seen = { at: 0, misses: 0, looking: null };
  const list = { at: 0, servers: [], asking: null };
  const states = new Map(); // server id -> { found, at, tried, away, asking }

  // Runs one command and gives what it holds. Orca answers { ok, result } or { ok: false, error }, either way as JSON.
  async function call(args, timeout = 15000) {
    // The first to ask after a start may come before Orca is found.
    if (!(await here())) throw problem(502, "Orca was not found on the computer of your relay.");
    const { out } = await run(program, [...args, "--json"], { timeout });
    let answer;
    try {
      answer = JSON.parse(out);
    } catch {
      throw problem(502, "Orca did not answer.");
    }
    if (answer?.ok) return answer.result || {};
    throw Object.assign(problem(502, "Orca did not answer."), { orca: answer?.error || {} });
  }

  async function look() {
    seen.at = now();
    for (const file of places()) {
      const { ok, out } = await run(file, ["--help"], { timeout: 8000 });
      if (!ok || !isOrcaHelp(out)) continue;
      Object.assign(seen, { misses: 0 });
      program = file;
      return;
    }
    // One look that fails does not take it back: Orca may be updating itself.
    seen.misses += 1;
    if (seen.misses > 1) program = "";
  }
  const lookOnce = () => (seen.looking ||= look().finally(() => { seen.looking = null; }));

  // Is there an Orca on this computer. `eager` is for somebody who has just installed it and is waiting to see it.
  async function here(eager = false) {
    if (!seen.at) await lookOnce();
    else if (seen.looking && !program) await seen.looking;
    else if (eager && !program && now() - seen.at >= 3000) await lookOnce();
    else if (now() - seen.at >= LOOK_MS) lookOnce();
    return Boolean(program);
  }

  async function servers(again = false) {
    if (!again && list.at && now() - list.at < SERVERS_MS) return list.servers;
    list.asking ||= (async () => {
      const { environments = [] } = await call(["environment", "list"], 8000);
      list.servers = [{ id: LOCAL, name: HERE },
        ...environments.filter((one) => SERVER.test(one.id) && one.id !== LOCAL).map((one) => ({ id: one.id, name: line(one.name, 40) || "server" }))];
      for (const id of states.keys()) if (!list.servers.some((one) => one.id === id)) states.delete(id);
      list.at = now();
    })().finally(() => { list.asking = null; });
    try {
      await list.asking;
    } catch (error) {
      if (!list.at) throw error;
    }
    return list.servers;
  }

  const stateOf = (server) => {
    if (!states.has(server.id)) states.set(server.id, { found: [], at: 0, tried: 0, away: false, asking: null });
    return states.get(server.id);
  };

  // Asks one server for its agents. Two that ask at once get the same answer.
  function ask(server) {
    const state = stateOf(server);
    state.asking ||= (async () => {
      state.tried = now();
      try {
        const result = await call(["worktree", "ps", "--environment", server.id, "--limit", "500"]);
        Object.assign(state, { found: orcaRows(result, server), at: now(), away: false });
      } catch {
        state.away = true;
      } finally {
        state.asking = null;
      }
    })();
    return state.asking;
  }

  const standing = (state) => (state.at && now() - state.at < KEPT_MS ? state.found : []);

  // What every server has, without waiting long for any: one that is off must not hold up the rest.
  async function lookAround(patience = PATIENCE_MS, again = false) {
    const all = await servers();
    await Promise.all(all.map((server) => {
      const state = stateOf(server);
      if (!state.asking && (state.away ? !again && now() - state.tried < AWAY_MS : state.at && now() - state.at < FRESH_MS)) return null;
      const asked = ask(server);
      let timer;
      return Promise.race([asked, new Promise((resolve) => { timer = setTimeout(resolve, patience); })]).finally(() => clearTimeout(timer));
    }));
    return all.map((server) => ({ server, state: stateOf(server) }));
  }

  // Every agent on every server. Throws when no server has answered lately.
  async function rows() {
    const all = await lookAround();
    if (all.length && !all.some(({ state }) => state.at && now() - state.at < KEPT_MS)) throw problem(502, "Orca did not answer.");
    return titled(all.flatMap(({ state }) => standing(state)));
  }

  function at(pane) {
    const parts = ORCA_PANE.exec(pane);
    if (!parts) throw problem(404, "No such agent.");
    return { server: parts[1], handle: parts[2], chat: parts[2].startsWith("chat_") };
  }

  // One agent as it is now, asked of its own server alone: nothing is typed on the word of an old list.
  async function agent(pane) {
    const where = at(pane);
    const server = (await servers()).find((one) => one.id === where.server);
    if (!server) throw problem(404, "No such agent.");
    const state = stateOf(server);
    // An answer already on its way may have been true a while ago.
    if (state.asking) await state.asking;
    await ask(server);
    if (state.away) throw problem(502, `${server.name} did not answer.`);
    const one = titled(state.found).find((row) => row.pane === pane);
    if (!one) throw problem(404, "No such agent.");
    return one;
  }

  // What the agent said last, as Orca has it. Empty when Orca does not know.
  const said = (pane) => states.get(at(pane).server)?.found.find((one) => one.row.pane === pane)?.said || "";

  // The agent's window as it is drawn now. Never the stream of what was written to it: in that, a dialog that is long
  // gone still stands. An Orca that cannot give the window gives an error here.
  async function screen(pane) {
    const { server, handle, chat } = at(pane);
    if (chat) {
      const { entries = [] } = await call(["agent", "read", handle.slice(5), "--environment", server, "--limit", "20"]);
      return entries.filter((one) => one.kind === "message" && one.text).map((one) => (one.role === "user" ? "> " : "") + one.text).join("\n\n");
    }
    const { terminal } = await call(["terminal", "read", "--environment", server, "--terminal", handle, "--screen", "--limit", "200"]);
    if (terminal?.source !== "screen" || !Array.isArray(terminal.tail)) throw problem(502, "Orca could not show that agent's window.");
    return terminal.tail.join("\n");
  }

  async function typed(args) {
    const { send } = await call(args);
    if (send && send.accepted === false) throw problem(502, "Orca did not pass it on.");
  }

  async function speak(pane, text) {
    const { server, handle, chat } = at(pane);
    if (chat) return void (await call(["agent", "send", "--environment", server, "--id", handle.slice(5), "--text", text]));
    await typed(["terminal", "send", "--environment", server, "--terminal", handle, "--text", text, "--enter"]);
  }

  // The keys approvals.mjs gives: one letter or digit, or "esc".
  async function keys(pane, pressed) {
    const { server, handle, chat } = at(pane);
    if (chat || !pressed.every((key) => key === "esc" || /^[0-9a-z]$/i.test(key))) throw problem(409, "Answer that one in Orca.");
    await typed(["terminal", "send", "--environment", server, "--terminal", handle, "--text", pressed.map((key) => (key === "esc" ? "\x1b" : key)).join("")]);
  }

  // For the page in Lens, which asks a server that was off again: each server, whether it answers, and how many agents it has.
  async function overview() {
    if (!(await here(true))) return { orca: false, servers: [] };
    await servers(true);
    const all = await lookAround(8000, true);
    return {
      orca: true,
      servers: all.map(({ server, state }) => {
        // One that is still being asked let the whole wait go by: it hangs, whatever it said a minute ago.
        const online = !state.away && !state.asking && state.at > 0;
        const found = online ? standing(state) : [];
        const count = (status) => found.filter(({ row }) => row.status === status).length;
        return { ...server, local: server.id === LOCAL, online, agents: found.length, needsYou: count("blocked"), working: count("working") };
      }),
    };
  }

  // What Orca says of a refusal, without the link in case it repeats it.
  const reason = (error, link = "") => {
    const words = line(link ? String(error.orca?.message || "").replaceAll(link, "the link") : error.orca?.message, 200);
    return error.orca?.code === "invalid_argument" && words ? words : "";
  };

  async function add(name, link) {
    const called = line(name, 40);
    const code = String(link ?? "").trim();
    if (!/^[\p{L}\p{N}]/u.test(called)) throw problem(400, "Give the server a name that starts with a letter or a number.");
    if (!LINK.test(code)) throw problem(400, "That is not a pairing link. It starts with orca://pair.");
    if (!(await here(true))) throw problem(409, "Orca was not found on the computer of your relay.");
    const taken = (await servers(true)).some((one) => [one.id, one.name].some((word) => word.toLowerCase() === called.toLowerCase()));
    if (taken || called.toLowerCase() === LOCAL) throw problem(409, "There is a server with that name already.");
    try {
      await call(["environment", "add", "--name", called, "--pairing-code", code], 30000);
    } catch (error) {
      throw problem(reason(error, code) ? 400 : 502, reason(error, code) || "Orca did not take that link. Make a new one on the server and try again.");
    }
    return overview();
  }

  async function remove(id) {
    const there = (await here()) && (await servers(true)).find((one) => one.id === id);
    if (!there || id === LOCAL) throw problem(404, "No such server.");
    await call(["environment", "rm", "--environment", id], 30000);
    return overview();
  }

  // Whether the server of this pane is only silent, so that an agent missing from the list may still be there.
  const silent = (pane) => Boolean(states.get(at(pane).server)?.away);

  return { here, rows, agent, said, screen, speak, keys, overview, add, remove, silent };
}
