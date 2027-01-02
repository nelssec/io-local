import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { AFTER_MS, BEFORE_MS, Marks, markHint, markLine, passage, withMarked } from "../marks.mjs";

// Moments the wearer marked: the list and the passage by themselves, then the routes on a scratch relay with
// stand-ins for the speech server and for Claude, so nothing leaves this machine.

const data = fs.mkdtempSync(path.join(os.tmpdir(), "glasses-marks-test-"));
const NOW = new Date(2026, 11, 29, 14, 32, 5).getTime();
const iso = (ms) => new Date(ms).toISOString();

test("a mark sent twice is one mark, and one with no believable time is none", () => {
  const file = path.join(data, "list.json");
  const marks = new Marks(file);
  const first = marks.add({ id: "a-1", at: iso(NOW - 60000) }, NOW);
  assert.equal(first.added, true);
  assert.equal(marks.add({ id: "a-1", at: iso(NOW - 60000) }, NOW).added, false);
  // The same two taps under another number, and a second later by another clock.
  assert.deepEqual(marks.add({ id: "b-2", at: iso(NOW - 59000) }, NOW), { mark: first.mark, added: false });
  assert.equal(marks.add({ id: "c-3", at: iso(NOW - 50000) }, NOW).added, true);
  // A spoken one is never taken for a tap.
  assert.equal(marks.add({ at: iso(NOW - 60000), from: "voice", note: " the  blue\none " }, NOW).mark.note, "the blue one");
  for (const at of [undefined, "", "soon", iso(NOW + 600000), iso(NOW - 40 * 86400000)]) assert.equal(marks.add({ id: "x", at }, NOW), null);
  // There after a restart, and gone once taken back.
  const again = new Marks(file);
  assert.equal(again.list.length, 3);
  assert.equal(again.between(NOW - 55000, NOW).length, 1);
  assert.equal(again.remove("c-3"), true);
  assert.equal(again.remove("c-3"), false);
  assert.equal(new Marks(file).list.length, 2);
  assert.equal(fs.statSync(file).mode & 0o777, 0o600);
  fs.writeFileSync(file, "not a list");
  assert.deepEqual(new Marks(file).list, []);
});

test("the moment is the two minutes before the mark, without the marking itself", () => {
  const line = (seconds, text, name = "") => ({ at: iso(NOW + seconds * 1000), text, said: name ? `${name}: ${text}` : text });
  const lines = [
    line(-BEFORE_MS / 1000 - 1, "Too early."), line(-100, "We could take the blue one.", "Sam"), line(-5, "It is forty. Hey Claude, mark that."),
    line(-2, "Hey Claude, mark that."), line(6, "A piece that came after its words were said."), line(AFTER_MS / 1000 + 1, "Too late."),
  ];
  const mark = { at: iso(NOW) };
  assert.deepEqual(passage(mark, lines, "Hey Claude").map((one) => one.text),
    ["Sam: We could take the blue one.", "It is forty.", "A piece that came after its words were said."]);
  assert.deepEqual(passage(mark, [], "Hey Claude"), []);
  // The end of a long talk is what is kept of it.
  const long = Array.from({ length: 60 }, (_, n) => line(-119 + n, `This is sentence number ${n} of a talk.`));
  const kept = passage(mark, long, "Hey Claude");
  assert.equal(kept.at(-1).text, "This is sentence number 59 of a talk.");
  assert.ok(kept.length < 40 && kept.reduce((sum, one) => sum + one.text.length, 0) <= 1200);
});

test("a write-up has one Marked section, put right when a mark comes or goes", () => {
  const summary = "Title\n\n## Summary\nIt went well.\n\n## Open questions\nNone recorded.";
  const one = { at: iso(NOW), passage: [{ text: "Sam: *forty* it is." }] };
  const two = { at: iso(NOW + 60000), note: "Ask Dana", passage: [] };
  assert.equal(withMarked(summary, []), summary);
  assert.equal(withMarked("", [one]), "");
  const made = withMarked(summary, [one]);
  assert.equal(made, summary + "\n\n## Marked\n- 14:32 · “Sam: forty it is.”");
  assert.equal(withMarked(made, [one]), made);
  assert.equal(withMarked(made, [one, two]), made + "\n- 14:33 · Ask Dana");
  assert.equal(withMarked(made, []), summary);
  // One that the writer put in the middle is taken out as well.
  assert.equal(withMarked("T\n\n## Marked\n- x\n\n## Decisions\nNone.", [one]), "T\n\n## Decisions\nNone.\n\n## Marked\n- 14:32 · “Sam: forty it is.”");
  assert.equal(markLine({ at: iso(NOW) }), "14:32 · nothing was heard then");
  assert.equal(markHint([]), "");
  assert.match(markHint([two]), /marked these moments.*\n- 14:33 · Ask Dana$/s);
});

// --- the routes ---------------------------------------------------------------------------------------------

const relay = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const kept = path.join(data, "relay");
const port = 25000 + Math.floor(Math.random() * 1000);
const base = `http://127.0.0.1:${port}`;
const toHear = [];
const asked = [];
let child, whisper, claude, output = "";

function reply(body) {
  const system = typeof body.system === "string" ? body.system : (body.system || []).map((block) => block.text).join("");
  asked.push({ system, user: JSON.stringify(body.messages) });
  let text = "NONE";
  if (system.includes("You write up meetings")) text = JSON.stringify({ title: "The price", point: [{ text: "A price was agreed.", lines: [1] }], summary: [], decisions: [], tasks: [], questions: [] });
  else if (system.includes("list what the wearer")) text = "{\"todos\": []}";
  return {
    id: "msg_test", type: "message", role: "assistant", model: body.model, content: [{ type: "text", text }], stop_reason: "end_turn", stop_sequence: null,
    usage: { input_tokens: 10, output_tokens: 10, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 },
  };
}

const listen = (handler) => new Promise((resolve) => {
  const server = http.createServer((request, response) => {
    const chunks = [];
    request.on("data", (chunk) => chunks.push(chunk));
    request.on("end", () => {
      const body = Buffer.concat(chunks);
      const made = handler(body);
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
        return response.end(events.map(([name, event]) => `event: ${name}\ndata: ${JSON.stringify(event)}\n\n`).join(""));
      }
      response.writeHead(200, { "content-type": "application/json" });
      response.end(JSON.stringify(made));
    });
  });
  server.listen(0, "127.0.0.1", () => resolve(server));
});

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

before(async () => {
  whisper = await listen(() => ({ text: toHear.shift() ?? "" }));
  claude = await listen((body) => reply(JSON.parse(body.toString("utf8"))));
  const env = { ...process.env };
  for (const name of ["ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_PROFILE", "ANTHROPIC_FEDERATION_RULE_ID"]) delete env[name];
  child = spawn(process.execPath, ["server.mjs"], {
    cwd: relay,
    env: {
      ...env, GLASSES_RELAY_PORT: String(port), GLASSES_DATA_DIR: kept, GLASSES_ORCA: "/nonexistent", GLASSES_HERDR: "/nonexistent",
      GLASSES_VOICE_MODELS: path.join(data, "no-models"), GLASSES_WHISPER_URL: `http://127.0.0.1:${whisper.address().port}`,
      ANTHROPIC_BASE_URL: `http://127.0.0.1:${claude.address().port}`, ANTHROPIC_API_KEY: "test-key-not-real",
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  child.stdout.on("data", (chunk) => { output += chunk; });
  child.stderr.on("data", (chunk) => { output += chunk; });
  const deadline = Date.now() + 10_000;
  while (!output.includes("glasses relay on")) {
    if (child.exitCode !== null || Date.now() > deadline) throw new Error(`Relay did not start: ${output}`);
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
});

after(() => {
  child?.kill("SIGTERM");
  whisper?.close();
  claude?.close();
  fs.rmSync(data, { recursive: true, force: true });
});

const get = async (route) => (await fetch(base + route)).json();
const send = async (method, route, body = {}) => {
  const response = await fetch(base + route, { method, headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
  return { status: response.status, body: await response.json() };
};
async function hear(route, says) {
  toHear.push(says);
  return (await fetch(base + route, { method: "POST", headers: { "content-type": "audio/wav" }, body: tone() })).json();
}
const localDay = (ms) => {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
};

test("a mark is shown in its day with what was being said, whenever the words came", async () => {
  // Long enough ago that nothing else here is near it, and never past midnight into another day's list.
  const at = Date.now() - 40 * 60000;
  const day = localDay(at);
  // Marked before there is a word of it: it shows with its time.
  const made = await send("POST", "/api/marks", { id: "tap-1", at: iso(at) });
  assert.deepEqual([made.status, made.body.added, made.body.mark.passage], [200, true, []]);
  assert.equal((await send("POST", "/api/marks", { id: "tap-1", at: iso(at) })).body.added, false);
  assert.equal((await send("POST", "/api/marks", { id: "tap-2" })).status, 400);
  const none = await get(`/api/memory/day/${day}`);
  assert.deepEqual([none.memory, none.marks.length, none.marks[0].from], [null, 1, "tap"]);
  assert.ok((await get(`/api/memory/month/${day.slice(0, 7)}`)).days.some((one) => one.day === day));

  // The glasses hand over what they kept.
  const session = (await send("POST", "/api/meetings", { kind: "ambient" })).body;
  await hear(`/api/meetings/${session.id}/audio?late=1&at=${encodeURIComponent(iso(at - 30000))}`, "The gate code is four seven one nine.");
  await hear(`/api/meetings/${session.id}/audio?late=1&at=${encodeURIComponent(iso(at - 600000))}`, "Something from long before.");
  const [mark] = (await get(`/api/marks/${day}`)).marks;
  assert.deepEqual(mark.passage.map((line) => line.text), ["The gate code is four seven one nine."]);
  // Marking makes no noise.
  assert.ok(!/gate code/.test(output));
  assert.equal(asked.length, 0);
});

test("said out loud it is a mark at once, with nobody asked and nothing left for the next sentence", async () => {
  const session = (await send("POST", "/api/meetings", { kind: "ambient" })).body;
  await hear(`/api/proactive?meeting=${session.id}&wait=1`, "Dana wants the drawings by Friday.");
  const before = asked.length;
  const reply = await hear(`/api/proactive?meeting=${session.id}&wait=1`, "Hey Claude, mark that");
  assert.equal(reply.card, "");
  assert.equal(reply.pushes.length, 1);
  assert.match(reply.pushes[0], /^Marked \d\d:\d\d$/);
  assert.equal(asked.length, before);
  // A note keeps its words.
  const noted = await hear(`/api/meetings/${session.id}/audio`, "Hey Claude, note: the blue one was better.");
  assert.match(noted.pushes[0], /^Marked/);
  // With all-day listening off it is the card, and typed or asked for it is the same.
  assert.match((await hear("/api/proactive?wait=1", "Hey Claude, mark this moment.")).card, /^Marked/);
  const typed = await send("POST", "/api/ask", { question: "mark that" });
  assert.equal(typed.body.from, "mark");
  // It is not a question that was answered.
  assert.equal(fs.existsSync(path.join(kept, "last-answer.json")), false);

  const { marks } = await get(`/api/marks/${localDay(Date.now())}`);
  const voiced = marks.filter((mark) => mark.from === "voice");
  assert.deepEqual(voiced.map((mark) => mark.note), [undefined, "The blue one was better.", undefined, undefined]);
  assert.deepEqual(voiced[0].passage.map((line) => line.text), ["Dana wants the drawings by Friday."]);
  // Asked about the day, Claude is given the marks.
  await send("POST", "/api/ask", { question: "What did I mark?" });
  assert.equal((await send("DELETE", `/api/marks/${voiced[3].id}`)).status, 200);
  assert.equal((await send("DELETE", `/api/marks/${voiced[3].id}`)).status, 404);
});

test("a mark made in a meeting is a highlight of its write-up, and one that comes late is put in", async () => {
  const meeting = (await send("POST", "/api/meetings", {})).body;
  await hear(`/api/meetings/${meeting.id}/audio?seq=0&notes=0`, "We settle on forty for each.");
  await send("POST", "/api/marks", { id: "in-meeting", at: iso(Date.now()) });
  const written = (await send("POST", `/api/meetings/${meeting.id}/finish`)).body;
  assert.match(written.summary, /## Marked\n- \d\d:\d\d · “We settle on forty for each\.”$/);
  assert.match(asked.filter((one) => one.system.includes("You write up meetings")).at(-1).user, /marked these moments as mattering/);
  // A meeting written up long ago, and the glasses' word of a mark in it only now.
  const old = { id: "20260102-030405-abcd", title: "Old", started: iso(Date.now() - 90 * 60000), ended: iso(Date.now() - 60 * 60000), notes: [],
    summary: "Old\n\n## Summary\nIt was long ago.", segments: [{ seq: 0, at: iso(Date.now() - 70 * 60000 - 5000), text: "Dana will ask." }] };
  fs.writeFileSync(path.join(kept, "meetings", old.id + ".json"), JSON.stringify(old));
  const before = asked.length;
  assert.equal((await send("POST", "/api/marks", { id: "late-one", at: iso(Date.now() - 70 * 60000), note: "Dana" })).status, 200);
  assert.match((await get(`/api/meetings/${old.id}`)).summary, /It was long ago\.\n\n## Marked\n- \d\d:\d\d · Dana · “Dana will ask\.”$/);
  assert.equal(asked.length, before, "nobody is asked again");
  await send("DELETE", "/api/marks/late-one");
  assert.equal((await get(`/api/meetings/${old.id}`)).summary, old.summary);
  // The glasses' list of meetings is as it was.
  assert.equal((await get("/api/recent")).meetings[0].summary, "A price was agreed.");
  await send("DELETE", "/api/marks/in-meeting");
  assert.doesNotMatch((await get(`/api/meetings/${meeting.id}`)).summary, /## Marked/);
});
