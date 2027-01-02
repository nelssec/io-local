import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

// Voices over the relay's routes, with stand-ins for the speech server, for Claude and for the voice models
// (test/fixtures/voice-engine.mjs), so nothing leaves this machine and no model is needed.
const relay = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const data = fs.mkdtempSync(path.join(os.tmpdir(), "glasses-voices-routes-test-"));
const port = 21000 + Math.floor(Math.random() * 1000);
const base = `http://127.0.0.1:${port}`;
const hasFfmpeg = spawnSync("ffmpeg", ["-version"]).status === 0;
let child;
let whisper;
let claude;
const toHear = [];
const asked = [];
let transcribed = 0;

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

// A recording as the stand-in models hear it: [who, seconds] one after another. 0 is silence, 9 is noise.
function recording(...stretches) {
  const samples = stretches.reduce((sum, [, seconds]) => sum + Math.round(seconds * 16000), 0);
  const file = Buffer.alloc(44 + samples * 2);
  file.write("RIFF", 0); file.writeUInt32LE(36 + samples * 2, 4); file.write("WAVEfmt ", 8);
  file.writeUInt32LE(16, 16); file.writeUInt16LE(1, 20); file.writeUInt16LE(1, 22);
  file.writeUInt32LE(16000, 24); file.writeUInt32LE(32000, 28); file.writeUInt16LE(2, 32); file.writeUInt16LE(16, 34);
  file.write("data", 36); file.writeUInt32LE(samples * 2, 40);
  let at = 44;
  for (const [who, seconds] of stretches) {
    for (let i = 0; i < Math.round(seconds * 16000); i += 1, at += 2) file.writeInt16LE(who * 1000, at);
  }
  return file;
}

async function call(method, route, body, type = "application/json") {
  const response = await fetch(base + route, {
    method, headers: body === undefined ? {} : { "content-type": type },
    body: body === undefined || Buffer.isBuffer(body) ? body : JSON.stringify(body),
  });
  const text = await response.text();
  // No reply ever carries a voiceprint.
  assert.doesNotMatch(text, /centroid|weights|\[\s*-?0\.\d+\s*,\s*-?0\.\d+/);
  return { status: response.status, body: JSON.parse(text) };
}
const get = (route) => call("GET", route);
const audio = (route, wav) => call("POST", route, wav, "audio/wav");
async function sentence(heard, wav, query = "") {
  toHear.push(heard);
  return (await audio(`/api/proactive${query}`, wav)).body;
}
const lastAsked = () => asked.at(-1).messages.at(-1).content;

before(async () => {
  whisper = await listen(() => {
    transcribed += 1;
    const next = toHear.shift() ?? "";
    return typeof next === "string" ? { text: next } : next;
  });
  claude = await listen((body) => {
    const sent = JSON.parse(body.toString("utf8"));
    asked.push(sent);
    return {
      id: "msg_test", type: "message", role: "assistant", model: sent.model, content: [{ type: "text", text: "NONE" }],
      stop_reason: "end_turn", stop_sequence: null, usage: { input_tokens: 10, output_tokens: 10 },
    };
  });
  const env = { ...process.env };
  for (const name of ["ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_PROFILE", "ANTHROPIC_FEDERATION_RULE_ID"]) delete env[name];
  child = spawn(process.execPath, ["server.mjs"], {
    cwd: relay,
    env: {
      ...env, GLASSES_RELAY_PORT: String(port), GLASSES_DATA_DIR: data, GLASSES_TURN_QUIET_MS: "0", GLASSES_ORCA: "/nonexistent", GLASSES_HERDR: "/nonexistent",
      GLASSES_VOICE_ENGINE: path.join(relay, "test/fixtures/voice-engine.mjs"),
      GLASSES_WHISPER_URL: `http://127.0.0.1:${whisper.address().port}`,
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
  whisper?.close();
  claude?.close();
  fs.rmSync(data, { recursive: true, force: true });
});

const ids = {};

test("with nobody named yet, 'named voices only' changes nothing", { skip: !hasFfmpeg }, async () => {
  assert.deepEqual((await get("/api/voices")).body, { ready: true, voices: [] });
  const body = await sentence("Is anyone there?", recording([7, 3]), "?known=1");
  assert.deepEqual(body, { heard: "Is anyone there?", card: "", kind: "", speaker: "", ignored: false });
});

test("a recording with nobody speaking in it never reaches the speech server", { skip: !hasFfmpeg }, async () => {
  const before = transcribed;
  const body = await sentence("Thanks for all the fish.", recording([9, 4]));
  assert.deepEqual(body, { heard: "", card: "", kind: "", speaker: "" });
  assert.equal(transcribed, before);
  assert.equal(toHear.shift(), "Thanks for all the fish.");
  const day = (await call("POST", "/api/meetings", { kind: "ambient" })).body;
  const piece = await audio(`/api/meetings/${day.id}/audio?seq=1`, recording([9, 15]));
  assert.equal(piece.body.text, "");
  assert.equal(transcribed, before);
});

test("enrolling: who it is must be said, there must be enough speech, and only one voice is the wearer's", { skip: !hasFfmpeg }, async () => {
  assert.equal((await audio("/api/voices/enrol", recording([1, 12]))).status, 400);
  const short = await audio("/api/voices/enrol?name=Sam", recording([1, 3], [0, 8]));
  assert.equal(short.status, 400);
  assert.match(short.body.error, /not enough speech/);
  assert.equal((await audio("/api/voices/enrol?id=0123abcd", recording([1, 12]))).status, 404);
  const sam = await audio("/api/voices/enrol?name=Sam&me=1", recording([0, 1], [1, 12], [0, 1]));
  assert.equal(sam.status, 200);
  assert.equal(sam.body.seconds, 12);
  assert.deepEqual({ ...sam.body.voice, id: "", lastHeard: "" }, { id: "", name: "Sam", known: true, me: true, clips: 1, seconds: 12, lastHeard: "" });
  ids.sam = sam.body.voice.id;
  const andrew = (await audio("/api/voices/enrol?name=Andrew&me=1", recording([2, 10]))).body.voice;
  ids.andrew = andrew.id;
  assert.equal(andrew.me, true);
  // Again for the same person, by id: it adds to what is there.
  const more = (await audio(`/api/voices/enrol?id=${ids.sam}`, recording([1, 8]))).body;
  assert.equal(more.voice.seconds, 20);
  const { voices } = (await get("/api/voices")).body;
  assert.deepEqual(voices.map((voice) => [voice.name, voice.me]).sort(), [["Andrew", true], ["Sam", false]]);
});

test("a sentence comes back with who said it, is kept under their name, and the card pass is told", { skip: !hasFfmpeg }, async () => {
  const day = (await call("POST", "/api/meetings", { kind: "ambient" })).body;
  ids.day = day.id;
  const theirs = await sentence("I'll send it Friday.", recording([1, 3]), `?meeting=${day.id}`);
  assert.equal(theirs.speaker, "Sam");
  assert.equal(theirs.kept, true);
  assert.equal(theirs.ignored, undefined);
  assert.match(lastAsked(), /New line:\nSam: I'll send it Friday\.$/);
  assert.match(asked.at(-1).system[0].text, /marked '\(the wearer\)'/);
  const mine = await sentence("I'll send it Friday.", recording([2, 3]), `?meeting=${day.id}`);
  assert.equal(mine.speaker, "Andrew");
  assert.match(lastAsked(), /Sam: I'll send it Friday\.\n\nNew line:\nAndrew \(the wearer\): I'll send it Friday\.$/);
  // Too little speech to tell: no name, and none guessed.
  const brief = await sentence("Fine.", recording([1, 1]), `?meeting=${day.id}`);
  assert.equal(brief.speaker, "");
  assert.match(lastAsked(), /New line:\nFine\.$/);
  const kept = (await get(`/api/meetings/${day.id}`)).body.segments;
  assert.deepEqual(kept.map((segment) => [segment.speaker, segment.voice]), [["Sam", ids.sam], ["Andrew", ids.andrew], [undefined, undefined]]);
});

test("named voices only: anyone else is heard and dropped, not kept and not carded", { skip: !hasFfmpeg }, async () => {
  const cards = asked.length;
  const stranger = await sentence("And now the weather.", recording([5, 4]), `?meeting=${ids.day}&known=1`);
  assert.deepEqual(stranger, { heard: "And now the weather.", card: "", kind: "", speaker: "", ignored: true });
  const brief = await sentence("Stay tuned.", recording([1, 1]), `?meeting=${ids.day}&known=1`);
  assert.equal(brief.ignored, true);
  assert.equal(asked.length, cards);
  const named = await sentence("Shall we eat?", recording([1, 3]), `?meeting=${ids.day}&known=1`);
  assert.equal(named.speaker, "Sam");
  assert.equal(named.ignored, false);
  assert.equal(named.kept, true);
  // The dropped lines are not part of what the next card is judged against either.
  assert.doesNotMatch(lastAsked(), /weather|Stay tuned/);
  const kept = (await get(`/api/meetings/${ids.day}`)).body.segments;
  assert.deepEqual(kept.map((segment) => segment.text), ["I'll send it Friday.", "I'll send it Friday.", "Fine.", "Shall we eat?"]);
});

test("a voice that keeps coming back gets a number, and naming it renames what it said", { skip: !hasFfmpeg }, async () => {
  // Heard once already, while dropped: that still counted.
  assert.equal((await sentence("First.", recording([5, 4]), `?meeting=${ids.day}`)).speaker, "");
  const third = await sentence("Third.", recording([5, 4]), `?meeting=${ids.day}`);
  assert.equal(third.speaker, "Voice 1");
  const { voices } = (await get("/api/voices")).body;
  assert.deepEqual(voices.map((voice) => voice.name), ["Sam", "Andrew", "Voice 1"]);
  const unnamed = voices[2];
  assert.equal(unnamed.known, false);
  assert.equal(unnamed.clips, 3);
  // While only named voices are wanted, a numbered one is still nobody.
  assert.equal((await sentence("Fourth.", recording([5, 4]), `?meeting=${ids.day}&known=1`)).ignored, true);
  const named = await call("PUT", `/api/voices/${unnamed.id}`, { name: "Dana" });
  assert.equal(named.status, 200);
  assert.deepEqual([named.body.voice.name, named.body.voice.known, named.body.voice.id], ["Dana", true, unnamed.id]);
  ids.dana = unnamed.id;
  const kept = (await get(`/api/meetings/${ids.day}`)).body.segments;
  assert.deepEqual(kept.at(-1), { ...kept.at(-1), text: "Third.", speaker: "Dana", voice: unnamed.id });
  assert.equal((await sentence("Fifth.", recording([5, 4]), `?meeting=${ids.day}&known=1`)).speaker, "Dana");
});

test("a longer piece is split between the people in it, by when each was talking", { skip: !hasFfmpeg }, async () => {
  const meeting = (await call("POST", "/api/meetings", {})).body;
  const wav = recording([1, 5], [0, 0.5], [2, 5], [0, 0.5], [6, 4]);
  const heard = () => ({
    text: "One. Two. Three. Four.",
    segments: [
      { start: 0, end: 2.5, text: " One." }, { start: 2.5, end: 5.2, text: " Two." },
      { start: 5.5, end: 10.4, text: " Three." }, { start: 11, end: 15, text: " Four." },
    ],
  });
  toHear.push(heard());
  // A meeting the wearer chose to record is kept whole, whatever is asked.
  const whole = await audio(`/api/meetings/${meeting.id}/audio?seq=0&notes=0&known=1`, wav);
  assert.equal(whole.body.text, "One. Two. Three. Four.");
  assert.equal(whole.body.ignored, undefined);
  const lines = (await get(`/api/meetings/${meeting.id}`)).body.segments;
  assert.deepEqual(lines.map((line) => [line.seq, line.text, line.speaker]), [[0, "One. Two.", "Sam"], [0, "Three.", "Andrew"], [0, "Four.", undefined]]);
  // Without times from the speech server, a name only when one voice did nearly all of the talking.
  toHear.push("One. Two. Three. Four.", "Just me.");
  await audio(`/api/meetings/${meeting.id}/audio?seq=1&notes=0`, wav);
  await audio(`/api/meetings/${meeting.id}/audio?seq=2&notes=0`, recording([2, 9], [0, 6]));
  const later = (await get(`/api/meetings/${meeting.id}`)).body.segments.slice(3);
  assert.deepEqual(later.map((line) => [line.seq, line.text, line.speaker]), [[1, "One. Two. Three. Four.", undefined], [2, "Just me.", "Andrew"]]);
  await call("POST", `/api/meetings/${meeting.id}/finish`);
  assert.match(lastAsked(), /\[1\] Sam: One\. Two\.\n\[2\] Andrew \(the wearer\): Three\.\n\[3\] Four\./);
  // All-day listening with named voices only: the stranger's part is left out, and a piece that is all stranger is dropped.
  const day = (await call("POST", "/api/meetings", { kind: "ambient" })).body;
  toHear.push(heard(), "Nobody you know.");
  const some = await audio(`/api/meetings/${day.id}/audio?seq=0&notes=0&known=1`, wav);
  assert.equal(some.body.text, "One. Two. Three.");
  assert.equal(some.body.ignored, false);
  const none = await audio(`/api/meetings/${day.id}/audio?seq=1&notes=0&known=1`, recording([6, 10]));
  assert.equal(none.body.text, "");
  assert.equal(none.body.ignored, true);
  assert.equal(none.body.segments, 2);
});

test("what the glasses' pickup marks changes no name, and lets no stranger through while only named people are wanted", { skip: !hasFfmpeg }, async () => {
  const day = (await call("POST", "/api/meetings", { kind: "ambient" })).body;
  const [none, all] = [`200.${"0".repeat(50)}`, `200.${"f".repeat(50)}`];
  // Sam's voice, four seconds and nothing of it loud: Sam's, though the pickup says it was the wearer.
  const said = (query, voice = 1) => sentence("It is on the table.", recording([voice, 4]), `?meeting=${day.id}${query}`);
  for (const query of [`&own=${none}`, `&own=${none}&bone=${none}`, `&own=${none}&bone=${all}`, `&bone=${all}`]) {
    assert.equal((await said(query)).speaker, "Sam", query);
  }
  // A stranger at the same: dropped, not kept as the wearer's.
  assert.equal((await said(`&known=1&own=${none}&bone=${all}`, 6)).ignored, true);
  // Sound from while the phone was away comes with the marks as well.
  toHear.push("So it was.");
  await audio(`/api/meetings/${day.id}/audio?seq=9&notes=0&own=${none}&bone=${all}`, recording([1, 4]));
  const kept = (await get(`/api/meetings/${day.id}`)).body.segments;
  assert.deepEqual(kept.map((line) => line.speaker), ["Sam", "Sam", "Sam", "Sam", "Sam"]);
  // What is kept with them is what was kept before: nothing of the pickup.
  assert.deepEqual([kept[2].own, kept[2].ownOf, "bone" in kept[2]], [0, 200, false]);
});

test("folding a voice into another moves its lines, and a deleted voice leaves its lines as they were", { skip: !hasFfmpeg }, async () => {
  assert.equal((await call("PUT", `/api/voices/${ids.dana}`, { name: "sam" })).status, 409);
  assert.equal((await call("PUT", `/api/voices/${ids.dana}`, { me: "yes" })).status, 400);
  assert.equal((await call("PUT", "/api/voices/0123abcd", { name: "X" })).status, 404);
  const folded = await call("PUT", `/api/voices/${ids.dana}`, { mergeInto: ids.sam });
  assert.equal(folded.body.voice.id, ids.sam);
  assert.equal(folded.body.voice.name, "Sam");
  const kept = (await get(`/api/meetings/${ids.day}`)).body.segments;
  assert.deepEqual(kept.filter((line) => line.text === "Third.").map((line) => [line.speaker, line.voice]), [["Sam", ids.sam]]);
  assert.equal((await sentence("Me again.", recording([5, 4]))).speaker, "Sam");
  const renamed = await call("PUT", `/api/voices/${ids.sam}`, { name: "Samira", me: true });
  assert.deepEqual([renamed.body.voice.name, renamed.body.voice.me], ["Samira", true]);
  const { voices } = (await get("/api/voices")).body;
  // The stranger in the pieces above has been heard often enough by now to have a number.
  assert.deepEqual(voices.map((voice) => [voice.name, voice.me]), [["Samira", true], ["Andrew", false], ["Voice 2", false]]);
  assert.ok((await get(`/api/meetings/${ids.day}`)).body.segments.filter((line) => line.speaker === "Samira").length >= 3);
  assert.deepEqual((await call("DELETE", `/api/voices/${ids.sam}`)).body, { ok: true });
  assert.equal((await call("DELETE", `/api/voices/${ids.sam}`)).status, 404);
  assert.equal((await sentence("Who am I now?", recording([1, 3]))).speaker, "");
  assert.ok((await get(`/api/meetings/${ids.day}`)).body.segments.some((line) => line.speaker === "Samira"));
  // On disk: private, and holding nothing but voices.
  const file = path.join(data, "voices.json");
  assert.equal(fs.statSync(file).mode & 0o777, 0o600);
  assert.deepEqual(JSON.parse(fs.readFileSync(file, "utf8")).people.filter((person) => person.known).map((person) => person.name), ["Andrew"]);
});
