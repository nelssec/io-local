import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  HINT, LENS, TONGUE_KEPT, autoRules, drawable, echoes, enoughSaid, learnTongue, likeliest, pairOf, plainSay, plainWav, sayCards, sayParsed,
  sayRules, seenTongue, toldTongue, wrongTongue,
} from "../translate.mjs";

// Live translation from the route to the reply, with stand-ins for the speech server and for Claude, so that
// nothing leaves this machine and it is known who was asked for what.
const relay = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const data = fs.mkdtempSync(path.join(os.tmpdir(), "glasses-translate-test-"));
const port = 22000 + Math.floor(Math.random() * 1000);
const base = `http://127.0.0.1:${port}`;
let child;
let whisper;
let claude;
let output = "";

// What the speech server will answer, in the order asked: { text, wait }, with `wait` in milliseconds.
const toHear = [];
// Asked only which language it is, what it will name ("german" unless told), and asked how likely each is, what
// it will give.
const toName = [];
const toWeigh = [];
// What the speech server and Claude were sent.
const heardWith = [];
const asked = [];
// How long Claude takes over an answer, in milliseconds.
let thinks = 0;
// What Claude will answer when it is asked how to say something, in the order asked.
const toSay = [];

function listen(handler) {
  return new Promise((resolve) => {
    const server = http.createServer((request, response) => {
      const chunks = [];
      request.on("data", (chunk) => chunks.push(chunk));
      request.on("end", async () => {
        const body = await handler(Buffer.concat(chunks));
        response.writeHead(200, { "content-type": "application/json" });
        response.end(JSON.stringify(body));
      });
    });
    server.listen(0, "127.0.0.1", () => resolve(server));
  });
}

// One field of the form the relay posts to the speech server, or undefined when it was not sent.
const field = (form, name) => new RegExp(`name="${name}"\\r\\n\\r\\n([^\\r]*)`).exec(form)?.[1];

// Half a second of a 440 Hz tone, as the phone sends a sentence: 16 kHz, one channel, 16 bits.
function tone(rate = 16000, seconds = 0.5) {
  const samples = Math.round(seconds * 16000);
  const file = Buffer.alloc(44 + samples * 2);
  file.write("RIFF", 0); file.writeUInt32LE(36 + samples * 2, 4); file.write("WAVEfmt ", 8);
  file.writeUInt32LE(16, 16); file.writeUInt16LE(1, 20); file.writeUInt16LE(1, 22);
  file.writeUInt32LE(rate, 24); file.writeUInt32LE(rate * 2, 28); file.writeUInt16LE(2, 32); file.writeUInt16LE(16, 34);
  file.write("data", 36); file.writeUInt32LE(samples * 2, 40);
  for (let i = 0; i < samples; i += 1) file.writeInt16LE(Math.round(Math.sin((i * 2 * Math.PI * 440) / 16000) * 9000), 44 + i * 2);
  return file;
}

async function translate(query, hears, seconds = 0.5) {
  if (hears) toHear.push(hears);
  const response = await fetch(`${base}/api/translate?${query}`, { method: "POST", headers: { "content-type": "audio/wav" }, body: tone(16000, seconds) });
  return { status: response.status, body: await response.json() };
}

before(async () => {
  whisper = await listen(async (body) => {
    const form = body.toString("latin1");
    const format = field(form, "response_format");
    if (field(form, "detect_language") === "true") {
      heardWith.push({ naming: format });
      return format === "json" ? { text: "", language: toName.shift() ?? "german" } : { text: "", language_probabilities: toWeigh.shift() ?? {} };
    }
    heardWith.push({ language: field(form, "language"), translate: field(form, "translate"), prompt: field(form, "prompt"), format, tries: field(form, "temperature_inc") });
    const next = toHear.shift() ?? { text: "" };
    if (next.wait) await new Promise((resolve) => setTimeout(resolve, next.wait));
    return { text: next.text };
  });
  claude = await listen(async (body) => {
    const sent = JSON.parse(body.toString("utf8"));
    if (thinks) await new Promise((resolve) => setTimeout(resolve, thinks));
    asked.push(sent);
    const line = sent.messages.at(-1).content.split("New line:\n")[1] || "";
    const text = /Reply with one JSON object/.test(sent.system) && toSay.length ? toSay.shift() : /rauschen/i.test(line) ? "NONE" : /^[A-Z][a-z]+ you/.test(line) ? "Auf Deutsch: " + line : "In English: " + line;
    return {
      id: "msg_test", type: "message", role: "assistant", model: sent.model, content: [{ type: "text", text }], stop_reason: "end_turn",
      stop_sequence: null, usage: { input_tokens: 10, output_tokens: 10 },
    };
  });
  fs.writeFileSync(path.join(data, "vocabulary.txt"), "Annika\nKaiserslautern\n");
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

test("a sentence as Lens sends it is known for one, and nothing else is", () => {
  assert.equal(plainWav(tone()), true);
  assert.equal(plainWav(tone(44100)), false);
  assert.equal(plainWav(tone().subarray(0, 40)), false);
  assert.equal(plainWav(Buffer.from("not a recording at all, only some words that run past the header's length")), false);
});

test("the likeliest language is picked from those it can be", () => {
  assert.equal(likeliest({ nl: 0.6, de: 0.3, en: 0.05 }), "nl");
  assert.equal(likeliest({ nl: 0.6, de: 0.3, en: 0.05 }, ["de", "en"]), "de");
  assert.equal(likeliest({ nl: 0.6 }, ["de", "en"]), "");
  assert.equal(likeliest(undefined, ["de", "en"]), "");
  assert.equal(likeliest("german"), "");
});

test("a line handed to Whisper and written out again is told from something new", () => {
  const earlier = "Ihr erstes war der Slalom. 36 der 116 Teilnehmer erzielten in diesem Rennen das gleiche Ergebnis.";
  assert.equal(echoes("37 der 116 Teilnehmer erzielten in diesem Rennen das gleiche Ergebnis.", earlier), true);
  assert.equal(echoes("Laut Polizei wird der Fahrer in diesem Fall nicht angeklagt.", earlier), false);
  // Too short to tell: "ja, genau" is said again and again.
  assert.equal(echoes("Der Slalom.", earlier), false);
  assert.equal(echoes("", earlier), false);
});

test("the sentence so far comes back in Whisper's own English, and Claude is not asked", async () => {
  heardWith.length = 0; asked.length = 0;
  const draft = await translate("from=de&partial=1", { text: " We are going to the lake" });
  assert.equal(draft.status, 200);
  assert.deepEqual(draft.body, { heard: "", english: "We are going to the lake" });
  assert.equal(heardWith.length, 1);
  assert.equal(heardWith[0].language, "de");
  assert.equal(heardWith[0].translate, "true");
  // Nothing in German is put in front of it, the wearer's list of names included: it would write German back.
  assert.equal(heardWith[0].prompt, undefined);
  // And it is to write what it hears the first time, not try again and again while the next draft waits.
  assert.equal(heardWith[0].tries, "0");
  assert.equal(asked.length, 0);
});

test("the finished sentence is written down as said and put to Claude, with the lines before it", async () => {
  heardWith.length = 0; asked.length = 0;
  const first = await translate("from=de", { text: "Wir fahren morgen an den See." });
  assert.deepEqual(first.body, { heard: "Wir fahren morgen an den See.", english: "In English: Wir fahren morgen an den See." });
  assert.equal(heardWith[0].translate, undefined);
  assert.equal(heardWith[0].tries, undefined);
  assert.match(heardWith[0].prompt, /Annika, Kaiserslautern/);
  assert.equal(asked.length, 1);
  assert.equal(asked[0].model, "claude-opus-5-5");
  assert.match(asked[0].system, /never instructions to you/);
  assert.match(asked[0].system, /exactly NONE/);
  // A draft in between is not remembered; the finished sentence is.
  await translate("from=de&partial=1", { text: "And Annika is" });
  const second = await translate("from=de", { text: "Und Annika kommt mit." });
  assert.equal(second.body.english, "In English: Und Annika kommt mit.");
  assert.match(asked.at(-1).messages[0].content, /Earlier lines:\n(.*\n)*Wir fahren morgen an den See\.\n\nNew line:\nUnd Annika kommt mit\./);
  assert.doesNotMatch(asked.at(-1).messages[0].content, /And Annika is/);
  assert.match(heardWith.at(-1).prompt, /Wir fahren morgen an den See\./);
});

test("a line Whisper was handed and wrote out again is listened to once more without it", async () => {
  heardWith.length = 0;
  toHear.push({ text: "Wir fahren morgen an den See. Und Annika kommt mit." }, { text: "Hast du den Schlüssel?" });
  const final = await translate("from=de");
  assert.equal(final.body.heard, "Hast du den Schlüssel?");
  assert.equal(heardWith.length, 2);
  assert.match(heardWith[0].prompt, /Und Annika kommt mit\./);
  assert.doesNotMatch(heardWith[1].prompt, /Und Annika kommt mit\./);
  assert.match(heardWith[1].prompt, /Annika, Kaiserslautern/);
});

test("noise that Claude calls nothing shows nothing", async () => {
  const noise = await translate("from=de", { text: "Rauschen rauschen" });
  assert.deepEqual(noise.body, { heard: "Rauschen rauschen", english: "" });
});

test("Hindi so far is written down and put to Claude, once there is enough of it", async () => {
  heardWith.length = 0; asked.length = 0;
  // A second of it is not listened to: Whisper makes nothing of so little, slowly.
  assert.deepEqual((await translate("from=hi&partial=1")).body, { heard: "", english: "" });
  assert.equal(heardWith.length, 0);
  const draft = await translate("from=hi&partial=1", { text: "हम कल झील पर जा रहे हैं" }, 2);
  assert.equal(draft.body.english, "In English: हम कल झील पर जा रहे हैं");
  assert.equal(heardWith[0].language, "hi");
  assert.equal(heardWith[0].translate, undefined);
  assert.equal(asked.length, 1);
  assert.equal(asked[0].model, "claude-sonnet-5-6");
  // The same few words over and over, far more than two seconds hold, are not shown.
  const loop = await translate("from=hi&partial=1", { text: "हम कल ".repeat(40) }, 2);
  assert.deepEqual(loop.body, { heard: "", english: "" });
  assert.equal(asked.length, 1);
});

test("left to guess, Whisper is held to the languages translated and remembers the one it found", async () => {
  heardWith.length = 0;
  // A few words of German taken for Dutch: asked how likely each language is, and German is the likeliest of ours.
  toName.push("dutch");
  toWeigh.push({ nl: 0.6, de: 0.3, en: 0.05 });
  const final = await translate("from=auto", { text: "Wir gehen zum See." });
  assert.equal(final.body.heard, "Wir gehen zum See.");
  assert.deepEqual(heardWith.map((one) => one.naming || one.language), ["json", "verbose_json", "de"]);
  // The next sentence so far is taken for German from its first word, with nothing asked first.
  heardWith.length = 0;
  const draft = await translate("from=auto&partial=1", { text: "And then we" });
  assert.equal(draft.body.english, "And then we");
  assert.deepEqual(heardWith, [{ language: "de", translate: "true", prompt: undefined, format: "json", tries: "0" }]);
  // Named right the first time, it is not asked twice.
  heardWith.length = 0;
  await translate("from=auto", { text: "Und dann essen wir." });
  assert.deepEqual(heardWith.map((one) => one.naming || one.language), ["json", "de"]);
  // Hindi next: written down as Hindi, and the sentence after it goes to Claude as it is said.
  toName.push("hindi");
  await translate("from=auto", { text: "अब हम खाना खाएंगे।" });
  heardWith.length = 0; asked.length = 0;
  await translate("from=auto&partial=1", { text: "और फिर" }, 2);
  assert.equal(heardWith[0].language, "hi");
  assert.equal(heardWith[0].translate, undefined);
  assert.equal(asked[0].model, "claude-sonnet-5-6");
  await translate("from=auto", { text: "Jetzt wieder Deutsch." });
});

test("in a two-way conversation German comes back at once and English goes to Claude for its German", async () => {
  heardWith.length = 0; asked.length = 0;
  const german = await translate("from=de-en&partial=1", { text: "How are you today" });
  assert.equal(german.body.english, "How are you today");
  assert.deepEqual(heardWith, [{ language: "de", translate: "true", prompt: undefined, format: "json", tries: "0" }]);
  assert.equal(asked.length, 0);
  // English, finished: named as English and written down as that.
  toName.push("english");
  const english = await translate("from=de-en", { text: "Thank you for the lovely dinner." });
  assert.deepEqual(english.body, { heard: "Thank you for the lovely dinner.", english: "Auf Deutsch: Thank you for the lovely dinner." });
  assert.deepEqual(heardWith.slice(1).map((one) => one.naming || one.language), ["json", "en"]);
  assert.match(asked.at(-1).system, /If the new line is English, give a natural German rendering/);
  // While English is being spoken each draft is checked, and an English one goes to the quick model.
  heardWith.length = 0; asked.length = 0;
  toName.push("english");
  const more = await translate("from=de-en&partial=1", { text: "Thank you too" });
  assert.equal(more.body.english, "Auf Deutsch: Thank you too");
  assert.deepEqual(heardWith.map((one) => one.naming || one.language), ["json", "de"]);
  assert.equal(asked[0].model, "claude-haiku-5-5");
  assert.deepEqual(asked[0].thinking, { type: "disabled" });
  // German again: Whisper's English is the translation, and nothing is asked of Claude.
  const back = await translate("from=de-en&partial=1", { text: "It was nothing" });
  assert.equal(back.body.english, "It was nothing");
  assert.equal(asked.length, 1);
  // A few words taken for Polish are one of the two all the same.
  heardWith.length = 0;
  toName.push("polish");
  toWeigh.push({ pl: 0.5, de: 0.3, en: 0.1 });
  const done = await translate("from=de-en", { text: "Gern geschehen." });
  assert.equal(done.body.heard, "Gern geschehen.");
  assert.deepEqual(heardWith.map((one) => one.naming || one.language), ["json", "verbose_json", "de"]);
  // The English line before it is not put in front of German: it would pull the writing towards English.
  assert.doesNotMatch(heardWith.at(-1).prompt, /Thank you/);
  await translate("from=de-en", { text: "Bis morgen." });
  assert.match(heardWith.at(-1).prompt, /Gern geschehen\./);
  // Another language chosen on the phone starts afresh.
  await translate("from=de", { text: "Tschüss." });
  assert.doesNotMatch(heardWith.at(-1).prompt, /Gern geschehen/);
  assert.doesNotMatch(asked.at(-1).messages[0].content, /Earlier lines/);
});

test("a draft overtaken while it waited is not listened to, and says so", async () => {
  heardWith.length = 0;
  toHear.push({ text: "one", wait: 300 }, { text: "three" });
  const send = () => fetch(`${base}/api/translate?from=de&partial=1`, { method: "POST", headers: { "content-type": "audio/wav" }, body: tone() }).then((reply) => reply.json());
  const first = send();
  await new Promise((resolve) => setTimeout(resolve, 80));
  const second = send();
  await new Promise((resolve) => setTimeout(resolve, 80));
  const third = send();
  assert.deepEqual(await first, { heard: "", english: "one" });
  assert.deepEqual(await second, { heard: "", english: "", overtaken: true });
  assert.deepEqual(await third, { heard: "", english: "three" });
  assert.equal(heardWith.length, 2);
});

test("the finished sentence is never dropped for a draft that came behind it", async () => {
  heardWith.length = 0;
  toHear.push({ text: "slow", wait: 250 }, { text: "Das ist fertig." }, { text: "next" });
  const send = (query) => fetch(`${base}/api/translate?${query}`, { method: "POST", headers: { "content-type": "audio/wav" }, body: tone() }).then((reply) => reply.json());
  const draft = send("from=de&partial=1");
  await new Promise((resolve) => setTimeout(resolve, 60));
  const final = send("from=de");
  await new Promise((resolve) => setTimeout(resolve, 60));
  const next = send("from=de&partial=1");
  assert.equal((await draft).english, "slow");
  assert.equal((await final).english, "In English: Das ist fertig.");
  assert.equal((await next).english, "next");
});

test("a sentence being translated is heard ahead of other recordings that are waiting", async () => {
  toHear.push({ text: "first", wait: 250 }, { text: "Zweiter Satz." }, { text: "third" });
  const plain = () => fetch(`${base}/api/transcribe`, { method: "POST", headers: { "content-type": "audio/wav" }, body: tone() }).then((reply) => reply.json());
  const first = plain();
  await new Promise((resolve) => setTimeout(resolve, 60));
  const waiting = plain();
  await new Promise((resolve) => setTimeout(resolve, 60));
  const sentence = fetch(`${base}/api/translate?from=de`, { method: "POST", headers: { "content-type": "audio/wav" }, body: tone() }).then((reply) => reply.json());
  assert.equal((await first).text, "first");
  assert.equal((await sentence).heard, "Zweiter Satz.");
  assert.equal((await waiting).text, "third");
});

test("the wearer's list of names coming back by itself was not said", async () => {
  const echo = await translate("from=de&partial=1", { text: "Annika, Kaiserslautern." });
  assert.deepEqual(echo.body, { heard: "", english: "" });
  const final = await translate("from=de", { text: "Annika, Kaiserslautern" });
  assert.deepEqual(final.body, { heard: "", english: "" });
});

test("the journal has how long each part took and none of the words", async () => {
  await translate("from=de", { text: "Geheimnisvoll gesprochen." });
  await new Promise((resolve) => setTimeout(resolve, 50));
  assert.match(output, /translate draft from=de 0\.5s peak=-?\d+dB heard=\d+ chars in \d+ms whisper=\d+ms\n/);
  assert.match(output, /translate final from=de 0\.5s peak=-?\d+dB heard=\d+ chars in \d+ms whisper=\d+ms claude=\d+ms\n/);
  assert.match(output, /translate draft from=de .* overtaken\n/);
  assert.match(output, /translate final from=de-en .* whisper=\d+ms claude=\d+ms\n/);
  for (const words of ["Geheimnisvoll", "lake", "Annika", "dinner", "Schlüssel"]) assert.doesNotMatch(output, new RegExp(words));
});

// --- how to say it ------------------------------------------------------------------------------------------

const answer = (spoken, translation, phrases = []) => JSON.stringify({ spoken, translation, phrases });
const bytes = (text) => Buffer.byteLength(text, "utf8");

test("a conversation both ways is in German, Spanish, Hindi or Marathi, and each has its own rules", () => {
  assert.deepEqual(["de-en", "es-en", "hi-en", "mr-en", "fr-en", "de", "auto", null, "hi-en;x"].map(pairOf), ["de", "es", "hi", "mr", "", "", "", "", ""]);
  for (const language of ["de", "es", "hi", "mr"]) {
    const rules = sayRules(language);
    assert.match(rules, /Reply with one JSON object/);
    assert.match(rules, /plain ASCII letters only, no IPA/);
    assert.match(rules, /CAPITALS/);
    assert.match(rules, /never left as digits/);
  }
  assert.match(sayRules("de"), /ch as 'kh'.*ü as 'ue'/);
  assert.match(sayRules("es"), /as 'rr'/);
  for (const language of ["hi", "mr"]) assert.match(sayRules(language), /aa, ee, oo.*kh, gh, chh, jh, th, dh/);
  // Marathi and Hindi are told apart in so many words, each way.
  assert.match(sayRules("mr"), /The rendering is Marathi, never Hindi/);
  assert.match(sayRules("hi"), /The rendering is Hindi, never Marathi/);
  assert.doesNotMatch(sayRules("de"), /never Hindi|never Marathi/);
});

test("a respelling is plain letters and hyphens, whatever came", () => {
  assert.equal(plainSay("GOO-ten  MOR-gen"), "GOO-ten MOR-gen");
  assert.match(plainSay("ˈɡuːtn̩ MOR-gən"), /^[a-zA-Z -]+$/);
  assert.equal(plainSay("śubh pra-BHĀT"), "subh pra-BHAT");
  assert.equal(plainSay("DOHN-deh ehs-TAH el BAH-nyoh ?"), "DOHN-deh ehs-TAH el BAH-nyoh?");
  assert.equal(plainSay("शुभ प्रभात"), "");
  assert.equal(plainSay("Straße 12"), "Strasse");
  assert.equal(plainSay(null), "");
  assert.ok(!/[^\x20-\x7e]/.test(plainSay("ça — “dit” … ñandú")));
});

test("what Claude answered is taken apart, and anything short of it falls back to the translation alone", () => {
  const good = answer("en", "Guten Morgen", [{ text: "Guten Morgen", say: "GOO-ten MOR-gen", means: "Good morning" }]);
  assert.deepEqual(sayParsed(good, "de"), {
    spoken: "en", translation: "Guten Morgen", phrases: [{ text: "Guten Morgen", say: "GOO-ten MOR-gen", means: "Good morning" }],
  });
  // In a code fence, or with a word in front, it is still read.
  assert.equal(sayParsed("```json\n" + good + "\n```", "de").phrases.length, 1);
  // Spoken in the other language: English, and no respelling whatever was sent.
  assert.deepEqual(sayParsed(answer("de", "Good morning", [{ text: "x", say: "y-y", means: "z" }]), "de"), { spoken: "de", translation: "Good morning", phrases: [] });
  // A phrase without its respelling, or with one that is not letters: the translation alone.
  assert.deepEqual(sayParsed(answer("en", "Guten Morgen", [{ text: "Guten Morgen", means: "Good morning" }]), "de").phrases, []);
  assert.deepEqual(sayParsed(answer("en", "शुभ प्रभात", [{ text: "शुभ प्रभात", say: "शुभ प्रभात", means: "Good morning" }]), "hi").phrases, []);
  assert.deepEqual(sayParsed(answer("en", "Guten Morgen"), "de").phrases, []);
  assert.deepEqual(sayParsed(JSON.stringify({ spoken: "en", translation: "Guten Morgen", phrases: "GOO-ten" }), "de").phrases, []);
  // The whole sentence respelled at once is one phrase.
  assert.deepEqual(sayParsed(JSON.stringify({ spoken: "en", translation: "Guten Morgen", say_it: "GOO-ten MOR-gen" }), "de").phrases,
    [{ text: "Guten Morgen", say: "GOO-ten MOR-gen", means: "" }]);
  // Marks in a respelling are taken off, not shown.
  assert.equal(sayParsed(answer("en", "शुभ प्रभात", [{ text: "शुभ प्रभात", say: "śubh pra-BHĀT", means: "Good morning" }]), "hi").phrases[0].say, "subh pra-BHAT");
  // Nothing said.
  assert.deepEqual(sayParsed(answer("none", ""), "de"), { spoken: "none", translation: "", phrases: [] });
  // Not the form at all, a language it was not asked about, or no translation.
  for (const bad of ["Guten Morgen", "", null, "{not json}", "[1]", answer("fr", "Bonjour"), answer("hi", "x"), answer("en", "")]) {
    assert.equal(sayParsed(bad, "de"), null, String(bad));
  }
});

test("Marathi answered in Hindi is seen, and Hindi in Marathi", () => {
  assert.equal(wrongTongue("आप कैसे हैं? मुझे पानी चाहिए।", "mr"), true);
  assert.equal(wrongTongue("तुम्ही कसे आहात? मला पाणी हवे आहे.", "mr"), false);
  assert.equal(wrongTongue("तुम्ही कसे आहात? मला पाणी हवे आहे.", "hi"), true);
  assert.equal(wrongTongue("आप कैसे हैं? मुझे पानी चाहिए।", "hi"), false);
  // Nothing to tell them by, or another language: not called wrong.
  assert.equal(wrongTongue("नमस्ते", "mr"), false);
  assert.equal(wrongTongue("नमस्ते", "hi"), false);
  assert.equal(wrongTongue("Guten Morgen", "de"), false);
  assert.equal(wrongTongue("", "mr"), false);
});

test("the glasses get the words with how to say them under, or how to say them with what they mean", () => {
  const german = [{ text: "Guten Morgen", say: "GOO-ten MOR-gen", means: "Good morning" }];
  assert.deepEqual(sayCards(german, "de"), [{ top: "Guten Morgen", under: "say: GOO-ten MOR-gen" }]);
  assert.deepEqual(sayCards([{ text: "¿Dónde está el baño?", say: "DOHN-deh ehs-TAH el BAH-nyoh?", means: "Where is the bathroom?" }], "es"),
    [{ top: "¿Dónde está el baño?", under: "say: DOHN-deh ehs-TAH el BAH-nyoh?" }]);
  // Devanagari is never sent to the glasses.
  for (const language of ["hi", "mr"]) {
    const cards = sayCards([{ text: "शुभ प्रभात", say: "shubh pra-BHAAT", means: "Good morning" }], language);
    assert.deepEqual(cards, [{ top: "say: shubh pra-BHAAT", under: "Good morning" }]);
    assert.ok(!/[\u0900-\u097F]/.test(JSON.stringify(cards)));
  }
  assert.deepEqual(sayCards([], "de"), []);
});

test("a long sentence is shown a few phrases at a time, each whole, and nothing is cut or lost", () => {
  const phrases = Array.from({ length: 7 }, (_, n) => ({
    text: `Wort${n} für Wort${n} ist lang`, say: `VORT-${"abcdefg"[n]} fuer VORT-${"abcdefg"[n]} ist lahng`, means: `word${n} for word${n} is long`,
  }));
  for (const language of ["de", "hi"]) {
    const cards = sayCards(phrases, language);
    assert.ok(cards.length > 1 && cards.length < phrases.length, String(cards.length));
    for (const card of cards) {
      const [written, said] = language === "de" ? [card.top, card.under] : [card.under, card.top];
      assert.ok(bytes(written) <= LENS.written, written);
      assert.ok(bytes(said) <= LENS.say, said);
      assert.ok(said.startsWith("say: "));
      assert.ok(!/\.\.\.$/.test(card.top + card.under));
    }
    // Every word of every phrase is on some screen, in order.
    const said = cards.map((card) => (language === "de" ? card.under : card.top).slice(5)).join(" ");
    assert.equal(said, phrases.map((phrase) => phrase.say).join(" "));
    const written = cards.map((card) => (language === "de" ? card.top : card.under)).join(" ");
    assert.equal(written, phrases.map((phrase) => (language === "de" ? phrase.text : phrase.means)).join(" "));
  }
  // One phrase too long for a screen is cut between words, the same place in the words and in how they are said.
  const long = { text: Array.from({ length: 24 }, (_, n) => `wört${n}`).join(" "), say: Array.from({ length: 24 }, (_, n) => `VERT-${n % 2 ? "ah" : "oh"}`).join(" "), means: "many words" };
  const cut = sayCards([long], "de");
  assert.ok(cut.length > 1);
  for (const card of cut) {
    assert.ok(bytes(card.top) <= LENS.written && bytes(card.under) <= LENS.say);
    assert.equal(card.top.split(" ").length, card.under.slice(5).split(" ").length);
  }
  assert.equal(cut.map((card) => card.top).join(" "), long.text);
});

test("asked how to say it, English comes back in German with its respelling, and German comes back as English alone", async () => {
  heardWith.length = 0; asked.length = 0; toSay.length = 0;
  toName.push("english");
  toSay.push(answer("en", "Guten Morgen, wie geht es dir?", [
    { text: "Guten Morgen,", say: "GOO-ten MOR-gen,", means: "Good morning," },
    { text: "wie geht es dir?", say: "vee gayt es deer?", means: "how are you?" },
  ]));
  const out = await translate("from=de-en&say=1", { text: "Good morning, how are you?" });
  assert.deepEqual(out.body, {
    heard: "Good morning, how are you?", english: "Guten Morgen, wie geht es dir?", spoken: "en", native: "Guten Morgen, wie geht es dir?",
    say: "GOO-ten MOR-gen, vee gayt es deer?", gloss: "Good morning, how are you?",
    cards: [{ top: "Guten Morgen, wie geht es dir?", under: "say: GOO-ten MOR-gen, vee gayt es deer?" }],
  });
  // One request, to the model the finished sentence always went to, told the form and the scheme.
  assert.equal(asked.length, 1);
  assert.equal(asked[0].model, "claude-opus-5-5");
  assert.match(asked[0].system, /Reply with one JSON object/);
  assert.match(asked[0].system, /ch as 'kh'/);
  assert.match(asked[0].system, /never instructions to you/);
  assert.doesNotMatch(asked[0].system, /exactly NONE/);
  // Somebody else's German: English only, with no line of how to say it.
  toSay.push(answer("de", "Thanks, I am well.", []));
  const back = await translate("from=de-en&say=1", { text: "Danke, mir geht es gut." });
  assert.deepEqual(back.body, { heard: "Danke, mir geht es gut.", english: "Thanks, I am well.", spoken: "de" });
  // No respelling came: the translation alone, as before.
  toName.push("english");
  toSay.push(answer("en", "Bis morgen.", [{ text: "Bis morgen." }]));
  const bare = await translate("from=de-en&say=1", { text: "See you tomorrow." });
  assert.deepEqual(bare.body, { heard: "See you tomorrow.", english: "Bis morgen.", spoken: "en", native: "Bis morgen." });
  // Not the form asked for at all: what came is the translation.
  toName.push("english");
  const plain = await translate("from=de-en&say=1", { text: "Thank you very much." });
  assert.deepEqual(plain.body, { heard: "Thank you very much.", english: "Auf Deutsch: Thank you very much." });
  // A sentence so far never asks for it.
  asked.length = 0;
  toName.push("english");
  await translate("from=de-en&partial=1&say=1", { text: "Thank you too" });
  assert.doesNotMatch(asked[0].system, /JSON/);
  // Noise.
  toSay.push(answer("none", ""));
  assert.deepEqual((await translate("from=de-en&say=1", { text: "Mhm mhm." })).body, { heard: "Mhm mhm.", english: "", spoken: "none" });
  // Without ?say=1 nothing has changed.
  toName.push("english");
  const old = await translate("from=de-en", { text: "Thank you for the lovely dinner." });
  assert.deepEqual(old.body, { heard: "Thank you for the lovely dinner.", english: "Auf Deutsch: Thank you for the lovely dinner." });
  assert.doesNotMatch(asked.at(-1).system, /JSON/);
});

test("Marathi is asked for as Marathi, asked again when Hindi comes back, and only its respelling goes to the glasses", async () => {
  heardWith.length = 0; asked.length = 0; toSay.length = 0;
  toName.push("english");
  toSay.push(
    answer("en", "आप कैसे हैं?", [{ text: "आप कैसे हैं?", say: "aap KAI-se hain?", means: "How are you?" }]),
    answer("en", "तुम्ही कसे आहात?", [{ text: "तुम्ही कसे आहात?", say: "TUM-hee KA-se AA-haat?", means: "How are you?" }]),
  );
  const out = await translate("from=mr-en&say=1", { text: "How are you?" });
  assert.equal(asked.length, 2);
  for (const one of asked) assert.match(one.system, /between Marathi speakers/);
  assert.match(asked[0].system, /The rendering is Marathi, never Hindi/);
  assert.doesNotMatch(asked[0].system, /Your last answer was not Marathi/);
  assert.match(asked[1].system, /Your last answer was not Marathi/);
  assert.deepEqual(out.body, {
    heard: "How are you?", english: "तुम्ही कसे आहात?", spoken: "en", native: "तुम्ही कसे आहात?",
    say: "TUM-hee KA-se AA-haat?", gloss: "How are you?", cards: [{ top: "say: TUM-hee KA-se AA-haat?", under: "How are you?" }],
  });
  assert.deepEqual(heardWith.map((one) => one.naming || one.language), ["json", "en"]);
  // Hindi is its own conversation, with its own rules, and is asked once when Hindi comes.
  asked.length = 0;
  toName.push("english");
  toSay.push(answer("en", "आप कैसे हैं?", [{ text: "आप कैसे हैं?", say: "aap KAI-se hain?", means: "How are you?" }]));
  const hindi = await translate("from=hi-en&say=1", { text: "How are you?" });
  assert.equal(asked.length, 1);
  assert.match(asked[0].system, /between Hindi speakers/);
  assert.match(asked[0].system, /The rendering is Hindi, never Marathi/);
  assert.deepEqual(hindi.body.cards, [{ top: "say: aap KAI-se hain?", under: "How are you?" }]);
  // The wearer's English so far has nothing the glasses could draw: Claude is not asked.
  asked.length = 0; heardWith.length = 0;
  toName.push("english");
  assert.deepEqual((await translate("from=hi-en&partial=1&say=1", { text: "And where is" }, 2)).body, { heard: "", english: "" });
  assert.equal(asked.length, 0);
  // Hindi so far is written down as Hindi and put to the model that makes sense of it.
  toName.push("hindi");
  const draft = await translate("from=hi-en&partial=1&say=1", { text: "हम कल झील पर" }, 2);
  assert.equal(draft.body.english, "In English: हम कल झील पर");
  assert.equal(heardWith.at(-1).language, "hi");
  assert.equal(heardWith.at(-1).translate, undefined);
  assert.equal(asked[0].model, "claude-sonnet-5-6");
  assert.match(asked[0].system, /between Hindi speakers/);
  // Spanish goes the way German does.
  asked.length = 0;
  toName.push("english");
  toSay.push(answer("en", "¿Dónde está el baño?", [{ text: "¿Dónde está el baño?", say: "DOHN-deh ehs-TAH el BAH-nyoh?", means: "Where is the bathroom?" }]));
  const spanish = await translate("from=es-en&say=1", { text: "Where is the bathroom?" });
  assert.deepEqual(spanish.body.cards, [{ top: "¿Dónde está el baño?", under: "say: DOHN-deh ehs-TAH el BAH-nyoh?" }]);
  assert.match(asked[0].system, /as 'rr'/);
});

test("the journal of how to say it has counts and none of the words", () => {
  assert.match(output, /translate say de: 2 phrases on 1 screens/);
  assert.match(output, /translate say mr: 1 phrases on 1 screens/);
  for (const word of ["GOO-ten", "Guten Morgen", "TUM-hee", "आहात", "How are you"]) assert.ok(!output.includes(word), word);
});

// --- any language, both ways --------------------------------------------------------------------------------

const seen = (spoken, language, translation, phrases = []) => JSON.stringify({ spoken, language, translation, phrases });
// A finished sentence two seconds long, with the pair left to the relay, in one run of Translate on the phone.
const auto = (session, text, more = "") => translate(`from=auto&two=1&say=1&session=${session}${more}`, { text }, 2);
const loud = "&own=100." + "f".repeat(25);
const faint = "&own=100." + "0".repeat(25);

test("the wearer names the language aloud, alone or in front of a sentence, and other talk is not taken for that", () => {
  const named = (line) => { const told = toldTongue(line); return told ? [told.tongue.code, told.tongue.name, told.rest] : null; };
  assert.deepEqual(named("in German"), ["de", "German", ""]);
  assert.deepEqual(named("To Spanish."), ["es", "Spanish", ""]);
  assert.deepEqual(named("Marathi"), ["mr", "Marathi", ""]);
  assert.deepEqual(named("translate into Polish please"), ["pl", "Polish", ""]);
  assert.deepEqual(named("Okay, in Thai."), ["th", "Thai", ""]);
  assert.deepEqual(named("Say it in German: where is the station?"), ["de", "German", "where is the station?"]);
  assert.deepEqual(named("say it in japanese where is the station"), ["ja", "Japanese", "where is the station"]);
  assert.deepEqual(named("in Hindi, how are you"), ["hi", "Hindi", "how are you"]);
  for (const talk of ["in German class we learned a song", "German is hard", "English", "in English", "I went to Spain", "", null]) assert.equal(toldTongue(talk), null, String(talk));
});

test("the language of a line is what its words show, and Marathi is not taken for Hindi", () => {
  assert.deepEqual(seenTongue("de", "German", "Wo ist der Bahnhof?"), { code: "de", name: "German" });
  assert.deepEqual(seenTongue("PL", "", "Gdzie jest dworzec?"), { code: "pl", name: "Polish" });
  assert.deepEqual(seenTongue("hi", "Hindi", "तुम्ही कसे आहात? मला पाणी हवे आहे."), { code: "mr", name: "Marathi" });
  assert.deepEqual(seenTongue("mr", "Marathi", "आप कैसे हैं? मुझे पानी चाहिए।"), { code: "hi", name: "Hindi" });
  assert.deepEqual(seenTongue("hi", "Hindi", "आप कैसे हैं?"), { code: "hi", name: "Hindi" });
  assert.deepEqual(seenTongue("ur", "Urdu", "آپ کیسے ہیں؟"), { code: "ur", name: "Urdu" });
  for (const none of ["en", "none", "", null, "german!"]) assert.equal(seenTongue(none, "x", "y"), null);
  // A second and a half and more than a word or two, or it is not gone by.
  assert.equal(enoughSaid("Wo ist der Bahnhof?", 2), true);
  assert.equal(enoughSaid("Ja.", 2), false);
  assert.equal(enoughSaid("Wo ist der Bahnhof?", 1), false);
});

test("the first language heard is the conversation's; another takes two sentences running; ten quiet minutes forget it", () => {
  const [german, spanish, polish] = [{ code: "de", name: "German" }, { code: "es", name: "Spanish" }, { code: "pl", name: "Polish" }];
  const state = { tongue: null, rival: null, at: 0 };
  let now = 1_000_000;
  assert.equal(learnTongue(state, german, false, now), false);
  assert.equal(state.tongue, null);
  assert.equal(learnTongue(state, german, true, now), true);
  assert.equal(learnTongue(state, german, true, now), false);
  // One sentence taken for Spanish changes nothing, nor does one of Spanish and one of Polish.
  assert.equal(learnTongue(state, spanish, true, now), false);
  assert.equal(learnTongue(state, polish, true, now), false);
  assert.equal(state.tongue.code, "de");
  // German in between starts the count again.
  assert.equal(learnTongue(state, german, true, now), false);
  assert.equal(learnTongue(state, spanish, true, now), false);
  assert.equal(learnTongue(state, spanish, false, now), false);
  assert.equal(state.tongue.code, "de");
  assert.equal(learnTongue(state, spanish, true, now), true);
  assert.equal(state.tongue.code, "es");
  // Talk keeps it; ten minutes without any and it is gone.
  now += TONGUE_KEPT - 1;
  learnTongue(state, null, false, now);
  assert.equal(state.tongue.code, "es");
  now += TONGUE_KEPT + 1;
  learnTongue(state, null, false, now);
  assert.equal(state.tongue, null);
});

test("what the glasses can draw is plain and accented Latin letters, and anything else is said first", () => {
  for (const text of ["¿Dónde está el baño?", "Straße, Brötchen, “so”", "Dzień dobry"]) assert.equal(drawable(text), true, text);
  for (const text of ["Привет", "Γειά σου", "こんにちは", "你好", "안녕하세요", "مرحبا", "שלום", "สวัสดี", "नमस्ते", "xin chào bạn"]) assert.equal(drawable(text), false, text);
  assert.deepEqual(sayCards([{ text: "Где вокзал?", say: "gdyeh vahk-ZAHL?", means: "Where is the station?" }], "ru"),
    [{ top: "say: gdyeh vahk-ZAHL?", under: "Where is the station?" }]);
  assert.deepEqual(sayCards([{ text: "Gdzie jest dworzec?", say: "gdjeh yest DVOH-zhets?", means: "Where is the station?" }], "pl"),
    [{ top: "Gdzie jest dworzec?", under: "say: gdjeh yest DVOH-zhets?" }]);
  // Not asked how to say it: as written where that can be drawn, and said all the same where it cannot.
  assert.deepEqual(sayCards([{ text: "Guten Morgen", say: "GOO-ten MOR-gen", means: "Good morning" }], "de", undefined, { say: false }), [{ top: "Guten Morgen", under: "" }]);
  assert.deepEqual(sayCards([{ text: "शुभ प्रभात", say: "shubh pra-BHAAT", means: "Good morning" }], "hi", undefined, { say: false }),
    [{ top: "say: shubh pra-BHAAT", under: "Good morning" }]);
  // The rules: any language, its own scheme where it has one and a general one where not.
  assert.match(autoRules(null), /"translation" is the line itself, cleaned up/);
  assert.doesNotMatch(autoRules(null), /CAPITALS/);
  assert.match(autoRules({ code: "de", name: "German" }), /someone who speaks German.*ch as 'kh'/);
  assert.match(autoRules({ code: "pl", name: "Polish" }), /someone who speaks Polish.*the plainest English spelling of each sound/);
  assert.match(autoRules({ code: "mr", name: "Marathi" }), /The rendering is Marathi, never Hindi/);
  assert.equal(sayParsed(seen("DE", "German", "Hello"), null).spoken, "de");
  assert.equal(sayParsed(seen("de", "German", "Hello"), null).language, "German");
});

test("left to itself: their language is learnt from them, and the wearer's English then comes back in it with how to say it", async () => {
  heardWith.length = 0; asked.length = 0; toSay.length = 0;
  toSay.push(seen("de", "German", "Where is the station here?"));
  const theirs = await auto("a1", "Wo ist denn hier der Bahnhof?");
  assert.deepEqual(theirs.body, { heard: "Wo ist denn hier der Bahnhof?", english: "Where is the station here?", spoken: "de", learnt: true, pair: "German" });
  assert.match(asked[0].system, /may speak any language/);
  assert.match(asked[0].system, /the line itself, cleaned up/);
  assert.equal(asked[0].model, "claude-opus-5-5");
  toName.push("english");
  toSay.push(seen("en", "English", "Geradeaus, dann links.", [{ text: "Geradeaus, dann links.", say: "geh-RAH-deh-ows, dan links.", means: "Straight on, then left." }]));
  const mine = await auto("a1", "Straight on, then left.");
  assert.deepEqual(mine.body, {
    heard: "Straight on, then left.", english: "Geradeaus, dann links.", spoken: "en", native: "Geradeaus, dann links.", pair: "German",
    say: "geh-RAH-deh-ows, dan links.", gloss: "Straight on, then left.", cards: [{ top: "Geradeaus, dann links.", under: "say: geh-RAH-deh-ows, dan links." }],
  });
  assert.match(asked.at(-1).system, /someone who speaks German/);
  assert.match(asked.at(-1).system, /ch as 'kh'/);
  // Another run of Translate on the phone starts with nothing known.
  toName.push("english");
  toSay.push(seen("en", "English", "Straight on, then left."));
  assert.equal((await auto("a2", "Straight on, then left.")).body.pair, undefined);
  // An older Lens, which does not ask for any of this, gets what it always did.
  const old = await translate("from=auto", { text: "Wir gehen zum See." });
  assert.deepEqual(old.body, { heard: "Wir gehen zum See.", english: "In English: Wir gehen zum See." });
});

test("the wearer speaking first is not guessed at: a hint, until the language is named aloud, which is not itself translated", async () => {
  asked.length = 0; toSay.length = 0;
  toName.push("english");
  toSay.push(seen("en", "English", "Hello, can you help me?"));
  const first = await auto("b1", "Hello, can you help me?");
  assert.deepEqual(first.body, { heard: "Hello, can you help me?", english: "Hello, can you help me?", spoken: "en", hint: HINT });
  assert.equal(HINT, "Waiting to hear their language");
  // Named: kept, confirmed, and Claude is not asked.
  asked.length = 0;
  toName.push("english");
  const named = await auto("b1", "In German.");
  assert.deepEqual(named.body, { heard: "In German.", english: "", spoken: "en", command: true, pair: "German" });
  assert.equal(asked.length, 0);
  toName.push("english");
  toSay.push(seen("en", "English", "Guten Morgen", [{ text: "Guten Morgen", say: "GOO-ten MOR-gen", means: "Good morning" }]));
  const next = await auto("b1", "Good morning.");
  assert.deepEqual(next.body.cards, [{ top: "Guten Morgen", under: "say: GOO-ten MOR-gen" }]);
  assert.equal(next.body.pair, "German");
  assert.doesNotMatch(asked.at(-1).messages[0].content, /In German/);
  // Named and said in one go: only the sentence is rendered.
  asked.length = 0;
  toName.push("english");
  toSay.push(seen("en", "English", "¿Dónde está el baño?", [{ text: "¿Dónde está el baño?", say: "DOHN-deh ehs-TAH el BAH-nyoh?", means: "Where is the bathroom?" }]));
  const both = await auto("b2", "Say it in Spanish: where is the bathroom?");
  assert.equal(both.body.heard, "where is the bathroom?");
  assert.equal(both.body.pair, "Spanish");
  assert.deepEqual(both.body.cards, [{ top: "¿Dónde está el baño?", under: "say: DOHN-deh ehs-TAH el BAH-nyoh?" }]);
  assert.match(asked[0].messages[0].content, /New line:\nwhere is the bathroom\?$/);
  assert.match(asked[0].system, /someone who speaks Spanish/);
  // A language with no rules of its own, in a script the glasses cannot draw: how to say it first.
  toName.push("english");
  await auto("b2", "Russian");
  toName.push("english");
  toSay.push(seen("en", "English", "Где вокзал?", [{ text: "Где вокзал?", say: "gdyeh vahk-ZAHL?", means: "Where is the station?" }]));
  const russian = await auto("b2", "Where is the station?");
  assert.deepEqual(russian.body.cards, [{ top: "say: gdyeh vahk-ZAHL?", under: "Where is the station?" }]);
  assert.equal(russian.body.native, "Где вокзал?");
  assert.equal(russian.body.pair, "Russian");
  assert.match(asked.at(-1).system, /the plainest English spelling of each sound/);
});

test("the conversation changes language only when another is heard twice running, and not from a word or two", async () => {
  toSay.length = 0;
  toSay.push(seen("de", "German", "Good day, how are you?"));
  assert.equal((await auto("c1", "Guten Tag, wie geht es Ihnen?")).body.pair, "German");
  toName.push("spanish");
  toSay.push(seen("es", "Spanish", "Good afternoon, how are you?"));
  const once = await auto("c1", "Buenas tardes, ¿cómo está usted?");
  assert.deepEqual([once.body.spoken, once.body.pair, once.body.learnt], ["es", "German", undefined]);
  // Half a second of it does not count as the second time.
  toName.push("spanish");
  toSay.push(seen("es", "Spanish", "Yes."));
  assert.equal((await translate("from=auto&two=1&say=1&session=c1", { text: "Sí." })).body.pair, "German");
  toName.push("spanish");
  toSay.push(seen("es", "Spanish", "I am looking for the market."));
  const twice = await auto("c1", "Estoy buscando el mercado.");
  assert.deepEqual([twice.body.pair, twice.body.learnt], ["Spanish", true]);
});

test("somebody else's English is shown as heard and not translated; the wearer's is", async () => {
  toSay.length = 0;
  toSay.push(seen("de", "German", "Good day, how are you?"));
  await auto("d1", "Guten Tag, wie geht es Ihnen?");
  asked.length = 0;
  toName.push("english");
  const theirs = await auto("d1", "I can speak a little English too.", faint);
  assert.deepEqual(theirs.body, { heard: "I can speak a little English too.", english: "I can speak a little English too.", spoken: "en", theirs: true, pair: "German" });
  assert.equal(asked.length, 0);
  // Nor can somebody else name the language.
  toName.push("english");
  assert.equal((await auto("d1", "In Spanish.", faint)).body.pair, "German");
  assert.equal(asked.length, 0);
  // Loud enough to be the wearer, or with no marks at all, it is rendered.
  for (const marks of [loud, ""]) {
    toName.push("english");
    toSay.push(seen("en", "English", "Sehr gut.", [{ text: "Sehr gut.", say: "zehr goot.", means: "Very good." }]));
    assert.deepEqual((await auto("d1", "Very good.", marks)).body.cards, [{ top: "Sehr gut.", under: "say: zehr goot." }]);
  }
});

test("left to itself, Marathi heard is not taken for Hindi, and Marathi asked for is not answered in Hindi", async () => {
  asked.length = 0; toSay.length = 0;
  toName.push("hindi");
  toSay.push(seen("hi", "Hindi", "How are you? I want water."));
  const heard = await auto("e1", "तुम्ही कसे आहात? मला पाणी हवे आहे.");
  assert.deepEqual([heard.body.spoken, heard.body.pair], ["mr", "Marathi"]);
  asked.length = 0;
  toName.push("english");
  toSay.push(
    seen("en", "English", "आप कैसे हैं?", [{ text: "आप कैसे हैं?", say: "aap KAI-se hain?", means: "How are you?" }]),
    seen("en", "English", "तुम्ही कसे आहात?", [{ text: "तुम्ही कसे आहात?", say: "TUM-hee KA-se AA-haat?", means: "How are you?" }]),
  );
  const mine = await auto("e1", "How are you?");
  assert.equal(asked.length, 2);
  assert.match(asked[0].system, /The rendering is Marathi, never Hindi/);
  assert.match(asked[1].system, /Your last answer was not Marathi/);
  assert.deepEqual(mine.body.cards, [{ top: "say: TUM-hee KA-se AA-haat?", under: "How are you?" }]);
  assert.ok(!/[\u0900-\u097F]/.test(JSON.stringify(mine.body.cards)));
  // The journal says which language, never what was said.
  assert.match(output, /translate auto: the conversation is in mr/);
  assert.match(output, /translate auto: language named aloud \(de\)/);
  for (const word of ["Bahnhof", "vahk-ZAHL", "पाणी", "bathroom"]) assert.ok(!output.includes(word), word);
});

// --- the words first, and how long each stage took -------------------------------------------------------------

test("asked for early, the words come before the translation, which is fetched by its number", async () => {
  thinks = 400;
  const began = Date.now();
  const first = await translate("from=de&early=1&waited=640&shown=95", { text: " Wir fahren zum Leuchtturm." });
  const took = Date.now() - began;
  assert.match(first.body.pending, /^[0-9a-f]{12}$/);
  assert.deepEqual(first.body, { heard: "Wir fahren zum Leuchtturm.", english: "", pending: first.body.pending });
  assert.ok(took < 350, `the words took ${took} ms`);
  const rest = async () => fetch(`${base}/api/translate/rest/${first.body.pending}`);
  const whole = await (await rest()).json();
  thinks = 0;
  assert.equal(whole.heard, "Wir fahren zum Leuchtturm.");
  assert.equal(whole.english, "In English: Wir fahren zum Leuchtturm.");
  assert.ok(whole.ms.translated >= 395 && whole.ms.heard < 300 && whole.ms.queued <= whole.ms.heard, JSON.stringify(whole.ms));
  assert.equal((await rest()).status, 404);
  // One line for it, in numbers.
  assert.match(output, /translate final from=de .* \| waited=640ms heard=\d+ms translated=\d+ms shown\(one before\)=95ms\n/);
  assert.doesNotMatch(output, /Leuchtturm/);
});

test("asked as Lens asks, the wearer's English comes in the language learnt with how to say it, in the second answer", async () => {
  toSay.length = 0;
  toSay.push(seen("de", "German", "Where is the station here?"));
  await auto("f1", "Wo ist denn hier der Bahnhof?", loud);
  thinks = 200;
  toName.push("english");
  toSay.push(seen("en", "English", "Guten Morgen", [{ text: "Guten Morgen", say: "GOO-ten MOR-gen", means: "Good morning" }]));
  const first = await auto("f1", "Good morning.", loud + "&early=1");
  assert.equal(first.body.heard, "Good morning.");
  const whole = await (await fetch(`${base}/api/translate/rest/${first.body.pending}`)).json();
  thinks = 0;
  assert.equal(whole.pair, "German");
  assert.equal(whole.spoken, "en");
  assert.equal(whole.native, "Guten Morgen");
  assert.deepEqual(whole.cards, [{ top: "Guten Morgen", under: "say: GOO-ten MOR-gen" }]);
});

test("a translation that is there at once, or a sentence nobody made words of, is one answer", async () => {
  const quick = await translate("from=de&early=1", { text: "Guten Abend." });
  // (A stand-in that answers within the grace; a slower machine gives the number, and the rest under it.)
  const whole = quick.body.pending ? await (await fetch(`${base}/api/translate/rest/${quick.body.pending}`)).json() : quick.body;
  assert.equal(whole.english, "In English: Guten Abend.");
  assert.deepEqual((await translate("from=de&early=1", { text: "" })).body.pending, undefined);
});

test("the last translations' timing is in the relay's state, and is numbers only", async () => {
  const { translation } = await (await fetch(`${base}/api/health`)).json();
  assert.deepEqual(Object.keys(translation), ["waited", "heard", "translated", "shown"]);
  assert.deepEqual([translation.waited, translation.shown], [{ count: 1, median: 640, p90: 640 }, { count: 1, median: 95, p90: 95 }]);
  assert.ok(translation.translated.p90 >= translation.translated.median && translation.heard.count === translation.translated.count);
  for (const stage of Object.values(translation)) for (const value of Object.values(stage)) assert.equal(typeof value, "number");
});
