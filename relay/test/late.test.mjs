import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { AHEAD_MS, OLDEST_MS, alreadyPassed, byTime, conversationAt, recordedAt, sessionAt, unwrittenFrom } from "../late.mjs";

// Audio that says when it was recorded, and audio that arrives late: the rules by themselves, then the routes
// on a scratch relay with stand-ins for the speech server and for Claude, so nothing leaves this machine.

const NOW = Date.parse("2026-12-25T12:00:00.000Z");
const iso = (ms) => new Date(ms).toISOString();

test("a recorded time is believed only when it is a time, not far in the past and not in the future", () => {
  assert.equal(recordedAt("2026-12-25T11:00:00Z", NOW), "2026-12-25T11:00:00.000Z");
  assert.equal(recordedAt("2026-12-25T03:00:00.250-08:00", NOW), "2026-12-25T11:00:00.250Z");
  assert.equal(recordedAt(iso(NOW + AHEAD_MS - 1000), NOW), iso(NOW + AHEAD_MS - 1000));
  assert.equal(recordedAt(iso(NOW + AHEAD_MS + 1000), NOW), null);
  assert.equal(recordedAt(iso(NOW - OLDEST_MS + 1000), NOW), iso(NOW - OLDEST_MS + 1000));
  assert.equal(recordedAt(iso(NOW - OLDEST_MS - 1000), NOW), null);
  for (const bad of [null, undefined, "", "yesterday", "1766664000000", "2026-12-25", "2026-13-45T99:99:99Z", 5, {}]) {
    assert.equal(recordedAt(bad, NOW), null);
  }
});

test("lines are ordered by when they were said, and by piece number where the times are the same", () => {
  const lines = [
    { seq: 4, at: iso(NOW), text: "d" }, { seq: 9, at: iso(NOW - 3000), text: "a" },
    { seq: 2, at: iso(NOW - 1000), text: "c" }, { seq: 1, at: iso(NOW - 1000), text: "b" },
  ];
  assert.deepEqual(lines.sort(byTime).map((line) => line.text), ["a", "b", "c", "d"]);
  // Lines of one piece share a time and a number, and stay in the order spoken.
  const piece = [{ seq: 3, at: iso(NOW), text: "one" }, { seq: 3, at: iso(NOW), text: "two" }, { seq: 3, at: iso(NOW), text: "three" }];
  assert.deepEqual([...piece].sort(byTime).map((line) => line.text), ["one", "two", "three"]);
});

test("the write-ups' place is kept by time, so a line that arrives late for an earlier stretch does not move it", () => {
  const lines = [0, 1, 2, 3, 4].map((n) => ({ seq: n, at: iso(NOW + n * 60000), text: String(n) }));
  // Before any time was kept, the count is used, as it was.
  assert.equal(unwrittenFrom(lines, { written: 3 }), 3);
  assert.equal(unwrittenFrom(lines, {}), 0);
  assert.equal(unwrittenFrom(lines, { written: 99 }), 5);
  // Three were written up; then one arrives that was said between the first and the second.
  const mark = { written: 3, writtenTo: lines[2].at };
  assert.equal(unwrittenFrom(lines, mark), 3);
  const late = { seq: 9, at: iso(NOW + 30000), text: "late", late: true };
  const more = [...lines, late].sort(byTime);
  assert.equal(more[1], late);
  // By count the place would now point at a line already written; by time it still points at the first unwritten.
  assert.equal(more[3].text, "2");
  assert.equal(more[unwrittenFrom(more, mark)].text, "3");
  assert.equal(alreadyPassed(late.at, mark), true);
  assert.equal(alreadyPassed(lines[3].at, mark), false);
  assert.equal(alreadyPassed(late.at, {}), false);
  // One that lands after the mark is simply next.
  const after = [...lines, { seq: 9, at: iso(NOW + 150000), text: "between 2 and 3" }].sort(byTime);
  assert.equal(after[unwrittenFrom(after, mark)].text, "between 2 and 3");
  assert.equal(unwrittenFrom([], mark), 0);
});

test("a late piece goes to the all-day session that was running when it was recorded", () => {
  const sessions = [
    { id: "today", kind: "ambient", started: iso(NOW - 3600000), ended: null },
    { id: "morning", kind: "ambient", started: iso(NOW - 6 * 3600000), ended: iso(NOW - 4 * 3600000) },
    { id: "handmade", kind: "meeting", started: iso(NOW - 5 * 3600000), ended: iso(NOW - 4.5 * 3600000) },
    { id: "lastweek", kind: "ambient", started: iso(NOW - 7 * 86400000), ended: iso(NOW - 6.9 * 86400000) },
  ];
  assert.equal(sessionAt(iso(NOW - 60000), sessions, "today"), "today");
  assert.equal(sessionAt(iso(NOW - 5 * 3600000), sessions, "today"), "morning");
  // Between two sessions: the one before it.
  assert.equal(sessionAt(iso(NOW - 3.5 * 3600000), sessions, "today"), "morning");
  // Nothing was listening within a day before it: the one the phone named.
  assert.equal(sessionAt(iso(NOW - 3 * 86400000), sessions, "today"), "today");
  assert.equal(sessionAt(iso(NOW - 60000), [], "named"), "named");
});

test("a late line finds the write-up of the conversation it was part of", () => {
  const gap = 5 * 60000;
  const records = [
    { id: "talk", heardBy: "day", started: iso(NOW - 3600000), ended: iso(NOW - 3000000) },
    { id: "other", heardBy: "another-day", started: iso(NOW - 3600000), ended: iso(NOW - 3000000) },
    { id: "open", heardBy: "day", started: iso(NOW - 600000), ended: null },
  ];
  assert.equal(conversationAt(iso(NOW - 3300000), records, "day", gap), "talk");
  assert.equal(conversationAt(iso(NOW - 3000000 + gap - 1000), records, "day", gap), "talk");
  assert.equal(conversationAt(iso(NOW - 3000000 + gap + 1000), records, "day", gap), null);
  assert.equal(conversationAt(iso(NOW - 3300000), records, "nobody", gap), null);
});

// --- the routes ---------------------------------------------------------------------------------------------

const relay = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const data = fs.mkdtempSync(path.join(os.tmpdir(), "glasses-late-test-"));
const port = 24000 + Math.floor(Math.random() * 1000);
const base = `http://127.0.0.1:${port}`;
let child;
let whisper;
let claude;
let output = "";
const toHear = [];
// What Claude was asked for, by the kind of asking.
const asked = [];

function reply(body) {
  const system = typeof body.system === "string" ? body.system : (body.system || []).map((block) => block.text).join("");
  let text = "NONE";
  if (system.includes("You write up meetings")) {
    asked.push("write-up");
    text = JSON.stringify({ title: "Planning the spring launch", point: [{ text: "The launch was planned.", lines: [1] }], summary: [], decisions: [], tasks: [], questions: [] });
  } else if (system.includes("list what the wearer")) {
    asked.push("to-dos");
    text = "{\"todos\": []}";
  } else asked.push("other");
  return {
    id: "msg_test", type: "message", role: "assistant", model: body.model, content: [{ type: "text", text }], stop_reason: "end_turn", stop_sequence: null,
    usage: { input_tokens: 10, output_tokens: 10, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 },
  };
}

function listen(handler) {
  return new Promise((resolve) => {
    const server = http.createServer((request, response) => {
      const chunks = [];
      request.on("data", (chunk) => chunks.push(chunk));
      request.on("end", () => {
        const body = Buffer.concat(chunks);
        const made = handler(body);
        // A long write-up is asked for as a stream: the same message, an event at a time.
        if (made.type === "message" && /"stream":\s*true/.test(body.toString("latin1"))) {
          const { content, stop_reason, ...start } = made;
          const events = [
            ["message_start", { type: "message_start", message: { ...start, content: [], stop_reason: null } }],
            ["content_block_start", { type: "content_block_start", index: 0, content_block: { type: "text", text: "" } }],
            ["content_block_delta", { type: "content_block_delta", index: 0, delta: { type: "text_delta", text: content[0].text } }],
            ["content_block_stop", { type: "content_block_stop", index: 0 }],
            ["message_delta", { type: "message_delta", delta: { stop_reason, stop_sequence: null }, usage: { output_tokens: 10 } }],
            ["message_stop", { type: "message_stop" }],
          ];
          response.writeHead(200, { "content-type": "text/event-stream" });
          response.end(events.map(([name, event]) => `event: ${name}\ndata: ${JSON.stringify(event)}\n\n`).join(""));
          return;
        }
        response.writeHead(200, { "content-type": "application/json" });
        response.end(JSON.stringify(made));
      });
    });
    server.listen(0, "127.0.0.1", () => resolve(server));
  });
}

// Half a second of a 440 Hz tone, as the phone sends audio: 16 kHz, one channel, 16 bits.
function tone() {
  const samples = 8000;
  const file = Buffer.alloc(44 + samples * 2);
  file.write("RIFF", 0); file.writeUInt32LE(36 + samples * 2, 4); file.write("WAVEfmt ", 8);
  file.writeUInt32LE(16, 16); file.writeUInt16LE(1, 20); file.writeUInt16LE(1, 22);
  file.writeUInt32LE(16000, 24); file.writeUInt32LE(32000, 28); file.writeUInt16LE(2, 32); file.writeUInt16LE(16, 34);
  file.write("data", 36); file.writeUInt32LE(samples * 2, 40);
  for (let i = 0; i < samples; i += 1) file.writeInt16LE(Math.round(Math.sin((i * 2 * Math.PI * 440) / 16000) * 9000), 44 + i * 2);
  return file;
}

async function start() {
  const env = { ...process.env };
  for (const name of ["ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_PROFILE", "ANTHROPIC_FEDERATION_RULE_ID"]) delete env[name];
  output = "";
  child = spawn(process.execPath, ["server.mjs"], {
    cwd: relay,
    env: {
      ...env, GLASSES_RELAY_PORT: String(port), GLASSES_DATA_DIR: data, GLASSES_ORCA: "/nonexistent", GLASSES_HERDR: "/nonexistent",
      GLASSES_VOICE_MODELS: path.join(data, "no-models"), GLASSES_LATE_SETTLE_MS: "0",
      GLASSES_WHISPER_URL: `http://127.0.0.1:${whisper.address().port}`,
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
}

// The relay looks for conversations to write up a few seconds after it starts, and then once a minute.
async function restart() {
  const gone = new Promise((resolve) => child.once("exit", resolve));
  child.kill("SIGTERM");
  await gone;
  await start();
}

before(async () => {
  whisper = await listen(() => ({ text: toHear.shift() ?? "" }));
  claude = await listen((body) => reply(JSON.parse(body.toString("utf8"))));
  await start();
});

after(() => {
  child?.kill("SIGTERM");
  whisper?.close();
  claude?.close();
  fs.rmSync(data, { recursive: true, force: true });
});

const get = async (route) => (await fetch(base + route)).json();
const json = async (route, body) => (await fetch(base + route, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) })).json();
async function piece(id, hears, query = "") {
  toHear.push(hears);
  const response = await fetch(`${base}/api/meetings/${id}/audio${query}`, { method: "POST", headers: { "content-type": "audio/wav" }, body: tone() });
  return { status: response.status, body: await response.json() };
}
const ago = (minutes) => new Date(Date.now() - minutes * 60000).toISOString();
// The relay's own lines, without the one it writes for each request.
const journal = () => output.replace(/^(GET|POST|PUT|DELETE) .*\n/gm, "");
const until = async (what, check) => {
  const deadline = Date.now() + 15_000;
  for (;;) {
    const found = await check();
    if (found) return found;
    if (Date.now() > deadline) throw new Error(`${what}: not within 15 s\n${journal()}`);
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
};

let day;

test("a piece that says when it was recorded lands between its neighbours, and a late one leaves no mark but its words", async () => {
  day = await json("/api/meetings", { kind: "ambient" });
  const first = await piece(day.id, "The first thing said.", `?seq=0&at=${encodeURIComponent(ago(50))}`);
  assert.equal(first.status, 200);
  assert.equal(first.body.late, undefined);
  const third = await piece(day.id, "The third thing said.", "?seq=1");
  assert.equal(third.body.segments, 2);

  const before = asked.length;
  const late = await piece(day.id, "Hey Claude, what is the second thing said?", `?at=${encodeURIComponent(ago(20))}&late=1`);
  assert.equal(late.status, 200);
  assert.deepEqual([late.body.late, late.body.session, late.body.note, late.body.pushes, late.body.reminders, late.body.timers],
    [true, day.id, null, [], [], []]);
  // Nobody was asked for a note, a card or an answer on account of it.
  assert.equal(asked.length, before);

  const kept = await get(`/api/meetings/${day.id}`);
  assert.deepEqual(kept.segments.map((line) => line.text), ["The first thing said.", "Hey Claude, what is the second thing said?", "The third thing said."]);
  assert.deepEqual(kept.segments.map((line) => Boolean(line.late)), [false, true, false]);
  assert.ok(Math.abs(Date.parse(kept.segments[1].at) - Date.parse(ago(20))) < 5000);
  // A question in a late piece is not answered, now or with the next piece.
  assert.deepEqual(kept.notes.filter((note) => /second/i.test(note.text)), []);

  // late=1 with no time, or one that cannot be believed, is a piece like any other, kept at the time it came.
  const odd = await piece(day.id, "The fourth thing said.", "?late=1&at=tomorrow");
  assert.equal(odd.body.late, undefined);
  assert.equal((await get(`/api/meetings/${day.id}`)).segments.at(-1).text, "The fourth thing said.");
  // The journal has the routes and no words.
  assert.ok(!/thing said|Hey Claude/.test(output));
});

test("a sentence for the cards is kept at the time it began", async () => {
  toHear.push("Said a little while before it arrived.");
  const when = ago(1);
  const response = await fetch(`${base}/api/proactive?meeting=${day.id}&at=${encodeURIComponent(when)}`, { method: "POST", headers: { "content-type": "audio/wav" }, body: tone() });
  assert.equal(response.status, 200);
  assert.equal((await response.json()).kept, true);
  const kept = (await get(`/api/meetings/${day.id}`)).segments;
  const line = kept.find((one) => one.text === "Said a little while before it arrived.");
  assert.equal(line.at, new Date(when).toISOString());
  // In its place by time: every line is at or after the one before it.
  assert.deepEqual(kept.map((one) => Date.parse(one.at)), kept.map((one) => Date.parse(one.at)).sort((a, b) => a - b));
});

test("a conversation that arrived late is written up, and written up again when more of it arrives; the place in the day is kept", async () => {
  const talk = (n) => `Part ${n} of the plan. ` + "We went through the launch dates and who owns each piece of the work, one by one. ".repeat(6);
  for (const [n, minutes] of [[1, 180], [3, 178], [4, 177]]) {
    const sent = await piece(day.id, talk(n), `?at=${encodeURIComponent(ago(minutes))}&late=1`);
    assert.equal(sent.body.late, true);
  }
  asked.length = 0;
  await restart();
  const record = await until("the write-up", async () => {
    const rows = (await get("/api/meetings")).meetings.filter((m) => m.kind !== "ambient" && m.hasSummary);
    return rows.length ? get(`/api/meetings/${rows[0].id}`) : null;
  });
  assert.equal(record.heardBy, day.id);
  assert.equal(record.title, "Planning the spring launch");
  assert.equal(record.segments.length, 3);
  // The place is a time now, and it has moved past everything that is over.
  const marked = await until("the place", async () => {
    const session = await get(`/api/meetings/${day.id}`);
    return session.writtenTo && Date.parse(session.writtenTo) > Date.parse(ago(60)) ? session : null;
  });
  assert.ok(asked.filter((kind) => kind === "write-up").length >= 1);

  // The piece between the first and the third turns up afterwards.
  asked.length = 0;
  const missing = await piece(day.id, talk(2), `?at=${encodeURIComponent(ago(179))}&late=1`);
  assert.equal(missing.body.late, true);
  assert.equal(asked.length, 0);
  const reopened = await get(`/api/meetings/${record.id}`);
  assert.equal(reopened.stale, true);
  assert.deepEqual(reopened.segments.map((line) => line.text.slice(0, 6)), ["Part 1", "Part 2", "Part 3", "Part 4"]);
  // The day has it in its place, and its place for write-ups has not moved.
  const session = await get(`/api/meetings/${day.id}`);
  assert.equal(session.writtenTo, marked.writtenTo);
  const order = session.segments.map((line) => line.text.slice(0, 6));
  assert.deepEqual(order.filter((start) => start.startsWith("Part")), ["Part 1", "Part 2", "Part 3", "Part 4"]);

  await restart();
  const again = await until("the write-up made again", async () => {
    const now = await get(`/api/meetings/${record.id}`);
    return now.stale ? null : now;
  });
  assert.equal(again.segments.length, 4);
  assert.ok(Date.parse(again.writtenAt) > Date.parse(record.writtenAt));
  // Made again once, with no second hunt for to-dos and no second write-up of the same stretch.
  await new Promise((resolve) => setTimeout(resolve, 1500));
  assert.deepEqual(asked.filter((kind) => kind !== "other"), ["write-up"]);
  const written = (await get("/api/meetings")).meetings.filter((m) => m.kind !== "ambient" && m.hasSummary);
  assert.equal(written.length, 1);
  assert.ok(!/launch dates/.test(output));
});

test("a sentence the phone sends again because no answer came is in the day once", async () => {
  const now = await json("/api/meetings", { kind: "ambient" });
  const clip = "0F2C7E1A-clip-1";
  const at = encodeURIComponent(new Date().toISOString());
  toHear.push("Said once, sent twice.");
  const cards = fetch(`${base}/api/proactive?meeting=${now.id}&at=${at}&clip=${clip}`, { method: "POST", headers: { "content-type": "audio/wav" }, body: tone() });
  // The second comes while the first is still being worked on.
  const again = fetch(`${base}/api/meetings/${now.id}/audio?at=${at}&late=1&clip=${clip}`, { method: "POST", headers: { "content-type": "audio/wav" }, body: tone() });
  assert.equal((await cards).status, 200);
  const answer = await (await again).json();
  assert.deepEqual([answer.text, answer.late, answer.session], ["Said once, sent twice.", true, now.id]);
  const third = await piece(now.id, "Never asked for.", `?at=${at}&late=1&clip=${clip}`);
  assert.equal(third.body.text, "Said once, sent twice.");
  assert.equal(toHear.pop(), "Never asked for.");
  assert.deepEqual((await get(`/api/meetings/${now.id}`)).segments.map((line) => line.text), ["Said once, sent twice."]);
});

test("a meeting whose last piece came long after it can be ended at the time it did", async () => {
  const meeting = await json("/api/meetings", { title: "Kept on the phone" });
  const when = ago(90);
  await piece(meeting.id, "The last words.", `?seq=4&notes=0&at=${encodeURIComponent(when)}&clip=${meeting.id}-4`);
  const ended = await json(`/api/meetings/${meeting.id}/finish?at=${encodeURIComponent(when)}`, {});
  assert.equal(ended.ended, new Date(when).toISOString());
  assert.equal(ended.segments[0].at, new Date(when).toISOString());
  assert.ok(ended.summary);
});

test("packed sound is weighed for television by what it holds, as a sentence and as a late piece", async () => {
  // 32 blocks of 505 samples: a second of a loud buzz, in a quarter of the bytes.
  const blocks = Buffer.alloc(32 * 256, 0x37);
  for (let at = 0; at < blocks.length; at += 256) blocks.writeUInt32LE(60 << 16, at);
  const head = Buffer.alloc(60);
  head.write("RIFF", 0); head.writeUInt32LE(52 + blocks.length, 4); head.write("WAVEfmt ", 8);
  head.writeUInt32LE(20, 16); head.writeUInt16LE(0x11, 20); head.writeUInt16LE(1, 22); head.writeUInt32LE(16000, 24); head.writeUInt32LE(8110, 28);
  head.writeUInt16LE(256, 32); head.writeUInt16LE(4, 34); head.writeUInt16LE(2, 36); head.writeUInt16LE(505, 38);
  head.write("fact", 40); head.writeUInt32LE(4, 44); head.writeUInt32LE(16160, 48); head.write("data", 52); head.writeUInt32LE(blocks.length, 56);
  const body = Buffer.concat([head, blocks]);
  const now = await json("/api/meetings", { kind: "ambient" });
  const at = (ms) => encodeURIComponent(new Date(Date.now() + ms).toISOString());
  for (const [words, where] of [["One by the cards.", `/api/proactive?meeting=${now.id}&at=${at(0)}&clip=packed-one&sound=90.10.0`],
    ["One that waited.", `/api/meetings/${now.id}/audio?at=${at(1)}&late=1&clip=packed-two&sound=90.10.0`]]) {
    toHear.push(words);
    assert.equal((await fetch(base + where, { method: "POST", headers: { "content-type": "audio/wav" }, body })).status, 200);
  }
  const { segments } = await get(`/api/meetings/${now.id}`);
  assert.deepEqual(segments.map((line) => [line.text, line.clip, line.sound.s, line.sound.under]), [["One by the cards.", "packed-one", 1, 0.1], ["One that waited.", "packed-two", 1, 0.1]]);
  assert.ok(segments.every((line) => Number.isFinite(line.sound.db) && line.sound.db === segments[0].sound.db));
});
