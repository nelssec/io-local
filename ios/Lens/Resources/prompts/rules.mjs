// The rules that the desktop relay and Lens without a relay both follow: when the wake phrase was said, what timer
// was asked for, whether a reply is a card, how a translation is taken apart. Words in, words out.
//
// This one file runs unchanged as a module in Node and as a plain script in JavaScriptCore, so it has no `import`
// and no `export`. It leaves everything on `globalThis.GlassesRules`. No clock (the time is passed in), nothing
// random, no files, no network, nothing of Node's or of a browser's, and nothing newer than ES2020.
//
// `load` is given the text of prompts.json once, before anything that makes a prompt. `call` is for Swift: the
// name of a rule and its arguments as JSON in, JSON out. check.mjs holds all of this to vectors.json.

globalThis.GlassesRules = (() => {
"use strict";

// --- the prompts ----------------------------------------------------------------------------------------------

let book = null;

function load(text) {
  book = JSON.parse(text);
}

// The text called `id` with `values` in the places left for them. A value is put in as it is and not looked
// through again. A place with no value is an error: half a prompt is never sent.
function prompt(id, values = {}) {
  if (!book) throw new Error("The prompts are not loaded.");
  if (!Object.keys(book.prompts).includes(id)) throw new Error(`There is no prompt "${id}".`);
  return book.prompts[id].text.replace(/\{\{(>?)([\w.]+)\}\}/g, (_place, other, name) => {
    if (other) return prompt(name, values);
    if (values[name] === undefined || values[name] === null) throw new Error(`Prompt "${id}" was given no "${name}".`);
    return String(values[name]);
  });
}

// The tools that go with "ask.sort", as { name, description, strict, input_schema }.
const tools = () => book.tools.list;

// How many bytes a text is in UTF-8, which is how the glasses count.
function bytes(text) {
  let count = 0;
  for (const one of text) count += one < "\u0080" ? 1 : one < "\u0800" ? 2 : one.length > 1 ? 4 : 3;
  return count;
}

// --- the wake phrase ------------------------------------------------------------------------------------------
// "Hey Claude, ..." said out loud during all-day listening: finds the question in what was heard.
//
// Speech recognition writes the name several ways, so the near-misses count too. A question cut in
// two by the end of a piece of audio is finished from the start of the next piece.
//
// The wearer can choose another phrase (`checkPhrase`). "Hey Claude" keeps the list of mishearings written
// for it by hand; any other phrase is matched by how its words sound and are spelt (`finder`).

const DEFAULT_PHRASE = "Hey Claude";

const CALL = /\b(?:hey|hay|hi|ok|okay)[\s,.!]+(?:claude|claud|clawd|clawed|cloud|clod|klaud|klod)\b[\s,.!?:;-]*/gi;
// The box on the glasses is up for eight seconds: time to begin, say it and have it written down, and no more, so
// that a call nobody made does not take later talk for a question.
const WAIT_MS = 20000;
const MAX = 400;

const wordCount = (text) => text.split(/\s+/).filter(Boolean).length;
const tidyLine = (text) => text.replace(/\s+/g, " ").trim().slice(0, MAX);

// --- a phrase of the wearer's own -------------------------------------------------------------------------

const PHRASE_MAX = 32;
// One is as good as another in front of a name, as with "Hey Claude".
const GREETINGS = new Set(["hey", "hay", "hi", "ok", "okay"]);
// Words said all day long. A phrase of nothing else would go off by itself, and none of them, heard in place
// of a word of the phrase, is taken for a mishearing of it.
const COMMON = new Set((
  "a about after again ago all alas almost alone also always am an and another any anyone anything are around as ask at away " +
  "baby back bad be because bed been before best better between big body boy bring but buy by bye call came can car care come " +
  "cool could cut day dad did do does dog done door down each eat else end enough even ever every everyone everything eye " +
  "face family far fast feel few find fine first five folks food for four friend friends from fun funny game gave get girl give go god " +
  "going gone good got great guess guy guys had half hand happy hard has hate have he head hear heard hello help her here hers hey " +
  "hay hi him his hold home honey hope hot house how i idea if in into is it its job just keep kid kids kind knew know last late " +
  "later leave left less let lets life like listed little live long look lot love made make man many may maybe me mean men might " +
  "mind mine miss mix mom money more morning most mother move much music must my name need never new next nice night no nobody " +
  "none not nothing now number of off oh ok okay old on once one only open or other our out over own part people phone place " +
  "play please pretty put question quick quite ran read ready real really right room run said same saw say school see seen she " +
  "should show side sit so some somebody someone something soon sorry sound start stay still stop store stuff such sure take " +
  "talk tell than thank thanks that the their them then there these they thing things think this those though three through time " +
  "to today together told tomorrow tonight too took town try turn two under until up us use very wait walk want was watch water " +
  "way we week well went were what when where which while who whole why will wish with woman women word work world would wow " +
  "wrong yeah year yes yet you young your yours"
).split(" "));

const bareWord = (word) => word.normalize("NFD").replace(/\p{M}+/gu, "").toLowerCase();
const spelt = (word) => word.replace(/(.)\1+/g, "$1");

// About how many syllables: runs of vowels, less a silent e at the end, more where two vowels are said apart.
function syllables(word) {
  const w = bareWord(word);
  if (w === "ok") return 2;
  const runs = (w.match(/[aeiouy]+/g) || []).length;
  const silent = runs > 1 && /[^aeiouy]e$/.test(w) && !/[^aeiouyl]le$/.test(w) ? 1 : 0;
  const apart = (w.match(/(?<=[^tscg])i[aou]|(?<=[^gp])eo|(?<=[^qg])ua|(?<=[^aeiou])y[aeo]/g) || []).length;
  return Math.max(1, runs - silent + apart);
}

// The phrase to use, tidied, or why it cannot be: { phrase } or { reason }.
function checkPhrase(given) {
  const phrase = String(given ?? "").normalize("NFC").replace(/\s+/g, " ").trim();
  // The one it comes with is short of a syllable, and has its own list of mishearings to make up for it.
  if (phrase.toLowerCase() === DEFAULT_PHRASE.toLowerCase()) return { phrase: DEFAULT_PHRASE };
  if (!phrase) return { reason: "Type a phrase of 2 to 4 words." };
  if (phrase.length > PHRASE_MAX) return { reason: `That is too long. Use at most ${PHRASE_MAX} characters.` };
  const said = phrase.split(" ").map(bareWord);
  if (!said.every((word) => /^[a-z]+$/.test(word))) return { reason: "Use letters only, no figures or punctuation." };
  if (said.length < 2 || said.length > 4) return { reason: "Use 2 to 4 words." };
  if (said.every((word) => COMMON.has(word))) return { reason: "Those words are said too often. Add a name or a less common word." };
  if (said.reduce((sum, word) => sum + syllables(word), 0) < 3) return { reason: "That is too short to hear reliably. Use at least 3 syllables." };
  return { phrase };
}

// How a word sounds, roughly: its consonants, with those easily taken for each other made the same, and a mark
// for a vowel at either end ("Carla" is not "Carl", "Atlas" is not "tles").
function soundOf(word) {
  let w = spelt(bareWord(word))
    .replace(/^(?:kn|gn|pn)/, "n").replace(/^wr/, "r").replace(/^x/, "s").replace(/^wh/, "w").replace(/mb$/, "m")
    .replace(/tch|ch/g, "j").replace(/sch|sh/g, "s").replace(/ph/g, "f").replace(/th/g, "t").replace(/gh(?=[^aeiouy]|$)/g, "")
    .replace(/dg(?=[eiy])/g, "j").replace(/ck/g, "k").replace(/st(?=en$|le$)/g, "s")
    .replace(/c(?=[eiy])/g, "s").replace(/g(?=[eiy])/g, "j").replace(/qu?/g, "k").replace(/x/g, "ks");
  if (w.length > 3) w = w.replace(/(?<=[^aeiouy])e$/, "");
  const open = /[aeiouy]$/.test(w) ? "*" : "";
  const start = /^[aeiou]/.test(w) ? "*" : "";
  const bones = w.replace(/(?<=.)[hw]/g, "").replace(/(?<=.)y|[aeiou]/g, "")
    .replace(/[cg]/g, "k").replace(/z/g, "s").replace(/v/g, "f").replace(/b/g, "p").replace(/d/g, "t");
  return start + spelt(bones) + open;
}

function apart(a, b) {
  let row = Array.from({ length: b.length + 1 }, (_, i) => i);
  for (let i = 1; i <= a.length; i += 1) {
    const next = [i];
    for (let j = 1; j <= b.length; j += 1) next[j] = Math.min(next[j - 1] + 1, row[j] + 1, row[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
    row = next;
  }
  return row[b.length];
}

// The name it comes with, in a phrase of the wearer's own ("Okay Claude").
const CLAUDE = new Set(["claude", "claud", "clawd", "clawed", "cloud", "clod", "klaud", "klod"]);

// How far what was heard is from a word of the phrase, in letters, or null when it is another word.
function off(heard, word, greeted) {
  if (heard === word) return 0;
  if (word === "claude" && CLAUDE.has(heard)) return 0;
  if (word.length < 4 || COMMON.has(word) || COMMON.has(heard)) return null;
  const [a, b] = [spelt(heard), spelt(word)];
  const letters = apart(a, b);
  const [x, y] = [soundOf(heard), soundOf(word)];
  // Said the same and written otherwise. With no "hey" in front to set it apart from talk, one letter at most.
  if (x === y) return letters <= (greeted ? Math.max(1, Math.floor(b.length / 3)) : 1) ? letters : null;
  // A consonant misheard inside a longer word. Not at either end, where it makes another word: "listens".
  const near = b.length >= 9 ? 2 : b.length >= 6 ? 1 : 0;
  return letters <= near && x[0] === y[0] && a[a.length - 1] === b[b.length - 1] && apart(x, y) <= 1 ? letters : null;
}

// Where the phrase is said: a function of the text giving [start, end] of the last time, or null.
function finder(phrase) {
  const target = phrase.split(" ").map(bareWord);
  const greeted = GREETINGS.has(target[0]);
  const whole = spelt(target.join(""));
  const rest = spelt(target.slice(1).join(""));

  const same = (heard) => {
    if (heard.length === target.length) {
      let sum = 0;
      for (const [i, word] of target.entries()) {
        const by = i === 0 && greeted ? (GREETINGS.has(heard[0]) ? 0 : null) : off(heard[i], word, greeted);
        if (by === null) return false;
        sum += by;
      }
      return sum <= Math.max(2, Math.floor(phrase.length / 5));
    }
    // Written as one word more or fewer ("jar vis", "heyjarvis"): then the letters have to be the same.
    if (greeted && heard.length > 1 && GREETINGS.has(heard[0])) return spelt(heard.slice(1).join("")) === rest;
    return spelt(heard.join("")) === whole;
  };

  return (text) => {
    const said = [...text.matchAll(/[\p{L}\p{M}\p{N}]+/gu)].map((m) => ({ word: bareWord(m[0]), from: m.index, to: m.index + m[0].length }));
    for (let i = said.length - 1; i >= 0; i -= 1) {
      for (const size of [target.length, target.length + 1, target.length - 1]) {
        const run = said.slice(i, i + size);
        if (!size || run.length < size) continue;
        if (!run.every((one, k) => !k || /^[\s,.!-]+$/.test(text.slice(run[k - 1].to, one.from)))) continue;
        if (same(run.map((one) => one.word))) return [run[0].from, run[run.length - 1].to];
      }
    }
    return null;
  };
}

let made = { phrase: "", find: null };

// The words after the last call in `heard`, or null when there is none.
function after(heard, phrase) {
  if (phrase === DEFAULT_PHRASE) {
    let last = null;
    for (const match of heard.matchAll(CALL)) last = match;
    return last && heard.slice(last.index + last[0].length);
  }
  if (made.phrase !== phrase) made = { phrase, find: finder(phrase) };
  const at = made.find(heard);
  return at && heard.slice(at[1]).replace(/^[\s,.!?:;-]+/, "");
}

// Nothing but the phrase, said once: the wearer calling and stopping for breath.
const onlyCalled = (text, phrase) => {
  const bare = (words) => bareWord(words).replace(/[^\p{L}\p{N}]+/gu, " ").trim();
  return bare(text) === bare(phrase);
};

// `text` is one piece as transcribed; `waiting` is what the piece before left unfinished, or null.
// `phrase` is what calls it, as `checkPhrase` gave it.
// Returns the question to answer ("" if none) and what is left waiting for the next piece.
function wake(text, waiting, now, phrase = DEFAULT_PHRASE) {
  const heard = tidyLine(String(text || ""));
  // Where the assistant goes by no name of its own, "Hey Claude" calls it too: that is what people try.
  const said = after(heard, phrase) ?? (phrase === "Hey Assistant" ? after(heard, DEFAULT_PHRASE) : null);
  if (said !== null) {
    const rest = tidyLine(said);
    // "Mark that" is all there is to it, and a note that has come to its end is one: neither waits for more.
    const mark = markSaid(rest);
    if (mark && (!mark.note || /[.!]$/.test(rest))) return { question: rest, waiting: null };
    // A few words and no end to the sentence: the rest is probably in the next piece.
    if (wordCount(rest) < 3 || (wordCount(rest) < 6 && !/[.?!]$/.test(rest))) return { question: "", waiting: { said: rest, at: now } };
    return { question: rest, waiting: null };
  }
  if (waiting && now - waiting.at <= WAIT_MS && heard) {
    const question = tidyLine(`${waiting.said} ${heard}`);
    return { question: wordCount(question) >= 2 ? question : "", waiting: null };
  }
  return { question: "", waiting: null };
}

// The phrase to begin with, before the wearer chooses: "Hey" and the name the assistant goes by, where that will do.
const firstPhrase = (name) => (name === "Claude" ? DEFAULT_PHRASE : checkPhrase(`Hey ${name}`).phrase || "Hey Assistant");

// --- cards ----------------------------------------------------------------------------------------------------
// Cards that come up by themselves: what kind one is, and making one fit the lens.

// The most characters a card may have. The prompt asks for this; `fitCard` sees to it.
const CARD_MAX = 120;

// A card says what it is by how it starts: "To do:" is something someone took on or was asked to
// do, "Remember:" is a time, date or thing to keep in mind, and anything else is an answer, a fact,
// a correction or a question worth asking.
function cardKind(text) {
  const start = String(text || "").trimStart();
  if (/^(to[\s-]?do|task)\s*:/i.test(start)) return "task";
  if (/^(remember|reminder)\s*:/i.test(start)) return "reminder";
  return "card";
}

// A card no longer than `max`, cut where a reader would pause: after the last whole sentence that
// fits, else before the last clause mark, else between two words. Never in the middle of a word.
function fitCard(text, max = CARD_MAX) {
  const card = String(text || "").replace(/\s+/g, " ").trim();
  if (card.length <= max) return card;
  // One character more than fits, so a word or sentence that ends exactly at the limit is seen to end.
  const head = card.slice(0, max + 1);
  const least = Math.floor(max / 2);
  let sentence = -1;
  for (const match of head.matchAll(/[.!?](?=\s)/g)) sentence = match.index;
  if (sentence >= least) return head.slice(0, sentence + 1);
  let clause = -1;
  for (const match of head.matchAll(/[;,:](?=\s)|\s[-\u2013\u2014](?=\s)/g)) clause = match.index;
  if (clause >= least) return head.slice(0, clause).trimEnd();
  const space = head.lastIndexOf(" ");
  // One unbroken run of letters longer than the lens is wide: there is nowhere good to cut it.
  if (space <= 0) return card.slice(0, max);
  return head.slice(0, space).replace(/[\s,;:\u2013\u2014-]+$/, "");
}

// The model had nothing to say: NONE, or no words at all.
const isNone = (text) => /^\s*(none\.?)?\s*$/i.test(String(text ?? ""));

// What a card is waiting to have looked up ("LOOKUP: ..."), or "" when the reply is not that.
const lookupIn = (text) => (/^LOOKUP:\s*(.+)/is.exec(String(text ?? ""))?.[1] ?? "").replace(/\s+/g, " ").trim().slice(0, 200);

// What goes with the card rules: the words of the cards shown so far, the queries being looked up now, and the
// lines heard, the new ones last, each with who said it in front where that is known. `fresh` is how many are new.
function cardMaterial({ shown = [], looking = [], lines, fresh = 1 }) {
  const list = (items) => items.map((item) => "- " + item).join("\n");
  return prompt("cards.user", {
    shown: list(shown.slice(-8)) || "(none yet)",
    looking: looking.length ? prompt("cards.looking", { queries: list(looking) }) : "",
    earlier: lines.slice(0, -fresh).join("\n") || "(nothing earlier)",
    new: fresh > 1 ? "New lines (oldest first)" : "New line",
    line: lines.slice(-fresh).join("\n"),
  });
}

// --- timers ---------------------------------------------------------------------------------------------------
// A timer asked for out loud: "set a timer for ten minutes", "timer 3 minutes pasta", "cancel the timer".
// Nothing here calls anyone or keeps anything: it is given the words and says what timer they ask for, so
// the phone, which runs the timer, can be told. Plain words only, so no question is taken for a timer.

const TIMER_MAX = 86400; // seconds: a timer ends within a day
const LABEL_MAX = 24;

const ONES = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve",
  "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen"];
const TENS = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
const UNITS = new Map([
  ...["s", "sec", "secs", "second", "seconds"].map((word) => [word, 1]),
  ...["m", "min", "mins", "minute", "minutes"].map((word) => [word, 60]),
  ...["h", "hr", "hrs", "hour", "hours"].map((word) => [word, 3600]),
]);
// Words that say a timer is wanted, or join its parts, and so are not what it is for.
const FILLER = new Set(("set start create make put give me run begin add a an another the timer timers for of to on called " +
  "named labeled labelled my please now and with countdown new from in at it is that").split(" "));

// The words alone, lower case: "Set a 10-minute timer, please." is set a 10 minute timer please.
function timerWords(said) {
  return String(said ?? "").toLowerCase().replace(/[’`]/g, "'")
    .replace(/(\d)([a-z])/g, "$1 $2").replace(/([a-z])(\d)/g, "$1 $2")
    .replace(/(\d),(?=\d{3}\b)/g, "$1")
    .replace(/[^a-z0-9.' ]+/g, " ").replace(/\.(?!\d)/g, " ").replace(/'s\b/g, "")
    .split(/\s+/).filter(Boolean);
}

// A number at `at`: [value, words taken], or null. Digits, "twenty five", "sixty", and "a"/"an" for one.
function numberAt(words, at) {
  const word = words[at];
  if (/^\d+(\.\d+)?$/.test(word)) return [Number(word), 1];
  if (word === "a" || word === "an") return [1, 1];
  const ones = ONES.indexOf(word);
  if (ones >= 0) return [ones, 1];
  const tens = TENS.indexOf(word);
  if (tens < 2) return null;
  const more = ONES.indexOf(words[at + 1]);
  return more >= 1 && more <= 9 ? [tens * 10 + more, 2] : [tens * 10, 1];
}

const andAHalf = (words, at) => words[at] === "and" && words[at + 1] === "a" && words[at + 2] === "half";

// One part of a length of time at `at`: [seconds, words taken], or null. "ten minutes", "half an hour",
// "a minute and a half", "two and a half hours", "a quarter of an hour".
function partAt(words, at) {
  const part = { half: 0.5, quarter: 0.25 }[words[at]];
  if (part) {
    let next = at + 1;
    if (words[next] === "of") next += 1;
    if (words[next] === "a" || words[next] === "an") next += 1;
    const unit = UNITS.get(words[next]);
    return unit ? [part * unit, next + 1 - at] : null;
  }
  const number = numberAt(words, at);
  if (!number) return null;
  let [value, taken] = number;
  // "a half hour", "a quarter of an hour".
  if ((words[at] === "a" || words[at] === "an") && (words[at + 1] === "half" || words[at + 1] === "quarter")) {
    const rest = partAt(words, at + 1);
    return rest ? [rest[0], rest[1] + 1] : null;
  }
  if (andAHalf(words, at + taken)) {
    value += 0.5;
    taken += 3;
  }
  const unit = UNITS.get(words[at + taken]);
  if (!unit) return null;
  taken += 1;
  if (andAHalf(words, at + taken)) {
    value += 0.5;
    taken += 3;
  }
  return [value * unit, taken];
}

// The first length of time in the words: { seconds, from, to } with the words it took, or null.
function lengthIn(words) {
  for (let from = 0; from < words.length; from++) {
    let part = partAt(words, from);
    if (!part) continue;
    let seconds = 0;
    let to = from;
    while (part) {
      seconds += part[0];
      to += part[1];
      const joined = words[to] === "and" ? 1 : 0;
      part = partAt(words, to + joined);
      if (part) to += joined;
    }
    return { seconds: Math.round(seconds), from, to };
  }
  return null;
}

// "10 minutes", "1 hour 30 minutes", "1 minute 30 seconds", as it is said back.
function lengthSaid(seconds) {
  const parts = [[Math.floor(seconds / 3600), "hour"], [Math.floor(seconds / 60) % 60, "minute"], [seconds % 60, "second"]];
  return parts.filter(([count]) => count > 0).map(([count, unit]) => `${count} ${unit}${count === 1 ? "" : "s"}`).join(" ");
}

const labelOf = (words) => words.filter((word) => !FILLER.has(word)).join(" ").slice(0, LABEL_MAX).trim();
const named = (label) => (label ? label[0].toUpperCase() + label.slice(1) + " timer" : "Timer");

// What timer the words ask for, or null when they ask for none. One of:
//   { answer, timer: { seconds, label } }   start one; `label` is what it is for, or ""
//   { answer, timer: { cancel: true, label, all } }   stop the one called `label`, every one, or the only one
//   { answer }   a timer was asked for but not one that can be set; the answer says why
function timerSaid(said) {
  let words = timerWords(said);
  // "Hey", "please", "can you": the same openings a thing to keep may have.
  while (["hey", "ok", "okay", "so", "and", "um", "uh", "please"].includes(words[0])) words = words.slice(1);
  if (["can", "could", "would", "will"].includes(words[0]) && words[1] === "you") words = words.slice(2);
  if (words[0] === "please") words = words.slice(1);
  const timer = words.findIndex((word) => word === "timer" || word === "timers");
  if (timer < 0) return null;

  if (["cancel", "stop", "clear", "delete", "remove", "end", "kill", "dismiss"].includes(words[0])) {
    const all = words[timer] === "timers" || words.slice(1, timer).some((word) => word === "all" || word === "every");
    const label = all ? "" : labelOf(words.slice(1).filter((word) => word !== "all"));
    return { answer: all ? "Timers cancelled." : `${named(label)} cancelled.`, timer: { cancel: true, label, all } };
  }

  const length = lengthIn(words);
  // Told to set one, or the words begin with the timer itself: "timer 3 minutes", "ten minute timer".
  const telling = ["set", "start", "create", "make", "put", "give", "run", "begin", "add", "new"].includes(words[0]) ||
    timer === 0 || (length && length.from === 0 && length.to >= timer - 1) || (words[0] === "another" && timer <= 2);
  if (!telling) return null;
  if (!length) return { answer: "For how long? Say: set a timer for ten minutes." };
  if (length.seconds < 1 || length.seconds >= TIMER_MAX) return { answer: "A timer can run for up to a day." };
  const label = labelOf([...words.slice(0, length.from), ...words.slice(length.to)]);
  return { answer: `${named(label)} set for ${lengthSaid(length.seconds)}.`, timer: { seconds: length.seconds, label } };
}

// --- times, things to keep and answers ------------------------------------------------------------------------
const ANSWER_MAX = 240; // bytes: the glasses' lastAnswer field holds this many

// Written out here and not by the engine: Node and iOS do not promise the same words for the same locale.
const DAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const two = (n) => String(n).padStart(2, "0");
const bad = (date) => Number.isNaN(date.getTime());
const weekday = (date) => (bad(date) ? "Invalid Date" : DAYS[date.getDay()]);
const monthDay = (date) => (bad(date) ? "Invalid Date" : `${MONTHS[date.getMonth()]} ${date.getDate()}`);
const time = (date) => (bad(date) ? "Invalid Date" : `${date.getHours() % 12 || 12}:${two(date.getMinutes())} ${date.getHours() < 12 ? "AM" : "PM"}`);
const midnight = (value) => new Date(value).setHours(0, 0, 0, 0);
const daysApart = (a, b) => Math.round((midnight(a) - midnight(b)) / 86400000);

// When something was said, short enough to end an answer with: "Tue 2:14 PM" within the last week, and
// "Dec 12 2:14 PM" before that, where a weekday alone would no longer say which.
function shortWhen(iso, now) {
  const at = new Date(iso);
  const ago = daysApart(now, at);
  const day = ago >= 0 && ago < 7
    ? weekday(at)
    : monthDay(at);
  return `${day} ${time(at)}`;
}

// When something falls due, as the confirmation says it: "today 4:00 PM", "tomorrow 9:00 AM", "Fri 9:00 AM".
function dueSaid(iso, now) {
  const at = new Date(iso);
  const ahead = daysApart(at, now);
  const day = ahead === 0 ? "today" : ahead === 1 ? "tomorrow"
    : ahead > 1 && ahead < 7 ? weekday(at)
    : monthDay(at);
  return `${day} ${time(at)}`;
}

// The time and the days around it, written out, so nobody has to work out which date "Tuesday" was.
function nowWords(now) {
  const day = (offset) => {
    const d = new Date(now);
    d.setDate(d.getDate() + offset);
    const iso = `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
    return `${weekday(d)} ${iso}`;
  };
  const days = (offsets) => offsets.map(day).join(", ");
  return `It is ${time(new Date(now))} on ${day(0)}, local time. The days before: ${days([-1, -2, -3, -4, -5, -6, -7])}. ` +
    `The days ahead: ${days([1, 2, 3, 4, 5, 6, 7])}.`;
}

// What was said before a question on the glasses' Ask page, as [{ question, answer }], oldest first, to go in front
// of it: the last eight turns at most and 6,000 characters, or "" when it begins the conversation. The phone holds
// the turns and sends them each time (`AskTalk` in Lens).
const TALK_TURNS = 8;
const TALK_MAX = 6000;
function talkSaid(turns) {
  let room = TALK_MAX;
  const kept = [];
  for (const turn of (Array.isArray(turns) ? turns : []).slice(-TALK_TURNS).reverse()) {
    const question = clean(turn && turn.question, TALK_MAX);
    const answer = clean(turn && turn.answer, TALK_MAX);
    if (!question || !answer) continue;
    room -= question.length + answer.length;
    if (room < 0) break;
    kept.unshift(`The wearer: ${question}\nYou: ${answer}`);
  }
  return kept.length ? prompt("talk.before", { turns: kept.join("\n") }) : "";
}

// Whether the words mark this moment, and with what: { note: "" } for "mark that", { note } for "note: the blue
// one was better", or null. "Note buy stamps", with no pause after it, "make a note to ...", "remind me" and
// "remember to" stay things to do: `isCapture`.
function markSaid(said) {
  const text = clean(said, 2000).replace(/[\u2019`]/g, "'")
    .replace(/^(?:(?:hey|ok|okay|so|and|um|uh|please)[,.]?\s+)*(?:(?:can|could|would|will) you\s+)?(?:please\s+)?/i, "");
  if (/^(?:mark|bookmark|flag|save|remember|highlight)[,:]?\s+(?:that|this|it|(?:that|this|the) (?:moment|bit|part|point|spot|time))(?:[,]?\s+(?:please|for me|for later|down|now))*[.!?\s]*$/i.test(text)) return { note: "" };
  const note = /^note(?:[,:.]\s*(?:that\s+)?|\s+that\s+|\s+this[,:]\s+)([\p{L}\p{N}"'$].*)$/iu.exec(text);
  if (!note || text.endsWith("?")) return null;
  return { note: note[1][0].toUpperCase() + note[1].slice(1, 300) };
}

// A line of what was heard without the marking in it, for showing what was being said at a mark: "it is forty.
// Hey Claude, mark that" is "it is forty.", and a line that is nothing else is "".
function withoutMark(text, phrase = DEFAULT_PHRASE) {
  const heard = String(text || "").replace(/\s+/g, " ").trim();
  const said = after(heard, phrase);
  if (said === null) return markSaid(heard)?.note === "" ? "" : heard;
  if (!markSaid(tidyLine(said))) return heard;
  let from = 0;
  if (phrase === DEFAULT_PHRASE) for (const match of heard.matchAll(CALL)) from = match.index;
  else from = made.find(heard)[0];
  return heard.slice(0, from).trim();
}

// What is said back, and on the glasses' own banner: the time on a 24-hour clock.
const markedAt = (now) => `Marked ${two(new Date(now).getHours())}:${two(new Date(now).getMinutes())}`;

// Whether the wearer plainly told it to keep something, as against asking something. Only these openings
// count, so a question is never put on the list by accident: "remember when we ...?" is a question.
function isCapture(said) {
  let text = String(said ?? "").trim().toLowerCase().replace(/[’`]/g, "'");
  const polite = /^(?:(?:hey|ok|okay|so|and|um|uh|please)[,.]?\s+)*(?:(?:can|could|would|will) you\s+(?:please\s+)?|i need you to\s+|i want you to\s+)?(?:please\s+)?/.exec(text)[0];
  const asked = /\b(?:can|could|would|will) you\b/.test(polite);
  text = text.slice(polite.length);
  if (text.endsWith("?") && !asked) return false;
  if (/^remember\b/.test(text)) {
    return !/^remember[,:]?\s+(?:when|what|who|whom|whose|where|why|how|if|whether|which|the time|that time|the day|that day|the last time)\b/.test(text) &&
      /^remember[,:]?\s+\S/.test(text);
  }
  return /^(?:note|make a note|take a note|note down|jot down|write down)\b[,:]?\s+\S/.test(text) ||
    /^remind me\b/.test(text) ||
    /^don't let me forget\b/.test(text) ||
    /^(?:set|create|make|add) (?:a |an |me a )?(?:reminder|to-?do|to do|task)\b/.test(text) ||
    /^(?:add|put)\b.+\b(?:to|on|onto) (?:my|the) (?:to-?do |to do |task )?list\b/.test(text) ||
    /^(?:to-?do|to do|new to-?do|new task)\b[,:]?\s+\S/.test(text);
}

// A model now and then thinks aloud inside a pair of tags before it answers. That is not for the lens: what is
// between a pair of tags goes, and so does a tag left standing alone at the start.
function withoutAsides(text) {
  return String(text ?? "")
    .replace(/<([a-z][\w-]*)>[\s\S]*?<\/\1>/gi, " ")
    .replace(/^\s*<\/?[a-z][\w-]*>/i, "")
    .trim();
}

// An answer that fits the glasses: at most `max` bytes, cut at a word, keeping the "(Tue 2:14 PM)" it ends with.
function fitAnswer(text, max = ANSWER_MAX) {
  const whole = String(text ?? "").replace(/\s+/g, " ").trim();
  if (bytes(whole) <= max) return whole;
  const tail = /\s*(\([^()]{3,24}\))$/.exec(whole);
  const end = tail ? " " + tail[1] : "";
  const body = tail ? whole.slice(0, tail.index) : whole;
  const room = max - bytes(end) - 3;
  let kept = "";
  let size = 0;
  for (const character of body) {
    const next = bytes(character);
    if (size + next > room) break;
    kept += character;
    size += next;
  }
  const word = kept.lastIndexOf(" ");
  return (word > room / 2 ? kept.slice(0, word) : kept).replace(/[\s,;:.]+$/, "") + "…" + end;
}

// A moment as the phone reads it: ISO 8601 in UTC, without the thousandths.
const stamp = (value) => new Date(value).toISOString().replace(/\.\d{3}Z$/, "Z");

// --- a question sorted, and things to keep --------------------------------------------------------------------

const clean = (value, max) => String(value ?? "").replace(/\s+/g, " ").trim().slice(0, max);

// Which of the four a question is, from the tools the model called for it ([{ name, input }], empty when it
// called none): { kind: "general" }, { kind: "keep", input }, { kind: "memory", input } or { kind: "web", query }.
function sortedAs(calls, question) {
  const called = (name) => calls.find((call) => call.name === name)?.input;
  // Kept only when the wearer's own words asked for it, whatever was made of them.
  if (called("add_todo") && isCapture(question)) return { kind: "keep", input: called("add_todo") };
  if (called("recall")) return { kind: "memory", input: called("recall") };
  if (called("look_up")) return { kind: "web", query: clean(called("look_up").query, 200) };
  // Told to keep something by words that do not say so: it is a question about what was heard.
  if (called("add_todo")) return { kind: "memory", input: {} };
  return { kind: "general" };
}

// What add_todo was given, as { title, due }: `due` in UTC, or null. A time with no offset is local time.
function todoOf(input) {
  const at = typeof input?.due === "string" && input.due.trim() ? Date.parse(input.due.trim()) : NaN;
  return { title: clean(input?.title, 80), due: Number.isNaN(at) ? null : stamp(at) };
}

// How it is said back once it is on the list.
const todoSaid = ({ title, due }, now) => fitAnswer(`Added: ${title}${due ? ` (${dueSaid(due, now)})` : ""}`);

// The reply to the reminder prompt, as { title, due }, `due` as it was written or null and `title` "" when there
// is nothing to keep. Null when the reply cannot be read.
function reminderIn(text) {
  let found;
  try {
    found = JSON.parse(text.slice(text.indexOf("{"), text.lastIndexOf("}") + 1));
  } catch {
    return null;
  }
  return { title: clean(found.title, 80), due: typeof found.due === "string" && !Number.isNaN(Date.parse(found.due)) ? found.due : null };
}

// Local time with its offset, as the reminder prompt gives it: "2026-03-12T11:04:05-04:00".
function localStamp(now) {
  const date = new Date(now);
  const offset = -date.getTimezoneOffset();
  return new Date(date.getTime() + offset * 60000).toISOString().slice(0, 19) +
    (offset < 0 ? "-" : "+") + two(Math.floor(Math.abs(offset) / 60)) + ":" + two(Math.abs(offset) % 60);
}

// What goes with the reminder prompt: the line to make one of, and the time now.
const reminderMaterial = (note, now) => prompt("reminder.user", {
  local: localStamp(now), note,
  weekday: ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"][new Date(now).getDay()],
});

// Where the wearer is and the weather there, to go after a question. `weather` is { place, temperature, unit,
// condition, high, low }: `place` and `condition` may be "", `high` and `low` null.
const whereSaid = ({ place, temperature, unit, condition, high, low }) => prompt("where", {
  place: place ? prompt("where.place", { place }) : "", temperature, unit,
  condition: condition ? `, ${condition}` : "", range: high !== null && low !== null ? `, high ${high} low ${low}` : "",
});

// --- whose voice, by loudness ---------------------------------------------------------------------------------
// Measured in use: a sentence of somebody else's comes out at 0.00, the wearer's at 0.5 to 0.85 (the pauses in
// a sentence keep it under 1), and 0.1 to 0.5 is a mix of the two. Frames are 20 ms each.
const OWN = {
  wearer: 0.5,       // this much of a sentence marked, and it is the wearer's
  other: 0.08,       // no more than this, and it is not
  frames: 50,        // of at least this many frames (a second) either way
  teach: 0.6,        // this much marked for the wearer's voiceprint to be learnt from it
  teachFrames: 150,  // and at least this many frames (three seconds)
};

// Whose a sentence is by its marks (an `ownShare`): "wearer", "other", or "unsure" when it is too short or
// neither plainly.
function ownVerdict(share) {
  if (!share || !(share.frames >= OWN.frames)) return "unsure";
  const part = share.own / share.frames;
  return part >= OWN.wearer ? "wearer" : part <= OWN.other ? "other" : "unsure";
}

// --- how to say it --------------------------------------------------------------------------------------------
// In a conversation both ways, what the wearer says in English comes back in the other language with how to say
// it: a respelling an American reads aloud at a glance. The glasses' font draws Latin letters (ä, ß and ñ among
// them) and no Devanagari, so German and Spanish are shown with the respelling under them, and Hindi and Marathi
// as the respelling with what it means under it.

// The languages a conversation can be held in besides English, and what each is written in.
const SAID = {
  de: { name: "German", script: "the Latin alphabet with ä, ö, ü and ß", drawn: true },
  es: { name: "Spanish", script: "the Latin alphabet with its accents, ñ, ¿ and ¡", drawn: true },
  hi: { name: "Hindi", script: "Devanagari", drawn: false },
  mr: { name: "Marathi", script: "Devanagari", drawn: false },
};

// "hi-en" is a conversation in Hindi and English: "hi". "" for anything else.
const pairOf = (from) => /^(de|es|hi|mr)-en$/.exec(String(from ?? ""))?.[1] || "";

// How "say" is to be written: a language's own way, or the general one.
const SCHEME = {
  de: () => prompt("say.scheme.de"), es: () => prompt("say.scheme.es"), hi: () => prompt("say.scheme.hi"), mr: () => prompt("say.scheme.mr"),
};
const APART = { hi: () => prompt("say.apart.hi"), mr: () => prompt("say.apart.mr") };
const schemeOf = (code) => (Object.keys(SCHEME).includes(code) ? SCHEME[code]() : prompt("say.scheme.other"));
const apartOf = (code) => (Object.keys(APART).includes(code) ? APART[code]() : "");

// What the model is told for a finished sentence in a conversation between `language` and English.
function sayRules(language) {
  const { name, script } = SAID[language];
  return prompt("say", { code: language, language: name, script, scheme: schemeOf(language), apart: apartOf(language) });
}

// --- any language, both ways ----------------------------------------------------------------------------------
// Left to itself the relay works out the pair: the other person's language is learnt from what they say, and
// what the wearer then says in English comes back in it. The wearer can also name it aloud.

// What Whisper and Claude call each language, by its English name. English is not one: it is always the other half.
const TONGUES = {
  afrikaans: "af", albanian: "sq", amharic: "am", arabic: "ar", armenian: "hy", bengali: "bn", bulgarian: "bg",
  burmese: "my", cantonese: "yue", catalan: "ca", chinese: "zh", croatian: "hr", czech: "cs", danish: "da",
  dutch: "nl", estonian: "et", farsi: "fa", filipino: "tl", finnish: "fi", french: "fr", georgian: "ka",
  german: "de", greek: "el", gujarati: "gu", hebrew: "he", hindi: "hi", hungarian: "hu", icelandic: "is",
  indonesian: "id", italian: "it", japanese: "ja", kannada: "kn", khmer: "km", korean: "ko", lao: "lo",
  latvian: "lv", lithuanian: "lt", malay: "ms", malayalam: "ml", mandarin: "zh", marathi: "mr", nepali: "ne",
  norwegian: "no", persian: "fa", polish: "pl", portuguese: "pt", punjabi: "pa", romanian: "ro", russian: "ru",
  serbian: "sr", slovak: "sk", slovenian: "sl", spanish: "es", swahili: "sw", swedish: "sv", tagalog: "tl",
  tamil: "ta", telugu: "te", thai: "th", turkish: "tr", ukrainian: "uk", urdu: "ur", vietnamese: "vi", welsh: "cy",
};
const NAMES = Object.keys(TONGUES).sort((a, b) => b.length - a.length).join("|");
const capital = (name) => name.charAt(0).toUpperCase() + name.slice(1).toLowerCase();
const tongue = (name) => ({ code: TONGUES[name.toLowerCase()], name: capital(name) });

// The wearer naming the language aloud: "in German", "to Spanish", "Marathi", "translate into Polish", and in
// one go "say it in German: where is the station". Gives { tongue: { code, name }, rest } with `rest` the
// sentence to render, "" when there is none; null when the line is anything else.
function toldTongue(heard) {
  const line = String(heard ?? "").replace(/\s+/g, " ").trim();
  const alone = new RegExp(
    `^(?:(?:please|okay|ok)[, ]+)?(?:(?:translate|say|speak|switch|change)(?: (?:it|this|that))? )?(?:(?:in|to|into) )?(${NAMES})(?:,? please)?[.!?]*$`, "i",
  ).exec(line);
  if (alone) return { tongue: tongue(alone[1]), rest: "" };
  const withIt =
    new RegExp(`^(?:please )?(?:say|translate)(?: (?:it|this|that))? (?:in|to|into) (${NAMES})\\s*[:,;.-]?\\s+(\\S.*)$`, "i").exec(line) ||
    new RegExp(`^(?:in|to|into) (${NAMES})\\s*[:,;-]\\s*(\\S.*)$`, "i").exec(line);
  return withIt ? { tongue: tongue(withIt[1]), rest: withIt[2].trim() } : null;
}

// Which language a line was in, from what Claude made of its words and script (`code`, `name`): preferred to
// Whisper's label, which is a guess from the sound. Marathi called Hindi, or Hindi called Marathi, is put right
// by the words only one of them has.
function seenTongue(code, name, heard) {
  let seen = String(code ?? "").toLowerCase();
  if (!/^[a-z]{2,3}$/.test(seen) || seen === "en") return null;
  let called = String(name ?? "").trim();
  if ((seen === "hi" || seen === "mr") && wrongTongue(heard, seen)) {
    seen = seen === "hi" ? "mr" : "hi";
    called = "";
  }
  const listed = Object.keys(TONGUES).find((one) => TONGUES[one] === seen);
  return { code: seen, name: /^[A-Za-z][A-Za-z ()-]{1,30}$/.test(called) ? capital(called) : listed ? capital(listed) : seen.toUpperCase() };
}

// Enough of a sentence to trust what language it was in: a second and a half, and more than a word or two.
const enoughSaid = (heard, seconds) => seconds >= 1.5 && (String(heard ?? "").match(/\p{L}/gu) || []).length >= 8;

const TONGUE_KEPT = 600000;   // ten quiet minutes, and the conversation's language is forgotten

// The conversation's other language, kept in `state` as { tongue, rival, at }. `seen` is the language of a
// sentence somebody said (a `seenTongue`), `enough` whether there was enough of it to go by. The first one
// heard is taken; after that another is taken only when it is heard twice running, so one sentence misheard
// does not change it. Returns whether the language changed.
function learnTongue(state, seen, enough, now) {
  if (now - (state.at || 0) > TONGUE_KEPT) {
    state.tongue = null;
    state.rival = null;
  }
  state.at = now;
  if (!seen || !enough) return false;
  if (!state.tongue) {
    state.tongue = seen;
    state.rival = null;
    return true;
  }
  if (state.tongue.code === seen.code) {
    state.rival = null;
    return false;
  }
  if (state.rival?.code !== seen.code) {
    state.rival = { code: seen.code, times: 1 };
    return false;
  }
  state.tongue = seen;
  state.rival = null;
  return true;
}

// What the model is told for a finished sentence when the pair is worked out as it goes. `other` is the
// conversation's other language as { code, name }, or null while it is not known.
function autoRules(other) {
  return prompt("say.auto", {
    english: other
      ? prompt("say.auto.known", { language: other.name, scheme: schemeOf(other.code), apart: apartOf(other.code) })
      : prompt("say.auto.unknown"),
  });
}

// What the model is told to translate without how to say it: both ways between `language` (one of SAID) and
// English, or into English from whatever it is when `language` is "".
function translateRules(language) {
  if (!language) return prompt("translate");
  const { name, script, drawn } = SAID[language];
  return prompt("translate.both", { language: name, written: drawn ? "" : prompt("translate.written", { script }) });
}

// The end of every one of them. `json` is whether the reply is to be JSON (sayRules, autoRules).
const translateRest = (json) => prompt("translate.rest", { nothing: json ? prompt("say.nothing") : prompt("translate.nothing") });

// What goes with it: the new line, and the ones before it.
const translateMaterial = (earlier, line) =>
  prompt("translate.user", { earlier: earlier.length ? prompt("translate.earlier", { lines: earlier.join("\n") }) : "", line });

// Whether the glasses can show it as written. Lens sends them plain and accented Latin letters and nothing
// else (`GlassesWire.text`), and their font has no Devanagari, Arabic, Hebrew, Thai or Korean at all.
const drawable = (text) => !/[^\u0020-\u007e\u00a1-\u017f\u20ac\u2018-\u201e\u2010-\u2015\u2026]/.test(String(text ?? ""));

// A respelling made safe for the glasses: plain letters, hyphens and a little punctuation, nothing else.
function plainSay(text) {
  return String(text ?? "")
    .normalize("NFD").replace(/\p{M}+/gu, "")
    .replace(/[\u2018\u2019\u02BC]/g, "'").replace(/[\u2010-\u2015]/g, "-").replace(/ß/g, "ss")
    .replace(/[^A-Za-z' ,.?!-]+/g, " ")
    .replace(/\s+/g, " ").replace(/ ([,.?!])/g, "$1").replace(/-{2,}/g, "-").trim();
}

const HINDI = ["है", "हैं", "नहीं", "क्या", "और", "मैं", "हूँ", "हूं", "था", "थी", "थे", "कहाँ", "कहां", "मुझे", "यह", "वह", "में", "को"];
const MARATHI = ["आहे", "आहेत", "आहात", "आहेस", "नाही", "काय", "आणि", "मी", "मला", "होता", "होती", "होते", "कुठे", "तुम्ही", "आम्ही", "हे", "ते"];

// Whether a rendering asked for in Marathi came in Hindi, or the other way round: by the small words only one
// of them has (and the letter ळ, which Hindi does not use). False for the other languages and when unsure.
function wrongTongue(text, language) {
  if (language !== "hi" && language !== "mr") return false;
  const words = String(text ?? "").split(/[^\u0900-\u097F]+/u).filter(Boolean);
  const count = (list) => words.filter((word) => list.includes(word)).length;
  const hindi = count(HINDI);
  const marathi = count(MARATHI) + words.filter((word) => word.includes("ळ")).length;
  return language === "mr" ? hindi > marathi : marathi > hindi;
}

// What Claude answered, as { spoken, translation, phrases }: `spoken` is `language`, "en" or "none", and
// `phrases` is [{ text, say, means }] only for a line that was English and only when every phrase has all
// three; otherwise it is empty and the translation stands alone. Null when the answer is not that JSON at all.
// With `language` null any language may have been spoken: `spoken` is then whatever two or three letters came,
// and `language` its name as given.
function sayParsed(reply, language) {
  const text = String(reply ?? "");
  const from = text.indexOf("{");
  const to = text.lastIndexOf("}");
  if (from < 0 || to < from) return null;
  let made;
  try {
    made = JSON.parse(text.slice(from, to + 1));
  } catch {
    return null;
  }
  if (!made || typeof made !== "object" || Array.isArray(made)) return null;
  const one = (value) => (typeof value === "string" ? value.replace(/\s+/g, " ").trim() : "");
  const code = typeof made.spoken === "string" ? made.spoken.trim().toLowerCase() : "";
  const spoken = (language ? [language, "en", "none"].includes(code) : /^[a-z]{2,4}$/.test(code)) ? code : "";
  const translation = one(made.translation) || one(made.translated);
  if (spoken === "none" || /^NONE\.?$/i.test(translation)) return { spoken: "none", translation: "", phrases: [] };
  if (!spoken || !translation) return null;
  let phrases = [];
  if (spoken === "en") {
    // The whole sentence respelled in one go is taken as one phrase.
    const given = Array.isArray(made.phrases) && made.phrases.length
      ? made.phrases
      : [{ text: translation, say: made.say_it ?? made.say, means: made.means }];
    phrases = given.map((phrase) => ({ text: one(phrase?.text), say: plainSay(phrase?.say ?? phrase?.say_it), means: one(phrase?.means) }));
    // Letters to say, for every phrase, or none of it is trusted.
    if (phrases.some((phrase) => !phrase.text || !/[A-Za-z]{2}/.test(phrase.say))) phrases = [];
  }
  return { spoken, translation, phrases, ...(language ? {} : { language: one(made.language) }) };
}

// How much the Translate page of the glasses shows: five lines of about 38 letters, the first part bright and
// the second dim under it. Two lines for what is written and three for how it is said, which runs longer.
const LENS = { written: 76, say: 114, mark: "say: " };

// A phrase too long for the lens, cut between words into pieces that fit: the same cut in what is written and
// in how it is said when they have a word each for each other, and by its meaning's share otherwise.
function pieces(phrase, fits) {
  if (fits([phrase])) return [phrase];
  const [text, say, means] = [phrase.text, phrase.say, phrase.means].map((part) => part.split(" ").filter(Boolean));
  if (say.length < 2) return [phrase];
  const half = Math.ceil(say.length / 2);
  const share = (words) => (words.length === say.length ? half : Math.ceil(words.length / 2));
  const halves = [
    { text: text.slice(0, share(text)).join(" "), say: say.slice(0, half).join(" "), means: means.slice(0, share(means)).join(" ") },
    { text: text.slice(share(text)).join(" "), say: say.slice(half).join(" "), means: means.slice(share(means)).join(" ") },
  ];
  return halves.flatMap((one) => pieces(one, fits));
}

// The phrases as what the glasses show, one screen after another: [{ top, under }], `top` bright and `under`
// dim. A language the glasses can draw is the words with "say: ..." under them; one they cannot is "say: ..."
// with what it means under it. Each screen holds as many whole phrases as fit, so a long sentence is read a
// part at a time and never cut short.
// Whether they can draw it is known for the four languages with rules of their own and otherwise seen from the
// words. With `say` false a language they can draw is shown as written only; one they cannot is still said.
function sayCards(phrases, language, limits = LENS, { say: wanted = true } = {}) {
  const drawn = SAID[language]?.drawn ?? phrases.every((phrase) => drawable(phrase.text));
  const join = (parts) => parts.filter(Boolean).join(" ");
  const card = (group) => {
    const say = !wanted && drawn ? "" : limits.mark + join(group.map((phrase) => phrase.say));
    return drawn
      ? { top: join(group.map((phrase) => phrase.text)), under: say }
      : { top: say, under: join(group.map((phrase) => phrase.means)) };
  };
  const fits = (group) => {
    const made = card(group);
    return bytes(drawn ? made.top : made.under) <= limits.written && bytes(drawn ? made.under : made.top) <= limits.say;
  };
  const cards = [];
  let group = [];
  for (const phrase of phrases.flatMap((one) => pieces(one, fits))) {
    if (group.length && !fits([...group, phrase])) {
      cards.push(card(group));
      group = [];
    }
    group.push(phrase);
  }
  if (group.length) cards.push(card(group));
  return cards;
}

// --- alarms ---------------------------------------------------------------------------------------------------
// An alarm asked for out loud: "set an alarm for seven", "wake me up at half past six on weekdays", "cancel my
// 7 AM alarm", "snooze". Like the timers above: the words in, and what they ask for out. The phone keeps the
// alarms and gives them to the glasses.

const DAY_NAMES = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
const dayAt = (word) => DAY_NAMES.findIndex((name) => word === name || word === name + "s");
const HALVES = new Map([["am", "am"], ["morning", "am"], ["pm", "pm"], ["afternoon", "pm"], ["evening", "pm"], ["night", "pm"], ["tonight", "pm"]]);
const ALARM_FILLER = new Set(("alarm alarms wake me up clock o'clock am pm morning mornings afternoon evening night tonight today tomorrow every each day days daily " +
  "everyday weekday weekdays weekend weekends through until off switch turn shut only once next this i i'd i'll need want like would get noon midnight").split(" "));

// The words alone, with "7:30" kept whole: "Set an alarm for 7:30 a.m." is set an alarm for 7:30 am.
function alarmWords(said) {
  return String(said ?? "").toLowerCase().replace(/[’`]/g, "'")
    .replace(/(\d)\.(\d\d)\b/g, "$1:$2").replace(/\b([ap])\s?\.?\s?m\b\.?/g, " $1m ").replace(/(\d)([ap]m)\b/g, "$1 $2").replace(/(\d)([ap])\.?\s?m\b\.?/g, "$1 $2m ")
    .replace(/(\d)([a-z])/g, "$1 $2").replace(/([a-z])(\d)/g, "$1 $2")
    .replace(/[^a-z0-9:' ]+/g, " ").replace(/:(?!\d)/g, " ").replace(/'s\b/g, "")
    .split(/\s+/).filter((word) => word && word !== "o'clock" && word !== "oclock");
}

// A whole number at `at` that is no "a": [value, words taken], or null.
const countAt = (words, at) => {
  const number = words[at] === undefined || words[at] === "a" || words[at] === "an" ? null : numberAt(words, at);
  return number && Number.isInteger(number[0]) ? number : null;
};

// A time of day at `at`: { hour, minute, exact, taken }, or null. `exact`: morning or evening cannot be asked about.
function clockAt(words, at) {
  const fixed = { noon: 12, midday: 12, midnight: 0 }[words[at]];
  if (fixed !== undefined) return { hour: fixed, minute: 0, exact: true, taken: 1 };
  const figures = /^(\d{1,2}):(\d\d)$/.exec(words[at]) || /^(\d{1,2})([0-5]\d)$/.exec(words[at]);
  if (figures) {
    const [hour, minute] = [Number(figures[1]), Number(figures[2])];
    return hour < 24 && minute < 60 ? { hour, minute, exact: hour === 0 || hour > 12, taken: 1 } : null;
  }
  // "half past seven", "quarter to eight", "ten past six".
  const part = { half: 30, quarter: 15 }[words[at]];
  const some = part ? [part, 1] : countAt(words, at);
  if (some && some[0] > 0 && some[0] < 60) {
    let next = at + some[1];
    if (words[next] === "minutes" || words[next] === "minute") next += 1;
    const back = ["to", "till", "before"].includes(words[next]);
    const hour = back || words[next] === "past" || words[next] === "after" ? countAt(words, next + 1) : null;
    if (hour && hour[0] >= 1 && hour[0] <= 12) {
      return { hour: back ? (hour[0] + 10) % 12 + 1 : hour[0], minute: back ? 60 - some[0] : some[0], exact: false, taken: next + 1 + hour[1] - at };
    }
  }
  const hour = part ? null : countAt(words, at);
  if (!hour || hour[0] > 23) return null;
  // "seven thirty", "seven oh five".
  let taken = hour[1];
  let minute = 0;
  const oh = ["oh", "o", "zero"].includes(words[at + taken]) ? 1 : 0;
  const more = countAt(words, at + taken + oh);
  if (more && (oh ? more[0] < 10 : more[0] >= 10 && more[0] < 60)) {
    minute = more[0];
    taken += oh + more[1];
  }
  return { hour: hour[0], minute, exact: hour[0] === 0 || hour[0] > 12, taken };
}

// The first time of day in the words, and whether it is said to be in the morning or not: { at, taken, minutes },
// the one or two minutes of the day it can be. A number just after "at" or "for" is looked at first.
function timeIn(words) {
  const starts = words.map((_, at) => at).sort((a, b) => ["at", "for"].includes(words[b - 1]) - ["at", "for"].includes(words[a - 1]) || a - b);
  for (const at of starts) {
    const clock = clockAt(words, at);
    if (!clock) continue;
    const half = clock.exact ? "" : HALVES.get(words[at + clock.taken]) || words.map((word) => HALVES.get(word)).find(Boolean) || "";
    // Twelve at night is midnight.
    const night = clock.hour === 12 && half === "pm" && words.some((word) => word === "night" || word === "tonight");
    const hours = clock.exact ? [clock.hour] : half === "am" || night ? [clock.hour % 12] : half === "pm" ? [clock.hour % 12 + 12] : [clock.hour % 12, clock.hour % 12 + 12];
    return { at, taken: clock.taken, minutes: hours.map((hour) => hour * 60 + clock.minute) };
  }
  return null;
}

// The days it is to ring: { days } for every week, a bit for each from Monday, or { ahead } for the one day
// 1 to 7 days on; both 0 when no day is said.
function daysIn(words, today) {
  const has = (...some) => some.some((word) => words.includes(word));
  const each = has("every", "each");
  if (has("daily", "everyday") || (each && words.some((word, at) => (word === "every" || word === "each") && ["day", "morning", "evening", "night"].includes(words[at + 1])))) return { days: 127, ahead: 0 };
  let days = (has("weekday", "weekdays", "workday", "workdays") ? 31 : 0) | (has("weekends") || (each && has("weekend")) ? 96 : 0);
  const named = words.map((word, at) => [dayAt(word), at]).filter(([day]) => day >= 0);
  named.forEach(([day, at], index) => {
    days |= 1 << day;
    // "Monday to Friday".
    if (index && ["to", "through", "until"].includes(words[at - 1]) && named[index - 1][1] === at - 2) {
      for (let d = named[index - 1][0]; d !== day; d = (d + 1) % 7) days |= 1 << d;
    }
  });
  if (named.length === 1 && days === 1 << named[0][0] && !each && !words[named[0][1]].endsWith("ys")) {
    return { days: 0, ahead: (named[0][0] - today + 6) % 7 + 1 };
  }
  return { days, ahead: !days && has("tomorrow") ? 1 : 0 };
}

const minuteSaid = (minute) => `${Math.floor(minute / 60) % 12 || 12}:${two(minute % 60)} ${minute < 720 ? "AM" : "PM"}`;
function daysSaid(days) {
  if (days === 127) return "every day";
  if (days === 31) return "on weekdays";
  if (days === 96) return "on weekends";
  const names = DAY_NAMES.filter((_, day) => days >> day & 1).map((name) => name[0].toUpperCase() + name.slice(1, 3));
  return "every " + (names.length > 1 ? names.slice(0, -1).join(", ") + " and " : "") + names[names.length - 1];
}

// What alarm the words ask for at `now`, or null when they ask for none. `timer` is where the phone looks for it,
// beside the timers. One of:
//   { answer, timer: { alarm: { minute, days, date, label } } }   set one: `minute` after midnight; `days` a bit for
//       each day of the week from Monday, or 0 and `date` ("2026-12-30") for one that rings once
//   { answer, timer: { alarm: { cancel: true, all, minutes, label } } }   take away the one at one of `minutes`, the one
//       called `label`, every one, or the only one; one that rings is stopped
//   { answer, timer: { alarm: { snooze: true } } }   nine minutes more for the one that rings
//   { answer }   no alarm that can be set; the answer says why
function alarmSaid(said, now) {
  let words = alarmWords(said);
  while (["hey", "ok", "okay", "so", "and", "um", "uh", "please"].includes(words[0])) words = words.slice(1);
  if (["can", "could", "would", "will"].includes(words[0]) && words[1] === "you") words = words.slice(2);
  if (words[0] === "please") words = words.slice(1);
  if (words.includes("timer") || words.includes("timers")) return null;
  const alarm = words.findIndex((word) => word === "alarm" || word === "alarms");
  const plain = (word) => FILLER.has(word) || ALARM_FILLER.has(word);
  if (words[0] === "snooze" && words.slice(1).every((word) => plain(word) || ["nine", "9", "minute", "minutes"].includes(word))) {
    return { answer: "Nine more minutes.", timer: { alarm: { snooze: true } } };
  }
  const waking = words[0] === "wake" && words[1] === "me";
  if (alarm < 0 && !waking) return null;

  const clock = timeIn(words);
  const labelled = (gone, taken) => labelOf([...words.slice(0, gone), ...words.slice(gone + taken)].filter((word) => !plain(word) && dayAt(word) < 0));
  const off = ["turn", "switch", "shut"].includes(words[0]) && words.includes("off");
  if (off || ["cancel", "stop", "clear", "delete", "remove", "end", "kill", "dismiss"].includes(words[0])) {
    if (alarm < 0) return null;
    const all = words[alarm] === "alarms" || words.slice(1, alarm).some((word) => word === "all" || word === "every");
    const minutes = !all && clock ? clock.minutes : [];
    const label = all ? "" : labelOf((clock ? [...words.slice(1, clock.at), ...words.slice(clock.at + clock.taken)] : words.slice(1)).filter((word) => !plain(word) && dayAt(word) < 0));
    return { answer: all ? "Alarms cancelled." : "Alarm cancelled.", timer: { alarm: { cancel: true, all, minutes, label } } };
  }
  const wanting = ["i", "i'd", "i'll"].includes(words[0]) && ["need", "want", "like", "would"].includes(words[1]) && alarm <= 5;
  if (!(waking || wanting || alarm === 0 || ["set", "start", "create", "make", "put", "give", "add", "new", "another"].includes(words[0]))) return null;

  const at = new Date(now);
  const dayOn = (ahead) => new Date(at.getFullYear(), at.getMonth(), at.getDate() + ahead);
  const set = (minute, days, ahead, label) => {
    const day = dayOn(ahead);
    const when = days ? daysSaid(days) : ahead === 0 ? "today" : ahead === 1 ? "tomorrow" : "on " + weekday(day);
    const name = label ? label[0].toUpperCase() + label.slice(1) + " alarm" : "Alarm";
    const alarm = { minute, days, date: days ? "" : `${day.getFullYear()}-${two(day.getMonth() + 1)}-${two(day.getDate())}`, label };
    return { answer: `${name} set for ${minuteSaid(minute)} ${when}.`, timer: { alarm } };
  };
  const minuteNow = at.getHours() * 60 + at.getMinutes();

  // "In twenty minutes": the first whole minute after that.
  const length = lengthIn(words);
  if (length) {
    if (length.seconds < 1 || length.seconds >= TIMER_MAX) return { answer: "Say the time and the day it should ring." };
    const minute = Math.ceil((at.getHours() * 3600 + at.getMinutes() * 60 + at.getSeconds() + length.seconds) / 60);
    return set(minute % 1440, 0, Math.floor(minute / 1440), labelled(length.from, length.to - length.from));
  }
  if (!clock) return waking && words.length > 3 ? null : { answer: "For what time? Say: set an alarm for seven." };
  const label = labelled(clock.at, clock.taken);
  const { days, ahead } = daysIn(words, (at.getDay() + 6) % 7);
  // Neither morning nor evening was said. On another day, or to wake up by: the morning from five on, else the afternoon.
  const usual = clock.minutes.length === 1 || clock.minutes[0] >= 300 ? clock.minutes[0] : clock.minutes[1];
  // "On Wednesday", said on a Wednesday: today while there is still time.
  if (days || ahead) return set(usual, days, ahead === 7 && usual > minuteNow ? 0 : ahead, label);
  const minutes = waking && clock.minutes[0] >= 300 ? [clock.minutes[0]] : clock.minutes;
  const later = minutes.find((minute) => minute > minuteNow);
  return later === undefined ? set(minutes[0], 0, 1, label) : set(later, 0, 0, label);
}

// --- a meeting written up -------------------------------------------------------------------------------------
// A write-up is { title, point, summary, decisions, tasks, questions }: `point` is the main point in a line or two,
// each list holds { text, spans }, and a task is { who, task, due, when, spans }. `spans` are the stretches of the
// transcript a line was taken from, as [time of the first line, time of the last], so that it can be looked up.
// Nothing is in there without one. `who` is a name that was heard, "you" for the wearer, or "someone".
//
// The lines of a transcript come in as { at, text, who }: `at` as ISO 8601, `who` the name a voice was matched with,
// "" for none, with "(the wearer)" after or in place of the wearer's own.

const MEETING_MOST = { point: 2, summary: 8, decisions: 15, tasks: 25, questions: 12, text: 300, who: 40, due: 60 };

const formOf = (properties) => ({ type: "object", properties, required: Object.keys(properties), additionalProperties: false });
const listOf = (items) => ({ type: "array", items });
const WORDS = { type: "string" };
const SOURCES = listOf({ type: "integer" });
const LINES = listOf(formOf({ text: WORDS, lines: SOURCES }));
const MEETING_TOP = formOf({ title: WORDS, point: LINES, summary: LINES });
const MEETING_FORM = formOf({
  title: WORDS, point: LINES, summary: LINES, decisions: LINES,
  tasks: listOf(formOf({ who: WORDS, task: WORDS, due: WORDS, when: WORDS, lines: SOURCES })), questions: LINES,
});

const numbered = (lines) => lines.map((line, index) => `[${index + 1}] ${line.who ? `${line.who}: ` : ""}${line.text}`).join("\n");

// The rules for writing one up, `overheard` for a stretch of all-day listening that may be no meeting at all.
const meetingRules = (overheard = false) => (overheard ? prompt("meeting.overheard") : "") + prompt("meeting");

// What goes with them. The numbers are the places in `lines`, from 1. `parts` is above 1 for a piece of a long one.
const meetingMaterial = (lines, started, part = 1, parts = 1) => prompt("meeting.user", {
  part: parts > 1 ? prompt("meeting.part", { part, parts }) : "",
  local: localStamp(started), weekday: weekday(new Date(started)), lines: numbered(lines),
});

// A transcript cut into parts of at most `most` characters as they are sent. A part ends at the longest pause of
// its last fifth, and the next begins two lines back, so that an answer is not parted from its question.
function meetingParts(lines, most) {
  const parts = [];
  let from = 0;
  while (from < lines.length) {
    let size = 0;
    let to = from;
    while (to < lines.length) {
      size += lines[to].text.length + (lines[to].who ? lines[to].who.length + 2 : 0) + 8;
      if (size > most && to > from) break;
      to += 1;
    }
    if (to < lines.length) {
      let longest = -1;
      let best = to;
      for (let at = Math.max(from + 1, to - Math.floor((to - from) / 5)); at <= to; at += 1) {
        const pause = Date.parse(lines[at].at) - Date.parse(lines[at - 1].at);
        if (pause >= longest) [longest, best] = [pause, at];
      }
      to = best;
    }
    parts.push([from, to]);
    if (to >= lines.length) break;
    from = to - from > 6 ? to - 2 : to;
  }
  return parts;
}

// Words as they are compared: small letters, figures without the commas in them, small numbers as figures.
const COUNTED = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"];
const plainWords = (text) => (String(text).toLowerCase().replace(/(\d)[,\u00a0\u202f](?=\d{3})/g, "$1").match(/[\p{L}\p{M}]+|\d+(?:[.:]\d+)*/gu) || [])
  .map((word) => (COUNTED.includes(word) ? String(COUNTED.indexOf(word)) : word));
const SAY_NOTHING = new Set(["about", "after", "also", "been", "before", "from", "have", "into", "meeting", "more", "need", "needs", "needed", "someone", "that", "their", "them",
  "then", "there", "they", "this", "were", "what", "when", "which", "will", "with", "would"]);
const telling = (text) => plainWords(text).filter((word) => word.length > 3 && !/^\d/.test(word) && !SAY_NOTHING.has(word)).map((word) => word.slice(0, 5));
const LITTLE = new Set(("all and any are been but can did for get got had has her him his how its let may new not now off old one our out own say see she the too two use was who "
  + "why yes yet you").split(" "));
const evidence = (text) => plainWords(text).filter((word) => word.length > 2 && !/^\d/.test(word) && !SAY_NOTHING.has(word) && !LITTLE.has(word)).map((word) => word.slice(0, 5));
const CALENDAR = /^(?:mon|tues|wednes|thurs|fri|satur|sun)days?$|^(?:january|february|march|april|may|june|july|august|september|october|november|december)$/;

// For a small model, which makes things up: whether what it wrote is borne out by the lines it names. A word that
// tells something or a figure is in them, every figure was said, and so was every name.
function borneOut(text, cited, heard) {
  const words = evidence(text);
  const there = new Set(cited.flatMap((line) => evidence(line.text)));
  const figures = plainWords(text).filter((word) => /^\d/.test(word));
  const counted = new Set(cited.flatMap((line) => plainWords(line.text)));
  if (words.length && !words.some((word) => there.has(word)) && !figures.some((word) => word.length > 1 && counted.has(word))) return false;
  if (figures.some((word) => !heard.has(word))) return false;
  const names = text.match(/(?<=[\p{L}\p{N},;:'\u2019] )\p{Lu}[\p{L}\p{M}]+/gu) || [];
  return names.every((name) => heard.has(name.toLowerCase()) || CALENDAR.test(name.toLowerCase()));
}

// The same for a title, where a capital tells no name: at least half of its words were said.
function titled(title, lines) {
  const words = evidence(title);
  const there = new Set(lines.flatMap((line) => evidence(line.text)));
  return words.length > 0 && words.filter((word) => there.has(word)).length * 2 >= words.length;
}

// Whose a task is. A name counts only when it was heard, stands on a line, or is one the wearer taught.
function ownerOf(who, heard, wearerCited, wearer) {
  const said = clean(who, MEETING_MOST.who);
  if (/\(the wearer\)/i.test(said) || /^(?:you|(?:the )?wearer)$/i.test(said) || wearer.has(said.toLowerCase())) return wearerCited ? "you" : "someone";
  const small = plainWords(said).filter((word) => !["and", "the", "or"].includes(word));
  if (!small.length || /^(?:i|me|we|us|he|she|they|him|her|them|it|someone|somebody|anyone|nobody|none|no one|unknown|unclear|unassigned|tbd|not (?:stated|said|clear).*)$/i.test(said)) return "someone";
  // "Voice 2" is somebody not named yet.
  if (/^(?:voice|speaker|person)\s*\d+$/i.test(said)) return "someone";
  return small.every((word) => heard.has(word)) ? said : "someone";
}

// The stretches the lines numbered `numbers` stand for, in order. Lines that follow one another are one stretch.
// Lines of an earlier write-up bring their own.
function spansOf(numbers, lines) {
  const wanted = [...new Set((Array.isArray(numbers) ? numbers : []).map(Number))]
    .filter((one) => Number.isInteger(one) && one >= 1 && one <= lines.length).sort((a, b) => a - b);
  const spans = [];
  let before = -1;
  for (const one of wanted) {
    const line = lines[one - 1];
    if (line.spans) spans.push(...line.spans.map((span) => [...span]));
    else if (one === before + 1 && spans.length) spans[spans.length - 1][1] = line.at;
    else spans.push([line.at, line.at]);
    before = one;
  }
  return { cited: wanted.map((one) => lines[one - 1]), spans: joined(spans) };
}

// Stretches in order, those that touch made one.
function joined(spans) {
  const made = [];
  for (const [from, to] of [...spans].sort((a, b) => Date.parse(a[0]) - Date.parse(b[0]))) {
    const last = made[made.length - 1];
    if (last && Date.parse(from) <= Date.parse(last[1])) {
      if (Date.parse(to) > Date.parse(last[1])) last[1] = to;
    } else made.push([from, to]);
  }
  return made;
}

// The reply to the write-up rules as a write-up, or null when it cannot be read, or { skip: true }. `lines` are those
// it was given, `known` the names the wearer taught. What names no line that is there is left out. `strict` is for the
// phone's own small model: what its lines do not bear out is left out as well, and it is not trusted with a date.
function meetingOf(reply, lines, { known = [], strict = false } = {}) {
  let found = reply;
  if (typeof reply === "string") {
    try {
      found = JSON.parse(reply.slice(reply.indexOf("{"), reply.lastIndexOf("}") + 1));
    } catch {
      return null;
    }
  }
  if (!found || typeof found !== "object" || Array.isArray(found)) return null;
  const heard = new Set([...lines.flatMap((line) => [...plainWords(line.text), ...plainWords(line.who || "")]), ...known.flatMap(plainWords)]);
  // The wearer's own name, as it stands before "(the wearer)".
  const wearer = new Set(lines.filter((line) => /\(the wearer\)/.test(line.who || "")).map((line) => line.who.replace(/\(the wearer\).*/, "").trim().toLowerCase()).filter(Boolean));
  const list = (name) => (Array.isArray(found[name]) ? found[name] : []);
  const kept = (name) => {
    const made = [];
    for (const one of list(name)) {
      const text = clean(typeof one?.text === "string" ? one.text.replace(/^[-*#\s]+/, "") : "", MEETING_MOST.text);
      const { cited, spans } = spansOf(one?.lines, lines);
      if (!text || !spans.length || (strict && !borneOut(text, cited, heard)) || made.some((other) => alike(other.text, text))) continue;
      made.push({ text, spans });
    }
    return made.slice(0, MEETING_MOST[name]);
  };
  const title = clean(typeof found.title === "string" ? found.title.replace(/^#+\s*/, "") : "", 120);
  if (/^skip\.?$/i.test(title)) return { skip: true };
  const tasks = [];
  for (const one of list("tasks")) {
    const task = clean(typeof one?.task === "string" ? one.task : "", MEETING_MOST.text);
    const { cited, spans } = spansOf(one?.lines, lines);
    if (!task || !spans.length || (strict && !borneOut(task, cited, heard))) continue;
    const wearerCited = !strict || cited.some((line) => /\(the wearer\)/.test(line.who || ""));
    let due = clean(typeof one.due === "string" ? one.due : "", MEETING_MOST.due).replace(/^(?:none|n\/a|not (?:stated|said|given).*|unknown)\.?$/i, "");
    // By when is taken from words that were said.
    const days = plainWords(due).filter((word) => !["by", "on", "the", "before", "at", "of", "in", "end", "until"].includes(word));
    if (strict && !(days.length && days.every((word) => heard.has(word)))) due = "";
    const when = !strict && due && typeof one.when === "string" && /^\d{4}-\d\d-\d\dT\d\d:\d\d$/.test(one.when) && !Number.isNaN(Date.parse(one.when)) ? one.when : "";
    tasks.push({ who: ownerOf(one.who, heard, wearerCited, wearer), task, due, when, spans });
  }
  return {
    title: strict && !titled(title, lines) ? "" : title, point: kept("point"), summary: kept("summary"), decisions: kept("decisions"),
    tasks: withoutTwins(tasks).slice(0, MEETING_MOST.tasks), questions: kept("questions"),
  };
}

// Whether two lines say the same: nearly all the words that tell something are in both.
function alike(a, b) {
  if (a.toLowerCase() === b.toLowerCase()) return true;
  const [one, other] = [a, b].map((text) => new Set([...telling(text), ...plainWords(text).filter((word) => /^\d/.test(word))]));
  if (one.size < 2 || other.size < 2) return false;
  const both = [...one].filter((word) => other.has(word)).length;
  return both / (one.size + other.size - both) >= 0.8;
}

// A task that comes twice is one, with what either says of who and by when.
function withoutTwins(tasks) {
  const made = [];
  for (const one of tasks) {
    const twin = made.find((other) => alike(other.task, one.task) && (other.who === one.who || [other.who, one.who].includes("someone")));
    if (!twin) {
      made.push({ ...one });
      continue;
    }
    if (twin.who === "someone") twin.who = one.who;
    // The later word on it counts.
    if (one.due) [twin.due, twin.when] = [one.due, one.when];
    twin.spans = joined([...twin.spans, ...one.spans]);
  }
  return made;
}

// The write-ups of the parts of a long meeting, as numbered lines to make its top from: { text, spans } each.
const partLines = (parts) => parts.flatMap((part) => [...part.point, ...part.summary, ...part.decisions.map((one) => ({ ...one, text: `Decided: ${one.text}` }))]);
const mergeRules = () => prompt("meeting.merge");
const mergeMaterial = (lines) => prompt("meeting.merge.user", { lines: numbered(lines) });

// The parts and the reply to the merge rules as one write-up. With no reply that can be read the top is made of the
// parts' own main points. Decisions, tasks and questions are the parts' own.
function meetingMerged(parts, reply, lines, options = {}) {
  const top = reply ? meetingOf(reply, lines, options) : null;
  const once = (name) => {
    const made = [];
    for (const one of parts.flatMap((part) => part[name])) {
      const twin = made.find((other) => alike(other.text, one.text));
      if (twin) twin.spans = joined([...twin.spans, ...one.spans]);
      else made.push({ ...one });
    }
    return made;
  };
  const points = once("point");
  const good = Boolean(top && !top.skip && top.point.length);
  const first = parts.find((part) => part.title);
  return {
    title: (good && top.title) || (first ? first.title : ""), point: good ? top.point : points.slice(0, MEETING_MOST.point),
    summary: good ? top.summary : points.slice(MEETING_MOST.point, MEETING_MOST.point + MEETING_MOST.summary),
    decisions: once("decisions").slice(0, MEETING_MOST.decisions * 2), tasks: withoutTwins(parts.flatMap((part) => part.tasks)).slice(0, MEETING_MOST.tasks * 2),
    questions: once("questions").slice(0, MEETING_MOST.questions * 2),
  };
}

const ended = (text) => (/[.!?]$/.test(text) ? text : text + ".");
const upper = (text) => text.slice(0, 1).toUpperCase() + text.slice(1);
const taskSaid = ({ who, task, due }) => `${upper(who)}: ${task}${due ? ` (${due})` : ""}`;

// The write-up as text with headings: what a reader that knows no `spans` is given, and what is shared.
function meetingText(made) {
  const list = (lines) => (lines.length ? lines.map((line) => `- ${line}`).join("\n") : "None recorded.");
  const texts = (name) => made[name].map((one) => one.text);
  const whole = (name) => texts(name).map(ended).join(" ");
  return [
    made.title || "Meeting", ...(made.point.length ? [`## Main point\n${whole("point")}`] : []),
    `## Summary\n${whole("summary") || (made.point.length ? whole("point") : "Nothing in the transcript could be written up.")}`,
    `## Decisions\n${list(texts("decisions"))}`, `## Action items\n${list(made.tasks.map(taskSaid))}`, `## Open questions\n${list(texts("questions"))}`,
  ].join("\n\n");
}

// The same for the glasses, main point first: { summary, actions }, a line each.
const meetingShort = (made) => ({
  summary: clean([...made.point, ...made.summary].map((one) => ended(one.text)).join(" "), 400),
  actions: clean(made.tasks.map((one) => taskSaid(one).replace(/\.$/, "")).join(". "), 400),
});

// --- what is here ---------------------------------------------------------------------------------------------

const rules = {
  load, prompt, tools, bytes,
  DEFAULT_PHRASE, syllables, checkPhrase, soundOf, apart, onlyCalled, wake, firstPhrase,
  CARD_MAX, cardKind, fitCard, isNone, lookupIn, cardMaterial,
  TIMER_MAX, lengthSaid, timerSaid, alarmSaid,
  ANSWER_MAX, shortWhen, dueSaid, nowWords, isCapture, markSaid, withoutMark, markedAt, withoutAsides, fitAnswer, stamp,
  talkSaid, sortedAs, todoOf, todoSaid, reminderIn, localStamp, reminderMaterial, whereSaid,
  OWN, ownVerdict,
  SAID, TONGUES, TONGUE_KEPT, LENS, pairOf, toldTongue, seenTongue, enoughSaid, learnTongue, wrongTongue,
  sayRules, autoRules, translateRules, translateRest, translateMaterial, drawable, plainSay, sayParsed, sayCards,
  MEETING_FORM, MEETING_TOP, meetingRules, meetingMaterial, meetingParts, meetingOf, partLines, mergeRules, mergeMaterial, meetingMerged, meetingText, meetingShort,
};

// For Swift: `name` and its arguments as a JSON list in, { value, state } as JSON out. `state` is the first
// argument as the rule left it, for `learnTongue`, which changes what it is given. With no arguments a constant
// such as "LENS" is given back. A rule that fails throws.
function call(name, args) {
  if (!Object.keys(rules).includes(name)) throw new Error(`There is no rule "${name}".`);
  if (typeof rules[name] !== "function") return JSON.stringify({ value: rules[name] });
  const given = JSON.parse(args);
  const value = rules[name](...given);
  return JSON.stringify(name === "learnTongue" ? { value, state: given[0] } : { value });
}

return { ...rules, call };
})();
