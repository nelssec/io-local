// What the relay has for the phone: cards, answer lines, reminders and timers. A thing goes with whichever reply the phone
// asks for next, and stays here until the phone has it: a phone that sleeps drops its connection, and then what was in
// that reply goes with the next one.
//
// A connection that closes before the reply is out is seen here. One that a proxy on the way still holds open for a phone
// that has gone is not, so Lens also says which things it has (?got=), and what it does not name is sent again. It may
// have been on its way all the same: Lens knows a thing by its id and takes it once.
import crypto from "node:crypto";

/** How many of a kind wait at most, the oldest let go first, and how long one is of use, in ms. */
export const KINDS = {
  // A card that comes later than this is about something the talk has left behind. The day's notes have it.
  card: { most: 5, age: 3 * 60000 },
  push: { most: 20, age: 3600000 },
  reminder: { most: 30, age: Infinity },
  timer: { most: 6, age: Infinity },
};
/** What was sent this long before a request, and is not among what the phone says it has, did not arrive. */
export const ON_ITS_WAY = 3000;

/** Whether nobody is there any more to write a reply to. */
export const gone = (response) => Boolean(response && (response.destroyed || response.writableEnded || response.socket?.destroyed));

export function handover({ now = Date.now } = {}) {
  const run = crypto.randomBytes(3).toString("hex");
  let count = 0;
  let waiting = [];
  // Sent to a phone that says what it has, and not named by it yet.
  const sent = new Map();

  const ofUse = (item) => now() - item.at < item.age;

  function put(items) {
    waiting = [...waiting, ...items].filter(ofUse).sort((a, b) => a.order - b.order);
    for (const [kind, { most }] of Object.entries(KINDS)) {
      const over = waiting.filter((item) => item.kind === kind).sort((a, b) => a.at - b.at).slice(0, -most);
      if (over.length) waiting = waiting.filter((item) => !over.includes(item));
    }
  }

  return {
    /**
     * `at` is what its age counts from. `alone`: it goes also with a reply outside all-day listening. `first`: before
     * the others of its kind.
     */
    add(kind, value, { at = now(), age = KINDS[kind].age, alone = kind === "card", first = false } = {}) {
      count += 1;
      put([{ id: run + count.toString(36), order: first ? -1 : count, kind, value, at, age, alone }]);
    },

    /** The ids a phone says it has, or null from one that says nothing of the kind. */
    heard(got, grace = ON_ITS_WAY) {
      if (!got) return;
      for (const id of got) sent.delete(id);
      const lost = [...sent.values()].filter((item) => now() - item.sent >= grace);
      for (const item of lost) sent.delete(item.id);
      if (lost.length) put(lost);
    },

    /**
     * What goes with this reply: one card (unless `cards` is false) and, while listening all day, everything else. Nothing when nobody is there to
     * have it. What does not get out comes back here, and `lost` is called.
     */
    take(response, { listening = false, says = false, cards = true, lost = () => {} } = {}) {
      if (gone(response)) return [];
      waiting = waiting.filter(ofUse);
      const card = cards && waiting.find((item) => item.kind === "card");
      const items = [...(card ? [card] : []), ...["push", "reminder", "timer"].flatMap((kind) => waiting.filter((item) => item.kind === kind && (listening || item.alone)))];
      waiting = waiting.filter((item) => !items.includes(item));
      if (says) for (const item of items) sent.set(item.id, { ...item, sent: now() });
      response?.once("close", () => {
        if (response.writableFinished) return;
        // Named or put back meanwhile, it is not here twice.
        const back = says ? items.filter((item) => sent.delete(item.id)) : items;
        if (back.length) put(back);
        lost();
      });
      return items;
    },
    get waiting() { return waiting.length; },
  };
}
