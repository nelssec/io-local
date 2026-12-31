// Television, radio, podcasts and songs in the day's transcript. The rule is ../shared/prompts/media.mjs, the same one
// Lens uses without a relay; here is what the relay does with it. A line taken for media is kept and marked (`media`), and
// whatever makes something of the transcript reads it through `lives`, which leaves the marked lines out.
//
// The wearer can say that a stretch was real, or that it was not. That is kept with the lines (`mediaBy: "you"`) and never
// overruled, and what it teaches is in media.json in the data folder: weights and voice ids, no words and no voiceprints.
import fs from "node:fs";
import path from "node:path";
import "../shared/prompts/media.mjs";
import { loudest } from "./loudness.mjs";
import { ownVerdict } from "./own.mjs";

const rule = globalThis.GlassesMedia;
export const { MEDIA, asksMedia, cues, judge, learn, noted } = rule;

/** The lines that are the wearer's life: all but those marked. */
export const lives = (segments) => (segments.some((line) => line.media) ? segments.filter((line) => !line.media) : segments);

/** Part of the stamp a day's write-up is made from, so that it is made again when the marks change. "" with none. */
export function mediaStamp(segments) {
  const marked = segments.map((line, index) => (line.media ? index + 1 : 0)).filter(Boolean);
  return marked.length ? `:m${marked.length}.${marked.reduce((sum, index) => sum + index, 0)}` : "";
}

// What Lens says it made out of the sound (`SoundScene`), as "speech.under.song", each a whole number out of 100.
function scene(text) {
  const found = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(String(text ?? ""));
  const [speech, under, song] = found ? found.slice(1).map((part) => Number(part) / 100) : [];
  return found && Math.max(speech, under, song) <= 1 ? { under, song } : {};
}

/** What is kept of a sound beside its words, for the rule. Null when Lens has this switched off (?media=0). */
export function heardOf(query, wav, seconds) {
  if (query.get("media") === "0") return null;
  const loud = loudest(wav);
  const s = seconds ?? Math.max(0, (wav.length - 44) / 32000);
  return { s: Math.round(s * 10) / 10, ...(Number.isFinite(loud) ? { db: Math.round(loud) } : {}), ...scene(query.get("sound")) };
}

/** The same for each part of a longer piece, which is as long as its share of the words. */
export function sharedOut(sound, parts) {
  const all = parts.reduce((sum, part) => sum + part.text.length, 0) || 1;
  return parts.map((part) => (sound ? { sound: { ...sound, s: Math.round((sound.s * part.text.length / all) * 10) / 10 } } : {}));
}

/**
 * `person(id)` gives the voice of that id, `list`, `load` and `save` are the relay's records, `gap` is how long a silence
 * ends a conversation, `worth` how many characters of one are worth writing up.
 */
export function mediaDesk({ file, person, list, load, save, newId, gap, worth, log = console.log }) {
  let learnt = {};
  try {
    learnt = JSON.parse(fs.readFileSync(file, "utf8")) || {};
  } catch {}
  const verdicts = new Map();
  // Music and laughter that no words came with: not in the transcript, and still a sign. Kept for an hour, in memory.
  const wordless = new Map();
  let loose = [];
  const when = (line) => Date.parse(line.at) || 0;

  function who(line) {
    const voice = line.voice && person(line.voice);
    if (voice?.known) return voice.me ? "wearer" : "named";
    const verdict = ownVerdict(line.ownOf ? { frames: line.ownOf, own: line.own * line.ownOf } : null);
    return verdict !== "unsure" ? verdict : line.voice ? "other" : "";
  }

  const asLine = (line) => ({
    at: when(line), s: line.sound?.s || (line.ownOf ? line.ownOf * 0.02 : String(line.text || "").length / 15), who: who(line), voice: line.voice || "",
    db: line.sound?.db, song: rule.sung(line.text) ? 1 : line.sound?.song,
    under: rule.noted(line.text) ? 1 : line.sound?.under,
    cues: cues(line.text), marked: line.media === true, set: line.mediaBy ? (line.media ? "media" : "real") : undefined,
  });

  // The lines of the hour that ends at `at`, or at the newest.
  function hourOf(segments, at = Infinity) {
    const until = segments.filter((line) => line.text && when(line) <= at);
    const last = until.length ? when(until[until.length - 1]) : 0;
    return until.filter((line) => last - when(line) <= MEDIA.hour);
  }

  /** Judges the newest line, or those up to `at`, and marks the lines it is about. One line in the log when the verdict changes. */
  function weigh(id, segments, at) {
    const lines = hourOf(wordless.has(id) ? [...wordless.get(id), ...segments].sort((a, b) => when(a) - when(b)) : segments, at);
    const made = judge(lines.map(asLine), learnt);
    for (const index of made.mark) lines[index].media = true;
    for (const index of made.clear) delete lines[index].media;
    if ((verdicts.get(id) || "real") !== made.verdict) log(rule.said(made, lines.length));
    verdicts.set(id, made.verdict);
    return made.line;
  }

  function teach(segments, chosen, set) {
    const lines = hourOf(segments, when(chosen[chosen.length - 1]));
    learnt = learn(learnt, lines.map(asLine), chosen.map((line) => lines.indexOf(line)).filter((index) => index >= 0), set);
    fs.writeFileSync(file, JSON.stringify(learnt), { mode: 0o600 });
  }

  // Sets the lines of one record between two times, and returns those that were set.
  function settle(record, from, to, media) {
    const inside = record.segments.filter((line) => when(line) >= from && when(line) <= to);
    const others = media ? inside.filter((line) => who(line) !== "wearer") : inside;
    const chosen = others.length ? others : inside;
    return { chosen, apply: () => chosen.forEach((line) => Object.assign(line, { media, mediaBy: "you" })) };
  }

  return {
    /** For a line about to be saved in `meeting`: whether it is media. */
    weigh: (meeting, at) => weigh(meeting.id, meeting.segments, at),
    /** A sound of music, laughter or applause with nothing said in it, { at, sound }, in the record `id` or in none. */
    wordless(id, line) {
      wordless.set(id, [...(wordless.get(id) || []), { ...line, text: "[music]" }].filter((one) => when(line) - when(one) <= MEDIA.hour));
      if (wordless.size > 4) wordless.delete(wordless.keys().next().value);
    },
    /** The same with no day being kept: nothing is kept here either but the last hour's lines, in memory. */
    weighLoose(line) {
      loose = [...loose, line].filter((one) => when(line) - when(one) <= MEDIA.hour);
      return weigh("", loose);
    },

    /**
     * The wearer says that what was heard from `from` to `to` was real, or was not. The day's session and the write-ups cut
     * from it hold the same lines, so both are set; a write-up is made again, and a real stretch that never got one gets it.
     */
    correct(id, { from, to, media } = {}) {
      const [first, last] = [Date.parse(from), Date.parse(to ?? from)];
      if (typeof media !== "boolean" || !Number.isFinite(first) || !(last >= first)) throw Object.assign(new Error("Say from when to when, and whether it was media."), { status: 400 });
      const asked = load(id);
      let source = asked;
      if (asked.heardBy) {
        try {
          source = load(asked.heardBy);
        } catch {}
      } else if (asked.kind !== "ambient") throw Object.assign(new Error("A meeting you recorded is kept whole."), { status: 409 });
      const { chosen, apply } = settle(source, first, last, media);
      if (!chosen.length) throw Object.assign(new Error("Nothing was heard then."), { status: 404 });
      teach(source.segments, chosen, media ? "media" : "real");
      apply();
      save(source);
      verdicts.delete(source.id);

      const day = 86400000;
      const cut = list().filter((row) => row.kind !== "ambient" && row.id !== source.id && Math.abs(Date.parse(row.started) - first) < day)
        .map((row) => load(row.id)).filter((record) => record.heardBy === source.id && record.segments.some((line) => when(line) >= first && when(line) <= last));
      for (const record of cut) {
        settle(record, first, last, media).apply();
        record.stale = true;
        save(record);
      }
      // Passed over when the conversations were written up, because it was taken for media: it is written up now.
      if (!media && !cut.length && source.kind === "ambient" && source.writtenTo && last <= Date.parse(source.writtenTo)) {
        const all = source.segments;
        let [start, end] = [all.indexOf(chosen[0]), all.indexOf(chosen[chosen.length - 1])];
        while (start > 0 && when(all[start]) - when(all[start - 1]) < gap) start -= 1;
        while (end + 1 < all.length && when(all[end + 1]) - when(all[end]) < gap) end += 1;
        const block = all.slice(start, end + 1);
        if (lives(block).reduce((sum, line) => sum + line.text.length, 0) >= worth) {
          save({ id: newId(block[0].at), title: "Conversation", started: block[0].at, ended: block[block.length - 1].at, segments: block, notes: [], summary: "", heardBy: source.id, stale: true });
        }
      }
      log(`media: the wearer says ${chosen.length} lines were ${media ? "media" : "real"}`);
      return load(id);
    },
  };
}
