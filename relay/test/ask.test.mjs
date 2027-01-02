import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

// One thing said to the glasses, from the route to the reply: a question about the past answered from made-up
// days, something to keep put on the list, and a waiting agent answered. Claude and Herdr are stand-ins, so
// nothing leaves this machine, no real day is read and no real terminal is typed into.
const here = path.dirname(fileURLToPath(import.meta.url));
const relay = path.resolve(here, "..");
const data = fs.mkdtempSync(path.join(os.tmpdir(), "glasses-ask-test-"));
const port = 21000 + Math.floor(Math.random() * 1000);
const base = `http://127.0.0.1:${port}`;
let child;
let claude;
let output = "";
// What Claude was sent, in the order asked.
const asked = [];

const day = (back, hour, minute = 0) => {
  const d = new Date();
  d.setDate(d.getDate() - back);
  d.setHours(hour, minute, 0, 0);
  return d;
};
const localDay = (d) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
const stamp = (d) => d.toISOString().replace(/\.\d{3}Z$/, "Z");
const tomorrowAtFour = `${localDay(day(-1, 16))}T16:00`;

// --- made-up days ---------------------------------------------------------------------------------------------
const DANA = "aaaaaaaa", TELLY = "bbbbbbbb";
const planning = day(3, 14);
const listening = day(1, 8, 30);

function seed() {
  fs.mkdirSync(path.join(data, "meetings"), { recursive: true });
  fs.mkdirSync(path.join(data, "memory"), { recursive: true });
  const record = (start, fields, lines) => {
    const id = start.toISOString().replace(/[-:]/g, "").replace("T", "-").slice(0, 15) + "-" + fields.tag;
    const segments = lines.map(([minutes, who, text], seq) => ({
      seq, at: new Date(start.getTime() + minutes * 60000).toISOString(), text, ...who,
    }));
    const { tag: _tag, ...rest } = fields;
    fs.writeFileSync(path.join(data, "meetings", id + ".json"), JSON.stringify({
      id, title: "Meeting", started: start.toISOString(), ended: new Date(start.getTime() + 3600000).toISOString(), segments, notes: [], summary: "", ...rest,
    }));
    return id;
  };
  // A meeting the wearer recorded: kept whole, unnamed voices and all.
  record(planning, { tag: "plan", title: "Launch planning", summary: "Launch planning\n\n## Summary\nPlanned." }, [
    [0, { speaker: "Dana", voice: DANA }, "Okay, so the vendor contract."],
    [2, { speaker: "Dana", voice: DANA }, "The deadline for the signed contract is the ninth of January, no later."],
    [3, { speaker: "Voice 2", voice: TELLY }, "The hardware quote was forty-two thousand six hundred."],
    [9, { speaker: "Dana", voice: DANA }, "We agreed the pilot starts with twelve units."],
  ]);
  // A day of listening, not written up: only named voices are remembered, so the television is not.
  const heard = record(listening, { tag: "day1", title: "Listening", kind: "ambient" }, [
    [0, { speaker: "Dana", voice: DANA }, "The gate code for the storage unit is four seven one nine."],
    [10, { speaker: "Voice 2", voice: TELLY }, "Tonight on the news, the gate code scandal deepens."],
    [20, { speaker: "Dana", voice: DANA }, "The plumber is coming Thursday between ten and noon."],
    ...Array.from({ length: 400 }, (_unused, index) => [30 + index / 10, { speaker: "Dana", voice: DANA }, `Filler ${index} about the warehouse inventory, ` + "with a good many more words. ".repeat(6)]),
  ]);
  // A conversation cut out of that day and written up: the same lines again, which must not be found twice.
  record(new Date(listening.getTime() + 60000), { tag: "cut1", title: "Storage unit", heardBy: heard, summary: "Storage unit\n\n## Summary\nCodes." }, [
    [0, { speaker: "Dana", voice: DANA }, "The gate code for the storage unit is four seven one nine."],
    [9, { speaker: "Voice 2", voice: TELLY }, "Tonight on the news, the gate code scandal deepens."],
  ]);
  fs.writeFileSync(path.join(data, "memory", `day-${localDay(planning)}.json`), JSON.stringify({
    day: localDay(planning), stamp: "seed", at: planning.toISOString(), sessions: 1, heard: 4,
    headline: "Launch planning with Dana", brief: "You agreed the pilot starts with twelve units.",
    working: [], necessary: [{ what: "Get the vendor contract signed", why: "legal blocks shipping", when: "January 9" }],
    mine: [{ task: "Send Sam the capacity numbers", due: "Monday", from: "Sam" }], others: [],
    highlights: [{ kind: "decision", text: "Pilot starts with twelve units" }], people: [{ name: "Dana", note: "Driving the contract" }],
    threads: [], moments: [{ time: "14:00", title: "Launch planning", gist: "Deadline and pilot size settled." }],
  }));
  fs.writeFileSync(path.join(data, "todos.json"), JSON.stringify([
    { title: "Send Sam the capacity numbers", due: null, from: "Launch planning", at: planning.toISOString() },
  ]), { mode: 0o600 });
  fs.writeFileSync(path.join(data, "voices.json"), JSON.stringify({ version: 1, next: 3, people: [
    { id: DANA, name: "Dana", known: true, me: false, centroids: [], weights: [], clips: 4, seconds: 30 },
    { id: TELLY, name: "Voice 2", known: false, me: false, centroids: [], weights: [], clips: 9, seconds: 60 },
  ] }));
}

// --- a stand-in for Claude ------------------------------------------------------------------------------------
let uses = 0;
function reply(body) {
  const system = typeof body.system === "string" ? body.system : body.system.map((block) => block.text).join("");
  const said = body.messages.at(-1).content;
  const text = (words) => ({ content: [{ type: "text", text: words }], stop_reason: "end_turn" });
  const use = (name, input) => ({ content: [{ type: "tool_use", id: `toolu_${uses += 1}`, name, input }], stop_reason: "tool_use" });
  if (body.tools?.some((tool) => tool.type?.startsWith("web_search"))) return text("Sunny, 31 C in Lisbon this afternoon");
  // Sorting what was said, by the tool reached for.
  if (body.tools?.some((tool) => tool.name === "recall")) {
    const heard = said.split("They said: ")[1];
    if (/front desk/i.test(heard)) return use("add_todo", { title: "Call the front desk", due: tomorrowAtFour });
    if (/buy stamps/i.test(heard)) return use("add_todo", { title: "Buy stamps", due: "" });
    if (/when we went to Lisbon/i.test(heard)) return use("add_todo", { title: "Go to Lisbon", due: "" });
    if (/weather in Lisbon/i.test(heard)) return use("look_up", { query: "Lisbon weather today" });
    if (/deadline/i.test(heard)) return use("recall", { from: "", to: "", words: ["Dana", "deadline"] });
    if (/gate code/i.test(heard)) return use("recall", { from: localDay(listening), to: localDay(listening), words: ["gate code"] });
    if (/budget for Lisbon/i.test(heard)) return use("recall", { from: "not a day", to: "2999-01-01", words: ["budget", "Lisbon"] });
    if (/inventory/i.test(heard)) return use("recall", { from: "", to: "", words: ["inventory", "warehouse"] });
    return text("GENERAL");
  }
  if (system.includes("asked about their own past")) {
    // Answers from the lines it was handed, ending with the time on the line, as the real one is told to.
    const line = (pattern) => said.split("\n").find((each) => /^\[/.test(each) && pattern.test(each));
    const when = (found) => /^\[([^\]]+)\]/.exec(found)[1];
    const question = said.split("The wearer asked: ")[1];
    if (/deadline/i.test(question) && line(/ninth of January/)) return text(`The ninth of January, no later, Dana said. (${when(line(/ninth of January/))})`);
    if (/gate code/i.test(question) && line(/four seven one nine/)) return text(`<analysis>The code is on one line.</analysis>Four seven one nine, Dana said. (${when(line(/four seven one nine/))})`);
    return text("Not in what I heard.");
  }
  if (system.startsWith("You condense a coding agent")) return text("Needs you: approve a command.");
  if (/capital of France/i.test(said)) return text("Paris.");
  return text("A plain answer that nobody asked for.");
}

// --- a stand-in for Herdr: a script that lists made-up agents, shows their panes and writes down keys sent ------
const herdrDir = path.join(data, "herdr");
const herdrState = path.join(herdrDir, "state.json");
const herdrCalls = path.join(herdrDir, "calls.jsonl");
const prompts = path.join(here, "fixtures/prompts");
const screen = (name) => fs.readFileSync(path.join(prompts, name + ".txt"), "utf8");

function panes(agents) {
  fs.writeFileSync(herdrState, JSON.stringify({ agents }));
}
const pane = (id, kind, status, shown, seq = 5) => ({ pane_id: id, agent: kind, agent_status: status, tab_id: "t1", terminal_title: "relay", cwd: "/home/dev/glasses", state_change_seq: seq, screen: shown });
const keysSent = () => (fs.existsSync(herdrCalls) ? fs.readFileSync(herdrCalls, "utf8").trim().split("\n").filter(Boolean).map((line) => JSON.parse(line)) : []);

function fakeHerdr() {
  fs.mkdirSync(herdrDir, { recursive: true });
  const script = path.join(herdrDir, "herdr");
  fs.writeFileSync(script, `#!${process.execPath}
const fs = require("node:fs");
const args = process.argv.slice(2);
const { agents } = JSON.parse(fs.readFileSync(${JSON.stringify(herdrState)}, "utf8"));
const found = agents.find((one) => one.pane_id === args[2]);
if (args[0] === "agent" && args[1] === "list") console.log(JSON.stringify({ result: { agents: agents.map(({ screen, ...rest }) => rest) } }));
else if (args[0] === "tab" && args[1] === "list") console.log(JSON.stringify({ result: { tabs: [] } }));
else if (args[1] === "read" && found) process.stdout.write(found.screen);
else if (args[0] === "agent" && (args[1] === "send-keys" || args[1] === "prompt") && found) fs.appendFileSync(${JSON.stringify(herdrCalls)}, JSON.stringify(args) + "\\n");
else process.exit(1);
`, { mode: 0o755 });
  return script;
}

function listen(handler) {
  return new Promise((resolve) => {
    const server = http.createServer((request, response) => {
      const chunks = [];
      request.on("data", (chunk) => chunks.push(chunk));
      request.on("end", () => {
        response.writeHead(200, { "content-type": "application/json" });
        response.end(JSON.stringify(handler(Buffer.concat(chunks))));
      });
    });
    server.listen(0, "127.0.0.1", () => resolve(server));
  });
}

async function get(route) {
  const response = await fetch(base + route);
  return { status: response.status, body: await response.json() };
}

async function post(route, body) {
  const response = await fetch(base + route, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
  return { status: response.status, body: await response.json() };
}

const say = (question) => post("/api/ask", { question });
const todos = async () => (await get("/api/todos")).body.todos;
// What the stand-in was handed for the last question about the past.
const material = () => asked.findLast((sent) => typeof sent.system === "string" && sent.system.includes("asked about their own past")).messages[0].content;

before(async () => {
  seed();
  const herdr = fakeHerdr();
  panes([]);
  claude = await listen((body) => {
    const sent = JSON.parse(body.toString("utf8"));
    asked.push(sent);
    return {
      id: "msg_test", type: "message", role: "assistant", model: sent.model, stop_sequence: null,
      usage: { input_tokens: 10, output_tokens: 10, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 }, ...reply(sent),
    };
  });
  const env = { ...process.env };
  for (const name of ["ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_PROFILE", "ANTHROPIC_FEDERATION_RULE_ID"]) delete env[name];
  child = spawn(process.execPath, ["server.mjs"], {
    cwd: relay,
    env: {
      ...env, GLASSES_RELAY_PORT: String(port), GLASSES_DATA_DIR: data, GLASSES_ORCA: "/nonexistent", GLASSES_HERDR: herdr,
      GLASSES_WHISPER_URL: "http://127.0.0.1:9", GLASSES_VOICE_MODELS: path.join(data, "no-models"),
      ANTHROPIC_BASE_URL: `http://127.0.0.1:${claude.address().port}`, ANTHROPIC_API_KEY: "test-key-not-real",
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  child.stdout.on("data", (chunk) => { output += chunk; });
  child.stderr.on("data", (chunk) => { output += chunk; });
  const deadline = Date.now() + 10_000;
  while (!output.includes("glasses relay on")) {
    if (child.exitCode !== null) throw new Error(`Relay exited: ${output}`);
    if (Date.now() > deadline) throw new Error(`Relay did not start: ${output}`);
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
});

after(() => {
  child?.kill("SIGTERM");
  claude?.close();
  fs.rmSync(data, { recursive: true, force: true });
});

test("a plain question is answered as it always was, and says where the answer is from", async () => {
  const { status, body } = await say("What is the capital of France?");
  assert.equal(status, 200);
  assert.deepEqual(body, { answer: "Paris.", from: "general", when: "" });
  assert.equal((await get("/api/glance")).body.lastAnswer, "Paris.");
  assert.equal((await post("/api/ask", { question: "  " })).status, 400);
  // Sorted by the quick model, with the rules and tools sent to be kept ready; the plain answer needs no tools.
  const sorter = asked.find((sent) => sent.tools?.some((tool) => tool.name === "recall"));
  assert.equal(sorter.model, "claude-haiku-5-5");
  assert.deepEqual(sorter.system[0].cache_control, { type: "ephemeral" });
  assert.deepEqual(sorter.tools.map((tool) => [tool.name, tool.strict]), [["recall", true], ["look_up", true], ["add_todo", true]]);
  assert.equal(asked.find((sent) => typeof sent.system === "string" && /capital of France/.test(sent.messages[0].content)).tools, undefined);
});

test("a question about the past is answered from what was kept, with when it was said", async () => {
  const { body } = await say("What did Dana say about the deadline?");
  assert.equal(body.from, "memory");
  assert.match(body.answer, /^The ninth of January, no later, Dana said\. \((\w{3}|\w{3} \d+) 2:02 PM\)$/);
  assert.equal(body.when, stamp(new Date(planning.getTime() + 120000)));
  const given = material();
  // The day as it was written up, the open to-dos and the line itself, with who spoke.
  assert.match(given, /Launch planning with Dana/);
  assert.match(given, /The wearer's open to-dos:\n- Send Sam the capacity numbers/);
  assert.match(given, /2:02 PM\] Dana: The deadline for the signed contract is the ninth of January, no later\./);
  // A meeting the wearer recorded is remembered whole, the unnamed voice in it too.
  assert.match(given, /Voice 2: The hardware quote was forty-two thousand six hundred\./);
  assert.match(given, /The wearer asked: What did Dana say about the deadline\?$/);
  // The question, and only the question, goes after the material: the rules never carry it.
  assert.ok(!asked.at(-1).system.includes("deadline"));
});

test("a day not written up is looked through line by line, and what an unnamed voice said is not remembered", async () => {
  const { body } = await say("What was the gate code this morning?");
  assert.equal(body.from, "memory");
  assert.match(body.answer, /^Four seven one nine, Dana said\. \(.*8:30 AM\)$/);
  assert.equal(body.when, stamp(listening));
  const given = material();
  assert.match(given, /8:30 AM\] Dana: The gate code for the storage unit is four seven one nine\./);
  // The television said "gate code" too, in an all-day record: it is not among the lines, there or in the
  // conversation cut out of that record, which is not looked through a second time.
  assert.ok(!given.includes("scandal"));
  assert.equal(given.split("four seven one nine").length - 1, 1);
  assert.match(given, new RegExp(`^.*\\n\\nWhat the glasses kept:\\nLooked at ${localDay(listening)} to ${localDay(listening)}\\.`));
});

test("what is not there is said to be not there, and the material stays within its limit", async () => {
  const none = await say("What did Dana say about the budget for Lisbon?");
  assert.deepEqual(none.body, { answer: "Not in what I heard.", from: "memory", when: "" });
  // Days that cannot be read fall back to the last two weeks, ending today.
  assert.match(material(), new RegExp(`Looked at \\d{4}-\\d\\d-\\d\\d to ${localDay(new Date())}\\.`));
  await say("What did we say about the inventory?");
  const given = material();
  assert.match(given, /Filler \d+ about the warehouse inventory/);
  assert.ok(given.length <= 30000 + 400, String(given.length));
  // Never more than three calls to Claude for one question: sorting, the plain answer begun alongside, the answer.
  const calls = asked.filter((sent) => JSON.stringify(sent.messages).includes("inventory?"));
  assert.equal(calls.length, 3);
});

test("a question in a conversation goes with what was said before it, and nothing of that is kept here", async () => {
  const talk = [{ question: "How far is the moon?", answer: "384,400 km. More?" }, { question: 7, answer: "" }, "nothing"];
  const from = asked.length;
  const { status, body } = await post("/api/ask", { question: "go on", talk });
  assert.equal(status, 200);
  assert.equal(body.from, "general");
  const sent = asked.slice(from);
  assert.equal(sent.length, 2);
  for (const one of sent) assert.match(one.messages[0].content, /^The conversation so far, oldest first\..*\nThe wearer: How far is the moon\?\nYou: 384,400 km\. More\?\n\n/);
  const plain = sent.find((one) => typeof one.system === "string");
  assert.match(plain.system, /This is a conversation/);
  assert.match(plain.messages[0].content, /\n\ngo on$/);
  // A look back and a search are given it too, in front of what they always get.
  await post("/api/ask", { question: "What did Dana say about the deadline?", talk });
  assert.match(material(), /^The conversation so far[^]*\n\nWhat the glasses kept:/);
  await post("/api/ask", { question: "And the weather in Lisbon?", talk });
  const searched = asked.findLast((one) => one.tools?.some((tool) => tool.type?.startsWith("web_search")));
  assert.match(searched.messages[0].content, /^The conversation so far/);
  // Nothing of it goes with the next question; the first of a conversation is only told that it is one.
  const next = asked.length;
  await post("/api/ask", { question: "How high is Everest?", talk: [] });
  await say("How deep is the sea?");
  const after = asked.slice(next).filter((one) => typeof one.system === "string");
  assert.ok(after.every((one) => !one.messages[0].content.includes("moon")));
  assert.deepEqual(after.map((one) => one.system.includes("This is a conversation")), [true, false]);
  assert.ok(!fs.readFileSync(path.join(data, "last-answer.json"), "utf8").includes("moon"));
});

test("something that needs looking up today goes to the web", async () => {
  const { body } = await say("What's the weather in Lisbon today?");
  assert.deepEqual(body, { answer: "Sunny, 31 C in Lisbon this afternoon", from: "web", when: "" });
});

test("something said to be kept goes on the list, with its time, and is not answered as a question", async () => {
  const { body } = await say("Remind me to call the front desk at 4 tomorrow");
  const due = stamp(day(-1, 16));
  assert.deepEqual(body, { answer: "Added: Call the front desk (tomorrow 4:00 PM)", from: "capture", when: "", captured: { title: "Call the front desk", due } });
  const kept = (await todos()).find((todo) => todo.title === "Call the front desk");
  assert.equal(kept.due, due);
  assert.equal(kept.from, "said");
  assert.ok(!Number.isNaN(Date.parse(kept.at)));
  // The glance screen reads the same list.
  const glance = (await get("/api/glance")).body;
  assert.ok(glance.todos.some((todo) => todo.title === "Call the front desk" && todo.dueShort === "tmrw" && todo.from === "said"));
  assert.equal(glance.lastAnswer, "Added: Call the front desk (tomorrow 4:00 PM)");
  // No time said, no time kept.
  assert.deepEqual((await say("Note buy stamps")).body, { answer: "Added: Buy stamps", from: "capture", when: "", captured: { title: "Buy stamps", due: null } });
  // Said again, it is not added again, and the phone is given nothing to put in Reminders.
  assert.deepEqual((await say("Add call the front desk to my list")).body, { answer: "Already on your list: Call the front desk", from: "capture", when: "" });
  assert.equal((await todos()).filter((todo) => todo.title === "Call the front desk").length, 1);
  assert.equal(fs.statSync(path.join(data, "todos.json")).mode & 0o777, 0o600);
});

test("a question that only sounds like keeping something is never put on the list", async () => {
  const before = (await todos()).length;
  // The sorter reaches for add_todo; the wearer's own words did not ask for it, so it is a question about the past.
  const { body } = await say("Remember when we went to Lisbon?");
  assert.equal(body.from, "memory");
  assert.equal(body.captured, undefined);
  assert.equal((await todos()).length, before);
});

test("a timer asked for is answered at once, without Claude, with what the phone is to start", async () => {
  const sent = asked.length;
  const began = Date.now();
  const { status, body } = await say("Set a timer for ten minutes");
  assert.equal(status, 200);
  const { at, ...timer } = body.timer;
  assert.deepEqual({ ...body, timer }, { answer: "Timer set for 10 minutes.", from: "timer", when: "", timer: { seconds: 600, label: "" } });
  assert.ok(Date.parse(at) >= began - 1000 && Date.parse(at) <= Date.now());
  assert.deepEqual((await say("timer 3 minutes pasta")).body.timer.label, "pasta");
  const cancel = (await say("Cancel the timer.")).body;
  assert.deepEqual([cancel.answer, cancel.from, cancel.timer.cancel, cancel.timer.all], ["Timer cancelled.", "timer", true, false]);
  // One that cannot be set says why and starts nothing; a question about timers is a question.
  const none = (await say("set a timer")).body;
  assert.deepEqual([none.from, none.timer], ["timer", undefined]);
  assert.equal(asked.length, sent);
  assert.equal((await get("/api/glance")).body.lastAnswer, none.answer);
  assert.equal((await say("What is the capital of France, and who invented the egg timer?")).body.from, "general");
  // Nothing was put on the list.
  assert.ok(!(await todos()).some((todo) => /timer/i.test(todo.title)));
});

test("the journal says which way a question went and how long it took, never what was asked or answered", () => {
  assert.match(output, /ask memory in \d+ms days=\d+ written=\d+ lines=\d+ material=\d+ answer=\d+B/);
  assert.match(output, /ask capture in \d+ms/);
  assert.match(output, /ask timer in \d+ms/);
  for (const word of ["Dana", "deadline", "front desk", "ninth", "Lisbon", "stamps", "gate", "pasta"]) assert.ok(!output.includes(word), word);
});

// --- a waiting agent ------------------------------------------------------------------------------------------

test("a waiting agent shows what it asks, word for word, and which answers it takes", async () => {
  panes([pane("w1:p2", "claude", "blocked", screen("claude-bash")), pane("w1:p3", "claude", "working", "✻ Thinking… (esc to interrupt)")]);
  const { status, body } = await get("/api/agents/w1%3Ap2/reply");
  assert.equal(status, 200);
  assert.equal(body.status, "blocked");
  assert.equal(body.summary, "Needs you: approve a command.");
  assert.deepEqual(Object.keys(body.needs).sort(), ["id", "kind", "options", "text"]);
  assert.equal(body.needs.kind, "permission");
  assert.equal(body.needs.text, "Bash command · rm -rf build/ && cargo build --release · Remove the old build output and rebuild");
  assert.deepEqual(body.needs.options, ["yes", "no", "stop"]);
  assert.match(body.needs.id, /^[0-9a-f]{12}$/);
  // Asked again, the same prompt has the same mark; an agent that is not waiting needs nothing.
  assert.equal((await get("/api/agents/w1%3Ap2/reply")).body.needs.id, body.needs.id);
  assert.equal((await get("/api/agents/w1%3Ap3/reply")).body.needs, null);
});

test("yes goes to the pane as the key that prompt takes, only with the mark of the prompt that was looked at", async () => {
  panes([pane("w1:p2", "claude", "blocked", screen("claude-bash"))]);
  const { needs } = (await get("/api/agents/w1%3Ap2/reply")).body;
  // Without the mark, or with another, nothing is sent.
  assert.equal((await post("/api/agents/w1%3Ap2/reply", { choice: "yes" })).status, 409);
  assert.equal((await post("/api/agents/w1%3Ap2/reply", { choice: "yes", prompt: "000000000000" })).status, 409);
  // Continue is not an answer to an approval, and words are still not typed into a dialog.
  const go = await post("/api/agents/w1%3Ap2/reply", { choice: "Continue", prompt: needs.id });
  assert.equal(go.status, 409);
  assert.match(go.body.error, /Continue is not an answer/);
  assert.equal((await post("/api/agents/w1%3Ap2/reply", { choice: "maybe", prompt: needs.id })).status, 400);
  assert.equal((await post("/api/agents/w1%3Ap2/prompt", { text: "Yes" })).status, 409);
  assert.deepEqual(keysSent(), []);
  const yes = await post("/api/agents/w1%3Ap2/reply", { choice: "Yes", prompt: needs.id });
  assert.deepEqual(yes, { status: 200, body: { ok: true, sent: "yes" } });
  assert.deepEqual(keysSent(), [["agent", "send-keys", "w1:p2", "1"]]);
  const no = await post("/api/agents/w1%3Ap2/reply", { choice: "no", prompt: needs.id });
  assert.equal(no.status, 200);
  assert.deepEqual(keysSent().at(-1), ["agent", "send-keys", "w1:p2", "3"]);
  assert.equal((await post("/api/agents/w1%3Ap2/reply", { choice: "stop", prompt: needs.id })).status, 200);
  assert.deepEqual(keysSent().at(-1), ["agent", "send-keys", "w1:p2", "esc"]);
  // The journal has who was answered and how, never the command.
  assert.match(output, /approval: claude in w1:p2 kind=permission choice=yes at \d{4}-/);
  assert.ok(!output.includes("cargo build"));
});

test("a prompt that changed between the look and the answer is not answered", async () => {
  fs.rmSync(herdrCalls, { force: true });
  panes([pane("w1:p2", "claude", "blocked", screen("claude-bash"))]);
  const { needs } = (await get("/api/agents/w1%3Ap2/reply")).body;
  // Another command in the same place.
  panes([pane("w1:p2", "claude", "blocked", screen("claude-bash").replace("rm -rf build/", "rm -rf ~/"))]);
  const changed = await post("/api/agents/w1%3Ap2/reply", { choice: "yes", prompt: needs.id });
  assert.equal(changed.status, 409);
  assert.match(changed.body.error, /asking something else now/);
  // The very same words asked a second time, after the agent went on and stopped again.
  panes([pane("w1:p2", "claude", "blocked", screen("claude-bash"), 7)]);
  assert.equal((await post("/api/agents/w1%3Ap2/reply", { choice: "yes", prompt: needs.id })).status, 409);
  // The agent no longer waiting, or gone.
  panes([pane("w1:p2", "claude", "working", "✻ Thinking… (esc to interrupt)")]);
  const moved = await post("/api/agents/w1%3Ap2/reply", { choice: "yes", prompt: needs.id });
  assert.equal(moved.status, 409);
  assert.match(moved.body.error, /not waiting/);
  panes([]);
  assert.equal((await post("/api/agents/w1%3Ap2/reply", { choice: "yes", prompt: needs.id })).status, 404);
  assert.deepEqual(keysSent(), []);
});

test("a question that wants words takes no yes, and a menu with unknown keys takes nothing", async () => {
  fs.rmSync(herdrCalls, { force: true });
  panes([pane("w1:p4", "hermes", "blocked", screen("hermes-freetext")), pane("w1:p5", "hermes", "blocked", screen("hermes-approval")),
    pane("w1:p6", "claude", "blocked", screen("claude-question")), pane("w1:p7", "codex", "blocked", screen("codex-command"))]);
  const free = (await get("/api/agents/w1%3Ap4/reply")).body.needs;
  assert.equal(free.kind, "question");
  assert.deepEqual(free.options, []);
  const refused = await post("/api/agents/w1%3Ap4/reply", { choice: "yes", prompt: free.id });
  assert.equal(refused.status, 409);
  assert.match(refused.body.error, /can't be answered from the glasses/);
  const menu = (await get("/api/agents/w1%3Ap5/reply")).body.needs;
  assert.deepEqual(menu.options, []);
  for (const choice of ["yes", "no", "stop"]) assert.equal((await post("/api/agents/w1%3Ap5/reply", { choice, prompt: menu.id })).status, 409);
  // A choice of the wearer's own can be stopped, not said yes to.
  const choice = (await get("/api/agents/w1%3Ap6/reply")).body.needs;
  assert.deepEqual(choice.options, ["stop"]);
  assert.equal((await post("/api/agents/w1%3Ap6/reply", { choice: "yes", prompt: choice.id })).status, 409);
  assert.deepEqual(keysSent(), []);
  // Codex is answered with the key it names.
  const codex = (await get("/api/agents/w1%3Ap7/reply")).body.needs;
  assert.equal((await post("/api/agents/w1%3Ap7/reply", { choice: "yes", prompt: codex.id })).status, 200);
  assert.deepEqual(keysSent(), [["agent", "send-keys", "w1:p7", "y"]]);
});
