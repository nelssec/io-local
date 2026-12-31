import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
import { clearer, heardWords, onlyClicks, saysSomething, wordsOnly } from "../nonspeech.mjs";
import { mediaDesk, noted } from "../media.mjs";
import { json, listen, startRelay } from "./support/every-call.mjs";
import { cough, keys, mixed, rumble, silence, taps, tone, voice, wavOf } from "./support/sounds.mjs";

// Sound that is not speech, and speech that is hard to hear. All of it is made up here: nothing is a recording.

test("clicks, taps and typing are told by their sound, loud or faint", () => {
  for (const level of [300, 3000, 20000]) {
    for (const seconds of [1, 4, 9]) {
      assert.equal(onlyClicks(wavOf(taps(seconds, level))), true, `taps ${level} ${seconds}s`);
      assert.equal(onlyClicks(wavOf(keys(seconds, level))), true, `typing ${level} ${seconds}s`);
      assert.equal(onlyClicks(wavOf(mixed(keys(seconds, level), rumble(seconds, level / 60)))), true, `typing with a hum ${level}`);
    }
  }
});

test("a voice is never taken for clicks: short, long, under noise, or with somebody typing beside it", () => {
  for (const noise of [0, 100, 600, 2000]) {
    for (const said of [[[0.35, 140]], [[0.2, 210], [0.25, 180]], [[0.3, 110], [0.15, 120], [0.4, 100], [0.3, 115]]]) {
      const words = voice(said, 3000);
      assert.equal(onlyClicks(wavOf(mixed(words, rumble(words.length / 16000, noise)))), false);
      assert.equal(onlyClicks(wavOf(mixed(words, keys(words.length / 16000, 3000)))), false, "typing beside it");
    }
  }
  for (const other of [silence(2), tone(2), cough(1), rumble(3, 3000), []]) assert.equal(onlyClicks(wavOf(other)), false);
  assert.equal(onlyClicks(Buffer.alloc(10)), false);
});

test("the copy for the second look has lost the rumble and kept the voice", () => {
  const level = (samples) => Math.sqrt(samples.reduce((sum, one) => sum + one * one, 0) / samples.length);
  const floats = (samples) => Float32Array.from(samples, (one) => one / 32768);
  const words = voice([[1, 180]], 1000);
  const car = rumble(1.2, 6000);
  assert.ok(level(floats(car)) > 2 * level(floats(words)));
  const both = clearer(floats(mixed(words, car)));
  const alone = clearer(floats(mixed(silence(words.length / 16000), car)));
  assert.equal(both.length, Math.max(words.length, car.length));
  assert.ok(level(both) > 0.03 && Math.max(...both) <= 1);
  // Lifted to the same level the rumble alone is brought up as well, but never by more than 20 times.
  assert.ok(level(alone) <= 0.051);
  assert.ok(clearer(new Float32Array(0)).length === 0);
});

const said = (text, sound) => wordsOnly(text, sound, noted).text;

test("a name for a sound is not a line", () => {
  for (const text of ["[typing]", "(keyboard clicking)", "*sigh*", "[BLANK_AUDIO]", "♪ ♪", "♪♪♪", "[Music]", "(laughs) (coughs)", "[ Silence ]", "*breathing heavily*", "...", "(Geräusche)", "(speaking in foreign language)", "Ha ha ha!", "Hahaha.", "Phew."]) {
    assert.equal(said(text), "", text);
  }
  assert.equal(said("[typing] So I said to him, (sighs) not today."), "So I said to him, not today.");
  assert.equal(said("Well (coughs), maybe."), "Well, maybe.");
  // Brackets and stars around words are words, and a hum of agreement is an answer.
  for (const text of ["The total (with tax) is 40 euros.", "Mm-hmm.", "Uh-huh.", "Hmm.", "Haha, that is what he said.", "Yes.", "No.", "Knock on the door first."]) assert.equal(said(text), text);
  // The words of a song stay for the rule about television, and it is told of the music taken out.
  assert.equal(said("♪ Baby come back to me ♪"), "♪ Baby come back to me ♪");
  assert.deepEqual(wordsOnly("(laughter) And then he fell.", {}, noted), { text: "And then he fell.", why: "", noted: true });
  assert.equal(wordsOnly("[upbeat music]", {}, noted).noted, true);
  assert.equal(wordsOnly("[typing] And then he fell.", {}, noted).noted, false);
});

test("a short Thank you said by a person stays, and one made of noise goes", () => {
  const person = { speech: 0.6, doubt: false, noSpeech: 0.05, sure: -0.35 };
  for (const text of ["Thank you.", "Thank you very much.", "Bye.", "Okay.", "You.", "Yeah.", "Danke."]) {
    assert.equal(said(text, person), text, text);
    // Nothing known beside the words: the word is taken.
    assert.equal(said(text), text);
    assert.equal(said(text, { speech: 0.6 }), text);
    for (const noise of [{ ...person, noSpeech: 0.8 }, { ...person, sure: -1.3 }, { ...person, doubt: true }, { ...person, speech: 4 }]) {
      assert.deepEqual([said(text, noise), wordsOnly(text, noise).why], ["", "made up"], `${text} ${JSON.stringify(noise)}`);
    }
  }
  // A sentence with more in it is not one of them, whatever its first words.
  assert.equal(said("Thank you, Dana, I will send it.", { ...person, speech: 4 }), "Thank you, Dana, I will send it.");
});

test("the same words over and over are Whisper's own, and saying no four times is not", () => {
  assert.equal(said("No, no, no, no!", { speech: 1.4 }), "No, no, no, no!");
  assert.equal(said("the the the the the the the the the", { speech: 0.9 }), "");
  assert.equal(said("I'm sorry. I'm sorry. I'm sorry. I'm sorry. I'm sorry.", { speech: 1, noSpeech: 0.7 }), "");
  assert.equal(said("okay ".repeat(20), { speech: 9 }), "");
  assert.equal(said("Row, row, row your boat gently down the stream.", { speech: 3 }), "Row, row, row your boat gently down the stream.");
});

test("speech found at the second look is kept when Whisper is sure of it, and a guess is not", () => {
  const line = "We could meet at three on Tuesday.";
  assert.equal(said(line, { speech: 2, doubt: true, noSpeech: 0.3, sure: -0.4 }), line);
  assert.equal(said(line, { speech: 2, doubt: true, noSpeech: 0.3, sure: -0.9 }), "");
  assert.equal(said(line, { speech: 2, doubt: true }), line);
  assert.equal(said("Meet Tuesday.", { speech: 2, doubt: true }), "");
  // Without a doubt the detector's word stands, until Whisper says itself that nobody spoke.
  assert.equal(said(line, { speech: 2, noSpeech: 0.3, sure: -1.2 }), line);
  assert.equal(said(line, { speech: 2, noSpeech: 0.7, sure: -1.2 }), "");
});

test("each stretch of Whisper's answer is judged by its own figures, and the times of the others stay", () => {
  const one = (start, text, noSpeech, sure) => ({ start, end: start + 2, text, no_speech_prob: noSpeech, avg_logprob: sure, words: [{ start, end: start + 1, word: text }] });
  const reply = { text: " The crane comes Thursday. Thank you. (typing) Bring the plans.", segments: [
    one(0, " The crane comes Thursday.", 0.1, -0.2), one(3, " Thank you.", 0.9, -1.1), one(6, " (typing) Bring the plans.", 0.1, -0.3)] };
  const heard = heardWords(reply, { speech: 6, doubt: false }, noted);
  assert.equal(heard.text, "The crane comes Thursday. Bring the plans.");
  assert.deepEqual(heard.segments.map((segment) => [segment.start, segment.text.trim(), segment.words.length]), [[0, "The crane comes Thursday.", 1], [6, "Bring the plans.", 0]]);
  const untouched = { text: "All good.", segments: [one(0, " All good.", 0.1, -0.2)] };
  assert.equal(heardWords(untouched, { speech: 1 }).segments, untouched.segments);
  // A server that gives the words alone is taken at its word.
  assert.equal(heardWords({ text: "Thank you." }, { speech: 0.6 }).text, "Thank you.");
  assert.deepEqual(heardWords({ text: "" }).text, "");
});

test("a line of nothing but hums is not worth a card", () => {
  for (const text of ["Hmm.", "Uh, um.", "Ah.", "", "...", "Mm."]) assert.equal(saysSomething(text), false, text);
  for (const text of ["Yes.", "Mm-hmm, Friday.", "Uh, no.", "Oh dear."]) assert.equal(saysSomething(text), true, text);
});

test("music that is no longer a line still tells a film from talk", () => {
  const start = Date.parse("2026-03-10T09:00:00Z");
  const verdict = (keep) => {
    const desk = mediaDesk({ file: "/nonexistent/media.json", person: () => null, log: () => {} });
    const meeting = { id: "one", segments: [] };
    let media = false;
    for (let i = 0; i < 40; i += 1) {
      const at = new Date(start + i * 10000).toISOString();
      if (i % 2 && keep) desk.wordless("one", { at, sound: { s: 9 } });
      else if (!(i % 2)) {
        meeting.segments.push({ at, text: "Run.", own: 0, ownOf: 450, sound: { s: 9 } });
        media = desk.weigh(meeting);
      }
    }
    assert.ok(meeting.segments.every((line) => line.text === "Run."));
    return media;
  };
  assert.deepEqual([verdict(true), verdict(false)], [true, false]);
});

// --- through the relay ------------------------------------------------------------------------------------------

let whisper;
let model;
let relay;
const answers = [];
const forms = [];
before(async () => {
  whisper = await listen((_request, body, response) => {
    forms.push(body.toString("latin1"));
    json(response, 200, answers.shift() ?? { text: "" });
  });
  model = await listen((_request, body, response) => json(response, 200, {
    id: "msg_test", type: "message", role: "assistant", model: "m", content: [{ type: "text", text: "NONE" }], stop_reason: "end_turn", stop_sequence: null, usage: { input_tokens: 1, output_tokens: 1 },
  }));
  relay = await startRelay({
    frozen: false, whisperPort: whisper.address().port,
    env: { ANTHROPIC_BASE_URL: `http://127.0.0.1:${model.address().port}`, ANTHROPIC_API_KEY: "test-key-not-real" },
  });
});
after(async () => {
  await relay?.stop();
  whisper?.close();
  model?.close();
});

const figures = (text, noSpeech, sure) => ({ text, segments: [{ start: 0, end: 1, text, no_speech_prob: noSpeech, avg_logprob: sure }] });
const words = (answer, wav, query = "") => {
  answers.length = 0;
  answers.push(answer);
  return relay.send("POST", `/api/proactive${query}`, wav);
};

test("typing never reaches Whisper, and a real Thank you becomes a line where an invented one does not", async () => {
  const day = (await relay.send("POST", "/api/meetings", { kind: "ambient" })).body.id;
  const asked = forms.length;
  const typing = await words(figures("Thank you.", 0.1, -0.2), wavOf(keys(3, 3000)), `?meeting=${day}`);
  assert.deepEqual([typing.status, typing.body.heard, forms.length], [200, "", asked]);

  const thanks = wavOf(voice([[0.25, 200], [0.3, 180]], 3000));
  assert.equal((await words(figures(" Thank you.", 0.05, -0.3), thanks, `?meeting=${day}`)).body.heard, "Thank you.");
  assert.equal((await words(figures(" Thank you.", 0.85, -0.9), thanks, `?meeting=${day}`)).body.heard, "");
  assert.equal((await words(figures(" (keyboard clicking)", 0.2, -0.4), thanks, `?meeting=${day}`)).body.heard, "");
  // As a piece of a longer recording as well.
  answers.length = 0;
  answers.push(figures(" *sighs*", 0.2, -0.4));
  assert.equal((await relay.send("POST", `/api/meetings/${day}/audio?seq=9`, thanks)).body.text, "");
  assert.deepEqual((await relay.get(`/api/meetings/${day}`)).body.segments.map((line) => line.text), ["Thank you."]);
  // What Whisper is asked for: its own figures, and not the two passes that cost time.
  assert.match(forms.at(-1), /name="response_format"\r\n\r\nverbose_json/);
  assert.match(forms.at(-1), /name="no_language_probabilities"\r\n\r\ntrue/);
  assert.match(forms.at(-1), /name="token_timestamps"\r\n\r\nfalse/);
  // The log says why and how much, never what.
  assert.match(relay.output, /3\.0s, not transcribed/);
  assert.match(relay.output, /left out, made up/);
  assert.doesNotMatch(relay.output, /Thank you|keyboard clicking/);
});

// --- the real detector, where GLASSES_TEST_VAD names its model file ---------------------------------------------------------------------

const model_ = process.env.GLASSES_TEST_VAD || "";
test("the detector itself: neither look takes a noise for speech", { skip: !fs.existsSync(model_) }, () => {
  const sherpa = createRequire(path.join(import.meta.dirname, "../package.json"))("sherpa-onnx-node");
  const detector = (threshold) => new sherpa.Vad({
    sileroVad: { model: model_, threshold, minSilenceDuration: 0.25, minSpeechDuration: 0.25, windowSize: 512, maxSpeechDuration: 20 }, sampleRate: 16000, numThreads: 1, provider: "cpu", debug: false,
  }, 60);
  const seconds = (vad, samples) => {
    vad.reset();
    for (let at = 0; at + 512 <= samples.length; at += 512) vad.acceptWaveform(samples.subarray(at, at + 512));
    vad.flush();
    let all = 0;
    for (; !vad.isEmpty(); vad.pop()) all += vad.front(false).samples.length / 16000;
    return all;
  };
  const [first, second] = [detector(0.5), detector(0.3)];
  const floats = (samples) => Float32Array.from(samples, (one) => Math.max(-1, Math.min(1, one / 32768)));
  for (const noise of [keys(6, 3000), taps(6, 3000), tone(6), rumble(6, 6000), cough(2), silence(3)]) {
    assert.ok(seconds(first, floats(noise)) < 0.3);
    assert.ok(seconds(second, clearer(floats(noise))) < 0.5);
  }
});
