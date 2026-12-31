// ---------------------------------------------------------------- what the editor offers
const WORDS = { "{date}": "Date", "{next.title}": "Next event: title", "{next.start}": "Next event: time", "{next.due}": "Next event: time, or minutes left", "{next.start} {next.title}": "Next event: time and title", "then {then.start} {then.title}": "The event after that", "{reminder}": "Next reminder", "{todos.line}": "How many to-dos", "{sky}": "Weather in words", "{agent.needs}": "Agent that needs me", "{agent.what}": "What the agent asks", "{agents.line}": "Agents at work", "{card}": "Last card", "{notifications.line}": "Notifications: how many are new", "{notification.app} - {notification.from}": "Newest notification: app and sender", "{notification.age}": "Newest notification: how long ago", "{music.title}": "Music: title", "{music.artist}": "Music: artist", "{music.title} - {music.artist}": "Music: title and artist", "{battery}%": "Glasses battery", "{phone.battery}%": "Phone battery", "{nav.road}": "Route: next road", "{nav.trip}": "Route: distance and arrival" };
const FIELD_NAMES = { time: "Time", date: "Date", weekday: "Day of the week", "next.title": "Next event's title", "next.start": "Next event's time", "next.in_min": "Minutes to the next event", "next.in": "Next event in words", "next.due": "Next event: time or minutes", "next.leave": "When to leave", "then.title": "Later event's title", "then.start": "Later event's time", "events.left": "Events left today", "todos.count": "Number of to-dos", "todos.line": "To-dos in words", reminder: "Reminder", temp: "Temperature", sky: "Weather in words", "rain.in_min": "Minutes to rain", sunset: "Sunset", place: "Town", "agents.waiting": "Agents waiting", "agents.line": "Agents in words", "agent.needs": "Agent that needs me", "agent.what": "What it asks", battery: "Glasses battery", "phone.battery": "Phone battery", "notifications.count": "Notifications kept", "notifications.new": "New notifications", "notifications.line": "New notifications in words", "notification.app": "Newest notification: app", "notification.from": "Newest notification: sender", "notification.age": "Newest notification: how long ago", "notification.age_min": "Minutes since the newest notification", card: "Last card", "nav.distance": "Distance to the turn", "nav.road": "Next road", "nav.trip": "Trip", "timer.in_min": "Timer: minutes left", "timer.name": "Timer: name", "music.title": "Music: title", "music.artist": "Music: artist", "music.album": "Music: album", "music.app": "Music: app that plays", "music.state": "Music: playing or paused", "music.playing": "Music: 1 while it plays", today: "Events and to-dos", agenda: "Events", todos: "To-dos", agents: "Agents", "data.1": "Data card 1", "data.2": "Data card 2", "data.3": "Data card 3", "live.all": "Everything", "live.agents": "Agents only" };
const SHOW = { soon: "An event is 10 minutes away or less", far: "The next event is further away than that", event: "An event is left today", noevent: "No event is left today", todo: "There are to-dos", agent: "An agent needs me", noagent: "No agent needs me", late: "The reminder is late", route: "A route is running", noroute: "No route is running", notes: "There are notifications", nonotes: "There are no notifications", newnotes: "A notification is new", fresh: "The newest notification is 30 minutes old or less", music: "Something is playing", track: "Something is playing or paused", nomusic: "Nothing is playing or paused", morning: "Before noon", evening: "After 6 in the evening", lowbat: "The battery is under 20%" };
const PRESS_NAMES = { tick: "Tick off the to-do", item: "Open it", "open:agents": "Open Agents", "open:cards": "Open Cards", "open:reminders": "Open Reminders", "open:agenda": "Open the agenda", "open:navigation": "Open the route", "open:notifications": "Open Notifications" };
const ICON_NAMES = { sky: "The weather now", sun: "Sun", moon: "Moon", partly: "Partly cloudy", cloud: "Cloud", rain: "Rain", snow: "Snow", calendar: "Calendar", timer: "Timer", bell: "Bell", pause: "Pause", battery: "Battery", todo: "Tick", spark: "Spark", left: "Arrow left", right: "Arrow right" };
const KIND_NAMES = { text: "Text", clock: "Clock", number: "Large number", countdown: "Countdown", icon: "Icon", line: "Line", bar: "Bar", ring: "Ring", list: "List", live: "Happening now", dayline: "Day line", rain: "Rain in the next hour", turn: "Next turn", focus: "Next event", weather: "Weather", music: "Now playing", data: "Data card", notes: "Notification rows", note: "Newest notification" };
const mk = (kind, box, o = {}) => ({ id: 0, ...filled({ kind, box, ...o }), when: null });
const PALETTE = [
  ["Time", [["Clock", "clock", [120, 40]], ["Clock and date", "clock", [188, 24], { date: true }], ["Date", "text", [104, 24], { text: "{date}", tier: "quiet" }], ["Day line", "dayline", [428, 44]]]],
  ["Your day", [["Next event", "focus", [264, 52]], ["Countdown", "countdown", [168, 56], { field: "next.in_min", far: "next.start" }], ["Events", "list", [428, 72], { from: "agenda", rows: 3 }], ["Agenda with times", "list", [428, 96], { from: "agenda", rows: 4, style: "times" }], ["To-dos", "list", [428, 72], { from: "todos", rows: 3, press: "tick" }], ["Events and to-dos", "list", [428, 96], { from: "today", rows: 4, press: "tick" }], ["Reminder", "text", [264, 24], { text: "{reminder}", icon: "bell" }]]],
  ["Notifications", [["Newest notification", "note", [428, 52], { press: "item" }], ["Notification rows", "notes", [428, 72], { rows: 3, press: "item" }], ["How many are new", "text", [90, 20], { text: "{notifications.line}", size: 16, icon: "bell" }]]],
  ["Around you", [["Weather", "weather", [160, 24], { words: true }], ["Rain", "rain", [168, 40]], ["Now playing", "music", [300, 48], { press: "item" }], ["Now playing, one line", "music", [428, 24], { lines: 1, press: "item" }], ["Happening now", "live", [152, 60], { from: "live.all", rows: 3 }], ["Agents", "list", [428, 72], { from: "agents", rows: 3, press: "item" }], ["Next turn", "turn", [280, 88]], ["Last card", "text", [428, 48], { text: "{card}", lines: 2 }], ["Data card", "data", [200, 44], { field: "data.1" }], ["Battery", "text", [72, 20], { text: "{battery}%", size: 16, icon: "battery" }], ["Battery ring", "ring", [64, 64], { field: "battery" }], ["Battery bar", "bar", [120, 8], { field: "battery" }]]],
  ["Plain", [["My own words", "text", [160, 24], { text: "Hello" }], ["Line", "line", [428, 2]], ["Icon", "icon", [24, 24], { icon: "bell" }], ["Large number", "number", [120, 40], { field: "temp" }]]],
];
const PAGES = { left: "Left", home: "Home", right: "Right" }, LEFT = SAFE.l, FULL = SAFE.r - SAFE.l;
const nameOf = (w) => (w.kind === "text" ? WORDS[w.text] ?? `"${w.text}"` : w.kind === "list" ? FIELD_NAMES[w.from] : w.kind === "data" ? FIELD_NAMES[w.field] : w.kind === "clock" && w.date ? "Clock and date" : ["ring", "bar", "number"].includes(w.kind) ? `${KIND_NAMES[w.kind]}: ${FIELD_NAMES[w.field].toLowerCase()}` : KIND_NAMES[w.kind]);

// ---------------------------------------------------------------- state, undo, file
// In here a widget has every property, an `id`, and in `when` the condition itself, not its name.
let doc, sel = null, page = "home", tab = "add", days = [...DAYS], day = days[0], room = false, snapping = true, seq = 1, crownUi = { chosen: null, done: new Set() };
let undo = [], redo = [], lastKey = "", lastAt = 0, clip = null, dirty = false, records = [], guides = [], drag = null, faults = [], found = [], current = { id: null, text: "" };
const $ = (id) => document.getElementById(id), list = () => doc.pages[page], chosen = () => list().find((w) => w.id === sel);
const COARSE = matchMedia("(pointer: coarse)");
/// Top to bottom: the order of the file is the order the crown goes in, and what is urgent first.
const order = () => { for (const p in doc.pages) doc.pages[p].sort((a, b) => a.box[1] - b.box[1] || a.box[0] - b.box[0]); };
function toSource(d = doc) {
  const pages = {}, when = {}, names = new Map();
  for (const p of PAGE_NAMES) if (p === "home" || d.pages[p]?.length) pages[p] = (d.pages[p] ?? []).map(({ id, when: rule, ...w }) => {
    const out = { kind: w.kind, box: w.box };
    for (const k of Object.keys(KINDS[w.kind].props)) if (w[k] !== null && w[k] !== undefined) out[k] = w[k];
    if (rule) { if (!names.has(rule)) { const n = Object.keys(PRESETS).find((k) => PRESETS[k] === rule) ?? `rule${names.size + 1}`; names.set(rule, n); when[n] = rule; } out.when = names.get(rule); }
    return out;
  });
  return { format: VERSION, name: d.name, pages, when };
}
function fromSource(f) {
  const pages = { home: [], left: [], right: [] };
  for (const p of PAGE_NAMES) for (const w of f.pages[p] ?? []) pages[p].push({ id: seq++, ...filled({ ...w, box: [...w.box] }), when: w.when ? f.when[w.when] : null });
  return { name: f.name, pages };
}
const textOf = () => fileText(toSource());
function remember(before, key) { const now = performance.now(); if (key && key === lastKey && now - lastAt < 900) { lastAt = now; return; } undo.push(before); if (undo.length > 100) undo.shift(); redo = []; lastKey = key || ""; lastAt = now; }
function change(fn, key) { const before = JSON.stringify(doc); fn(); order(); if (JSON.stringify(doc) !== before) remember(before, key); changed(); }
function step(from, to) { if (!from.length) return; to.push(JSON.stringify(doc)); doc = JSON.parse(from.pop()); lastKey = ""; if (!chosen()) sel = null; changed(); }
function changed() { judge(); draw(); panelsSoon(); later(); }
/// The format's own check, on every change: what fails it can be neither saved nor sent.
function judge() { const at = (e) => (e.index == null ? null : doc.pages[e.page][e.index].id); faults = validate(toSource()).map((e) => ({ ...e, id: at(e) })); }
let keepT = 0, checkT = 0;
function later() { clearTimeout(checkT); checkT = setTimeout(runChecks, 120); clearTimeout(keepT); keepT = setTimeout(() => store.draft(JSON.stringify({ id: current.id, text: textOf() })), 500); live(); }
/// Puts another dashboard on the table. What was there can be had back with undo.
function put(d, now = { id: null, text: "" }) { if (doc) remember(JSON.stringify(doc)); doc = d; current = now; sel = null; page = "home"; crownUi = { chosen: null, done: new Set() }; $("crown").textContent = ""; changed(); }

// ---------------------------------------------------------------- where dashboards are kept
// In Lens: its own folder, through the one bridge there is. In a browser: that browser's storage.
const lens = window.webkit?.messageHandlers?.lens, ask = (o) => lens.postMessage(o);
const kept = { get: () => { try { return JSON.parse(localStorage.getItem("iodash.library")) ?? {}; } catch { return {}; } }, set: (o) => { try { localStorage.setItem("iodash.library", JSON.stringify(o)); } catch { throw Error("This browser keeps nothing for a page opened from a file. Use Share to keep it as a file."); } } };
const store = lens ? {
  list: () => ask({ do: "list" }), load: (id) => ask({ do: "load", id }), save: (id, text) => ask({ do: "save", id, text }), remove: (id) => ask({ do: "delete", id }), rename: (id, name) => ask({ do: "rename", id, name }),
  draft: (text) => ask({ do: "draft", text }).catch(() => {}), getDraft: () => ask({ do: "getDraft" }),
} : {
  list: async () => Object.entries(kept.get()).map(([id, t]) => ({ id, name: JSON.parse(t).name, text: t })).sort((a, b) => a.name.localeCompare(b.name)), load: async (id) => kept.get()[id],
  save: async (id, text) => { const o = kept.get(); id ??= "d" + Date.now().toString(36); o[id] = text; kept.set(o); return id; }, remove: async (id) => { const o = kept.get(); delete o[id]; kept.set(o); },
  rename: async (id, name) => { const o = kept.get(); o[id] = fileText({ ...openFile(o[id]).doc, name }); kept.set(o); }, draft: async (text) => { try { localStorage.setItem("iodash.draft", text); } catch {} }, getDraft: async () => { try { return localStorage.getItem("iodash.draft"); } catch { return null; } },
};
const words = (e) => String(e?.message ?? e);

// ---------------------------------------------------------------- drawing the screen
// The picture is drawn at a whole number of the screen's own points for each point of the glasses,
// and starts on a whole one, with no smoothing: what is seen here is what the glasses draw.
const G = new Glass(), GC = new Glass(), shown = document.createElement("canvas"); shown.width = W; shown.height = H;
const sg = shown.getContext("2d"), pix = sg.createImageData(W, H), vg = $("glass").getContext("2d"), og = $("over").getContext("2d");
let zoom = 2, scale = 2, litNow = 0, roomPic = null;
function makeRoom() {
  const c = document.createElement("canvas"); c.width = W; c.height = H; const g = c.getContext("2d"); let n = 7; const rnd = (a, b) => { n = (n * 16807) % 2147483647; return a + (b - a) * n / 2147483647; };
  const sky = g.createLinearGradient(0, 0, 0, H); sky.addColorStop(0, "#8d8f92"); sky.addColorStop(1, "#3a3836"); g.fillStyle = sky; g.fillRect(0, 0, W, H);
  for (let i = 0; i < 26; i++) { const v = rnd(25, 170) | 0; g.fillStyle = `rgb(${v},${v * .96 | 0},${v * .92 | 0})`; const x = rnd(-40, W), h = rnd(30, 170), y = rnd(60, H + 30); g.fillRect(x, y - h, rnd(30, 140), h); }
  g.fillStyle = "#ece9e2"; g.fillRect(330, 8, 140, 88); for (let i = 0; i < 60; i++) { const v = rnd(40, 225) | 0; g.strokeStyle = `rgb(${v},${v},${v})`; g.lineWidth = rnd(1, 3); const x = rnd(0, W), y = rnd(0, H); g.beginPath(); g.moveTo(x, y); g.lineTo(x + rnd(-60, 60), y + rnd(-10, 10)); g.stroke(); }
  g.fillStyle = "rgba(0,0,0,.45)"; g.fillRect(0, 0, W, H); return c;
}
function fitScreen() {
  const d = devicePixelRatio || 1, r = $("stage").getBoundingClientRect(); if (!r.width) return;
  // Fitted to the width, and on a low screen to the height, so the tools under it stay in reach.
  zoom = Math.max(1, Math.min(Math.floor(r.width * d / W + 1e-6), Math.max(1, Math.floor(innerHeight * .5 * d / H)))); scale = zoom / d;
  const s = $("screen"); s.style.width = W * scale + "px"; s.style.height = H * scale + "px"; s.style.marginLeft = Math.round((r.left + (r.width - W * scale) / 2) * d) / d - r.left + "px"; $("stage").style.paddingTop = Math.ceil(r.top * d - 1e-3) / d - r.top + "px";
  for (const c of [$("glass"), $("over")]) { c.width = W * zoom; c.height = H * zoom; } og.setTransform(zoom, 0, 0, zoom, 0, 0); draw();
}
function draw() { if (dirty) return; dirty = true; requestAnimationFrame(paint); }
function paint() {
  dirty = false; records = drawPage(G, list(), day, crownUi); litNow = G.levels(pix); sg.putImageData(pix, 0, 0);
  const lay = (g, ...at) => { g.globalCompositeOperation = "source-over"; g.imageSmoothingEnabled = false; if (room) { g.drawImage(roomPic ??= makeRoom(), ...at); g.globalCompositeOperation = "lighter"; } g.drawImage(shown, ...at); g.globalCompositeOperation = "source-over"; };
  lay(vg, 0, 0, W * zoom, H * zoom); overlay(); magnify(lay);
  $("stats").textContent = `Light ${litNow.toFixed(1)}% on this page now. ${faults.length ? "" : `${pack(toSource()).length} of ${LIMITS.bytes} bytes.`}`;
}
const resizable = (w) => { const k = KINDS[w.kind], h = heightOf(w); return { w: !k.square, s: k.square || Array.isArray(h) || "rows" in k.props || "lines" in k.props }; };
function handles(w) { const [x, y, wide, high] = w.box, c = resizable(w), a = c.w ? [["w", x, y + high / 2], ["e", x + wide, y + high / 2]] : []; if (c.s) a.push(["s", x + wide / 2, y + high]); return a; }
function overlay() {
  og.clearRect(0, 0, W, H); const px = 1 / scale; og.lineWidth = px; og.font = `${12 * px}px system-ui`; const lit = new Map(records.map((r) => [r.w.id, r]));
  if (drag) { og.strokeStyle = "rgba(255,255,255,.3)"; og.setLineDash([3 * px, 3 * px]); og.strokeRect(SAFE.l, SAFE.t, FULL, SAFE.b - SAFE.t); og.strokeRect(CORNER.l, CORNER.t, CORNER.r - CORNER.l, CORNER.b - CORNER.t); og.setLineDash([]); }
  for (const w of list()) {
    const r = lit.get(w.id), [x, y, wide, high] = w.box, bad = faults.find((f) => f.id === w.id);
    if (bad) { og.strokeStyle = og.fillStyle = "#ff615a"; og.strokeRect(x, y, wide, high); continue; }
    // A widget with nothing to draw is outlined, unless another has its place just now.
    if (r?.bb || (w.id !== sel && list().some((o) => o !== w && lit.get(o.id)?.bb && o.box[0] < x + wide && x < o.box[0] + o.box[2] && o.box[1] < y + high && y < o.box[1] + o.box[3]))) continue; og.strokeStyle = "rgba(200,208,212,.45)"; og.setLineDash([3 * px, 3 * px]); og.strokeRect(x, y, wide, high); og.setLineDash([]);
    if (w.id === sel) continue;
    og.fillStyle = "rgba(215,222,225,.8)"; og.save(); og.beginPath(); og.rect(x, y, wide, Math.max(high, 15 * px)); og.clip(); og.fillText(nameOf(w) + (r ? ": nothing now" : ": hidden now"), x + 4 * px, y + 12 * px); og.restore();
  }
  const w = chosen(), k = COARSE.matches ? 6 : 4.5;
  if (w) {
    const [x, y, wide, high] = w.box; og.strokeStyle = og.fillStyle = "#ffb84d"; og.strokeRect(x - px, y - px, wide + 2 * px, high + 2 * px); for (const [, hx, hy] of handles(w)) { og.beginPath(); og.arc(hx, hy, k * px, 0, 7); og.fill(); }
    const bad = faults.find((f) => f.id === w.id); if (bad) { og.fillStyle = "#ff615a"; const under = y + high + 15 * px < H; og.fillText(bad.message, x, under ? y + high + 13 * px : y - 5 * px); }
  }
  og.strokeStyle = "#ffb84d"; for (const g of guides) { og.beginPath(); if (g.x != null) { og.moveTo(g.x, 0); og.lineTo(g.x, H); } else { og.moveTo(0, g.y); og.lineTo(W, g.y); } og.stroke(); }
}
/// While a finger is down: the part under it, twice as large again, at the top of the screen.
function magnify(lay) {
  const on = drag?.go && drag.touch && drag.now, box = $("loupe"); box.hidden = !on; if (!on) return;
  const c = box.firstElementChild, d = devicePixelRatio || 1, z = zoom * 2, vw = Math.min(innerWidth - 24, 340), vh = Math.min(112, Math.max(84, $("stage").getBoundingClientRect().top - 12)); c.width = Math.round(vw * d); c.height = Math.round(vh * d); c.style.width = c.width / d + "px"; c.style.height = c.height / d + "px";
  const g = c.getContext("2d"), hold = drag.side ? handles(drag.w).find(([s]) => s === drag.side) : null, sx = c.width / z, sy = c.height / z, x = Math.round(clamp((hold ? hold[1] : drag.now.x) - sx / 2, 0, W - sx)), y = Math.round(clamp((hold ? hold[2] : drag.now.y) - sy / 2, 0, H - sy));
  lay(g, -x * z, -y * z, W * z, H * z); g.imageSmoothingEnabled = false; g.drawImage($("over"), -x * z, -y * z, W * z, H * z);
  const [bx, by, bw, bh] = drag.w.box; box.lastElementChild.textContent = drag.side ? `${bw} x ${bh}` : `${bx}, ${by}`;
}

// ---------------------------------------------------------------- moving, snapping, sizing
// Every box goes through `fit`: whole pixels, inside the clear part, off the signs' corner.
const NEAR = 10, MIDDLE = [(SAFE.l + SAFE.r) / 2, (SAFE.t + SAFE.b) / 2];
/// The row the letters or numerals of a widget stand on, where it has one.
const baseOf = (w, y = w.box[1], h = w.box[3]) => (w.size ? y + BASELINE[w.size] : ["clock", "number", "countdown"].includes(w.kind) ? y + h : w.kind === "weather" ? y + 20 : null);
/// The nearest line within reach. The edges of the clear part pull harder than other widgets do, and
/// a shared baseline a little harder than an edge.
function near(values, targets) { let best = null; for (const [v, off, sort] of values) for (const [t, of, more = 0] of targets) { const d = Math.abs(v - t) - more; if (sort === of && d + more <= NEAR && (!best || d < best.d)) best = { d, at: t - off, line: t }; } return best; }
function targets(w, axis) {
  const t = axis ? [[SAFE.t, "edge", 5], [SAFE.b, "edge", 5], [MIDDLE[1], "middle"]] : [[SAFE.l, "edge", 5], [SAFE.r, "edge", 5], [CORNER.l, "edge"], [MIDDLE[0], "middle"]];
  for (const o of list()) if (o !== w) { const a = o.box[axis], n = o.box[axis + 2]; t.push([a, "edge"], [a + n, "edge"]); if (n % 2 === w.box[axis + 2] % 2) t.push([a + n / 2, "middle"]); const b = axis ? baseOf(o) : null; if (b != null) t.push([b, "base", 2]); }
  return t;
}
function moveTo(w, x, y, free) {
  const [, , wide, high] = w.box; let a = null, b = null;
  if (!free) {
    a = near([[x, 0, "edge"], [x + wide / 2, wide / 2, "middle"], [x + wide, wide, "edge"]], targets(w, 0)); const base = baseOf(w, 0, high);
    b = near([[y, 0, "edge"], [y + high / 2, high / 2, "middle"], [y + high, high, "edge"], ...(base == null ? [] : [[y + base, base, "base"]])], targets(w, 1));
    if (a) x = a.at; if (b) y = b.at;
  }
  w.box = fit(w, x, y, wide, high); guides = []; if (a && Math.abs(w.box[0] - a.at) < 1) guides.push({ x: a.line }); if (b && Math.abs(w.box[1] - b.at) < 1) guides.push({ y: b.line });
}
/// The furthest right a widget at this height may reach.
const rightOf = (x, y, high) => (y < CORNER.b && y + high > CORNER.t && x < CORNER.l ? CORNER.l : SAFE.r);
function resize(w, side, o, dx, dy, free) {
  guides = []; const kind = KINDS[w.kind], [x, y, wide, high] = o, snapX = (v) => { const a = free ? null : near([[v, 0, "edge"]], targets(w, 0)); if (a) guides.push({ x: a.line }); return Math.round(a ? a.line : v); };
  let box;
  if (side === "e") { const r = clamp(snapX(x + wide + dx), x + kind.w, rightOf(x, y, high)); box = [x, y, r - x, high]; } else if (side === "w") { const r = x + wide, l = clamp(snapX(x + dx), SAFE.l, r - kind.w); box = [l, y, r - l, high]; } else {
    const most = SAFE.b - y, h = heightOf(w);
    if (Array.isArray(h)) { const b = free ? null : near([[y + high + dy, 0, "edge"]], targets(w, 1)); let n = clamp(Math.round(b ? b.line - y : high + dy), h[0], Math.min(h[1], most)); if (kind.square) n = Math.min(n, rightOf(x, y, 1) - x); if (b && y + n === b.line) guides.push({ y: b.line }); box = [x, y, kind.square ? n : wide, n]; } else { const key = "rows" in kind.props ? "rows" : "lines", one = h / w[key]; w[key] = clamp(Math.round((high + dy) / one), 1, Math.min(kind.props[key].int[1], Math.floor(most / one))); box = [x, y, wide, one * w[key]]; }
  }
  if (!guides.every((g) => g.x == null || g.x === box[0] || g.x === box[0] + box[2])) guides = []; w.box = fit(w, ...box);
}
/// After a change of size, rows or kind of content: the nearest place it can be.
function settle(w) { if (w.size === 16 && w.tier === "quiet") w.tier = "text"; for (const k of ["rows", "lines"]) while (w[k] > 1 && heightOf(w) > SAFE.b - SAFE.t) w[k]--; w.box = fit(w, ...w.box); }
const at = (e) => { const r = $("over").getBoundingClientRect(); return { x: (e.clientX - r.left) / scale, y: (e.clientY - r.top) / scale, in: e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom }; };
/// A handle is taken from outside the box more than from inside, so a small widget can still be dragged.
function hitHandle(p, touch) { const w = chosen(); if (!w) return; const out = (touch ? 24 : 9) / scale, [, , wide, high] = w.box, inX = Math.min(out, wide / 5), inY = Math.min(out, high / 4); return handles(w).find(([s, x, y]) => (s === "s" ? Math.abs(p.x - x) <= Math.min(out * 1.5, wide / 3) && p.y >= y - inY && p.y <= y + out : Math.abs(p.y - y) <= Math.max(out, high / 2) && (s === "e" ? p.x >= x - inX && p.x <= x + out : p.x <= x + inX && p.x >= x - out)))?.[0]; }
const area = (w) => w.box[2] * w.box[3];
function hit(p, touch) { const s = (touch ? 8 : 3) / scale, lit = new Set(records.filter((r) => r.bb).map((r) => r.w.id)), under = list().filter(({ box: [x, y, w, h] }) => p.x >= x - s && p.x <= x + w + s && p.y >= y - s && p.y <= y + h + s); return under.find((w) => w.id === sel) ?? under.sort((a, b) => lit.has(b.id) - lit.has(a.id) || area(a) - area(b))[0]; }
$("over").addEventListener("pointerdown", (e) => {
  if (e.button || drag) return; const touch = e.pointerType !== "mouse", p = at(e), side = hitHandle(p, touch), w = side ? chosen() : hit(p, touch), was = sel; if (w?.id !== sel) { sel = w ? w.id : null; if (w) tab = "edit"; panels(); }
  if (w) { drag = { w, side, p, box: [...w.box], before: JSON.stringify(doc), go: false, touch, px: e.clientX, py: e.clientY, pid: e.pointerId, again: was === w.id }; try { $("over").setPointerCapture(e.pointerId); } catch {} } draw();
});
$("over").addEventListener("pointermove", (e) => { if (drag || e.pointerType !== "mouse") return; const p = at(e), s = hitHandle(p); $("over").style.cursor = s === "s" ? "ns-resize" : s ? "ew-resize" : hit(p) ? "move" : "default"; });
addEventListener("pointermove", (e) => {
  if (!drag || e.pointerId !== drag.pid) return; const p = at(e), d = drag; if (!d.go && Math.hypot(e.clientX - d.px, e.clientY - d.py) < (d.touch ? 7 : 4)) return; d.go = true; d.now = p;
  if (d.fresh && !d.placed) { if (!p.in || full()) return; d.w.id = seq++; list().push(d.w); sel = d.w.id; d.placed = true; d.p = p; d.box = [p.x - d.w.box[2] / 2, p.y - d.w.box[3] / 2, d.w.box[2], d.w.box[3]]; }
  const free = !snapping !== e.altKey, had = guides.length; if (d.side) resize(d.w, d.side, d.box, p.x - d.p.x, p.y - d.p.y, free); else moveTo(d.w, d.box[0] + p.x - d.p.x, d.box[1] + p.y - d.p.y, free);
  if (guides.length > had && lens) ask({ do: "tap" }).catch(() => {}); judge(); draw(); panelsSoon(); live();
});
function drop(e) {
  if (!drag || (e && e.pointerId !== drag.pid)) return; const d = drag; drag = null; guides = []; const undone = e?.type === "pointercancel";
  if ((d.fresh && d.placed && (undone || !at(e).in)) || (undone && d.go)) { doc = JSON.parse(d.before); if (!chosen()) sel = null; } else { order(); if (JSON.stringify(doc) !== d.before) remember(d.before); } if (d.fresh && !d.go) return add(d.w); changed();
}
addEventListener("pointerup", drop); addEventListener("pointercancel", drop);
for (const n of ["gesturestart", "gesturechange"]) addEventListener(n, (e) => e.preventDefault(), { passive: false });
$("over").addEventListener("touchstart", (e) => e.preventDefault(), { passive: false });
function full() { const all = Object.values(doc.pages).flat().length, why = list().length >= LIMITS.pageWidgets ? `A page holds ${LIMITS.pageWidgets} widgets.` : all >= LIMITS.widgets ? `A dashboard holds ${LIMITS.widgets} widgets.` : ""; if (why) say(why); return !!why; }
function add(w) {
  if (full()) return; const [, , wide, high] = w.box, clear = (x, y) => !inCorner(x, y, wide, high) && list().every(({ box: b }) => x + wide <= b[0] || b[0] + b[2] <= x || y + high <= b[1] || b[1] + b[3] <= y); let spot = null;
  for (let y = SAFE.t; y + high <= SAFE.b && !spot; y += 4) for (let x = SAFE.l; x + wide <= SAFE.r; x += 4) if (clear(x, y)) { spot = [x, y]; break; }
  change(() => { w.id = seq++; w.box = fit(w, ...(spot ?? [w.box[0] || LEFT, w.box[1] || 96]), wide, high); list().push(w); }); sel = w.id; tab = "edit"; panels(); draw(); if (!spot) say("There was no free room, so it lies over something. Move it or make room.");
}
function remove() { const i = list().findIndex((w) => w.id === sel); if (i < 0) return; change(() => list().splice(i, 1)); sel = null; tab = "page"; panels(); draw(); }
const copy = (from) => from && add({ ...from, box: [...from.box], id: 0 });

// ---------------------------------------------------------------- the checks
const cache = new Map();
function checksOf(p) {
  const l = doc.pages[p], key = p + JSON.stringify(l) + (days[0].id === "mine"); if (cache.has(key)) return cache.get(key); const by = new Map(), put = (k, level, ws, title, why, s) => { let f = by.get(k); if (!f) by.set(k, (f = { level, ws, title, why, in: [], page: p })); if (s && !f.in.includes(s)) f.in.push(s); };
  for (const s of days) {
    const rec = drawPage(GC, l, s, null).filter((r) => r.bb), lit = GC.levels();
    for (let i = 0; i < rec.length; i++) {
      const r = rec[i], b = r.bb, w = r.w, n = nameOf(w);
      if (r.over) put("over" + w.id, "warn", [w.id], `${n} is wider than its box.`, "The glasses cut it at the edge. Make the box wider or the numerals lower.", s);
      if (r.cut && s.id !== "long" && s.id !== "mine") put("cut" + w.id, "warn", [w.id], `${n} is cut short.`, "Ordinary words do not fit. Make it wider or smaller.", s);
      for (let j = i + 1; j < rec.length; j++) { const c = rec[j].bb; if (b[0] + 1 < c[2] && c[0] + 1 < b[2] && b[1] + 1 < c[3] && c[1] + 1 < b[3]) put(`lap${w.id}-${rec[j].w.id}`, "warn", [w.id, rec[j].w.id], `${n} and ${nameOf(rec[j].w)} overlap.`, "", s); }
    }
    const loud = rec.filter((r) => r.hot || r.w.tier === "peak"); if (loud.length > 1) put("loud", "warn", loud.map((r) => r.w.id), `${loud.length} things are bright at once.`, "One at a time stands out. The glasses already make bright what cannot wait, so set the others to Normal.", s);
    const rows = rec.filter((r) => ["list", "notes"].includes(r.w.kind)).reduce((n, r) => n + Math.min(r.w.rows, r.w.kind === "notes" ? notesOf(r.w, s).length : rowsOf(r.w, s).length), 0);
    if (rows > 6 || GC.texts > 20) put("dense", "warn", rec.filter((r) => ["list", "notes"].includes(r.w.kind)).map((r) => r.w.id), "There is much to read.", `${rows} rows and ${GC.texts} pieces of text. Over 6 rows or 20 pieces, nothing is found at a glance.`, s);
    if (GC.words > MAX_WORDS) put("words", s.id === "long" && GC.words <= ALL_WORDS ? "note" : "warn", [], "This page is a lot to draw.", "The glasses may not finish it in time. Use fewer rows or icons.", s);
    if (lit > 7) put("lit", s.id === "long" ? "note" : "warn", [], "Much is lit.", `Light ${lit.toFixed(1)}%. Over 7% is brighter than the glasses' own busiest page: it hides the room and uses more battery.`, s); else if (lit > 5.5) put("lit5", "note", [], "This is a full page.", `Light ${lit.toFixed(1)}%. The glasses' own home is 4 to 7%.`, s);
    if (s.id === "long") { const c = rec.filter((r) => r.cut); if (c.length) put("longcut", "note", c.map((r) => r.w.id), "Long titles are cut short.", c.map((r) => nameOf(r.w)).join(", ") + ". Fine if the start says enough.", s); }
    if (p === "home" && !rec.length && l.length) put("empty", "warn", [], "Home would be empty.", "Add something that always shows, such as the clock.", s);
  }
  const out = [...by.values()].sort((a, b) => (a.level === "note") - (b.level === "note")); if (cache.size > 30) cache.clear(); cache.set(key, out); return out;
}
function runChecks() {
  if (drag) return; found = [page, ...Object.keys(PAGES).filter((p) => p !== page)].flatMap(checksOf); const ul = $("checks"), go = (p, id, s) => () => { page = p ?? page; day = s ?? day; sel = id ?? null; if (sel) tab = "edit"; crownUi.chosen = null; panels(); draw(); runChecks(); }; ul.replaceChildren();
  for (const f of faults) ul.append(el("li", { class: "stop" }, el("p", {}, el("b", {}, "Cannot be sent. "), f.message + " ", el("span", {}, f.id != null ? `${PAGES[f.page]}: ${nameOf(doc.pages[f.page][f.index])}.` : "")), f.id != null ? el("button", { onclick: go(f.page, f.id) }, "Show") : ""));
  if (!found.length && !faults.length) ul.append(el("li", {}, el("p", {}, "Nothing to fix on any of the sample days.")));
  for (const f of found) ul.append(el("li", { class: f.level }, el("p", {}, el("b", {}, f.title), " ", f.why + " ", el("span", {}, (f.page !== page ? PAGES[f.page] + " page. " : "") + (f.in.length === days.length ? "Every day." : f.in.map((s) => s.name).join(", ") + "."))), el("button", { onclick: go(f.page, f.ws[0], f.in[0]) }, "Show")));
  tabs();
}

// ---------------------------------------------------------------- panels
function el(tag, at = {}, ...kids) { const e = document.createElement(tag); for (const k in at) { if (k.startsWith("on")) e.addEventListener(k.slice(2), at[k]); else if (k in e && k !== "class" && k !== "role") e[k] = at[k]; else e.setAttribute(k, at[k]); } e.append(...kids); return e; }
let soon = 0; function panelsSoon() { if (!soon) soon = requestAnimationFrame(() => { soon = 0; panels(); }); }
const seg = (label, opts, val, set) => el("div", { class: "seg", role: "group", "aria-label": label }, ...opts.map(([v, n, off]) => el("button", { "aria-pressed": String(v === val), disabled: !!off, title: off || "", onclick: () => set(v) }, n)));
const pick = (o, val, set, label) => { const s = el("select", { "aria-label": label, onchange: (e) => set(e.target.value) }); for (const [k, n] of Object.entries(o)) s.append(el("option", { value: k, selected: k === val }, n)); return s; };
const row = (n, ...k) => el("div", { class: "row" }, el("span", {}, n), k.length > 1 ? el("div", { class: "nums" }, ...k) : k[0]);
const svg = (d) => { const s = document.createElementNS("http://www.w3.org/2000/svg", "svg"), p = document.createElementNS("http://www.w3.org/2000/svg", "path"); s.setAttribute("viewBox", "0 0 24 24"); p.setAttribute("d", d); s.append(p); return s; };
const TABS = { add: "Add", page: "On page", edit: "Edit", checks: "Checks" };
function tabs() {
  const n = faults.length + found.filter((f) => f.level === "warn").length;
  $("tabs").replaceChildren(...Object.entries(TABS).map(([t, name]) => el("button", { role: "tab", "aria-selected": String(t === tab), onclick() { tab = t; panels(); document.querySelector("main").scrollTop = 0; } }, name, ...(t === "checks" && n ? [" ", el("b", {}, String(n))] : []))));
  const wide = matchMedia("(min-width: 900px)").matches; for (const s of document.querySelectorAll("main section")) s.hidden = !wide && s.dataset.tab !== tab;
}
let lastPanel = "";
function panels() {
  tabs(); $("undo").disabled = !undo.length; $("redo").disabled = !redo.length; $("title").textContent = doc.name || "No name"; $("save").disabled = !faults.length && textOf() === current.text; $("save").textContent = $("save").disabled ? "Saved" : "Save";
  $("pages").replaceChildren(...Object.entries(PAGES).map(([p, n]) => el("button", { role: "tab", "aria-selected": String(p === page), onclick() { page = p; sel = null; crownUi.chosen = null; if (tab === "edit") tab = "page"; panels(); draw(); runChecks(); live(); } }, n)));
  $("room").setAttribute("aria-pressed", String(room)); $("snap").setAttribute("aria-pressed", String(snapping)); if ($("day").options.length !== days.length) $("day").replaceChildren(...days.map((s) => el("option", { value: s.id }, s.name))); $("day").value = day.id;
  $("ptitle").textContent = page === "home" ? "On the home page" : `On the ${page} page`;
  $("items").replaceChildren(...(list().length ? list().map((w) => { const bad = faults.find((f) => f.id === w.id), state = records.find((r) => r.w.id === w.id); return el("li", {}, el("button", { "aria-pressed": String(w.id === sel), onclick() { sel = w.id; tab = "edit"; panels(); draw(); } }, el("span", {}, nameOf(w)), el("small", { class: bad ? "bad" : "" }, bad ? "fix this" : w.when && !state ? "hidden now" : w.press ? "crown" : ""))); }) : [el("li", { class: "note" }, page === "home" ? "Empty. Choose something from Add, or start from a template under your dashboards." : "Empty. The glasses keep their own page here.")]));
  const key = JSON.stringify([sel, chosen(), faults.filter((f) => f.id === sel)]); if (key === lastPanel) return; const active = document.activeElement, inside = active && $("inspector").contains(active);
  if (inside && /^(text|number)$/.test(active.type) && sel === JSON.parse(lastPanel || "[0]")[0]) { lastPanel = key; fault(); return; }
  const label = inside ? active.getAttribute("aria-label") || active.textContent : null; lastPanel = key; inspector(); if (label) [...$("inspector").querySelectorAll("button,select,input")].find((e) => (e.getAttribute("aria-label") || e.textContent) === label)?.focus({ preventScroll: true });
}
function fault() { const e = $("inspector").querySelector(".fault"), bad = faults.find((f) => f.id === sel); if (e) { e.textContent = bad?.message ?? ""; e.hidden = !bad; } }
function inspector() {
  const box = $("inspector"), w = chosen(); box.replaceChildren();
  if (!w) { box.append(el("h2", {}, "Nothing chosen"), el("p", { class: "note" }, "Tap a widget in the picture to change it. Drag to move it, drag its dots to size it. It snaps to edges, middles and other widgets. Turn Snap off to place it freely."), el("p", { class: "note" }, "Turning the crown goes through the rows you allow, top to bottom. A press with nothing chosen always opens the app menu.")); return; }
  const props = KINDS[w.kind].props, set = (k, v, key) => change(() => { w[k] = v; settle(w); }, key), blur = () => { lastPanel = ""; panels(); };
  const num = (n, value, a, b, put) => el("input", { type: "number", inputMode: "numeric", value, min: a, max: b, "aria-label": n, oninput(e) { const v = Number(e.target.value); if (Number.isInteger(v) && v >= a && v <= b) change(() => put(v), n + w.id); }, onblur: blur });
  const nudge = (n, d, dx, dy) => el("button", { "aria-label": n, onclick: () => change(() => { const [x, y, a, b] = w.box; w.box = fit(w, x + dx, y + dy, a, b); }, "nudge" + w.id) }, svg(d));
  box.append(el("h2", {}, nameOf(w)), el("p", { class: "fault", hidden: true }), el("div", { class: "move" }, nudge("Left one pixel", "M19 12H5m6-6-6 6 6 6", -1, 0), nudge("Right one pixel", "M5 12h14m-6-6 6 6-6 6", 1, 0), nudge("Up one pixel", "M12 19V5m-6 6 6-6 6 6", 0, -1), nudge("Down one pixel", "M12 5v14m-6-6 6 6 6-6", 0, 1), el("button", { "aria-label": "Duplicate", onclick: () => copy(w) }, svg("M9 9h11v11H9zM5 15H4V4h11v1")), el("button", { class: "danger", "aria-label": "Remove", onclick: remove }, svg("M5 7h14M10 7V4h4v3M7 7l1 13h8l1-13"))));
  if (props.text) {
    const own = !(w.text in WORDS); box.append(row("Shows", pick({ ...WORDS, "": "My own words" }, own ? "" : w.text, (v) => set("text", v || "Hello"), "Shows")));
    if (own) { const input = el("input", { type: "text", value: w.text, maxLength: 120, "aria-label": "Words", oninput: (e) => set("text", fold(e.target.value), "text" + w.id), onblur: blur }), more = Object.fromEntries(Object.entries(FIELDS).filter(([, [, t]]) => ["text", "number", "time"].includes(t)).map(([f]) => [`{${f}}`, FIELD_NAMES[f]])); box.append(row("Words", input), row("Put in", pick({ "": "Something that changes...", ...more }, "", (v) => v && set("text", w.text + v), "Put in"))); }
  }
  for (const k of ["field", "from"]) if (props[k]) box.append(row("Shows", pick(Object.fromEntries(Object.entries(FIELDS).filter(([, [, t]]) => props[k].field.includes(t)).map(([f]) => [f, FIELD_NAMES[f]])), w[k], (v) => change(() => { w[k] = v; if (w.press === "tick" && !["today", "todos"].includes(v)) w.press = null; if (!["today", "agenda"].includes(v) && w.kind === "list") { w.style = "plain"; w.skip_next = false; } if (w.max) w.max = 100; settle(w); }), "Shows")));
  if (props.icon) box.append(row("Icon", pick({ ...(props.icon.needed ? {} : { "": "None" }), ...ICON_NAMES }, w.icon ?? "", (v) => set("icon", v || null), "Icon")));
  if (props.size) box.append(row("Size", seg("Size", [[16, "Small"], [19, "Medium"], [22, "Large"]], w.size, (v) => set("size", v))));
  const h = heightOf(w); if (Array.isArray(h)) box.append(row("Height", num("Height", w.box[3], h[0], h[1], (v) => { const [x, y, a] = w.box; w.box = fit(w, x, y, a, v); }), el("span", { class: "note" }, "pixels")));
  if (props.tier) box.append(row("Brightness", w.kind === "line" ? seg("Brightness", [["trace", "Faint"], ["quiet", "Quiet"]], w.tier, (v) => set("tier", v)) : seg("Brightness", [["quiet", "Quiet", (w.size === 16 || w.kind === "live") && "Small words vanish in daylight when quiet"], ["text", "Normal"], ["peak", "Bright"]], w.tier, (v) => set("tier", v))));
  if (props.align) box.append(row("Line up", seg("Line up", [["left", "Left"], ["center", "Middle"], ["right", "Right"]], w.align, (v) => set("align", v))));
  for (const k of ["rows", "lines"]) if (props[k]) { const one = h / w[k]; box.append(row(k === "rows" ? "Rows" : "Lines", el("button", { "aria-label": "Fewer", disabled: w[k] < 2, onclick: () => set(k, w[k] - 1) }, "-"), String(w[k]), el("button", { "aria-label": "More", disabled: w[k] >= props[k].int[1] || one * (w[k] + 1) > SAFE.b - SAFE.t, onclick: () => set(k, w[k] + 1) }, "+"))); }
  if (props.max) box.append(row("Full at", num("Full at", w.max, 1, 255, (v) => (w.max = v))));
  const tick = (k, n, v = w[k], put = (on) => set(k, on)) => box.append(row("", el("label", { class: "tick" }, el("input", { type: "checkbox", checked: !!v, "aria-label": n, onchange: (e) => put(e.target.checked) }), n)));
  if (props.show_text) { tick("show_text", "Hide the text, show only the app and sender", !w.show_text, (on) => set("show_text", !on)); box.append(el("p", { class: "note", id: "why" }, "Leave this on if somebody else may see your glasses or your phone's screen.")); }
  if (props.player) tick("player", "Show which app plays");
  if (w.kind === "music") box.append(el("p", { class: "note" }, "What your iPhone plays, from any app. The iPhone tells the glasses itself, and may ask first whether to pair with them. Opening it gives play, pause and next with the crown."));
  if (w.kind === "data") { box.append(el("p", { class: "note" }, "One value your phone fetches from an address you allow, every 5 minutes at most. The address stays in Lens. It is not in this dashboard, so a shared file does not have it.")); if (lens) box.append(row("", el("button", { onclick: () => ask({ do: "data", card: FIELDS[w.field][0] - 129 }).catch((e) => tell("Could not open it", words(e))) }, "Set up this card"))); else box.append(el("p", { class: "note" }, "Set it up in Lens.")); }
  if (w.kind === "notes") tick("skip_next", "Leave out the newest one");
  if (props.within) box.append(row("Not older than", num("Not older than", w.within, 0, 255, (v) => (w.within = v)), el("span", { class: "note" }, w.within ? "minutes" : "minutes. 0: any age")));
  if (props.date) tick("date", "Date beside it"); if (props.words) tick("words", w.kind === "focus" ? "Its time in words, not numerals" : "Words when there is room"); if (props.far) tick("far", "The time while it is far off", w.far, (on) => set("far", on ? "next.start" : null));
  if (props.style && ["today", "agenda"].includes(w.from)) { tick("style", "Times in a column", w.style === "times", (on) => set("style", on ? "times" : "plain")); tick("skip_next", "Leave out the next event"); }
  const mine = w.when && !Object.values(PRESETS).includes(w.when) ? { [w.when]: w.when } : {}; box.append(row("Show when", pick({ "": "Always", ...Object.fromEntries(Object.entries(SHOW).map(([k, n]) => [PRESETS[k], n])), ...mine }, w.when ?? "", (v) => set("when", v || null), "Show when")));
  if (props.press) { const can = props.press.oneOf.filter((p) => p !== "tick" || ["today", "todos"].includes(w.from)); box.append(row("Crown press", pick({ "": "Nothing", ...Object.fromEntries(can.map((p) => [p, PRESS_NAMES[p]])) }, w.press ?? "", (v) => set("press", v || null), "Crown press"))); }
  const place = (i, v) => { const b = [...w.box]; b[i] = v; w.box = fit(w, ...b); }; box.append(row("Place", num("From the left", w.box[0], SAFE.l, SAFE.r, (v) => place(0, v)), num("From the top", w.box[1], SAFE.t, SAFE.b, (v) => place(1, v))));
  if (!KINDS[w.kind].square) box.append(row("Width", num("Width", w.box[2], KINDS[w.kind].w, FULL, (v) => place(2, Math.min(v, rightOf(w.box[0], w.box[1], w.box[3]) - w.box[0]))), el("button", { onclick: () => change(() => { const [, y, , b] = w.box; w.box = [LEFT, y, rightOf(LEFT, y, b) - LEFT, b]; }) }, "Full width")));
  box.append(row("Page", pick(PAGES, page, (v) => { if (doc.pages[v].length >= LIMITS.pageWidgets) return say("That page is full."); change(() => { list().splice(list().indexOf(w), 1); doc.pages[v].push(w); }); page = v; panels(); draw(); runChecks(); }, "Page"))); fault();
}
// A mouse can drag a new widget into the picture; a finger or the keyboard adds it with a tap.
let byDrag = false;
for (const [g, items] of PALETTE) $("palette").append(el("h3", {}, g), el("div", { class: "chips" }, ...items.map(([n, kind, [w, h], o]) => { const make = () => mk(kind, [0, 0, w, h], o); return el("button", { onclick(e) { if (e.detail === 0 || !byDrag) add(make()); }, onpointerdown(e) { byDrag = !e.button && e.pointerType === "mouse"; if (byDrag) drag = { w: make(), fresh: true, before: JSON.stringify(doc), px: e.clientX, py: e.clientY, pid: e.pointerId, p: { x: 0, y: 0 } }; } }, n); })));
let toastT = 0; function say(t, withUndo) { $("toast").firstChild.textContent = t; $("toast").lastChild.hidden = !withUndo; $("toast").hidden = false; clearTimeout(toastT); toastT = setTimeout(() => ($("toast").hidden = true), 4500); }
$("toast").lastChild.onclick = () => { step(undo, redo); $("toast").hidden = true; };
/// A question or a message. Gives back the number of the button, or -1.
let answer = null;
function tell(title, text, buttons = ["Close"], body = []) { const d = $("dlg"); answer?.(-1); $("dlg").children[0].textContent = title; d.children[1].textContent = text; d.children[1].hidden = !text; d.children[2].replaceChildren(...body); return new Promise((done) => { answer = (n) => { answer = null; if (d.open) d.close(); done(n); }; d.children[3].replaceChildren(...buttons.map((b, i) => el("button", { class: i === buttons.length - 1 ? "main" : "", onclick: () => answer?.(i) }, b))); if (!d.open) d.showModal(); }); }
$("dlg").addEventListener("close", () => answer?.(-1));
async function askName(title, value) { const input = el("input", { type: "text", maxLength: LIMITS.name, value, "aria-label": "Name", onkeydown: (e) => { if (e.key === "Enter") answer?.(1); } }), n = tell(title, "", ["Cancel", "Done"], [input]); input.select(); return (await n) === 1 ? fold(input.value).trim() : null; }

// ---------------------------------------------------------------- the crown, tried here
function turn(d) { const all = crownRows(records), n = all.length, c = crownUi.chosen; crownUi.chosen = !n ? null : c == null ? (d > 0 ? 0 : null) : c + d < 0 ? null : Math.min(n - 1, c + d); const r = all[crownUi.chosen]; $("crown").textContent = !n ? "No rows here can be chosen." : r ? `Chosen: ${r.title}` : "Nothing chosen."; draw(); }
$("up").onclick = () => turn(-1); $("down").onclick = () => turn(1);
$("press").onclick = () => { const r = crownRows(records)[crownUi.chosen], d = crownUi.done; if (!r) $("crown").textContent = "Opens the app menu."; else if (r.act === "open") $("crown").textContent = `Opens "${r.title}".`; else if (d.delete(r.title)) $("crown").textContent = "Put back."; else { d.add(r.title); $("crown").textContent = "Ticked off. Press again to undo."; } draw(); };

// ---------------------------------------------------------------- saved dashboards
function thumb(text) { const c = el("canvas", { class: "thumb", width: W, height: H }); try { const d = fromSource(openFile(text).doc), g = c.getContext("2d"), out = g.createImageData(W, H); drawPage(GC, d.pages.home, DAYS[0], null); GC.levels(out); g.putImageData(out, 0, 0); } catch {} return c; }
/// Something not saved yet: asks before another takes its place. False means stay here.
async function leave() { if (textOf() === current.text || !undo.length) return true; const n = await tell(`Save "${doc.name}" first?`, "It has changes that are not saved.", ["Stay here", "Do not save", "Save"]); return n === 1 || (n === 2 && (await save())); }
async function save() {
  if (blocked("saved")) return false;
  try { const text = textOf(); current = { id: await store.save(current.id, text), text }; panels(); store.draft(JSON.stringify(current)); say(`Saved "${doc.name}".`); return true; } catch (e) { tell("Not saved", words(e)); return false; }
}
/// Says why a dashboard that fails the check goes nowhere, and shows the widget at fault.
function blocked(what) { judge(); if (!faults.length) return false; const f = faults[0]; if (f.id != null) { page = f.page; sel = f.id; tab = "edit"; } panels(); draw(); runChecks(); tell(`It cannot be ${what} yet`, (f.id != null ? `${PAGES[f.page]} page, ${nameOf(chosen())}: ` : "") + f.message); return true; }
async function openText(text) { const { doc: d, lost, moved } = openFile(text); if (!(await leave())) return; put(fromSource(d)); const n = [lost && `${lost} part${lost > 1 ? "s" : ""} not known here left out.`, moved && `${moved} moved or sized to fit.`].filter(Boolean).join(" "); $("shelf").close(); say(`Opened "${d.name}". ${n}`, true); }
async function shelf() {
  const d = $("shelf"), ul = $("saved"); if (!d.open) d.showModal(); let all = []; try { all = await store.list(); } catch (e) { tell("Could not read your dashboards", words(e)); } const again = () => shelf(), safely = (fn) => async () => { try { await fn(); } catch (e) { tell("That did not work", words(e)); } };
  ul.replaceChildren(...(all.length ? all.map((s) => el("li", {}, el("button", { class: "pic", "aria-label": `Open ${s.name}`, onclick: safely(async () => { if (s.id === current.id && textOf() === current.text) return d.close(); const text = await store.load(s.id); if (!(await leave())) return; const o = fromSource(openFile(text).doc); put(o, { id: s.id, text: fileText(toSource(o)) }); d.close(); }) }, thumb(s.text), el("span", {}, s.name, ...(s.id === current.id ? [el("br"), el("small", {}, "Open now")] : []))),
    el("button", { class: "icon", "aria-label": `Rename ${s.name}`, onclick: safely(async () => { const name = await askName("Rename", s.name); if (!name) return; await store.rename(s.id, name); if (s.id === current.id) { const was = textOf() === current.text; doc.name = name; if (was) current.text = textOf(); changed(); } again(); }) }, svg("M4 20h4L19 9l-4-4L4 16zM13 7l4 4")),
    el("button", { class: "icon danger", "aria-label": `Delete ${s.name}`, onclick: safely(async () => { if ((await tell(`Delete "${s.name}"?`, "It goes from this list for good.", ["Keep it", "Delete"])) !== 1) return; await store.remove(s.id); if (s.id === current.id) { current = { id: null, text: "" }; panels(); } again(); }) }, svg("M5 7h14M10 7V4h4v3M7 7l1 13h8l1-13")))) : [el("li", { class: "note" }, "None saved yet.")]));
}
$("library").onclick = shelf; $("shut").onclick = () => $("shelf").close(); $("save").onclick = save;
const start = (text, name) => async () => { if (!(await leave())) return; put(text ? fromSource(openFile(text).doc) : { name: "My dashboard", pages: { home: [], left: [], right: [] } }); tab = "add"; panels(); $("shelf").close(); say(`Started from "${name}".`, true); };
$("starts").append(...Object.values(TEMPLATES).map((t) => { const text = JSON.stringify(t); return el("button", { onclick: start(text, t.name) }, thumb(text), el("span", {}, t.name)); }), el("button", { onclick: start(null, "Blank") }, el("canvas", { class: "thumb", width: W, height: H }), el("span", {}, "Blank")));
$("title").parentElement.addEventListener("contextmenu", (e) => e.preventDefault());

// ---------------------------------------------------------------- files, and the glasses
const fileName = () => (doc.name.replace(/[^\w -]+/g, "").trim() || "dashboard") + ".iodash";
$("share").onclick = async () => { if (blocked("shared")) return; const text = textOf(); if (lens) { try { await ask({ do: "share", name: fileName(), text }); } catch (e) { tell("Could not share it", words(e)); } return; } const a = el("a", { href: URL.createObjectURL(new Blob([text], { type: "application/json" })), download: fileName() }); a.click(); setTimeout(() => URL.revokeObjectURL(a.href), 5000); };
const tryOpen = async (text) => { try { await openText(text); return true; } catch (e) { tell("Could not open the file", words(e)); return false; } };
$("import").onclick = async () => { if (!lens) return $("file").click(); try { const text = await ask({ do: "import" }); if (text) tryOpen(text); } catch (e) { tell("Could not open the file", words(e)); } };
async function openBlob(f) { if (!f) return; if (f.size > LIMITS.fileBytes) return tell("Could not open the file", "The file is too large for a dashboard."); tryOpen(await f.text()); }
$("file").onchange = (e) => { openBlob(e.target.files[0]); e.target.value = ""; };
addEventListener("dragover", (e) => { e.preventDefault(); $("stage").classList.add("drop"); }); addEventListener("dragleave", () => $("stage").classList.remove("drop")); addEventListener("drop", (e) => { e.preventDefault(); $("stage").classList.remove("drop"); openBlob(e.dataTransfer.files[0]); });
const packed = () => btoa(String.fromCharCode(...pack(toSource())));
$("send").onclick = async () => {
  if (blocked("sent")) return; if (!lens) return tell("Not connected to glasses", "This page has no link to the glasses. Share the file, open it on your phone with Lens, and send it from there.");
  const bad = found.filter((f) => f.level === "warn").length; if (bad && (await tell("Send it as it is?", `The checks name ${bad} thing${bad > 1 ? "s" : ""} to fix. The glasses can show it all the same.`, ["Look at the checks", "Send"])) !== 1) { tab = "checks"; return panels(); }
  $("send").disabled = true; try { const r = await ask({ do: "send", name: doc.name, bytes: packed() }); if (r.shown) say(`"${doc.name}" is on your glasses.`); else if (r.message) tell("Not on your glasses", r.message); } catch (e) { tell("Not on your glasses", words(e)); } $("send").disabled = false;
};
// While the glasses can show a preview, each change goes to them: the newest only, one at a time,
// at most one in 150 ms. Lens says at the start, and with lensLive, whether they can.
let liveOn = false, busy = false, pushed = "", pushAt = 0;
async function live() {
  if (!liveOn || busy || faults.length) return; busy = true; await new Promise((r) => setTimeout(r, Math.max(0, 150 - (performance.now() - pushAt)))); pushAt = performance.now();
  let more = false; try { const bytes = faults.length ? "" : packed(), now = bytes && page + bytes; if (now && now !== pushed) { const r = await ask({ do: "preview", bytes, page: ["home", "left", "right"].indexOf(page) }); pushed = now; more = r.shown; if (!r.shown) { liveOn = false; say(r.message); } } } catch { liveOn = false; } busy = false; if (more) live();
}

// ---------------------------------------------------------------- the rest of the buttons
$("day").onchange = (e) => { day = days.find((s) => s.id === e.target.value); crownUi = { chosen: null, done: new Set() }; $("crown").textContent = ""; panels(); draw(); };
$("room").onclick = () => { room = !room; panels(); draw(); }; $("snap").onclick = () => { snapping = !snapping; panels(); }; $("undo").onclick = () => step(undo, redo); $("redo").onclick = () => step(redo, undo);
addEventListener("keydown", (e) => {
  if (document.querySelector("dialog[open]") || (/^(INPUT|SELECT)$/.test(e.target.tagName) && e.target.type !== "checkbox")) return; const w = chosen(), m = e.ctrlKey || e.metaKey, k = e.key.toLowerCase();
  if (m && k === "z") { e.preventDefault(); e.shiftKey ? step(redo, undo) : step(undo, redo); } else if (m && k === "s") { e.preventDefault(); save(); } else if (m && k === "d" && w) { e.preventDefault(); copy(w); } else if (m && k === "c" && w) clip = structuredClone(w); else if (m && k === "v" && clip) copy(clip);
  else if ((k === "delete" || k === "backspace") && w) { e.preventDefault(); remove(); } else if (k === "escape") { sel = null; panels(); draw(); }
  else if (k.startsWith("arrow") && w && e.target.tagName !== "BUTTON") { e.preventDefault(); const n = e.shiftKey ? 8 : 1, [x, y, a, b] = w.box; change(() => (w.box = fit(w, x + ((k === "arrowright") - (k === "arrowleft")) * n, y + ((k === "arrowdown") - (k === "arrowup")) * n, a, b)), "nudge" + w.id); }
  else if (k === "tab" && e.target === $("over") && list().length) { const i = list().findIndex((q) => q.id === sel) + (e.shiftKey ? -1 : 1); if (i >= 0 && i < list().length) { e.preventDefault(); sel = list()[i].id; panels(); draw(); } }
});
// What Lens calls: a file opened from outside, and today's data. Neither is ever written into a file.
window.lensLive = (on) => { liveOn = !!on; pushed = ""; live(); };
window.lensOpen = (text) => tryOpen(text);
window.lensDay = (o) => { try { const mine = dayFrom(o); days = [mine, ...DAYS]; if (day.id === "mine") day = mine; cache.clear(); panels(); draw(); runChecks(); } catch {} };
function begin(kept) {
  let d = null; try { const k = JSON.parse(kept); d = fromSource(openFile(k.text).doc); current = { id: typeof k.id === "string" ? k.id : null, text: "" }; } catch {}
  doc = d ?? fromSource(openFile(JSON.stringify(TEMPLATES["focus-list"])).doc); order(); undo = []; judge(); new ResizeObserver(fitScreen).observe($("stage")); addEventListener("resize", fitScreen); fitScreen(); panels(); runChecks();
  if (current.id) store.load(current.id).then((t) => { if (t) { current.text = fileText(openFile(t).doc); panels(); } else current.id = null; }).catch(() => (current.id = null));
}
const startUp = store.getDraft().catch(() => null).then((k) => { begin(k); if (lens) ask({ do: "ready" }).then((r) => { liveOn = !!r?.preview; }).catch(() => {}); });
