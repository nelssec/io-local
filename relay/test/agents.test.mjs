import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { KNOWN, agentCounts, agentRows, findHerdr, known, tailOf, firstRows } from "../agents.mjs";
import { promptOn } from "../approvals.mjs";
import { startRelay } from "./support/every-call.mjs";

// The screens are written by hand after what the agents draw. The opencode ones are a guess but for the heading
// "△ Permission required", which Herdr goes by, so no key is offered for it.
const prompts = path.join(path.dirname(fileURLToPath(import.meta.url)), "fixtures/prompts");
const screen = (name) => fs.readFileSync(path.join(prompts, name + ".txt"), "utf8");
const folder = fs.mkdtempSync(path.join(os.tmpdir(), "glasses-agents-test-"));

const row = (id, agent, status, more = {}) => ({ pane_id: id, agent, agent_status: status, cwd: "/home/dev/relay", state_change_seq: 3, ...more });
const listed = (...agents) => JSON.stringify({ result: { agents } });

test("an agent is known by any name Herdr has for it, and any other program keeps its own and gets no key", () => {
  assert.equal(known("claude").name, "Claude Code");
  assert.equal(known("claude-code").keys, "numbers");
  assert.equal(known("herdr:opencode").name, "OpenCode");
  assert.deepEqual(known("aider"), { listed: false, name: "aider", keys: "none" });
  for (const odd of ["constructor", "__proto__", "", undefined]) assert.equal(known(odd).listed, false);
  // Only Claude Code is known to take a number without naming it.
  assert.deepEqual(Object.keys(KNOWN).filter((kind) => KNOWN[kind].keys === "numbers"), ["claude"]);
});

test("the rows say which agent is which once there is more than one kind", () => {
  const alone = agentRows(listed(row("w1:p1", "claude", "working"), row("w1:p2", "claude", "idle")));
  assert.deepEqual(alone.map((one) => one.title), ["relay", "relay"]);
  const mixed = agentRows(listed(row("w1:p1", "claude", "blocked"), row("w1:p2", "codex", "working", { terminal_title: "codex - relay" }),
    row("w2:p1A", "opencode", "unknown"), row("wA:p2", "aider", "blocked", { cwd: "" }), row("-x", "codex", "idle"), row("w1:p3;ls", "codex", "idle")));
  assert.deepEqual(mixed.map((one) => one.title), ["Claude Code relay", "codex - relay", "OpenCode relay", "aider"]);
  // A state Herdr cannot tell is "running", never "needs you".
  assert.deepEqual(mixed.map((one) => one.status), ["blocked", "working", "running", "blocked"]);
  assert.deepEqual(agentCounts(mixed), { agents: 4, needsYou: 2, working: 1 });
  assert.throws(() => agentRows("not json"));
});

test("OpenCode's request is shown, and is answered on the desktop", () => {
  const asked = promptOn(screen("opencode-permission"), "opencode");
  assert.equal(asked.kind, "permission");
  assert.equal(asked.text, "# Run the relay tests · $ npm test");
  assert.deepEqual([asked.options, asked.keys], [[], {}]);
  assert.notEqual(promptOn(screen("opencode-idle"), "opencode").kind, "permission");
});

test("Codex's yes for one time is a plain yes, and a list in its reply is no menu", () => {
  const asked = promptOn(screen("codex-network"), "codex");
  assert.equal(asked.kind, "permission");
  assert.deepEqual(asked.keys, { yes: ["y"], no: ["esc"], stop: ["esc"] });
  // Keys set to something else by its owner are not one letter: then there is none.
  assert.equal(promptOn(screen("codex-network").replace("(y)", "(ctrl-y)"), "codex").keys.yes, undefined);
  assert.ok(!["permission", "confirm"].includes(promptOn(screen("codex-idle"), "codex").kind));
});

test("a program that is not in the table is given no key, whatever its screen says", () => {
  for (const name of ["unlisted-confirm", "claude-bash", "codex-command", "yn-question"]) {
    const asked = promptOn(screen(name), "aider");
    assert.deepEqual([asked.options, asked.keys], [[], {}], name);
    assert.ok(asked.text);
  }
  assert.equal(tailOf("a\n\n b\nc\nd\ne\n"), "b · c · d · e");
});

test("Herdr is found where its installers put it, and the path that is set comes first", () => {
  const home = path.join(folder, "home");
  const brew = path.join(folder, "brew");
  const onPath = path.join(folder, "path");
  const put = (where) => {
    fs.mkdirSync(where, { recursive: true });
    fs.writeFileSync(path.join(where, "herdr"), "#!/bin/sh\n", { mode: 0o755 });
    return path.join(where, "herdr");
  };
  const usual = path.join(home, ".local/bin/herdr");
  assert.equal(findHerdr({ PATH: onPath }, home, [brew]), usual);
  const inBrew = put(brew);
  assert.equal(findHerdr({ PATH: onPath }, home, [brew]), inBrew);
  const there = put(onPath);
  assert.equal(findHerdr({ PATH: `relative:${onPath}` }, home, [brew]), there);
  put(path.dirname(usual));
  assert.equal(findHerdr({ PATH: onPath }, home, [brew]), usual);
  assert.equal(findHerdr({ GLASSES_HERDR: "/set/herdr", PATH: onPath }, home, [brew]), "/set/herdr");
});

// A stand-in for Herdr: made-up agents, their screens, and a note of everything typed.
const state = path.join(folder, "state.json");
const calls = path.join(folder, "calls.jsonl");
const herdr = path.join(folder, "herdr");
const panes = (...agents) => fs.writeFileSync(state, JSON.stringify(agents));
const typed = () => (fs.existsSync(calls) ? fs.readFileSync(calls, "utf8").trim().split("\n").filter(Boolean).map((one) => JSON.parse(one)) : []);
let relay;

async function post(route, body) {
  const response = await fetch(relay.base + route, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
  return { status: response.status, body: await response.json() };
}

before(async () => {
  relay = await startRelay({ frozen: false, env: { GLASSES_HERDR: herdr } });
});
after(async () => {
  await relay.stop();
  fs.rmSync(folder, { recursive: true, force: true });
});

test("Lens is told what is missing, step by step, and nothing of what the agents say", async () => {
  const none = { agents: 0, needsYou: 0, working: 0 };
  const look = async () => (await relay.get("/api/agents/state")).body;
  assert.deepEqual(await look(), { herdr: false, running: false, orca: false, ...none });
  // Installed a moment ago, and not started yet.
  fs.writeFileSync(herdr, `#!${process.execPath}
const fs = require("node:fs");
const args = process.argv.slice(2);
if (args[0] === "--version") { console.log("herdr 0.0.0"); process.exit(0); }
if (!fs.existsSync(${JSON.stringify(state)})) process.exit(1);
const agents = JSON.parse(fs.readFileSync(${JSON.stringify(state)}, "utf8"));
const found = agents.find((one) => one.pane_id === args[2]);
if (args[0] === "agent" && args[1] === "list") console.log(JSON.stringify({ result: { agents: agents.map(({ screen, ...rest }) => rest) } }));
else if (args[0] === "tab") console.log("{}");
else if (args[1] === "read" && found) process.stdout.write(found.screen);
else if (found) fs.appendFileSync(${JSON.stringify(calls)}, JSON.stringify(args) + "\\n");
else process.exit(1);
`, { mode: 0o755 });
  await new Promise((resolve) => setTimeout(resolve, 3100));
  assert.deepEqual(await look(), { herdr: true, running: false, orca: false, ...none });
  panes();
  assert.deepEqual(await look(), { herdr: true, running: true, orca: false, ...none });
  panes(row("w1:p1", "codex", "blocked", { terminal_title: "secret plan", screen: screen("codex-command") }), row("w1:p2", "claude", "working", { screen: "" }));
  assert.deepEqual(await look(), { herdr: true, running: true, orca: false, agents: 2, needsYou: 1, working: 1 });
});

test("a program that is not in the table shows its last lines, and takes words but no yes", async () => {
  panes(row("w1:p1", "aider", "unknown", { screen: "Applied edit to relay/server.mjs\nReady." }));
  const seen = (await relay.get("/api/agents/w1%3Ap1/reply")).body;
  assert.equal(seen.summary, "Applied edit to relay/server.mjs · Ready.");
  assert.equal(seen.status, "running");
  assert.equal(seen.needs, null);
  assert.equal((await post("/api/agents/w1%3Ap1/prompt", { text: "Add a test" })).status, 200);
  assert.deepEqual(typed(), [["agent", "prompt", "w1:p1", "Add a test"]]);
  panes(row("w1:p1", "aider", "blocked", { screen: screen("unlisted-confirm") }));
  const { needs } = (await relay.get("/api/agents/w1%3Ap1/reply")).body;
  assert.match(needs.text, /Add file to the chat\?/);
  assert.deepEqual(needs.options, []);
  for (const choice of ["yes", "no", "stop"]) assert.equal((await post("/api/agents/w1%3Ap1/reply", { choice, prompt: needs.id })).status, 409);
  assert.equal(typed().length, 1);
});

test("words are not typed into a dialog that Herdr did not notice", async () => {
  fs.rmSync(calls, { force: true });
  for (const [agent, shown] of [["opencode", "opencode-permission"], ["codex", "codex-network"], ["claude", "claude-bash"], ["aider", "unlisted-confirm"]]) {
    panes(row("w1:p1", agent, "idle", { screen: screen(shown) }));
    const refused = await post("/api/agents/w1%3Ap1/prompt", { text: "Yes" });
    assert.equal(refused.status, 409, shown);
    assert.match(refused.body.error, /Answer it on the desktop/);
  }
  assert.deepEqual(typed(), []);
  for (const [agent, shown] of [["opencode", "opencode-idle"], ["codex", "codex-idle"]]) {
    panes(row("w1:p1", agent, "idle", { screen: screen(shown) }));
    assert.equal((await post("/api/agents/w1%3Ap1/prompt", { text: "Go on" })).status, 200, shown);
  }
  assert.equal(typed().length, 2);
});

test("with more agents than the glasses hold, all that wait are among the first, and no server's agents are mixed up", () => {
  const rows = ["a", "b", "c"].flatMap((server) => Array.from({ length: 8 }, (_, n) => ({ server, n, status: n === 7 ? "blocked" : "idle" })));
  const first = firstRows(rows).slice(0, 16);
  assert.equal(firstRows(rows).length, 24);
  assert.equal(first.filter((row) => row.status === "blocked").length, 3);
  assert.deepEqual([...new Set(first.map((row) => row.server))], ["a", "b", "c"]);
  assert.deepEqual(first, rows.filter((row) => first.includes(row)));
  assert.equal(firstRows(rows.slice(0, 16))[15], rows[15]);
});
