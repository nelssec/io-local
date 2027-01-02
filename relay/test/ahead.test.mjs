import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { fitLine, openPromises, prepMaterial, sameJob } from "../ahead.mjs";

// The morning briefing, the nudges and the card before a meeting, from made-up days in a scratch folder, with
// a stand-in for Claude so that nothing leaves this machine and no real day is read.
const relay = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const data = fs.mkdtempSync(path.join(os.tmpdir(), "glasses-ahead-test-"));
const port = 23000 + Math.floor(Math.random() * 1000);
const base = `http://127.0.0.1:${port}`;
let child;
let claude;
// What Claude was sent, in the order asked.
const asked = [];

const back = (days) => {
  const d = new Date();
  d.setDate(d.getDate() - days);
  d.setHours(12, 0, 0, 0);
  return d;
};
const localDay = (d) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
const today = localDay(new Date());
const bytes = (line) => Buffer.byteLength(line);
const long = "Sign the vendor contract with Northwind before the ninth of January, because legal will not let anything ship without it and Dana is waiting";

const memory = (when, parts) => ({
  day: localDay(when), stamp: "seed", at: when.toISOString(), sessions: 1, heard: 4, headline: "A made-up day", brief: "Made up.",
  working: [], necessary: [], mine: [], others: [], highlights: [], people: [], threads: [], moments: [], ...parts,
});

function seed() {
  fs.mkdirSync(path.join(data, "meetings"), { recursive: true });
  fs.mkdirSync(path.join(data, "memory"), { recursive: true });
  const keep = (when, parts) => fs.writeFileSync(path.join(data, "memory", `day-${localDay(when)}.json`), JSON.stringify(memory(when, parts)));
  keep(back(1), {
    necessary: [{ what: "Get the vendor contract signed", why: "legal blocks shipping", when: "January 9" }],
    mine: [{ task: "Order the demo units", due: "", from: "Dana" }],
  });
  keep(back(3), {
    necessary: [{ what: "Get the vendor contract signed", why: "legal blocks shipping", when: "January 9" }],
    mine: [
      { task: "Send Sam the capacity numbers", due: "Monday", from: "Sam" },
      { task: "Book the venue for the offsite", due: "", from: "Launch planning" },
    ],
    others: [{ who: "Dana", task: "Chase the hardware quote", due: "" }],
    highlights: [{ kind: "decision", text: "Launch planning: the pilot starts with twelve units" }],
    people: [{ name: "Sam", note: "Waiting on the capacity numbers" }, { name: "Dana", note: "Driving the contract" }],
    moments: [{ time: "14:00", title: "Launch planning", gist: "Deadline and pilot size settled." }],
  });
  keep(back(5), {
    mine: [{ task: "Renew the passport", due: "", from: "" }, { task: "Return the borrowed projector", due: "", from: "" }],
  });
  fs.writeFileSync(path.join(data, "todos.json"), JSON.stringify([
    { title: "Call the plumber about Thursday", due: new Date(Date.now() + 60000).toISOString(), from: "said", at: back(1).toISOString() },
    { title: "Send Sam the capacity numbers", due: null, from: "Launch planning", at: back(3).toISOString() },
  ]));
  fs.writeFileSync(path.join(data, "todos-done.json"), JSON.stringify([{ title: "Book the offsite venue", at: back(1).toISOString() }]));
}

function reply(body) {
  const system = typeof body.system === "string" ? body.system : body.system.map((block) => block.text).join("");
  const given = body.messages.at(-1).content;
  let lines = [];
  if (system.includes("morning briefing")) lines = ["Get the vendor contract signed by January 9", long, "Call the plumber about Thursday"];
  else if (system.includes("has not done")) lines = given.split("\n").map((line) => "Still open: " + line.replace(/^\d+\.\s*/, ""));
  else if (system.includes("walk into a meeting")) lines = ["Decided: the pilot starts with twelve units", "Dana owes you the hardware quote", long, "A fourth line that is one too many"];
  return {
    id: "msg_test", type: "message", role: "assistant", model: body.model, content: [{ type: "text", text: JSON.stringify({ lines }) }],
    stop_reason: "end_turn", stop_sequence: null, usage: { input_tokens: 10, output_tokens: 10 },
  };
}

async function get(route) {
  const response = await fetch(base + route);
  return { status: response.status, body: await response.json() };
}

async function send(method, route, body) {
  const response = await fetch(base + route, { method, headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
  return { status: response.status, body: await response.json() };
}

before(async () => {
  seed();
  claude = await new Promise((resolve) => {
    const server = http.createServer((request, response) => {
      const chunks = [];
      request.on("data", (chunk) => chunks.push(chunk));
      request.on("end", () => {
        const sent = JSON.parse(Buffer.concat(chunks).toString("utf8"));
        asked.push(sent);
        response.writeHead(200, { "content-type": "application/json" });
        response.end(JSON.stringify(reply(sent)));
      });
    });
    server.listen(0, "127.0.0.1", () => resolve(server));
  });
  const env = { ...process.env };
  for (const name of ["ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_PROFILE", "ANTHROPIC_FEDERATION_RULE_ID"]) delete env[name];
  child = spawn(process.execPath, ["server.mjs"], {
    cwd: relay,
    env: {
      ...env, GLASSES_RELAY_PORT: String(port), GLASSES_DATA_DIR: data, GLASSES_ORCA: "/nonexistent", GLASSES_HERDR: "/nonexistent",
      GLASSES_WHISPER_URL: "http://127.0.0.1:9", GLASSES_VOICE_MODELS: path.join(data, "no-models"),
      ANTHROPIC_BASE_URL: `http://127.0.0.1:${claude.address().port}`, ANTHROPIC_API_KEY: "test-key-not-real",
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  let output = "";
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

// --- what is worked out without anyone being asked -----------------------------------------------------------

test("a line is cut to what the lens holds, counted in bytes", () => {
  assert.equal(fitLine("Call Dana"), "Call Dana");
  assert.ok(bytes(fitLine(long)) <= 120);
  const accented = "Réserver le café préféré de Zoë près de la gare, déjà noté à côté du théâtre, ".repeat(3);
  assert.ok(accented.slice(0, 120).length === 120 && bytes(accented.slice(0, 120)) > 120);
  assert.ok(bytes(fitLine(accented)) <= 120);
});

test("the same job told twice is one job, and a different one is not", () => {
  assert.ok(sameJob("Book the venue for the offsite", "Book the offsite venue"));
  assert.ok(sameJob("Send Sam the capacity numbers", "send sam capacity numbers by Monday"));
  assert.ok(!sameJob("Send Sam the capacity numbers", "Send Dana the signed contract"));
  assert.ok(!sameJob("Call Sam", "Send Sam the capacity numbers"));
});

test("a promise is open after a whole day and 24 hours, and one put off comes back a day later", () => {
  const days = [memory(back(1), { mine: [{ task: "Order the demo units", due: "", from: "" }] }),
    memory(back(3), { mine: [{ task: "Renew the passport", due: "", from: "" }] })];
  const open = openPromises(days);
  assert.deepEqual(open.map((one) => one.text), ["Renew the passport"]);
  const at = (hours) => new Date(Date.now() - hours * 3600000).toISOString();
  const settled = (action, hours) => ({ [open[0].id]: { action, at: at(hours), text: "Renew the passport" } });
  assert.equal(openPromises(days, { settled: settled("later", 2) }).length, 0);
  assert.equal(openPromises(days, { settled: settled("later", 25) }).length, 1);
  assert.equal(openPromises(days, { settled: settled("drop", 400) }).length, 0);
});

test("a calendar title that says nothing is matched by its people alone", () => {
  const days = [memory(back(3), { highlights: [{ kind: "decision", text: "The weekly numbers go to Sam" }] })];
  assert.equal(prepMaterial("Weekly sync", [], days, []).lines, 0);
  assert.equal(prepMaterial("Weekly sync", ["Sam Okafor"], days, []).lines, 1);
  assert.equal(prepMaterial("Weekly sync", ["sam@example.com"], days, []).lines, 0);
});

// --- the routes -----------------------------------------------------------------------------------------------

test("the briefing is what is necessary, the first event and the weather, written once and kept", async () => {
  const start = new Date(Date.now() + 60000).toISOString();
  const feed = await send("PUT", "/api/dashboard", {
    events: [{ title: "Standup with Priya", start, end: new Date(Date.now() + 120000).toISOString(), allDay: false }],
    weather: { temperature: 54, unit: "F", condition: "Cloudy", high: 58, low: 47, symbol: "cloud", at: new Date().toISOString() },
    phoneBattery: 80, phoneCharging: false,
  });
  assert.equal(feed.status, 200);
  const first = await get(`/api/briefing/${today}`);
  assert.equal(first.status, 200);
  assert.equal(first.body.lines.length, 5);
  assert.equal(first.body.lines[0], "Get the vendor contract signed by January 9");
  assert.equal(first.body.lines[2], "Call the plumber about Thursday");
  assert.match(first.body.lines[3], /^First: Standup with Priya · /);
  assert.equal(first.body.lines[4], "54°F Cloudy · H 58° L 47°");
  for (const line of first.body.lines) assert.ok(bytes(line) <= 120, line);
  assert.ok(!Number.isNaN(Date.parse(first.body.written)));
  // Claude was given what is necessary and what is due, and nothing from the calendar.
  assert.equal(asked.length, 1);
  const given = asked[0].messages.at(-1).content;
  assert.match(given, /Get the vendor contract signed \(January 9\): legal blocks shipping/);
  assert.match(given, /Order the demo units/);
  assert.match(given, /Call the plumber about Thursday/);
  assert.ok(!given.includes("Send Sam"));
  assert.ok(!JSON.stringify(asked[0]).includes("Standup"));
  assert.deepEqual(await get(`/api/briefing/${today}`), first);
  assert.equal(asked.length, 1);
  assert.ok(fs.existsSync(path.join(data, "memory", `briefing-${today}.json`)));
});

test("a day with nothing to say has no briefing, and Claude is not asked", async () => {
  const before = asked.length;
  const empty = await get("/api/briefing/2020-03-04");
  assert.deepEqual(empty.body.lines, []);
  assert.equal(asked.length, before);
  assert.ok(!fs.existsSync(path.join(data, "memory", "briefing-2020-03-04.json")));
  assert.equal((await get("/api/briefing/2026-13-45")).status, 400);
});

test("what was promised a day ago and not ticked off is still open, three at most", async () => {
  const before = asked.length;
  const { status, body } = await get("/api/nudges");
  assert.equal(status, 200);
  // Yesterday's is too new, and the venue was ticked off under other words.
  assert.deepEqual(body.nudges.map((one) => one.what), [
    "Still open: Send Sam the capacity numbers", "Still open: Get the vendor contract signed", "Still open: Renew the passport",
  ]);
  assert.equal(body.nudges[0].who, "Sam");
  assert.equal(body.nudges[1].who, undefined);
  for (const one of body.nudges) {
    assert.match(one.id, /^[0-9a-f]{12}$/);
    assert.ok(Date.now() - Date.parse(one.since) >= 48 * 3600000);
    assert.ok(bytes(one.what) <= 120);
  }
  assert.equal(asked.length, before + 1);
  // The wording is kept: asking again does not ask Claude again.
  assert.deepEqual((await get("/api/nudges")).body, body);
  assert.equal(asked.length, before + 1);
});

test("a nudge is answered done, later or drop, and done ticks the to-do off", async () => {
  const [sam, contract, passport] = (await get("/api/nudges")).body.nudges;
  assert.equal((await send("POST", `/api/nudges/${sam.id}`, { action: "maybe" })).status, 400);
  assert.equal((await send("POST", "/api/nudges/0123456789ab", { action: "done" })).status, 404);
  const later = await send("POST", `/api/nudges/${contract.id}`, { action: "later" });
  assert.equal(later.status, 200);
  // The next one down takes its place.
  assert.deepEqual(later.body.nudges.map((one) => one.what), [sam.what, passport.what, "Still open: Return the borrowed projector"]);
  const dropped = await send("POST", `/api/nudges/${passport.id}`, { action: "drop" });
  assert.deepEqual(dropped.body.nudges.map((one) => one.id), [sam.id, later.body.nudges[2].id]);
  const done = await send("POST", `/api/nudges/${sam.id}`, { action: "done" });
  assert.deepEqual(done.body.nudges.map((one) => one.what), ["Still open: Return the borrowed projector"]);
  assert.deepEqual((await get("/api/todos")).body.todos.map((t) => t.title), ["Call the plumber about Thursday"]);
  // Answered once, it cannot be answered again.
  assert.equal((await send("POST", `/api/nudges/${sam.id}`, { action: "drop" })).status, 404);
});

test("a to-do ticked off on the glasses closes the promise it was", async () => {
  await send("POST", "/api/todos/done", { title: "Return the projector we borrowed" });
  assert.deepEqual((await get("/api/nudges")).body.nudges, []);
});

test("the phone is told what was ticked off lately, to complete the same in Apple Reminders", async () => {
  const { todos, done } = (await get("/api/todos")).body;
  assert.ok(done.some((one) => one.title === "Return the projector we borrowed" && Date.parse(one.at) > Date.now() - 60000));
  assert.ok(!todos.some((one) => one.title === "Return the projector we borrowed"));
});

test("before a meeting: what was kept about it and its people, three lines at most", async () => {
  const before = asked.length;
  const start = new Date(Date.now() + 600000).toISOString();
  const { status, body } = await send("POST", "/api/prep", { title: "Launch planning", start, people: ["Dana Whitfield", "dana@example.com"] });
  assert.equal(status, 200);
  assert.equal(body.lines.length, 3);
  assert.deepEqual(body.lines.slice(0, 2), ["Decided: the pilot starts with twelve units", "Dana owes you the hardware quote"]);
  for (const line of body.lines) assert.ok(bytes(line) <= 120, line);
  assert.equal(asked.length, before + 1);
  const given = asked.at(-1).messages.at(-1).content;
  assert.match(given, /decision: Launch planning: the pilot starts with twelve units/);
  assert.match(given, /Dana said they would: Chase the hardware quote/);
  // Nothing about the capacity numbers: that was Sam's, and Sam is not in this meeting.
  assert.ok(!given.includes("capacity"));
});

test("a meeting nothing was kept about gets no lines, and Claude is not asked", async () => {
  const before = asked.length;
  const start = new Date(Date.now() + 600000).toISOString();
  assert.deepEqual((await send("POST", "/api/prep", { title: "Dentist", start })).body, { lines: [] });
  assert.deepEqual((await send("POST", "/api/prep", { title: "Weekly sync", start, people: ["Priya Raman"] })).body, { lines: [] });
  assert.equal(asked.length, before);
  assert.equal((await send("POST", "/api/prep", { start })).status, 400);
  assert.equal((await send("POST", "/api/prep", { title: "Dentist", start: "soon" })).status, 400);
});
