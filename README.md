# io-local

io-local is custom firmware for the RayNeo iO glasses, with an iPhone app called Lens. The glasses show
a dashboard, listen, and answer questions. Your data stays on machines that you own, and on your own
accounts with Apple and your AI provider.

## Warning

The firmware writes to the flash of the glasses.

- I tested it on one pair of glasses only, on stock firmware 1.0.8.22 only.
- An error in it can stop your glasses from working. There is no warranty.
- After a crash the glasses can start the stock firmware, and stay on it until you install again.
- Do not let RayNeo's app update or downgrade the stock firmware while io-local is installed.

## Two ways to run it

The glasses always talk to Lens on your iPhone. You choose what does the thinking. Lens calls the
two ways "On this phone" and "My own relay".

```mermaid
flowchart LR
  G["Glasses"] -->|"sound"| L["Lens on the iPhone"]
  L -->|"on this phone: text"| A["Your AI provider"]
  L -->|"my own relay: sound"| R["Relay on your computer"]
  R -->|"text"| A
```

The glasses send sound to Lens. On this phone, Lens turns it into text and sends what you ask to your AI
provider. With a relay, Lens sends the sound to your computer, and the relay makes the text and asks the
provider.

| | On this phone | My own relay |
|---|---|---|
| What you need | An iPhone with iOS 26 or later | An iPhone with iOS 17 or later, and a Linux desktop that stays on |
| Speech to text | Apple's speech recognition, on the iPhone | A Whisper server on your desktop |
| Who answers | Apple's model on the iPhone, Claude, OpenAI, Gemini, or your own AI server | Claude, OpenAI, Gemini, or a compatible server on your own computer |
| Where the AI key is | In the keychain of the iPhone. It is in no backup and goes only to its provider. | On the desktop. The phone needs no key. |
| Only with a relay | | Voices by name, coding agents, backup of the glasses, a meeting that you start from the glasses |
| Tried | I have not tried it on an iPhone yet | I use it every day, with Claude |

If Apple's model answers, no text leaves the phone for an AI provider. The same is true for a relay with
a model on your own computer. [PRIVACY.md](PRIVACY.md) says what goes where.

## Start here

### Try it with only an iPhone

You need a Mac with Xcode to build Lens, or an invitation to a TestFlight build.

1. Read the [warning](#warning) again. Then read
   ["Read this before you install"](io-local/README.md#read-this-before-you-install).
2. Put Lens on your iPhone. See [Build](ios/README.md#build).
3. Open Lens and choose "On this phone". See [Set up Lens without a relay](ios/README.md#set-up-lens-without-a-relay).
4. Install io-local on the glasses from Lens. This step writes to the glasses. See
   [Install from the iPhone alone](io-local/README.md#install-from-the-iphone-alone).
5. In Lens open Glasses and turn on "Connect from this phone".

### Start the relay

The relay runs on a Linux desktop. Lens reaches it through Tailscale.

1. Install Node 22.18 or later, Tailscale, and a Whisper server on `127.0.0.1:8178`.
2. Set up the service. See [Set it up](relay/README.md#set-it-up).
3. Choose the AI and give the relay your key. See [Choosing the AI](relay/README.md#choosing-the-ai).
4. In Lens open Settings, "What thinks for Lens", and choose "My own relay".
5. Type the `https://` address of your relay and press Check.

### Build and change the firmware

1. Read [io-local/README.md](io-local/README.md) to the end.
2. Get RayNeo's original update file for 1.0.8.22. It is not in this tree.
3. Run the [tests](#tests) on your computer. They do not touch the glasses.
4. Build and audit a candidate. See
   [Build and audit a candidate](io-local/README.md#build-and-audit-a-candidate).
5. Install it, or update glasses that already run io-local. See
   [First install](io-local/README.md#first-install) and [Update](io-local/README.md#update).

## What it does

"Proven" means that I saw it work on my own pair. "Not proven" means that it is built and passes its
tests on a computer. [io-local/README.md](io-local/README.md#what-is-proven-and-what-is-not) has the full
list for the firmware.

| What | How it works | On the glasses |
|---|---|---|
| Dashboard | Shows the time, the weather, the one thing that matters now, and a list of calendar entries and to-dos. More pages are beside it when you turn your head. | Proven |
| Menu | One row: Navigation, Apps, Teleprompter, Settings, Ask, Dashboard, To-dos, Live, Translate, Agents, Day. It opens on Dashboard, in the middle. One turn of the head reaches either end. | The menu is proven. The start in the middle and the eleven icons are not. |
| Your own dashboard | You design a home page in Lens and send it to the glasses. They keep up to eight and draw them without the phone. See [creator/FORMAT.md](creator/FORMAT.md). | Not proven |
| Data cards | Your own dashboard can show up to three values that Lens fetches from an `https` address that you allow. | Not proven |
| Listening | The glasses listen with their own microphone, all day if you want. A small microphone on the display shows that Lens listens. | Listening is proven, with a relay. The mark is not. |
| Kept sound | When the phone is away, the glasses keep the sound and send it later. A relay puts it in the transcript of the day. Without a relay, the iPhone turns it into text and keeps the text. | Proven with a relay. Not proven without one. |
| Ask | Open Ask on the glasses and speak. It listens again after each answer, so you can ask further. Hold the crown for a new topic. | In use. I have no test record of the conversation. |
| Hey Claude | Say the wake phrase and a question. The display lights up with a small box that shows what it heard, and then the answer. The phrase is "Hey Claude" with Claude and "Hey Assistant" with another AI. You can change it in Lens. | The phrase is in use. The box is not proven. |
| Translate | Speech in another language shows in English. What you say in English comes back in that language, with a line that tells you how to say it. Without a relay, the words show while the person speaks. With one, they show when the sentence is heard, and the translation follows. | In use. The words before the translation are not proven. |
| Notifications | The glasses show the notifications of the iPhone, for the apps that you choose. They keep the last 20, and you can answer with the buttons of a notification. You can remove one that you read, or clear the list. | The banners are in use. The list and the buttons are not proven. |
| Replies | In Messages, WhatsApp and Telegram you can choose one of up to three ready replies on the glasses. It waits on the iPhone until you tap it. Lens can send one in Messages without the tap. That is off until you set it up, and it never does this for a group. | Not proven |
| Teleprompter | You send a script from Lens. The glasses keep up to eight and scroll them without the phone. The crown sets the speed. | Not proven |
| Teleprompter with your voice | The script follows what you say, "Scrolling" or "Line by line". The iPhone does the listening for this, with Apple's speech recognition. | Not proven |
| Clock, alarms and timers | The glasses keep the time by themselves and hold four alarms. The iPhone rings too. | Not proven |
| Mark a moment | Tap the temple two times on the dashboard, or say the wake phrase and "mark that". The moment is kept with its time, so you can find it later. | Not proven |
| Memory | Ask what was said, and when. The answer names what it comes from. With a relay the store is on your computer. Without one it is on the iPhone. | Proven with a relay. Not proven without one. |
| Meetings | A meeting gets a write-up: the main point, decisions, tasks with an owner, and open questions. Each line shows where it comes from. | Proven with a relay, in an older form. The new form is not proven. |
| To-dos | They come from Apple Reminders, from the lists that you choose, and from what the relay found in your talk. You can tick one on the glasses, or add one of your ready items. In Lens you can add, finish and remove them. The glasses keep the list over a restart. | Not proven |
| Directions | Choose driving or walking. The glasses show the next turn, with exits, forks and roundabouts. In a car you can choose between a map, the road ahead, and your speed with the bends. On foot, an arrow turns with your head. No speed limit is shown. | Not proven in the form it has now. The arrow is not proven on a walk. |
| Map | With no route, Navigation shows the streets around you, with petrol, chargers, hospitals and railway stations. The crown zooms. A press opens a menu, where you find a place by voice and start a route to it. At night the map is darker and has fewer lines. Lens has to be open for the map with no route. | Not proven |
| Display for your eyes | The brightness follows the light. "Eye fit" lines up the pictures of the two eyes. A notification stays while you keep your head on it. | Not proven |
| Now playing | A dashboard that you made can show what the iPhone plays and control it. The built-in dashboard does not show it. | Not proven |
| Mirror | Lens or your computer shows live what the glasses show. It is off until you start it, and it ends by itself. | Not proven |
| Your own voice | The glasses mark loud speech as yours. "Mark my own voice" adds the bone-conduction pickup. It is off, and it costs battery. | The pickup is not proven. |
| Agents | The glasses show the coding agents on the desktop, and you can answer them. This needs a relay, and Herdr or Orca. With Orca, the agents on your other servers show too. Without them, Agents is not in the menu. See [Coding agents](relay/README.md#coding-agents). | In use. I have no test record. |
| Hosted apps | You write a small app in JavaScript. It runs on the iPhone and the glasses draw it. It can have a form in Lens, and reach your own devices at home or over Tailscale when you allow it. See [examples/hosted/README.md](examples/hosted/README.md). | Not proven |
| Install from the iPhone | Lens makes the install package on the iPhone. It needs no computer. | Not proven |
| Maintenance | Lens updates the glasses and shows how they are. "Look at the record area" reads 16 places in their memory and says which are empty. It writes nothing. | The look at the record area is not proven. |

## What is in the tree

| Folder | What it is |
|---|---|
| [`io-local/`](io-local/README.md) | The firmware. It is built on [RayNeoOrange](https://github.com/std-microblock/RayNeoOrange) by std-microblock and is installed beside the stock firmware. |
| [`ios/`](ios/README.md) | Lens, the iPhone app. |
| [`relay/`](relay/README.md) | The relay for a Linux desktop. |
| `creator/` | The page where you design a dashboard. Lens has it inside. See [creator/FORMAT.md](creator/FORMAT.md). |
| [`examples/hosted/`](examples/hosted/README.md) | Sample apps that run on the iPhone. |
| `shared/prompts/` | The prompts and rules that Lens and the relay both use. |
| `src/`, `res/`, `manifest.json` | Beacon, an older app for the stock firmware. |
| `control/` | An earlier study of the glasses in Rust. The relay uses it to keep the settings of the glasses. |

## Local values

Some values are different for each person. They are in files that git ignores. Copy the example and put
your values in the copy.

| File | Example | What it holds |
|---|---|---|
| `ios/Local.xcconfig` | `ios/Local.example.xcconfig` | Your Apple team ID and the start of the bundle identifiers. |
| `ios/ExportOptions.plist` | `ios/ExportOptions.example.plist` | Your Apple team ID, for the upload to TestFlight. |
| `relay/local.json` | `relay/local.example.json` | Your choice of AI. Also the Bluetooth address and name of your glasses, and six bytes that name the desktop to them. Only the old Bluetooth path from the desktop needs those. |
| `local.env` | none | `LENS_MAC_HOST`, the ssh name of your Mac. `LENS_EXPORT_OPTIONS`, if the export options file is not in the usual place. `ios/upload.sh` and the tests that run on the Mac read this file. |

No AI key belongs in this tree. The relay reads its key from its environment, and Lens keeps its key in the
keychain of the iPhone.

Beacon and `control/` have the placeholder host `relay.example.ts.net`. For Beacon, put your host in
`src/GlanceScene.ts`, `src/BeaconWidget.ts` and `manifest.json` before you build. For `control/`,
set `GLASSES_RELAY_URL`.

## Tests

Each block starts at the top of the tree.

```bash
# Relay. Some tests run the settings core, so build it first.
(cd control && cargo build)
(cd relay && npm ci && npm test)
```

```bash
# The relay's Bluetooth transport, with the firmware's own responder
(cd io-local/firmware && cargo build --target x86_64-unknown-linux-gnu -p io-local-desktop-sim --bin rnlink_stdio)
python3 -m unittest relay.test.rnlink_transport_test relay.test.rnlink_firmware_test
```

```bash
# The settings core
(cd control && cargo test)
```

```bash
# The link code of Lens, the first install, and Lens without a relay. These need a Mac that you can reach with ssh.
./io-local/tools/test_lens_link.sh
./ios/InstallHarness/test.sh
./ios/OnPhoneHarness/test.sh
```

The tests of the firmware are in [io-local/README.md](io-local/README.md#tests). Some of the Python tests need
the stock update file from RayNeo. They are skipped when it is not there.

## Before you make the tree public

`tools/export-public.sh <folder>` copies the tree into an empty folder and looks for private values
in the copy. It stops with an error if it finds one. Put your own private strings, one on each line,
in `local/private-strings.txt`. Git ignores that file.

## Licence

MIT. See [LICENSE](LICENSE). Some parts come from other people and keep their own licence. See
[NOTICE](NOTICE).
