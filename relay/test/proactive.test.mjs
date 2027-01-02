import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

// The route from audio to card, with stand-ins for the speech server and for Claude so that nothing
// leaves this machine and what comes back is known.
const relay = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const data = fs.mkdtempSync(path.join(os.tmpdir(), "glasses-proactive-test-"));
const port = 20000 + Math.floor(Math.random() * 1000);
const base = `http://127.0.0.1:${port}`;
const hasFfmpeg = spawnSync("ffmpeg", ["-version"]).status === 0;
let child;
let whisper;
let claude;
let output = "";

// What the speech server will say it heard, in the order asked.
const toHear = [];
// What Claude was sent, to check the rules stay the same from one sentence to the next.
const asked = [];
const long = "Actually: the Great Wall of China cannot be seen from the Moon with the naked eye, whatever the schoolbooks say, and astronauts have confirmed it many times over.";

function reply(body) {
  const system = typeof body.system === "string" ? body.system : body.system.map((block) => block.text).join("");
  const said = body.messages.at(-1).content;
  let text = "NONE";
  if (body.tools) text = "Let me look.\n\nSunny, 31 C in Lisbon this afternoon";
  else if (system.startsWith("Rewrite the card")) text = "Actually: the Great Wall cannot be seen from the Moon by eye.";
  else if (/far is the moon/i.test(said.split("New line:\n")[1])) text = "384,400 km on average, about 1.3 light-seconds";
  else if (/send Sam the report/i.test(said.split("New line:\n")[1])) text = "To do: send Sam the report by Friday";
  else if (/dentist/i.test(said.split("New line:\n")[1])) text = "Remember: dentist, Tuesday 3 pm";
  else if (/from the moon/i.test(said.split("New line:\n")[1])) text = long;
  else if (/weather in Lisbon/i.test(said.split("New line:\n")[1])) text = "LOOKUP: Lisbon weather today";
  const content = body.tools
    ? [{ type: "server_tool_use", id: "srvtoolu_1", name: "web_search", input: { query: "x" } }, { type: "text", text: text.split("\n\n")[1] }]
    : [{ type: "text", text }];
  return {
    id: "msg_test", type: "message", role: "assistant", model: body.model, content, stop_reason: "end_turn", stop_sequence: null,
    usage: { input_tokens: 10, output_tokens: 10, cache_read_input_tokens: 600, cache_creation_input_tokens: 0 },
  };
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

// Half a second of a 440 Hz tone, as the phone sends a sentence: 16 kHz, one channel, 16 bits.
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

async function sentence(heard, query = "") {
  toHear.push(heard);
  const response = await fetch(`${base}/api/proactive${query}`, { method: "POST", headers: { "content-type": "audio/wav" }, body: tone() });
  return { status: response.status, body: await response.json() };
}

async function get(route) {
  const response = await fetch(base + route);
  return { status: response.status, body: await response.json() };
}

async function post(route, body) {
  const response = await fetch(base + route, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
  return { status: response.status, body: await response.json() };
}

before(async () => {
  whisper = await listen(() => ({ text: toHear.shift() ?? "" }));
  claude = await listen((body) => {
    const sent = JSON.parse(body.toString("utf8"));
    asked.push(sent);
    return reply(sent);
  });
  const env = { ...process.env };
  for (const name of ["ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_PROFILE", "ANTHROPIC_FEDERATION_RULE_ID"]) delete env[name];
  child = spawn(process.execPath, ["server.mjs"], {
    cwd: relay,
    env: {
      ...env, GLASSES_RELAY_PORT: String(port), GLASSES_DATA_DIR: data, GLASSES_TURN_QUIET_MS: "0", GLASSES_ORCA: "/nonexistent", GLASSES_HERDR: "/nonexistent",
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
});

after(() => {
  child?.kill("SIGTERM");
  whisper?.close();
  claude?.close();
  fs.rmSync(data, { recursive: true, force: true });
});

test("no audio is refused, and so is a number nothing is waiting under", async () => {
  const empty = await fetch(`${base}/api/proactive`, { method: "POST" });
  assert.equal(empty.status, 400);
  assert.equal((await get("/api/proactive/later/0123456789ab")).status, 404);
});

test("a question gets its answer as a card, and small talk gets none", { skip: !hasFfmpeg }, async () => {
  const question = await sentence("How far is the moon from the earth anyway?");
  assert.equal(question.status, 200);
  assert.deepEqual(question.body, { heard: "How far is the moon from the earth anyway?", card: "384,400 km on average, about 1.3 light-seconds", kind: "card", speaker: "" });
  const talk = await sentence("Nice weather we are having.");
  assert.deepEqual(talk.body, { heard: "Nice weather we are having.", card: "", kind: "", speaker: "" });
  const silence = await sentence("");
  assert.deepEqual(silence.body, { heard: "", card: "", kind: "", speaker: "" });
});

test("a job taken on is a task and a time agreed is a reminder", { skip: !hasFfmpeg }, async () => {
  assert.deepEqual((await sentence("I'll send Sam the report by Friday.")).body,
    { heard: "I'll send Sam the report by Friday.", card: "To do: send Sam the report by Friday", kind: "task", speaker: "" });
  assert.equal((await sentence("The dentist is Tuesday at three.")).body.kind, "reminder");
});

test("a card that runs long is asked for again shorter and never goes out over length", { skip: !hasFfmpeg }, async () => {
  const { body } = await sentence("You can see the Great Wall from the moon.");
  assert.equal(body.card, "Actually: the Great Wall cannot be seen from the Moon by eye.");
  assert.equal(body.kind, "card");
});

test("the rules are sent the same way every time, marked to be kept ready", { skip: !hasFfmpeg }, async () => {
  const cards = asked.filter((sent) => !sent.tools && sent.system[0].text.includes("LOOKUP:"));
  assert.ok(cards.length >= 4);
  for (const sent of cards) {
    assert.equal(sent.system.length, 1);
    assert.deepEqual(sent.system[0].cache_control, { type: "ephemeral" });
    assert.equal(sent.system[0].text, cards[0].system[0].text);
    assert.ok(sent.max_tokens <= 150);
  }
});

test("something to look up does not hold the sentence up: the card is fetched afterwards", { skip: !hasFfmpeg }, async () => {
  const { body } = await sentence("What's the weather in Lisbon today?");
  assert.equal(body.card, "");
  assert.match(body.pending, /^[0-9a-f]{12}$/);
  const found = await get(`/api/proactive/later/${body.pending}`);
  assert.deepEqual(found.body, { card: "Sunny, 31 C in Lisbon this afternoon", kind: "card" });
  // It is handed over once.
  assert.equal((await get(`/api/proactive/later/${body.pending}`)).status, 404);
  const held = await sentence("What's the weather in Lisbon today?", "?wait=1");
  // The same card is not shown twice in one conversation.
  assert.equal(held.body.pending, undefined);
  assert.equal(held.body.card, "");
});

test("while listening all day, each sentence is kept in the day's transcript and its card with it", { skip: !hasFfmpeg }, async () => {
  const day = (await post("/api/meetings", { kind: "ambient" })).body;
  const { body } = await sentence("How far is the moon from the earth, did you say?", `?meeting=${day.id}`);
  assert.equal(body.kept, true);
  assert.deepEqual(body.pushes, []);
  assert.deepEqual(body.reminders, []);
  await sentence("Nice weather we are having.", `?meeting=${day.id}`);
  const kept = (await get(`/api/meetings/${day.id}`)).body;
  assert.deepEqual(kept.segments.map((segment) => segment.text), ["How far is the moon from the earth, did you say?", "Nice weather we are having."]);
  // A meeting being recorded is fed by its own audio, and a session that has ended is not written to.
  const meeting = (await post("/api/meetings", {})).body;
  const other = await sentence("Nice weather we are having.", `?meeting=${meeting.id}`);
  assert.equal(other.body.kept, undefined);
  assert.equal((await get(`/api/meetings/${meeting.id}`)).body.segments.length, 0);
  assert.equal((await sentence("Nice weather we are having.", `?meeting=${day.id}`)).body.kept, undefined);
  assert.equal((await get(`/api/meetings/${day.id}`)).body.segments.length, 2);
});

test("a sentence that comes with the glasses' marks is kept with how much of it the wearer said", { skip: !hasFfmpeg }, async () => {
  const day = (await post("/api/meetings", { kind: "ambient" })).body;
  // Half a second is 25 frames: the first 16 marked the wearer's.
  await sentence("Nice weather we are having.", `?meeting=${day.id}&own=25.ffff000`);
  await sentence("It may rain later though.", `?meeting=${day.id}`);
  await sentence("So they say on the radio.", `?meeting=${day.id}&own=nonsense`);
  const kept = (await get(`/api/meetings/${day.id}`)).body.segments;
  assert.deepEqual(kept.map((segment) => [segment.own, segment.ownOf]), [[0.64, 25], [undefined, undefined], [undefined, undefined]]);
  // Who said it is as it was: the marks name nobody.
  assert.deepEqual(kept.map((segment) => segment.speaker), [undefined, undefined, undefined]);
});

test("without the voice models the relay still works: no names, and nothing is turned away for its voice", { skip: !hasFfmpeg }, async () => {
  assert.deepEqual((await get("/api/voices")).body, { ready: false, voices: [] });
  const enrol = await fetch(`${base}/api/voices/enrol?name=Sam`, { method: "POST", headers: { "content-type": "audio/wav" }, body: tone() });
  assert.equal(enrol.status, 503);
  // "Only people I have named" cannot be done, so it is as if it had not been asked for.
  const { body } = await sentence("Nice weather we are having.", "?known=1");
  assert.deepEqual(body, { heard: "Nice weather we are having.", card: "", kind: "", speaker: "", ignored: false });
});

test("the start of a sentence says whether the wearer calls; nothing is kept of it and the log has only times", { skip: !hasFfmpeg }, async () => {
  const day = (await post("/api/meetings", { kind: "ambient" })).body;
  const look = async (heard, query = "") => {
    toHear.push(heard);
    const response = await fetch(`${base}/api/wake${query}`, { method: "POST", headers: { "content-type": "audio/wav" }, body: tone() });
    return response.json();
  };
  const before = asked.length;
  assert.deepEqual(await look("Hey Claude, whatever zebra"), { called: true, more: false });
  assert.deepEqual(await look("Hey Claude"), { called: false, more: true });
  assert.deepEqual(await look("Hey Claude", "?quiet=1"), { called: true, more: false });
  assert.deepEqual(await look("Nice weather"), { called: false, more: false });
  assert.equal(asked.length, before);
  assert.equal((await get(`/api/meetings/${day.id}`)).body.segments.length, 0);
  // It leaves nothing waiting: the next sentence is not taken for the question.
  assert.equal((await sentence("Nice weather we are having.", `?meeting=${day.id}&waited=640&box=1990`)).body.call, undefined);
  assert.match(output, /wake look 0\.5s paused called=yes whisper=\d+ms in \d+ms/);
  assert.match(output, /proactive heard .* waited=640ms wake box\(the last\)=1990ms\n/);
  assert.doesNotMatch(output, /zebra/);
  assert.equal((await fetch(`${base}/api/wake`, { method: "POST" })).status, 400);
});
