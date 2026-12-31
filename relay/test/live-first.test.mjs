import assert from "node:assert/strict";
import { test } from "node:test";
import { heardFirst } from "../live-first.mjs";

const url = (query) => new URL("http://relay/api/translate?" + query);
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

test("the words first only for a phone that asks, and a failure reaches whoever comes for the rest", async () => {
  const first = heardFirst({ grace: 5, patience: 60 });
  const route = (work) => first.route(work);
  const plain = route(async (_request, _match, _url, tell) => { tell("so"); await pause(30); return { heard: "so", english: "thus" }; });
  assert.deepEqual(await plain(null, null, url("from=de")), { heard: "so", english: "thus" });
  const early = await plain(null, null, url("from=de&early=1"));
  assert.deepEqual([early.heard, early.english], ["so", ""]);
  assert.deepEqual(await first.rest(early.pending), { heard: "so", english: "thus" });
  // It goes wrong before the words, and after them.
  await assert.rejects(route(async () => { throw new Error("deaf"); })(null, null, url("early=1")), /deaf/);
  const fails = await route(async (_request, _match, _url, tell) => { tell("so"); await pause(20); throw new Error("no model"); })(null, null, url("early=1"));
  await pause(40);
  await assert.rejects(first.rest(fails.pending), /no model/);
  // Never answered.
  const hangs = await route(async (_request, _match, _url, tell) => { tell("so"); await pause(500); return {}; })(null, null, url("early=1"));
  await assert.rejects(first.rest(hangs.pending), { status: 504 });
  await assert.rejects(first.rest("000000000000"), { status: 404 });
});
