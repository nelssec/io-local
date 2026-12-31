// The dashboard layout: its limits, the JSON form a person's file has, the bytes the glasses get,
// and the one check both go through. FORMAT.md says the same in words. No dependencies: the creator
// page has this file inside it, and the tests run it in Node.

export const VERSION = 3;
/// The version that brought a kind of widget or a field: 2 the music, 3 the data cards. A layout is
/// written as the lowest that has all of it, which older glasses take as well.
const since = (id, kind) => (id >= (kind ? 19 : 130) ? 3 : id >= (kind ? 18 : 120) ? 2 : 1);
export const SCREEN = { w: 540, h: 220 };
/// Where a widget may be. The display is dim and soft outside it.
export const SAFE = { l: 56, t: 12, r: 484, b: 212 };
/// Room for the three signs (microphone, battery, link). The glasses draw them; nothing may lie here.
export const CORNER = { l: 406, t: 12, r: 484, b: 44 };
export const LIMITS = { bytes: 1984, fileBytes: 32768, widgets: 48, pageWidgets: 32, conditions: 16, strings: 48, stringBytes: 64, name: 20 };
/// Text size to the height of one line, and to where its letters stand in it. Both whole pixels.
export const LINE = { 16: 20, 19: 24, 22: 28 };
export const BASELINE = { 16: 15, 19: 18, 22: 21 };
export const PAGE_NAMES = ["home", "left", "right"];
export const SIZES = [16, 19, 22];
export const TIERS = ["trace", "quiet", "text", "peak"];
export const ALIGNS = ["left", "center", "right"];

/// Every field: its number and what it holds. A number is never used for something else later.
export const FIELDS = {
  time: [1, "time"], date: [2, "text"], weekday: [3, "text"],
  "next.title": [10, "text"], "next.start": [11, "time"], "next.in_min": [12, "number"], "next.in": [13, "text"], "next.due": [14, "text"],
  "next.leave": [15, "time"], "then.title": [16, "text"], "then.start": [17, "time"], "events.left": [18, "number"],
  "todos.count": [20, "number"], "todos.line": [21, "text"], reminder: [22, "text"], "reminder.late": [23, "flag"],
  temp: [30, "number"], sky: [31, "text"], "sky.icon": [32, "icon"], "rain.in_min": [33, "number"], sunset: [34, "time"], place: [35, "text"],
  "agents.waiting": [40, "number"], "agents.line": [41, "text"], "agent.needs": [42, "text"], "agent.what": [43, "text"],
  battery: [50, "number"], "phone.battery": [51, "number"], linked: [52, "flag"],
  card: [60, "text"],
  "nav.distance": [70, "text"], "nav.road": [71, "text"], "nav.trip": [72, "text"],
  "timer.in_min": [80, "number"], "timer.name": [81, "text"],
  today: [100, "list"], agenda: [101, "list"], todos: [102, "list"], agents: [103, "list"],
  // Phone notifications, as the glasses keep them: eight at most, the newest first. What one says has
  // no field: only the two widgets below draw it, and only with `show_text`.
  "notifications.count": [90, "number"], "notifications.new": [91, "number"], "notifications.line": [92, "text"],
  "notification.app": [93, "text"], "notification.from": [94, "text"], "notification.age": [95, "text"], "notification.age_min": [96, "number"],
  "live.all": [110, "live"], "live.agents": [111, "live"],
  "music.title": [120, "text"], "music.artist": [121, "text"], "music.state": [122, "text"], "music.app": [123, "text"], "music.playing": [124, "flag"], "music.album": [125, "text"],
  // The data cards set up in Lens: a label and a value the phone fetched. The file and the glasses know
  // only which of the three it is, never where the value is from. Only for the widget `data`.
  "data.1": [130, "data"], "data.2": [131, "data"], "data.3": [132, "data"],
};
/// The icons, by the glasses' own numbers plus one. `sky` is the weather's icon, whatever it is.
export const ICONS = { sun: 1, moon: 2, partly: 3, cloud: 4, rain: 5, snow: 6, calendar: 7, timer: 8, bell: 9, mic: 10, pause: 11, battery: 12, linklost: 13, todo: 14, spark: 15, left: 16, right: 17, sky: 64 };
export const PRESSES = { tick: 1, item: 2, "open:agents": 3, "open:cards": 4, "open:reminders": 5, "open:agenda": 6, "open:navigation": 7, "open:notifications": 8 };
const OPENS = Object.keys(PRESSES).filter((p) => p.startsWith("open:"));

/// Every kind of widget. `h` is its height: a number, a range, or worked out from its rows.
/// `props` are the properties it has beside `kind`, `box` and `when`, with what each may be.
/// A property left out has its default; `needed` ones have none.
const rows = (o, most) => ({ rows: { int: [1, most], default: o } });
const tier = { oneOf: ["quiet", "text", "peak"], default: "text" };
const align = { oneOf: ALIGNS, default: "left" };
const size = { oneOf: SIZES, default: 19 };
const yes = { bool: true, default: false };
export const KINDS = {
  text: { id: 1, w: 24, h: (w) => LINE[w.size] * w.lines, props: { text: { template: true, needed: true }, size, lines: { int: [1, 8], default: 1 }, tier, align, icon: { oneOf: Object.keys(ICONS), default: null }, press: { oneOf: OPENS, default: null } } },
  clock: { id: 2, w: 40, h: [20, 120], props: { date: yes, tier, align } },
  number: { id: 3, w: 40, h: [20, 120], props: { field: { field: ["number", "time"], needed: true }, tier, align } },
  countdown: { id: 4, w: 40, h: [20, 120], props: { field: { field: ["number"], needed: true }, far: { field: ["time"], default: null }, tier, align } },
  icon: { id: 5, w: 16, h: [16, 64], square: true, props: { icon: { oneOf: Object.keys(ICONS), needed: true }, tier } },
  line: { id: 6, w: 16, h: 2, props: { tier: { oneOf: ["trace", "quiet"], default: "trace" } } },
  bar: { id: 7, w: 40, h: 8, props: { field: { field: ["number"], needed: true }, max: { int: [1, 255], default: 100 }, tier } },
  ring: { id: 8, w: 32, h: [32, 120], square: true, props: { field: { field: ["number"], needed: true }, max: { int: [1, 255], default: 100 }, tier } },
  list: { id: 9, w: 120, h: (w) => LINE[w.size] * w.rows, props: { from: { field: ["list"], needed: true }, ...rows(3, 8), size, style: { oneOf: ["plain", "times"], default: "plain" }, skip_next: yes, tier, press: { oneOf: ["tick", "item"], default: null } } },
  live: { id: 10, w: 90, h: (w) => 20 * w.rows, props: { from: { field: ["live"], needed: true }, ...rows(3, 3), tier, press: { oneOf: ["item"], default: null } } },
  dayline: { id: 11, w: 200, h: 44, props: { tier } },
  rain: { id: 12, w: 96, h: [24, 64], props: { tier } },
  turn: { id: 13, w: 200, h: 88, props: { tier } },
  focus: { id: 14, w: 160, h: 52, props: { words: yes, tier } },
  weather: { id: 15, w: 64, h: 24, props: { words: yes, tier, align } },
  notes: { id: 16, w: 160, h: (w) => LINE[w.size] * (w.rows + (w.show_text ? 1 : 0)), props: { ...rows(3, 5), size, show_text: yes, skip_next: yes, within: { int: [0, 255], default: 0 }, tier, press: { oneOf: ["item"], default: null } } },
  music: { id: 18, w: 160, h: (w) => LINE[w.size] * w.lines, props: { size, lines: { int: [1, 2], default: 2 }, player: yes, tier, press: { oneOf: ["item"], default: null } } },
  data: { id: 19, w: 96, h: (w) => 20 + LINE[w.size], props: { field: { field: ["data"], needed: true }, size, tier } },
  note: { id: 17, w: 160, h: 52, props: { show_text: yes, within: { int: [0, 255], default: 0 }, tier, press: { oneOf: ["item"], default: null } } },
};
const FLAGS = { date: 1, words: 2, skip_next: 4, show_text: 8, player: 16 };
const OPS = { "<=": 1, ">": 2, ">=": 3, "==": 4, missing: 5, present: 6 };

/// The conditions the creator offers. A file may name others in the same form.
export const PRESETS = {
  soon: "next.in_min <= 10", far: "next.in_min > 10", event: "next.in_min present", noevent: "next.in_min missing and linked == 1",
  todo: "todos.count >= 1", agent: "agents.waiting >= 1", noagent: "agents.waiting == 0", late: "reminder.late == 1", route: "nav.road present",
  morning: "time <= 719", evening: "time >= 1080", noroute: "nav.road missing", notes: "notifications.count > 0", nonotes: "notifications.count == 0", newnotes: "notifications.new > 0", fresh: "notification.age_min <= 30", music: "music.playing == 1", track: "music.title present", nomusic: "music.title missing", lowbat: "battery <= 19",
};

const own = (o, k) => typeof k === "string" && Object.hasOwn(o, k);
const back = (o, v) => Object.keys(o).find((k) => o[k] === v);
const FIELD_OF = new Map(Object.entries(FIELDS).map(([name, [id]]) => [id, name]));
const KIND_OF = new Map(Object.entries(KINDS).map(([name, k]) => [k.id, name]));
const plain = (v) => v !== null && typeof v === "object" && !Array.isArray(v);

/// A widget with every property it can have, the ones left out at their defaults.
export function filled(w) {
  const out = { ...w };
  for (const [k, p] of Object.entries(KINDS[w.kind].props)) if (out[k] === undefined) out[k] = p.default ?? null;
  return out;
}
/// The height a widget must have, or the range it may have.
export function heightOf(w) {
  const h = KINDS[w.kind].h;
  return typeof h === "function" ? h(filled(w)) : h;
}

/// Other letters as plain ones, and what has no plain letter left out: the glasses take ASCII.
export function fold(text) {
  return String(text).normalize("NFD").replace(/[\u2018\u2019]/g, "'").replace(/[\u201c\u201d]/g, '"').replace(/[\u2013\u2014]/g, "-").replace(/\u2026/g, "...").replace(/[^ -~]/g, "");
}

// ---------------------------------------------------------------- templates and conditions

/// The parts of a text: words as strings, fields as `{field}`. Throws where it is not one.
export function parseTemplate(text) {
  if (typeof text !== "string" || !text.trim()) throw Error("it has no words");
  const parts = [];
  for (const m of text.matchAll(/\{([^{}]*)\}|([^{}]+)|[{}]/g)) {
    if (m[1] !== undefined) {
      if (!own(FIELDS, m[1]) || !["text", "number", "time"].includes(FIELDS[m[1]][1])) throw Error(`there is no field "${m[1].slice(0, 24)}" for text`);
      parts.push({ field: m[1] });
    } else if (m[2] !== undefined) {
      if (/[^ -~]/.test(m[2])) throw Error("it has letters the glasses cannot show");
      parts.push(m[2]);
    } else throw Error("a brace is not closed");
  }
  return parts;
}
const templateBytes = (text) => {
  const out = [];
  for (const p of parseTemplate(text)) if (typeof p === "string") for (const ch of p) out.push(ch.charCodeAt(0)); else out.push(1, FIELDS[p.field][0]);
  if (out.length > LIMITS.stringBytes) throw Error(`it is ${out.length} bytes, and ${LIMITS.stringBytes} is the most`);
  return out;
};

/// One or two tests: `next.in_min <= 10 and linked == 1`. Throws where it is not that.
export function parseCondition(text) {
  if (typeof text !== "string" || text.length > 120) throw Error("it is not a condition");
  const tests = text.trim().split(/ +and +/);
  if (tests.length > 2) throw Error("it has more than two tests");
  return tests.map((t) => {
    const m = /^([a-z._]+) +(?:(<=|>=|>|==) *(\d{1,5})|(missing|present))$/.exec(t);
    if (!m || !own(FIELDS, m[1])) throw Error(`"${t.slice(0, 40)}" is not a test`);
    const type = FIELDS[m[1]][1];
    if (type === "list" || type === "live" || type === "data" || (m[2] && !["number", "time", "flag"].includes(type))) throw Error(`"${m[1]}" cannot be tested so`);
    const value = m[2] ? Number(m[3]) : 0;
    if (value > 65535) throw Error("the number is too large");
    return { field: m[1], op: m[2] || m[4], value };
  });
}
const conditionText = (tests) => tests.map((t) => (t.op === "missing" || t.op === "present" ? `${t.field} ${t.op}` : `${t.field} ${t.op} ${t.value}`)).join(" and ");
/// Whether a condition holds. `get` gives a field's value, or nothing while it is not known.
export function holds(text, get) {
  return parseCondition(text).every(({ field, op, value }) => {
    const v = get(field), known = v !== undefined && v !== null && v !== "";
    if (op === "missing") return !known;
    if (op === "present" || !known) return known && op === "present";
    return op === "<=" ? +v <= value : op === ">" ? +v > value : op === ">=" ? +v >= value : +v === value;
  });
}

// ---------------------------------------------------------------- the check

/// Everything wrong with a layout: `[{page, index, code, message}]`, `index` the widget's place
/// on its page. An empty list means it can be sent. Never throws, whatever it is given.
export function validate(doc) {
  const errors = [], say = (code, message, page = null, index = null) => errors.push({ page, index, code, message });
  if (!plain(doc)) return say("not-a-layout", "This is not a dashboard."), errors;
  if (!Number.isInteger(doc.format) || doc.format < 1 || doc.format > VERSION) return say("version", Number.isInteger(doc.format) && doc.format > VERSION ? "This dashboard is from a newer version of Lens." : "This is not a dashboard."), errors;
  for (const k of Object.keys(doc)) if (!["format", "name", "pages", "when"].includes(k)) say("unknown-key", `"${k.slice(0, 24)}" is not part of a dashboard.`);
  if (typeof doc.name !== "string" || !doc.name.trim() || doc.name.length > LIMITS.name || /[^ -~]/.test(doc.name)) say("name", `The name must have 1 to ${LIMITS.name} plain letters.`);
  const when = doc.when === undefined ? {} : doc.when, known = new Set();
  if (!plain(when)) say("condition", "The conditions are not a list of names.");
  else for (const [name, text] of Object.entries(when)) {
    try { parseCondition(text); known.add(name); } catch (e) { say("condition", `The condition "${name.slice(0, 24)}": ${e.message}.`); }
  }
  if (!plain(doc.pages)) return say("pages", "The dashboard has no pages."), errors;
  for (const p of Object.keys(doc.pages)) if (!PAGE_NAMES.includes(p)) say("pages", `There is no page "${p.slice(0, 24)}".`);
  let total = 0;
  const strings = new Set(), conditions = new Set();
  for (const page of PAGE_NAMES) {
    const list = own(doc.pages, page) ? doc.pages[page] : undefined;
    if (list === undefined) { if (page === "home") say("empty", "The home page is empty. Add something to it.", page); continue; }
    if (!Array.isArray(list)) { say("pages", "A page must be a list of widgets.", page); continue; }
    if (!list.length && page === "home") say("empty", "The home page is empty. Add something to it.", page);
    if (list.length > LIMITS.pageWidgets) { say("too-many", `A page holds ${LIMITS.pageWidgets} widgets.`, page); total += list.length; continue; }
    total += list.length;
    for (let index = 0; index < list.length; index++) checkWidget(list[index], (code, message) => say(code, message, page, index), { when, known, strings, conditions });
  }
  if (total > LIMITS.widgets) say("too-many", `A dashboard holds ${LIMITS.widgets} widgets.`);
  if (conditions.size > LIMITS.conditions) say("too-many", `A dashboard holds ${LIMITS.conditions} conditions.`);
  if (strings.size > LIMITS.strings) say("too-many", `A dashboard holds ${LIMITS.strings} different texts.`);
  if (!errors.length) {
    const bytes = encode(doc).length;
    if (bytes > LIMITS.bytes) say("too-large", `The dashboard is ${bytes} bytes, and the glasses take ${LIMITS.bytes}. Use fewer widgets or shorter words.`);
  }
  return errors;
}

function checkWidget(w, say, { when, known, strings, conditions }) {
  if (!plain(w) || !own(KINDS, w.kind)) return say("kind", "This kind of widget is not known.");
  const kind = KINDS[w.kind];
  let sound = true;
  const bad = (code, message) => { sound = false; say(code, message); };
  for (const k of Object.keys(w)) if (!["kind", "box", "when"].includes(k) && !own(kind.props, k)) bad("unknown-key", `A ${w.kind} has no "${k.slice(0, 24)}".`);
  for (const [k, p] of Object.entries(kind.props)) {
    const v = w[k];
    if (v === undefined) { if (p.needed) bad("missing", `A ${w.kind} needs "${k}".`); continue; }
    if (p.template) { try { templateBytes(v); strings.add(v); } catch (e) { bad("text", `The words cannot be sent: ${e.message}.`); } }
    else if (p.field) { if (!own(FIELDS, v) || !p.field.includes(FIELDS[v][1])) bad("field", `A ${w.kind} cannot show "${String(v).slice(0, 24)}".`); }
    else if (p.oneOf) { if (!p.oneOf.includes(v)) bad("value", `"${k}" cannot be "${String(v).slice(0, 24)}".`); }
    else if (p.int) { if (!Number.isInteger(v) || v < p.int[0] || v > p.int[1]) bad("value", `"${k}" must be ${p.int[0]} to ${p.int[1]}.`); }
    else if (typeof v !== "boolean") bad("value", `"${k}" must be true or false.`);
  }
  if (w.when !== undefined) {
    if (!own(when, w.when)) bad("condition", "It names a condition that is not in the file.");
    else if (known.has(w.when)) conditions.add(conditionText(parseCondition(when[w.when])));
  }
  if (sound && w.press === "tick" && !["today", "todos"].includes(w.from)) bad("press", "Only to-dos can be ticked off.");
  if (sound && w.style === "times" && !["today", "agenda"].includes(w.from)) bad("value", "Only events have a column of times.");
  if (sound && w.skip_next && w.kind === "list" && !["today", "agenda"].includes(w.from)) bad("value", "Only events have a next one to leave out.");
  const f = sound ? filled(w) : null;
  if (f && f.tier === "quiet" && (f.size === 16 || w.kind === "live")) bad("quiet", "Small words cannot be quiet: they vanish in daylight.");
  // The box: whole pixels, the height its rows need, inside the clear part, off the signs.
  const b = w.box;
  if (!Array.isArray(b) || b.length !== 4 || !b.every(Number.isInteger)) return say("box", "Its place must be four whole numbers.");
  const [x, y, wide, high] = b;
  if (wide < kind.w) say("small", `It must be at least ${kind.w} wide.`);
  if (sound || typeof kind.h !== "function") {
    const h = heightOf(w);
    if (Array.isArray(h) ? high < h[0] || high > h[1] : high !== h) say("height", Array.isArray(h) ? `Its height must be ${h[0]} to ${h[1]}.` : `Its height must be ${h}.`);
  }
  if (kind.square && wide !== high) say("height", "It must be as wide as it is high.");
  if (x < SAFE.l || y < SAFE.t || x + wide > SAFE.r || y + high > SAFE.b) say("outside", "It is outside the clear part of the display.");
  else if (inCorner(x, y, wide, high)) say("corner", "It covers the place of the microphone and battery signs.");
}
export const inCorner = (x, y, w, h) => x + w > CORNER.l && x < CORNER.r && y < CORNER.b && y + h > CORNER.t;

// ---------------------------------------------------------------- one way to write each layout

/// The same layout written the one agreed way: properties in order, defaults left out, conditions
/// named and ordered as the bytes give them back. The layout must be free of errors.
export function normalize(doc) {
  const when = {}, names = new Map(), pages = {};
  for (const page of PAGE_NAMES) {
    if (!doc.pages[page]?.length) continue;
    pages[page] = doc.pages[page].map((w) => {
      const out = { kind: w.kind, box: [...w.box] };
      for (const [k, p] of Object.entries(KINDS[w.kind].props)) if (w[k] !== undefined && w[k] !== null && w[k] !== p.default) out[k] = w[k];
      if (w.when !== undefined) {
        const text = conditionText(parseCondition(doc.when[w.when]));
        if (!names.has(text)) { const name = back(PRESETS, text) ?? `rule${names.size + 1}`; names.set(text, name); when[name] = text; }
        out.when = names.get(text);
      }
      return out;
    });
  }
  const fields = (text) => parseTemplate(text).flatMap((p) => p.field ?? []);
  const asks = [...Object.values(pages).flat().flatMap((w) => (w.text ? fields(w.text) : [])), ...Object.values(when).flatMap((c) => parseCondition(c).map((t) => t.field))];
  const format = Math.max(1, ...Object.values(pages).flat().map((w) => since(KINDS[w.kind].id, true)), ...asks.map((f) => since(FIELDS[f][0])));
  return { format, name: doc.name, pages, when };
}

/// The file's text: a widget a line, so two versions can be compared by eye.
export function fileText(doc) {
  const f = normalize(doc), J = JSON.stringify;
  return `{\n "format": ${f.format},\n "name": ${J(f.name)},\n "pages": {\n${Object.entries(f.pages).map(([p, l]) => `  ${J(p)}: [${l.map((w) => "\n   " + J(w)).join(",")}]`).join(",\n")}\n },\n "when": ${J(f.when)}\n}\n`;
}

/// A file from somebody else. Known parts are taken with every value held to its limits, and the
/// rest is left out: `{doc, lost, moved}`, how many widgets were dropped and how many had to be
/// changed. Throws, with words for the person, when it is no dashboard at all.
export function openFile(text) {
  if (typeof text !== "string" || new TextEncoder().encode(text).length > LIMITS.fileBytes) throw Error("The file is too large for a dashboard.");
  let f;
  try { f = JSON.parse(text); } catch { throw Error("This is not a dashboard file."); }
  if (!plain(f) || !Number.isInteger(f.format) || !plain(f.pages)) throw Error("This is not a dashboard file.");
  if (f.format > VERSION) throw Error("This file is from a newer version. Update Lens to open it.");
  if (f.format < 1) throw Error("This is not a dashboard file.");
  const when = plain(f.when) ? f.when : {}, out = { format: 1, name: fold(f.name ?? "").trim().slice(0, LIMITS.name).trim() || "My dashboard", pages: { home: [] }, when: {} };
  let lost = 0, moved = 0, total = 0;
  for (const page of PAGE_NAMES) {
    const list = own(f.pages, page) && Array.isArray(f.pages[page]) ? f.pages[page] : [], kept = [];
    for (const q of list) {
      const w = kept.length < LIMITS.pageWidgets && total < LIMITS.widgets ? tamed(q, when) : null;
      if (!w) { lost++; continue; }
      if (w.when !== undefined) out.when[w.when] = when[w.when];
      if (JSON.stringify(w.box) !== JSON.stringify(q.box)) moved++;
      kept.push(w); total++;
    }
    if (kept.length || page === "home") out.pages[page] = kept;
  }
  // What is still too much for the bytes goes from the end.
  const last = () => PAGE_NAMES.findLast((p) => out.pages[p]?.length);
  while (last() && validate(out).some((e) => e.code === "too-many" || e.code === "too-large")) { out.pages[last()].pop(); lost++; }
  return { doc: last() && out.pages.home.length ? normalize(out) : out, lost, moved };
}
const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
function tamed(q, when) {
  if (!plain(q) || !own(KINDS, q.kind) || !Array.isArray(q.box) || q.box.length !== 4) return null;
  const kind = KINDS[q.kind], w = { kind: q.kind, box: [0, 0, 0, 0] };
  for (const [k, p] of Object.entries(kind.props)) {
    let v = q[k];
    if (p.template) { v = typeof v === "string" ? fold(v) : v; try { templateBytes(v); } catch { return null; } }
    else if (p.field) { if (!own(FIELDS, v) || !p.field.includes(FIELDS[v][1])) v = undefined; }
    else if (p.int) v = Number.isFinite(v) ? clamp(Math.round(v), ...p.int) : undefined;
    else if (p.oneOf ? !p.oneOf.includes(v) : typeof v !== "boolean") v = undefined;
    if (v === undefined && p.needed) return null;
    if (v !== undefined) w[k] = v;
  }
  if (q.when !== undefined) {
    if (!own(when, q.when)) return null;
    try { parseCondition(when[q.when]); } catch { return null; }
    w.when = q.when;
  }
  if (w.press === "tick" && !["today", "todos"].includes(w.from)) delete w.press;
  if (w.kind === "list" && !["today", "agenda"].includes(w.from)) { delete w.style; delete w.skip_next; }
  if (w.tier === "quiet" && (w.size === 16 || w.kind === "live")) delete w.tier;
  for (const k of ["rows", "lines"]) while (w[k] > 1 && heightOf(w) > SAFE.b - SAFE.t) w[k]--;
  const n = q.box.map((v) => (Number.isFinite(v) ? Math.round(clamp(v, -9999, 9999)) : 0));
  w.box = fit(w, n[0], n[1], n[2], n[3]);
  return w;
}

/// The nearest box a widget may have: whole pixels, a size it can be, inside the clear part and
/// off the signs. Everything that moves or sizes a widget ends here.
export function fit(w, x, y, wide, high) {
  const kind = KINDS[w.kind], most = { w: SAFE.r - SAFE.l, h: SAFE.b - SAFE.t };
  const h = heightOf(w);
  high = Array.isArray(h) ? clamp(Math.round(high), h[0], h[1]) : h;
  wide = kind.square ? high : clamp(Math.round(wide), kind.w, most.w);
  x = clamp(Math.round(x), SAFE.l, SAFE.r - wide);
  y = clamp(Math.round(y), SAFE.t, Math.max(SAFE.t, SAFE.b - high));
  if (inCorner(x, y, wide, high)) {
    // It stops at the edge it is nearest to: left of the signs, or under them.
    const left = x - (CORNER.l - wide), down = CORNER.b - y, canLeft = CORNER.l - wide >= SAFE.l, canDown = CORNER.b + high <= SAFE.b;
    if (canLeft && (left <= down || !canDown)) x = CORNER.l - wide;
    else if (canDown) y = CORNER.b;
    else wide = CORNER.l - x;
  }
  return [x, y, wide, high];
}

// ---------------------------------------------------------------- bytes

function encode(doc) {
  const f = normalize(doc), strings = [], conds = Object.keys(f.when), pages = [], widgets = [];
  const stringAt = (text) => { const bytes = templateBytes(text), key = bytes.join(); let i = strings.findIndex((s) => s.join() === key); if (i < 0) i = strings.push(bytes) - 1; return i; };
  for (const [page, list] of Object.entries(f.pages)) {
    pages.push(PAGE_NAMES.indexOf(page), widgets.length, list.length, 0);
    for (const short of list) {
      const w = filled(short), [x, y, wide, high] = w.box, field = w.field ?? w.from;
      widgets.push([
        KINDS[w.kind].id, SIZES.indexOf(w.size ?? 16) | TIERS.indexOf(w.tier) << 2 | ALIGNS.indexOf(w.align ?? "left") << 4,
        x & 255, x >> 8, y, high, wide & 255, wide >> 8,
        w.text ? stringAt(w.text) : 255, field ? FIELDS[field][0] : 0, w.when ? conds.indexOf(w.when) : 255, w.press ? PRESSES[w.press] : 0,
        w.icon ? ICONS[w.icon] : 0, Object.entries(FLAGS).reduce((n, [k, bit]) => n | (w[k] ? bit : 0), 0), w.rows ?? w.lines ?? 0,
        w.max ?? w.within ?? (w.far ? FIELDS[w.far][0] : w.style === "times" ? 1 : 0),
      ]);
    }
  }
  const tests = conds.flatMap((c) => { const t = parseCondition(f.when[c]); return [0, 1].flatMap((i) => (t[i] ? [FIELDS[t[i].field][0], OPS[t[i].op], t[i].value & 255, t[i].value >> 8] : [0, 0, 0, 0])); });
  const text = strings.flatMap((s) => [s.length, ...s]);
  const name = Array.from({ length: LIMITS.name }, (_, i) => f.name.charCodeAt(i) || 0);
  return Uint8Array.from([0x44, 0x4c, f.format, 0, pages.length / 4, widgets.length, conds.length, strings.length, text.length & 255, text.length >> 8, 0, 0, ...name, ...pages, ...widgets.flat(), ...tests, ...text]);
}

/// The bytes for the glasses. Throws the first thing wrong with a layout that has something wrong.
export function pack(doc) {
  const errors = validate(doc);
  if (errors.length) throw Object.assign(Error(errors[0].message), { errors });
  return encode(doc);
}

/// Bytes back to a layout, with every check the glasses make. Throws on anything out of order.
export function unpack(bytes) {
  const no = (what, widget) => { throw Error(widget === undefined ? what : `widget ${widget}: ${what}`); };
  if (!(bytes instanceof Uint8Array)) no("not bytes");
  if (bytes.length > LIMITS.bytes) no("too large");
  if (bytes.length < 32 || bytes[0] !== 0x44 || bytes[1] !== 0x4c) no("not a layout");
  if (bytes[2] < 1 || bytes[2] > VERSION) no("another version");
  const known = (id, kind) => { if (bytes[2] < since(id, kind)) no("something of a later version"); };
  const u16 = (at) => bytes[at] | bytes[at + 1] << 8, [pages, widgets, conds, strings] = bytes.subarray(4, 8), textBytes = u16(8);
  if (bytes[3] || bytes[10] || bytes[11]) no("a spare byte is set");
  if (pages < 1 || pages > 3 || widgets > LIMITS.widgets || conds > LIMITS.conditions || strings > LIMITS.strings) no("too many parts");
  const atW = 32 + 4 * pages, atC = atW + 16 * widgets, atS = atC + 8 * conds;
  if (bytes.length !== atS + textBytes) no("the length does not fit the parts");
  let name = "", ended = false;
  for (const c of bytes.subarray(12, 32)) { if (!c) ended = true; else if (ended || c < 32 || c > 126) no("a bad name"); else name += String.fromCharCode(c); }
  const texts = [];
  let at = atS;
  for (let i = 0; i < strings; i++) {
    const n = bytes[at];
    if (n === undefined || n < 1 || n > LIMITS.stringBytes || at + 1 + n > bytes.length) no("a bad string");
    let t = "";
    for (let j = at + 1; j <= at + n; j++) {
      const c = bytes[j];
      if (c === 1) { const f = j < at + n ? FIELD_OF.get(bytes[++j]) : undefined; if (!f) no("a bad field in a string"); known(bytes[j]); t += `{${f}}`; }
      else if (c < 32 || c > 126 || c === 0x7b || c === 0x7d) no("a bad letter in a string");
      else t += String.fromCharCode(c);
    }
    texts.push(t); at += 1 + n;
  }
  if (at !== bytes.length) no("bytes left over");
  const rules = [];
  for (let i = 0; i < conds; i++) {
    const tests = [];
    for (const o of [atC + 8 * i, atC + 8 * i + 4]) {
      const [f, op] = bytes.subarray(o, o + 2), value = u16(o + 2);
      if (!op) { if (f || value || o === atC + 8 * i) no("an empty test"); continue; }
      const field = FIELD_OF.get(f), word = back(OPS, op);
      if (!field || !word || (op >= 5 && value)) no("a bad test");
      known(f);
      tests.push({ field, op: word, value });
    }
    rules.push(conditionText(tests));
  }
  const doc = { format: 1, name, pages: {}, when: {} }, seen = [];
  let first = 0;
  for (let p = 0; p < pages; p++) {
    const [which, from, count, spare] = bytes.subarray(32 + 4 * p, 36 + 4 * p);
    if (which > 2 || (seen.length && which <= seen.at(-1)) || from !== first || !count || spare) no("a bad page");
    seen.push(which); first += count;
    if (first > widgets) no("a page has more widgets than there are");
    doc.pages[PAGE_NAMES[which]] = Array.from({ length: count }, (_, i) => widget(from + i));
  }
  if (first !== widgets) no("a widget is on no page");
  function widget(n) {
    const b = bytes.subarray(atW + 16 * n, atW + 16 * n + 16), kind = KIND_OF.get(b[0]);
    if (!kind) no("an unknown kind", n);
    known(b[0], true);
    const props = KINDS[kind].props, w = { kind, box: [b[2] | b[3] << 8, b[4], b[6] | b[7] << 8, b[5]] }, rest = { text: b[8] !== 255, field: b[9] !== 0, press: b[11] !== 0, icon: b[12] !== 0, flags: b[13], rows: b[14], extra: b[15] };
    const take = (k, v, given) => { if (given && v === undefined) no(`a bad ${k}`, n); if (given) w[k] = v; };
    if (b[1] & 0xc0 || (b[1] & 3) === 3 || (b[1] >> 4 & 3) === 3) no("a bad style", n);
    if (props.size) w.size = SIZES[b[1] & 3]; else if (b[1] & 3) no("a size it cannot have", n);
    if (props.align) w.align = ALIGNS[b[1] >> 4 & 3]; else if (b[1] & 0x30) no("a side it cannot have", n);
    w.tier = TIERS[b[1] >> 2 & 3];
    if (props.text) { take("string", texts[b[8]], true); w.text = w.string; delete w.string; } else if (rest.text) no("a string it cannot have", n);
    const field = props.field ? "field" : props.from ? "from" : null;
    if (field) take(field, FIELD_OF.get(b[9]), true); else if (rest.field) no("a field it cannot have", n);
    if (b[10] !== 255) { if (!rules[b[10]]) no("a bad condition", n); const name = back(PRESETS, rules[b[10]]) ?? `rule${b[10] + 1}`; doc.when[name] = rules[b[10]]; w.when = name; }
    if (props.press) take("press", back(PRESSES, b[11]), rest.press); else if (rest.press) no("a press it cannot have", n);
    if (props.icon) take("icon", back(ICONS, b[12]), rest.icon); else if (rest.icon) no("an icon it cannot have", n);
    for (const [k, bit] of Object.entries(FLAGS)) if (rest.flags & bit) { if (!props[k]) no("a flag it cannot have", n); w[k] = true; rest.flags &= ~bit; }
    if (rest.flags) no("an unknown flag", n);
    if (props.rows) w.rows = rest.rows; else if (props.lines) w.lines = rest.rows; else if (rest.rows) no("rows it cannot have", n);
    if (props.max) w.max = rest.extra;
    else if (props.within) w.within = rest.extra;
    else if (props.far) take("far", FIELD_OF.get(rest.extra), rest.extra !== 0);
    else if (props.style) { if (rest.extra > 1) no("a bad style", n); w.style = rest.extra ? "times" : "plain"; }
    else if (rest.extra) no("a last byte it cannot have", n);
    return w;
  }
  const errors = validate(doc);
  if (errors.length) no(errors[0].message + (errors[0].page ? ` (${errors[0].page}, ${errors[0].index})` : ""));
  return normalize(doc);
}

/// The checksum that goes with the bytes over the link and into storage (CRC-32, as in ZIP).
export function crc32(bytes) {
  let c = ~0;
  for (const b of bytes) { c ^= b; for (let i = 0; i < 8; i++) c = c >>> 1 ^ (c & 1 ? 0xedb88320 : 0); }
  return ~c >>> 0;
}
