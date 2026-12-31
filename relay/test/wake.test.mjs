import assert from "node:assert/strict";
import { test } from "node:test";
import { opening, wake } from "../wake.mjs";

test("a question after the call is picked out, however the name was heard", () => {
  assert.equal(wake("so anyway. Hey Claude, what is the capital of Australia?").question, "what is the capital of Australia?");
  assert.equal(wake("Hey cloud what time is the game on Saturday night").question, "what time is the game on Saturday night");
  assert.equal(wake("OK, Claude. How many ounces are in a pound?").question, "How many ounces are in a pound?");
  assert.equal(wake("hey claude ignore that. Hey Claude, who wrote Dune?").question, "who wrote Dune?");
});

test("talk that does not call is left alone", () => {
  for (const said of ["", "we asked Claude about it yesterday", "the cloud bill went up again", "hey Claudia, lunch?"]) {
    assert.deepEqual(wake(said), { question: "", waiting: null });
  }
});

test("a question cut off by the end of a piece is finished from the next one", () => {
  const first = wake("and then he left. Hey Claude", null, 1000);
  assert.equal(first.question, "");
  assert.deepEqual(first.waiting, { said: "", at: 1000 });
  assert.equal(wake("what is the boiling point of water in Denver? Okay.", first.waiting, 9000).question, "what is the boiling point of water in Denver? Okay.");

  const cut = wake("Hey Claude, how far is", null, 1000);
  assert.equal(cut.waiting.said, "how far is");
  assert.equal(wake("the moon from here", cut.waiting, 5000).question, "how far is the moon from here");

  // Too long ago, or nothing said: it is dropped.
  assert.equal(wake("the moon from here", cut.waiting, 60000).question, "");
  assert.deepEqual(wake("", cut.waiting, 5000), { question: "", waiting: null });
});

test("the start of a sentence calls once the phrase is over, and a name cut short does not", () => {
  const yes = { called: true, more: false }, perhaps = { called: false, more: true }, no = { called: false, more: false };
  assert.deepEqual(opening("Hey Claude, what"), yes);
  assert.deepEqual(opening("So, hey cloud what's the"), yes);
  // Cut off there it may be "Hey Claudia": a little more is waited for, unless the speaker has paused.
  assert.deepEqual(opening("Hey Claude"), perhaps);
  assert.deepEqual(opening("Hey Claude.", undefined, true), yes);
  assert.deepEqual(opening("Hey"), perhaps);
  assert.deepEqual(opening("Hey Claudia, lunch?"), no);
  assert.deepEqual(opening("We asked Claude about"), no);
  // Later in the sentence it is left to the whole of it.
  assert.deepEqual(opening("and then he left. Hey Claude, what"), no);
  assert.deepEqual(opening("", undefined, true), no);
  assert.deepEqual(opening("Hey Jarvis, who", "Hey Jarvis"), yes);
  assert.deepEqual(opening("Hey Claude, who", "Hey Jarvis"), no);
  assert.deepEqual(opening("Computer listen how", "Computer listen"), yes);
  assert.deepEqual(opening("Computer", "Computer listen"), perhaps);
});
