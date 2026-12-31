/// The JavaScript every hosted app starts with: the `iolocal` calls, and the part of RayNeo's
/// `rapp` that could be told from an app built with it. It runs before the app, takes the one
/// way to Lens (`native`) out of the app's reach, and hands Lens the few functions it calls.
///
/// Nothing in `source` is what keeps an app in: every request is judged again in Swift. An app
/// that breaks these objects breaks only itself.
enum HostedPrelude {
    /// The page the worker belongs to. It hands work over and says when all of it is done: the
    /// worker takes the nought only after the work and everything that came of it.
    static let page = """
    'use strict';
    const worker = new Worker('worker.js');
    let give = null;
    worker.onmessage = (event) => { const to = give; give = null; if (to) to(event.data); };
    worker.onerror = (event) => { event.preventDefault(); };
    function lensWork(work) {
      return new Promise((resolve) => { give = resolve; worker.postMessage(work); worker.postMessage(0); });
    }
    """

    /// The worker the app runs in. What a worker has beyond the language itself (requests,
    /// sockets, storage, messages, workers of its own) is taken out before the app is read; if any
    /// of it stays, the app is not started. After that nothing but the work Lens hands over ever
    /// starts any of the app's code, so its time can be counted here.
    ///
    /// Six of the browser's own things are given back (`lent`). They only turn values into other
    /// values: none asks for anything, keeps anything, or comes back later by itself. An address
    /// made with `URL` is text by the time it leaves the worker, and is judged like any other.
    /// Not given: `crypto`, `Blob`, streams and the like, whose promises would start the app's code
    /// when Lens had asked for nothing.
    static func worker(meta: String) -> String {
        """
        'use strict';
        (() => {
          const G = globalThis, Ask = XMLHttpRequest, load = importScripts.bind(G), post = postMessage.bind(G), now = performance.now.bind(performance);
          const String = G.String, Error = G.Error;
          let away = 0, trouble = null;
          // Waits for the answer, as a call of a function would.
          const native = (kind, text, number) => {
            const from = now(), ask = new Ask();
            ask.open('POST', 'call', false);
            ask.send(kind + '\\n' + number + '\\n' + text);
            away += now() - from;
            return ask.responseText;
          };
          const tell = (error) => {
            try {
              let words = String(error).slice(0, 200);
              if (words.endsWith('.')) words = words.slice(0, -1);
              return words + (error && error.line > 0 ? ' (line ' + Number(error.line) + ')' : '');
            } catch (_) { return 'unknown error'; }
          };
          const work = { __proto__: null, start() { load('main.js'); }, check() {} };
          let from = 0;
          addEventListener('message', (event) => {
            const ask = event.data;
            if (ask === 0) return post([now() - from - away, away, trouble]);
            from = now();
            away = 0;
            trouble = null;
            try { work[ask[0]](ask[1], ask[2]); } catch (error) { trouble = tell(error); }
          });

          const keep = new Set(['Object', 'Array', 'Number', 'parseFloat', 'parseInt', 'Infinity', 'NaN', 'undefined', 'Boolean', 'String', 'Symbol', 'Date', 'Promise', 'RegExp',
            'Error', 'AggregateError', 'EvalError', 'RangeError', 'ReferenceError', 'SuppressedError', 'SyntaxError', 'TypeError', 'URIError', 'JSON', 'Math', 'Intl', 'Temporal',
            'ArrayBuffer', 'DataView', 'Uint8Array', 'Int8Array', 'Uint16Array', 'Int16Array', 'Uint32Array', 'Int32Array', 'Float16Array', 'Float32Array', 'Float64Array',
            'Uint8ClampedArray', 'BigUint64Array', 'BigInt64Array', 'Map', 'Set', 'WeakMap', 'WeakSet', 'WeakRef', 'BigInt', 'Iterator', 'Proxy', 'Reflect',
            'decodeURI', 'decodeURIComponent', 'encodeURI', 'encodeURIComponent', 'escape', 'unescape', 'globalThis', 'isFinite', 'isNaN']);
          const left = [];
          const lent = { URL: G.URL, URLSearchParams: G.URLSearchParams, TextEncoder: G.TextEncoder, TextDecoder: G.TextDecoder, atob: G.atob.bind(G), btoa: G.btoa.bind(G) };
          // `URL` can also name a thing in memory as an address (createObjectURL). Only what is known to be plain stays.
          const plain = new Set(['length', 'name', 'prototype', 'canParse', 'parse']);
          for (const name of Reflect.ownKeys(lent.URL)) if (!plain.has(name) && !Reflect.deleteProperty(lent.URL, name)) left.push('URL.' + String(name));
          for (let from = G; from && from !== Object.prototype; from = Object.getPrototypeOf(from)) {
            for (const name of Reflect.ownKeys(from)) {
              if (from === G && keep.has(name)) continue;
              if (!Reflect.deleteProperty(from, name) || Object.hasOwn(from, name)) left.push(String(name));
            }
          }
          if (left.length > 0) {
            work.start = () => { throw new Error('this iOS keeps ' + left.slice(0, 5).join(', ') + ' within its reach'); };
            return;
          }
          for (const name of Object.keys(lent)) Object.defineProperty(G, name, { value: lent[name], writable: true, configurable: true, enumerable: false });
          // Lens puts this name where a file says import(...).
          G.\(noImport) = () => Promise.reject(new Error('An app may not load code.'));
          Object.assign(work, (\(source))(native, \(meta)));
        })();
        """
    }

    /// Stands for `import(...)` in an app's file. There is no other way to keep an app from it, and
    /// what follows on an import would run when Lens had not asked for anything.
    static let noImport = "importIsNotAllowed"

    /// The script with every `import(` and `import.` put out of use, however it is spaced or
    /// commented. The same in a string is changed too; no line is added or taken away.
    static func withoutImports(_ script: String) -> String {
        let all = Array(script.unicodeScalars), word = Array("import".unicodeScalars)
        func isEnd(_ at: Int) -> Bool { ["\n", "\r", "\u{2028}", "\u{2029}"].contains(all[at]) }
        func has(_ text: String, _ at: Int) -> Bool { all[at...].starts(with: text.unicodeScalars) }
        func isName(_ scalar: Unicode.Scalar) -> Bool { scalar.isASCII ? scalar.properties.isAlphabetic || ("0"..."9").contains(scalar) || scalar == "_" || scalar == "$" : scalar.properties.isXIDContinue }
        /// The first place from `at` on that is neither space nor comment.
        func past(_ start: Int) -> Int {
            var at = start
            while at < all.count {
                if all[at].properties.isWhitespace || all[at] == "\u{FEFF}" {
                    at += 1
                } else if has("/*", at) {
                    at += 2
                    while at < all.count, !has("*/", at) { at += 1 }
                    at += 2
                } else if has("//", at) || has("<!--", at) || has("-->", at) {
                    while at < all.count, !isEnd(at) { at += 1 }
                } else { break }
            }
            return at
        }
        var out = String.UnicodeScalarView(), at = 0
        while at < all.count {
            guard all[at] == "i", all[at...].starts(with: word), at == 0 || !isName(all[at - 1]) else {
                out.append(all[at])
                at += 1
                continue
            }
            let after = past(at + word.count)
            out.append(contentsOf: after < all.count && (all[after] == "(" || all[after] == ".") ? Array(noImport.unicodeScalars) : word)
            at += word.count
        }
        return String(out)
    }

    static let source = #"""
(function (native, meta) {
  'use strict';
  const G = globalThis;
  const { stringify, parse } = JSON;
  const call = (kind, text, number) => {
    const answer = native(kind, text === undefined ? '' : String(text), number === undefined ? 0 : Number(number));
    if (answer.charAt(0) === '!') throw new Error(answer.slice(1));
    return answer;
  };

  // No code is made from text: an app runs only what is in its own file.
  const refuse = () => { throw new Error('An app may not make code from text.'); };
  for (const sort of [function () {}, async function () {}, function* () {}, async function* () {}]) {
    Object.defineProperty(Object.getPrototypeOf(sort), 'constructor', { value: refuse, writable: false, configurable: false });
  }
  for (const name of ['eval', 'Function', 'WebAssembly', 'SharedArrayBuffer', 'Atomics', 'ShadowRealm']) {
    Object.defineProperty(G, name, { value: undefined, writable: false, configurable: false });
  }

  const words = (value) => {
    if (typeof value === 'string') return value;
    if (value instanceof Error) return value.message;
    try { return stringify(value) || String(value); } catch (_) { return String(value); }
  };
  const print = (...values) => { call('log', values.map(words).join(' ').slice(0, 300)); };
  G.console = { log: print, info: print, warn: print, error: print, debug: print };

  // Timers. Lens keeps the time; a floor of 100 ms and at most 16 at once.
  const running = new Map();
  let lastTimer = 0;
  const arm = (work, ms, repeat) => {
    if (typeof work !== 'function') throw new TypeError('A timer needs a function.');
    if (running.size >= 16) throw new Error('An app may have 16 timers at once.');
    const wait = Math.min(86400000, Math.max(100, Number(ms) || 0));
    const id = ++lastTimer;
    running.set(id, { work, wait, repeat });
    call('timer', id, wait);
    return id;
  };
  const disarm = (id) => { if (running.delete(id)) call('cancel', id); };
  G.setTimeout = (work, ms) => arm(work, ms, false);
  G.setInterval = (work, ms) => arm(work, ms, true);
  G.clearTimeout = disarm;
  G.clearInterval = disarm;

  // Requests, only when the app has a host it may reach.
  const waiting = new Map();
  let lastRequest = 0;
  const reach = !meta.network ? undefined : (address, init = {}) => new Promise((resolve, reject) => {
    const body = init.body;
    if (body !== undefined && body !== null && typeof body !== 'string') throw new TypeError('A request can only carry text.');
    const headers = {};
    for (const name of Object.keys(init.headers || {})) headers[name] = String(init.headers[name]);
    const id = ++lastRequest;
    call('fetch', stringify({ id, url: String(address), method: String(init.method || 'GET').toUpperCase(), headers, body: body || undefined }));
    waiting.set(id, { resolve, reject });
  });

  // ---- iolocal --------------------------------------------------------------------------

  const handlers = {};
  const tell = (name, value) => { if (handlers[name]) handlers[name](value); };
  const canvas = (ops) => ({
    text(text, x, y, o = {}) { ops.push(['text', String(text), x, y, o.size, o.align, o.tone]); return this; },
    number(text, x, y, o = {}) { ops.push(['number', String(text), x, y, o.height, o.align, o.tone]); return this; },
    line(x0, y0, x1, y1, o = {}) { ops.push(['line', x0, y0, x1, y1, o.width, o.tone]); return this; },
    rect(x, y, w, h, o = {}) { ops.push(['rect', x, y, w, h, o.radius, o.width, o.tone]); return this; },
    arc(cx, cy, r, start, sweep, o = {}) { ops.push(['arc', cx, cy, r, start, sweep, o.width, o.tone]); return this; },
    circle(cx, cy, r, o = {}) { ops.push(['arc', cx, cy, r, 0, 360, o.width, o.tone]); return this; },
    dot(cx, cy, r, o = {}) { ops.push(['dot', cx, cy, r, o.tone]); return this; },
    icon(name, cx, cy, o = {}) { ops.push(['icon', String(name), cx, cy, o.size, o.tone]); return this; },
    bitmap(pixels, x, y, w, h, o = {}) { ops.push(['bitmap', Array.from(pixels), x, y, w, h, o.bits, o.tone]); return this; },
    clip(x, y, w, h) { ops.push(['clip', x, y, w, h]); return this; },
    unclip() { ops.push(['unclip']); return this; },
    brackets(x, y, w, h, o = {}) { ops.push(['brackets', x, y, w, h, o.tone]); return this; },
  });
  const draw = (paint) => {
    const ops = [];
    paint(canvas(ops));
    call('draw', stringify(ops));
  };
  const measure = (text, size) => Number(call('measure', text, size === undefined ? 19 : size));
  const wrap = (text, width, o = {}) =>
    parse(call('wrap', stringify({ text: String(text), width: Number(width), size: o.size || 19, lines: o.lines || 8 })));
  let filled = meta.settings;
  // What the app saves for itself. The calls and what they do are those of `rapp.storage`, as
  // RayNeo's own documents describe it; the limits are Lens's.
  const save = (...ask) => call('store', stringify(ask));
  const storage = Object.freeze({
    get: async (key) => parse(save('get', key)),
    set: async (key, value) => {
      const text = stringify(value);
      if (text === undefined) throw new TypeError('That value cannot be saved.');
      save('set', key, text);
    },
    remove: async (key) => { save('remove', key); },
    clear: async () => { save('clear'); },
    keys: async () => parse(save('keys')),
  });
  const iolocal = {
    version: 1, width: 540, height: 220, app: { id: meta.id, name: meta.name, version: meta.version },
    on(name, work) {
      if (!['turn', 'press', 'pause', 'resume', 'stop', 'settings', 'offer', 'action'].includes(name)) throw new Error('There is no event "' + name + '".');
      handlers[name] = work;
    },
    draw, measure, wrap, storage,
    // What the owner filled in on the phone. Only read: an app cannot change it.
    settings: Object.freeze({
      get: (key) => (Object.hasOwn(filled.values, key) ? filled.values[key] : null),
      all: () => ({ ...filled.values }),
      get missing() { return [...filled.missing]; },
      // Entries for a field of the manifest with "from": "app", and a line for one of its cards.
      offer(key, items) {
        if (!Array.isArray(items)) throw new TypeError('offer() needs a list.');
        call('offer', stringify({ key: String(key), items: items.map((item) => {
          if (typeof item === 'string') return { value: item };
          const { value, label, detail, group, icon } = item || {};
          return { value, label, detail, group, icon };
        }) }));
      },
      status(key, line) {
        const { text, tone } = line || {};
        call('status', stringify({ key: String(key), text: text === undefined ? '' : String(text), tone }));
      },
    }),
    close() { call('close'); },
  };
  if (reach) iolocal.fetch = reach;
  if (meta.calendar) {
    iolocal.calendar = { next: (count) => parse(call('calendar', '', count === undefined ? 3 : count)).map((e) => ({ title: e.title, start: new Date(e.start), end: new Date(e.end) })) };
  }
  if (meta.notice) {
    iolocal.notice = Object.freeze({
      at(when, text) {
        const at = Number(when);
        if (!(at > 0 && at < 1e14)) throw new TypeError('That is not a time.');
        call('notice', stringify({ at, text: String(text) }));
      },
      onConnect(text) { call('notice', stringify({ text: String(text) })); },
      cancel() { call('notice', ''); },
    });
  }
\#(HostedSense.prelude)
  G.iolocal = Object.freeze(iolocal);

  // ---- rapp -----------------------------------------------------------------------------
  // Only what could be read off an app built with RayNeo's tools. Everything else is absent,
  // so an app that needs it stops with the name of what is missing.

  const STATE = Symbol('state');
  let screen = null, stale = false;
  const refresh = () => {
    if (stale || !screen) return;
    stale = true;
    Promise.resolve().then(() => { stale = false; paintScreen(); }).catch((error) => { call('crash', words(error)); });
  };
  const state = (first) => {
    const box = { [STATE]: first, set(value) { if (box[STATE] !== value) { box[STATE] = value; refresh(); } } };
    return box;
  };
  const now = (value) => (value !== null && typeof value === 'object' && STATE in value ? value[STATE] : value);
  const px = (value, otherwise) => { const n = Number(now(value)); return value === undefined || !Number.isFinite(n) ? otherwise : n; };

  let into = null;
  const element = (kind, more) => {
    const e = { kind, styles: {}, children: [], ...more, style(styles) { Object.assign(e.styles, styles); return e; } };
    if (!into) throw new Error(kind + ' was used outside buildContent().');
    into.push(e);
    return e;
  };
  const Column = (options, content) => {
    const e = element('Column', { options: options || {} });
    if (typeof content === 'function') {
      const outer = into;
      into = e.children;
      try { content(); } finally { into = outer; }
    }
    return e;
  };
  const Text = (options) => element('Text', { options: typeof options === 'object' && options !== null && !(STATE in options) ? options : { str: options } });
  const Space = (size) => element('Space', { size });
  const withUIConfigure = (component, args, configure) => {
    if (typeof component !== 'function') throw new Error('This app uses a part of rapp that Lens does not have.');
    const e = component(...args);
    if (typeof configure === 'function') configure(e);
    return e;
  };

  // A colour's lightness decides which of the four tones it becomes.
  const tone = (colour) => {
    const c = now(colour);
    if (typeof c !== 'number') return 'text';
    const light = (0.299 * (c >> 16 & 255) + 0.587 * (c >> 8 & 255) + 0.114 * (c & 255)) / 255;
    return light > 0.8 ? 'peak' : light > 0.45 ? 'text' : light > 0.2 ? 'quiet' : 'trace';
  };
  const lineHeight = (size) => size * 1.25;
  // Puts an element at (x, y) no wider than `room`; returns how tall it is.
  const place = (c, e, x, y, room) => {
    if (e.kind === 'Space') return px(e.size, 0);
    const s = e.styles, pad = px(s.padding, 0), width = Math.min(room, px(s.width, room));
    let used = pad;
    if (e.kind === 'Column') {
      for (const child of e.children) used += place(c, child, x + pad, y + used, width - 2 * pad);
    } else {
      const wanted = px(s.fontSize, 18), size = [16, 19, 22].reduce((a, b) => (Math.abs(b - wanted) < Math.abs(a - wanted) ? b : a));
      const fits = s.height === undefined ? 8 : Math.max(1, Math.floor((px(s.height, 0) - 2 * pad) / lineHeight(size)));
      const text = String(now(e.options.str) ?? '');
      const lines = text === '' ? [] : wrap(text, width - 2 * pad, { size, lines: Math.min(fits, px(e.options.maxLines, 8)) });
      for (const line of lines) {
        if (line !== '') c.text(line, x + pad, y + used + lineHeight(size) / 2, { size, tone: tone(s.textColor) });
        used += lineHeight(size);
      }
    }
    return px(s.height, used + pad);
  };
  const paintScreen = () => {
    if (screen) draw((c) => { let y = 0; for (const e of screen.root) y += place(c, e, 0, y, 540); });
  };

  class InputEvent {}
  class KeyEvent extends InputEvent {
    constructor(code, key) { super(); this.code = code; this.key = key; this.repeat = false; }
  }
  class UIScene {
    onCreate() {}
    onResize(_size) {}
    onInputEvent(_event) {}
    buildContent() {}
  }
  const appContext = {
    runScene(Scene) {
      const scene = new Scene();
      scene.onCreate();
      scene.onResize({ width: 540, height: 220 });
      const root = [];
      into = root;
      try { scene.buildContent(); } finally { into = null; }
      screen = { scene, root };
      paintScreen();
    },
  };
  const key = (code, name) => { if (screen) screen.scene.onInputEvent(new KeyEvent(code, name)); };
  const rapp = {
    appContext, UIScene, InputEvent, KeyEvent, Column, Text, Space, state, storage, withUIConfigure,
    timers: { setInterval: G.setInterval, clearInterval: G.clearInterval },
    reportCrash(error) { call('crash', words(error)); },
  };
  if (reach) rapp.fetch = reach;
  // What an app looks for here and does not find is told to Lens, to name it if the app fails.
  G.rapp = new Proxy(rapp, { get(from, name) {
    if (!(name in from) && typeof name === 'string') call('missing', name.slice(0, 40));
    return from[name];
  } });
  G.__appRuntimeMeta = { argv: [] };

  // ---- What Lens calls ------------------------------------------------------------------

  return {
    sense(_, text) { sensed(text); },
    turn(steps) {
      tell('turn', steps);
      for (let i = 0; i < Math.min(10, Math.abs(steps)); i++) steps > 0 ? key(22, 'ArrowRight') : key(21, 'ArrowLeft');
    },
    press() { tell('press'); key(23, 'Enter'); },
    pause() { tell('pause'); },
    resume() { tell('resume'); },
    stop() { tell('stop'); },
    // Something the form on the phone asks for; the app may take its time over it.
    errand(_, text) {
      const { what, key } = parse(text);
      const done = (went, value) => { call('done', value === undefined || value === null ? '' : words(value).slice(0, 500), went ? 1 : 0); };
      if (!handlers[what]) return done(false, 'The app has nothing that does this.');
      Promise.resolve().then(() => handlers[what](key)).then((value) => done(true, value), (error) => done(false, error));
    },
    settings(_, text) { filled = parse(text); tell('settings', iolocal.settings.all()); },
    fire(id) {
      const timer = running.get(id);
      if (!timer) return;
      if (timer.repeat) call('timer', id, timer.wait); else running.delete(id);
      timer.work();
    },
    settle(id, text) {
      const request = waiting.get(id);
      if (!request) return;
      waiting.delete(id);
      const answer = parse(text);
      if (answer.error !== undefined) return request.reject(new Error(answer.error));
      request.resolve({
        ok: answer.status >= 200 && answer.status < 300, status: answer.status,
        headers: { get: (name) => answer.headers[String(name).toLowerCase()] ?? null },
        text: async () => answer.body, json: async () => parse(answer.body),
      });
    },
  };
})
"""#
}
