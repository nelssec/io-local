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

4. Pack it. This writes an `.rpk` for each folder to `build/hosted/`.

   ```bash
   node examples/hosted/pack.mjs
   ```

5. Get the `.rpk` into Lens. With a relay, open Glasses, Apps in Lens and press "Look on my computer". Without one, send the file to your iPhone and press "Choose a file on this phone", or open the file from Files or the share sheet.
6. If Lens shows switches for the app, such as "Reach api.weather.gov", switch on what you want to allow.
7. On the glasses open Apps in the menu.

An app that wants more says so in its manifest:

```json
"permissions": ["iolocal.calendar"], "networkHosts": ["api.weather.gov"]
```

What you allow in Lens belongs to that one file. After you change an app and add it again, allow its addresses, the calendar and its notices again. Type its secrets again too, unless the same key signed both files.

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
| `storage.get(key)`, `set(key, value)`, `remove(key)`, `clear()`, `keys()` | What the app saves for itself. Each gives a promise |
| `close()` | Ends the app |
| `version`, `width`, `height`, `app` | 1, 540, 220, and the app's `id`, `name` and `version` |

`setTimeout`, `setInterval`, their `clear` calls and `console` (to Lens's log, 20 lines a minute) are there too.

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

## Limits

- The system keeps the long press (home) and the shake (sleep). An app never hears of them. The temple tap is a press, and two quick presses are two presses.
- At most 10 screens a second, 2 when the glasses save power. In between, only the newest is sent, and the same screen again is not sent at all.
- One screen: 2,048 bytes, 96 commands, 160 bytes a text, and a drawing cost of 900 (a letter 1 and a text 3 more, a large digit 37, an icon 92, brackets 100, a line 8, a box or arc 14, a picture 2 for each run of pixels).
- Timers: 100 ms at the shortest, 16 at once. They stand still while the app is off the display. After ten minutes off it, or when the link ends, the app ends.
- Work: an app that does not answer a call within 3 seconds is stopped. iOS ends an app that takes too much memory; Lens cannot measure it.
- Files: 4 MB, 8 MB unpacked, `main.js` 2 MB, 256 entries, 8 apps in all.

## What an app may reach

- No network, unless the address is named and it is switched on in Lens, for each app and each address. Every redirect is checked in the same way.
- On the internet: hosts in `networkHosts`, only with `https` on the usual port, to that exact host.
- On the home network and over Tailscale: see the next part.
- Always refused, whatever was switched on: `.cn` and other endings run from China (also `.hk` and `.mo`), RayNeo, TCL and FFalcon names, and the large Chinese clouds. The list is in `ios/Lens/Link/HostedNet.swift`. Lens judges names. It cannot tell that an approved host sends data on, or that its machine stands in China.
- Every request is in Lens's log by host only. What an app prints is in that log too, until the app has a secret. Then it is shown only on the app's page in Lens.
- The script runs in WebKit, in a worker of a web view that is not shown. That is another process than Lens. Lens stops an app by letting the web view go.
- Never the microphone, contacts, photos, location or files. No `eval`, `Function`, `import` or WebAssembly.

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
- `home-control` has not run against a real Home Assistant. Its calls follow the documents of the REST API.
- An app cannot use the tilt of the head, or show pictures from `res/`.

## Test

`./io-local/tools/test_lens_link.sh` packs these apps, runs them in Lens's own code on the Mac and draws them with the firmware's code. With `IO_LOCAL_SIM_SHOTS=<folder>` and `IO_LOCAL_TEST_FONT=<ttf>` it saves pictures.
