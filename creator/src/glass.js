// The glasses' picture: 540 x 220 points of one green in 16 levels. Text is the firmware's own
// letters, put on whole pixels by the firmware's own rule (FORMAT.md, "Sharp text").
const W = SCREEN.w, H = SCREEN.h, PEAK = 255, TEXT = 187, QUIET = 119, TRACE = 68;
const TONE = { trace: TRACE, quiet: QUIET, text: TEXT, peak: PEAK };
/// The glasses' command buffer holds 12,288 words for one eye. A quarter is left for banners.
const ALL_WORDS = 12288, MAX_WORDS = 9216;
const NUM_WORDS = { 0: 364, 1: 160, 2: 276, 3: 232, 4: 240, 5: 276, 6: 186, 7: 160, 8: 212, 9: 186, ":": 148, "-": 80 };
const ICON_WORDS = { sun: 746, moon: 218, partly: 808, cloud: 386, rain: 626, snow: 608, calendar: 370, timer: 346, bell: 684, mic: 626, pause: 160, battery: 258, linklost: 604, todo: 266, spark: 480, left: 160, right: 160 };
const LETTERS = (() => {
  const out = {};
  for (const size of SIZES) {
    const b = Uint8Array.from(atob(FONT.glyphs[size]), (c) => c.charCodeAt(0));
    let at = 0;
    out[size] = Array.from({ length: 95 }, () => { const w = b[at], h = b[at + 1], g = { w, h, x: b[at + 2] << 24 >> 24, y: b[at + 3] << 24 >> 24, a: b.subarray(at + 4, at + 4 + w * h) }; at += 4 + w * h; return g; });
  }
  return out;
})();
const textWidth = (t, size) => { let w = 0; for (let i = 0; i < t.length; i++) w += FONT.advances[t.charCodeAt(i) - 32] * size / FONT.unitsPerEm; return w; };
/// The stroke of numerals `h` tall, in whole pixels.
const strokeOf = (h) => Math.floor((190 * h + 9000) / 4000);
const ADVANCE = { 1: 0.36, ":": 0.14, "-": 0.4 }, advanceOf = (ch) => ADVANCE[ch] ?? 0.58;
/// How wide numerals `h` tall are, ink and all.
const numWidth = (t, h) => { const s = strokeOf(h); return Math.ceil(([...t].reduce((a, c) => a + advanceOf(c), 0) + 0.2 * (t.length - 1)) * (h - s)) + s; };

class Glass {
  constructor() {
    const c = document.createElement("canvas"); c.width = W; c.height = H;
    this.g = c.getContext("2d", { willReadFrequently: true });
    this.letters = []; this.bb = null; this.words = 0; this.clip = null;
  }
  clear() { this.g.fillStyle = "#000"; this.g.fillRect(0, 0, W, H); this.letters = []; this.words = 0; this.texts = 0; }
  /// Everything drawn until the next call stays inside this box, as on the glasses.
  begin(box) { this.bb = null; this.clip = box; this.g.save(); this.g.beginPath(); this.g.rect(...box); this.g.clip(); this.g.lineCap = this.g.lineJoin = "round"; }
  end() { this.g.restore(); const [x, y, w, h] = this.clip, b = this.bb; if (b) this.bb = [Math.max(b[0], x), Math.max(b[1], y), Math.min(b[2], x + w), Math.min(b[3], y + h)]; }
  mark(x0, y0, x1, y1) { const b = this.bb; if (!b) this.bb = [x0, y0, x1, y1]; else { b[0] = Math.min(b[0], x0); b[1] = Math.min(b[1], y0); b[2] = Math.max(b[2], x1); b[3] = Math.max(b[3], y1); } }
  ink(l) { return `rgb(${l},${l},${l})`; }
  poly(p, w, l) { const g = this.g, r = w / 2; this.words += 54; g.strokeStyle = this.ink(l); g.lineWidth = w; g.beginPath(); p.forEach(([x, y], i) => { i ? g.lineTo(x, y) : g.moveTo(x, y); this.mark(x - r, y - r, x + r, y + r); }); g.stroke(); }
  /// A level or upright line with square ends: whole pixels, so it is exactly `w` of them wide.
  bar(x, y, w, h, l) { this.words += 54; this.g.fillStyle = this.ink(l); this.g.fillRect(x, y, w, h); this.mark(x, y, x + w, y + h); }
  arc(x, y, r, a, b, w, l) {
    const g = this.g, k = Math.PI / 180; this.words += 106; g.strokeStyle = this.ink(l); g.lineWidth = w; g.beginPath(); g.arc(x, y, r, a * k, b * k); g.stroke();
    for (let i = 0; i <= 8; i++) { const t = (a + (b - a) * i / 8) * k, u = x + r * Math.cos(t), v = y + r * Math.sin(t); this.mark(u - w / 2, v - w / 2, u + w / 2, v + w / 2); }
  }
  dot(x, y, r, l) { const g = this.g; this.words += 74; g.fillStyle = this.ink(l); g.beginPath(); g.arc(x, y, r, 0, 7); g.fill(); this.mark(x - r, y - r, x + r, y + r); }
  /// `y` is the top of the line; the letters stand on whole row y + BASELINE.
  text(t, x, y, size, l, al = "left") {
    if (!t) return 0;
    const wide = textWidth(t, size), base = y + BASELINE[size];
    const start = Math.round(al === "right" ? x - wide : al === "center" ? x - wide / 2 : x);
    let pen = 0; this.texts++; this.words += 22 + 24 * t.replaceAll(" ", "").length;
    for (let i = 0; i < t.length; i++) {
      const c = t.charCodeAt(i) - 32, m = LETTERS[size][c];
      if (m.w) this.letters.push([start + Math.round(pen + m.x), base - m.y, m, l, this.clip]);
      pen += FONT.advances[c] * size / FONT.unitsPerEm;
    }
    this.mark(start, base - Math.ceil(size * 0.74), start + wide, base + (/[gjpqy,]/.test(t) ? Math.ceil(size * 0.2) : 0));
    return wide;
  }
  cut(t, size, max) { if (textWidth(t, size) <= max) return [t, false]; while (t && textWidth(t + "...", size) > max) t = t.slice(0, -1); return [t.trimEnd() + "...", true]; }
  /// Numerals whose ink fills exactly `h` rows from `y`. Each one starts on a whole pixel.
  num(t, x, y, h, l, words = true) {
    const s = strokeOf(h), k = h - s, before = this.words; let pen = 0, cost = 0;
    for (const ch of t) { this.digit(ch, Math.round(x + pen) + s / 2, y + s / 2, k, s, l); pen += (advanceOf(ch) + 0.2) * k; cost += NUM_WORDS[ch] ?? 0; }
    this.words = before + cost;
  }
  digit(ch, x, y, h, w, l) {
    const A = (a, b, r, f, t) => this.arc(x + a * h, y + b * h, r * h, f, t, w, l), P = (...p) => this.poly(p.map(([a, b]) => [x + a * h, y + b * h]), w, l);
    switch (ch) {
      case "0": A(.29, .29, .29, 180, 360); A(.29, .71, .29, 0, 180); P([0, .29], [0, .71]); P([.58, .29], [.58, .71]); break;
      case "1": P([.04, .2], [.26, 0], [.26, 1]); break;
      case "2": A(.29, .29, .29, 195, 395); P([.5275, .456], [0, 1], [.58, 1]); break;
      case "3": A(.29, .26, .26, 205, 450); A(.29, .76, .24, 270, 515); break;
      case "4": P([.46, 1], [.46, 0], [0, .7], [.58, .7]); break;
      case "5": P([.52, 0], [.1, 0], [.0626, .4596]); A(.27, .69, .31, 228, 490); break;
      case "6": P([.44, 0], [.0175, .611]); A(.29, .71, .29, 0, 360); break;
      case "7": P([0, 0], [.58, 0], [.2, 1]); break;
      case "8": A(.29, .25, .25, 0, 360); A(.29, .74, .26, 0, 360); break;
      case "9": P([.14, 1], [.5625, .389]); A(.29, .29, .29, 0, 360); break;
      case ":": this.dot(x + .07 * h, y + .3 * h, w * .62, l); this.dot(x + .07 * h, y + .72 * h, w * .62, l); break;
      case "-": P([.04, .52], [.36, .52]);
    }
  }
  icon(n, cx, cy, s, l, w) {
    const k = s / 24, before = this.words; w = w || Math.max(2, 2 * k);
    const T = (u, v) => [cx + (u - 12) * k, cy + (v - 12) * k], P = (...p) => this.poly(p.map((q) => T(...q)), w, l), A = (u, v, r, a, b) => this.arc(...T(u, v), r * k, a, b, w, l);
    const cloud = (dx, dy, z) => { const q = (u, v) => [12 + (u - 12) * z + dx, 12 + (v - 12) * z + dy]; A(...q(8, 14), 4 * z, 90, 270); A(...q(12.5, 10.5), 5 * z, 195, 345); A(...q(17, 14), 4 * z, 285, 450); P(q(8, 18), q(17, 18)); };
    const rays = (c, near, far, all) => { for (const d of all) { const a = d * Math.PI / 180; P([c + near * Math.cos(a), c + near * Math.sin(a)], [c + far * Math.cos(a), c + far * Math.sin(a)]); } };
    switch (n) {
      case "sun": A(12, 12, 4.2, 0, 360); rays(12, 7.4, 10, [0, 45, 90, 135, 180, 225, 270, 315]); break;
      case "moon": A(11, 13, 8, 13.7, 256.3); A(15, 9, 7, 57.4, 212.6); break;
      case "partly": A(8.5, 8.5, 3.4, 150, 330); rays(8.5, 5.6, 7.6, [180, 225, 270, 315]); cloud(1.5, 1.5, .9); break;
      case "cloud": cloud(0, -1.5, 1); break;
      case "rain": cloud(0, -4, 1); for (const u of [8.5, 12.5, 16.5]) P([u, 17.5], [u - 1.6, 21.5]); break;
      case "snow": cloud(0, -4, 1); for (const u of [8, 12.5, 17]) this.dot(...T(u, 19.5), 1.2 * k, l); break;
      case "calendar": P([5, 5.5], [19, 5.5], [20.5, 7], [20.5, 19], [19, 20.5], [5, 20.5], [3.5, 19], [3.5, 7], [5, 5.5]); P([3.5, 10.5], [20.5, 10.5]); P([8, 3], [8, 7]); P([16, 3], [16, 7]); break;
      case "timer": A(12, 13.5, 7.5, 0, 360); P([12, 9], [12, 13.5], [15, 15.5]); P([9.5, 3], [14.5, 3]); break;
      case "bell": A(12, 10.5, 5.5, 180, 360); P([6.5, 10.5], [6.5, 15], [4.5, 18], [19.5, 18], [17.5, 15], [17.5, 10.5]); A(12, 19.5, 2, 20, 160); P([12, 3], [12, 5]); break;
      case "mic": A(12, 7, 3, 180, 360); A(12, 12, 3, 0, 180); P([9, 7], [9, 12]); P([15, 7], [15, 12]); A(12, 12, 6.5, 0, 180); P([12, 18.5], [12, 21.5]); P([8.5, 21.5], [15.5, 21.5]); break;
      case "pause": P([8.5, 5.5], [8.5, 18.5]); P([15.5, 5.5], [15.5, 18.5]); break;
      case "battery": P([4, 7], [17.5, 7], [19, 8.5], [19, 15.5], [17.5, 17], [4, 17], [2.5, 15.5], [2.5, 8.5], [4, 7]); P([22, 10.5], [22, 13.5]); P([6, 10.5], [6, 13.5]); break;
      case "linklost": A(7.5, 12, 4, 90, 270); A(16.5, 12, 4, 270, 450); P([7.5, 8], [9.5, 8]); P([7.5, 16], [9.5, 16]); P([14.5, 8], [16.5, 8]); P([14.5, 16], [16.5, 16]); P([4, 21], [20, 3]); break;
      case "todo": A(12, 12, 8.5, 0, 360); P([8, 12.3], [11, 15.2], [16.2, 9]); break;
      case "spark": rays(12, 3, 9.5, [30, 90, 150, 210, 270, 330]); break;
      case "left": P([14.5, 5.5], [8, 12], [14.5, 18.5]); break;
      case "right": P([9.5, 5.5], [16, 12], [9.5, 18.5]); break;
    }
    this.words = before + (ICON_WORDS[n] ?? 0);
  }
  brackets(x0, y0, x1, y1) { for (const [x, y, a, b] of [[x0, y0, 1, 1], [x1, y0, -1, 1], [x1, y1, -1, -1], [x0, y1, 1, -1]]) this.poly([[x + a * 9, y], [x + a * 2, y], [x, y + b * 2], [x, y + b * 9]], 2, PEAK); }
  /// Down to the 16 levels. Returns the light: all brightness as a share of a full picture, in percent.
  levels(out) {
    const d = this.g.getImageData(0, 0, W, H).data, v = new Float32Array(W * H);
    for (let i = 0; i < v.length; i++) v[i] = d[4 * i];
    for (const [x0, y0, m, l, [cx, cy, cw, ch]] of this.letters) for (let r = 0; r < m.h; r++) {
      const y = y0 + r; if (y < Math.max(cy, 0) || y >= Math.min(cy + ch, H)) continue;
      for (let c = 0; c < m.w; c++) { const x = x0 + c, a = m.a[r * m.w + c] / 255; if (a && x >= Math.max(cx, 0) && x < Math.min(cx + cw, W)) { const i = y * W + x; v[i] = l * a + v[i] * (1 - a); } }
    }
    let lit = 0; const o = out && out.data;
    for (let i = 0; i < v.length; i++) { const q = Math.round(v[i] / 17) * 17; lit += q; if (o) { o[4 * i] = q * .22; o[4 * i + 1] = q; o[4 * i + 2] = q * .3; o[4 * i + 3] = 255; } }
    return 100 * lit / (255 * W * H);
  }
}

// ---------------------------------------------------------------- the days it is tried on
const hm = (h, m = 0) => h * 60 + m, clock = (m) => `${(Math.floor(m / 60) + 11) % 12 + 1}:${String(m % 60).padStart(2, "0")}`;
const span = (m) => (m < 60 ? `${m} min` : `${Math.floor(m / 60)} h` + (m % 60 ? ` ${m % 60} min` : ""));
const TODOS = ["Send the revised drawing", "Book the van for Friday", "Order sample tiles", "Reply about access", "Renew the parking permit"].map((title) => ({ title }));
const EV = [{ t: hm(11, 30), end: hm(12, 30), title: "Design review" }, { t: hm(14), end: hm(15), title: "Supplier call" }, { t: hm(16, 30), end: hm(17), title: "Walk-through" }];
const AGENTS = [{ title: "Atlas: refactor the parser", state: "working" }, { title: "Birch: write the docs", state: "working" }, { title: "Cedar: tidy the imports", state: "done" }];
// Newest first, `ago` in minutes. Every name is made up. The glasses keep at most eight.
const NOTES = [{ app: "Messages", from: "Robin Vale", body: "I am at the north door, can you let me in? The bell does not work today.", ago: 2 }, { app: "Mail", from: "Hollis Tile Works", body: "Your samples are ready to pick up from Thursday.", ago: 14 }, { app: "Messages", from: "Family", body: "Who has the spare key?", ago: 33 }, { app: "Chat", from: "Juno Marsh", body: "The drawing looks right to me now.", ago: 95 }, { app: "", from: "Parcel at the door", body: "Left with the neighbour at number 12.", ago: 250 }];
const LONG_NOTES = [{ app: "Neighbourhood", from: "Marguerite Oakenfield-Thornbury", body: "The street is closed from Monday to Friday next week for the new water main, so please move all cars to the car park behind the hall.", ago: 1 }, { app: "Mail", from: "Building and Planning Department", body: "Regarding your application, two more drawings are needed.", ago: 47 }, ...NOTES, { app: "Chat", from: "Pip Larkin", body: "Thanks!", ago: 700 }].map((n, i) => ({ ...n, ago: n.ago + i * 60 }));
// What the phone plays, as the glasses keep it: a title of 64 letters and an artist of 48. All made up.
const SONG = { title: "Slow Tide", artist: "Juno Marsh", album: "Harbour Lights", app: "Tunes", playing: 1 };
const LONG_SONG = { title: "An Evening Walk Along the Old Harbour Wall (Live at the Town ...", artist: "Marguerite Oakenfield and the Thornbury Playe...", album: "The Complete Town Hall Recordings, Second Pa...", app: "Tunes", playing: 1 };
const DAYS = [
  { id: "morning", name: "Quiet morning", now: hm(9, 41), events: EV, rem: { title: "Call the dentist", due: "1:00" }, todos: TODOS.slice(0, 3), wx: ["partly", 54, "partly cloudy"], live: [], agents: AGENTS, bat: 84, card: "Thursday 10:00 is free for both of you.", music: SONG, phone: 1 },
  { id: "busy", name: "Meeting in 6 minutes", now: hm(11, 24), events: EV, rem: { title: "Call the dentist", due: "late 20m", late: 1 }, todos: TODOS, wx: ["rain", 55, "rain at 3"], rain: "001355420000", live: [{ icon: "spark", words: "Build needs you", agent: 1 }, { icon: "timer", words: "Tea 5m" }, { icon: "bell", words: "3 new" }], agents: [{ title: "Build: release 14", state: "needs you" }, ...AGENTS], what: "Run the tests again?", timer: ["Tea", 5], unread: 3, notes: NOTES, bat: 61, card: "The supplier moved the call to 2:15 once before.", music: { ...SONG, playing: 0 }, phone: 1 },
  { id: "evening", name: "Nothing left today", now: hm(19, 12), events: EV, todos: [], wx: ["cloud", 48, "cloudy"], live: [], agents: [], notes: NOTES.slice(3), bat: 18, card: "Bins go out tonight.", phone: 1 },
  { id: "long", name: "Long titles", now: hm(12, 48), date: "Wed 30 Sep", events: [{ t: hm(13, 30), end: hm(14, 45), title: "Quarterly planning with the whole extension team" }, { t: hm(15), end: hm(16), title: "Structural engineer about the rear wall and the lintel" }, { t: hm(22, 30), end: hm(23), title: "Late call with the overseas office about samples" }], rem: { title: "Pick up the prescription before the pharmacy closes", due: "late 20m", late: 1 }, todos: [{ title: "Compare the three quotes for the kitchen window frames", due: "late 2h", late: 1 }, { title: "Write to the council about the parking permit renewal", due: "tmrw" }, ...TODOS], wx: ["rain", 102, "heavy rain and thunder"], rain: "999999999999", live: [{ icon: "spark", words: "Release build needs you", agent: 1 }, { icon: "timer", words: "Slow roast 2h 45m" }, { icon: "bell", words: "8 new" }], agents: [{ title: "Release build: wait for the approval of the store", state: "needs you" }, ...AGENTS], what: "Run the database migration on staging and then restart the service?", timer: ["Slow roast", 165], unread: 8, notes: LONG_NOTES, bat: 100, card: "The council says the permit is renewed each March and that the form needs a proof of address no older than three months.", music: LONG_SONG, phone: 1 },
  { id: "walk", name: "Walking a route", now: hm(9, 41), events: EV, todos: TODOS.slice(0, 2), wx: ["sun", 61, "sunny"], live: [], agents: [], nav: { way: "left", distance: "350 ft", road: "Left onto Old Market St", trip: "0.4 mi, 8 min, there at 9:49" }, bat: 72, card: "", phone: 1 },
  { id: "nowx", name: "No weather", now: hm(9, 41), events: EV.slice(0, 1), todos: TODOS.slice(0, 2), wx: null, live: [], agents: [], bat: 77, card: "", phone: 1 },
  { id: "away", name: "Phone not connected", now: hm(10, 8), events: [], todos: [], wx: null, live: [], agents: [], notes: NOTES.slice(1, 3), unread: 1, bat: 52, card: "", phone: 0 },
].map((s) => ready({ data: [["Office", "21.4 C"], ["Exchange rate", "1.0842", 1], null], phoneBat: 73, notes: [], unread: 0, ...(s.wx ? { sunset: hm(18, 31), place: "Springfield" } : {}), ...s }));
/// Works out of a day what the glasses work out for themselves.
function ready(s) {
  s.date ??= "Tue 14 Oct"; s.left = s.events.filter((e) => e.t > s.now); s.next = s.left[0]; s.wait = s.next ? s.next.t - s.now : Infinity; s.soon = s.wait <= 10;
  s.notes ??= []; s.asks = s.agents.filter((a) => a.state === "needs you"); return s;
}
/// A day handed over by Lens. Every part is checked again: titles come from calendars and lists.
function dayFrom(o) {
  const n = (v, a, b, d) => (Number.isFinite(v) ? Math.min(b, Math.max(a, Math.round(v))) : d), t = (v, most = 64) => fold(typeof v === "string" ? v : "").slice(0, most), l = (v, most) => (Array.isArray(v) ? v.slice(0, most).filter((x) => x && typeof x === "object") : []);
  const wx = Array.isArray(o.wx) ? [Object.hasOwn(ICONS, o.wx[0]) && o.wx[0] !== "sky" ? o.wx[0] : "cloud", n(o.wx[1], -99, 199, 0), t(o.wx[2], 40)] : null;
  return ready({
    id: "mine", name: "My day right now", now: n(o.now, 0, 1439, 0), date: t(o.date, 16) || "Today", phone: 1, bat: n(o.bat, 0, 100), sunset: n(o.sunset, 0, 1439), place: t(o.place, 32) || undefined, rain: /^\d{12}$/.test(o.rain) && /[1-9]/.test(o.rain) ? o.rain : undefined, phoneBat: o.phoneBat == null ? undefined : n(o.phoneBat, 0, 100), card: t(o.card, 240), wx, live: [], agents: l(o.agents, 8).map((a) => ({ title: t(a.title), state: t(a.state, 12) || "working" })),
    events: l(o.events, 6).map((e) => ({ t: n(e.t, 0, 1439, 0), end: n(e.end, 0, 1439, 0), title: t(e.title) })).sort((a, b) => a.t - b.t), todos: l(o.todos, 12).map((q) => ({ title: t(q.title), due: t(q.due, 16), late: q.late ? 1 : 0 })),
    data: [0, 1, 2].map((i) => { const c = Array.isArray(o.data) ? o.data[i] : null; return c && typeof c === "object" ? [t(c.label, 16), t(c.value, 20), c.old ? 1 : 0] : null; }),
    rem: o.rem && typeof o.rem === "object" ? { title: t(o.rem.title), due: t(o.rem.due, 16), late: o.rem.late ? 1 : 0 } : undefined,
  });
}
/// A field's value on a day, or nothing while it is not known. FORMAT.md lists what each means.
function valueOf(f, s) {
  const n = s.next, on = s.phone || undefined;
  switch (f) {
    case "time": return s.now; case "date": return s.date; case "weekday": return s.date.split(" ")[0];
    case "next.title": return n?.title; case "next.start": return n?.t; case "next.in_min": return n && s.wait; case "next.in": return n && "in " + span(s.wait); case "next.due": return n && (s.soon ? `${s.wait} min` : clock(n.t)); case "next.leave": return n?.leave;
    case "then.title": return s.left[1]?.title; case "then.start": return s.left[1]?.t; case "events.left": return on && s.left.length;
    case "todos.count": return on && s.todos.length; case "todos.line": return s.todos.length ? `${s.todos.length} to-do${s.todos.length > 1 ? "s" : ""}` : undefined;
    case "reminder": return s.rem && [s.rem.title, s.rem.due].filter(Boolean).join(", "); case "reminder.late": return s.rem && (s.rem.late ? 1 : 0);
    case "temp": return s.wx?.[1]; case "sky": return s.wx?.[2]; case "sky.icon": return s.wx?.[0]; case "rain.in_min": return s.rain && Math.max(0, s.rain.search(/[1-9]/)) * 5; case "sunset": return s.sunset; case "place": return s.place;
    case "agents.waiting": return on && s.asks.length; case "agents.line": { const w = s.agents.filter((a) => a.state === "working").length, d = s.agents.filter((a) => a.state === "done").length; return !on ? undefined : s.agents.length ? `${w} at work, ${d} done` : "No agents running"; }
    case "agent.needs": return s.asks[0] && s.asks[0].title.split(":")[0] + " needs you"; case "agent.what": return s.asks[0] && s.what;
    case "battery": return s.bat; case "phone.battery": return on && s.phoneBat; case "linked": return s.phone ? 1 : 0; case "card": return s.card || undefined;
    // The glasses keep these themselves, so they are known without the phone as well.
    case "notifications.count": return s.notes.length; case "notifications.new": return s.unread ?? 0; case "notifications.line": return s.unread ? `${s.unread} new` : undefined;
    case "notification.app": return s.notes[0]?.app; case "notification.from": return s.notes[0]?.from; case "notification.age": return s.notes[0] && ago(s.notes[0]); case "notification.age_min": return s.notes[0]?.ago;
    case "nav.distance": return s.nav?.distance; case "nav.road": return s.nav?.road; case "nav.trip": return s.nav?.trip; case "music.title": return s.music?.title; case "music.artist": return s.music?.artist; case "music.album": return s.music?.album; case "music.app": return s.music?.app; case "music.state": return s.music && (s.music.playing ? "Playing" : "Paused"); case "music.playing": return s.music?.playing;
    case "timer.in_min": return s.timer?.[1]; case "timer.name": return s.timer?.[0];
  }
}
const ago = (n) => (n.ago ? span(n.ago) : "now"), notesOf = (w, s) => s.notes.map((n, i) => ({ ...n, i })).filter((n) => !w.within || n.ago <= w.within);
/// Who a notification is from: the app and the sender, or the sender alone.
const who = (n) => (n.app ? `${n.app} - ${n.from}` : n.from);
const shows = (w, s) => !w.when || holds(w.when, (f) => valueOf(f, s));
/// The words of a text widget, or nothing when a field in it is not known.
function wordsOf(w, s) {
  let out = "";
  try { for (const p of parseTemplate(w.text)) { if (typeof p === "string") { out += p; continue; } const v = valueOf(p.field, s); if (v === undefined || v === "") return ""; out += FIELDS[p.field][1] === "time" ? clock(v) : v; } } catch { return ""; }
  return out;
}
/// Whether what a widget shows cannot wait. The first such widget on a page is drawn at Peak.
function urgent(w, s) {
  const uses = (f) => (w.text ?? "").includes(`{${f}`) || w.field?.startsWith(f);
  switch (w.kind) {
    case "text": case "number": case "countdown": return (s.soon && uses("next.")) || (s.asks.length > 0 && uses("agent.")) || (!!s.rem?.late && uses("reminder"));
    case "focus": return s.soon; case "live": return s.live.some((q) => q.agent); case "turn": return !!s.nav && /^(\d\d?) ft$/.test(s.nav.distance);
    case "list": return w.from === "agents" ? s.asks.length > 0 : rowsOf(w, s).slice(0, w.rows).some((r) => r.late);
  }
  return false;
}
function rowsOf(w, s) {
  if (w.from === "agents") return [...s.agents].sort((a, b) => (b.state === "needs you") - (a.state === "needs you")).map((a) => ({ k: "agent", title: a.title, due: a.state, late: a.state === "needs you" }));
  const times = w.style === "times", ev = (w.skip_next ? s.left.slice(1) : s.left).map((e) => ({ k: "ev", title: e.title, at: clock(e.t), due: times ? span(Math.max(0, e.end - e.t)) : clock(e.t) }));
  const td = s.todos.map((t) => ({ k: "todo", due: "", ...t })), late = (l) => [...l.filter((r) => r.late), ...l.filter((r) => !r.late)];
  return w.from === "agenda" ? ev : w.from === "todos" ? late(td) : late([...ev, ...(s.rem ? [{ k: "rem", ...s.rem }] : []), ...td]);
}
function wrap(t, size, max, lines) {
  const out = [], words = t.split(" "), glass = Glass.prototype; let cur = "", cut = false;
  while (words.length) { const next = cur ? cur + " " + words[0] : words[0]; if (!cur || textWidth(next, size) <= max) { cur = next; words.shift(); continue; } if (out.length === lines - 1) { cur += " " + words.join(" "); break; } out.push(cur); cur = ""; }
  if (cur) { const [c, k] = glass.cut(cur, size, max); out.push(c); cut = k; }
  return [out, cut || out.some((q) => textWidth(q, size) > max)];
}
function tickMark(g, x, y, l) { g.arc(x, y, 5.5, 0, 360, 2, l); g.poly([[x - 3, y], [x - .5, y + 2.6], [x + 3.4, y - 2.6]], 2, l); }
/// Draws one widget; says where its light fell, whether words were cut, and the rows a crown can choose.
function drawWidget(g, w, s, ui, hot) {
  const [x0, y0, bw, bh] = w.box, R = x0 + bw, r = { w, cut: false, over: false, rows: [], hot }, l = hot ? PEAK : TONE[w.tier], small = Math.max(l, TEXT);
  const side = (all) => Math.round(w.align === "right" ? R - all : w.align === "center" ? x0 + (bw - all) / 2 : x0);
  g.begin(w.box);
  const numerals = (t, extra = 0) => { const nw = numWidth(t, bh), all = nw + extra; r.over = all > bw; const x = side(all); g.num(t, x, y0, bh, l); return x + nw; };
  // Words beside numerals stand on the numerals' last row.
  const beside = (t, x, size, tone) => g.text(t, x, y0 + bh - BASELINE[size], size, tone);
  switch (w.kind) {
    case "clock": { const t = clock(s.now), x = numerals(t, w.date ? 10 + textWidth(s.date, 19) : 0); if (w.date) beside(s.date, x + 10, 19, QUIET); break; }
    case "number": { const v = valueOf(w.field, s); if (v === undefined) break; const deg = w.field === "temp", x = numerals(FIELDS[w.field][1] === "time" ? clock(v) : String(v), deg ? 7 : 0); if (deg) g.arc(x + 4, y0 + 3, 2, 0, 360, 1.6, l); break; }
    case "countdown": {
      const v = valueOf(w.field, s); if (v === undefined) break; const far = w.far && v > 10 ? valueOf(w.far, s) : undefined;
      if (far !== undefined) numerals(clock(far)); else { const size = bh >= 40 ? 19 : 16, x = numerals(String(v), 6 + textWidth("min", size)); beside("min", x + 6, size, l); } break;
    }
    case "text": {
      const t = wordsOf(w, s); if (!t) break; const lh = LINE[w.size], icon = w.icon === "sky" ? s.wx?.[0] : w.icon, pad = w.icon ? 24 : 0, tone = w.size === 16 ? small : l, [ls, cut] = wrap(t, w.size, bw - pad, w.lines); r.cut = cut;
      ls.forEach((q, i) => { const x = w.align === "left" ? x0 + pad : side(textWidth(q, w.size) + pad) + pad; g.text(q, x, y0 + i * lh, w.size, tone); if (!i && icon) g.icon(icon, x - 15, y0 + lh / 2, w.size - 1, tone); });
      if (w.press) r.rows.push({ y0: y0 - 2, y1: y0 + ls.length * lh + 2, title: t, act: "open" }); break;
    }
    case "focus": {
      if (!s.phone) break; const n = s.next; let x = x0; if (!n) { g.text(s.events.length ? "Nothing more today" : "No events today", x, y0 + 4, 22, l); break; }
      let detail = s.soon ? clock(n.t) : "in " + span(s.wait);
      if (s.soon) { const t = String(s.wait), nw = numWidth(t, 44); g.num(t, x, y0 + 2, 44, l); g.text("min", x + nw + 6, y0 + 46 - BASELINE[19], 19, l); x += nw + 48; } else if (w.words) detail = `${clock(n.t)}, ${detail}`; else { const t = clock(n.t); g.num(t, x, y0 + 8, 34, l); x += numWidth(t, 34) + 16; }
      const [t, cut] = g.cut(n.title, 22, R - x); r.cut = cut; g.text(t, x, y0, 22, l); g.text(g.cut(detail, 16, R - x)[0], x, y0 + 30, 16, small); break;
    }
    case "weather": {
      if (!s.wx) break; const [icon, deg, words] = s.wx, d = String(deg), dw = numWidth(d, 16) + 7, core = 26 + dw, ww = textWidth(words, 16), full = w.words && words && core + 8 + ww <= bw, x = side(core + (full ? 8 + ww : 0));
      g.icon(icon, x + 11, y0 + 12, 22, l); g.num(d, x + 26, y0 + 4, 16, l); g.arc(x + 26 + dw - 4, y0 + 6, 2, 0, 360, 1.6, l); if (full) g.text(words, x + core + 8, y0 + 5, 16, small); r.over = core > bw; break;
    }
    case "list": {
      const all = rowsOf(w, s), lh = LINE[w.size], show = all.slice(0, w.rows), more = all.length - show.length, times = w.style === "times", pad = times ? 82 : 24, mx = x0 + pad - 16;
      if (!all.length) { if (s.phone) { const none = { agenda: "Nothing more today", agents: "No agents running" }[w.from]; if (none) g.text(none, x0, y0, w.size, l); else if (w.from === "todos" || !s.next) { tickMark(g, x0 + 8, y0 + lh / 2, l); g.text("All done", x0 + 24, y0, w.size, l); } } break; }
      show.forEach((q, i) => {
        const y = y0 + i * lh, cy = y + lh / 2, done = ui && q.k === "todo" && ui.done.has(q.title), base = w.size === 16 ? Math.max(TONE[w.tier], TEXT) : TONE[w.tier], tone = done ? QUIET : q.late && hot ? PEAK : base;
        if (times && q.at) g.text(q.at, x0 + 48, y, w.size, tone, "right");
        if (done) tickMark(g, mx, cy, tone); else if (q.k === "ev") g.dot(mx, cy, 4.5, tone); else if (q.k === "rem") g.icon("bell", mx, cy, 17, tone); else if (q.k === "agent") { if (q.late) g.icon("spark", mx, cy, 17, tone); else if (q.due === "done") tickMark(g, mx, cy, tone); else { g.arc(mx, cy, 5.5, 0, 360, 2, tone); g.dot(mx, cy, 1.8, tone); } } else g.arc(mx, cy, 5.5, 0, 360, 2, tone);
        const last = i === w.rows - 1 && more > 0, due = last ? `+${more} more` : q.due || "", dw = due ? textWidth(due, 16) + 10 : 0; if (due) g.text(due, R, y + BASELINE[w.size] - BASELINE[16], 16, q.late && hot && !last ? PEAK : TEXT, "right");
        const [t, cut] = g.cut(q.title, w.size, bw - pad - dw); if (cut) r.cut = true; const tx = x0 + pad, tw = Math.round(g.text(t, tx, y, w.size, tone));
        if (q.late && q.k !== "agent" && !done) g.bar(tx, y + lh - 2, tw, 2, tone); if (done) g.bar(tx - 2, y + BASELINE[w.size] - 6, tw + 4, 2, QUIET);
        if ((w.press === "tick" && q.k === "todo") || w.press === "item") r.rows.push({ y0: y - 1, y1: y + lh + 1, title: q.title, act: w.press === "tick" ? "tick" : "open" });
      }); break;
    }
    case "note": {
      const n = notesOf(w, s)[0]; if (!n) { g.text(s.notes.length ? "Nothing new" : "No notifications", x0, y0 + 12, 22, l); break; }
      // The sender; under it the app and how long ago, or with `show_text` what it says.
      const age = ago(n), top = w.show_text ? textWidth(age, 16) + 10 : 0, [a, c1] = g.cut(w.show_text ? who(n) : n.from, 22, bw - top), [b] = g.cut(w.show_text ? n.body : [n.app, age].filter(Boolean).join(", "), 16, bw);
      g.text(a, x0, y0, 22, l); if (top) g.text(age, R, y0 + BASELINE[22] - BASELINE[16], 16, small, "right"); g.text(b, x0, y0 + 30, 16, small); r.cut = c1; if (w.press) r.rows.push({ y0: y0 - 2, y1: y0 + 54, title: who(n), act: "open" }); break;
    }
    case "notes": {
      const all = notesOf(w, s).filter((n) => !w.skip_next || n.i), lh = LINE[w.size]; let y = y0;
      if (!all.length) { g.text(!s.notes.length ? "No notifications" : w.within ? "Nothing new" : "Nothing earlier", x0, y0, w.size, Math.max(l, w.size === 16 ? TEXT : 0)); break; }
      all.slice(0, w.rows).forEach((n, i) => {
        // A filled mark while it is new, an open one once the list has been opened.
        const age = ago(n), cy = y + lh / 2, tone = w.size === 16 ? small : l; if (n.i < (s.unread ?? 0)) g.dot(x0 + 8, cy, 4.5, tone); else g.arc(x0 + 8, cy, 4, 0, 360, 2, tone);
        g.text(age, R, y + BASELINE[w.size] - BASELINE[16], 16, TEXT, "right"); const [t, cut] = g.cut(who(n), w.size, bw - 24 - textWidth(age, 16) - 10); if (cut) r.cut = true; g.text(t, x0 + 24, y, w.size, tone);
        const top = y; y += lh; if (!i && w.show_text) { g.text(g.cut(n.body, 16, bw - 24)[0], x0 + 24, y, 16, small); y += lh; } if (w.press) r.rows.push({ y0: top - 1, y1: y + 1, title: who(n), act: "open" });
      }); break;
    }
    case "music": {
      const m = s.music, lh = LINE[w.size], tone = w.size === 16 ? small : l; if (!s.phone) break;
      if (!m) { g.text("Nothing playing", x0, y0, w.size, tone); break; }
      // The sign says what it does now: a triangle while it plays, two bars while it is paused.
      const cy = y0 + lh / 2; if (m.playing) g.poly([[x0 + 4, cy - 5], [x0 + 13, cy], [x0 + 4, cy + 5], [x0 + 4, cy - 5]], 2, tone); else for (const x of [4, 10]) g.bar(x0 + x, cy - 6, 3, 12, tone);
      const one = w.lines === 1, last = y0 + bh - lh + (one ? BASELINE[w.size] - BASELINE[16] : 0), app = w.player && textWidth(m.app, 16) <= bw / 3 ? m.app : "", room = bw - 24 - (app ? textWidth(app, 16) + 10 : 0);
      if (app) g.text(app, R, last, 16, TEXT, "right"); const [t, cut] = g.cut(one && m.artist ? `${m.title} - ${m.artist}` : m.title, w.size, one ? room : bw - 24); r.cut = cut; g.text(t, x0 + 24, y0, w.size, tone);
      if (!one) g.text(g.cut(m.artist, 16, room)[0], x0 + 24, last, 16, small); if (w.press) r.rows.push({ y0: y0 - 2, y1: y0 + bh + 2, title: m.title, act: "open" }); break;
    }
    case "data": {
      // The label, a small clock at the right when the value is old, and the value under it.
      const c = s.data?.[FIELDS[w.field][0] - 130], [label, value, old] = c ?? [`Data card ${w.field.slice(5)}`, "Set up in Lens", 0]; const [a, c1] = g.cut(label, 16, bw - (old ? 18 : 0)), [b, c2] = g.cut(value || "No value yet", w.size, bw);
      g.text(a, x0, y0, 16, small); if (old) { const x = R - 6, y = y0 + 10; g.arc(x, y, 5, 0, 360, 1.6, TEXT); g.poly([[x, y - 3], [x, y], [x + 2.4, y]], 1.4, TEXT); } g.text(b, x0, y0 + 20, w.size, w.size === 16 ? small : l); r.cut = c1 || c2; break;
    }
    case "live": (w.from === "live.agents" ? s.live.filter((q) => q.agent) : s.live).slice(0, w.rows).forEach((q, i) => { const y = y0 + i * 20, tone = q.agent && hot ? PEAK : Math.max(TONE[w.tier], TEXT); g.icon(q.icon, x0 + 8, y + 10, 16, tone); const [t, cut] = g.cut(q.words, 16, bw - 22); if (cut) r.cut = true; g.text(t, x0 + 22, y, 16, tone); if (w.press) r.rows.push({ y0: y - 1, y1: y + 21, title: q.words, act: "open" }); }); break;
    case "dayline": {
      if (!s.phone) break; const X = (m) => Math.round(x0 + (bw - 1) * Math.min(1, Math.max(0, (m - 420) / 840))), y = y0 + 13, n = X(s.now);
      if (n > x0 + 8) g.bar(x0, y, n - 5 - x0, 2, TRACE); if (n < R - 8) g.bar(n + 5, y, R - n - 5, 2, QUIET);
      for (let h = 9; h < 21; h += 3) { const x = X(h * 60); g.bar(x - 1, y + 5, 2, 4, h * 60 > s.now ? QUIET : TRACE); g.text(String((h + 11) % 12 + 1), x, y0 + 23, 16, TEXT, "center"); }
      for (const e of s.events) if (X(e.end) > X(e.t) + 2) g.bar(X(e.t) + 1, y - 7, X(e.end) - X(e.t) - 2, 4, e.end <= s.now ? TRACE : TONE[w.tier]); g.bar(Math.max(x0, n - 1), y0 + 1, 3, 21, TEXT); break;
    }
    case "rain": { if (!s.rain) break; const step = Math.floor(bw / 12), wide = step - 4; [...s.rain].forEach((c, i) => { const h = +c ? Math.max(3, Math.round((bh - 4) * c / 9)) : 2; g.bar(x0 + i * step, y0 + bh - h, wide, h, +c ? l : TRACE); }); break; }
    case "bar": { const v = valueOf(w.field, s); if (v === undefined) break; const full = Math.round(bw * Math.min(1, v / w.max)); g.bar(x0, y0 + 3, bw, 2, TRACE); if (full) g.bar(x0, y0 + 2, full, 4, l); break; }
    case "ring": { const v = valueOf(w.field, s); if (v === undefined) break; const c = bw / 2, at = 360 * Math.min(1, v / w.max); g.arc(x0 + c, y0 + c, c - 2, 0, 360, 2, TRACE); if (at) g.arc(x0 + c, y0 + c, c - 2, -90, at - 90, 3, l); if (bw >= 44) g.text(String(v), x0 + c, y0 + Math.round(c) - 11, 19, Math.max(l, TEXT), "center"); break; }
    case "line": g.bar(x0, y0, bw, 2, l); break;
    case "icon": { const n = w.icon === "sky" ? s.wx?.[0] : w.icon; if (n) g.icon(n, x0 + bw / 2, y0 + bh / 2, bw - 2, l); break; }
    case "turn": {
      if (!s.nav) break; const { way, distance, road } = s.nav, cx = x0 + 30, m = /^([\d.]+) *(.*)$/.exec(distance);
      if (way === "straight") { g.poly([[cx, y0 + 80], [cx, y0 + 10]], 4, l); g.poly([[cx - 14, y0 + 24], [cx, y0 + 10], [cx + 14, y0 + 24]], 4, l); } else { const d = way === "right" ? 1 : -1; g.poly([[cx - d * 14, y0 + 80], [cx - d * 14, y0 + 32], [cx - d * 6, y0 + 24], [cx + d * 22, y0 + 24]], 4, l); g.poly([[cx + d * 10, y0 + 11], [cx + d * 23, y0 + 24], [cx + d * 10, y0 + 37]], 4, l); }
      const x = x0 + 72; if (m && !m[1].includes(".")) { g.num(m[1], x, y0 + 6, 44, l); g.text(m[2], x + numWidth(m[1], 44) + 6, y0 + 50 - BASELINE[19], 19, l); } else g.text(distance, x, y0 + 24, 22, l);
      const size = textWidth(road, 22) <= R - x ? 22 : 19, [t, cut] = g.cut(road, size, R - x); r.cut = cut; g.text(t, x, y0 + 79 - BASELINE[size], size, l); break;
    }
  }
  g.end(); r.bb = g.bb; return r;
}
/// The microphone, battery and link signs. The glasses draw them last, on black, on every page: no
/// layout can take them away or cover them.
function signs(g, s) {
  const m = [["mic", QUIET]]; if (s.bat < 20) m.push(["battery", TEXT]); if (!s.phone) m.push(["linklost", TEXT]);
  const x0 = SAFE.r - 26 * m.length; g.begin([x0, CORNER.t, SAFE.r - x0, CORNER.b - CORNER.t]); g.letters = g.letters.filter(([x, y, q]) => x + q.w <= x0 || x >= SAFE.r || y >= CORNER.b || y + q.h <= CORNER.t); g.g.fillStyle = "#000"; g.g.fillRect(x0, CORNER.t, SAFE.r - x0, CORNER.b - CORNER.t);
  m.forEach(([n, t], i) => g.icon(n, SAFE.r - 9 - 26 * i, 26, 18, t)); g.end();
}
/// Draws a page. `ui` has the row the crown is on and what was ticked off, or is left out.
function drawPage(g, list, s, ui) {
  g.clear(); const out = []; let claimed = false;
  for (const w of list) { let on = false; try { on = shows(w, s); } catch {} if (!on) continue; const hot = !claimed && urgent(w, s); claimed ||= hot; out.push(drawWidget(g, w, s, ui, hot)); }
  signs(g, s);
  if (ui && ui.chosen != null) { const c = crownRows(out)[ui.chosen]; if (c) { g.begin([0, 0, W, H]); g.brackets(c.w.box[0] - 6, c.y0, c.w.box[0] + c.w.box[2] + 6, c.y1); g.end(); } }
  return out;
}
/// The rows the crown stops at: the widgets in their order, the rows of each from the top.
const crownRows = (rec) => rec.flatMap((r) => r.rows.map((q) => ({ ...q, w: r.w })));
