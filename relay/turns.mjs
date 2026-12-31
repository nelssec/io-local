// What is said close together goes to the cards together. Every sentence is in the transcript the moment it is understood;
// here the sentences of one conversation are gathered into a turn, and the model is asked about the turn once, with the
// lines before it. A turn ends when nobody has spoken for a while, and at the latest after `longest`, so that a long talk is
// looked at as it goes. A question ends sooner: whoever asked it is waiting.
//
// A sentence comes here when it is over and has been listened to, so a pause is only seen by nothing arriving. Lens cuts
// talk without pauses into pieces of 4 to 10 seconds, and that is why `quiet` is longer than the pause it stands for.

export const TURN = {
  quiet: 6000,       // ms with nothing heard after a sentence, for the turn to be over
  asked: 2500,       // the same after a question,
  answer: 8000,      // and ms after which a question goes, though the talk goes on
  gap: 3000,         // ms of silence between two sentences that makes them two turns, whenever they arrive
  longest: 20000,    // ms from the first sentence of a turn until it goes, whatever is being said
  lines: 8,          // sentences in a turn at most,
  chars: 1200,       // and characters
};

/** How far back the lines before a turn go, and how long a silence makes a new conversation of what follows. */
export const CONTEXT_LINES = 40;
export const CONTEXT_GAP = 600000;

const isQuestion = (text) => /\?["')\s]*$/.test(text);

/**
 * `close(turn)` is given each turn as it ends, { key, lines, why }, and returns a promise of what comes of it. `changed(turn)`
 * is told of the turn being gathered each time a sentence joins it, and gets null when it is gone.
 */
export function turnDesk({ close, changed = () => {}, rules = TURN, clock = { now: () => performance.now(), set: setTimeout, clear: clearTimeout } }) {
  let turn = null;
  // Sentences that have arrived and are still being listened to: while there are any, it is not quiet.
  let coming = 0;

  function over() {
    const was = turn;
    turn = null;
    for (const timer of [was.quiet, was.longest, was.answer]) clock.clear(timer);
    changed(null);
    return was;
  }

  function end(why) {
    if (!turn) return;
    const { key, lines, settle } = over();
    settle(close({ key, lines, why }));
  }

  const pause = () => (isQuestion(turn.lines[turn.lines.length - 1].text) ? Math.min(rules.asked, rules.quiet) : rules.quiet);

  function wait() {
    if (!turn) return;
    clock.clear(turn.quiet);
    if (coming) return;
    turn.quiet = clock.set(() => end("quiet"), pause());
    turn.quietAt = clock.now() + pause();
  }

  return {
    /** A sentence has begun to arrive. Call what this returns once it has been listened to, whatever came of it. */
    coming() {
      coming += 1;
      if (turn) clock.clear(turn.quiet);
      let told = false;
      return () => {
        if (told) return;
        told = true;
        coming -= 1;
        wait();
      };
    },

    /**
     * A sentence of the conversation `key`, `seconds` long, that was over at `ended` (on the desk's clock). Gives a promise
     * of what comes of its turn, the same one to every sentence of it. Null for a turn that was dropped.
     */
    add(line, { key = "", seconds = 0, ended = clock.now() } = {}) {
      if (turn && (turn.key !== key || ended - seconds * 1000 - turn.ended >= rules.gap)) end("a pause");
      if (!turn) {
        turn = { key, lines: [], ended, quiet: null, quietAt: 0, longest: null, answer: null, latest: clock.now() + rules.longest };
        const mine = turn;
        mine.made = new Promise((resolve) => { mine.settle = resolve; });
        if (rules.quiet) mine.longest = clock.set(() => { if (turn === mine) end("long"); }, rules.longest);
      }
      const { made } = turn;
      // In the order they were said, should two have passed each other on the way.
      const at = turn.lines.findIndex((other) => other.at > line.at);
      turn.lines.splice(at < 0 ? turn.lines.length : at, 0, line);
      turn.ended = Math.max(turn.ended, ended);
      if (!rules.quiet) end("each by itself");
      else if (turn.lines.length >= rules.lines || turn.lines.reduce((sum, one) => sum + one.text.length, 0) >= rules.chars) end("full");
      else {
        const mine = turn;
        if (isQuestion(line.text) && !mine.answer) {
          mine.answer = clock.set(() => { if (turn === mine) end("a question"); }, rules.answer);
          mine.latest = Math.min(mine.latest, clock.now() + rules.answer);
        }
        changed(turn);
        wait();
      }
      return made;
    },

    /** Ends the turn now, for what must not be mixed up with it: a question to the assistant. */
    end,
    /** Forgets the turn being gathered, with nothing made of it: listening was paused, or, with `key`, the record of that conversation was deleted. */
    drop(key = turn?.key) {
      if (turn && turn.key === key) over().settle(null);
    },
    /** In how many ms the turn that gives `made` ends if nobody says anything more. 0 when it has ended. */
    endsIn(made) {
      if (!turn || turn.made !== made) return 0;
      const quiet = coming ? clock.now() + pause() : turn.quietAt;
      return Math.max(1, Math.ceil(Math.min(quiet, turn.latest) - clock.now()));
    },
    get open() { return turn ? turn.lines.length : 0; },
  };
}

/** The lines the next one follows: the last of `segments`, back to the last long silence. For after a restart. */
export function linesBefore(segments, now = Date.now()) {
  const lines = [];
  let until = now;
  for (let i = segments.length - 1; i >= 0 && lines.length < CONTEXT_LINES - 1; i -= 1) {
    const at = Date.parse(segments[i].at) || 0;
    if (until - at > CONTEXT_GAP) break;
    until = at;
    lines.unshift(segments[i]);
  }
  return lines;
}

/** Puts a line where it belongs by the time it was said, and keeps the last of them all. */
export function inOrder(lines, line) {
  const at = lines.findIndex((other) => other.at > line.at);
  return (at < 0 ? [...lines, line] : [...lines.slice(0, at), line, ...lines.slice(at)]).slice(-CONTEXT_LINES);
}

/** The most a request about several turns holds, when they had to wait for each other. */
const TOGETHER = { lines: 12, chars: 2000 };

/** Two turns that wait behind one another as one: { meeting, lines, fresh }, `fresh` being the ids of the lines that are new. Null when that is too much. */
export function together(a, b) {
  if (a.meeting !== b.meeting) return null;
  const known = new Set(b.lines.map((line) => line.id));
  const lines = [...a.lines.filter((line) => !known.has(line.id)), ...b.lines];
  const fresh = [...new Set([...a.fresh, ...b.fresh])];
  const chars = lines.filter((line) => fresh.includes(line.id)).reduce((sum, line) => sum + line.text.length, 0);
  return fresh.length > TOGETHER.lines || chars > TOGETHER.chars ? null : { ...b, lines: lines.slice(-(CONTEXT_LINES + TOGETHER.lines)), fresh };
}
