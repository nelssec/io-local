// Runs a relay of its own and takes it through every place that asks a language model something, with stand-ins
// for Whisper, Herdr and the model. The words are made up. The same run is used for every provider, so what
// comes back to the phone can be set side by side.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
export const relayDir = path.resolve(here, "../..");
export const hasFfmpeg = spawnSync("ffmpeg", ["-version"]).status === 0;
export const FROZEN = "2026-03-12T15:04:05.000Z";
const DAY = "2026-03-11"; // the day after the one that is seeded

// What the stand-in model answers, whoever it stands in for: { text } or { call: { name, input } }. `tools`
// are the names of the tools it was given, `web` whether it may search and `schema` whether JSON was asked for.
export function modelAnswer({ system, user, tools = [], web = false }) {
  const said = user.split("New line:\n").at(-1).trim();
  const memory = {
    headline: "Pump order and a launch", brief: "You ordered the pump.",
    working: [{ what: "The pump", state: "Ordered" }], necessary: [{ what: "Pay the pump invoice", why: "or it is not sent", when: "Friday" }],
    mine: [{ task: "Send Priya the drawings", due: "Friday", from: "Priya" }], others: [{ who: "Priya", task: "Book the crane", due: "" }],
    highlights: [{ kind: "figure", text: "The pump costs 1,240 euros" }], people: [{ name: "Priya", note: "Runs the site" }],
    threads: [{ title: "Pump", state: "Ordered" }],
  };
  if (web) return { text: "Sunny, 31 C in Lisbon today" };
  if (system.startsWith("Someone wearing smart glasses has said one thing")) {
    if (/remind me/i.test(user)) return { call: { name: "add_todo", input: { title: "Call the front desk", due: "2026-03-13T16:00" } } };
    if (/pump cost/i.test(user)) return { call: { name: "recall", input: { from: "", to: "", words: ["pump"] } } };
    if (/weather in Lisbon/i.test(user)) return { call: { name: "look_up", input: { query: "Lisbon weather today" } } };
    return { text: "GENERAL" };
  }
  if (system.startsWith("You keep the memory")) {
    return { text: JSON.stringify(/'moments' are/.test(system) ? { ...memory, moments: [{ time: "09:00", title: "Pump", gist: "Ordered." }] }
      : { ...memory, days: [{ day: "2026-03-10", headline: "Pump order and a launch" }] }) };
  }
  if (/morning briefing/.test(system)) return { text: JSON.stringify({ lines: ["Pay the pump invoice by Friday"] }) };
  if (/Each numbered line/.test(system)) return { text: JSON.stringify({ lines: user.split("\n").map((line) => "Now: " + line.replace(/^\d+\. /, "")) }) };
  if (/about to walk into a meeting/.test(system)) return { text: JSON.stringify({ lines: ["The pump costs 1,240 euros"] }) };
  if (system.startsWith("Rewrite the card")) return { text: "Actually: the Great Wall cannot be seen from the Moon." };
  if (/You ride along/.test(system)) {
    if (/far is the moon/i.test(said)) return { text: "384,400 km on average" };
    if (/from the moon/i.test(said)) return { text: "Actually: the Great Wall of China cannot be seen from the Moon with the naked eye, whatever the schoolbooks say, and astronauts have said so many times over." };
    if (/weather in Lisbon/i.test(said)) return { text: "LOOKUP: Lisbon weather today" };
    if (/send Sam/i.test(said)) return { text: "To do: send Sam the report by Friday" };
    return { text: "NONE" };
  }
  if (system.startsWith("Turn the note into a reminder")) return { text: '{"title": "Send Sam the report", "due": "2026-03-13T09:00:00+00:00"}' };
  if (/silent meeting copilot/.test(system)) return { text: "Ask: who pays for the crane?" };
  if (/quietly listen to the wearer's day/.test(system)) return { text: "Remember: crane on Thursday at nine" };
  if (/You write up meetings/.test(system)) return { text: JSON.stringify({
    title: "Pump and crane", point: [{ text: "The crane has to come on Thursday.", lines: [1] }], summary: [{ text: "Nobody has said who pays for it.", lines: [1] }, { text: "It rained.", lines: [] }],
    decisions: [], tasks: [{ who: "Priya", task: "Book the crane", due: "Thursday", when: "2026-03-12T09:00", lines: [1] }], questions: [],
  }) };
  if (system.startsWith("From a meeting write-up")) return { text: '```json\n{"todos": [{"title": "Pay the pump invoice", "due": null}]}\n```' };
  if (system.startsWith("You condense a coding agent")) return { text: "The tests pass." };
  if (/asked about their own past/.test(system)) return { text: "1,240 euros. (Tue 9:00 AM)" };
  if (/Reply with one JSON object/.test(system)) {
    if (/pärchen|Bahnhof/i.test(said)) return { text: '{"spoken": "de", "language": "German", "translation": "Where is the station?"}' };
    return { text: '{"spoken": "en", "language": "English", "translation": "Guten Morgen", "phrases": [{"text": "Guten Morgen", "say": "GOO-ten MOR-gen", "means": "Good morning"}]}' };
  }
  if (/live interpreter/.test(system)) return { text: "In the other language: " + said };
  if (/Answer the wearer's question/.test(system)) return { text: /capital of France/i.test(user) ? "Paris." : "I can't tell without looking." };
  throw new Error("The stand-in model was asked something it does not know: " + system.slice(0, 80));
}

function listen(handler) {
  return new Promise((resolve) => {
    const server = http.createServer((request, response) => {
      const chunks = [];
      request.on("data", (chunk) => chunks.push(chunk));
      request.on("end", () => handler(request, Buffer.concat(chunks), response));
    });
    server.listen(0, "127.0.0.1", () => resolve(server));
  });
}
export { listen };

export function json(response, status, body, headers = {}) {
  response.writeHead(status, { "content-type": "application/json", ...headers });
  response.end(JSON.stringify(body));
}

function tone(seconds = 2.5) {
  const samples = Math.round(seconds * 16000);
  const wav = Buffer.alloc(44 + samples * 2);
  wav.write("RIFF", 0); wav.writeUInt32LE(36 + samples * 2, 4); wav.write("WAVEfmt ", 8);
  wav.writeUInt32LE(16, 16); wav.writeUInt16LE(1, 20); wav.writeUInt16LE(1, 22);
  wav.writeUInt32LE(16000, 24); wav.writeUInt32LE(32000, 28); wav.writeUInt16LE(2, 32); wav.writeUInt16LE(16, 34);
  wav.write("data", 36); wav.writeUInt32LE(samples * 2, 40);
  for (let i = 0; i < samples; i += 1) wav.writeInt16LE(Math.round(Math.sin((i * 2 * Math.PI * 440) / 16000) * 9000), 44 + i * 2);
  return wav;
}

function seed(data) {
  fs.mkdirSync(path.join(data, "meetings"), { recursive: true });
  fs.writeFileSync(path.join(data, "vocabulary.txt"), "Priya\nKaiserslautern\n");
  fs.writeFileSync(path.join(data, "profile.txt"), "Builds pumping stations.\n");
  const start = Date.parse("2026-03-10T09:00:00Z");
  fs.writeFileSync(path.join(data, "meetings", "20260310-090000-day1.json"), JSON.stringify({
    id: "20260310-090000-day1", title: "Listening", kind: "ambient", started: new Date(start).toISOString(), ended: new Date(start + 3600000).toISOString(),
    segments: Array.from({ length: 20 }, (_unused, seq) => ({ seq, at: new Date(start + seq * 30000).toISOString(), text: `Piece ${seq}: the pump costs 1,240 euros and Priya will book the crane for the site.` })),
    notes: [], summary: "",
  }));
  const herdr = path.join(data, "herdr");
  fs.writeFileSync(herdr, `#!${process.execPath}
const args = process.argv.slice(2);
if (args[0] === "agent" && args[1] === "list") console.log(JSON.stringify({ result: { agents: [{ pane_id: "w1:p1", agent: "claude", agent_status: "idle", tab_id: "t1", terminal_title: "relay", cwd: "/tmp", state_change_seq: 1 }] } }));
else if (args[0] === "tab") console.log(JSON.stringify({ result: { tabs: [] } }));
else if (args[1] === "read") console.log("All 12 tests pass. The work is finished.");
else process.exit(1);
`, { mode: 0o755 });
  return herdr;
}

// Starts a relay with `env` on top of the least it needs. `config` is what its local.json holds.
export async function startRelay({ env = {}, config = null, frozen = true, whisperPort = 9 } = {}) {
  const data = fs.mkdtempSync(path.join(os.tmpdir(), "glasses-every-call-"));
  const herdr = seed(data);
  const local = path.join(data, "local.json");
  if (config !== null) fs.writeFileSync(local, typeof config === "string" ? config : JSON.stringify(config));
  const kept = Object.fromEntries(["PATH", "HOME", "LANG", "XDG_RUNTIME_DIR"].filter((name) => process.env[name]).map((name) => [name, process.env[name]]));
  const probe = await listen(() => {});
  const port = probe.address().port;
  await new Promise((resolve) => probe.close(resolve));
  const child = spawn(process.execPath, [...(frozen ? ["--import", path.join(here, "frozen-clock.mjs")] : []), "server.mjs"], {
    cwd: relayDir,
    env: {
      ...kept, TZ: "UTC", FROZEN_AT: FROZEN, GLASSES_RELAY_PORT: String(port), GLASSES_DATA_DIR: data, GLASSES_TURN_QUIET_MS: "0", GLASSES_ORCA: "/nonexistent", GLASSES_HERDR: herdr,
      GLASSES_LOCAL_CONFIG: local, GLASSES_VOICE_MODELS: path.join(data, "no-models"), GLASSES_WHISPER_URL: `http://127.0.0.1:${whisperPort}`, ...env,
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  const relay = { data, base: `http://127.0.0.1:${port}`, output: "", child };
  child.stdout.on("data", (chunk) => { relay.output += chunk; });
  child.stderr.on("data", (chunk) => { relay.output += chunk; });
  relay.stop = async () => {
    if (child.exitCode === null) {
      const gone = new Promise((resolve) => child.once("exit", resolve));
      child.kill("SIGTERM");
      await gone;
    }
    fs.rmSync(data, { recursive: true, force: true });
  };
  relay.get = async (route) => {
    const response = await fetch(relay.base + route);
    return { status: response.status, body: await response.json() };
  };
  relay.send = async (method, route, body) => {
    const sound = Buffer.isBuffer(body);
    const response = await fetch(relay.base + route, { method, headers: { "content-type": sound ? "audio/wav" : "application/json" }, body: sound ? body : JSON.stringify(body ?? {}) });
    return { status: response.status, body: await response.json() };
  };
  await until(() => {
    if (child.exitCode !== null) throw new Error("Relay exited: " + relay.output);
    return relay.output.includes("glasses relay on");
  }, "the relay to start");
  return relay;
}

export async function until(ready, what, limit = 15000) {
  const began = performance.now();
  while (!ready()) {
    if (performance.now() - began > limit) throw new Error("Waited too long for " + what);
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
}

// Every call site, one after another. Returns { name: what the phone got }. `count` gives how many requests
// the model has had, to see that each step asked it something.
export async function everyCall({ env, config, count }) {
  const toHear = [];
  const whisper = await listen((_request, body, response) => {
    const form = body.toString("latin1");
    json(response, 200, /name="detect_language"\r\n\r\ntrue/.test(form) ? { text: "", language: toHear[0]?.language ?? "english", language_probabilities: { [toHear[0]?.code ?? "en"]: 0.97 } } : { text: toHear.shift()?.text ?? "" });
  });
  const relay = await startRelay({ env, config, whisperPort: whisper.address().port });
  const got = {};
  const step = async (name, ask, least = 1) => {
    const before = count();
    const { status, body } = await ask();
    assert.equal(status, 200, `${name}: ${JSON.stringify(body)}\n${relay.output}`);
    assert.ok(count() - before >= least, `${name} asked the model ${count() - before} times`);
    got[name] = body;
    return body;
  };
  const hear = (route, text, language = "english", code = "en") => {
    toHear.length = 0;
    toHear.push({ text, language, code });
    return relay.send("POST", route, tone());
  };
  try {
    // The write-up of what was overheard starts by itself three seconds in; the rest waits for it.
    await until(() => /wrote up \d+ pieces|write-ups: /.test(relay.output), "the overheard conversation's write-up");
    got.overheard = (await relay.get("/api/meetings")).body.meetings.filter((m) => m.hasSummary).map((m) => m.title);
    got.todos = (await relay.get("/api/todos")).body.todos.map((t) => t.title);
    await step("memory day", () => relay.get("/api/memory/day/2026-03-10"));
    await step("memory span", () => relay.get("/api/memory/span/2026-03-10/2026-03-10"));
    await step("briefing", () => relay.get("/api/briefing/" + DAY));
    await step("nudges", () => relay.get("/api/nudges"));
    await step("prep", () => relay.send("POST", "/api/prep", { title: "Pump installation", start: "2026-03-12T16:00:00Z", people: ["Priya"] }));
    await step("ask general", () => relay.send("POST", "/api/ask", { question: "What is the capital of France?" }), 2);
    await step("ask web", () => relay.send("POST", "/api/ask", { question: "What is the weather in Lisbon?" }), 2);
    await step("ask memory", () => relay.send("POST", "/api/ask", { question: "What did the pump cost?" }), 3);
    await step("ask keep", () => relay.send("POST", "/api/ask", { question: "Remind me to call the front desk tomorrow at four" }), 2);
    await step("agent", () => relay.get("/api/agents/w1:p1/reply"));
    await step("translate", () => hear("/api/translate?from=de", "Wir fahren an den See.", "german", "de"));
    await step("translate both ways", () => hear("/api/translate?from=de-en", "Wir fahren an den See.", "german", "de"));
    await step("translate draft Hindi", () => hear("/api/translate?from=hi&partial=1", "Hum kal aayenge", "hindi", "hi"));
    await hear("/api/translate?from=de-en", "Good evening to you.");
    await step("translate draft English", () => hear("/api/translate?from=de-en&partial=1", "Good morning to you"));
    await step("translate say", () => hear("/api/translate?from=de-en&say=1", "Good morning."));
    await step("translate auto", () => hear("/api/translate?from=auto&two=1&say=1&session=a", "Wo ist denn hier der Bahnhof bitte?", "german", "de"));
    await step("translate auto back", () => hear("/api/translate?from=auto&two=1&say=1&session=a", "Good morning."));
    await step("card", () => hear("/api/proactive", "How far is the moon?"));
    await step("card shortened", () => hear("/api/proactive", "You can see the Great Wall from the moon."), 2);
    await step("card looked up", () => hear("/api/proactive?wait=1", "What is the weather in Lisbon?"));
    const meeting = (await relay.send("POST", "/api/meetings", { title: "" })).body.id;
    const long = "Priya says the crane has to come on Thursday, and nobody has said who pays for it yet. ".repeat(4).trim();
    await step("meeting piece", async () => {
      const before = count();
      const heard = await hear(`/api/meetings/${meeting}/audio?seq=1`, long);
      await until(() => count() > before, "the live note");
      return heard;
    });
    // The note comes after the reply, so whether it is in there is a matter of luck.
    delete got["meeting piece"].note;
    await until(() => fs.readFileSync(path.join(relay.data, "meetings", meeting + ".json"), "utf8").includes("who pays for the crane?"), "the live note to be kept").catch(() => {});
    got["meeting note"] = (await relay.get("/api/meetings/" + meeting)).body.notes.map((note) => note.text);
    got["meeting written up"] = (await step("meeting finish", () => relay.send("POST", `/api/meetings/${meeting}/finish`, {}), 2)).summary;
    delete got["meeting finish"];
    const day = (await relay.send("POST", "/api/meetings", { kind: "ambient" })).body.id;
    await step("day piece", () => hear(`/api/meetings/${day}/audio?seq=1`, long), 2);
    got["day piece"].note &&= got["day piece"].note.text;
    await step("hey", () => hear(`/api/proactive?meeting=${day}&wait=1`, `Hey ${config?.ai ? "Assistant" : "Claude"}, what is the capital of France?`), 2);
    await step("task to reminder", () => hear(`/api/proactive?meeting=${day}&wait=1`, "I'll send Sam the report by Friday."), 2);
    // Made from a number drawn by lot.
    for (const name of ["memory day", "memory span"]) delete got[name].memory.stamp;
    got.health = (await relay.get("/api/health")).body.model;
    got.phrase = (await relay.get("/api/wake-phrase")).body.phrase;
    return { got, output: relay.output };
  } finally {
    await relay.stop();
    whisper.close();
  }
}
