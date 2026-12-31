// examples/hosted/limits.json is what authors of apps and the checker go by. It has to say what Lens and io-local do.
import assert from "node:assert/strict";
import { test } from "node:test";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { becomes, check, limits, permissions } from "../../examples/hosted/check.mjs";
import { pack } from "../../examples/hosted/pack.mjs";

const root = path.resolve(import.meta.dirname, "../..");
const source = (file) => fs.readFileSync(path.join(root, file), "utf8");
const link = (name) => source(`ios/Lens/Link/${name}.swift`);
const texts = (code) => [...code.matchAll(/"([^"\n]+)"/g)].map(([, text]) => text);

/** The number a constant is given, sums such as 4 * 1024 worked out. */
function number(code, name) {
  const found = new RegExp(`(?:let|var|const)\\s[^\\n]*?\\b${name}(?::\\s*\\w+)?\\s*=\\s*([\\d._* <]+)`).exec(code);
  assert.ok(found, `${name} is no longer there: change limits.json and this test`);
  const sum = found[1].replaceAll("_", "").trim();
  assert.match(sum, /^[\d.]+(?: (?:\*|<<) [\d.]+)*$/, name);
  return sum.split(" * ").reduce((all, part) => all * Number(part), 1);
}

test("the limits written down for authors are those in the code", () => {
  const pack = link("HostedPackage"), wire = link("HostedWire"), form = link("HostedForm"), settings = link("HostedSettings"), sandbox = link("HostedSandbox"), net = link("HostedNet");
  const home = link("HostedHome"), storage = link("HostedStorage"), notices = link("HostedNotices");
  const host = source("io-local/firmware/crates/apps/io-local-app-hosted/src/lib.rs"), motion = source("io-local/firmware/crates/io-local-ui/src/motion.rs");
  const part = (code, name) => code.slice(code.indexOf(`struct ${name}`));
  const folder = part(form, "HostedFolder"), item = part(form, "HostedItem");
  const all = {
    package: { fileBytes: [pack, "maxFileBytes"], unpackedBytes: [pack, "maxUnpackedBytes"], entries: [pack, "maxEntries"], scriptBytes: [pack, "maxScriptBytes"], manifestBytes: [pack, "maxManifestBytes"], nameBytes: [wire, "maxNameBytes"], apps: [wire, "maxApps"] },
    form: {
      fields: [settings, "maxFields"], label: [settings, "maxLabel"], help: [settings, "maxHelp"], options: [settings, "maxOptions"], picked: [settings, "maxPicked"], text: [settings, "maxText"], secret: [settings, "maxSecret"],
      sections: [form, "maxSections"], folders: [folder, "maxFolders"], folderName: [folder, "maxName"], folderItems: [folder, "maxItems"], folderItemsInAll: [folder, "maxTogether"],
      items: [item, "maxItems"], itemValueBytes: [item, "maxValueBytes"], itemLabel: [item, "maxLabel"], itemDetail: [item, "maxDetail"], itemGroup: [item, "maxGroup"], listBytes: [storage, "maxValueBytes"],
      statusText: [part(form, "HostedStatus"), "maxText"], answerText: [form.slice(form.indexOf("enum HostedErrand")), "maxText"], offersAMinute: [form, "offersAMinute"], statusesAMinute: [form, "statusesAMinute"], answerSeconds: [form.slice(form.indexOf("enum HostedErrand")), "seconds"],
    },
    work: { callSeconds: [sandbox, "callSeconds"], startSeconds: [sandbox, "startSeconds"], stuckSeconds: [sandbox, "stuckSeconds"], windowSeconds: [sandbox, "shareWindow"], windowWorkSeconds: [sandbox, "shareSeconds"], windowAskingSeconds: [sandbox, "askingSeconds"] },
    timers: { leastSeconds: [sandbox, "leastTimer"], atOnce: [sandbox, "mostTimers"] },
    log: { linesAMinute: [sandbox, "logLinesAMinute"] },
    network: {
      atOnce: [net, "atOnce"], requestBytes: [net, "maxRequestBytes"], answerBytes: [net, "maxAnswerBytes"], deviceRedirects: [net, "maxRedirects"],
      deviceConnectSeconds: [home, "connectSeconds"], deviceQuietSeconds: [home, "quietSeconds"], deviceWholeSeconds: [home, "wholeSeconds"],
    },
    screen: {
      bytes: [wire, "maxFrameBytes"], commands: [wire, "maxOps"], cost: [wire, "maxCost"], textBytes: [wire, "maxTextBytes"], pictureSide: [wire, "maxPicture"],
      gapMs: [host, "GAP_FULL_MS"], reducedGapMs: [host, "GAP_REDUCED_MS"], reducedBelowBatteryPercent: [motion, "LOW_BATTERY_PCT"], silenceSeconds: [host, "SILENCE_S"], askSeconds: [host, "ASK_S"],
    },
    storage: { bytes: [storage, "maxBytes"], valueBytes: [storage, "maxValueBytes"], keys: [storage, "maxKeys"], keyLength: [storage, "maxKeyLength"], changesAMinute: [storage, "changesAMinute"] },
    notice: { textBytes: [notices, "textBytes"], aheadSeconds: [notices, "furthest"], anHour: [notices, "anHour"] },
  };
  for (const [group, names] of Object.entries(all)) {
    assert.deepEqual(Object.keys(limits[group]), Object.keys(names), `${group}: every number has its place in the code`);
    for (const [name, [code, constant]] of Object.entries(names)) assert.equal(limits[group][name], number(code, constant), `${group}.${name}`);
  }
  // Two are written where they are used.
  assert.match(net, /timeoutIntervalForRequest = 20\n\s*setup\.timeoutIntervalForResource = 30\n/);
  assert.match(link("HostedPrelude"), /running\.size >= 16/);
});

test("the lists written down for authors are those in the code", () => {
  const net = link("HostedNet"), wire = link("HostedWire"), prelude = link("HostedPrelude"), form = link("HostedForm");
  const list = (code, name) => texts(code.slice(code.indexOf(`static let ${name}`)).split(/\n {4}\]|"\]\n/)[0] + '"');
  for (const [name, constant] of Object.entries({ endings: "deniedEndings", makers: "deniedMakers", clouds: "deniedClouds", words: "deniedLabels" })) assert.deepEqual(limits.refused[name], list(net, constant), constant);
  assert.deepEqual(limits.icons, list(wire, "icons"));
  assert.match(wire, new RegExp(`sizes = \\[${limits.textSizes.map((size, at) => (at ? size : `${size}.0`)).join(", ")}\\]`));
  assert.deepEqual(limits.formIcons, [...form.slice(form.indexOf("static let symbols"), form.indexOf("static func symbol(")).matchAll(/"([a-z]+)": "/g)].map(([, name]) => name));
  const names = (from, to, pattern) => [...prelude.slice(prelude.indexOf(from), prelude.indexOf(to)).matchAll(pattern)].map(([, name]) => name);
  assert.deepEqual(new Set(limits.globals), new Set([
    ...names("const keep = new Set(", "const left = []", /'(\w+)'/g), ...names("const lent = {", "// `URL` can also", /(\w+): G\./g), ...names("static let source", '"""#', /\bG\.(\w+) = /g),
  ].filter((name) => name !== "__appRuntimeMeta")));
  assert.deepEqual(new Set(permissions), new Set([...texts(link("HostedPackage").split("static let calendar")[1].split("\n")[0]), "iolocal.location.coarse", ...["location", "heading", "listen", "motion"].map((name) => `iolocal.${name}`)].filter((name) => name.startsWith("iolocal."))));
  assert.match(link("HostedSenses"), /case location, heading, listen, motion\n/);
});

test("the checker takes letters as Lens does", () => {
  const wire = link("GlassesWire"), clean = link("HostedWire");
  for (const line of [
    'case "\\u{2018}", "\\u{2019}", "\\u{201A}", "\\u{2032}": folded += "\'"', 'case "\\u{201C}", "\\u{201D}", "\\u{201E}", "\\u{2033}": folded += "\\""', 'case "\\u{2010}"..."\\u{2015}", "\\u{2212}", "\\u{00B7}", "\\u{2022}": folded += "-"',
    'case "\\u{2026}": folded += "..."', 'case "\\u{20}"..."\\u{7E}", "\\u{A1}"..."\\u{17F}", "\\u{20AC}": folded.unicodeScalars.append(scalar)',
  ]) assert.ok(wire.includes(line), `GlassesWire.text has changed: ${line}`);
  assert.ok(clean.includes('case "\\u{B7}", "\\u{B0}": next = String(scalar)'), "HostedText.clean has changed");
  for (const char of "a~é°·€ßñŒ") assert.equal(becomes(char), null, char);
  for (const [char, to] of [["›", "nothing"], ["↻", "nothing"], ["→", "nothing"], ["★", "nothing"], ["😀", "nothing"], ["\u0301", "nothing"], ["’", "'"], ["—", "-"], ["•", "-"], ["…", "..."], ["č", "an empty box"], ["ł", "an empty box"]]) assert.ok(becomes(char)?.startsWith(to), `${char}: ${becomes(char)}`);
});

const scratch = fs.mkdtempSync(path.join(os.tmpdir(), "glasses-hosted-check-"));
test.after(() => fs.rmSync(scratch, { recursive: true, force: true }));
let made = 0;
function app(manifest = {}, script = "iolocal.draw((c) => c.text('hi', 1, 1));", more = {}) {
  const folder = path.join(scratch, String(made++));
  fs.mkdirSync(folder);
  const files = { "manifest.json": typeof manifest === "string" ? manifest : JSON.stringify({ package: "local.test.app", version: "1", name: "Test", ...manifest }), "main.js": script, ...more };
  for (const [name, data] of Object.entries(files)) if (data !== null) fs.writeFileSync(path.join(folder, name), data);
  return check(pack(folder));
}
const says = (found, level, words) => assert.ok(found.some((one) => one.level === level && one.words.includes(words)), `${level}, ${words}: ${JSON.stringify(found)}`);

test("the checker finds nothing wrong with the samples", () => {
  const folder = path.join(root, "examples/hosted");
  for (const entry of fs.readdirSync(folder, { withFileTypes: true }).filter((one) => one.isDirectory())) assert.deepEqual(check(pack(path.join(folder, entry.name))), [], entry.name);
});

test("the checker refuses what Lens refuses", () => {
  const field = (more) => ({ settings: [{ key: "a", label: "A", ...more }] });
  for (const [what, found, words] of [
    ["no script", app({}, null), "no main.js"], ["no JSON", app("{"), "not JSON"], ["no package name", app({ package: "app" }), '"package"'], ["a long manifest", app({ x: "x".repeat(17000) }), "16384"],
    ["a long script", app({}, " ".repeat(2 * 1024 * 1024 + 1)), "2097152"], ["not text", app({}, Buffer.from([0xff, 0xfe])), "UTF-8"], ["not a ZIP", check(Buffer.from("hello")), "not an app file"], ["over 4 MB", check(Buffer.alloc(4 * 1024 * 1024 + 1)), "4 MB"],
    ["no kind", app(field({})), "the kind of"], ["another kind", app(field({ kind: "file" })), "the kind of"], ["a misspelt word", app(field({ kind: "text", requird: true })), '"requird"'], ["a secret's default", app(field({ kind: "secret", default: "x" })), "no default"],
    ["one option", app(field({ kind: "choice", options: ["a"] })), "2 to 20"], ["a default outside", app(field({ kind: "number", max: 5, default: 6 })), "default"], ["min over max", app(field({ kind: "number", min: 5, max: 5 })), "below its max"],
    ["a long label", app({ settings: [{ key: "a", label: "x".repeat(61), kind: "text" }] }), "60"], ["25 fields", app({ settings: Array.from({ length: 25 }, (_, i) => ({ key: `k${i}`, label: "x", kind: "text" })) }), "24"],
    ["a needed button", app(field({ kind: "action", required: true })), "button"], ["a Tailscale default", app(field({ kind: "address", default: "http://100.64.0.1" })), "default"], ["a list of nothing", app(field({ kind: "pick", from: "app", list: "b" })), "list of"],
    ["a card of an unknown field", app({ ...field({ kind: "text" }), sections: [{ key: "s", title: "S", fields: ["b"] }] }), 'no field "b"'],
  ]) says(found, "refused", words, what);
  const bad = pack(path.join(root, "examples/hosted/stopwatch"));
  bad[bad.indexOf("main.js") + 20] ^= 0xff;
  says(check(bad), "refused", "main.js is damaged");
});

test("the checker finds what does not work once the app runs", () => {
  says(app({ networkHosts: ["https://api.weather.gov"] }), "error", "not a plain host name");
  says(app({ networkHosts: ["api.example.cn"] }), "error", "always refused");
  says(app({ networkHosts: ["192.168.1.20"] }), "error", "home or Tailscale");
  says(app({ homeHosts: ["http://100.100.1.1"] }), "error", "typed by the person");
  says(app({ permissions: ["microphone"] }), "note", '"microphone"');
  const net = { networkHosts: ["api.weather.gov"] };
  for (const [script, level, words] of [
    ["fetch('x')", "error", "fetch is not there: use iolocal.fetch"], ["const id = crypto.randomUUID();", "error", "crypto"], ["localStorage.setItem('a', 1)", "error", "iolocal.storage"], ["import x from 'y';", "error", "line 1"],
    ["iolocal.sound('x')", "error", "iolocal.sound"], ["iolocal.on('swipe', () => {})", "error", '"swipe"'], ["iolocal.on('nod', () => {})", "error", '"iolocal.motion"'], ["iolocal.listen.start()", "error", '"iolocal.listen"'],
    ["iolocal.fetch('https://api.example.org/x')", "note", "api.example.org"], ["iolocal.draw((c) => c.text('a', 1, 1, { size: 30 }))", "note", "size 30 is drawn at 22"], ["iolocal.draw((c) => c.text('a', 1, 1, { align: 'left', size: 14 }))", "note", "size 14 is drawn at 16"], ["iolocal.measure('a', 12)", "note", "size 12"],
    ["const s = 'Next \u203a';", "note", "left out"], ["const s = '\\u21bb';", "note", "U+21BB"], ["iolocal.draw((c) => c.icon('nose', 1, 1))", "error", '"nose"'], ["import('x')", "error", "import()"],
  ]) says(app(net, script), level, words);
  says(app({}, "iolocal.fetch('x')"), "error", "never there");
  // What is there, a name of the app's own, and what stands in a comment are left alone.
  assert.deepEqual(app(net, "// fetch('x') \u203a\n/* window.x \u21bb */\nconst u = new URL('https://api.weather.gov/'); u.search = new URLSearchParams({ a: btoa('x') });\nfunction fetch() {}\nfetch();\niolocal.fetch(u); const r = { process: 1 }; r.process.x;\niolocal.draw((c) => c.text('a', 1, 1).icon('apps', 9, 9, { size: 40 }));\nnew TextEncoder().encode('x'); atob('eA==');"), []);
});
