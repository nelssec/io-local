// Work for a language model that waits its turn. Nothing the glasses heard is dropped because the model is busy, slow
// or away: each kind of work is one line, done one at a time in the order it came, and what fails for now is tried
// again. It is also written to a small file, so what waits is still there after a restart of the relay.
//
// The transcript never waits here. It is kept before any of this, so what a full or an old queue lets go of is a card,
// not the words.
import fs from "node:fs";
import crypto from "node:crypto";

/** How long to wait before trying again, after the first failure, the second and so on; then as after the last. */
export const PAUSES = [2000, 5000, 15000, 30000, 60000];
/** After this many failures another entry is tried instead: if that one can be done, the first never will be. */
export const STUCK = 5;

/**
 * `kinds` is { name: { run, most, age, merge } }:
 *   run(data)     does it. What it returns is what whoever waits for it gets
 *   most          entries that may wait. One more, and the oldest waiting is let go
 *   age           milliseconds after which an entry is not worth doing any more
 *   merge(a, b)   optional: the data of both in one, or null. Only for one that is waiting behind another, or behind a failure
 * `hopeless(error)` says that trying again is no use. `file` may be "" for none.
 */
export function workQueue({ file = "", kinds, hopeless = () => false, log = console.log, now = Date.now, pauses = PAUSES }) {
  const lines = Object.fromEntries(Object.keys(kinds).map((kind) => [kind, { entries: [], busy: null, timer: null, failing: 0 }]));
  // Not given to the queue yet, but to be done should the relay stop now: { kind: data }.
  const drafts = {};
  let stopped = false;

  function keep() {
    if (!file) return;
    const entries = Object.entries(lines).flatMap(([kind, line]) => line.entries.map(({ id, at, data }) => ({ id, kind, at, data })));
    for (const [kind, draft] of Object.entries(drafts)) if (draft) entries.push({ id: "", kind, ...draft });
    try {
      // With nothing waiting there is no file, and so no words in one.
      if (!entries.length) return fs.rmSync(file, { force: true });
      fs.writeFileSync(file + ".tmp", JSON.stringify(entries), { mode: 0o600 });
      fs.renameSync(file + ".tmp", file);
    } catch (error) {
      log(`queue: could not be written (${error.code || "error"})`);
    }
  }

  function settle(kind, entry, made) {
    const { entries } = lines[kind];
    const index = entries.indexOf(entry);
    if (index >= 0) entries.splice(index, 1);
    for (const resolve of entry.waiting) resolve(made);
    entry.waiting = [];
  }

  function letGo(kind, entry, why) {
    settle(kind, entry, null);
    // How long it waited and why it went, never what it was.
    log(`queue ${kind}: let one go after ${Math.round((now() - entry.at) / 1000)}s, ${why}; ${lines[kind].entries.length} waiting`);
  }

  function next(kind) {
    const line = lines[kind];
    if (line.busy || line.timer || stopped) return;
    const old = line.entries.filter((entry) => now() - entry.at > kinds[kind].age);
    for (const entry of old) letGo(kind, entry, "too old to be of use");
    if (old.length) keep();
    const first = line.entries[0];
    if (!first) return;
    const entry = first.tries >= STUCK ? line.entries.reduce((least, one) => (one.tries < least.tries ? one : least)) : first;
    line.busy = entry;
    (async () => {
      let pause = 0;
      try {
        const made = await kinds[kind].run(entry.data);
        settle(kind, entry, made);
        if (line.failing) log(`queue ${kind}: works again, ${line.entries.length} waiting`);
        line.failing = 0;
        if (entry !== first && line.entries.includes(first)) letGo(kind, first, `failed ${first.tries} times where another did not`);
      } catch (error) {
        entry.tries += 1;
        line.failing += 1;
        const what = String(error?.kind || error?.status || error?.name || "error");
        if (hopeless(error)) letGo(kind, entry, `no use trying again (${what})`);
        else if (!line.entries.includes(entry)) pause = 0;
        else {
          pause = pauses[Math.min(line.failing, pauses.length) - 1];
          log(`queue ${kind}: failed (${what}), again in ${pause / 1000}s, ${line.entries.length} waiting`);
        }
      }
      line.busy = null;
      keep();
      if (pause) {
        line.timer = setTimeout(() => {
          line.timer = null;
          next(kind);
        }, pause);
        line.timer.unref?.();
      } else next(kind);
    })();
  }

  function put(kind, data, at) {
    const line = lines[kind];
    const last = line.entries[line.entries.length - 1];
    const both = last && last !== line.busy && kinds[kind].merge ? kinds[kind].merge(last.data, data) : null;
    if (both) {
      // Whoever waited for the older one has nothing more to wait for: what comes of both goes with the newer.
      for (const resolve of last.waiting) resolve(null);
      last.waiting = [];
      last.data = both;
      return last;
    }
    const entry = { id: crypto.randomBytes(4).toString("hex"), at, tries: 0, data, waiting: [] };
    line.entries.push(entry);
    while (line.entries.length > kinds[kind].most) {
      const oldest = line.entries.find((one) => one !== line.busy);
      letGo(kind, oldest, `more than ${kinds[kind].most} waiting`);
      if (oldest === entry) break;
    }
    return entry;
  }

  // What waited when the relay stopped, in the order it came.
  if (file) {
    try {
      const left = JSON.parse(fs.readFileSync(file, "utf8"));
      const known = (Array.isArray(left) ? left : []).filter((one) => kinds[one?.kind] && Number.isFinite(one.at) && one.data && typeof one.data === "object");
      for (const { kind, at, data } of known) put(kind, data, at);
      if (known.length) log(`queue: ${known.length} left from before the restart`);
      keep();
    } catch (error) {
      if (error.code !== "ENOENT") log("queue: the file could not be read, and is begun again");
    }
  }

  return {
    /** Puts something in line. Gives what comes of it, or null when it was let go or joined to a later one. Never rejects. */
    add(kind, data) {
      return new Promise((resolve) => {
        put(kind, data, now()).waiting.push(resolve);
        keep();
        next(kind);
      });
    },
    /** What is still being gathered for `kind`, so that a restart does not lose it either. Null when there is none. */
    draft(kind, data) {
      drafts[kind] = data ? { at: now(), data } : null;
      keep();
    },
    /** Takes out what `matches(data, kind)`, for a record that was deleted. What is being done is finished. */
    forget(matches) {
      let gone = 0;
      for (const [kind, line] of Object.entries(lines)) {
        for (const entry of line.entries.filter((one) => one !== line.busy && matches(one.data, kind))) {
          settle(kind, entry, null);
          gone += 1;
        }
      }
      if (gone) keep();
      return gone;
    },
    /** Begins what was left from before. Called once everything `run` needs is there. */
    start() {
      for (const kind of Object.keys(lines)) next(kind);
    },
    stop() {
      stopped = true;
      for (const line of Object.values(lines)) clearTimeout(line.timer);
    },
    waiting: (kind) => lines[kind].entries.length,
    /** Whether the last try of this kind failed for now. */
    failing: (kind) => lines[kind].failing > 0,
  };
}
