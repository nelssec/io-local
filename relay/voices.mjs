// Whose voice it is. Each stretch of speech is turned into a voiceprint (a list of numbers) on this machine
// and compared with the people the wearer has named. A voice that is not clearly one of them is left without
// a name rather than guessed at; one that keeps turning up becomes "Voice 1", "Voice 2", which the wearer can
// name later. Voiceprints are biometric: they stay in voices.json here, are never logged and never sent on.
import fs from "node:fs";
import crypto from "node:crypto";
import { Worker } from "node:worker_threads";

// Chosen from measurement (19 real speakers, English and German, clips of 3 to 8 seconds; see the README):
// against a profile made from a few clips, no wrong speaker scored over 0.53 and the right one fell under
// 0.55 about once in fifty clips, more often in noise. Two single clips of different people never reached 0.60.
export const MATCH = 0.55;         // this like a named person's profile to be given their name
export const MARGIN = 0.08;        // and this much more like them than like anybody else
export const JOIN = 0.6;           // this like an unnamed voice to be counted as the same one
export const NEW_BELOW = 0.45;     // under this for everyone, it is a voice not heard before
export const REFINE = 0.65;        // a match this sure may sharpen the profile it matched
export const MIN_SPEECH = 1.6;     // seconds of speech needed before saying who it was
export const NEW_SPEECH = 2.5;     // and to start keeping track of a voice not heard before
export const ENROL_SPEECH = 5;     // seconds of speech needed to enrol somebody
export const RECUR = 3;            // an unnamed voice heard this often gets a number
export const MAX_UNKNOWN = 40;
export const MAX_CENTROIDS = 8;
export const OWN_CLIPS = 40;       // sentences the wearer's voice is learnt from by loudness, and then no more
export const OWN_UNLIKE = 0.3;     // less like the wearer's voice so far than this, and it is somebody else close by
export const OWN_NAME = "Me";      // what the wearer's voice is called until they give it their name
const MAX_WEIGHT = 40;             // so a profile can still move after hundreds of clips
const ID = /^[0-9a-f]{8}$/;

function fail(status, message) {
  return Object.assign(new Error(message), { status });
}

export function unit(vector) {
  let sum = 0;
  for (const value of vector) sum += value * value;
  const length = Math.sqrt(sum) || 1;
  return Array.from(vector, (value) => value / length);
}

export function cosine(a, b) {
  let sum = 0;
  for (let i = 0; i < a.length; i += 1) sum += a[i] * b[i];
  return sum;
}

function blend(a, weightA, b, weightB) {
  return unit(a.map((value, i) => value * weightA + b[i] * weightB));
}

function likeness(person, print) {
  let best = -1;
  let at = -1;
  person.centroids.forEach((centroid, i) => {
    const score = centroid.length === print.length ? cosine(centroid, print) : -1;
    if (score > best) [best, at] = [score, i];
  });
  return { score: best, at };
}

export class Voices {
  constructor(file, { now = () => new Date() } = {}) {
    this.file = file;
    this.now = now;
    this.people = [];
    this.next = 1;
    this.nearest = null;
    this.timer = null;
    try {
      const kept = JSON.parse(fs.readFileSync(file, "utf8"));
      this.people = (Array.isArray(kept.people) ? kept.people : []).filter((person) => ID.test(person?.id) && Array.isArray(person.centroids));
      this.next = Number.isInteger(kept.next) ? kept.next : 1;
    } catch {}
  }

  // Written whole to a file beside it and moved into place, so a crash never leaves half a file.
  save() {
    clearTimeout(this.timer);
    this.timer = null;
    const people = this.people.map((person) => ({
      ...person, centroids: person.centroids.map((centroid) => centroid.map((value) => Math.round(value * 1e5) / 1e5)),
    }));
    const temp = this.file + ".tmp";
    fs.writeFileSync(temp, JSON.stringify({ version: 1, next: this.next, people }), { mode: 0o600 });
    fs.renameSync(temp, this.file);
  }

  // What is learnt as people talk is written a few seconds later, not once a sentence.
  saveSoon() {
    if (this.timer) return;
    this.timer = setTimeout(() => {
      try {
        this.save();
      } catch (error) {
        console.error("voices: could not save:", error.message);
      }
    }, 5000);
    this.timer.unref?.();
  }

  // A voice as the phone is shown it: never its voiceprint.
  shown(person) {
    return {
      id: person.id, name: person.name, known: person.known, me: person.me, clips: person.clips,
      seconds: Math.round(person.seconds * 10) / 10, lastHeard: person.lastHeard || null,
    };
  }

  // Named people first, then the unnamed voices that have a number, each newest first.
  list() {
    const newest = (a, b) => String(b.lastHeard || "").localeCompare(String(a.lastHeard || ""));
    return [
      ...this.people.filter((person) => person.known).sort(newest),
      ...this.people.filter((person) => !person.known && person.name).sort(newest),
    ].map((person) => this.shown(person));
  }

  find(id) {
    const person = ID.test(String(id)) ? this.people.find((one) => one.id === id) : null;
    if (!person || (!person.known && !person.name)) throw fail(404, "No such voice.");
    return person;
  }

  anyKnown() {
    // The wearer's voice made from loudness alone was named by nobody: it must not start "named voices only".
    return this.people.some((person) => person.known && !person.byLoudness);
  }

  // What to write in front of a line this voice said.
  label(id, fallback = "") {
    const person = this.people.find((one) => one.id === id);
    const name = person?.name || fallback;
    return name && person?.me ? `${name} (the wearer)` : name;
  }

  create(fields) {
    const at = this.now().toISOString();
    const person = {
      id: crypto.randomBytes(4).toString("hex"), name: "", me: false, known: false, centroids: [], weights: [],
      clips: 0, seconds: 0, firstHeard: at, lastHeard: at, ...fields,
    };
    this.people.push(person);
    return person;
  }

  // Who said a stretch of speech `seconds` long with this voiceprint: a named person, a numbered voice, or
  // null. Null also when it is too short to tell or could be either of two people.
  identify(print, seconds, { learn = true } = {}) {
    this.nearest = null;
    if (!print || !(seconds >= MIN_SPEECH)) return null;
    const heard = unit(print);
    const ranked = this.people
      .map((person) => ({ person, ...likeness(person, heard) }))
      .sort((a, b) => b.score - a.score);
    const [named, other] = ranked.filter((one) => one.person.known);
    const unnamed = ranked.find((one) => !one.person.known);
    // How like the likeliest named person it was, whoever it turns out to be: a score for the log, nothing more.
    this.nearest = named ? named.score : null;
    const at = this.now().toISOString();
    const said = (one, rival) => ({
      id: one.person.id, name: one.person.name, known: one.person.known, me: one.person.me, score: one.score, next: rival ? rival.score : null,
    });
    const heardAgain = (person) => {
      person.clips += 1;
      person.seconds += seconds;
      person.lastHeard = at;
    };
    if (named && named.score >= MATCH && (!other || named.score - other.score >= MARGIN) && (!unnamed || named.score >= unnamed.score)) {
      if (learn) {
        heardAgain(named.person);
        if (named.score >= REFINE && seconds >= 3) this.fold(named.person, named.at, heard);
        // A voice kept without a number that turns out to be this person is no longer needed.
        this.people = this.people.filter((person) => person.known || person.name || likeness(person, heard).score < JOIN);
        this.saveSoon();
      }
      return said(named, other);
    }
    if (unnamed && unnamed.score >= JOIN && (!named || named.score < MATCH)) {
      const person = unnamed.person;
      if (learn) {
        heardAgain(person);
        this.fold(person, unnamed.at, heard);
        if (!person.name && person.clips >= RECUR) {
          person.name = `Voice ${this.next}`;
          this.next += 1;
        }
        this.saveSoon();
      }
      return person.name ? said(unnamed, named) : null;
    }
    // Not like anyone so far: remembered, without a name, in case it comes back.
    if (learn && seconds >= NEW_SPEECH && (!ranked.length || ranked[0].score < NEW_BELOW)) {
      this.create({ centroids: [heard], weights: [1], clips: 1, seconds });
      this.trim();
      this.saveSoon();
    }
    return null;
  }

  // The wearer's voice, as `identify` gives a voice, or null while there is none.
  wearer() {
    const person = this.people.find((one) => one.me && one.known);
    return person ? { id: person.id, name: person.name, known: true, me: true, score: null, next: null } : null;
  }

  // A sentence the glasses marked as the wearer's own, loud and long enough to learn from (`ownTeaches`): its
  // voiceprint goes into the wearer's voice as an enrolment's does, and the voice is made, called OWN_NAME,
  // when there is none. Only OWN_CLIPS sentences are ever taken this way, none that is plainly another named
  // person or nothing like the wearer so far, and each centroid is weighted and bounded as everyone's are, so
  // it can neither grow nor wander. Returns "" when it was learnt from, and otherwise why not, for the log.
  learnOwn(print, seconds) {
    if (!print || !(seconds >= MIN_SPEECH)) return "short";
    const heard = unit(print);
    let person = this.people.find((one) => one.me && one.known);
    const mine = person ? likeness(person, heard) : { score: -1, at: -1 };
    const rival = Math.max(-1, ...this.people.filter((one) => one.known && one !== person).map((one) => likeness(one, heard).score));
    if (rival >= MATCH && rival > mine.score) return "another";
    if (person && (person.own || 0) >= OWN_CLIPS) return "full";
    if (person?.centroids.length && mine.score < OWN_UNLIKE) return "unlike";
    if (!person) {
      if (this.named(OWN_NAME)) return "name";
      person = this.create({ name: OWN_NAME, known: true, byLoudness: true, clips: 0, seconds: 0 });
      this.setMe(person, true);
    }
    if (mine.score >= JOIN) this.fold(person, mine.at, heard);
    else {
      person.centroids.push(heard);
      person.weights.push(1);
      this.bound(person);
    }
    person.own = (person.own || 0) + 1;
    person.clips += 1;
    person.seconds += seconds;
    person.lastHeard = this.now().toISOString();
    // A voice kept without a number that turns out to be the wearer is no longer needed.
    this.people = this.people.filter((one) => one.known || one.name || likeness(one, heard).score < JOIN);
    this.saveSoon();
    return "";
  }

  fold(person, at, heard) {
    const weight = Math.min(person.weights[at] || 1, MAX_WEIGHT);
    person.centroids[at] = blend(person.centroids[at], weight, heard, 1);
    person.weights[at] = Math.min(weight + 1, MAX_WEIGHT);
  }

  // No more than MAX_UNKNOWN unnamed voices: the ones heard once or twice go first, the longest unheard of those.
  trim() {
    const unnamed = this.people.filter((person) => !person.known);
    if (unnamed.length <= MAX_UNKNOWN) return;
    unnamed.sort((a, b) => Boolean(a.name) - Boolean(b.name) || String(a.lastHeard).localeCompare(String(b.lastHeard)));
    const gone = new Set(unnamed.slice(0, unnamed.length - MAX_UNKNOWN));
    this.people = this.people.filter((person) => !gone.has(person));
  }

  // No more than MAX_CENTROIDS to a person: the two most alike become one.
  bound(person) {
    while (person.centroids.length > MAX_CENTROIDS) {
      let pair = [0, 1];
      let closest = -2;
      for (let i = 0; i < person.centroids.length; i += 1) {
        for (let j = i + 1; j < person.centroids.length; j += 1) {
          const score = cosine(person.centroids[i], person.centroids[j]);
          if (score > closest) [closest, pair] = [score, [i, j]];
        }
      }
      const [i, j] = pair;
      person.centroids[i] = blend(person.centroids[i], person.weights[i], person.centroids[j], person.weights[j]);
      person.weights[i] = Math.min(person.weights[i] + person.weights[j], MAX_WEIGHT);
      person.centroids.splice(j, 1);
      person.weights.splice(j, 1);
    }
  }

  setMe(person, me) {
    if (me) for (const other of this.people) other.me = false;
    person.me = Boolean(me);
  }

  named(name, except) {
    return this.people.find((person) => person.known && person !== except && person.name.toLowerCase() === name.toLowerCase());
  }

  // `prints` are voiceprints of a few seconds each from one recording of one person, `seconds` the speech in
  // it. Returns the voice and the unnamed voices that turned out to be this person, as [id, ...], so that what
  // they said before can be put under the name.
  enrol({ name = "", me, id = "" }, prints, seconds) {
    if (!(seconds >= ENROL_SPEECH) || !prints.length) throw fail(400, "That is not enough speech to learn a voice from. Record at least ten seconds of talking.");
    const each = prints.map(unit);
    const centre = unit(each[0].map((_, i) => each.reduce((sum, print) => sum + print[i], 0)));
    // Two stretches of one person talking are seldom this unlike; two people nearly always are.
    if (each.some((print, i) => each.some((other, j) => j > i && cosine(print, other) < 0.3))) throw fail(400, "That sounded like more than one person. Record one voice on its own.");
    let person = id ? this.find(id) : this.named(name);
    if (!person && !name) throw fail(400, "Say whose voice this is.");
    if (person && name && this.named(name, person)) throw fail(409, `There is already a voice called ${name}.`);
    person ??= this.create({ clips: 0, seconds: 0 });
    if (name) { person.name = name; delete person.byLoudness; }
    if (!person.known && !name) throw fail(400, "Say whose voice this is.");
    person.known = true;
    person.centroids.push(centre);
    person.weights.push(Math.min(each.length, MAX_WEIGHT));
    this.bound(person);
    person.clips += 1;
    person.seconds += seconds;
    person.lastHeard = this.now().toISOString();
    if (me !== undefined) this.setMe(person, me);
    // An unnamed voice that is plainly this person is them from now on.
    const folded = [];
    for (const other of this.people.filter((one) => !one.known)) {
      if (likeness(other, centre).score < JOIN) continue;
      folded.push(other.id);
      this.absorb(person, other);
    }
    this.save();
    return { person, folded };
  }

  absorb(into, from) {
    into.centroids.push(...from.centroids);
    into.weights.push(...from.weights);
    this.bound(into);
    into.clips += from.clips;
    into.seconds += from.seconds;
    into.firstHeard = [into.firstHeard, from.firstHeard].filter(Boolean).sort()[0] || null;
    into.lastHeard = [into.lastHeard, from.lastHeard].filter(Boolean).sort().at(-1) || null;
    if (from.me) this.setMe(into, true);
    this.people = this.people.filter((person) => person !== from);
  }

  // Name a voice, say it is the wearer's, or fold it into another. Returns the voice that is left and, when
  // lines already written down need their label changed, which voice id they carry now.
  update(id, { name, me, mergeInto } = {}) {
    const person = this.find(id);
    if (mergeInto !== undefined) {
      const into = this.find(mergeInto);
      if (into === person) throw fail(400, "A voice cannot be folded into itself.");
      this.absorb(into, person);
      if (name) this.rename(into, name);
      if (me !== undefined) this.setMe(into, me);
      this.save();
      return { person: into, relabel: id };
    }
    if (name !== undefined) {
      if (!name) throw fail(400, "A voice needs a name.");
      this.rename(person, name);
    }
    if (me !== undefined) {
      if (me && !person.known) throw fail(400, "Name the voice first.");
      this.setMe(person, me);
    }
    this.save();
    return { person, relabel: name !== undefined ? id : "" };
  }

  rename(person, name) {
    if (this.named(name, person)) throw fail(409, `There is already a voice called ${name}. Fold this one into it instead.`);
    person.name = name;
    person.known = true;
    delete person.byLoudness;
  }

  remove(id) {
    const person = this.find(id);
    this.people = this.people.filter((one) => one !== person);
    this.save();
  }
}

// --- which words were whose -------------------------------------------------------------------------------

// The speech in a recording cut into pieces of about `size` seconds, for a profile made of several voiceprints.
export function chunks(spans, size = 6) {
  const groups = [];
  let group = [];
  let room = size;
  for (let [from, to] of spans) {
    while (to - from > 0.01) {
      const take = Math.min(room, to - from);
      group.push([from, from + take]);
      from += take;
      room -= take;
      if (room <= 0.01) {
        groups.push(group);
        group = [];
        room = size;
      }
    }
  }
  const left = group.reduce((sum, [from, to]) => sum + to - from, 0);
  // A short tail is a poor voiceprint on its own, so it goes with the piece before it.
  if (left >= size / 2 || (left > 0 && !groups.length)) groups.push(group);
  else if (left > 0) groups.at(-1).push(...group);
  return groups;
}

// A long stretch of speech may be two people with no pause between them, so it is looked at a few seconds at
// a time. Returns [start, end] windows of at most `longest` seconds, of equal length within a stretch.
export function windows(spans, longest = 4) {
  return spans.flatMap(([from, to]) => {
    const count = Math.max(1, Math.ceil((to - from) / longest));
    const step = (to - from) / count;
    return Array.from({ length: count }, (_, i) => [from + i * step, i === count - 1 ? to : from + (i + 1) * step]);
  });
}

// The turns in a longer recording, each a list of [start, end] stretches to make one voiceprint from. People
// talk in short phrases with a breath between, too short each to know a voice by, so phrases less than `gap`
// apart are taken together up to `together` seconds of speech, and an unbroken stretch is cut at `longest`. A change of speaker inside a turn is not seen:
// it mostly leaves the turn without a name, which is the safe way for it to fail.
export function turnsIn(spans, { longest = 6, together = 4, gap = 0.6 } = {}) {
  const turns = [];
  let speech = 0;
  for (const span of windows(spans, longest)) {
    const length = span[1] - span[0];
    const last = turns.at(-1);
    if (last && span[0] - last.at(-1)[1] < gap && speech + length <= together) {
      last.push(span);
      speech += length;
    } else {
      turns.push([span]);
      speech = length;
    }
  }
  return turns;
}

// A 15-second piece can hold several people. `turns` are the turns found in it, each { start, end, who }
// with `who` null where nobody could be named; `segments` are the recogniser's own, each { start, end, text }
// and, where it gives them, `words` timed the same way. Each word takes the voice of the turn it falls in, and
// a run of words in one voice is one part. A segment without timed words is given a voice only when most of
// it lies in that voice's turns, and without any times at all the whole text is given one only if one voice
// did nearly all the talking.
// With `timed` each part also says where in the sound it lies (`start` and `end`, in seconds).
export function attribute(text, segments, turns, { timed: placed = false } = {}) {
  const timed = (item) => Number.isFinite(item?.start) && Number.isFinite(item?.end);
  const units = [];
  for (const segment of (segments || []).filter((one) => one.text && timed(one))) {
    const words = Array.isArray(segment.words) ? segment.words.filter((word) => word.text && timed(word)) : [];
    if (!words.length) {
      units.push({ ...segment, whole: true });
      continue;
    }
    for (const word of words) {
      // The recogniser's pieces of a word come one after another; a piece that starts with a space starts a word.
      const last = units.at(-1);
      if (last && !last.whole && last.segment === segment && !/^\s/.test(word.text)) {
        last.text += word.text;
        last.end = Math.max(last.end, word.end);
      } else units.push({ start: word.start, end: word.end, text: word.text, segment });
    }
  }
  if (!units.length) {
    const total = turns.reduce((sum, turn) => sum + turn.end - turn.start, 0);
    const by = new Map();
    for (const turn of turns) if (turn.who) by.set(turn.who.id, { who: turn.who, seconds: (by.get(turn.who.id)?.seconds || 0) + turn.end - turn.start });
    const most = [...by.values()].sort((a, b) => b.seconds - a.seconds)[0];
    return text ? [{ text, who: most && most.seconds >= 0.8 * total ? most.who : null, ...(placed ? { start: 0, end: Infinity } : {}) }] : [];
  }
  const parts = [];
  for (const unit of units) {
    // How much of it lies in each voice's turns ("" is the turns nobody could be named for).
    const by = new Map();
    let all = 0;
    for (const turn of turns) {
      const overlap = Math.min(unit.end, turn.end) - Math.max(unit.start, turn.start);
      if (overlap <= 0) continue;
      const key = turn.who?.id || "";
      by.set(key, { who: turn.who || null, seconds: (by.get(key)?.seconds || 0) + overlap });
      all += overlap;
    }
    let who = null;
    const most = [...by.values()].sort((a, b) => b.seconds - a.seconds)[0];
    if (most) who = !unit.whole || most.seconds >= 0.6 * all ? most.who : null;
    else if (!unit.whole) {
      // A word timed into a pause belongs with the turn nearest it.
      const middle = (unit.start + unit.end) / 2;
      const near = turns
        .map((turn) => ({ turn, away: Math.max(turn.start - middle, middle - turn.end) }))
        .sort((a, b) => a.away - b.away)[0];
      if (near && near.away < 1) who = near.turn.who || null;
    }
    const last = parts.at(-1);
    if (last && (last.who?.id || "") === (who?.id || "")) {
      last.text += unit.whole ? " " + unit.text : unit.text;
      last.end = Math.max(last.end, unit.end);
    } else parts.push({ text: unit.text, who, start: unit.start, end: unit.end });
  }
  return parts
    .map(({ start, end, ...part }) => ({ ...part, text: part.text.replace(/\s+/g, " ").trim(), ...(placed ? { start, end } : {}) }))
    .filter((part) => part.text);
}

// --- the models -------------------------------------------------------------------------------------------

// Starts the thread that holds the models. `ready` is false until they are loaded, and stays false when they
// are missing or will not load; the relay then works as it did before there were voices.
export function listener({ vad, speaker, threads = 2, log = console.log } = {}) {
  const ears = { ready: false, speech: async () => null, again: async () => null, prints: async () => null };
  if (!vad || !speaker || !fs.existsSync(vad) || !fs.existsSync(speaker)) {
    log("voices: off, the models are not installed (run relay/fetch-voice-models.sh)");
    return ears;
  }
  let worker;
  let starts = 0;
  let number = 0;
  const waiting = new Map();
  const drop = () => {
    for (const { resolve } of waiting.values()) resolve(null);
    waiting.clear();
  };
  const start = () => {
    starts += 1;
    try {
      worker = new Worker(new URL("./voices-worker.mjs", import.meta.url), { workerData: { vad, speaker, threads } });
    } catch (error) {
      log(`voices: off, could not start (${error.message})`);
      return;
    }
    worker.on("message", (message) => {
      if (message.started === true) {
        ears.ready = true;
        log(`voices: ready (${message.dim} numbers a voice, ${threads} threads, processor only)`);
      } else if (message.started === false) {
        log(`voices: off, the models did not load (${message.error})`);
      } else {
        const asked = waiting.get(message.id);
        waiting.delete(message.id);
        if (message.error) log(`voices: a recording could not be read (${message.error})`);
        asked?.resolve(message.error ? null : message);
      }
    });
    worker.on("error", (error) => log(`voices: stopped (${String(error.message).split("\n")[0]})`));
    worker.on("exit", () => {
      const was = ears.ready;
      ears.ready = false;
      drop();
      // Models that never loaded will not load on a second try; a thread that died at work gets a few more.
      if (was && starts < 4) setTimeout(start, 30000).unref();
    });
    worker.unref();
  };
  // Null when the thread is not there or takes too long: the caller then carries on without voices.
  const ask = (op, wav, groups) => {
    if (!ears.ready) return Promise.resolve(null);
    return new Promise((resolve) => {
      const id = (number += 1);
      const timer = setTimeout(() => {
        waiting.delete(id);
        resolve(null);
      }, 15000);
      waiting.set(id, { resolve: (value) => (clearTimeout(timer), resolve(value)) });
      worker.postMessage({ id, op, wav, groups });
    });
  };
  // Where somebody speaks in a 16 kHz mono WAV, as [[start, end], ...] in seconds.
  ears.speech = async (wav) => (await ask("speech", wav))?.spans ?? null;
  // The same at a second look, for a recording with none: under the rumble of a car or the wind there may be some.
  ears.again = async (wav) => (await ask("again", wav))?.spans ?? null;
  // One voiceprint for each group of stretches, or null for a group too short to make one from.
  ears.prints = async (wav, groups) => (groups.length ? (await ask("prints", wav, groups))?.prints ?? null : []);
  start();
  return ears;
}
