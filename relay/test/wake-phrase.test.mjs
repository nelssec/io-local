import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { DEFAULT_PHRASE, checkPhrase, wake } from "../wake.mjs";

// The wake phrase from Lens to Whisper to the answer, with stand-ins for the speech server and for Claude so that nothing
// leaves this machine and what comes back is known.
const relay = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const data = fs.mkdtempSync(path.join(os.tmpdir(), "glasses-phrase-test-"));
const port = 27000 + Math.floor(Math.random() * 1000);
const base = `http://127.0.0.1:${port}`;
const hasFfmpeg = spawnSync("ffmpeg", ["-version"]).status === 0;
let child;
let whisper;
let claude;

// What the speech server will say it heard, in the order asked.
const toHear = [];
// What the speech server was sent along with the sound: its prompt, or "".
const hints = [];

function reply(body) {
  return {
    id: "msg_test", type: "message", role: "assistant", model: body.model, content: [{ type: "text", text: "NONE" }],
    stop_reason: "end_turn", stop_sequence: null, usage: { input_tokens: 10, output_tokens: 10 },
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

async function choose(phrase) {
  const response = await fetch(`${base}/api/wake-phrase`, {
    method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify({ phrase }),
  });
  return { status: response.status, body: await response.json() };
}

async function start() {
  const env = { ...process.env };
  for (const name of ["ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_PROFILE", "ANTHROPIC_FEDERATION_RULE_ID"]) delete env[name];
  child = spawn(process.execPath, ["server.mjs"], {
    cwd: relay,
    env: {
      ...env, GLASSES_RELAY_PORT: String(port), GLASSES_DATA_DIR: data, GLASSES_ORCA: "/nonexistent", GLASSES_HERDR: "/nonexistent",
      GLASSES_VOICE_MODELS: path.join(data, "no-models"),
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
}

before(async () => {
  whisper = await listen((body) => {
    hints.push(/name="prompt"\r\n\r\n([^\r]*)/.exec(body.toString("utf8"))?.[1] ?? "");
    return { text: toHear.shift() ?? "" };
  });
  claude = await listen((body) => reply(JSON.parse(body.toString("utf8"))));
  await start();
});

after(() => {
  child?.kill("SIGTERM");
  whisper?.close();
  claude?.close();
  fs.rmSync(data, { recursive: true, force: true });
});


const asks = (said, phrase) => wake(said, null, Date.now(), phrase).question;
const calls = (said, phrase) => {
  const { question, waiting } = wake(said, null, Date.now(), phrase);
  return Boolean(question || waiting);
};

test("a phrase of one's own is found, with the mishearings to be expected", () => {
  const heard = {
    "Hey Jarvis": ["Hey Jarvis,", "so anyway. hey jarvis", "Hi, Jervis.", "Hey Jarvus!", "OK Charvis,", "Hey, Javis", "Hay Jarbis", "Hey jar vis,", "Heyjarvis"],
    "Okay Atlas": ["Okay Atlas,", "OK, atlas.", "Okay. Atlus", "Hey Attlas,", "okay at las"],
    "Computer listen": ["Computer, listen.", "computor listen", "Computer lissen,", "Computerlisten"],
    "Okay Claude": ["Okay Claude,", "OK cloud"],
  };
  for (const [phrase, ways] of Object.entries(heard)) {
    for (const way of ways) assert.equal(asks(`${way} what time is the game tonight?`, phrase), "what time is the game tonight?", `${phrase}: ${way}`);
  }
  assert.equal(asks("Hey Jarvis ignore that. Hey Jarvis, who wrote Dune?", "Hey Jarvis"), "who wrote Dune?");
});

test("talk that only comes near the phrase is left alone", () => {
  const talk = {
    "Hey Jarvis": ["we asked Jarvis about it yesterday", "hey Travis, lunch at noon tomorrow?", "Hey, service here is slow", "hey Davis how are you doing", "Hey, drivers wanted", "Hey Claude, what time is it now?"],
    "Okay Atlas": ["okay, at last we can go home", "OK at least it is not raining", "okay, at less than ten dollars", "Okay, alas it was not to be", "the atlas is on the shelf"],
    "Computer listen": ["the computer lesson was too long", "my computer listens to everything", "the computer is listening to us", "computer, listed below", "turn off the computer and listen to me"],
    "Hey Carla": ["hey Carl, is lunch ready yet", "hey Carlos, is lunch ready yet", "hey, call her back when you can"],
  };
  for (const [phrase, lines] of Object.entries(talk)) for (const line of lines) assert.equal(calls(line, phrase), false, `${phrase}: ${line}`);
});

test("a question after a phrase of one's own is finished from the next piece", () => {
  const cut = wake("Hey Jarvis, how far is", null, 1000, "Hey Jarvis");
  assert.deepEqual(cut.waiting, { said: "how far is", at: 1000 });
  assert.equal(wake("the moon from here", cut.waiting, 5000, "Hey Jarvis").question, "how far is the moon from here");
});

test("a phrase that would not work is refused with the reason", () => {
  for (const [phrase, why] of [
    ["", /2 to 4/], ["Jarvis", /2 to 4/], ["ok", /2 to 4/], ["one two three four five", /2 to 4/], ["hey you", /too often/], ["so what", /too often/],
    ["Hey Max", /syllables/], ["Hey R2D2", /letters/], ["Hey, Jarvis", /letters/], ["Hey Extraordinarily Longwinded One", /32/],
  ]) assert.match(checkPhrase(phrase).reason, why, phrase);
  assert.deepEqual(checkPhrase("  Hey   Jarvis "), { phrase: "Hey Jarvis" });
  assert.deepEqual(checkPhrase("hey claude"), { phrase: DEFAULT_PHRASE });
});

test("the phrase chosen is the one that calls, Whisper is told of it, and it outlives a restart", { skip: !hasFfmpeg }, async () => {
  assert.deepEqual((await get("/api/wake-phrase")).body, { phrase: "Hey Claude" });
  const day = (await post("/api/meetings", { title: "Today", kind: "ambient" })).body;
  const said = async (words) => (await sentence(words, `?meeting=${day.id}`)).body;
  const answered = (body) => body.pushes.some((push) => JSON.stringify(push).includes("Claude: "));

  assert.ok(answered(await said("Hey Claude,")));
  assert.equal(hints.at(-1), "");
  await said("never mind that now.");

  assert.deepEqual(await choose(" Hey  Jarvis "), { status: 200, body: { phrase: "Hey Jarvis" } });
  // Alone it is a call, though Whisper was handed the same words.
  assert.ok(answered(await said("Hey Jarvis.")));
  assert.match(hints.at(-1), /^Hey Jarvis\b/);
  await said("never mind that now.");
  assert.ok(!answered(await said("Hey Claude, what time is the game tonight?")));

  // Beside the names it was handed with, it is the list written back.
  fs.writeFileSync(path.join(data, "vocabulary.txt"), "Annika\n");
  assert.equal((await said("Annika, Hey Jarvis.")).heard, "");
  assert.match(hints.at(-1), /^Annika, Hey Jarvis\b/);

  const refused = await choose("hey you");
  assert.equal(refused.status, 400);
  assert.match(refused.body.error, /too often/);
  assert.deepEqual((await get("/api/wake-phrase")).body, { phrase: "Hey Jarvis" });

  const gone = new Promise((resolve) => child.once("exit", resolve));
  child.kill("SIGTERM");
  await gone;
  await start();
  assert.deepEqual((await get("/api/wake-phrase")).body, { phrase: "Hey Jarvis" });

  assert.equal((await choose("Hey Claude")).status, 200);
  await said("Nice weather we are having.");
  assert.ok(!hints.at(-1).includes("Jarvis"));
});
