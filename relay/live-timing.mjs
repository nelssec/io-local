// Live translation: where the time between the end of a sentence and its translation goes. Kept apart from the relay
// so it can be tested by itself. Only numbers are kept here: never what was said.

// The stages of one sentence, in milliseconds:
//   waited      from the end of speech until the phone took the sentence for finished (the phone says: ?waited=)
//   heard       from the sentence's arrival here to its words, any wait for the speech server included
//   translated  the language model's part
//   shown       from the translation's arrival on the phone until the glasses had it. Known only afterwards, so the
//               phone says it of the sentence before (?shown=)
export const STAGES = ["waited", "heard", "translated", "shown"];

/** Milliseconds as the phone gives them, or null for anything that is not a believable number of them. */
export function msOf(value) {
  return /^\d{1,5}$/.test(value ?? "") && Number(value) <= 60000 ? Number(value) : null;
}

/** The value that `share` of them are at or under. */
function at(sorted, share) {
  return sorted[Math.max(0, Math.ceil(sorted.length * share) - 1)];
}

/** The last `most` sentences, a list for each stage. */
export function liveTiming(most = 50) {
  const kept = Object.fromEntries(STAGES.map((stage) => [stage, []]));
  return {
    add(took) {
      for (const stage of STAGES) {
        if (!Number.isFinite(took[stage])) continue;
        kept[stage].push(Math.round(took[stage]));
        if (kept[stage].length > most) kept[stage].shift();
      }
    },
    /** { heard: { count, median, p90 }, ... } of the stages there are numbers for, or null with none at all. */
    summary() {
      const made = {};
      for (const stage of STAGES) {
        const sorted = [...kept[stage]].sort((a, b) => a - b);
        if (sorted.length) made[stage] = { count: sorted.length, median: at(sorted, 0.5), p90: at(sorted, 0.9) };
      }
      return Object.keys(made).length ? made : null;
    },
  };
}

/** One sentence's stages for the log. */
export function timingWords(took) {
  const words = STAGES.filter((stage) => Number.isFinite(took[stage]))
    .map((stage) => `${stage}${stage === "shown" ? "(one before)" : ""}=${Math.round(took[stage])}ms`);
  return words.length ? " | " + words.join(" ") : "";
}
