import assert from "node:assert/strict";
import { test } from "node:test";
import { liveTiming, msOf, timingWords } from "../live-timing.mjs";

test("the middle and the slow end of the last fifty sentences", () => {
  const timing = liveTiming(50);
  assert.equal(timing.summary(), null);
  // The first ten are long gone by the end.
  for (let i = 0; i < 10; i += 1) timing.add({ heard: 9999 });
  for (let i = 1; i <= 50; i += 1) timing.add({ heard: i * 10, waited: null, shown: i > 48 ? i : undefined });
  assert.deepEqual(timing.summary(), { heard: { count: 50, median: 250, p90: 450 }, shown: { count: 2, median: 49, p90: 50 } });
});

test("a number from the phone is taken only when it can be one", () => {
  assert.deepEqual(["640", "0", "60000", "60001", "-5", "1.5", "a word", "", null, undefined].map(msOf), [640, 0, 60000, null, null, null, null, null, null, null]);
  assert.equal(timingWords({ waited: 640, heard: 410.4, translated: null }), " | waited=640ms heard=410ms");
  assert.equal(timingWords({}), "");
});
