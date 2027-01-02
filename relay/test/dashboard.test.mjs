import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const relay = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const data = fs.mkdtempSync(path.join(os.tmpdir(), "glasses-dashboard-test-"));
const port = 19000 + Math.floor(Math.random() * 1000);
const base = `http://127.0.0.1:${port}`;
let child;

// A stand-in for the herdr command, so the test does not depend on what is running on this machine.
const herdr = path.join(data, "herdr");
fs.writeFileSync(herdr, `#!/bin/sh
echo "$1" >> "${data}/herdr-asked"
if [ "$1" = "agent" ]; then
  echo '{"result":{"agents":[{"pane_id":"w1:p1","agent":"claude","agent_status":"blocked","terminal_title_stripped":"Fix login"},{"pane_id":"w1:p2","agent":"claude","agent_status":"working","terminal_title_stripped":"Write docs"},{"pane_id":"w1:p3","agent":"claude","agent_status":"done","terminal_title_stripped":"Add tests"},{"pane_id":"w1:p4","agent":"claude","agent_status":"idle","terminal_title_stripped":"Idle one"}]}}'
else
  echo '{}'
fi
`, { mode: 0o755 });

before(async () => {
  child = spawn(process.execPath, ["server.mjs"], {
    cwd: relay,
    env: { ...process.env, GLASSES_RELAY_PORT: String(port), GLASSES_DATA_DIR: data, GLASSES_ORCA: "/nonexistent", GLASSES_HERDR: herdr },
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
  fs.rmSync(data, { recursive: true, force: true });
});

async function request(route, method = "GET", body) {
  const response = await fetch(base + route, {
    method,
    headers: body === undefined ? {} : { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  return { status: response.status, body: await response.json() };
}

test("the glance says that there is a Herdr, and it is looked for once and not at every request", async () => {
  for (let n = 0; n < 5; n++) assert.equal((await request("/api/glance")).body.hasAgents, true);
  const asked = fs.readFileSync(path.join(data, "herdr-asked"), "utf8").split("\n").filter((word) => word === "--version");
  assert.equal(asked.length, 1);
});

const at = (minutes) => new Date(Date.now() + minutes * 60000).toISOString();

test("an empty relay reports a stale, empty dashboard", async () => {
  const { status, body } = await request("/api/dashboard");
  assert.equal(status, 200);
  assert.equal(body.stale, true);
  assert.equal(body.updatedAt, null);
  assert.equal(body.phoneBattery, null);
  assert.equal(body.weather, null);
  assert.deepEqual(body.events, []);
  assert.deepEqual(body.reminders, []);
  assert.equal((await request("/api/glance")).body.nextEvent, "");
});

test("the phone's feed is cleaned, sorted and shown on the glance screen", async () => {
  const saved = await request("/api/dashboard", "PUT", {
    phoneBattery: 81,
    phoneCharging: true,
    events: [
      { title: "Later   review", start: at(180), end: at(240), allDay: false, location: "Room 4" },
      { title: "Design sync", start: at(30), end: at(60), allDay: false },
      { title: "Already over", start: at(-120), end: at(-60), allDay: false },
      { title: "Holiday", start: at(-600), end: at(600), allDay: true },
      { title: "", start: at(10), end: at(20) },
      { title: "No times" },
      { title: "Backwards", start: at(50), end: at(40) },
    ],
  });
  assert.equal(saved.status, 200);
  assert.equal(saved.body.events, 4);

  const { body } = await request("/api/dashboard");
  assert.equal(body.stale, false);
  assert.equal(body.phoneBattery, 81);
  assert.equal(body.phoneCharging, true);
  assert.deepEqual(body.events.map((event) => event.title), ["Holiday", "Design sync", "Later review"]);
  assert.equal(body.events[2].location, "Room 4");

  const glance = (await request("/api/glance")).body;
  assert.match(glance.nextEvent, /^Next: Design sync · /);
  assert.equal(fs.statSync(path.join(data, "dashboard.json")).mode & 0o777, 0o600);
});

test("a meeting in progress is shown as happening now", async () => {
  await request("/api/dashboard", "PUT", {
    events: [{ title: "Standup", start: at(-5), end: at(10), allDay: false }],
  });
  const glance = (await request("/api/glance")).body;
  assert.match(glance.nextEvent, /^Now: Standup until /);
  assert.equal((await request("/api/dashboard")).body.phoneBattery, null);
});

test("reminders the phone already sent appear on the dashboard", async () => {
  await request("/api/reminders", "PUT", {
    items: [{ title: "Later thing", due: at(600) }, { title: "Sooner thing", due: at(60) }, { title: "No date", due: null }],
  });
  const { body } = await request("/api/dashboard");
  assert.deepEqual(body.reminders.map((item) => item.title), ["Sooner thing", "Later thing", "No date"]);
});

test("a bad battery value is refused and the stored feed is kept", async () => {
  for (const phoneBattery of [101, -1, 50.5, "80"]) {
    assert.equal((await request("/api/dashboard", "PUT", { phoneBattery, events: [] })).status, 400);
  }
  assert.equal((await request("/api/dashboard")).body.events.length, 1);
});

test("weather is shown while fresh and dropped when old or malformed", async () => {
  const weather = { temperature: 64, unit: "F", condition: "Mostly  Clear", high: 68, low: 54, symbol: "sun.max", at: at(-10) };
  assert.equal((await request("/api/dashboard", "PUT", { events: [], weather })).status, 200);
  assert.deepEqual((await request("/api/dashboard")).body.weather, { ...weather, condition: "Mostly Clear", rainStart: null, rainEnd: null, rainBars: null, sunset: null, place: "" });
  assert.equal((await request("/api/glance")).body.weather, "64°F Mostly Clear · H 68° L 54°");

  await request("/api/dashboard", "PUT", { events: [], weather: { ...weather, high: null, low: null } });
  assert.equal((await request("/api/glance")).body.weather, "64°F Mostly Clear");

  await request("/api/dashboard", "PUT", { events: [], weather: { ...weather, at: at(-240) } });
  assert.equal((await request("/api/dashboard")).body.weather, null);
  assert.equal((await request("/api/glance")).body.weather, "");

  for (const bad of [{ ...weather, unit: "K" }, { ...weather, temperature: "64" }, { ...weather, at: "soon" }, "sunny"]) {
    await request("/api/dashboard", "PUT", { events: [], weather: bad });
    assert.equal((await request("/api/dashboard")).body.weather, null);
  }
});

test("rain on the way replaces the day's range on the weather line", async () => {
  const weather = { temperature: 61, unit: "F", condition: "Cloudy", high: 66, low: 50, symbol: "cloud", at: at(-5) };
  await request("/api/dashboard", "PUT", { events: [], weather: { ...weather, rainStart: at(14.5), rainEnd: at(40) } });
  assert.equal((await request("/api/glance")).body.weather, "Rain in 15 min · 61°F");

  await request("/api/dashboard", "PUT", { events: [], weather: { ...weather, rainStart: at(-10), rainEnd: at(19.5) } });
  assert.equal((await request("/api/glance")).body.weather, "Rain stops in 20 min · 61°F");

  await request("/api/dashboard", "PUT", { events: [], weather: { ...weather, rainStart: at(-30), rainEnd: at(-5) } });
  assert.equal((await request("/api/glance")).body.weather, "61°F Cloudy · H 66° L 50°");
});

test("travel time turns the next event into a time to leave", async () => {
  const event = { title: "Dentist", allDay: false, location: "12 High St" };
  await request("/api/dashboard", "PUT", { events: [{ ...event, start: at(44.5), end: at(90), travelMinutes: 20 }] });
  assert.equal((await request("/api/glance")).body.nextEvent, "Leave in 20 min · Dentist");

  await request("/api/dashboard", "PUT", { events: [{ ...event, start: at(20), end: at(60), travelMinutes: 20 }] });
  assert.match((await request("/api/glance")).body.nextEvent, /^Leave now · Dentist at /);

  await request("/api/dashboard", "PUT", { events: [{ ...event, start: at(300), end: at(360), travelMinutes: 20 }] });
  assert.match((await request("/api/glance")).body.nextEvent, /^Next: Dentist · /);

  await request("/api/dashboard", "PUT", { events: [{ ...event, start: at(30), end: at(60), travelMinutes: "soon" }] });
  assert.match((await request("/api/glance")).body.nextEvent, /^Next: Dentist · /);
});

test("the dashboard says which agents need the wearer", async () => {
  const { body } = await request("/api/dashboard");
  assert.deepEqual(body.agents, { needsYou: ["Fix login"], done: ["Add tests"], working: 1, total: 4 });
  const glance = (await request("/api/glance")).body;
  assert.match(glance.agents, /^Needs you: Fix login/);
  assert.match(glance.agents, /Working: 1/);
});

test("today's meetings, the hour's rain and sunset go to the glasses as times, not words", async () => {
  // Only meaningful while "today" has room for a meeting an hour on.
  if (new Date(Date.now() + 90 * 60000).toDateString() !== new Date().toDateString()) return;
  await request("/api/dashboard", "PUT", {
      events: [
        { title: "Roadmap review", start: at(30), end: at(60), allDay: false, travelMinutes: 10 },
        { title: "Holiday", start: at(-60), end: at(600), allDay: true },
        { title: "Next week", start: at(7 * 1440), end: at(7 * 1440 + 30), allDay: false },
      ],
      weather: { temperature: 58, unit: "F", condition: "Rain", symbol: "cloud.rain", at: at(0), rainBars: "000259986300", sunset: at(45) },
  });
  const glance = (await request("/api/glance")).body;
  assert.deepEqual(glance.agenda.map((entry) => entry.title), ["Roadmap review"]);
  assert.equal(Date.parse(glance.agenda[0].start) - Date.parse(glance.agenda[0].leaveBy), 15 * 60000);
  assert.equal(glance.rain.bars, "000259986300");
  assert.ok(!Number.isNaN(Date.parse(glance.sunset)));
  // A dry hour, or bars that are not twelve digits, is no rain at all.
  for (const rainBars of ["000000000000", "12", 7]) {
    await request("/api/dashboard", "PUT", { events: [], weather: { temperature: 58, unit: "F", condition: "Rain", symbol: "cloud.rain", at: at(0), rainBars } });
    const dry = (await request("/api/glance")).body;
    assert.equal(dry.rain, null);
    assert.deepEqual(dry.agenda, []);
    assert.equal(dry.sunset, "");
  }
});

test("one request brings the glance, the agents and the latest meetings, and says in a word that nothing changed", async () => {
  const plain = (await request("/api/glance")).body;
  assert.equal(plain.mark, undefined);
  assert.equal(plain.agentList, undefined);
  const weatherAt = new Date(Date.now() - 40 * 60000).toISOString();
  await request("/api/dashboard", "PUT", { weather: { temperature: 61, unit: "F", condition: "Clear", at: weatherAt }, events: [] });
  const first = (await request("/api/glance?with=agents,recent")).body;
  assert.deepEqual(first.agentList, (await request("/api/agents")).body.agents);
  assert.deepEqual(first.recentMeetings, (await request("/api/recent")).body.meetings);
  assert.match(first.mark, /^[0-9a-f]{16}$/);
  assert.equal(first.told.weather, weatherAt);
  assert.ok(Date.now() - Date.parse(first.told.calendar) < 60000);
  assert.deepEqual((await request(`/api/glance?with=agents,recent&mark=${first.mark}`)).body, { same: true, mark: first.mark });
  await request("/api/dashboard", "PUT", { weather: { temperature: 62, unit: "F", condition: "Clear", at: weatherAt }, events: [] });
  const second = (await request(`/api/glance?with=agents,recent&mark=${first.mark}`)).body;
  assert.equal(second.same, undefined);
  assert.notEqual(second.mark, first.mark);
  assert.match(second.weather, /^62/);
});
