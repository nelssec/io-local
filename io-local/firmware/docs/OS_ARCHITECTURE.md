# How the firmware is built up

This is for people who change the firmware. How to build, test and install it is in [the README of io-local](../../README.md).
The firmware began as [RayNeoOrange](https://github.com/std-microblock/RayNeoOrange) by std-microblock. The Android app and the
handing over from a phone at the ear that upstream describes are not part of io-local. Some code and comments for them are
still in the crates, and Lens does not use them.

## The parts

The firmware is Rust without the standard library. It uses the async runtime Embassy and runs on the Cortex-M55 of a BEST1700
chip. Each eye has 540 x 220 pixels with 16 levels. Black is clear, so everything that is not lit leaves the view free.

```mermaid
flowchart LR
  L["Lens on the iPhone"] <-->|"Bluetooth LE, RNLink"| B["io-local-bt"]
  B <--> S["io-local-shell"]
  I["Crown, taps, head, temples"] --> S
  S <--> A["The apps"]
  A --> U["io-local-ui"]
  U --> G["io-local-gpu"]
  G --> D["io-local-display"]
```

`Cargo.toml` has 30 crates. Those that begin with `io-local-app-`, but for the SDK, are in `crates/apps/`.

| Crate | What it does |
|---|---|
| `io-local-pac`, `io-local-hal` | Addresses and registers of the chip, and the drivers for its buses, clocks, microphone and timers. |
| `io-local-boot` | The start of the firmware, memory protection, the watchdog, the way back to stock, and the write of an update. |
| `io-local-mux` | The boot switcher. It is a program of its own, between stock and io-local. |
| `io-local-bt` | The radio, Bluetooth LE, pairing, the link to Lens, and what iOS tells the glasses about notifications and music. |
| `io-local-celt` | Opus, the format for sound that older builds used. Now only the simulator uses it. |
| `io-local-display` | The two displays and their power. |
| `io-local-gpu`, `io-local-gpu-backend` | Commands for the graphics unit, and the way from the drawing calls to them. |
| `io-local-font`, `io-local-icons` | Letters from the font of the glasses, and icons made of lines. |
| `io-local-imu`, `io-local-sensors` | Head and compass; crown, buttons, temples, batteries, light and temperature. |
| `io-local-storage` | The storage chip: kept sound, saved settings, dashboards and scripts, and the read-only backup. |
| `io-local-anim`, `io-local-ui` | Movement, and drawing for two eyes. |
| `io-local-layout` | Reads dashboards made in Lens. See [creator/FORMAT.md](../../../creator/FORMAT.md). |
| `io-local-protocol` | The messages between Lens and the glasses. |
| `io-local-log-words` | Takes the sentences of the log out of the firmware. |
| `io-local-app-sdk` | What an app is, and what it gets from the shell. |
| `io-local-shell` | Which app is in front, where input goes, banners, alarms, and when the display is on. |
| `io-local-firmware` | The program for the glasses. |
| `io-local-desktop-sim` | The same shell and apps on a computer, for tests and pictures. |

## The apps

| App | Id | What it is |
|---|---|---|
| `io-local-app-hub` | 0 | The app menu |
| `io-local-app-nav` | 1 | Navigation: the map or the route as Lens sends it, and the menu of the page |
| `io-local-app-music` | 3 | The Music page, opened from a dashboard that shows music |
| `io-local-app-settings` | 4 | Settings |
| `io-local-app-dashboard` | 5 | The dashboard and its pages: To-dos, Live, Ask, Translate, Agents, Day and Notifications |
| `io-local-app-hosted` | 6 | Apps whose script runs on the iPhone |
| `io-local-app-prompter` | 7 | The teleprompter |

2 was the reader of upstream. It is gone, and its number is not used.

An app gets input from the shell, says what it shows, and draws when it is asked. It has no way to the radio or the storage. It
gives the shell a request, and the firmware carries it out.

## Input

| Input | What the shell does |
|---|---|
| Closed temples | The display goes off at once. Everything else is ignored until they are open. |
| Crown turned | It wakes the display, or goes to the app. |
| Crown pressed | It wakes the display, or goes to the app at once. |
| Two quick presses | In the app menu and in Settings they go home, and what the first press did is taken back. In other places they are two presses, but the second does nothing where the first one did something that cannot be undone. |
| Crown held for 0.85 s | It leaves the app. On the dashboard it goes back to the first page, and from there the display goes off. |
| Tap on the temple | It wakes the display, or goes to the app. |
| Head shaken | The display goes off, unless the app in front asks to stay, such as a translation or a route. |
| Head turned | It goes to the app menu, the dashboard, Settings and the map. |

In the app menu one item is 6.4 degrees of head, and either end is five items from the middle at most.

## The display and power

The shell is in one of three states: off, a short look, or active. It works out a number from everything that shows. If the
number is the same and nothing moves, it draws nothing. An open app goes dark after 30 seconds with nothing touched. After a
look up, the dashboard stays for 12 seconds as it comes. An app can ask to stay on, such as a route.

One frame has room for 12,288 words of commands for an eye. The second eye uses the same commands with other places.

## Memory

These are the places for stock 1.0.8.22, from `link-mux-10822.ld`.

| What | Where | Size |
|---|---|---|
| Boot switcher | `0x10A9A000` | 8 KiB |
| io-local, the part that an update writes | `0x10A9C000` to `0x10B59FFF` | 760 KiB |
| Radio | `0x30B5A000` to `0x30BF9FFF` | 640 KiB |
| Latch | `0x30BFA000` | 8 KiB |
| Footer | `0x30BFC000` | 8 KiB |
| Main memory with the stack | `0x20100500` to `0x202DFFFF` | about 1.9 MiB, of it 64 KiB of stack |
| Log that outlasts a restart | `0x202E0000` | 24 KiB |

An update from Lens writes only the part of io-local and the latch. The code that does it runs from fast memory, because the
flash cannot be read while it is written. `tools/speed_gate.sh` in `io-local/` checks the size of the firmware and the memory
that is left.

## The link

The service is `0xB81D`. Each message has a number for its channel (`Biz` in `io-local-bt/src/rnlink.rs`). A message of
`io-local-protocol` begins with the version 1 and a tag, and has at most 480 bytes.

| Channel | What it carries |
|---|---|
| `0x0F` | Time, state of the phone, settings, the settings that the glasses save, alarms, and the rules for alerts |
| `0x10` | Sign-in |
| `0x15` | A banner from the phone |
| `0xF1` | Apps, by tag: 2 music, 4 hosted apps, 5 dashboards, 6 mirror, 7 teleprompter. 1 and 3 are not used any more. |
| `0xF2` | The dashboard: words from Lens, and what the wearer did |
| `0xF3` | Everything else, such as the log, updates, sound, the compass and the backup |
| `0xF4` | Pieces of sound that the glasses send |

[ios/README.md](../../../ios/README.md#how-the-app-talks-to-the-glasses) has the messages in detail.
