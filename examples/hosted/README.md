# Apps for the glasses

A hosted app is a script that runs on the iPhone, inside Lens. The glasses draw what it sends, and send back the crown and the presses. Nothing of the app is stored on the glasses, and it needs Lens to be connected.

Read this if you want to write a small app for glasses that run io-local. The next step is [Make one and run it](#make-one-and-run-it).

The sample apps run in the tests. I have not yet used them for long on real glasses. See [What is not proven](#what-is-not-proven).

| Folder | What it shows |
|---|---|
| `stopwatch/` | Crown and press, a timer, drawing only when something changes |
| `next-events/` | The next three calendar entries, handed over by Lens |
| `rapp-counter/` | A file in the form RayNeo's tools give an app, using the few parts of `rapp` that Lens has. It remembers its number |
| `egg-timer/` | A notice that comes after the app was closed |
| `where-am-i/` | The position, the speed, the direction you face, and words said near you |
| `asteroids/` | An API on the internet: a key from a `secret` field, a query, a list, an error and an empty answer |
| `home-control/` | A small Home Assistant client: a form in cards, lists that the app fills, folders, a device on the home network or over Tailscale, a saved choice |

## Make one and run it

1. Make a folder in `examples/hosted/`, such as `hello/`.
2. Put this in `manifest.json`:

   ```json
   { "package": "local.example.hello", "version": "1.0.0", "name": "Hello", "iolocalIcon": "day" }
   ```

3. Put this in `main.js`:

   ```js
   let n = 0;
   const draw = () => iolocal.draw((c) => c.text(`Count ${n}`, 270, 110, { size: 22, align: 'center' }));
   iolocal.on('turn', (steps) => { n += steps; draw(); });
   draw();
   ```

4. Check it. This says what Lens would refuse. See [The checker](#the-checker).

   ```bash
   node examples/hosted/check.mjs examples/hosted/hello
   ```

5. Pack it. This writes an `.rpk` for each folder to `build/hosted/`.

   ```bash
   node examples/hosted/pack.mjs
   ```

6. Get the `.rpk` into Lens. With a relay, open Glasses, Apps in Lens and press "Look on my computer". Without one, send the file to your iPhone and press "Choose a file on this phone", or open the file from Files or the share sheet.
7. If Lens shows switches for the app, such as "Reach api.weather.gov", switch on what you want to allow.
8. On the glasses open Apps in the menu.

An app that wants more says so in its manifest:

```json
"permissions": ["iolocal.calendar"], "networkHosts": ["api.weather.gov"]
```

What you allow in Lens belongs to that one file. After you change an app and add it again, allow its addresses, the calendar, its notices and the switches of [Location, heading, words and movement](#location-heading-words-and-movement) again. Type its secrets again too, unless the same key signed both files.

## `iolocal`

The screen is 540 by 220, from the top left. Every `draw` replaces the whole screen.

| Call | What it does |
|---|---|
| `draw((c) => ...)` | Draws one screen with the commands below. Throws, in words, when it is over a limit |
| `on(event, work)` | `turn` (steps, below zero for up), `press`, `pause`, `resume`, `stop`, `settings` (all values, after a change), `offer` and `action` (the form on the phone asks, see [Lists and buttons](#lists-and-buttons)) |
| `measure(text, size)` | Width in pixels, close to what the glasses draw |
| `wrap(text, width, { size, lines })` | The text as lines that fit |
| `calendar.next(count)` | `[{ title, start, end }]`, timed entries through tomorrow, from the calendars chosen in Lens. There only when allowed in Lens |
| `fetch(url, { method, headers, body })` | `ok`, `status`, `headers.get()`, `text()`, `json()`. There only when an address is allowed in Lens |
| `settings.get(key)`, `settings.all()`, `settings.missing` | What the owner filled in on the phone. `null` when empty. `missing` has the labels of needed fields that are empty. Read only |
| `settings.offer(key, items)`, `settings.status(section, { text, tone })` | Fills a list in the form, and writes a line on a card of it. See [Lists and buttons](#lists-and-buttons) |
| `notice.at(when, text)`, `notice.onConnect(text)`, `notice.cancel()` | One notice for when the app is closed. There only when allowed in Lens. See [A notice](#a-notice) |
| `location`, `heading`, `listen`, `motion` | Where the wearer is, which way they face, what is said near them and how the head moves. Each only when allowed in Lens. See [Location, heading, words and movement](#location-heading-words-and-movement) |
| `storage.get(key)`, `set(key, value)`, `remove(key)`, `clear()`, `keys()` | What the app saves for itself. Each gives a promise |
| `close()` | Ends the app |
| `version`, `width`, `height`, `app` | 1, 540, 220, and the app's `id`, `name` and `version` |

Outside `iolocal` there is little more. See [Everything an app has](#everything-an-app-has).

| Command | Options |
|---|---|
| `text(text, x, y)`: `y` is the middle of the line | `size` 16, 19 or 22; `align` left, center, right; `tone` |
| `number(text, x, y)`: digits `: . -`, `y` is the top | `height` 16 to 120, `align`, `tone` |
| `line(x0, y0, x1, y1)`, `rect(x, y, w, h)`, `circle(cx, cy, r)` | `width` 2 to 6, `tone`; `radius` for `rect` |
| `arc(cx, cy, r, start, sweep)`: degrees clockwise from the right | `width`, `tone` |
| `dot(cx, cy, r)`: `r` 1 to 12 | `tone` |
| `icon(name, cx, cy)` | `size` 16 to 96, `tone` |
| `bitmap(pixels, x, y, w, h)`: at most 64 by 64 | `bits` 1 or 2, `tone` |
| `clip(x, y, w, h)`, `unclip()`, `brackets(x, y, w, h)` | `tone` for `brackets` |

Tones: `trace`, `quiet`, `text`, `peak`. The display is one colour, and black is clear.
Icons: `apps dashboard todos live agents day navigation reader settings brightness focus look-around tap wake hold quiet parallax debug about roll-back motion left right`.

### Letters and sizes

Text has three sizes: 16, 19 and 22. Any other size becomes the nearest of them. `measure` and `wrap` do the same. For larger digits use `number`.

The glasses draw only these characters:

- The letters, digits and signs of an English keyboard.
- `¡` to `ÿ`: the letters of Western Europe, and signs such as `°`, `·`, `£`, `±`, `×`, `«` and `»`. Also `€`.
- `Ā ā Ă ă Đ đ Ē ē Ě ě Ĩ ĩ Ī ī Ń ń Ň ň Ō ō Ŏ ŏ Œ œ Ũ ũ Ū ū Ŭ ŭ`.

The other letters from `Ā` to `ſ`, such as `č`, `ę`, `ł`, `ő`, `ş`, `š` and `ž`, are not in the font of the glasses. Lens sends them, and the glasses draw an empty box. Write the plain letter in their place.

Lens changes some characters before it sends the text:

| In your text | On the glasses |
|---|---|
| Curly quotation marks | `'` and `"` |
| Long dashes, the minus sign `−` and the bullet `•` | `-` |
| `…` | `...` |
| A line break or a tab | A space |
| Everything else: arrows, `›`, `↻`, `✓`, `★`, emoji, Greek, Cyrillic, Hebrew, Arabic, Chinese | Nothing. It is left out, with no error |

- For an arrow use `>` or `<`, the icons `left` and `right`, or lines.
- An accent has to be one character with its letter. Use `text.normalize('NFC')` on text from elsewhere.
- A text over 160 bytes is cut there, with no error. Use `wrap` first.

## Everything an app has

`main.js` runs as one plain script in a worker. It is not a module and not a web page. An app has the JavaScript language and what is in this table. Lens takes everything else away before the app starts.

| Name | What it is |
|---|---|
| `iolocal` | The calls above |
| `rapp` | A small part of RayNeo's library. See [`rapp`](#rapp) |
| `setTimeout`, `setInterval`, `clearTimeout`, `clearInterval` | Timers. They take a function, not a text, and no more arguments than the time |
| `console` | `log`, `info`, `warn`, `error` and `debug`. All do the same: one line of at most 300 bytes in Lens's log. Lens drops what is over 20 lines a minute |
| `URL`, `URLSearchParams` | Addresses and queries. `URL.createObjectURL` is not there |
| `TextEncoder`, `TextDecoder` | Text to bytes and back |
| `atob`, `btoa` | Base64. `btoa` takes only characters up to `ÿ`, as in a browser |
| `encodeURIComponent`, `decodeURIComponent`, `encodeURI`, `decodeURI`, `escape`, `unescape` | As in a browser |
| `Object`, `Array`, `String`, `Number`, `Boolean`, `Symbol`, `BigInt`, `Math`, `JSON`, `Date`, `RegExp`, `Intl`, `Promise`, `Proxy`, `Reflect`, `Map`, `Set`, `WeakMap`, `WeakSet`, `WeakRef`, `ArrayBuffer`, `DataView`, the typed arrays, the errors, `parseInt`, `parseFloat`, `isNaN`, `isFinite`, `globalThis` | The language. `async`, `await` in a function, classes and generators work |

`Iterator`, `Temporal`, `Float16Array` and other new parts of the language are there only if the iOS on the phone has them.

An address made with `URL` is judged like one that you type. `iolocal.fetch(url)` takes both.

```js
const url = new URL('https://api.example.com/search');
url.searchParams.set('q', 'coffee & tea');
const answer = await iolocal.fetch(url, { headers: { Authorization: 'Basic ' + btoa('name:password') } });
```

These are not there:

| Name | Why, and what to use |
|---|---|
| `fetch`, `Headers`, `Request`, `Response`, `XMLHttpRequest`, `WebSocket`, `EventSource` | They go to the network past Lens. Use `iolocal.fetch`. Its `headers` is a plain object, and its `body` is text |
| `AbortController`, `FormData` | `iolocal.fetch` cannot use them |
| `localStorage`, `indexedDB`, `caches` | They keep data. Use `iolocal.storage` |
| `document`, `window`, `navigator`, `location`, `self`, `requestAnimationFrame` | There is no page. Use `iolocal.draw`, `globalThis` and `setInterval` |
| `Worker`, `importScripts`, `postMessage`, `MessageChannel`, `BroadcastChannel`, `addEventListener` | They load code, or run it when Lens cannot count its time |
| `crypto`, `Blob`, `FileReader`, `ReadableStream` | Their promises come back by themselves, so Lens cannot count the time of the code that follows |
| `structuredClone`, `queueMicrotask`, `performance` | The language does it: `JSON.parse(JSON.stringify(value))`, `Promise.resolve().then(work)`, `Date.now()` |
| `eval`, `Function`, `import`, `WebAssembly`, `SharedArrayBuffer`, `Atomics` | An app runs only the code in its own `main.js` |
| `require`, `module`, `process`, `Buffer` | They belong to Node. Put all code in `main.js` |

`Math.random()` is there, but it is not good enough for keys and passwords.

### Errors

- An error that nobody catches ends the app. The glasses show "The app failed" with the message, and the page of the app in Lens shows it too. This is so while the app starts, in the work of an event and in a timer.
- A `draw` that is over a limit throws such an error. So does a call that is not there or not allowed.
- In a promise or an `async` function it is different. Nobody hears of an error there that you do not catch: the app goes on with the old screen, and Lens says nothing. Put `try` and `catch` in every `async` function, and show the message. `asteroids/` does so.
- `iolocal.fetch` fails when Lens refuses the request, when it is over a limit, or when no answer comes. An answer such as 404 is not an error: look at `ok` and `status`.

### Which build has what

The number is that of the Lens build in TestFlight. "Next build" is in the code and not in a build that was released.

| Feature | First build |
|---|---|
| `draw`, `measure`, `wrap`, `on` with `turn`, `press`, `pause`, `resume`, `stop`, `close`, timers, `console`, `rapp` | 202612301035 |
| `fetch`, `networkHosts`, `calendar`, `storage` | 202612301035 |
| `settings` with the kinds `text`, `secret`, `number`, `switch`, `choice` and `address`; `homeHosts` | 202612301035 |
| `notice` | 202612301754 |
| The kinds `pick`, `groups` and `action`, `"from": "app"`, `"style": "segments"`, `sections`, `subtitle`, `settings.offer`, `settings.status` | 202612301754 |
| An address over Tailscale | 202612301754 |
| `location`, `heading`, `listen`, `motion`, and the events `nod` and `glance` | Next build |
| `URL`, `URLSearchParams`, `TextEncoder`, `TextDecoder`, `atob`, `btoa` | Next build |

To run in an older build as well, look first: `if (iolocal.notice)`, `typeof URL === 'function'`.

## A form on the phone

An app can ask for things that are hard to enter on glasses: a name, an address, an access token. List them in the manifest. Lens draws the form itself, under Glasses, Apps, "Set up".

```json
"settings": [
  { "key": "address", "label": "Home Assistant address", "kind": "address", "required": true },
  { "key": "token", "label": "Access token", "kind": "secret", "required": true, "help": "From your profile, under Security." },
  { "key": "every", "label": "Read again after, in seconds", "kind": "number", "min": 5, "max": 120, "step": 5, "default": 15 },
  { "key": "look", "label": "Look", "kind": "choice", "options": [{ "value": "list", "label": "List" }, { "value": "one", "label": "One at a time" }], "default": "list" }
]
```

| `kind` | The app gets | Also |
|---|---|---|
| `text` | Text, one line, at most 1,000 characters | |
| `secret` | Text, at most 4,000 characters | No `default` |
| `number` | A number | `min`, `max`, `step` |
| `switch` | `true` or `false` | |
| `choice` | The `value` of the option | `options`, 2 to 20 |
| `address` | `http://192.168.1.20:8123`, never with a `/` at the end | A device on the home network, or one of your own over Tailscale. See [Your own devices](#your-own-devices) |
| `pick` | A list of values, in the order the person put them in | `options`, or `"from": "app"`; `max`, 1 to 100 (100 if left out); `"inline": true` shows it in the form itself |
| `groups` | A list of `{ name, items }`: folders with a name that the person types | `options`, or `"from": "app"`. At most 12 folders, 40 characters for a name, 50 items in a folder and 200 in all |
| `action` | Nothing. It is a button | The app does the work, see below |

Every field needs `key`, `label` and `kind`. `help`, `required` and `default` may be left out. A key is a small letter and up to 31 letters, digits or `_`. A label has at most 60 characters, a help text 300, and a form 24 fields. If something is wrong or misspelt, Lens does not add the app and says why.

- An option is a text, or `{ "value", "label" }`.
- A `choice` with two to four options can have `"style": "segments"`. Then all options stand beside each other.
- `pick`, `groups` and every field with `"from": "app"` have no `default`. An `action` has no `default` and no `required`.
- An empty `pick` or `groups` gives an empty list, and a `switch` gives `false`.

### Cards

`sections` puts the fields on cards. Without it the form is one list.

```json
"subtitle": "Choose what appears on your glasses",
"sections": [
  { "key": "server", "title": "Home Assistant", "icon": "home", "fields": ["address", "token"] },
  { "key": "look", "title": "Glasses layout", "icon": "glasses", "fields": ["look", "every"] }
]
```

A form has at most 8 cards, and a field is on one card only. A title and the `subtitle` have at most 60 characters. An icon is one of these names:

`home lock shield key light switch plug power thermometer fan blinds door window camera speaker tv music sensor motion water battery car scene script person calendar bell cloud sun moon link wifi server layers folder list glasses gear star heart map clock chart tag info`

Any other name gives a plain square. An app cannot bring its own icon for the form.

### Lists and buttons

A `choice`, `pick` or `groups` with `"from": "app"` has no options in the manifest. Lens asks the app for them.

```json
{ "key": "shown", "label": "Devices", "kind": "pick", "from": "app", "max": 40 },
{ "key": "alarm", "label": "Alarm", "kind": "choice", "from": "app", "list": "shown", "group": "Alarms" },
{ "key": "test", "label": "Test connection", "kind": "action" }
```

```js
iolocal.on('offer', async (key) => {
  iolocal.settings.offer('shown', [
    { value: 'light.kitchen', label: 'Kitchen', detail: 'Ground floor', group: 'Lights', icon: 'light' },
  ]);
  return '1 device';
});
iolocal.on('action', async (key) => 'It answers');
```

`list` names another field whose list this one uses too. `group` shows only one group of it.

- `offer` and `action` get the key of the field. The work may take time: return a promise. The text it gives is shown in the form, one line of at most 240 characters. If it fails, the message of the error is shown.
- Lens starts the app for this on the phone, and the glasses need not be connected. It draws nothing then. It has 40 seconds.
- `settings.offer(key, items)`: at most 400 items and 64 KB for a list, and 20 calls a minute. An item is a text or `{ value, label, detail, group, icon }`. A value is one line of at most 128 bytes, and each value is there once. A label has at most 60 characters, a detail 80, and a group 40. The icons are those above. The list stays on the phone until the app offers another.
- `settings.status(section, { text, tone })` writes a line on a card, at most 40 characters. `tone` is `ok`, `warn` or `off`. An empty text takes it away. 60 calls a minute. It is not kept.
- Neither may hold one of the app's secrets.
- If a needed field is empty or an address is switched off, the form says what to do first.

What was chosen from a list of the app is in a file for that app alone. It stays on this iPhone and is in no backup.

### Empty fields and secrets

An app starts even when a needed field is empty. Look at `iolocal.settings.missing` and say so on the glasses.

**Never put a key or a token in a package that you give to others.** An `.rpk` is a plain ZIP file, and anybody can read it. Use a `secret` field, so that each person types their own.

## Saved data

`iolocal.storage` keeps values between runs. A value is anything that JSON can hold.

```js
const last = await iolocal.storage.get('last'); // null the first time
await iolocal.storage.set('last', 'light.kitchen');
```

- 1 MB for each app, 64 KB for a value, 256 keys, 128 characters for a key, 60 changes a minute. Over a limit the promise fails and says which.
- A change is written at once if the last write was a while ago, else within 2 to 20 seconds, and when the app leaves the display. The file is always whole. If iOS ends Lens before a later change is written, the one before it is there.
- It stays on this iPhone, in a file for that app alone, and is in no backup. It goes with the app. "Clear saved data" in Lens empties it.
- When you replace an app by another file with the same package name, the saved data stays.
- It is not for secrets. They belong in a `secret` field, which Lens keeps in the keychain. Lens refuses a value with one of the app's secrets in it, but only if it is there as it was typed.

## A notice

An app can leave one notice with Lens for the time when it is closed. It asks for this with `"permissions": ["iolocal.notice"]`, and you switch on "Show a notice when it is closed".

```js
if (iolocal.notice) iolocal.notice.at(Date.now() + 6 * 60000, 'The egg is ready');
```

- `at(when, text)` takes a time in milliseconds, at most seven days ahead. `onConnect(text)` shows the text when the glasses come back after five minutes or more. `cancel()` takes the notice back.
- An app has one notice. The next one takes its place. The text has at most 80 bytes, and Lens puts the name of the app before it.
- At most 6 an hour are shown, for all apps together. What is over that is dropped.
- If the glasses are away at that time, the notice is shown when they are back, up to one hour late.
- No code of the app runs for it.

## Location, heading, words and movement

Name each one in `permissions`. Each has its own switch in Lens. The switch is off at first, and off again when you replace the app.

| Permission | The app gets |
|---|---|
| `iolocal.location` | The exact position, speed and course |
| `iolocal.location.coarse` | The position to about 1 km, with no speed or course |
| `iolocal.heading` | The direction that the wearer faces |
| `iolocal.listen` | Words said near the wearer, as text |
| `iolocal.motion` | A nod, a look up, and raw samples of how the head moves |

If you name both location permissions, the app gets the exact position. `where-am-i/` shows location, heading and words.

For all of them:

- If the switch is off, the call fails with words that you can show: "Location is off for this app. Switch it on in Lens." `get()` rejects. `on()` and the `start()` calls throw.
- If a problem comes later, the event has `problem`, with words that you can show.
- The app gets data only while it is on the display. Lens stops all of it when the app leaves the display. When the app comes back, everything but listening starts again.
- Lens does not write positions, headings, words or movements to its log.

### Location and heading

```js
const fix = await iolocal.location.get();
// { latitude, longitude, accuracy, speed, course, time, coarse }
iolocal.on('location', (fix) => { if (fix.problem) show(fix.problem); });
iolocal.on('heading', (h) => { /* h.degrees, h.calibrated, h.trueNorth */ });
```

- `accuracy` is in metres and `speed` in metres a second. `speed` and `course` are `null` when the phone does not know them. `time` is a `Date`.
- Location comes at most once a second. Lens does not give a position older than 10 seconds. `get()` waits 15 seconds at most.
- iOS starts the location only while Lens is open on the phone, or during a route. If it cannot start, the app gets words that say so.
- Heading comes at most 5 times a second. The compass of the glasses gives a new value about once a second. `iolocal.heading.get()` gives one value.
- If the compass is not set up, `calibrated` is `false` and the value is the direction in which the phone moves. Then there is no heading while the wearer stands still.

### Words

```js
iolocal.on('press', () => {
  try { iolocal.listen.start(); } catch (error) { show(error.message); }
});
iolocal.on('listen', ({ text, final, problem }) => show(problem || text));
```

- `listen.start()` works only in a `press` handler, once for each press. A timer or another event cannot start it.
- Lens uses only the microphone of the glasses. The app gets text and never sound. Lens shows three bars at the top right while the microphone is open.
- Listening ends after a pause, after 8 seconds without speech, or after 30 seconds. `listen.stop()` ends it sooner. The last event has `final: true`.
- Listening does not start while listening is paused in Lens.
- The app gets the words of everybody who speaks near the wearer. Tell your users. Lens does not save the words.
- While its switch is on, an app that asks for `iolocal.listen` can use 92 drawing commands and a cost of 875 for each screen. Lens keeps the rest for the bars.

### Movement

```js
iolocal.on('nod', ({ problem }) => show(problem || 'Yes'));
iolocal.on('glance', ({ problem }) => show(problem || 'You looked up'));
iolocal.on('motion', ({ problem, rate, time, samples }) => { /* five samples at a time */ });
iolocal.motion.start(25); // 10, 25 or 50 samples a second
iolocal.motion.stop();
```

- The app is told only of what it asks for: nods, looks up, raw samples, or more than one of them.
- Walking can look like a nod. Do not use a nod for something that cannot be undone. If a banner is on the display, the nod answers the banner.
- A sample is `[ax, ay, az, gx, gy, gz]`: acceleration in g and turning in degrees a second, for the axes right, ahead and up. At rest `az` is about 1.
- The signs, with the glasses on your head:

  | Value | Positive when |
  |---|---|
  | `gx` | You turn your head up (chin up) |
  | `gy` | You tilt your head to the right (right ear down) |
  | `gz` | You turn your head to the left |
  | `ay` | You look up and hold still. It is about the sine of the angle: 0 level, 0.5 at 30 degrees up, negative when you look down |
  | `ax` | You hold your head tilted to the left. It is negative when tilted to the right |

- On the display `x` grows to the right and `y` grows down. So a mark that follows the head moves by `-gz` in `x` and by `-gx` in `y`. Many apps get this the wrong way round at first.
- The angle up or down, in degrees, from a head that is still: `Math.atan2(ay, Math.hypot(ax, az)) * 180 / Math.PI`. The tilt to the right: `Math.atan2(-ax, az) * 180 / Math.PI`. While the head moves fast these are not exact. Add up `gx` over time for the fast part.
- `time` is in milliseconds on the clock of the glasses, at the last sample. Samples can be missing. Then `time` goes up by more than five samples take.
- Raw samples use more battery. Stop them when you do not need them.
- A shake turns the display off, and the app gets no event for it.
- Older firmware on the glasses cannot do this. Then `problem` says to update the glasses.

## Limits

The numbers are also in `limits.json`, for tools. A test compares that file with the code of Lens and of the glasses.

The system keeps the long press (home) and the shake (sleep). An app never hears of them. The temple tap is a press, and two quick presses are two presses.

### Time

Lens hands the app one piece of work at a time: the start of `main.js`, an event, a timer, or the answer to a request. What follows on it in promises belongs to the same piece.

| What | Limit |
|---|---|
| Work in one piece | 0.5 seconds |
| Work while `main.js` starts | 1 second |
| Work in any 30 seconds, all together | 2 seconds |
| Time that Lens works for the app in any 30 seconds (`draw`, `measure`, `wrap`, `storage` and the other calls) | 8 seconds |
| A piece that does not come to an end | Lens stops the app after about 3 seconds |

- Over any of these the app ends.
- The time that a request is under way does not count.
- The iPhone runs the script without a compiler, so it is much slower than Node or a browser on a computer. Test long loops on the phone.
- iOS ends an app that takes too much memory. Lens cannot measure it.
- Off the display an app stands still. After ten minutes there, or when the link to the glasses ends, the app ends.

### Timers

- At most 16 at once. One more throws an error. A `setTimeout` that has run no longer counts.
- The shortest time is 100 ms. A shorter one becomes 100 ms. The longest is 24 hours.
- They stand still while the app is off the display. When it is back, each one waits its whole time again.

### Requests

| What | Limit |
|---|---|
| At once | 4. One more fails with "too many requests at once" |
| The body that you send | 256 KB, and only text |
| The answer | 1 MB. It is read as UTF-8 text. There is no way to get bytes |
| Time on the internet | 20 seconds with no data, 30 seconds in all |
| Time for a device at home or over Tailscale | 8 seconds to connect, 20 seconds with no data, 30 seconds in all |
| The address | 4,096 bytes |
| Headers | 32. Lens sets `Host`, `Content-Length`, `Accept-Encoding` and those of the connection itself |
| Methods | `GET`, `POST`, `PUT`, `PATCH`, `DELETE`, `HEAD` |
| Redirects by a device | 5 |

Lens keeps no cookies and no cache. A request over a limit fails, and the app goes on if you catch the error.

### Screens

| What | Limit |
|---|---|
| Commands | 96 |
| Cost | 900, see below |
| Size | 2,048 bytes. A text takes 7 bytes and its letters, a line 10, a box 11, an arc 12, a 64 by 64 picture 521 with one bit and 1,033 with two |
| One text | 160 bytes. What is over is cut |
| `number` | 12 characters |
| `bitmap` | 64 by 64 |
| Positions | -1,024 to 1,024. The screen is 540 by 220 |
| `arc` and `circle` | A radius of 1 to 400, angles of -360 to 360 |
| `wrap` | 20 lines (8 if you do not say), and the first 2,000 characters |
| `measure` | The first 1,000 characters |

| Command | Cost |
|---|---|
| `text` | 3, and 1 for each character |
| `number` | 37 for each character |
| `line`, `dot` | 8 |
| `rect`, `arc`, `circle` | 14 |
| `icon` | 92 |
| `brackets` | 100 |
| `bitmap` | 1, and 2 for each run of lit pixels in a row |
| `clip`, `unclip` | 1 |

- A `draw` over a limit draws nothing and throws an error. See [Errors](#errors).
- The glasses take at most 10 screens a second. To save power they take 2 a second while the wearer walks, while one of the two batteries is below 20%, or when Motion is off in their settings.
- You can call `draw` more often than that. Only the newest screen is sent. The same screen again is not sent at all.
- An app that has nothing new to show need not draw. Lens tells the glasses that it is still there.

### Files

| What | Limit |
|---|---|
| The `.rpk` | 4 MB, and 8 MB unpacked |
| `main.js` | 2 MB |
| `manifest.json` | 16 KB |
| Files in it | 256, with names of at most 200 bytes |
| `package` | 3 to 100 letters, digits, `_` or `-`, in parts with dots between them |
| `name` | 24 bytes. The rest is cut |
| `networkHosts`, `homeHosts` | 16 each |
| Apps in Lens | 8 |

The limits of the form, of saved data and of notices are in their own parts.

## What an app may reach

- No network, unless the address is named and it is switched on in Lens, for each app and each address. Every redirect is checked in the same way.
- On the internet: hosts in `networkHosts`, only with `https` on the usual port, to that exact host.
- On the home network and over Tailscale: see the next part.
- Always refused, whatever was switched on: `.cn` and other endings run from China (also `.hk` and `.mo`), RayNeo, TCL and FFalcon names, and the large Chinese clouds. The list is in `ios/Lens/Link/HostedNet.swift`. Lens judges names. It cannot tell that an approved host sends data on, or that its machine stands in China.
- Every request is in Lens's log by host only. What an app prints is in that log too, until the app has a secret or one of the switches for location, heading, words and movement is on. Then it is shown only on the app's page in Lens.
- The script runs in WebKit, in a worker of a web view that is not shown. That is another process than Lens. Lens stops an app by letting the web view go.
- Never sound, contacts, photos or files. Location, heading, words and movement need a permission, see [Location, heading, words and movement](#location-heading-words-and-movement). No `eval`, `Function`, `import` or WebAssembly.

### Your own devices

`http`, and other ports, are possible only here. Lens needs the exact address: scheme, host and port. The owner types it in an `address` field. An address on the home network can also be in the manifest, as `"homeHosts": ["http://192.168.1.20:8123"]`. Then the owner switches on "Talk to http://192.168.1.20:8123", in the form or on the page of the app. It is off at first, and off again after the address changes. Each app has its own switches.

If the person leaves out the scheme, Lens takes `http`.

On the home network:

- Lens looks the name up, takes only addresses of a home network, and connects to exactly the one it checked. These are 10.x, 172.16 to 172.31, 192.168.x, and `fc00::/7` and `fe80::/10` for IPv6. A name such as `hub.local` that leads to the internet is refused.
- It does not work over the mobile network.

Over Tailscale:

- These are the numbers 100.64.0.0 to 100.127.255.255, `fd7a:115c:a1e0::/48` for IPv6, and names that end in `.ts.net`.
- Only the person can name one, by typing it in an `address` field. A manifest cannot: not in `homeHosts`, not in `networkHosts`, and not as the `default` of a field.
- Lens reaches it only through the VPN of the phone. If Tailscale is off, the app gets the error "Tailscale is off on this iPhone", and nothing is sent.
- A `.ts.net` name that leads anywhere else is refused. A name of the home network that leads to a Tailscale address is refused too.

For both:

- A name in `networkHosts` that leads into a home network or to Tailscale is refused.
- A redirect from the internet to one of these addresses is always refused, and so is a redirect between the home network and Tailscale. From one of them to the internet it works only to a host in `networkHosts` that is switched on. A token is not passed on to another address.
- The list of refused names counts here too.
- With `https`, a certificate the phone knows is accepted. If the device made its own, Lens shows its fingerprint, and the owner can accept that one certificate.
- An answer has at most 1 MB.
- An address on the internet, such as Home Assistant's own cloud address, does not fit an `address` field. Name its host in `networkHosts`.

### What an app can do with a secret

It gets the secret as text, because it has to send it. So it can:

- show it on your own glasses, and on its page in Lens
- send it to any address that you switched on for it, and whoever runs that address then has it

It cannot send it anywhere else, and Lens does not write it to its log. An app could hide a secret in its saved data by changing its form. That stays on the phone too.

With `http` nothing is encrypted, so others on the same network can read a token. An address such as 192.168.1.20 can be another device in another network. If you open the app there, that device gets the token. `https` prevents both. For Home Assistant, use a token of a user who may do only what the app needs.

## Signatures

None is needed. If `META-INF/rpk-signature.json` is there, it must fit the files, and Lens shows the key's number. It does not say whose key that is.

## `rapp`

Lens has these 11 of the 166 exports: `appContext` (`runScene`), `UIScene` (`onCreate`, `onResize`, `onInputEvent`, `buildContent`), `Column`, `Text`, `Space`, `state`, `InputEvent`, `KeyEvent`, `timers` (`setInterval`, `clearInterval`), `storage` (the same as `iolocal.storage`) and `fetch` (when an address is allowed). Also there are `withUIConfigure` and `reportCrash`, which built apps call. Their shapes were read from an app built with RayNeo's tools, and that of `storage` from RayNeo's documents.

Styles used: `width`, `height`, `padding`, `fontSize` (the nearest of 16, 19, 22) and `textColor` (its lightness becomes a tone). Images, lists, rows, stacks, sound, files and everything else are missing. An app that needs them stops, and Lens says which parts it looked for.

## What is not proven

- With the phone locked, iOS may not let the web view's process run. Then Lens ends the app and says "iOS does not let it run now. Open Lens and start it again." I have not tried this on a phone.
- With the phone locked, iOS can also put Lens to sleep. A timer can then be late. The glasses ask for a sign of life after 3 seconds, which also wakes Lens. After 10 seconds without an answer they close the app.
- I have not measured the battery with an app that draws every second, or 10 screens a second over Bluetooth.
- The home network and Tailscale have been tried only against stand-ins on a Mac. iOS asks once if Lens may use the local network, and it asks only while Lens is on the screen. If you said no, change it in Settings, Privacy & Security, Local Network.
- `asteroids` has run only against a stand-in for its API. I called the real API by hand, and its answer has the form that the app reads.
- That the glasses draw an empty box for letters such as `č` comes from their font file and from the code. I have not looked at it on the glasses.
- `home-control` has not run against a real Home Assistant. Its calls follow the documents of the REST API.
- Location, heading, words and movement have been tried only against stand-ins. I have not measured how often a nod or a look up is missed or seen by mistake, or how much battery the raw samples use.
- An app cannot show pictures from `res/`.

## The checker

`check.mjs` reads an app folder or an `.rpk` and says what is wrong with it. It needs Node 22.18 or later, and `pack.mjs` and `limits.json` beside it. It does not run the app.

```bash
node examples/hosted/check.mjs my-app/ other.rpk
```

- `refused`: Lens does not add the app. It is the file, the manifest or the form.
- `error`: Lens adds the app, but this does not work. Examples are a host that is always refused, and a name that an app does not have.
- `note`: look at it. Examples are a text size or a character that the glasses do not have.

It searches `main.js` as plain text. So it can report a word that is only in a text, and it cannot find a name that the app puts together while it runs. It does not count the time or the cost of a screen. "Nothing was found" does not prove that the app works.

## Test

`./io-local/tools/test_lens_link.sh` packs these apps, runs them in Lens's own code on the Mac and draws them with the firmware's code. With `IO_LOCAL_SIM_SHOTS=<folder>` and `IO_LOCAL_TEST_FONT=<ttf>` it saves pictures.
