// Live translation: the words of a sentence given out before their translation is there. Kept apart from the relay so
// it can be tested by itself. A sentence waits here in memory, for two minutes at most.
import crypto from "node:crypto";

/**
 * Answers a request twice over when it was asked with ?early=1: first { heard, pending } as soon as the words are
 * known, then the whole answer to whoever asks for `pending` (`rest`). `handler` is given a function to tell the words
 * with. When the whole answer is there within `grace` ms of the words it is given at once. Without ?early=1, as an
 * older Lens asks, there is the one answer and nothing else is different.
 */
export function heardFirst({ grace = 20, keep = 120000, patience = 28000, problem = (status, text) => Object.assign(new Error(text), { status }) } = {}) {
  const waiting = new Map();
  return {
    route: (handler) => async (request, match, url) => {
      if (url.searchParams.get("early") !== "1") return handler(request, match, url, () => {});
      let told;
      const words = new Promise((resolve) => { told = resolve; });
      const tell = (heard) => { setTimeout(() => told(heard), grace); };
      const whole = handler(request, match, url, tell).then((reply) => (tell.took ? { ...reply, ms: tell.took } : reply));
      // Whoever comes for it hears of a failure; until then it is nobody's.
      whole.catch(() => {});
      const first = await Promise.race([whole.then((reply) => ({ reply })), words.then((heard) => ({ heard }))]);
      if (first.reply) return first.reply;
      for (const [id, one] of waiting) if (Date.now() - one.at > keep) waiting.delete(id);
      const id = crypto.randomBytes(6).toString("hex");
      waiting.set(id, { whole, at: Date.now() });
      return { heard: first.heard, english: "", pending: id };
    },
    rest: async (id) => {
      const one = waiting.get(id);
      if (!one) throw problem(404, "Nothing is waiting under that number.");
      waiting.delete(id);
      let alarm;
      const late = new Promise((_, reject) => { alarm = setTimeout(() => reject(problem(504, "The translation took too long.")), patience); });
      try {
        return await Promise.race([one.whole, late]);
      } finally {
        clearTimeout(alarm);
      }
    },
  };
}
