import assert from "node:assert/strict";
import { EventEmitter } from "node:events";
import { test } from "node:test";
import { KINDS, ON_ITS_WAY, handover } from "../handover.mjs";

// What waits for the phone goes out once, and comes back when the phone did not get it.

function byHand() {
  let now = 1000000;
  const desk = handover({ now: () => now });
  const reply = () => Object.assign(new EventEmitter(), { destroyed: false, writableEnded: false, writableFinished: false, socket: { destroyed: false } });
  const out = (response) => { response.writableEnded = response.writableFinished = true; response.emit("close"); };
  const cut = (response) => { response.destroyed = true; response.emit("close"); };
  return { desk, reply, out, cut, wait: (ms) => { now += ms; } };
}
const all = { listening: true };
const values = (items) => items.map((item) => item.value);

test("a reply takes one card and the rest, and only what got out is gone", () => {
  const { desk, reply, out, cut } = byHand();
  for (const [kind, value] of [["card", "a"], ["card", "b"], ["push", "line"], ["timer", 60], ["reminder", "crane"]]) desk.add(kind, value);
  const first = reply();
  assert.deepEqual(values(desk.take(first, all)), ["a", "line", "crane", 60]);
  cut(first);
  // In the order it came, before what was behind it.
  const second = reply();
  assert.deepEqual(values(desk.take(second, all)), ["a", "line", "crane", 60]);
  out(second);
  assert.deepEqual(values(desk.take(reply(), all)), ["b"]);
  assert.equal(desk.waiting, 0);
});

test("nothing is handed to a connection that is closed already", () => {
  const { desk, reply } = byHand();
  desk.add("push", "line");
  for (const closed of [{ destroyed: true }, { writableEnded: true }, { socket: { destroyed: true } }]) {
    assert.deepEqual(desk.take(Object.assign(reply(), closed), all), []);
  }
  assert.equal(desk.waiting, 1);
});

test("what a phone does not say it has is sent again under the same id, and what it names is not", () => {
  const { desk, reply, out, wait } = byHand();
  desk.add("card", "a");
  desk.add("reminder", "crane");
  const first = reply();
  const [card, reminder] = desk.take(first, { ...all, says: true });
  out(first);
  // Too soon: the reply may still be on its way.
  wait(ON_ITS_WAY - 1);
  desk.heard([]);
  assert.equal(desk.waiting, 0);
  wait(1);
  desk.heard([card.id]);
  const again = desk.take(reply(), { ...all, says: true });
  assert.deepEqual(again.map((item) => [item.id, item.value]), [[reminder.id, "crane"]]);
  desk.heard([reminder.id]);
  wait(60000);
  desk.heard([]);
  assert.equal(desk.waiting, 0);
});

test("a card nobody fetched is shown for three minutes, an answer for an hour, and a reminder is never too late", () => {
  const { desk, reply, cut, wait } = byHand();
  desk.add("card", "a");
  desk.add("push", "Paris.");
  desk.add("reminder", "crane");
  wait(KINDS.card.age - 1);
  const first = reply();
  assert.deepEqual(values(desk.take(first, all)), ["a", "Paris.", "crane"]);
  wait(1);
  // Its three minutes are not begun again when it comes back.
  cut(first);
  const second = reply();
  assert.deepEqual(values(desk.take(second, all)), ["Paris.", "crane"]);
  cut(second);
  wait(24 * 3600000);
  assert.deepEqual(values(desk.take(reply(), all)), ["crane"]);
});

test("outside all-day listening only a card goes, and what belongs to an answer", () => {
  const { desk, reply } = byHand();
  desk.add("push", "for the day");
  desk.add("card", "a");
  desk.add("timer", 60, { alone: true });
  desk.add("card", "the answer", { first: true });
  assert.deepEqual(values(desk.take(reply())), ["the answer", 60]);
  assert.deepEqual(values(desk.take(reply(), { listening: true, cards: false })), ["for the day"]);
  for (let i = 0; i < 9; i += 1) desk.add("card", i);
  assert.equal(desk.waiting, KINDS.card.most);
});
