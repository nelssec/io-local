import assert from "node:assert/strict";
import { test } from "node:test";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { STUCK, workQueue } from "../work-queue.mjs";

// What waits for the model: in order, kept over a restart, tried again, and bounded.

const folder = fs.mkdtempSync(path.join(os.tmpdir(), "glasses-queue-test-"));
let files = 0;
const newFile = () => path.join(folder, `${(files += 1)}.json`);
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
async function until(ready) {
  for (let i = 0; i < 400 && !ready(); i += 1) await wait(5);
  assert.ok(ready(), "it did not come to that");
}
const quick = { pauses: [5, 5, 10], log: () => {} };
const refused = () => Object.assign(new Error("busy"), { status: 429 });

test("work is done one at a time in the order it came, and each gets what came of it", async () => {
  const order = [];
  let running = 0;
  const queue = workQueue({ ...quick, kinds: { cards: { most: 10, age: 60000, run: async ({ n }) => {
    assert.equal((running += 1), 1);
    await wait(n === 1 ? 20 : 1);
    order.push(n);
    running -= 1;
    return n * 2;
  } } } });
  assert.deepEqual(await Promise.all([1, 2, 3, 4].map((n) => queue.add("cards", { n }))), [2, 4, 6, 8]);
  assert.deepEqual(order, [1, 2, 3, 4]);
});

test("a rate limit, a timeout and a failure hold the line up and lose nothing, and one kind does not wait for another", async () => {
  const order = [];
  let left = 4;
  const said = [];
  const queue = workQueue({ ...quick, log: (line) => said.push(line), kinds: {
    cards: { most: 10, age: 60000, run: async ({ n }) => { if ((left -= 1) >= 0) throw refused(); order.push(n); } },
    notes: { most: 10, age: 60000, run: async () => { order.push("note"); } },
  } });
  const all = [1, 2, 3].map((n) => queue.add("cards", { n }));
  await queue.add("notes", { text: "private words" });
  assert.deepEqual(order, ["note"]);
  assert.equal(queue.failing("cards"), true);
  await Promise.all(all);
  assert.deepEqual(order, ["note", 1, 2, 3]);
  assert.equal(queue.failing("cards"), false);
  assert.ok(said.some((line) => /cards: failed \(429\)/.test(line)) && said.some((line) => /works again/.test(line)));
  assert.doesNotMatch(said.join(), /private words/);
});

test("what will never work is let go at once, and what never works does not hold up what does", async () => {
  const done = [];
  const queue = workQueue({ ...quick, hopeless: (error) => error.status === 400, kinds: { cards: { most: 10, age: 60000, run: async ({ n }) => {
    if (n === 1) throw Object.assign(new Error("no"), { status: 400 });
    if (n === 2) throw refused();
    done.push(n);
    return n;
  } } } });
  assert.deepEqual(await Promise.all([1, 2, 3, 4].map((n) => queue.add("cards", { n }))), [null, null, 3, 4]);
  assert.deepEqual(done, [3, 4]);
  assert.ok(STUCK >= 3);
});

test("what waits is in a file for its owner alone, is done after a restart in its order, and the file goes when nothing waits", async () => {
  const file = newFile();
  const never = workQueue({ ...quick, file, kinds: { cards: { most: 10, age: 60000, run: () => new Promise(() => {}) } } });
  for (const n of [1, 2, 3]) never.add("cards", { n });
  never.draft("cards", { n: 4 });
  never.stop();
  assert.equal(fs.statSync(file).mode & 0o777, 0o600);
  const done = [];
  const kinds = { cards: { most: 10, age: 60000, run: async ({ n }) => { done.push(n); } } };
  const queue = workQueue({ ...quick, file, kinds });
  await wait(20);
  // Not before it is told to: what it needs may not be there yet.
  assert.deepEqual(done, []);
  queue.start();
  await until(() => done.length === 4 && !fs.existsSync(file));
  assert.deepEqual(done, [1, 2, 3, 4]);
  fs.writeFileSync(file, "not json");
  assert.equal(workQueue({ ...quick, file, kinds }).waiting("cards"), 0);
  fs.writeFileSync(file, JSON.stringify([null, { kind: "gone", at: 1, data: {} }, { kind: "cards", at: "x", data: {} }]));
  assert.equal(workQueue({ ...quick, file, kinds }).waiting("cards"), 0);
});

test("over the bound the oldest waiting goes, and so does what is too old, with only numbers in the log", async () => {
  const said = [];
  let clock = 0;
  let open = null;
  const done = [];
  const queue = workQueue({ ...quick, log: (line) => said.push(line), now: () => clock, kinds: { cards: { most: 3, age: 1000, run: async ({ n }) => {
    if (n === 1) await new Promise((resolve) => { open = resolve; });
    done.push(n);
    return n;
  } } } });
  const all = [1, 2, 3, 4].map((n) => queue.add("cards", { n }));
  // The one being done is not the one that goes.
  assert.equal(await all[1], null);
  assert.equal(queue.waiting("cards"), 3);
  clock = 1500;
  const last = queue.add("cards", { n: 5 });
  assert.equal(await all[2], null);
  open();
  assert.deepEqual([await all[0], await all[3], await last], [1, null, 5]);
  assert.deepEqual(done, [1, 5]);
  assert.ok(said.some((line) => /more than 3 waiting/.test(line)) && said.some((line) => /too old/.test(line)));
});

test("what waits behind another can be joined to it, and what belongs to a deleted record is taken out", async () => {
  let open = null;
  const done = [];
  const queue = workQueue({ ...quick, kinds: { cards: { most: 9, age: 60000, merge: (a, b) => (a.of === b.of ? { of: a.of, n: [...a.n, ...b.n] } : null), run: async ({ n }) => {
    if (!open) await new Promise((resolve) => { open = resolve; });
    done.push(n);
    return n.length;
  } } } });
  const all = [["a", 1], ["a", 2], ["a", 3], ["b", 4], ["c", 5]].map(([of, n]) => queue.add("cards", { of, n: [n] }));
  assert.equal(queue.waiting("cards"), 4);
  assert.equal(queue.forget((data) => data.of === "b"), 1);
  open();
  assert.deepEqual(await Promise.all(all), [1, null, 2, null, 1]);
  assert.deepEqual(done, [[1], [2, 3], [5]]);
});
