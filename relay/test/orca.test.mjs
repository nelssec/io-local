import assert from "node:assert/strict";
import { after, before, beforeEach, test } from "node:test";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { isChat, isOrca, isOrcaHelp, orcaCandidates, orcaDesk, orcaPlaces, orcaRows, titled } from "../orca.mjs";
import { startRelay } from "./support/every-call.mjs";
import { PROVIDERS, fakeProvider } from "./support/fake-providers.mjs";

const prompts = path.join(path.dirname(fileURLToPath(import.meta.url)), "fixtures/prompts");
const shown = (name) => fs.readFileSync(path.join(prompts, name + ".txt"), "utf8");
const folder = fs.mkdtempSync(path.join(os.tmpdir(), "glasses-orca-test-"));
const AWAY = "11111111-1111-4111-8111-111111111111";
const LAB = "22222222-2222-4222-8222-222222222222";
const LINK = "orca://pair?code=made-up-secret";
const HELP = "orca\n\nEnvironments:\n  environment add           Save\n\nWorktrees:\n  worktree ps               Show\n";

const one = (handle, state, more = {}) => ({ address: handle, hasLivePty: true, agentType: "claude", state, stateStartedAt: 5, conversationName: "Fix login", orcaSessionId: "s-1", ...more });
const tree = (...agents) => ({ repo: "site", path: "/home/dev/site", displayName: "main", agents });

test("a pane names its server and its terminal, and nothing else passes for one", () => {
  for (const good of ["orca:local:term_1a-b", `orca:${LAB}:chat_3f`]) assert.ok(isOrca(good), good);
  for (const bad of ["w1:p1", "orca:local:--all", "orca:--json:term_1", "orca:local:term_1;ls", "orca:local:term_1\n", "orca::term_1"]) assert.ok(!isOrca(bad), bad);
  assert.deepEqual([isChat("orca:local:chat_1"), isChat("orca:local:term_1"), isChat("w1:p1")], [true, false, false]);
});

test("waiting is waiting for the wearer, and an agent without an open terminal is left out", () => {
  const found = orcaRows({ worktrees: [tree(one("term_1", "waiting"), one("term_2", "blocked"), one("term_3", "working"), one("term_4", "new-state"),
    one("term_5", "done", { hasLivePty: false }), one("", "done"), one("orca_session_id:s-9", "idle", { orcaSessionId: "s-9", hasLivePty: false }))] }, { id: "local", name: "This computer" });
  assert.deepEqual(found.map(({ row }) => [row.pane, row.status]), [["orca:local:term_1", "blocked"], ["orca:local:term_2", "blocked"],
    ["orca:local:term_3", "working"], ["orca:local:term_4", "running"], ["orca:local:chat_s-9", "idle"]]);
  assert.deepEqual(orcaRows({}, { id: "local" }), []);
});

test("a title names the server unless it is this computer, and the agent once there are two kinds", () => {
  const here = orcaRows({ worktrees: [tree(one("term_1", "done"))] }, { id: "local", name: "This computer" });
  const lab = orcaRows({ worktrees: [tree(one("term_1", "done", { agentType: "codex" }))] }, { id: LAB, name: "lab" });
  assert.deepEqual(titled(here).map((row) => row.title), ["Fix login"]);
  assert.deepEqual(titled([...here, ...lab]).map((row) => row.title), ["Claude Code Fix login", "lab: Codex Fix login"]);
});

test("the screen reader that is also called orca is not taken for it", () => {
  assert.ok(isOrcaHelp(HELP));
  assert.ok(!isOrcaHelp("usage: orca [-h] [-v] [--replace]\n\nA scriptable screen reader"));
  const bin = path.join(folder, "bin");
  fs.mkdirSync(bin);
  for (const name of ["orca", "orca-ide"]) fs.writeFileSync(path.join(bin, name), "#!/bin/sh\n", { mode: 0o755 });
  const inBin = (found) => found.filter((file) => file.startsWith(bin));
  assert.deepEqual(inBin(orcaPlaces({ PATH: `relative:${bin}` }, folder, "linux")), [path.join(bin, "orca-ide"), path.join(bin, "orca")]);
  assert.deepEqual(inBin(orcaPlaces({ PATH: bin }, folder, "darwin")), [path.join(bin, "orca")]);
  assert.deepEqual(orcaPlaces({ GLASSES_ORCA: path.join(bin, "orca") }, folder, "darwin"), [path.join(bin, "orca")]);
});

test("Orca is looked for where each system keeps it, and on Windows never through a shell", () => {
  const linux = orcaCandidates({ PATH: "/usr/bin:relative" }, "/home/dev", "linux");
  assert.equal(linux[0], "/usr/bin/orca-ide");
  for (const file of ["/home/dev/.local/bin/orca-ide", "/opt/Orca/resources/bin/orca-ide", "/home/dev/.local/bin/orca"]) assert.ok(linux.includes(file), file);
  assert.ok(orcaCandidates({}, "/Users/dev", "darwin").includes("/Applications/Orca.app/Contents/Resources/bin/orca"));

  const home = "C:\\Users\\dev";
  const installed = `${home}\\AppData\\Local\\Programs\\Orca\\resources\\bin\\orca.exe`;
  assert.deepEqual(orcaCandidates({ PATH: "D:\\tools;relative", LOCALAPPDATA: `${home}\\AppData\\Local`, ProgramFiles: "C:\\Program Files" }, home, "win32"),
    ["D:\\tools\\orca.exe", installed, "C:\\Program Files\\Orca\\resources\\bin\\orca.exe"]);
  assert.deepEqual(orcaCandidates({}, home, "win32"), [installed]);
  assert.deepEqual(orcaCandidates({ GLASSES_ORCA: "D:\\orca.cmd" }, home, "win32"), []);
  assert.deepEqual(orcaCandidates({ GLASSES_ORCA: "D:\\Orca.EXE" }, home, "win32"), ["D:\\Orca.EXE"]);
});

test("an agent on a Windows server shows its folder, not the whole path", () => {
  const folderOf = (at) => orcaRows({ worktrees: [{ path: at, agents: [one("term_1", "done")] }] }, { id: LAB, name: "lab" })[0].row.folder;
  assert.deepEqual([folderOf("C:\\Users\\dev\\site"), folderOf("/home/dev/site")], ["site", "site"]);
});

test("the first thing asked after a start waits until Orca is found, and is told when there is none", async () => {
  const problem = (status, message) => Object.assign(new Error(message), { status });
  const run = async (file, args) => {
    assert.equal(file, "/orca");
    if (args[0] === "--help") await new Promise((resolve) => setTimeout(resolve, 50));
    return { ok: true, out: args[0] === "--help" ? HELP : JSON.stringify({ ok: true, result: { worktrees: [tree(one("term_1", "done"))] } }) };
  };
  const desk = orcaDesk({ run, problem, places: () => ["/orca"] });
  desk.here();
  assert.equal((await desk.agent("orca:local:term_1")).status, "done");
  await assert.rejects(orcaDesk({ run, problem, places: () => [] }).agent("orca:local:term_1"), { status: 502 });
});

test("a server that is silent holds up nobody, is then left alone, and its agents stand for a minute", async () => {
  let time = 1000000;
  let lab = "up";
  const asked = [];
  const run = async (_file, args) => {
    if (args[0] === "--help") return { ok: true, out: HELP };
    if (args[0] === "environment") return { ok: true, out: JSON.stringify({ ok: true, result: { environments: [{ id: LAB, name: "lab" }] } }) };
    const server = args[args.indexOf("--environment") + 1];
    asked.push(server);
    if (server === LAB && lab === "down") return { ok: false, out: JSON.stringify({ ok: false, error: { code: "remote_runtime_unavailable" } }) };
    if (server === LAB && lab === "hangs") return new Promise(() => {});
    return { ok: true, out: JSON.stringify({ ok: true, result: { worktrees: [tree(one("term_1", "done"))] } }) };
  };
  const desk = orcaDesk({ run, problem: (status, message) => Object.assign(new Error(message), { status }), places: () => ["/orca"], now: () => time });
  assert.ok(await desk.here());
  assert.equal((await desk.rows()).length, 2);
  lab = "down";
  time += 10000;
  assert.equal((await desk.rows()).length, 2);
  assert.ok(desk.silent(`orca:${LAB}:term_1`));
  await assert.rejects(desk.agent(`orca:${LAB}:term_1`), { status: 502 });
  asked.length = 0;
  time += 10000;
  await desk.rows();
  assert.deepEqual(asked, ["local"]);
  time += 60000;
  assert.deepEqual((await desk.rows()).map((row) => row.server), ["This computer"]);
  lab = "hangs";
  time += 60000;
  const began = Date.now();
  assert.equal((await desk.rows()).length, 1);
  assert.ok(Date.now() - began < 6000);
});

test("a server that hangs is not called online for what it said before", async (t) => {
  let time = 1000000;
  let hangs = false;
  const run = async (_file, args) => {
    if (args[0] === "--help") return { ok: true, out: HELP };
    if (args[0] === "environment") return { ok: true, out: JSON.stringify({ ok: true, result: { environments: [{ id: LAB, name: "lab" }] } }) };
    if (hangs && args.includes(LAB)) return new Promise(() => {});
    return { ok: true, out: JSON.stringify({ ok: true, result: { worktrees: [tree(one("term_1", "done"))] } }) };
  };
  const desk = orcaDesk({ run, problem: (status, message) => Object.assign(new Error(message), { status }), places: () => ["/orca"], now: () => time });
  const seen = async () => (await desk.overview()).servers.map(({ name, online, agents }) => [name, online, agents]);
  assert.deepEqual(await seen(), [["This computer", true, 1], ["lab", true, 1]]);
  hangs = true;
  time += 5000;
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const later = seen();
  for (let turn = 0; turn < 50; turn += 1) await Promise.resolve();
  t.mock.timers.tick(8000);
  assert.deepEqual(await later, [["This computer", true, 1], ["lab", false, 0]]);
});

// A stand-in for Orca that keeps its servers and agents in a file and notes everything typed.
const state = path.join(folder, "state.json");
const calls = path.join(folder, "calls.jsonl");
const program = path.join(folder, "orca");
const put = (more = {}) => fs.writeFileSync(state, JSON.stringify({ servers: [{ id: LAB, name: "lab" }, { id: AWAY, name: "attic" }], agents: {}, screens: {}, ...more }));
const typed = () => (fs.existsSync(calls) ? fs.readFileSync(calls, "utf8").trim().split("\n").filter(Boolean).map((each) => JSON.parse(each)) : []);
let relay;
let ai;

async function send(method, route, body) {
  const response = await fetch(relay.base + route, { method, headers: { "content-type": "application/json" }, body: body && JSON.stringify(body) });
  return { status: response.status, body: await response.json() };
}
const route = (pane, action) => `/api/agents/${encodeURIComponent(pane)}/${action}`;

before(async () => {
  put();
  fs.writeFileSync(program, `#!${process.execPath}
const fs = require("node:fs");
const args = process.argv.slice(2);
const flag = (name) => args[args.indexOf(name) + 1];
const answer = (result) => { console.log(JSON.stringify({ ok: true, result })); process.exit(0); };
const refuse = (code, message) => { console.log(JSON.stringify({ ok: false, error: { code, message } })); process.exit(1); };
if (args[0] === "--help") { console.log(${JSON.stringify(HELP)}); process.exit(0); }
const held = JSON.parse(fs.readFileSync(${JSON.stringify(state)}, "utf8"));
const keep = () => fs.writeFileSync(${JSON.stringify(state)}, JSON.stringify(held));
const what = args.slice(0, 2).join(" ");
if (what === "environment list") answer({ environments: held.servers });
if (what === "environment add") {
  if (!flag("--pairing-code").includes("made-up")) refuse("invalid_argument", "Invalid pairing code: " + flag("--pairing-code"));
  held.servers.push({ id: "33333333-3333-4333-8333-333333333333", name: flag("--name") }); keep(); answer({});
}
const server = flag("--environment");
if (what === "environment rm") { held.servers = held.servers.filter((one) => one.id !== server); keep(); answer({}); }
if (server === ${JSON.stringify(AWAY)}) refuse("remote_runtime_unavailable", "no answer");
if (what === "worktree ps") answer({ worktrees: [{ repo: "site", path: "/home/dev/site", displayName: "main", agents: held.agents[server] || [] }] });
if (what === "terminal read") answer({ terminal: { source: held.source || "screen", tail: (held.screens[flag("--terminal")] || "").split("\\n") } });
if (what === "agent read") answer({ entries: [{ kind: "message", role: "user", text: "Go" }, { kind: "message", role: "assistant", text: "Gone." }] });
fs.appendFileSync(${JSON.stringify(calls)}, JSON.stringify(args) + "\\n");
answer({ send: { accepted: true } });
`, { mode: 0o755 });
  ai = await fakeProvider("openai");
  relay = await startRelay({ frozen: false, config: { ai: PROVIDERS.openai.ai }, env: { ...ai.env, GLASSES_ORCA: program, GLASSES_HERDR: "/nonexistent" } });
});
beforeEach(() => fs.rmSync(calls, { force: true }));
after(async () => {
  await relay.stop();
  await ai.close();
  fs.rmSync(folder, { recursive: true, force: true });
});

test("with Orca and no Herdr there is an Agents page, with the agents of every server that answers", async () => {
  put({ agents: { local: [one("term_1", "working")], [LAB]: [one("term_2", "waiting", { conversationName: "Move the data" })] } });
  const { agentList, hasAgents } = (await relay.get("/api/glance?with=agents")).body;
  assert.equal(hasAgents, true);
  assert.deepEqual(agentList.map((row) => row.server), ["This computer", "lab"]);
  assert.deepEqual(agentList.map((row) => [row.pane, row.status, row.title]), [["orca:local:term_1", "working", "Fix login"], [`orca:${LAB}:term_2`, "blocked", "lab: Move the data"]]);
  assert.deepEqual((await relay.get("/api/agents/state")).body, { herdr: false, running: false, orca: true, agents: 2, needsYou: 1, working: 1 });
});

test("a yes goes to the server that asked, once, and only while the same is on its screen", async () => {
  const pane = `orca:${LAB}:term_2`;
  const agents = { [LAB]: [one("term_2", "waiting")] };
  put({ agents, screens: { term_2: shown("claude-bash") } });
  const { needs } = (await relay.get(route(pane, "reply"))).body;
  assert.equal(needs.kind, "permission");
  assert.ok(needs.options.includes("yes"));
  assert.equal((await send("POST", route(pane, "prompt"), { text: "Yes" })).status, 409);
  put({ agents, screens: { term_2: shown("claude-bash").replace(/\$?\s*npm/, " other") + "\n" }, source: "screen-unavailable" });
  assert.equal((await send("POST", route(pane, "reply"), { choice: "yes", prompt: needs.id })).status, 502);
  put({ agents: { [LAB]: [one("term_2", "waiting", { stateStartedAt: 6 })] }, screens: { term_2: shown("claude-bash") } });
  assert.equal((await send("POST", route(pane, "reply"), { choice: "yes", prompt: needs.id })).status, 409);
  assert.deepEqual(typed(), []);
  put({ agents, screens: { term_2: shown("claude-bash") } });
  assert.equal((await send("POST", route(pane, "reply"), { choice: "yes", prompt: needs.id })).status, 200);
  assert.equal((await send("POST", route(pane, "reply"), { choice: "stop", prompt: needs.id })).status, 200);
  assert.deepEqual(typed().map((args) => args.slice(0, -1)), ["1", "\x1b"].map((key) => ["terminal", "send", "--environment", LAB, "--terminal", "term_2", "--text", key]));
});

test("words go in with an Enter, and not into a dialog, a window nobody can see, or a server that is off", async () => {
  const pane = "orca:local:term_1";
  const agents = { local: [one("term_1", "idle")] };
  put({ agents, screens: { term_1: shown("claude-bash") } });
  assert.equal((await send("POST", route(pane, "prompt"), { text: "Go on" })).status, 409);
  put({ agents, screens: { term_1: "Done." }, source: "screen-unavailable" });
  assert.equal((await send("POST", route(pane, "prompt"), { text: "Go on" })).status, 502);
  assert.equal((await send("POST", route(`orca:${AWAY}:term_1`, "prompt"), { text: "Go on" })).status, 502);
  assert.equal((await send("POST", route("orca:local:term_7", "prompt"), { text: "Go on" })).status, 404);
  assert.deepEqual(typed(), []);
  put({ agents, screens: { term_1: "Done." } });
  assert.equal((await send("POST", route(pane, "prompt"), { text: "--all" })).status, 200);
  assert.deepEqual(typed(), [["terminal", "send", "--environment", "local", "--terminal", "term_1", "--text", " --all", "--enter", "--json"]]);
});

test("a chat is read and spoken to, and what it asks is answered in Orca", async () => {
  const pane = "orca:local:chat_s-9";
  const chat = (state) => ({ local: [one("orca_session_id:s-9", state, { orcaSessionId: "s-9", hasLivePty: false, lastAssistantMessage: "Delete it? [y/n]" })] });
  put({ agents: chat("waiting") });
  const { needs } = (await relay.get(route(pane, "reply"))).body;
  assert.equal(needs.text, "Delete it? [y/n]");
  assert.deepEqual(needs.options, []);
  assert.equal((await send("POST", route(pane, "reply"), { choice: "yes", prompt: needs.id })).status, 409);
  put({ agents: chat("idle") });
  assert.match((await relay.get(route(pane, "output"))).body.text, /> Go\n+Gone\./);
  assert.equal((await send("POST", route(pane, "prompt"), { text: "Go on" })).status, 200);
  assert.deepEqual(typed(), [["agent", "send", "--environment", "local", "--id", "s-9", "--text", "Go on", "--json"]]);
});

test("a server is added from the phone and taken away again, and its link is in no answer and no journal", async () => {
  put();
  const seen = (await relay.get("/api/agents/servers")).body;
  assert.deepEqual(seen.servers.map(({ name, local, online }) => [name, local, online]), [["This computer", true, true], ["lab", false, true], ["attic", false, false]]);
  const add = (name, link) => send("POST", "/api/agents/servers", { name, link });
  for (const [name, link, status] of [["--json", LINK, 400], ["", LINK, 400], ["den", "--help", 400], ["den", "orca://pair?two words", 400], ["LAB", LINK, 409], ["local", LINK, 409]]) {
    assert.equal((await add(name, link)).status, status, `${name} ${link}`);
  }
  const refused = await add("den", "orca://pair?code=other-secret");
  assert.deepEqual([refused.status, refused.body.error], [400, "Invalid pairing code: the link"]);
  const added = await add("den", ` ${LINK}\n`);
  assert.equal(added.status, 200);
  const den = added.body.servers.find((server) => server.name === "den");
  assert.equal(den.online, true);
  assert.equal((await send("DELETE", "/api/agents/servers/local")).status, 404);
  const left = await send("DELETE", `/api/agents/servers/${den.id}`);
  assert.deepEqual(left.body.servers.map((server) => server.name), ["This computer", "lab", "attic"]);
  assert.ok(!/secret/.test(relay.output));
});
