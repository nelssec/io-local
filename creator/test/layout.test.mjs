// node --test creator/test/    No packages. Set UPDATE=1 to write the golden bytes again.
import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import * as L from "../layout.mjs";
import { FONT } from "../src/font.mjs";
import { build, RESULTS } from "../build.mjs";

const dir = new URL("../templates/", import.meta.url), golden = new URL("golden.json", import.meta.url);
const templates = Object.fromEntries(readdirSync(dir).sort().map((f) => [f.slice(0, -5), readFileSync(new URL(f, dir), "utf8")]));
/// Every way music is shown, at once. Not a template: the golden bytes have it for the glasses' tests.
const MUSIC = { format: 2, name: "Music parts", pages: { home: [
  { kind: "clock", box: [56, 12, 120, 40] },
  { kind: "music", box: [56, 64, 428, 48], player: true, press: "item" },
  { kind: "music", box: [56, 120, 300, 28], size: 22, lines: 1, when: "track" },
  { kind: "text", box: [56, 152, 200, 20], text: "Quiet", size: 16, when: "nomusic" },
  { kind: "text", box: [56, 184, 428, 24], text: "{music.state}: {music.title}, {music.artist}, {music.album}, {music.app}", when: "music" }] },
  when: { track: "music.title present", nomusic: "music.title missing", music: "music.playing == 1" } };
/// The data cards, in each size, on every page.
const DATA = { format: 3, name: "Data parts", pages: { home: [{ kind: "data", box: [56, 60, 200, 44], field: "data.1" }, { kind: "data", box: [270, 60, 200, 48], field: "data.2", size: 22, tier: "peak" }], right: [{ kind: "data", box: [56, 60, 96, 40], field: "data.3", size: 16 }] }, when: {} };
const hex = (b) => Buffer.from(b).toString("hex"), copy = (o) => structuredClone(o);
const base = () => ({ format: 1, name: "Test", pages: { home: [{ kind: "clock", box: [56, 12, 120, 40] }] }, when: {} });
const one = (w) => ({ ...base(), pages: { home: [w] } }), codes = (d) => L.validate(d).map((e) => e.code);
/// The same numbers each run.
const dice = (n) => () => (n = (n * 48271) % 2147483647) / 2147483647;

test("the nine templates: no errors, one way of writing, bytes and back", () => {
  assert.equal(Object.keys(templates).length, 9);
  for (const [name, text] of Object.entries(templates)) {
    const doc = JSON.parse(text);
    assert.deepEqual(L.validate(doc), [], name);
    assert.equal(L.fileText(doc), text, name + " is written the agreed way");
    assert.deepEqual(L.unpack(L.pack(doc)), L.normalize(doc), name);
    assert.deepEqual(L.openFile(text), { doc: L.normalize(doc), lost: 0, moved: 0 }, name);
  }
});
test("golden bytes: the firmware's reader is tested against the same ones", () => {
  const now = Object.fromEntries([...Object.entries(templates), ["music-parts", JSON.stringify(MUSIC)], ["data-parts", JSON.stringify(DATA)]].map(([n, t]) => { const b = L.pack(JSON.parse(t)); return [n, { bytes: b.length, crc32: L.crc32(b).toString(16).padStart(8, "0"), hex: hex(b) }]; }));
  if (process.env.UPDATE || !existsSync(golden)) writeFileSync(golden, JSON.stringify(now, null, 1) + "\n");
  assert.deepEqual(now, JSON.parse(readFileSync(golden, "utf8")));
  assert.equal(L.crc32(Buffer.from("123456789")), 0xcbf43926);
});
test("every kind and every property goes through the bytes", () => {
  const field = { number: "battery", countdown: "next.in_min", bar: "battery", ring: "battery", data: "data.2" }, from = { list: "today", live: "live.all" };
  for (const [kind, k] of Object.entries(L.KINDS)) {
    const w = { kind, box: [0, 0, 0, 0] };
    if (k.props.text) w.text = "In {next.in_min} min: {next.title}"; if (k.props.field) w.field = field[kind]; if (k.props.from) w.from = from[kind]; if (k.props.icon?.needed) w.icon = "bell";
    const all = [w];
    for (const [p, r] of Object.entries(k.props)) for (const v of r.oneOf ?? (r.int ? [r.int[0], r.int[1]] : r.bool ? [true, false] : r.field && !r.needed ? ["next.start"] : [])) { const q = { ...w, [p]: v }; if (q.tier === "quiet" && kind === "live") continue; all.push(q); }
    for (const q of all) { q.box = L.fit(q, 100, 60, 240, 40); const d = one(q); if (L.heightOf(q) > 200) { assert.ok(codes(d).length); continue; } assert.deepEqual(codes(d), [], JSON.stringify(q)); assert.deepEqual(L.unpack(L.pack(d)), L.normalize(d)); }
  }
});
test("every preset condition is one, and one that names nothing known does not hold", () => {
  for (const [n, t] of Object.entries(L.PRESETS)) { const d = { ...one({ kind: "line", box: [56, 100, 40, 2], when: n }), when: { [n]: t } }; assert.deepEqual(L.unpack(L.pack(d)).when, { [n]: t }); }
  const get = (v) => (f) => v[f];
  assert.equal(L.holds("next.in_min <= 10", get({})), false); assert.equal(L.holds("next.in_min missing", get({})), true); assert.equal(L.holds("time >= 10 and linked == 1", get({ time: 10, linked: 1 })), true); assert.equal(L.holds("time > 10", get({ time: 10 })), false);
});
test("hostile layouts are refused, each with its reason", () => {
  const clock = (box) => one({ kind: "clock", box }), text = (o) => one({ kind: "text", box: [56, 60, 100, 24], text: "x", ...o });
  for (const [want, d] of [
    ["not-a-layout", null], ["not-a-layout", []], ["version", { ...base(), format: 4 }], ["version", { ...base(), format: 0 }], ["version", { ...base(), format: "1" }], ["unknown-key", { ...base(), run: 1 }], ["name", { ...base(), name: "x".repeat(21) }], ["name", { ...base(), name: "caf\u00e9" }], ["name", { ...base(), name: " " }],
    ["pages", { ...base(), pages: 3 }], ["pages", { ...base(), pages: { ...base().pages, back: [] } }], ["empty", { ...base(), pages: { home: [] } }], ["kind", one({ kind: "constructor", box: [56, 60, 40, 40] })], ["kind", one(null)], ["unknown-key", text({ url: "x" })], ["missing", one({ kind: "list", box: [56, 60, 200, 72] })],
    ["text", text({ text: "{nope}" })], ["text", text({ text: "{toString}" })], ["text", text({ text: "a{b" })], ["text", text({ text: "x".repeat(65) })], ["text", text({ text: "" })], ["text", text({ text: "\u0001" })], ["field", one({ kind: "ring", box: [56, 60, 40, 40], field: "next.title" })], ["value", text({ size: 18 })], ["value", text({ lines: 1.5 })],
    ["press", one({ kind: "list", box: [56, 60, 200, 72], from: "agenda", press: "tick" })], ["quiet", text({ size: 16, tier: "quiet", box: [56, 60, 100, 20] })], ["box", clock([56.5, 60, 100, 40])], ["box", clock([56, 60, 100])], ["box", clock(["56", 60, 100, 40])], ["box", clock([NaN, 60, 100, 40])], ["small", clock([56, 60, 39, 40])], ["height", clock([56, 60, 100, 19])], ["height", text({ box: [56, 60, 100, 25] })],
    ["outside", clock([55, 60, 100, 40])], ["outside", clock([400, 60, 85, 40])], ["outside", clock([56, 11, 100, 40])], ["outside", clock([56, 173, 100, 40])], ["outside", clock([-9e9, 60, 100, 40])], ["corner", clock([320, 12, 87, 40])], ["corner", clock([440, 43, 44, 40])],
    ["condition", text({ when: "toString" })], ["condition", { ...text({ when: "a" }), when: { a: "next.title <= 3" } }], ["condition", { ...text({ when: "a" }), when: { a: "time <= 1 and time > 1 and time > 2" } }], ["condition", { ...text({ when: "a" }), when: { a: "time <= 99999" } }],
    ["too-many", { ...base(), pages: { home: Array(33).fill(base().pages.home[0]) } }], ["too-many", { ...base(), pages: { home: Array(25).fill(base().pages.home[0]), left: Array(24).fill(base().pages.home[0]) } }],
  ]) { assert.ok(codes(d).includes(want), `${want}: ${JSON.stringify(d)?.slice(0, 150)} gave ${codes(d)}`); assert.throws(() => L.pack(d)); }
  assert.ok(codes(clock([406 - 120, 12, 120, 40])).length === 0 && codes(clock([440, 44, 44, 40])).length === 0, "right up to the corner is fine");
  const long = (i) => ({ kind: "text", box: [56, 60, 100, 24], text: String(i).padStart(64, "x") }), big = { ...base(), pages: { home: Array.from({ length: 32 }, (_, i) => long(i)) } };
  assert.deepEqual(codes(big), ["too-large"]);
});
test("hostile files: known parts taken and held to the limits, the rest left out", () => {
  const { doc, lost } = L.openFile(JSON.stringify({ format: 1, name: "<img src=x>", pages: { home: [{ kind: "constructor", box: [0, 0, 1, 1] }, { kind: "list", box: [-5, 9999, 1e9, 1], size: 7, rows: 99, from: "today", press: "toString" }, { kind: "text", box: [0, 0, 9, 9], text: "{nope}" }, { kind: "text", box: [0, 0, 9, 9], text: "x", when: "toString" }, { kind: "text", box: [1e99, "a", null, 9], text: "caf\u00e9" }] } }));
  assert.equal(lost, 3); assert.deepEqual(L.validate(doc), []); assert.equal(doc.pages.home[1].text, "cafe"); assert.deepEqual(doc.pages.home[0], { kind: "list", box: [56, 20, 350, 192], from: "today", rows: 8 });
  for (const t of ["", "{", "[]", "null", "3", '{"format":1}', '{"format":0,"pages":{}}', '{"format":4,"pages":{}}', '{"format":"1","pages":{}}', " ".repeat(32769)]) assert.throws(() => L.openFile(t), /file/i, t.slice(0, 40));
  const many = L.openFile(JSON.stringify({ format: 1, pages: { home: Array.from({ length: 200 }, (_, i) => ({ kind: "text", box: [56, 60, 100, 24], text: `${i} `.padEnd(64, "x") })) } })); assert.deepEqual(L.validate(many.doc), []); assert.ok(many.lost > 168);
  assert.equal({}.polluted, undefined); L.openFile('{"format":1,"pages":{"home":[]},"when":{"__proto__":{"polluted":1}}}'); assert.equal({}.polluted, undefined);
});
test("bytes with anything changed are refused or are another sound layout, and never crash", () => {
  const roll = dice(7); let refused = 0, sound = 0;
  for (const text of Object.values(templates)) {
    const good = L.pack(JSON.parse(text));
    for (let n = 0; n <= good.length; n++) if (n < good.length) assert.throws(() => L.unpack(good.subarray(0, n)));
    assert.throws(() => L.unpack(Uint8Array.from([...good, 0]))); assert.throws(() => L.unpack(new Uint8Array(2000)));
    for (let i = 0; i < 3000; i++) { const b = good.slice(); for (let k = 0; k < 1 + (i & 1); k++) b[Math.floor(roll() * b.length)] = Math.floor(roll() * 256); try { const d = L.unpack(b); sound++; assert.deepEqual(L.validate(d), []); } catch (e) { if (e.code === "ERR_ASSERTION") throw e; assert.ok(!(e instanceof TypeError || e instanceof RangeError), e.stack); refused++; } }
  }
  assert.ok(refused > 1000 && sound > 1000, `${refused} refused, ${sound} sound`);
});
test("notifications: the text is hidden unless asked for, and no other widget can show it", () => {
  const doc = one({ kind: "notes", box: [56, 60, 300, 72] }), open = one({ kind: "notes", box: [56, 60, 300, 96], show_text: true, within: 45, press: "item" });
  assert.equal(L.pack(doc)[36 + 13], 0); assert.equal(L.pack(open)[36 + 13], 8); assert.equal(L.pack(open)[36 + 15], 45); assert.deepEqual(L.unpack(L.pack(open)), L.normalize(open));
  assert.equal(L.filled({ kind: "note", box: [] }).show_text, false); assert.equal(L.openFile(JSON.stringify(one({ kind: "note", box: [56, 60, 300, 52], show_text: "yes" }))).doc.pages.home[0].show_text, undefined);
  for (const text of ["{notification.body}", "{notification.text}"]) assert.ok(codes(one({ kind: "text", box: [56, 60, 100, 24], text })).includes("text"));
  assert.ok(codes(one({ kind: "notes", box: [56, 60, 300, 144], rows: 6 })).includes("value"));
});
test("music: version 2 only where it is used, and its height is that of its lines", () => {
  assert.deepEqual(L.validate(MUSIC), []); const bytes = L.pack(MUSIC); assert.equal(bytes[2], 2); assert.deepEqual(L.unpack(bytes), L.normalize(MUSIC));
  for (const text of Object.values(templates)) assert.equal(L.pack(JSON.parse(text))[2], 1);
  // Known by what is in it, whatever the file says: the page adds a widget to an older file.
  const w = { kind: "music", box: [56, 60, 300, 48] }; assert.equal(L.pack(one(w))[2], 2); assert.equal(L.pack({ ...base(), format: 2 })[2], 1); assert.equal(L.openFile(JSON.stringify(one(w))).doc.format, 2);
  assert.equal(L.pack(one({ kind: "text", box: [56, 60, 100, 24], text: "{music.title}" }))[2], 2); assert.equal(L.pack({ ...one({ ...base().pages.home[0], when: "a" }), when: { a: "music.playing == 1" } })[2], 2);
  const old = bytes.slice(); old[2] = 1; assert.throws(() => L.unpack(old), /later version/);
  assert.ok(codes(one({ ...w, box: [56, 60, 300, 24] })).includes("height")); assert.ok(codes(one({ ...w, lines: 3 })).includes("value")); assert.ok(codes(one({ ...w, press: "tick" })).includes("value"));
});
test("data cards: version 3 only where one is, and nothing in the file says where the value is from", () => {
  assert.deepEqual(L.validate(DATA), []); const bytes = L.pack(DATA); assert.equal(bytes[2], 3); assert.deepEqual(L.unpack(bytes), L.normalize(DATA)); assert.equal(L.pack(MUSIC)[2], 2);
  for (const v of [1, 2]) { const old = bytes.slice(); old[2] = v; assert.throws(() => L.unpack(old), /later version/); }
  const w = { kind: "data", box: [56, 60, 200, 44], field: "data.1" };
  assert.ok(codes(one({ ...w, field: "battery" })).includes("field")); assert.ok(codes(one({ ...w, url: "https://x.example" })).includes("unknown-key")); assert.ok(codes(one({ ...w, box: [56, 60, 200, 24] })).includes("height"));
  assert.ok(codes(one({ kind: "text", box: [56, 60, 100, 24], text: "{data.1}" })).includes("text")); assert.ok(codes({ ...one({ ...w, when: "a" }), when: { a: "data.1 present" } }).includes("condition"));
  assert.equal(L.openFile(JSON.stringify(one({ ...w, url: "https://x.example" }))).doc.pages.home[0].url, undefined);
});
test("fit: any place, any size, ends on whole pixels, inside, off the signs", () => {
  const roll = dice(3), kinds = Object.keys(L.KINDS), S = L.SAFE;
  for (let i = 0; i < 30000; i++) {
    const w = L.filled({ kind: kinds[i % kinds.length], box: [0, 0, 0, 0] }), r = () => (roll() - 0.3) * 900, b = L.fit(w, r(), r(), r(), r());
    assert.ok(b.every(Number.isInteger), `${w.kind} ${b}`); assert.ok(b[0] >= S.l && b[1] >= S.t && b[0] + b[2] <= S.r && b[1] + b[3] <= S.b, `${w.kind} ${b}`); assert.ok(!L.inCorner(...b), `${w.kind} ${b}`); assert.deepEqual(L.fit(w, ...b), b);
  }
  const w = L.filled({ kind: "clock", box: [0, 0, 120, 40] });
  assert.deepEqual(L.fit(w, -500, -500, 120, 40), [56, 12, 120, 40]); assert.deepEqual(L.fit(w, 900, 900, 120, 40), [364, 172, 120, 40]); assert.deepEqual(L.fit(w, 900, -500, 120, 40), [364, 44, 120, 40]);
});
test("the letter widths are the font's own", () => {
  assert.equal(FONT.advances.length, 95); assert.equal(FONT.unitsPerEm, 1000);
  for (const size of L.SIZES) { const b = Buffer.from(FONT.glyphs[size], "base64"); let at = 0; for (let i = 0; i < 95; i++) at += 4 + b[at] * b[at + 1]; assert.equal(at, b.length, `size ${size}`); }
});
test("creator.html and the one in Lens are up to date, and ask nothing of a network", () => {
  const page = build(); for (const f of RESULTS) assert.ok(readFileSync(f, "utf8") === page, `run node creator/build.mjs (${f.pathname})`);
  const links = [...page.matchAll(/https?:\/\/[^"'\s)]+/g)].map((m) => m[0]); assert.deepEqual([...new Set(links)], ["http://www.w3.org/2000/svg"], "a name, not an address that is opened");
  assert.ok(!/\b(fetch|XMLHttpRequest|WebSocket|EventSource|sendBeacon|importScripts)\b/.test(page)); assert.match(page, /default-src 'none'/);
});
