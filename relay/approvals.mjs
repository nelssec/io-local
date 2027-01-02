// What a coding agent is waiting on, read from its terminal as it stands, and which keys answer it. Nothing here
// talks to a terminal: it is given the text of one and says what it sees. When it is not sure what a key would
// do, it offers no key: an approval sent to the wrong place cannot be taken back.
import crypto from "node:crypto";
import { known } from "./agents.mjs";

export const NEEDS_MAX = 240; // bytes: what the glasses hold for one field

const RULE = /^[\s╭╮╰╯┌┐└┘├┤─━═╌╍┄┈]*[─━═╌╍┄┈]{8,}[\s╭╮╰╯┌┐└┘├┤─━═╌╍┄┈]*$/;
// A solid line starts a dialog. Claude Code also draws dashed ones inside it, round the command.
const SOLID = /[─━═]{8,}/;
const OPTION = /^\s*(?:[❯›>▶▸→●]\s*)?(\d{1,2})[.)]\s+(\S.*)$/;
// The line under a menu that says which keys work it.
const FOOTER = /\b(esc|enter|tab|ctrl\+\w|shift\+tab)\b|[↑↓]|\bnavigate\b|\bto (select|confirm|cancel|amend|explain)\b/i;
// A key named at the end of an option, as Codex writes them: "Yes, proceed (y)", "No, and tell Codex ... (esc)".
const HINT = /\s*\(([a-z]|esc)\)\s*$/i;
// The answers that mean "this once, and nothing more". Anything wider ("don't ask again", "for this session")
// is not a plain yes and is never sent from the glasses.
const PLAIN_YES = /^(yes|allow|approve|accept)(,?\s+(proceed|once|this time|just this once|allow once|approve once))?\.?$/i;
const ANY_NO = /^(no|deny|reject|decline)\b/i;
const GENERIC = /^(do you want to proceed|would you like to proceed)\??$/i;

// At most `max` bytes of UTF-8, cut between characters, with "…" where something was left off.
export function fitBytes(text, max = NEEDS_MAX) {
  const whole = String(text ?? "").replace(/\s+/g, " ").trim();
  if (Buffer.byteLength(whole) <= max) return whole;
  let kept = "";
  let size = 3; // the "…"
  for (const character of whole) {
    const next = Buffer.byteLength(character);
    if (size + next > max) break;
    kept += character;
    size += next;
  }
  return kept.trimEnd() + "…";
}

// The frame a terminal draws round a dialog is not part of what it says.
function unframed(line) {
  return line.replace(/^\s*[│┃║]\s?/, "").replace(/\s*[│┃║]\s*$/, "").replace(/\s+$/, "");
}

// The part of the screen the agent is asking in: what follows the last line drawn across it, or, on a screen
// with no such line, its last few lines.
export function promptBlock(screen) {
  const lines = String(screen ?? "").split("\n").map((line) => line.replace(/\s+$/, ""));
  while (lines.length && (!lines.at(-1).trim() || RULE.test(lines.at(-1)))) lines.pop();
  let rule = lines.findLastIndex((line) => RULE.test(line));
  const below = (from) => lines.slice(from + 1).filter((line) => !RULE.test(line)).map(unframed).filter((line) => line.trim());
  let after = below(rule);
  // "Do you want to proceed?" right under a dashed line: what it is about stands above that line, and without it
  // the wearer would say yes to a command they cannot see.
  if (rule >= 0 && !SOLID.test(lines[rule]) && GENERIC.test((after[0] || "").trim())) {
    const start = lines.findLastIndex((line, at) => at < rule && RULE.test(line) && SOLID.test(line));
    if (start >= 0) [rule, after] = [start, below(start)];
  }
  return rule >= 0 && after.length <= 40 ? after : after.slice(-16);
}

// A short mark of one prompt on one pane. A reply carries it back, and is sent on only if the pane still shows
// the prompt it was made from. `seq` counts the agent's changes of state, so the same question asked a second
// time is a different prompt.
export function fingerprint(pane, seq, block) {
  return crypto.createHash("sha256").update(JSON.stringify([pane, seq, block])).digest("hex").slice(0, 12);
}

function menuIn(block) {
  const first = block.findLastIndex((line) => OPTION.exec(line)?.[1] === "1");
  if (first < 0) return null;
  const options = [];
  let certain = true;
  let footer = false;
  for (const line of block.slice(first)) {
    const option = OPTION.exec(line);
    if (option && !footer && Number(option[1]) === options.length + 1) {
      const hint = HINT.exec(option[2]);
      options.push({ number: option[1], label: option[2].replace(HINT, "").trim(), hint: hint ? hint[1].toLowerCase() : "" });
    } else if (FOOTER.test(line) && !option) footer = true;
    // An indented line under an option is more about that option.
    else if (!footer && !option && /^\s{3,}\S/.test(line) && options.length) continue;
    else certain = false;
  }
  return options.length >= 2 ? { first, options, certain } : null;
}

// What is being asked, as it is written on the screen and in the order it is written there: the lines above
// the choices. Where the question is followed by what it is about, as Codex puts the command under it, what
// came before the question is the agent talking and is left out.
function wording(above) {
  let lines = above.map((line) => line.trim()).filter(Boolean);
  const at = lines.findLastIndex((line) => /\?\s*$/.test(line));
  if (at >= 0 && at < lines.length - 1) lines = lines.slice(at);
  // "Do you want to proceed?" says nothing the command above it does not.
  else if (at > 0 && GENERIC.test(lines[at])) lines = lines.slice(0, at);
  return lines.slice(-8).join(" · ");
}

// A dialog this agent draws in a way of its own (see `asks` in agents.mjs): what it says between its heading
// and its choices. Null when its heading is not at the end of the screen.
function ownDialog(screen, asks) {
  const lines = String(screen ?? "").split("\n").map(unframed).filter((line) => line.trim() && !RULE.test(line)).slice(-30);
  const at = lines.findLastIndex((line) => asks.test(line));
  if (at < 0) return null;
  const block = lines.slice(at);
  const choices = block.findIndex((line) => /^\s*allow once\b/i.test(line));
  return { block, above: block.slice(1, choices < 0 ? undefined : choices) };
}

// What the agent in `screen` is waiting on: { kind, text, options, keys, block }, or null for an empty screen.
// `kind` is "permission" (a menu with a plain yes and a no), "confirm" (y or n), "question" (something only
// words or a choice of the wearer's own can answer) or "unknown". `keys` holds, for each answer that can be
// given with certainty, the keys that give it; `options` is their names. Which keys an agent takes at all is in
// the table of agents.mjs: a program that is not in it is given none.
export function promptOn(screen, agent = "") {
  const { keys: given, asks } = known(agent);
  const own = asks ? ownDialog(screen, asks) : null;
  if (own) return { kind: "permission", text: fitBytes(wording(own.above) || own.block.join(" · ")), options: [], keys: {}, block: own.block };
  const block = promptBlock(screen);
  if (!block.length) return null;
  const keys = {};
  let kind = "unknown";
  let above = block;
  const menu = menuIn(block);
  if (menu) {
    above = block.slice(0, menu.first);
    const yes = menu.options.filter((option) => PLAIN_YES.test(option.label));
    const no = menu.options.filter((option) => ANY_NO.test(option.label));
    if (menu.certain) {
      kind = yes.length === 1 && no.length === 1 ? "permission" : "question";
      // The key an option names for itself, or its number where the agent is known to take numbers.
      const key = (option) => option.hint || (given === "numbers" ? option.number : "");
      if (kind === "permission") {
        if (key(yes[0])) keys.yes = [key(yes[0])];
        if (key(no[0])) keys.no = [key(no[0])];
      }
    }
  } else {
    const last = block.at(-1);
    const pressed = /\[y\]/i.test(last) && /\[n\]/i.test(last);
    const asked = /[[(]\s*y\s*\/\s*n\s*[\])]\s*[:?]?\s*[▌█_]?\s*$/i.test(last);
    if (pressed || asked) {
      kind = "confirm";
      // One key each and no Enter after it: an Enter too many would answer whatever the agent asks next.
      keys.yes = ["y"];
      keys.no = ["n"];
      above = pressed ? block.slice(-5, -1) : block.slice(-4);
    } else if (block.slice(-4).some((line) => /\?\s*$/.test(line) || /type (your|an) answer/i.test(line))) {
      kind = "question";
      above = block.slice(-6);
    } else above = block.slice(-4);
  }
  if (kind !== "unknown" && block.some((line) => /\besc(ape)? to cancel\b|\(esc\)/i.test(line))) keys.stop = ["esc"];
  if (given === "none") for (const name of Object.keys(keys)) delete keys[name];
  return {
    kind,
    text: fitBytes(wording(above) || block.slice(-3).join(" · ")),
    options: ["yes", "no", "stop"].filter((name) => keys[name]),
    keys,
    block,
  };
}
