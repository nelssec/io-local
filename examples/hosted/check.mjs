#!/usr/bin/env node
// Reads an app folder or an .rpk and says what Lens would refuse, and what is likely to go wrong when it runs.
//   node examples/hosted/check.mjs <app folder or .rpk> ...
// It never runs the app. The file and its manifest are checked by the rules of Lens (ios/Lens/Link/HostedPackage.swift,
// HostedSettings.swift, HostedForm.swift, HostedNet.swift and HostedHome.swift). The numbers are in limits.json, which a
// test compares with that code. main.js is only searched as text: a word inside a text or a name of your own can be
// reported by mistake, and a name that is put together while the app runs is not found.
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import vm from "node:vm";
import zlib from "node:zlib";
import { pack } from "./pack.mjs";

export const limits = JSON.parse(fs.readFileSync(path.join(import.meta.dirname, "limits.json"), "utf8"));
const { package: file, form, screen } = limits;
const MB = 1024 * 1024;

/** Lens does not add the app. */
class Refused extends Error {}
const refuse = (words) => { throw new Refused(words); };

// ---- The file -------------------------------------------------------------------------------

function unzip(zip) {
  if (zip.length > file.fileBytes) refuse(`the file has ${zip.length} bytes, and ${file.fileBytes / MB} MB is the most`);
  const broken = () => refuse("this is not an app file (a ZIP), or it is damaged");
  let end = zip.length - 22;
  while (end >= 0 && !(zip.readUInt32LE(end) === 0x06054b50 && end + 22 + zip.readUInt16LE(end + 20) === zip.length)) end -= 1;
  if (end < 0) broken();
  const count = zip.readUInt16LE(end + 10), start = zip.readUInt32LE(end + 16), stop = start + zip.readUInt32LE(end + 12);
  if (stop > end || zip.readUInt16LE(end + 4) !== 0 || zip.readUInt16LE(end + 8) !== count) broken();
  if (count > file.entries) refuse(`there are ${count} files in it, and ${file.entries} is the most`);
  const files = new Map(), seen = new Set();
  let at = start, total = 0;
  for (let i = 0; i < count; i += 1) {
    if (at + 46 > stop || zip.readUInt32LE(at) !== 0x02014b50) broken();
    const flags = zip.readUInt16LE(at + 8), method = zip.readUInt16LE(at + 10), crc = zip.readUInt32LE(at + 16), packed = zip.readUInt32LE(at + 20), size = zip.readUInt32LE(at + 24);
    const length = zip.readUInt16LE(at + 28), mode = zip.readUInt32LE(at + 38) >>> 16, local = zip.readUInt32LE(at + 42);
    const raw = zip.subarray(at + 46, at + 46 + length), name = raw.toString("utf8");
    const parts = name.split("/");
    if (parts.length > 1 && parts.at(-1) === "") parts.pop();
    if (!name || length > 200 || /[\\:\u0000-\u001f\u007f]/.test(name) || parts.some((part) => ["", ".", ".."].includes(part))) refuse(`the file name ${JSON.stringify(name)} is not allowed`);
    if (flags & 0x41 || (mode & 0xf000) === 0xa000 || ![0, 8].includes(method) || (method === 0 && packed !== size)) refuse(`${name} is encrypted, a link, or packed in a way that Lens does not read (use plain ZIP, stored or deflated)`);
    if (seen.has(name.toLowerCase())) refuse(`${name} is in it twice (large and small letters count as the same)`);
    seen.add(name.toLowerCase());
    total += size;
    if (total > file.unpackedBytes) refuse(`it unpacks to more than ${file.unpackedBytes / MB} MB`);
    if (local + 30 > start || zip.readUInt32LE(local) !== 0x04034b50 || zip.readUInt16LE(local + 8) !== method || zip.readUInt16LE(local + 26) !== length
      || !zip.subarray(local + 30, local + 30 + length).equals(raw)) broken();
    const from = local + 30 + length + zip.readUInt16LE(local + 28);
    if (from + packed > start) broken();
    const get = () => {
      let data = zip.subarray(from, from + packed);
      try { if (method === 8) data = size ? zlib.inflateRawSync(data, { maxOutputLength: size }) : Buffer.alloc(0); } catch { data = null; }
      if (!data || data.length !== size || zlib.crc32(data) !== crc) refuse(`${name} is damaged`);
      return data;
    };
    files.set(name, Object.assign(get, { size }));
    at += 46 + length + zip.readUInt16LE(at + 30) + zip.readUInt16LE(at + 32);
  }
  return files;
}

function read(files, name, most) {
  const get = files.get(name);
  if (!get) return null;
  if (get.size > most) refuse(`${name} has ${get.size} bytes, and ${most} is the most`);
  return get();
}

function signature(files, id) {
  const raw = read(files, "META-INF/rpk-signature.json", 256 * 1024);
  if (!raw) return;
  const bad = () => refuse("META-INF/rpk-signature.json does not fit the files. Sign it again, or leave the signature out: none is needed");
  try {
    const { payloadType: type, payload, signer, signatures } = JSON.parse(raw);
    const body = Buffer.from(payload, "base64"), inner = JSON.parse(body);
    const key = crypto.createPublicKey({ key: { kty: "OKP", crv: "Ed25519", x: Buffer.from(signer.publicKey, "base64").toString("base64url") }, format: "jwk" });
    const signed = Buffer.concat([Buffer.from(`DSSEv1 ${Buffer.byteLength(type)} ${type} ${body.length} `), body]);
    if (signer.algorithm !== "Ed25519" || inner.package !== id || !signatures.some(({ sig }) => crypto.verify(null, signed, key, Buffer.from(sig, "base64")))) bad();
    const named = new Set(inner.files.map((one) => {
      if (crypto.createHash("sha256").update(files.get(one.path)()).digest("hex") !== one.sha256.toLowerCase()) bad();
      return one.path;
    }));
    for (const name of files.keys()) if (!named.has(name) && !name.startsWith("META-INF/") && !name.endsWith("/")) bad();
  } catch { bad(); }
}

// ---- Addresses ------------------------------------------------------------------------------

const plainName = (raw) => {
  const host = raw.toLowerCase().replace(/\.$/, ""), labels = host.split(".");
  const fine = host.length <= 253 && labels.every((label) => /^(?!-)[a-z0-9-]{1,63}$/.test(label) && !label.endsWith("-")) && /[a-z]/.test(labels.at(-1)) && !labels.at(-1).startsWith("0x");
  return fine ? host : null;
};

/** Hosts that Lens refuses whatever is switched on. */
export function isRefused(host) {
  const labels = host.split("."), { endings, makers, clouds, words } = limits.refused;
  return endings.includes(labels.at(-1)) || labels.some((label) => label === "tcl" || words.some((word) => label.includes(word)))
    || labels.some((_, at) => [...makers, ...clouds].includes(labels.slice(at).join(".")));
}

/** An address of a device as an `address` field or `homeHosts` takes it: { home, tailscale }, or null. */
function device(raw) {
  const typed = raw.trim(), match = /^(?:(https?):\/\/)?(\[[0-9a-f:.]+\]|[^/:?#@[\]\s]+)(?::(\d+))?\/?$/i.exec(typed);
  if (!match || typed.length > 300) return null;
  const host = match[2].toLowerCase().replace(/^\[|\]$/g, ""), port = match[3] === undefined ? 80 : Number(match[3]);
  if (port < 1 || port > 65535) return null;
  if (/^\d+(\.\d+){3}$/.test(host)) {
    const four = host.split(".").map(Number);
    if (four.some((n, i) => n > 255 || String(n) !== host.split(".")[i])) return null;
    const tailscale = four[0] === 100 && (four[1] & 0xc0) === 64;
    return tailscale || four[0] === 10 || (four[0] === 172 && four[1] >> 4 === 1) || (four[0] === 192 && four[1] === 168) ? { home: true, tailscale } : null;
  }
  if (host.includes(":")) {
    const tailscale = host.startsWith("fd7a:115c:a1e0:");
    return tailscale || /^(f[cd][0-9a-f]{2}|fe[89ab][0-9a-f]):/.test(host) ? { home: true, tailscale } : null;
  }
  const name = plainName(host);
  if (!name || name === "localhost" || name.endsWith(".localhost") || isRefused(name)) return null;
  const tailscale = name.endsWith(".ts.net");
  return { home: tailscale || !name.includes(".") || name.endsWith(".local"), tailscale };
}

// ---- The form -------------------------------------------------------------------------------

const letters = (text) => [...new Intl.Segmenter().segment(text)].length;
const isObject = (value) => value !== null && typeof value === "object" && !Array.isArray(value);
const oneLine = (text) => !/[\u0000-\u001f\u007f\u2028\u2029]/.test(text);
const isKey = (key) => typeof key === "string" && /^[a-z][A-Za-z0-9_]{0,31}$/.test(key);
const isNumber = (value) => typeof value === "number" && Math.abs(value) <= 1e12;

function oneField(row, place) {
  const no = (words) => refuse(`"settings": ${words}`);
  if (!isObject(row)) no(`${place} is not an object`);
  if (!isKey(row.key)) no(`${place} needs a key: a small letter, then up to 31 letters, digits or _`);
  const { key, kind } = row, known = new Set(["key", "label", "kind", "help", "required", "default"]);
  const words = (name, most, from = row) => {
    if (from[name] !== undefined && (typeof from[name] !== "string" || letters(from[name]) > most || !oneLine(from[name]))) no(`the ${name} of "${key}" has to be one line of at most ${most} characters`);
    return (from[name] ?? "").trim();
  };
  if (!words("label", form.label)) no(`"${key}" needs a label`);
  const fromApp = () => {
    if (row.from === undefined) return false;
    if (row.from !== "app" || row.options !== undefined) no(`from of "${key}" can only be "app", and then without options`);
    known.add("list").add("group");
    return true;
  };
  const options = () => {
    if (!Array.isArray(row.options) || row.options.length < 2 || row.options.length > form.options) no(`"${key}" needs 2 to ${form.options} options`);
    const values = row.options.map((item) => {
      const value = isObject(item) && Object.keys(item).every((name) => ["value", "label"].includes(name)) ? item.value : item;
      if (typeof value !== "string") no(`an option of "${key}" is neither text nor { value, label }`);
      if (isObject(item)) words("label", form.label, item);
      if (!value || letters(value) > form.label || !oneLine(value)) no(`an option of "${key}" is empty or longer than ${form.label} characters`);
      return value;
    });
    if (new Set(values).size !== values.length) no(`two options of "${key}" are the same`);
    return values;
  };
  let all = null, offered = false;
  switch (kind) {
    case "text": case "secret": case "switch": case "address": break;
    case "number":
      for (const name of ["min", "max", "step"]) {
        known.add(name);
        if (row[name] !== undefined && !isNumber(row[name])) no(`${name} of "${key}" has to be a number`);
      }
      if (row.min >= row.max) no(`min of "${key}" has to be below its max`);
      if (row.step <= 0) no(`step of "${key}" has to be above zero`);
      break;
    case "choice":
      if (row.from !== undefined) { known.add("from"); offered = fromApp(); break; }
      known.add("options").add("style");
      all = options();
      if (row.style !== undefined && (row.style !== "segments" || all.length > 4)) no(`the style of "${key}" can be "segments", for 2 to 4 options`);
      break;
    case "pick": case "groups":
      for (const name of kind === "pick" ? ["from", "options", "max", "inline"] : ["from", "options"]) known.add(name);
      if (kind === "pick" && row.max !== undefined && !(Number.isInteger(row.max) && row.max >= 1 && row.max <= form.picked)) no(`max of "${key}" has to be a whole number from 1 to ${form.picked}`);
      offered = fromApp();
      if (!offered) options();
      break;
    case "action": known.delete("required"); known.delete("default"); break;
    default: no(`the kind of "${key}" has to be text, secret, number, switch, choice, pick, groups, action or address`);
  }
  const odd = Object.keys(row).filter((name) => !known.has(name)).sort()[0];
  if (odd) no(`"${key}" has "${odd}", which Lens does not know${kind === "action" ? " for a button" : ""}`);
  words("help", form.help);
  words("group", form.itemGroup);
  for (const name of ["required", "inline"]) if (row[name] !== undefined && typeof row[name] !== "boolean") no(`${name} of "${key}" has to be true or false`);
  if (row.list !== undefined && typeof row.list !== "string") no(`list of "${key}" is the key of another field`);
  if (row.default !== undefined) {
    const value = row.default, text = typeof value === "string";
    if (kind === "secret") no(`"${key}" is a secret, and a secret has no default`);
    if (offered || kind === "pick" || kind === "groups") no(`"${key}" has a default, and what the owner picks has none`);
    const place = text && kind === "address" ? device(value) : null;
    const fits = { switch: typeof value === "boolean", number: isNumber(value) && !(value < row.min) && !(value > row.max), choice: all?.includes(value), text: text && letters(value) <= form.text && oneLine(value), address: place && !place.tailscale };
    if (!fits[kind]) no(`the default of "${key}" does not fit it`);
  }
  return { key, kind, offered, list: row.list };
}

function readForm({ settings, sections }) {
  const fields = [];
  if (settings !== undefined) {
    if (!Array.isArray(settings)) refuse('"settings" has to be a list');
    if (settings.length > form.fields) refuse(`"settings": there are ${settings.length} fields, and ${form.fields} is the most`);
    settings.forEach((row, at) => {
      const field = oneField(row, `field ${at + 1}`);
      if (fields.some((one) => one.key === field.key)) refuse(`"settings": two fields have the key "${field.key}"`);
      fields.push(field);
    });
    for (const { key, list } of fields.filter((one) => one.list !== undefined)) {
      const owner = fields.find((one) => one.key === list);
      if (!owner?.offered || owner.list !== undefined || owner.key === key) refuse(`"settings": list of "${key}" has to be the key of another field with "from": "app" that has a list of its own`);
    }
  }
  if (sections !== undefined) {
    const no = (words) => refuse(`"sections": ${words}`);
    if (!Array.isArray(sections) || sections.length > form.sections) no(`it has to be a list of at most ${form.sections}`);
    const keys = new Set(), placed = new Set();
    sections.forEach((row, at) => {
      if (!isObject(row) || !isKey(row.key)) no(`section ${at + 1} needs a key: a small letter, then up to 31 letters, digits or _`);
      if (keys.has(row.key)) no(`two have the key "${row.key}"`);
      keys.add(row.key);
      if (typeof row.title !== "string" || !row.title || row.title !== row.title.trim() || letters(row.title) > form.label || !oneLine(row.title)) no(`"${row.key}" needs a title of one line, at most ${form.label} characters`);
      if (!Array.isArray(row.fields) || !row.fields.length || row.fields.some((name) => typeof name !== "string")) no(`"${row.key}" needs its fields`);
      for (const name of row.fields) {
        if (!fields.some((one) => one.key === name)) no(`there is no field "${name}"`);
        if (placed.has(name)) no(`"${name}" is there twice`);
        placed.add(name);
      }
      if (row.icon !== undefined && typeof row.icon !== "string") no(`the icon of "${row.key}" is a name`);
      const odd = Object.keys(row).filter((name) => !["key", "title", "icon", "fields"].includes(name)).sort()[0];
      if (odd) no(`"${row.key}" has "${odd}", which Lens does not know`);
    });
  }
  return fields;
}

// ---- Letters --------------------------------------------------------------------------------

// Lens sends these, and the font of the stock system, which io-local uses, does not have them. Read from
// SourceHanSansCN_Regular.ttf of the stock system. The glasses draw an empty box.
const notInFont = "ĄąĆćĈĉĊċČčĎďĔĕĖėĘęĜĝĞğĠġĢģĤĥĦħĬĭĮįİıĲĳĴĵĶķĸĹĺĻļĽľĿŀŁłŅņŉŊŋŐőŔŕŖŗŘřŚśŜŝŞşŠšŢţŤťŦŧŮůŰűŲųŴŵŶŷŸŹźŻżŽžſ";

/** What becomes of one character outside ASCII in `text` (HostedText.clean and GlassesWire.text in Lens): null when it is drawn as it is. */
export function becomes(char) {
  const code = char.codePointAt(0);
  if (notInFont.includes(char)) return "an empty box";
  if ("\u2018\u2019\u201a\u2032".includes(char)) return "'";
  if ("\u201c\u201d\u201e\u2033".includes(char)) return '"';
  if ((code >= 0x2010 && code <= 0x2015) || code === 0x2212 || code === 0x2022) return "-";
  if (code === 0x2026) return "...";
  if (code === 0xa0 || (code >= 0x2000 && code <= 0x200a) || code === 0x202f) return "a space";
  if ((code >= 0x20 && code <= 0x7e) || (code >= 0xa1 && code <= 0x17f) || code === 0x20ac) return null;
  return "nothing: it is left out";
}

// ---- The script -----------------------------------------------------------------------------

/** What a browser or Node has and an app does not, with what to use in its place. */
const absent = {
  fetch: "use iolocal.fetch", XMLHttpRequest: "use iolocal.fetch", WebSocket: "", EventSource: "", Headers: "give iolocal.fetch a plain object", Request: "", Response: "", FormData: "send text", AbortController: "", AbortSignal: "",
  localStorage: "use iolocal.storage", sessionStorage: "use iolocal.storage", indexedDB: "use iolocal.storage", caches: "",
  window: "use globalThis", self: "use globalThis", document: "use iolocal.draw", navigator: "", location: "the position is iolocal.location", alert: "", history: "", Image: "", Audio: "", OffscreenCanvas: "", Notification: "use iolocal.notice",
  requestAnimationFrame: "use setInterval", cancelAnimationFrame: "", setImmediate: "use setTimeout", queueMicrotask: "use Promise.resolve().then()", structuredClone: "use JSON.parse(JSON.stringify(value))",
  crypto: "", performance: "use Date.now()", Blob: "", File: "", FileReader: "", ReadableStream: "", TextDecoderStream: "", TextEncoderStream: "", CompressionStream: "", DecompressionStream: "", FinalizationRegistry: "",
  Worker: "", MessageChannel: "", BroadcastChannel: "", postMessage: "", addEventListener: "use iolocal.on", importScripts: "", EventTarget: "", Event: "", DOMException: "",
  require: "put all code in main.js", module: "", exports: "", process: "", Buffer: "use Uint8Array, atob or btoa",
  eval: "no code can be made from text", Function: "no code can be made from text", WebAssembly: "", SharedArrayBuffer: "", Atomics: "",
};
const calls = ["version", "width", "height", "app", "on", "draw", "measure", "wrap", "storage", "settings", "close", "fetch", "calendar", "notice", "location", "heading", "listen", "motion"];
const events = ["turn", "press", "pause", "resume", "stop", "settings", "offer", "action", "location", "heading", "listen", "motion", "nod", "glance"];
const rapp = ["appContext", "UIScene", "InputEvent", "KeyEvent", "Column", "Text", "Space", "state", "storage", "withUIConfigure", "timers", "reportCrash", "fetch"];
const permissionOf = { calendar: "iolocal.calendar", notice: "iolocal.notice", location: "iolocal.location", heading: "iolocal.heading", listen: "iolocal.listen", motion: "iolocal.motion", nod: "iolocal.motion", glance: "iolocal.motion" };
export const permissions = [...new Set([...Object.values(permissionOf), "iolocal.location.coarse"])];

/** Comments taken out where that is safe without reading the language: whole lines and whole blocks. */
const bare = (script) => script.replace(/^[ \t]*\/\*[\s\S]*?\*\//gm, (all) => all.replace(/[^\n]/g, " ")).replace(/^[ \t]*\/\/.*$/gm, "");

function look(script, manifest, reach, say) {
  try { new vm.Script(script, { filename: "main.js" }); } catch (error) {
    if (!(error instanceof SyntaxError)) throw error;
    say("error", `main.js line ${/main\.js:(\d+)/.exec(error.stack)?.[1] ?? "?"}: ${error.message}. It is run as one plain script: no import, no export, no await outside a function`);
  }
  const text = bare(script), lines = text.split("\n");
  const once = new Map();
  /** One line for each thing, with the places it is in. */
  const found = (level, words, line) => { const key = `${level} ${words}`; once.set(key, { level, words, at: [...(once.get(key)?.at ?? []), line + 1] }); };
  const declared = (name) => new RegExp(`(?:\\b(?:const|let|var|function|class)\\s+${name}\\b)|(?:\\b(?:const|let|var)\\s*[[{][^=;]*\\b${name}\\b)`).test(text);
  const own = new Set(Object.keys(absent).filter(declared));
  const asked = new Set(Array.isArray(manifest.permissions) ? manifest.permissions : []);
  if (asked.has("iolocal.location.coarse")) asked.add("iolocal.location");
  const needs = (name, line) => { const need = permissionOf[name]; if (need && !asked.has(need)) found("error", `${name} needs "${need}" in "permissions"`, line); };
  lines.forEach((line, at) => {
    for (const [name, instead] of Object.entries(absent)) {
      if (own.has(name) || !line.includes(name)) continue;
      const used = new RegExp(`(?<![\\w$.'"\`-])${name}\\s*(?:\\?\\.|[.([])|\\bnew\\s+${name}\\b`).test(line);
      if (used) found("error", `${name} is not there${instead ? `: ${instead}` : ""}`, at);
    }
    if (/(?<![\w$.])import\s*[(.]/.test(line)) found("error", "import() is not there: put all code in main.js", at);
    for (const [, name] of line.matchAll(/\biolocal\??\.(\w+)/g)) if (calls.includes(name)) needs(name, at); else found("error", `iolocal.${name} is not there`, at);
    for (const [, name] of line.matchAll(/\biolocal\.on\(\s*['"`]([^'"`]*)['"`]/g)) if (events.includes(name)) needs(name, at); else found("error", `there is no event "${name}"`, at);
    for (const [, name] of line.matchAll(/\brapp\.(\w+)/g)) if (!rapp.includes(name)) found("error", `rapp.${name} is not in Lens`, at);
    if (/\biolocal\??\.fetch\b/.test(line) && !reach.any) found("error", 'iolocal.fetch is never there: the manifest has no "networkHosts", no "homeHosts" and no field of kind "address"', at);
    for (const [, scheme, host] of line.matchAll(/\b(https?):\/\/([A-Za-z0-9.-]+)/g)) {
      const name = plainName(host);
      if (!name || !name.includes(".") || device(`${scheme}://${host}`)?.home) continue;
      if (isRefused(name)) found("error", `${name} is always refused`, at);
      else if (!reach.hosts.includes(name)) found("note", `${name} is not in "networkHosts". A request to it is refused`, at);
      else if (scheme === "http") found("error", `http://${name} is refused: only https works on the internet`, at);
    }
    // `size` of an icon is another thing, so a match that runs into one is left alone.
    const sizes = [...line.matchAll(/(?:\.text|\bwrap)\([^;]*?\bsize:\s*(\d+(?:\.\d+)?)/g)].filter(([all]) => !all.includes(".icon(")).concat([...line.matchAll(/\bmeasure\([^()]*,\s*(\d+(?:\.\d+)?)\s*\)/g)]);
    for (const [, size] of sizes) if (!limits.textSizes.includes(Number(size))) {
      const near = limits.textSizes.reduce((a, b) => (Math.abs(b - size) < Math.abs(a - size) ? b : a));
      found("note", `text of size ${size} is drawn at ${near}: the sizes are ${limits.textSizes.join(", ")}`, at);
    }
    for (const [, name] of line.matchAll(/\.icon\(\s*['"]([^'"]*)['"]/g)) if (!limits.icons.includes(name)) found("error", `there is no icon "${name}"`, at);
    const written = line.replace(/\\u\{([0-9a-fA-F]+)\}|\\u([0-9a-fA-F]{4})/g, (all, long, short) => { const code = parseInt(long ?? short, 16); return code < 0x110000 ? String.fromCodePoint(code) : all; });
    for (const char of new Set(written)) {
      if (char.codePointAt(0) < 0x7f) continue;
      const to = becomes(char);
      if (to) found("note", `the glasses cannot draw ${/\p{M}|\p{C}|\p{Z}/u.test(char) ? "" : `"${char}" `}(U+${char.codePointAt(0).toString(16).toUpperCase().padStart(4, "0")}): it becomes ${to}`, at);
    }
  });
  for (const { level, words, at } of once.values()) say(level, `main.js line ${[...new Set(at)].slice(0, 6).join(", ")}${at.length > 6 ? " and more" : ""}: ${words}`);
}

// ---- All of it ------------------------------------------------------------------------------

/** What is wrong with an .rpk: [{ level, words }]. "refused": Lens does not add it. "error": it does not work as written. "note": look at it. */
export function check(zip) {
  const out = [], say = (level, words) => out.push({ level, words });
  try {
    const files = unzip(zip);
    const raw = read(files, "manifest.json", file.manifestBytes) ?? refuse("there is no manifest.json at the top of the file");
    let manifest;
    try { manifest = JSON.parse(new TextDecoder().decode(raw)); } catch (error) { refuse(`manifest.json is not JSON: ${error.message}`); }
    if (!isObject(manifest)) refuse("manifest.json has to be an object");
    const { package: id } = manifest;
    if (typeof id !== "string" || id.length < 3 || id.length > 100 || !/^[A-Za-z0-9_-]+(\.[A-Za-z0-9_-]+)+$/.test(id)) refuse('"package" has to be 3 to 100 letters, digits, _ or -, in parts with dots between them, such as local.example.hello');
    const fields = readForm(manifest);

    let name = typeof manifest.name === "string" ? manifest.name : "";
    if (name.startsWith("@string/")) {
      const key = name.slice(8);
      name = "";
      for (const language of ["en-US", "en"]) {
        const strings = name ? null : read(files, `res/strings/${language}.json`, 64 * 1024);
        try { if (strings) name = JSON.parse(strings)[key] ?? ""; } catch { /* Lens takes the package's last word then */ }
      }
    }
    if (!name) say("note", '"name" is empty: the list shows the last part of "package"');
    if (Buffer.byteLength(name) > file.nameBytes) say("note", `the name has ${Buffer.byteLength(name)} bytes, and the glasses show ${file.nameBytes}`);
    if ([...name].some((char) => becomes(char))) say("note", "the name has characters that the glasses cannot draw");
    if (manifest.version !== undefined && typeof manifest.version !== "string") say("note", '"version" has to be a text');
    if (manifest.iolocalIcon !== undefined && !limits.icons.includes(manifest.iolocalIcon)) say("note", `there is no icon ${JSON.stringify(manifest.iolocalIcon)}: the list shows "apps"`);
    for (const section of manifest.sections ?? []) if (section.icon && !limits.formIcons.includes(section.icon)) say("note", `the form has no icon "${section.icon}": the card gets a plain square`);

    const listed = (key, most) => {
      if (manifest[key] === undefined) return [];
      if (!Array.isArray(manifest[key])) { say("error", `"${key}" has to be a list`); return []; }
      if (manifest[key].length > most) say("error", `"${key}" has ${manifest[key].length} entries, and Lens reads the first ${most}`);
      return manifest[key].slice(0, most).map((one) => (typeof one === "string" ? one : say("error", `"${key}": ${JSON.stringify(one)} is not a text`))).filter(Boolean);
    };
    const hosts = [];
    for (const one of listed("networkHosts", 16)) {
      const host = plainName(one);
      if (device(one)?.home) say("error", `"networkHosts": ${one} is a home or Tailscale address. Use a field of kind "address", and the person types it`);
      else if (!host?.includes(".")) say("error", `"networkHosts": ${one} is not a plain host name. Write it without https:// and without a path, such as api.weather.gov`);
      else if (isRefused(host)) say("error", `"networkHosts": ${one} is always refused`);
      else hosts.push(host);
    }
    let homes = 0;
    for (const one of listed("homeHosts", 16)) {
      const place = device(one);
      if (place && !place.tailscale) homes += 1; else say("error", `"homeHosts": ${one} is not an address on a home network${place ? ". A Tailscale address has to be typed by the person" : ""}`);
    }
    for (const one of listed("permissions", 32)) if (!permissions.includes(one)) say("note", `"permissions": Lens has no "${one}". The app runs without it`);

    const code = read(files, "main.js", file.scriptBytes) ?? refuse("there is no main.js at the top of the file");
    let script;
    try { script = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(code); } catch { refuse("main.js is not UTF-8 text"); }
    signature(files, id);
    look(script, manifest, { hosts, any: hosts.length + homes > 0 || fields.some((field) => field.kind === "address") }, say);
  } catch (error) {
    if (!(error instanceof Refused)) throw error;
    say("refused", error.message);
  }
  return out;
}

if (process.argv[1] && fs.realpathSync(process.argv[1]) === import.meta.filename) {
  const names = process.argv.slice(2);
  if (!names.length) {
    console.error("node check.mjs <app folder or .rpk> ...");
    process.exit(2);
  }
  for (const name of names) {
    const found = check(fs.statSync(name).isDirectory() ? pack(name) : fs.readFileSync(name));
    const bad = found.filter((one) => one.level !== "note").length;
    console.log(`${name}: ${bad ? `${bad} to fix` : "nothing that Lens refuses was found"}`);
    for (const { level, words } of found) console.log(`  ${level}: ${words}`);
    if (bad) process.exitCode = 1;
  }
}
