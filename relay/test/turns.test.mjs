import assert from "node:assert/strict";
import { after, before, beforeEach, test } from "node:test";
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { CONTEXT_LINES, TURN, inOrder, linesBefore, together, turnDesk } from "../turns.mjs";
import { json, listen, relayDir, until } from "./support/every-call.mjs";
import { silence, voice, wavOf } from "./support/sounds.mjs";

// Sentences gathered into turns, the lines a turn is judged by, and what happens to both while the model is busy.

// A clock that is moved by hand.
function byHand(rules = TURN) {
  let now = 0;
  let timers = [];
  const turns = [];
  const clock = {
    now: () => now,
    set: (run, ms) => { const timer = { at: now + ms, run }; timers.push(timer); return timer; },
    clear: (timer) => { timers = timers.filter((one) => one !== timer); },
  };
  const desk = turnDesk({ rules, clock, close: (turn) => { turns.push({ ...turn, at: now, said: turn.lines.map((line) => line.text) }); return Promise.resolve(turn.lines.length); } });
  const to = (at) => {
    for (;;) {
      const next = timers.filter((timer) => timer.at <= at).sort((a, b) => a.at - b.at)[0];
      if (!next) break;
      now = next.at;
      timers = timers.filter((one) => one !== next);
      next.run();
    }
    now = at;
  };
  // A sentence that is over, and understood, at `at` ms.
  const say = (at, text, seconds = 2, key = "day") => { to(at); return desk.add({ id: text, at: String(at).padStart(9, "0"), text }, { key, seconds }); };
  return { desk, turns, to, say };
}

test("sentences said close together are one turn, which ends after a while with nothing said", async () => {
  const { turns, to, say } = byHand();
  const waits = [say(1000, "We need the crane.", 2), say(4000, "Thursday would be best.", 2.5), say(9000, "I will ask Dana.", 4)];
  to(14999);
  assert.equal(turns.length, 0);
  to(15000);
  assert.deepEqual(turns.map((turn) => [turn.said, turn.why, turn.at]), [[["We need the crane.", "Thursday would be best.", "I will ask Dana."], "quiet", 15000]]);
  // All of them are promised the same: what comes of the turn.
  assert.deepEqual(await Promise.all(waits), [3, 3, 3]);
  assert.equal(new Set(waits).size, 1);
});

test("a turn says in how long it ends if nobody speaks, and is dropped with nothing made of it", async () => {
  const { desk, turns, to, say } = byHand();
  const first = say(1000, "We need the crane.");
  assert.equal(desk.endsIn(first), TURN.quiet);
  to(3000);
  assert.equal(desk.endsIn(first), TURN.quiet - 2000);
  say(5000, "Who books it?");
  assert.equal(desk.endsIn(first), TURN.asked);
  // Never past what ends the turn however much is said.
  for (let at = 7000; at <= 12000; at += 2500) say(at, `And so on ${at}.`, 2);
  assert.equal(desk.endsIn(first), 1000);
  desk.drop("another day");
  assert.equal(desk.open, 5);
  desk.drop();
  assert.deepEqual([await first, desk.open, desk.endsIn(first)], [null, 0, 0]);
  to(60000);
  assert.equal(turns.length, 0);
});

test("a question goes sooner, and within eight seconds though the talk goes on", () => {
  const { turns, to, say } = byHand();
  say(1000, "How far is the moon?");
  to(3500);
  assert.deepEqual([turns.length, turns[0].at], [1, 1000 + TURN.asked]);
  say(20000, "How far is the sun?");
  for (let at = 22000; at < 30000; at += 2000) say(at, `And so on ${at}.`, 2);
  assert.deepEqual([turns[1].why, turns[1].at, turns[1].said[0]], ["a question", 28000, "How far is the sun?"]);
});

test("talk without a pause is looked at as it goes: by time, by sentences and by length", () => {
  const long = byHand();
  for (let at = 1000; at <= 41000; at += 5000) long.say(at, `Sentence ${at}.`, 5);
  assert.deepEqual(long.turns.map((turn) => [turn.why, turn.at]), [["long", 21000], ["long", 41000]]);
  const many = byHand();
  for (let i = 0; i < 9; i += 1) many.say(1000 + i * 1000, `Yes ${i}.`, 1);
  assert.deepEqual([many.turns.length, many.turns[0].why, many.turns[0].lines.length], [1, "full", TURN.lines]);
  const wordy = byHand();
  wordy.say(1000, "word ".repeat(250), 10);
  assert.equal(wordy.turns[0].why, "full");
});

test("a real silence, another conversation and a sentence still arriving are all told apart", () => {
  const { desk, turns, to, say } = byHand();
  say(1000, "One.", 1);
  // Over at 5.5 s and a second long: it began 3.5 s after the one before it was over.
  say(5500, "Two.", 1);
  assert.deepEqual(turns.map((turn) => [turn.said, turn.why]), [[["One."], "a pause"]]);
  say(6000, "Three.", 0.4, "another day");
  assert.deepEqual(turns[1].said, ["Two."]);
  // One is on its way: the turn waits for it, but never past its longest.
  const heard = desk.coming();
  to(20000);
  assert.equal(turns.length, 2);
  heard();
  heard();
  to(25999);
  assert.equal(turns.length, 2);
  to(26000);
  assert.deepEqual(turns[2].said, ["Three."]);
  const { desk: other, turns: ended, to: later, say: speak } = byHand();
  speak(0, "Four.", 1);
  other.coming();
  later(TURN.longest);
  assert.equal(ended[0].why, "long");
  other.end("again");
  assert.equal(ended.length, 1);
});

test("lines stand in the order they were said, the last forty of them, and a turn too", () => {
  let lines = [];
  for (let i = 0; i < 50; i += 1) lines = inOrder(lines, { at: String(i).padStart(3, "0") });
  assert.deepEqual([lines.length, lines[0].at], [CONTEXT_LINES, "010"]);
  assert.deepEqual(inOrder([{ at: "1" }, { at: "3" }], { at: "2" }).map((line) => line.at), ["1", "2", "3"]);
  const { desk, turns } = byHand();
  desk.add({ at: "2", text: "Second." });
  desk.add({ at: "1", text: "First." });
  desk.end("called");
  assert.deepEqual(turns[0].said, ["First.", "Second."]);
});

test("after a restart the lines of the same conversation are the ones before, back to a long silence", () => {
  const now = Date.parse("2026-03-10T10:00:00Z");
  const back = (minutes) => ({ at: new Date(now - minutes * 60000).toISOString(), text: String(minutes) });
  assert.deepEqual(linesBefore([back(40), back(17), back(8), back(1)], now).map((line) => line.text), ["17", "8", "1"]);
  assert.deepEqual(linesBefore([back(11)], now), []);
});

test("turns that wait behind one another are asked about as one, up to a dozen lines", () => {
  const line = (id) => ({ id, at: id, text: "x".repeat(100) });
  const work = (all, fresh, meeting = "day") => ({ meeting, lines: all.map(line), fresh });
  const both = together(work(["a", "b"], ["b"]), work(["a", "b", "c", "d"], ["d"]));
  assert.deepEqual([both.lines.map((one) => one.id), both.fresh], [["a", "b", "c", "d"], ["b", "d"]]);
  assert.equal(together(work(["a"], ["a"]), work(["b"], ["b"], "other")), null);
  const ids = [..."abcdefghijklm"];
  assert.equal(together(work(ids.slice(0, 6), ids.slice(0, 6)), work(ids, ids.slice(6))), null);
});

// --- through the relay ------------------------------------------------------------------------------------------

const data = fs.mkdtempSync(path.join(os.tmpdir(), "glasses-turns-test-"));
const waitingFile = path.join(data, "waiting.json");
const wav = wavOf([...voice([[0.3, 200], [0.4, 150]], 3000), ...silence(0.3)]);
const QUIET = 400;
const toHear = [];
const asked = [];
let model = () => ({ text: "NONE" });
// How long the stand-in for Whisper takes over each sound.
let slowWhisper = 0;
let whisper;
let claude;
let child;
let base;
let output = "";

async function start() {
  const probe = await listen(() => {});
  const port = probe.address().port;
  await new Promise((resolve) => probe.close(resolve));
  base = `http://127.0.0.1:${port}`;
  output = "";
  const env = Object.fromEntries(["PATH", "HOME", "XDG_RUNTIME_DIR"].filter((name) => process.env[name]).map((name) => [name, process.env[name]]));
  child = spawn(process.execPath, ["server.mjs"], { cwd: relayDir, stdio: ["ignore", "pipe", "pipe"], env: {
    ...env, GLASSES_RELAY_PORT: String(port), GLASSES_DATA_DIR: data, GLASSES_ORCA: "/nonexistent", GLASSES_HERDR: "/nonexistent", GLASSES_LOCAL_CONFIG: path.join(data, "none.json"),
    GLASSES_VOICE_MODELS: path.join(data, "no-models"), GLASSES_TURN_QUIET_MS: String(QUIET),
    GLASSES_WHISPER_URL: `http://127.0.0.1:${whisper.address().port}`, ANTHROPIC_BASE_URL: `http://127.0.0.1:${claude.address().port}`, ANTHROPIC_API_KEY: "test-key-not-real",
  } });
  for (const stream of [child.stdout, child.stderr]) stream.on("data", (chunk) => { output += chunk; });
  await until(() => output.includes("glasses relay on"), "the relay to start");
}
async function stop() {
  const gone = new Promise((resolve) => child.once("exit", resolve));
  child.kill("SIGTERM");
  await gone;
}
const get = async (route) => (await fetch(base + route)).json();
const post = async (route, body) => (await fetch(base + route, { method: "POST", headers: { "content-type": Buffer.isBuffer(body) ? "audio/wav" : "application/json" }, body: Buffer.isBuffer(body) ? body : JSON.stringify(body) })).json();
const sentence = (text, query = "") => { toHear.push(text); return post(`/api/proactive${query}`, wav); };
const newDay = async () => (await post("/api/meetings", { kind: "ambient" })).id;
const cards = () => asked.filter((one) => one.card);
const spokenAbout = (one) => one.user.split(/New lines?(?: \(oldest first\))?:\n/)[1];
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

before(async () => {
  whisper = await listen(async (_request, _body, response) => {
    const next = toHear.shift() ?? "";
    if (slowWhisper) await wait(slowWhisper);
    json(response, 200, { text: next });
  });
  claude = await listen(async (_request, body, response) => {
    const sent = JSON.parse(body);
    const system = typeof sent.system === "string" ? sent.system : (sent.system || []).map((block) => block.text).join("");
    const one = { at: performance.now(), system, user: sent.messages.at(-1).content, card: /ride along/.test(system), plain: /Answer the wearer's question/.test(system) };
    asked.push(one);
    const made = await model(one);
    if (made.status) return json(response, made.status, { type: "error", error: { type: "overloaded_error", message: "x" } }, { "x-should-retry": "false" });
    json(response, 200, {
      id: "msg_test", type: "message", role: "assistant", model: sent.model, content: [{ type: "text", text: made.text }],
      stop_reason: "end_turn", stop_sequence: null, usage: { input_tokens: 1, output_tokens: 1 },
    });
  });
  await start();
});
beforeEach(() => {
  asked.length = 0;
  toHear.length = 0;
  slowWhisper = 0;
  model = () => ({ text: "NONE" });
});
after(async () => {
  if (child?.exitCode === null) await stop();
  whisper?.close();
  claude?.close();
  fs.rmSync(data, { recursive: true, force: true });
});

test("each sentence is in the transcript at once, and the card comes once for the turn, to the last of them", async () => {
  model = (one) => ({ text: /crane/.test(spokenAbout(one) ?? "") ? "Ask: who books the crane?" : "NONE" });
  const day = await newDay();
  const first = await sentence("We need the crane.", `?meeting=${day}&own=50.${"f".repeat(12)}8`);
  assert.deepEqual([first.heard, first.card, first.kept], ["We need the crane.", "", true]);
  assert.deepEqual((await get(`/api/meetings/${day}`)).segments.map((line) => line.text), ["We need the crane."]);
  assert.ok(first.askIn > 0 && first.askIn <= QUIET, `${first.askIn} ms`);
  const early = get(`/api/proactive/later/${first.pending}`);
  const second = await sentence("Thursday would be best.", `?meeting=${day}`);
  // One turn, one number. Whoever asked before is let go when it is asked again.
  assert.equal(second.pending, first.pending);
  assert.equal(cards().length, 0);
  const found = await get(`/api/proactive/later/${second.pending}`);
  assert.deepEqual([found.card, found.kind], ["Ask: who books the crane?", "card"]);
  assert.equal((await early).card, "");
  assert.equal(cards().length, 1);
  // Both lines are new to the model, and the wearer's own is marked by its loudness though no voice was named.
  assert.match(cards()[0].user, /New lines \(oldest first\):\nMe \(the wearer\): We need the crane\.\nThursday would be best\.$/);
  assert.deepEqual((await get(`/api/meetings/${day}`)).notes.map((note) => note.text), ["Ask: who books the crane?"]);
  // The next turn has the ones before as earlier lines, in their order, and a hum is none.
  assert.equal((await sentence("Hmm.", `?meeting=${day}`)).pending, undefined);
  const third = await sentence("Fine by me.", `?meeting=${day}`);
  await get(`/api/proactive/later/${third.pending}`);
  assert.match(cards()[1].user, /Cards already shown:\n- Ask: who books the crane\?\n\nEarlier lines \(oldest first\):\n.*We need the crane\.\nThursday would be best\.\nHmm\.\n\nNew line:\nFine by me\.$/);
  assert.equal(fs.existsSync(waitingFile), false);
});

test("a question to the assistant in the middle of a turn is answered at once, beside it and not in it", async () => {
  model = async (one) => {
    if (one.card) await wait(1500);
    return { text: one.plain ? "Paris." : "NONE" };
  };
  const day = await newDay();
  await sentence("The pump has to go in first.", `?meeting=${day}`);
  // The card for the talk before it is with the model for a second and a half: nobody waits for that.
  const begun = performance.now();
  const reply = await sentence("Hey Claude, what is the capital of France?", `?meeting=${day}`);
  const replied = performance.now() - begun;
  assert.deepEqual(reply.pushes, ["Claude: thinking..."]);
  assert.equal(reply.call.said, "Claude: thinking...");
  assert.ok(reply.call.question);
  const answer = await get(`/api/proactive/later/${reply.pending}`);
  const answered = performance.now() - begun;
  assert.deepEqual(answer.pushes, ["Paris."]);
  assert.ok(replied < 300 && answered < 1200, `${Math.round(replied)} ms to the reply, ${Math.round(answered)} ms to the answer`);
  assert.ok(asked.some((one) => one.plain && /capital of France/.test(one.user)));
  await sentence("And then the pipes.", `?meeting=${day}`);
  await until(() => cards().length === 2, "the second card request");
  assert.equal(spokenAbout(cards()[0]), "The pump has to go in first.");
  assert.equal(spokenAbout(cards()[1]), "And then the pipes.");
  assert.deepEqual((await get(`/api/meetings/${day}`)).segments.length, 3);
});

test("a question in a longer piece does not wait for the line about the talk", async () => {
  model = async (one) => {
    if (/quietly listen/.test(one.system)) await wait(2000);
    return { text: one.plain ? "Paris." : "NONE" };
  };
  const day = await newDay();
  const talk = "The pump has to go in before the pipes and nobody has said who pays for the crane yet. ";
  toHear.push(`${talk}Hey Claude, what is the capital of France?`);
  const begun = performance.now();
  const reply = await post(`/api/meetings/${day}/audio?seq=1`, wav);
  const took = performance.now() - begun;
  assert.deepEqual(reply.pushes, ["Paris."]);
  assert.ok(took < 1500, `${Math.round(took)} ms`);
  assert.equal(asked.filter((one) => /quietly listen/.test(one.system)).length, 1);
});

test("what is said now is listened to before the sound that comes late", async () => {
  model = (one) => ({ text: one.plain ? "Paris." : "NONE" });
  const day = await newDay();
  slowWhisper = 150;
  const at = (back) => encodeURIComponent(new Date(Date.now() - back * 60000).toISOString());
  // The stand-in answers in the order it is asked, so its words say which sound came to it when.
  toHear.push("Late one.", "Hey Claude, what is the capital of France?", "Late two.", "Late three.", "Late four.");
  const late = [];
  for (const back of [9, 8, 7, 6]) {
    late.push(post(`/api/meetings/${day}/audio?at=${at(back)}&late=1`, wav));
    await wait(10);
  }
  const begun = performance.now();
  const reply = await post(`/api/proactive?meeting=${day}`, wav);
  const took = performance.now() - begun;
  assert.equal(reply.heard, "Hey Claude, what is the capital of France?");
  // One piece in front of it and its own, not all four.
  assert.ok(took < 550, `${Math.round(took)} ms`);
  assert.deepEqual((await Promise.all(late)).map((one) => one.text), ["Late one.", "Late two.", "Late three.", "Late four."]);
  assert.deepEqual((await get(`/api/proactive/later/${reply.pending}`)).pushes, ["Paris."]);
});

test("while the model is busy talk waits, in order and joined together, and its card comes with whatever is asked next", async () => {
  let busy = true;
  model = (one) => (busy && one.card ? { status: 529 } : { text: /crane/.test(spokenAbout(one) ?? "") ? "To do: book the crane" : /Turn the note/.test(one.system) ? '{"title": "Book the crane", "due": null}' : "NONE" });
  const day = await newDay();
  for (const text of ["The first thing.", "I will book the crane.", "The third thing."]) {
    await sentence(text, `?meeting=${day}`);
    await wait(QUIET + 150);
  }
  assert.ok(cards().length >= 1);
  // Nothing said was held up, and what waits is on the disk, for the owner alone.
  assert.equal((await get(`/api/meetings/${day}`)).segments.length, 3);
  assert.equal(fs.statSync(waitingFile).mode & 0o777, 0o600);
  busy = false;
  await until(() => !fs.existsSync(waitingFile), "the queue to empty");
  const done = cards().at(-1);
  assert.equal(spokenAbout(done), "The first thing.\nI will book the crane.\nThe third thing.");
  const next = await sentence("Right then.", `?meeting=${day}`);
  assert.deepEqual([next.card, next.kind, next.reminders], ["To do: book the crane", "task", [{ title: "Book the crane", due: null }]]);
  await until(() => spokenAbout(cards().at(-1)) === "Right then." && !fs.existsSync(waitingFile), "the last turn");
  assert.match(output, /queue cards: failed \(529\), again in 2s/);
  assert.doesNotMatch(output, /crane|third thing/);
});

test("a restart loses neither the turn being gathered nor the one that waits, and knows the lines before", async () => {
  model = (one) => (one.card ? { status: 529 } : { text: "NONE" });
  const day = await newDay();
  await sentence("Dana wants the plans.", `?meeting=${day}`);
  await until(() => cards().length === 1, "the first try");
  await sentence("I said by Friday.", `?meeting=${day}`);
  await stop();
  assert.ok(fs.existsSync(waitingFile));
  asked.length = 0;
  model = () => ({ text: "NONE" });
  await start();
  await until(() => !fs.existsSync(waitingFile), "the queue to empty");
  assert.deepEqual(cards().flatMap((one) => spokenAbout(one).split("\n")), ["Dana wants the plans.", "I said by Friday."]);
  const { pending } = await sentence("She will not mind.", `?meeting=${day}`);
  await get(`/api/proactive/later/${pending}`);
  assert.match(cards().at(-1).user, /Dana wants the plans\.\nI said by Friday\.\n\nNew line:\nShe will not mind\.$/);
});

test("deleting a day takes what waits of it out of the file", async () => {
  model = (one) => (one.card ? { status: 529 } : { text: "NONE" });
  const day = await newDay();
  await sentence("Nobody else should read this.", `?meeting=${day}`);
  await until(() => cards().length === 1 && /failed/.test(output), "the first try");
  await wait(50);
  await sentence("Nor this, which is still being gathered.", `?meeting=${day}`);
  assert.match(fs.readFileSync(waitingFile, "utf8"), /Nobody else.*Nor this/);
  await fetch(`${base}/api/meetings/${day}`, { method: "DELETE" });
  assert.equal(fs.existsSync(waitingFile), false);
  await wait(QUIET + 200);
  assert.ok(cards().every((one) => !/Nor this/.test(one.user)));
});

// --- a phone that sleeps, and one that pauses --------------------------------------------------------------------

const crane = (one) => ({ text: /Turn the note/.test(one.system) ? '{"title": "Book the crane", "due": null}' : one.card ? "To do: book the crane" : "NONE" });
// A phone that goes to sleep while it waits.
async function dropped(route, ms) {
  const phone = new AbortController();
  const held = fetch(base + route, { signal: phone.signal }).then(() => "answered", () => "dropped");
  await wait(ms);
  phone.abort();
  assert.equal(await held, "dropped");
}

test("a dropped connection loses nothing: the same number asked again has the card, and its reminder follows", async () => {
  model = async (one) => {
    if (one.card) await wait(500);
    return crane(one);
  };
  const day = await newDay();
  const { pending } = await sentence("I will book the crane.", `?meeting=${day}&got=`);
  await dropped(`/api/proactive/later/${pending}?got=`, QUIET + 200);
  const found = await get(`/api/proactive/later/${pending}?got=`);
  assert.deepEqual([found.card, found.kind, found.ids.length], ["To do: book the crane", "task", 1]);
  const more = await get(`/api/proactive/later/${found.pending}?got=${found.ids[0]}`);
  assert.deepEqual([more.card, more.reminders], ["", [{ title: "Book the crane", due: null }]]);
  assert.equal(cards().length, 1);
  // The reply with the reminder was sent, but never reached the phone: it says so by not naming it, and asks again.
  const again = await get(`/api/proactive/later/${found.pending}?got=`);
  assert.deepEqual([again.reminders, again.ids], [more.reminders, more.ids]);
  assert.deepEqual((await get(`/api/proactive/later/${found.pending}?got=${more.ids[0]}`)).reminders, []);
});

test("a card nobody came for goes with the next sentence, and one about older talk only leaves its reminder", async () => {
  const job = (what) => (one) => ({ text: one.card ? `To do: ${what}` : /Turn the note/.test(one.system) ? `{"title": "${what}", "due": null}` : "NONE" });
  model = job("call the harbour");
  const day = await newDay();
  await sentence("I will call the harbour.", `?meeting=${day}`);
  await until(() => asked.some((one) => /Turn the note/.test(one.system)), "the reminder");
  await wait(100);
  const next = await sentence("Hmm.", `?meeting=${day}`);
  assert.deepEqual([next.card, next.reminders.length], ["To do: call the harbour", 1]);
  model = job("order the pump");
  const old = encodeURIComponent(new Date(Date.now() - 200000).toISOString());
  await sentence("I will order the pump.", `?meeting=${day}&at=${old}`);
  await until(() => asked.some((one) => /order the pump/.test(one.user) && /Turn the note/.test(one.system)), "the reminder");
  await wait(100);
  const late = await sentence("Hmm.", `?meeting=${day}`);
  assert.deepEqual([late.card, late.reminders], ["", [{ title: "order the pump", due: null }]]);
  assert.ok((await get(`/api/meetings/${day}`)).notes.some((note) => note.text === "To do: order the pump"));
});

test("paused, the turn under way is asked about by nobody, and whoever waits is told at once", async () => {
  const day = await newDay();
  const { pending } = await sentence("We need the crane.", `?meeting=${day}`);
  const held = get(`/api/proactive/later/${pending}`);
  await wait(50);
  const begun = performance.now();
  assert.deepEqual(await (await fetch(`${base}/api/proactive/later/${pending}`, { method: "DELETE" })).json(), { stopped: true });
  const nothing = await held;
  assert.equal(nothing.card, "");
  assert.equal(nothing.pending, undefined);
  assert.ok(performance.now() - begun < 200);
  await wait(QUIET + 200);
  assert.equal(cards().length, 0);
  assert.equal(fs.existsSync(waitingFile), false);
  // It is in the transcript, and what is said afterwards is a turn of its own that knows it.
  assert.deepEqual((await get(`/api/meetings/${day}`)).segments.map((line) => line.text), ["We need the crane."]);
  const after = await sentence("Right.", `?meeting=${day}`);
  await get(`/api/proactive/later/${after.pending}`);
  assert.equal(spokenAbout(cards()[0]), "Right.");
  assert.match(cards()[0].user, /We need the crane\./);
});

// --- how often the phone asks ------------------------------------------------------------------------------------

// A made-up hour with `share` of it talk: sentences of 2 to 9 seconds, short pauses between them, and longer ones
// between stretches. All talk is cut into pieces of 4 to 10 seconds instead. Always the same hour.
function hour(share) {
  let seed = 7;
  const between = (low, high) => { seed = (seed * 48271) % 2147483647; return low + (seed / 2147483647) * (high - low); };
  const said = [];
  for (let at = 0; ;) {
    let talk = 0;
    for (let left = share === 1 ? 1 : Math.round(between(1, 12)); left > 0; left -= 1) {
      const long = share === 1 ? between(4, 10) : between(2, 9);
      at += long;
      talk += long;
      if (at > 3600) return said;
      said.push({ over: at * 1000, seconds: long });
      if (left > 1) at += between(0.6, 2.5);
    }
    if (share < 1) at += Math.max(3, (talk / share - talk) * between(0.8, 1.2));
  }
}

test("the phone asks once for a turn, at most, however many sentences it has", async () => {
  const counted = {};
  for (const share of [0.2, 0.5, 1]) {
    const { desk, turns, to } = byHand();
    const said = hour(share);
    const numbers = new Map();
    const number = (made) => numbers.get(made) ?? numbers.set(made, numbers.size).get(made);
    const asks = [];
    // What Lens does (`LaterAsks`): only the newest is waited for, and one of an earlier turn is asked at once.
    let waiting = null;
    const pass = (at) => { if (waiting && waiting.at <= at) { asks.push(waiting.number); waiting = null; } };
    for (const { over, seconds } of said) {
      const heard = over + 1400;
      pass(heard);
      to(heard);
      const made = desk.add({ id: String(heard), at: String(heard).padStart(9, "0"), text: "x".repeat(60) }, { key: "day", seconds, ended: over });
      const one = { number: number(made), at: heard + desk.endsIn(made) };
      if (waiting && waiting.number !== one.number) asks.push(waiting.number);
      waiting = null;
      if (!asks.includes(one.number)) waiting = one;
    }
    pass(Infinity);
    to(3700000);
    assert.equal(new Set(asks).size, asks.length);
    assert.equal(asks.length, turns.length);
    counted[share] = { sentences: said.length, before: said.length, asks: asks.length };
  }
  if (process.env.SHOW_HOUR) console.log(counted);
  for (const { asks, before } of Object.values(counted)) assert.ok(asks < before * 0.7, JSON.stringify(counted));
});
