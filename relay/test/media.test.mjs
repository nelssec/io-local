import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { asksMedia, cues, heardOf, judge, learn, lives, mediaStamp, sharedOut } from "../media.mjs";

// Television and radio against the wearer's own life. Every word here is made up.
const relay = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const { cases } = JSON.parse(fs.readFileSync(path.join(relay, "../shared/prompts/media-cases.json"), "utf8"));
const own = (line) => line.who === "wearer" || line.who === "named";

// The lines of a case, and which part each is from.
function linesOf(parts, start = 0) {
  const lines = [];
  let at = start;
  parts.forEach(({ times, lines: pattern, spread = 0 }, part) => {
    for (let turn = 0; turn < times; turn += 1) {
      for (const [who, s, text, more] of pattern) {
        at += (more.pause ?? 1) * 1000;
        const line = { at, s, who, voice: more.voice ?? "", cues: cues(text), part };
        if (more.under !== undefined) line.under = more.under;
        if (more.song !== undefined) line.song = more.song;
        if (text.includes("♪")) line.song = 1;
        if (more.db !== undefined) line.db = more.db + (((lines.length * 7) % 5) - 2) * (spread / 2);
        lines.push(line);
        at += s * 1000;
      }
    }
  });
  return lines;
}

// As the day goes: judged at every line, on the lines so far.
function live(lines, learnt = {}, each = () => {}) {
  let made;
  lines.forEach((line, index) => {
    const soFar = lines.slice(0, index + 1);
    made = judge(soFar, learnt);
    for (const at of made.mark) soFar[at].marked = true;
    for (const at of made.clear) soFar[at].marked = false;
    each(made, line, index);
  });
  return made;
}
const share = (lines) => lines.filter((line) => line.marked).length / (lines.length || 1);

for (const one of cases) {
  test(`media: ${one.name}`, () => {
    const lines = linesOf(one.parts);
    const made = live(lines);
    const seen = JSON.stringify(made.signals);
    assert.equal(made.verdict, one.want, seen);
    if (one.want === "media") assert.equal(made.line, !own(lines.at(-1)) && lines.at(-1).marked);
    const others = lines.filter((line) => !own(line));
    assert.ok(share(others) >= one.marked[0] && share(others) <= one.marked[1], `${share(others)} marked, ${seen}`);
    assert.equal(lines.filter((line) => own(line) && line.marked).length, 0, "the wearer's or a named person's line is marked");
    if (one.last) {
      const last = others.filter((line) => line.part === one.parts.length - 1);
      assert.ok(share(last) >= one.last[0] && share(last) <= one.last[1], `${share(last)} of the last part marked`);
    }
  });
}

test("media: a film is known within two minutes, and marked from its first line", () => {
  const lines = linesOf([{ times: 40, lines: [["other", 9, "Run.", { under: 0.8 }]] }]);
  let known = 0;
  live(lines, {}, (made, line) => { if (made.verdict === "media") known ||= line.at + line.s * 1000; });
  assert.ok(known > 60_000 && known <= 120_000, String(known));
  assert.equal(lines[0].marked, true);
});

test("media: what the wearer said of a stretch holds until it ends, and is never overruled", () => {
  const film = () => linesOf([{ times: 60, lines: [["other", 9, "Run.", { under: 0.8 }]] }]);
  const lines = film();
  live(lines.slice(0, 30));
  for (const line of lines.slice(0, 30)) Object.assign(line, { marked: false, set: "real" });
  assert.equal(live(lines).verdict, "real");
  assert.equal(lines.filter((line) => line.marked).length, 0);
  // Quiet for a while, and it is judged afresh.
  const later = linesOf([{ times: 30, lines: [["other", 9, "Run.", { under: 0.8 }]] }], lines.at(-1).at + 600_000);
  assert.equal(live([...lines, ...later]).verdict, "media");
  // The other way about: a plain talk said to be a podcast is one from there on.
  const talk = linesOf([{ times: 60, lines: [["other", 9, "It rained.", {}]] }]);
  Object.assign(talk[20], { marked: true, set: "media" });
  assert.equal(live(talk).verdict, "media");
  assert.ok(talk.slice(21).every((line) => line.marked));
});

test("media: a correction makes the signs that misled count for less, within bounds, and remembers a voice by its id", () => {
  const lines = linesOf([{ times: 40, lines: [["other", 9, "Run.", { under: 0.8, voice: "v1" }]] }]);
  const all = lines.map((_, index) => index);
  live(lines);
  let learnt = learn({}, lines, all, "real");
  assert.deepEqual(learnt, { worth: { music: 0.8, "very long": 0.8 }, voices: { v1: "real" } });
  const again = () => linesOf([{ times: 40, lines: [["other", 9, "Run.", { under: 0.8, voice: "v1" }]] }]);
  assert.equal(live(again(), learnt).verdict, "real");
  for (let turn = 0; turn < 20; turn += 1) learnt = learn(learnt, lines, all, "real");
  assert.ok(Object.values(learnt.worth).every((one) => one >= 0.4));
  // Said to be right already: nothing to learn.
  assert.deepEqual(learn({}, lines, all, "media"), { worth: {}, voices: {} });
  // A voice said to be a presenter's is known the next day.
  const talk = linesOf([{ times: 40, lines: [["other", 9, "It rained.", { voice: "v2" }]] }]);
  assert.equal(live(talk).verdict, "real");
  const taught = learn({}, talk, [3], "media");
  assert.equal(live(linesOf([{ times: 40, lines: [["other", 9, "It snowed.", { voice: "v2" }]] }]), taught).verdict, "media");
});

test("media: odd input is taken for real", () => {
  for (const odd of [undefined, null, [], [{}], [{ at: 5, who: "other" }], "x"]) assert.equal(judge(odd).verdict, "real");
  assert.deepEqual(cues(undefined), []);
  assert.equal(asksMedia("What did the podcast say about whales?"), true);
  assert.equal(asksMedia("What did Dana say about the report?"), false);
  assert.equal(mediaStamp([{ text: "a" }]), "");
  assert.notEqual(mediaStamp([{ media: true }, {}]), mediaStamp([{}, { media: true }]));
  assert.deepEqual(lives([{ text: "a", media: true }, { text: "b", media: false }]), [{ text: "b", media: false }]);
  const query = (text) => new URLSearchParams(text);
  assert.equal(heardOf(query("media=0&sound=90.50.0"), Buffer.alloc(44)), null);
  assert.deepEqual(heardOf(query("sound=90.50.0"), Buffer.alloc(32044)), { s: 1, under: 0.5, song: 0 });
  assert.deepEqual(heardOf(query("sound=900.50.0"), Buffer.alloc(32044)), { s: 1 });
  assert.deepEqual(sharedOut({ s: 10 }, [{ text: "aaa" }, { text: "a" }]).map((one) => one.sound.s), [7.5, 2.5]);
});

// --- through the relay's routes -----------------------------------------------------------------------------------

const data = fs.mkdtempSync(path.join(os.tmpdir(), "glasses-media-test-"));
const port = 22000 + Math.floor(Math.random() * 1000);
const base = `http://127.0.0.1:${port}`;
const meetings = path.join(data, "meetings");
const toHear = [];
const asked = [];
const written = [];
let child;
let whisper;
let claude;
let output = "";

function listen(handler) {
  return new Promise((resolve) => {
    const server = http.createServer((request, response) => {
      const chunks = [];
      request.on("data", (chunk) => chunks.push(chunk));
      request.on("end", () => {
        const made = handler(Buffer.concat(chunks));
        if (made.streamed) {
          response.writeHead(200, { "content-type": "text/event-stream" });
          return response.end(made.streamed.map((event) => `event: ${event.type}\ndata: ${JSON.stringify(event)}\n\n`).join(""));
        }
        response.writeHead(200, { "content-type": "application/json" });
        response.end(JSON.stringify(made));
      });
    });
    server.listen(0, "127.0.0.1", () => resolve(server));
  });
}

async function call(method, route, body) {
  const wav = Buffer.isBuffer(body);
  const response = await fetch(base + route, {
    method, headers: body === undefined ? {} : { "content-type": wav ? "audio/wav" : "application/json" }, body: body === undefined || wav ? body : JSON.stringify(body),
  });
  return { status: response.status, body: await response.json() };
}

// Ten seconds of a tone, as Lens sends a sentence.
const tone = (() => {
  const samples = 160_000;
  const file = Buffer.alloc(44 + samples * 2);
  file.write("RIFF", 0); file.writeUInt32LE(36 + samples * 2, 4); file.write("WAVEfmt ", 8);
  file.writeUInt32LE(16, 16); file.writeUInt16LE(1, 20); file.writeUInt16LE(1, 22);
  file.writeUInt32LE(16000, 24); file.writeUInt32LE(32000, 28); file.writeUInt16LE(2, 32); file.writeUInt16LE(16, 34);
  file.write("data", 36); file.writeUInt32LE(samples * 2, 40);
  for (let i = 0; i < samples; i += 1) file.writeInt16LE(Math.round(Math.sin((i * 2 * Math.PI * 440) / 16000) * 900), 44 + i * 2);
  return file;
})();
const [NOT_OWN, OWN] = [`500.${"0".repeat(125)}`, `500.${"f".repeat(125)}`];

async function sentence(text, query) {
  toHear.push(text);
  return (await call("POST", `/api/proactive?${query}`, tone)).body;
}
const dayOf = async () => (await call("POST", "/api/meetings", { kind: "ambient" })).body.id;
const kept = async (id) => (await call("GET", `/api/meetings/${id}`)).body.segments;
const systemOf = (sent) => (typeof sent.system === "string" ? sent.system : sent.system.map((block) => block.text).join(""));

// What the relay finds when it starts: a session with a film and then a talk with a little of the film left in it, and a
// write-up the wearer has since said was made from television.
const ended = Date.now() - 30 * 3600_000;
const past = (seconds) => new Date(ended + seconds * 1000).toISOString();
const [old, wrong] = [past(0), past(-9000)].map((at, index) => `${at.replace(/[-:]/g, "").replace("T", "-").slice(0, 15)}-old${index}`);
function yesterday() {
  fs.mkdirSync(meetings, { recursive: true });
  const line = (seconds, text, media) => ({ seq: 0, at: past(seconds), text, ...(media ? { media } : {}) });
  const film = Array.from({ length: 60 }, (_, index) => line(index * 10, "The marmalade is in the vault of the old castle.", true));
  const talk = Array.from({ length: 60 }, (_, index) => line(2000 + index * 10, index % 6 ? "We need a new crane for the harbour." : "The castle is falling.", index % 6 === 0));
  const write = (one) => fs.writeFileSync(path.join(meetings, one.id + ".json"), JSON.stringify(one));
  write({ id: old, title: "Listening", kind: "ambient", started: past(0), ended: past(3000), notes: [], summary: "", segments: [...film, ...talk] });
  write({ id: wrong, title: "Castle meeting", started: past(-9000), ended: past(-8000), notes: [], summary: "Castle meeting", writtenAt: past(-7000), heardBy: "gone", stale: true, segments: [line(-9000, "The castle is falling.", true)] });
  fs.writeFileSync(path.join(data, "todos.json"), JSON.stringify([{ title: "Save the castle", due: null, from: "Castle meeting", at: past(-6990) }, { title: "Buy milk", due: null, from: "said", at: past(-6990) }]));
}

before(async () => {
  whisper = await listen(() => ({ text: toHear.shift() ?? "" }));
  claude = await listen((body) => {
    const sent = JSON.parse(body.toString("utf8"));
    asked.push(sent);
    if (/write-up|You write up meetings/.test(systemOf(sent))) written.push(sent.messages.at(-1).content);
    const reply = (content, stop) => ({ id: "msg_test", type: "message", role: "assistant", model: sent.model, content, stop_reason: stop, stop_sequence: null, usage: { input_tokens: 1, output_tokens: 1 } });
    if (sent.tools?.some((tool) => tool.name === "recall") && /did|when/i.test(sent.messages.at(-1).content)) return reply([{ type: "tool_use", id: "toolu_1", name: "recall", input: {} }], "tool_use");
    if (/^This transcript was overheard/.test(systemOf(sent))) return {
      streamed: [
        { type: "message_start", message: { ...reply([], null) } },
        { type: "content_block_start", index: 0, content_block: { type: "text", text: "" } },
        { type: "content_block_delta", index: 0, delta: { type: "text_delta", text: JSON.stringify({ title: "The new crane", point: [{ text: "It is needed.", lines: [1] }], summary: [], decisions: [], tasks: [], questions: [] }) } },
        { type: "content_block_stop", index: 0 },
        { type: "message_delta", delta: { stop_reason: "end_turn", stop_sequence: null }, usage: { output_tokens: 1 } },
        { type: "message_stop" },
      ],
    };
    const text = /tomorrow/.test(sent.messages.at(-1).content.split("New line:\n")[1] ?? "") ? "To do: take the bins out" : "NONE";
    return reply([{ type: "text", text }], "end_turn");
  });
  yesterday();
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

test("a film is kept and marked, makes no card, and says so in the log without a word of it", async () => {
  const day = await dayOf();
  const film = `meeting=${day}&own=${NOT_OWN}&sound=90.80.0`;
  let last;
  for (let turn = 0; turn < 24; turn += 1) last = await sentence("The marmalade is in the vault.", film);
  assert.equal(last.media, true);
  assert.equal(last.kept, true);
  const before = asked.length;
  const card = await sentence("The marmalade must go tomorrow.", film);
  assert.deepEqual([card.card, card.media, asked.length], ["", true, before]);
  assert.ok((await kept(day)).every((line) => line.media));
  // The wearer's own words in the middle of it are theirs, and get their card, which knows nothing of the film's last lines.
  const mine = await sentence("I take the bins out tomorrow.", `meeting=${day}&own=${OWN}&sound=90.80.0`);
  assert.deepEqual([mine.card, mine.media], ["To do: take the bins out", undefined]);
  assert.doesNotMatch(asked.at(-1).messages.at(-1).content, /must go tomorrow/);
  const verdicts = output.split("\n").filter((line) => line.startsWith("media: "));
  assert.equal(verdicts.length, 1, verdicts.join("\n"));
  assert.match(verdicts[0], /^media: media score=\d+(\.\d+)? signs=music:3,long:1 marked=\d+ cleared=0 of=\d+$/);
  assert.doesNotMatch(output, /marmalade|bins/);
});

test("switched off in Lens, nothing is marked; an older Lens that sends nothing about the sound still works", async () => {
  const day = await dayOf();
  for (let turn = 0; turn < 10; turn += 1) await sentence("Stay tuned. Welcome back to the show.", `meeting=${day}&own=${NOT_OWN}&sound=90.80.0&media=0`);
  assert.ok((await kept(day)).every((line) => line.media === undefined && line.sound === undefined));
  const older = await dayOf();
  let last;
  for (let turn = 0; turn < 10; turn += 1) last = await sentence("Stay tuned. Welcome back to the show.", `meeting=${older}&own=${NOT_OWN}`);
  assert.equal(last.media, true);
  // With no day being kept it makes no card either.
  for (let turn = 0; turn < 10; turn += 1) last = await sentence("Stay tuned. Welcome back to the show.", `own=${NOT_OWN}`);
  assert.deepEqual([last.media, last.kept], [true, undefined]);
});

test("one tap says it was real, and the relay learns from it on this machine only", async () => {
  const day = await dayOf();
  for (let turn = 0; turn < 10; turn += 1) await sentence("The lighthouse needs paint.", `meeting=${day}&own=${NOT_OWN}&sound=90.80.0`);
  const lines = await kept(day);
  assert.ok(lines.every((line) => line.media));
  assert.equal((await call("POST", `/api/meetings/${day}/media`, { from: lines[0].at })).status, 400);
  assert.equal((await call("POST", `/api/meetings/${day}/media`, { from: "2020-01-01T00:00:00Z", media: false })).status, 404);
  const { status, body } = await call("POST", `/api/meetings/${day}/media`, { from: lines[0].at, to: lines.at(-1).at, media: false });
  assert.equal(status, 200);
  assert.ok(body.segments.every((line) => line.media === false && line.mediaBy === "you"));
  // It goes on being real while the stretch lasts, and cards come again.
  const next = await sentence("The paint comes tomorrow.", `meeting=${day}&own=${NOT_OWN}&sound=90.80.0`);
  assert.equal(next.media, undefined);
  const file = path.join(data, "media.json");
  assert.equal(fs.statSync(file).mode & 0o777, 0o600);
  assert.deepEqual(JSON.parse(fs.readFileSync(file, "utf8")), { worth: { music: 0.8, long: 0.8 }, voices: {} });
  assert.match(output, /media: the wearer says 10 lines were real/);
  // A meeting the wearer recorded is theirs, whatever was on.
  const meeting = (await call("POST", "/api/meetings", {})).body.id;
  assert.equal((await call("POST", `/api/meetings/${meeting}/media`, { from: lines[0].at, media: true })).status, 409);
});

test("what is marked is not remembered, and is looked through only when it is asked about", async () => {
  const start = Date.now() - 3600_000;
  const at = (minutes) => new Date(start + minutes * 60_000).toISOString();
  const id = `${at(0).replace(/[-:]/g, "").replace("T", "-").slice(0, 15)}-film`;
  const line = (minutes, text, more = {}) => ({ seq: minutes, at: at(minutes), text, ...more });
  fs.writeFileSync(path.join(meetings, id + ".json"), JSON.stringify({
    id, title: "Listening", kind: "ambient", started: at(0), ended: at(20), notes: [], summary: "", writtenTo: at(20),
    segments: [line(1, "The submarine sails at noon.", { media: true }), line(2, "The plumber comes on Monday.")],
  }));
  const recall = async (question) => {
    asked.length = 0;
    await call("POST", "/api/ask", { question });
    return asked.map((sent) => sent.messages.at(-1).content).join("\n");
  };
  // The day's write-up is made from what was real.
  asked.length = 0;
  const day = new Date(at(1)).toLocaleDateString("en-CA");
  await call("GET", `/api/memory/day/${day}`);
  const material = asked.map((sent) => sent.messages.at(-1).content).join("\n");
  assert.match(material, /plumber/);
  assert.doesNotMatch(material, /submarine|marmalade/);
  const plain = await recall("When does the plumber come, or the submarine?");
  assert.match(plain, /plumber comes on Monday/);
  assert.doesNotMatch(plain, /submarine sails/);
  assert.match(await recall("When did the submarine sail in the film?"), /\[television, radio or a recording\] The submarine sails at noon/);
});

test("a stretch passed over as television gets its write-up when the wearer says it was real, and loses it the other way", async () => {
  const start = Date.now() - 7200_000;
  const at = (seconds) => new Date(start + seconds * 1000).toISOString();
  const id = `${at(0).replace(/[-:]/g, "").replace("T", "-").slice(0, 15)}-long`;
  const segments = Array.from({ length: 40 }, (_, index) => ({ seq: index, at: at(index * 10), text: `The harbour plan, part ${index}, needs a new crane.`, media: true }));
  fs.writeFileSync(path.join(meetings, id + ".json"), JSON.stringify({ id, title: "Listening", kind: "ambient", started: at(0), ended: at(900), notes: [], summary: "", writtenTo: at(390), segments }));
  const cut = () => fs.readdirSync(meetings).map((name) => JSON.parse(fs.readFileSync(path.join(meetings, name), "utf8"))).filter((one) => one.heardBy === id);
  assert.equal(cut().length, 0);
  await call("POST", `/api/meetings/${id}/media`, { from: at(0), to: at(390), media: false });
  const [record] = cut();
  assert.deepEqual([record.stale, record.segments.length, record.segments.some((line) => line.media)], [true, 40, false]);
  // From the write-up itself, the other way: the day's own lines are set as well, and it waits to be made again.
  await call("POST", `/api/meetings/${record.id}/media`, { from: at(0), to: at(390), media: true });
  assert.ok((await kept(id)).every((line) => line.media && line.mediaBy === "you"));
  assert.ok(cut()[0].segments.every((line) => line.media));
});

test("the write-ups leave a film out, and one that was made from television is taken back with its to-dos", async () => {
  const records = () => fs.readdirSync(meetings).map((name) => JSON.parse(fs.readFileSync(path.join(meetings, name), "utf8")));
  for (let turn = 0; turn < 100 && !records().some((one) => one.heardBy === old); turn += 1) await new Promise((resolve) => setTimeout(resolve, 100));
  const cut = records().filter((one) => one.heardBy === old);
  assert.deepEqual(cut.map((one) => [one.title, one.segments.length]), [["The new crane", 60]]);
  const given = written.join("\n");
  assert.match(given, /new crane/);
  assert.doesNotMatch(given, /marmalade|castle/i);
  assert.ok(!records().some((one) => one.id === wrong));
  assert.deepEqual((await call("GET", "/api/todos")).body.todos.map((todo) => todo.title), ["Buy milk"]);
});
