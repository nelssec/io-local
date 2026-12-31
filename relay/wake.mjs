// "Hey Claude, ..." said out loud during all-day listening. The rules are shared with the phone: they are in
// ../shared/prompts/rules.mjs.
import { rules } from "./shared.mjs";

export const { DEFAULT_PHRASE, apart, checkPhrase, firstPhrase, onlyCalled, soundOf, syllables } = rules;

// Returns the question to answer ("" if none) and what is left waiting for the next piece.
export const wake = (text, waiting = null, now = Date.now(), phrase = DEFAULT_PHRASE) => rules.wake(text, waiting, now, phrase);

const GREETING = /^(?:hey|hay|hi|ok|okay)$/i;

// The first second or two of a sentence that is still being said: does it begin with the wake phrase? `called` lets the
// glasses show that they listen before the sentence is over; the question itself is still found in the whole sentence.
// Stricter than `wake`: the phrase has to be at the start (one word may come before it), and to be over: another word
// follows it, or the speaker has paused (`rested`). Cut off in the middle, "Hey Claudia" reads "Hey Claude".
// `more`: it may still turn out to be the phrase, so a little more of the sentence is worth a look.
export function opening(text, phrase = DEFAULT_PHRASE, rested = false) {
  const words = String(text || "").trim().split(/\s+/).filter(Boolean);
  const size = phrase.split(" ").length;
  const hit = (some) => {
    const { question, waiting } = wake(some.join(" "), null, 0, phrase);
    return Boolean(question || waiting);
  };
  let end = 0;
  for (let count = 1; count <= Math.min(words.length, size + 1) && !end; count += 1) if (hit(words.slice(0, count))) end = count;
  if (end) return { called: rested || words.length > end, more: !rested && words.length === end };
  const first = (words[0] || "").replace(/[^\p{L}]+/gu, "");
  const begins = GREETING.test(first) || first.toLowerCase() === phrase.split(" ")[0].toLowerCase();
  return { called: false, more: begins && words.length <= size };
}
