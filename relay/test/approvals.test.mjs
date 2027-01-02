import assert from "node:assert/strict";
import { test } from "node:test";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { NEEDS_MAX, fingerprint, fitBytes, promptBlock, promptOn } from "../approvals.mjs";

// Screens as the agents draw them when they stop to ask. Each one in fixtures/prompts is read as "blocked" by
// Herdr's own rules for that agent (`herdr agent explain --agent <kind> --file <fixture>`).
const fixtures = path.join(path.dirname(fileURLToPath(import.meta.url)), "fixtures/prompts");
const screen = (name) => fs.readFileSync(path.join(fixtures, name + ".txt"), "utf8");

test("a numbered permission menu: yes is the plain yes, never the one that stops asking", () => {
  const asked = promptOn(screen("claude-bash"), "claude");
  assert.equal(asked.kind, "permission");
  assert.deepEqual(asked.options, ["yes", "no", "stop"]);
  assert.deepEqual(asked.keys, { yes: ["1"], no: ["3"], stop: ["esc"] });
  // The command itself, as written, and not the agent's talk above the dialog.
  assert.equal(asked.text, "Bash command · rm -rf build/ && cargo build --release · Remove the old build output and rebuild");
  // With the cursor moved down, the numbers still say which is which.
  const moved = promptOn(screen("claude-bash").replace(" ❯ 1. Yes", "   1. Yes").replace("   3. No", " ❯ 3. No"), "claude");
  assert.deepEqual(moved.keys, { yes: ["1"], no: ["3"], stop: ["esc"] });
});

test("the older boxed dialog reads the same, and an option that names its own key is answered with it", () => {
  const asked = promptOn(screen("claude-bash-boxed"), "claude");
  assert.equal(asked.kind, "permission");
  assert.equal(asked.text, "Bash command · git push origin orange-firmware · Push the branch to the remote");
  assert.deepEqual(asked.keys, { yes: ["1"], no: ["esc"], stop: ["esc"] });
});

test("an edit to approve gives the question about the file, not the diff", () => {
  const asked = promptOn(screen("claude-edit"), "claude");
  assert.equal(asked.kind, "permission");
  assert.equal(asked.text, "Do you want to make this edit to server.mjs?");
  assert.deepEqual(asked.keys, { yes: ["1"], no: ["3"], stop: ["esc"] });
});

test("Codex names a key for each answer, and those are the keys used", () => {
  const asked = promptOn(screen("codex-command"), "codex");
  assert.equal(asked.kind, "permission");
  assert.deepEqual(asked.keys, { yes: ["y"], no: ["esc"], stop: ["esc"] });
  assert.equal(asked.text, "Would you like to run the following command? · Reason: run the relay tests · $ npm test");
});

test("a y or n question is answered with one key and no Enter", () => {
  const cline = promptOn(screen("cline-approve"), "cline");
  assert.equal(cline.kind, "confirm");
  assert.deepEqual(cline.keys, { yes: ["y"], no: ["n"] });
  assert.equal(cline.text, "Cline needs permission · execute_command: make flash · Approve tool call?");
  const plain = promptOn(screen("yn-question"), "pi");
  assert.equal(plain.kind, "confirm");
  assert.deepEqual(plain.options, ["yes", "no"]);
  assert.match(plain.text, /Overwrite relay\/server\.mjs with the generated version\? \[y\/N\]$/);
  // Once something has been typed after it, it is no longer known what a key would do.
  assert.deepEqual(promptOn(screen("yn-question").trimEnd() + " y\n", "pi").options, []);
});

test("a question that wants words, or a choice of the wearer's own, takes no yes or no", () => {
  const free = promptOn(screen("hermes-freetext"), "hermes");
  assert.equal(free.kind, "question");
  assert.deepEqual(free.options, []);
  assert.match(free.text, /Which serial port is the board on\?/);
  const choice = promptOn(screen("claude-question"), "claude");
  assert.equal(choice.kind, "question");
  assert.deepEqual(choice.options, ["stop"]);
  assert.match(choice.text, /Where should the day digests be kept\?/);
  // "Yes, and auto-accept edits" is more than a yes.
  const plan = promptOn(screen("claude-plan"), "claude");
  assert.equal(plan.kind, "question");
  assert.deepEqual(plan.options, ["stop"]);
});

test("a menu whose keys are not known for certain is shown but cannot be answered", () => {
  const asked = promptOn(screen("hermes-approval"), "hermes");
  assert.equal(asked.kind, "permission");
  assert.deepEqual(asked.options, []);
  assert.match(asked.text, /sudo systemctl restart bluetooth/);
  // The same menu with no numbers known to work, in an agent that is not Claude Code.
  assert.deepEqual(promptOn(screen("claude-bash").replace("Esc to cancel · ", ""), "gemini").options, []);
  // Something written after the choices that is not about the choices: not a menu to press keys into.
  assert.equal(promptOn(screen("claude-bash") + "\nerror: the terminal was resized\n", "claude").kind, "unknown");
  assert.equal(promptOn("", "claude"), null);
});

test("the mark of a prompt changes when the prompt, the pane or the agent's state does", () => {
  const first = promptBlock(screen("claude-bash"));
  const mark = fingerprint("w1:p2", 7, first);
  assert.match(mark, /^[0-9a-f]{12}$/);
  assert.equal(fingerprint("w1:p2", 7, promptBlock(screen("claude-bash"))), mark);
  // The agent's talk above the dialog scrolling does not change it; another command does.
  assert.equal(fingerprint("w1:p2", 7, promptBlock("more talk\n" + screen("claude-bash"))), mark);
  assert.notEqual(fingerprint("w1:p2", 7, promptBlock(screen("claude-bash").replace("rm -rf build/", "rm -rf /"))), mark);
  assert.notEqual(fingerprint("w1:p3", 7, first), mark);
  // The same command asked a second time is a new prompt.
  assert.notEqual(fingerprint("w1:p2", 9, first), mark);
});

test("what is shown fits the glasses, cut between characters", () => {
  const long = promptOn(screen("claude-bash").replace("rm -rf build/", "echo " + "é".repeat(400)), "claude");
  assert.ok(Buffer.byteLength(long.text) <= NEEDS_MAX);
  assert.ok(long.text.endsWith("…"));
  assert.ok(!long.text.includes("\ufffd"));
  assert.equal(fitBytes("short  and\nplain"), "short and plain");
});

test("the command between dashed lines is shown, and another command is another prompt", () => {
  const drawn = screen("claude-bash-dashed");
  const asked = promptOn(drawn, "claude");
  assert.equal(asked.text, "Bash command · Remove the old build · rm -rf build");
  assert.deepEqual(asked.keys, { yes: ["1"], no: ["4"], stop: ["esc"] });
  const other = promptOn(drawn.replaceAll("rm -rf build", "rm -rf src"), "claude");
  assert.notEqual(fingerprint("w1:p1", 1, asked.block), fingerprint("w1:p1", 1, other.block));
});
