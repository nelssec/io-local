# The firmware

This is the custom firmware for the RayNeo iO. It is installed beside the stock firmware, Strix OS 1.0.8.22,
and a boot switcher starts one of the two. I use it every day on my own glasses.

Everybody who wants io-local on their glasses must read the next section. Then go to
[First install](#first-install) or [Update](#update). To change the firmware, go to
[Build and audit a candidate](#build-and-audit-a-candidate).

## Read this before you install

I tested this on one pair of glasses only, on stock 1.0.8.22 only. I do not know what it does on
another pair or on another stock version.

- The install writes to the flash of the glasses. An interrupted write or an error in this firmware
  can stop your glasses from working. There is no warranty.
- A crash can leave the glasses on the stock firmware. They stay on it until you install io-local
  again.
- Do not let RayNeo's app update or downgrade the stock firmware while io-local is installed. The
  switcher and the package are made for 1.0.8.22 only. A stock update can write over them.
- Do not let RayNeo's app update the glasses before you install. From a newer version the install is
  only a trial, and there may be no way back if it goes wrong.
- When Lens connects, it asks if the glasses may keep sound. A yes erases the start of the file
  system that the stock firmware uses for its data. You cannot undo this. The stock code shows that
  stock makes a new, empty file system if it runs again. See
  [Sound and settings on the storage chip](#sound-and-settings-on-the-storage-chip).
- There is no tool here that writes a backup back to the glasses.

## What is proven and what is not

All of this is from one pair of glasses on stock 1.0.8.22.

Seen on the glasses:

- The install, the start beside stock, and the erase of the latch.
- Updates from Lens, many times.
- The dashboard, the app menu, look around and the animations.
- Listening for whole days, and sound kept on the storage chip and sent later.
- Settings and the compass calibration kept through a restart, and the calibration sent back from
  Lens.
- The compass set-up, and true north from the phone.
- Charging on the cable.
- The 10-second hold of the crown after a hang.

Built and tested on a computer, but not proven on the glasses:

- The walking check of the compass, and the walking arrow on a real walk.
- The protections for temperature and voltage.
- The answers to the charging case.
- The recovery of the link, the record of the last events and the list of the last 20 link ends.
- The first install and updates from signed releases, with no relay.
- The text of kept sound on the iPhone, with no relay.
- The menu that opens in the middle, with eleven items.
- The levels of the crown, the stop at the end of a page, and the two quick turns that leave it.
- The Navigation page: the map with no route, the zoom, its menu, the road ahead, the speed with the bends, and
  the night look.
- Ask as a conversation, the box of "Hey Claude", and the words in Translate before the translation.
- Eye fit, the brightness that follows the light, and the banner that stays while you read.
- Dashboards made in Lens: the preview, the store in blocks 996 to 999, and every way back to the
  built-in one.
- The teleprompter, and the teleprompter that follows your voice.
- Alarms, timers that outlast a restart, and the time kept by the glasses.
- The list of 20 notifications, their buttons, ready replies, the quiet rules, and how long the dashboard stays.
- Mark a moment with two taps.
- To-dos ticked or added while the phone is away, and the list kept over a restart.
- Data cards on a dashboard.
- "Look at the record area" in Maintenance.
- What the iPhone plays, on a dashboard, and the Music page.
- The mirror.
- Mark my own voice. It only measures.
- Collect sound in blocks.
- The microphone's working memory and the frame of the mirror in the update buffer.
- Hosted apps on the real glasses, and their effect on the battery.
- The setting Extra memory, and its retention test.
- The comparison of the settings that the batteries keep.
- Deep sleep while folded, and ship mode. After a test of ship mode the displays stayed dark, so its button
  in Lens is disabled.

Not covered at all:

- Another pair of glasses, or another stock version.
- A stock update or a stock reinstall from RayNeo's app with io-local installed.
- The full-boot tests of upstream (`firmware/tools/test_mux_10813.py` and friends). They need a
  Renode model of the chip that upstream keeps out of its repository, so they cannot run here.

## First install

There are three ways. All of them send the same kind of package to glasses that run stock 1.0.8.22. In all of
them you type the start of a hash to confirm.

| Way | What you need | Tried |
|---|---|---|
| [From the iPhone alone](#install-from-the-iphone-alone) | Lens | Not yet on real glasses |
| [From Lens with a relay](#install-from-lens-with-a-relay) | Lens, a relay, and a candidate that you built | See [what is proven](#what-is-proven-and-what-is-not) |
| [From a Linux desktop](#install-from-a-linux-desktop) | Bluetooth, and a candidate that you built | See [what is proven](#what-is-proven-and-what-is-not) |

### Before you install

1. Close the RayNeo app on the phone. Do not delete it. You may need it for recovery.
2. Open the glasses and put them on the charger.
3. Make sure that the battery is at 50% or more.
4. Put the glasses next to the phone or the desktop that sends the package.

### Install from the iPhone alone

```mermaid
sequenceDiagram
  participant L as Lens
  participant G as Glasses
  participant H as GitHub
  participant R as RayNeo server
  L->>G: Ask for version, battery and room
  L->>H: Get io-local
  Note over L: Check signature, sizes and hashes
  L->>R: Get the stock file
  Note over L: Check its hash, make the package, audit it
  Note over L: You type 8 characters
  L->>G: Send the package
  Note over G: Install and restart
```

Lens gets io-local from GitHub and the stock file from RayNeo, checks both and makes the package. It writes
nothing to the glasses before you type the 8 characters.

1. In Lens open Glasses, Maintenance, "Install from the stock firmware". If Lens has a relay, press "Install
   without the relay" on that page.
2. Press "Check the glasses". Lens asks for the version, the battery level and the free room.
3. Read what Lens says. It goes on with 1.0.8.22. For a newer 1.0 version it warns you and offers a trial.
   It refuses older and unknown versions.
4. Press "Download from RayNeo", or "Choose the file" if you have the original update file. The download is
   about 11.5 MB. RayNeo's server sees your internet address. For mobile data, switch on "Allow mobile data"
   first.
5. Wait for "The package is made and passed every check." Lens also gets io-local from the releases on GitHub,
   about 0.7 MB. It then deletes both downloads.
6. Leave the glasses open, on the charger and next to the iPhone. The next step writes their firmware.
7. Type the 8 characters that Lens shows and press "Install on the glasses".
8. Keep Lens open on this page until the glasses restart.
9. Do the steps in [After the install](#after-the-install).

The stock file is RayNeo's firmware, so it is not part of a release. Lens takes only the original and checks its
SHA-256. If no release is published, Lens says so and stops.

### Install from Lens with a relay

1. Build a candidate on the desktop. See [Build and audit a candidate](#build-and-audit-a-candidate).
2. If the desktop holds the Bluetooth link to the glasses, open Glasses in Lens and turn on "Connect from this
   phone".
3. Open Glasses, Maintenance, "Install from the stock firmware".
4. Press "Download and check". This writes nothing.
5. Leave the glasses open, on the charger and next to the iPhone. The next step writes their firmware.
6. Type the 8 characters that Lens shows and press "Install on the glasses".
7. Keep Lens open on this page until the glasses restart.
8. Do the steps in [After the install](#after-the-install).

### Install from a Linux desktop

This needs `relay/local.json` with the address of your glasses, and a Python that has `bleak`.

1. Build a candidate. See [Build and audit a candidate](#build-and-audit-a-candidate).
2. Turn off "Connect from this phone" in Lens.
3. Make the relay let go of the glasses.

   ```bash
   curl -X POST http://127.0.0.1:8460/api/glasses/release
   ```

4. Run the checks. This writes nothing.

   ```bash
   python3 io-local/tools/install_trial.py
   ```

   The checks refuse unless the glasses run stock 1.0.8.22, are idle with their firmware confirmed, have
   room, and are at 50% battery or more.

5. Install. This writes the firmware of the glasses after you type the hash.

   ```bash
   python3 io-local/tools/install_trial.py --install
   ```

6. Do the steps in [After the install](#after-the-install).

### After the install

1. Do not touch the glasses while they restart. They start stock first, to confirm the update. Then they start
   io-local.
2. Let io-local run for more than a minute before you do anything else. If you restart it earlier, the glasses
   start stock.
3. In Lens open Glasses and turn on "Connect from this phone".
4. If you have a relay, make a backup of the storage chips: Glasses, Maintenance, "Back up the glasses". The
   backup only reads. It holds the pairing keys of the glasses, so keep it private.

If the glasses refuse the package, nothing was written.

## Update

Do this when io-local already runs on the glasses. You do not need the first install again.

1. With a relay, build a candidate. Without a relay, Lens takes the newest signed release from GitHub.
2. Charge the glasses. They refuse an update under 20% battery.
3. Keep Lens open and the glasses near the iPhone. The next step writes their firmware.
4. In Lens open Glasses, Maintenance and press "Update the glasses".
5. Wait. The display is dark for up to a minute, and Lens connects again by itself.

The glasses check the whole update before they write it over the old io-local. The update does not touch the
stock firmware or the boot switcher. Without a relay, "Other versions" puts another published version on the
glasses, also an older one.

If the update is not written whole, the glasses start stock. Do the first install again.

## Which firmware starts

The boot switcher reads a small sector of flash, the latch, to decide.

```mermaid
flowchart TD
  A["The glasses start"] --> B{"Latch ready and io-local undamaged?"}
  B -->|"no"| S["Stock starts"]
  B -->|"yes"| C["Switcher spends the latch and starts io-local"]
  C -->|"crash or hang in the first minute"| S
  C -->|"one minute passes"| D["io-local makes the latch ready again"]
  D -->|"next start"| B
  D -->|"crash, or Roll Back"| S
```

If io-local runs for a minute, the next start is io-local again; if it crashes, hangs in that minute or is rolled
back, the glasses start stock.

- To make the latch ready, io-local erases its sector. This works on the glasses.
- After a crash the glasses start stock from then on, until the next install. The version reply of stock then
  carries a record of the reason.
- There is one exception. If the glasses crash in the first minute of the trial
  [Collect sound in blocks](#collect-sound-in-blocks), they start io-local again with the trial off. This is
  not proven on the glasses.
- "Roll Back" in Settings does the same as a crash, on purpose.
- A flat battery does not go back to stock. See [Battery and temperature](#battery-and-temperature).
- A hang after the first minute with interrupts off restarts into io-local again.

### Get back

1. If the glasses do not respond, hold the crown for 10 seconds. This is a full restart. If io-local
   ran for more than a minute before, it starts again. If not, stock starts.
2. If io-local runs and you want stock, open Settings on the glasses and use "Roll Back".
3. If stock runs and you want io-local, do the [first install](#first-install) again.

## What is on the glasses

A press on the dashboard opens the app menu, if no to-do is chosen. Turn the crown or tilt your head
to choose, and press to open. In the menu and in Settings, two quick presses go home. On other pages the
second press is one more press, but it does not repeat something that you cannot take back. A long press goes
home from an app. On the dashboard it puts the display to sleep. In the list of notifications it clears the
list.

The menu is one row: Navigation, Apps, Teleprompter, Settings, Ask, Dashboard, To-dos, Live, Translate,
Agents, Day. It opens on Dashboard, in the middle. A turn of the head of 32 degrees reaches either end from
there. The crown also goes round the ends of the row. If you do nothing for 8 seconds, the menu goes back to
the dashboard.

Agents is in the row only when there are coding agents to show. The relay looks for the `herdr` or `orca` program,
and Lens tells the glasses. The glasses save this (key 16 in `io-local-storage/src/saved_log.rs`). Glasses
that were never told have no Agents, and neither do glasses with Lens without a relay. The row is then
Navigation, Apps, Teleprompter, Settings, Ask, Dashboard, To-dos, Live, Translate, Day, and it also opens on
Dashboard. Day is then about 26 degrees to the right. The row does not change while the menu is open. A change
shows the next time you open it.

| Item | What it does |
|---|---|
| Dashboard | A small clock, the date and the weather. Under them is the one thing that matters now, and under that a list of calendar entries, the next reminder and to-dos. Turn the crown to choose a to-do and press to tick it off. A second press in three seconds takes that back. |
| Look around | On the dashboard, turn your head about 10 degrees to a side to see the page there. Look back to go home. |
| More | Turn down past the last to-do. Notifications, Ask, Translate and a pause of 30 minutes are here. |
| Ask, Translate | See [Ask, Hey Claude and Translate](#ask-hey-claude-and-translate). |
| To-dos, Live, Agents, Day | Pages of the dashboard. To-dos ends with "Add". Live has the cards and the other lines that Lens brings up by itself. Agents shows the coding agents on the desktop. You can read one, answer it, or speak a prompt. It needs Herdr or Orca: see [Coding agents](../relay/README.md#coding-agents) and [the Agents page](#the-agents-page). |
| Teleprompter | Scripts that you write in Lens. See [Teleprompter](#teleprompter). |
| Navigation | The streets around you, or the route. See [Navigation](#navigation). |
| Apps | Apps whose JavaScript runs on the phone. See [Hosted apps](#hosted-apps). |
| Settings | The list below. |

Notifications come from the phone to the glasses directly, after you allow it in Lens. See
[Notifications](#notifications).
Lens sends every word that these pages show. The answers come from the relay, or from Lens itself when it runs
without one. The dashboard app is in `firmware/crates/apps/io-local-app-dashboard`. The wire format is in
`firmware/crates/io-local-bt/src/dashboard_wire.rs` and, for Lens, in
`ios/Lens/Link/GlassesWire.swift`.

You leave some pages of the dashboard with a turn past the end. The list stops at the end first. Turn
again, and the footer says "Turn again to go back". One more turn in two seconds leaves the page. The
sensor of the crown sees where one turn ends and the next begins, so the turns can be quick.

A small, dim clock beside the weather, the calendar, the to-dos or the agents means that they are old. The
limit is 90 minutes for the weather, 60 for the calendar and the to-dos, and 12 for the agents. The page
itself says the age in words.

You can tick a to-do or a reminder while the phone is away. The glasses keep up to 12 ticks and tell the
phone when it is back. "Add" at the end of To-dos offers the ready items that you wrote in Lens and "Remind me
later". It works with the phone away too, for up to 8 items. The glasses keep the list, the ticks and what you
added over a restart. This is not proven on the glasses.

A small microphone shows on the display whenever Lens listens.

### The Agents page

With agents on more than one computer, each computer has a tab with its name and how many agents it has. A "!"
means that one of them waits for you. The page opens on the first agent that waits for you. In each tab those
that wait come first, then those that are done, those that work, and the idle ones. With one computer there are
no tabs. Turn the crown for the next agent. After the last one of a computer comes the first of the next. This is
not proven on the glasses.

### Navigation

With no route, the page shows the streets around you. If the compass is set up, the map turns with your head. If
not, north is up. It has signs for petrol, chargers, hospitals and railway stations. The map comes from Lens only
while the page is in front, the display is on, and Lens is open on the phone. "Show the map with no route" in
Lens switches it on and off. With a relay it is off as it comes, because the relay then gets your position.

With a route, the page shows the route, the next turn and the time of arrival. The arrows show slight and sharp
turns, forks, exits, merges, a turn back, and the number of the exit of a roundabout. If you walk, and the compass
is set up, an arrow shows the way to walk and turns with your head. In Lens you choose driving or walking, and
Lens plans the route for that. No speed limit is shown.

| What you do | What happens |
|---|---|
| Turn the crown | The map gets closer or wider, in five steps. |
| Press | A menu opens. |
| Long press | The dashboard comes back. A route goes on, and its turns come as banners. |

The menu has these items, as far as they fit what you do:

- "Find a place". Say what you look for. Lens shows up to six places near you, and a press starts the route.
- In a car, two of "Map", "Road ahead" and "Speed and bends".
- "I am on foot" or "I am in a car".
- "End the route".
- "Dashboard".

At night, or when the brightness is low, the map has fewer lines and less light. This page is not proven on the
glasses. The page is in `firmware/crates/apps/io-local-app-nav`, and the drawing of the map is in
`io-local-app-dashboard/src/map.rs`.

### Ask, Hey Claude and Translate

Open Ask and speak. The question ends when you stop. After the answer it listens again, so you can ask further. If
nobody speaks for 8 seconds it stops, and a press starts it again. Hold the crown for a new topic.

With the wake phrase you do not need to open anything. The display lights up with a small box that shows
"Listening", then your question, then the answer. If you say only the phrase, what you say in the next 20 seconds
is the question.

Translate shows English under what was heard, and can show how to say your answer. The words that were heard come
first, in a quieter tone, and the translation follows.

### Teleprompter

You write, paste or share a script in Lens and send it to the glasses. The glasses keep the scripts in
blocks 996 to 999 of the storage chip, beside your own dashboards, so you can read them without the phone.
There is room for eight scripts of at most 15,872 bytes each. They share 32 pages of 1,984 bytes, so eight
scripts of the full length do not fit.

| What you do | While it is paused | While it scrolls |
|---|---|---|
| Turn the crown | One line for each click | The speed, 10 words a minute for each click |
| Press | It scrolls | It pauses |
| Tap the temple | Back a paragraph | Back a paragraph |
| Long press | Leaves | Leaves |

A script opens paused. The speed goes from 60 to 300 words a minute and starts at 130. The glasses save the
speed. You can also start a script from Lens.

A script can follow your voice. You switch on "Follow my voice" for the script in Lens and choose how it looks:

- "Scrolling": the text moves at your own pace and stands still when you stop.
- "Line by line": one large line, with the next one small under it. The next line comes when you have said this
  one.

Press on the glasses to start. A turn of the crown takes over by hand while it scrolls, and a press follows again.
Line by line, a turn goes one line and a press pauses. The iPhone turns your voice into text for this, so it needs
the phone. The teleprompter is not proven on the glasses.

The app is in `firmware/crates/apps/io-local-app-prompter`.

### Clock, alarms and timers

The phone gives the glasses the time and the time zone, and the glasses count on from there. After a
restart they work the time out from the calendar of the power chip. If they cannot trust it, the built-in
dashboard shows `--:--` until the phone tells the time. The glasses only read this calendar. The code that sets it
is there, but the constant `SET_THE_CALENDAR` in `io-local-hal/src/calendar.rs` is off.

You set up to four alarms in Lens or by voice. The glasses save them, and they ring with the phone away. An
alarm shows a page with the time and blinks the light for a minute. A press stops it. A turn of the crown
or a tap on the temple puts it off for nine minutes. If you do nothing, it rings three more times, nine
minutes apart, and is then missed. If the glasses are folded, the light blinks and the alarm waits until you
open them, for half an hour at most.

Up to three timers run at once. They go on after a restart of the glasses, but lose their names until the
phone is back. If one ends while the glasses are folded, they say so when you open them.

The glasses have no speaker, so an alarm makes no sound on them. The iPhone rings too. None of this is
proven on the glasses. Do not use it for an alarm that must wake you.

### Notifications

The glasses keep the last 20 notifications in memory. Open Notifications under More. Turn the crown to
choose one and press to read it in full. If the iPhone gives a notification buttons, such as Clear, or
Answer and Decline for a call, you can press them from the glasses. "Remove from the list" takes one away, and
"Clear all" at the end of the list, or a long press on it, clears the list. Both act on the glasses only. A
notification that goes from the phone goes from the glasses too. A restart also clears the list.

A banner stays while you keep your head on it, for three times its time or half a minute at most. A turn of the
crown opens a message that you can answer. For Messages, WhatsApp and Telegram you can choose Reply and then one of up
to three ready replies, which you write in Lens. The reply waits on the iPhone as a notification, and you tap it
there. For sending without the tap, see [Answer messages](../ios/README.md#answer-messages).

You set the rules in Lens, and the glasses save them:

- An alert shows for 5, 7 or 10 seconds. It is 7 as it comes.
- Alerts can go to the list without a banner in a meeting, with the teleprompter open, while you navigate,
  while the mirror is on, and in quiet hours. Calls and alarms of the iPhone can come through all the same.
  All of this is off as it comes.
- The angle at which a look up opens the dashboard can be set from where you look.
- After a look up the dashboard stays for 3, 5, 10, 12 or 15 seconds, or until you put it away, for ten
  minutes at most. It is 12 seconds as it comes.

The list, the buttons, the replies and the rules are not proven on the glasses.

### Mark a moment

Tap the temple twice while the dashboard is in front, with 0.18 to 0.5 seconds between the taps. The glasses
show "Marked" and the time for two seconds. More than two taps do not count, and neither do taps just after
you touch the crown or open the temples. The glasses keep up to 15 marks, also over a restart, until the
phone has them. This is not proven on the glasses.

### Your own dashboards

Design a dashboard in Lens and send it to the glasses. The glasses keep up to eight, in blocks 996 to
999 of the storage chip, beside the scripts of the teleprompter. They draw them themselves, so they work
without the phone. Choose one in Settings, Dashboard, or in Lens. The built-in dashboard is always there and you cannot delete it.

While you design, the glasses show what you make and store nothing. The preview ends when you leave
the page, when the link drops, or after a minute without a message from Lens.

The glasses go back to the built-in dashboard, and say so, in these cases:

- The stored dashboard is damaged or does not pass the check.
- Putting its picture together takes over 60 ms, five times running.
- The glasses restarted while they drew it, or restarted before it had been in use for 30 seconds.
- You hold the crown while you open the temples. This lasts until the next start.

A dashboard can also show what the iPhone plays, from any app. The iPhone tells the glasses directly, and only
while such a dashboard is in use. Choose the music on the dashboard and press to open the Music page. There a
press plays or pauses, and a turn changes the track. After a tap on the temple, a turn changes the volume. The
built-in dashboard does not show music, and Music is not in the menu. I have not run this on the glasses yet.

A dashboard can hold up to three data cards. Each shows one value that Lens fetches from an `https` address that you
allowed. The glasses show an old value with a small clock.

The microphone, pause and battery signs are drawn last on every page. A dashboard cannot cover them.
The format is in [creator/FORMAT.md](../creator/FORMAT.md). The parser is in
`firmware/crates/io-local-layout`, and the drawing is in `io-local-app-dashboard/src/made`.

### Settings on the glasses

| Setting | What it does | As it comes |
|---|---|---|
| Brightness, Focus | The brightness, with "Auto" at the end, and the distance of the picture (1.5, 2.5 or 5 m). With "Auto" the level follows the light. | 2.5 m |
| Look Around | The side pages of the dashboard. | On |
| Sensitivity, Auto Wake | The tap on the temple, and waking by a move of the head. | |
| Hold to open | In the menu, an item opens if you keep your head still on it. | Off |
| Quiet Home, Parallax, Debug HUD | From upstream. The debug display shows drawing figures. | |
| Motion | Full or Reduced. With Reduced, pages change at once. Motion is also reduced while you walk and under 20% battery. | Full |
| Factory depth | Uses the picture position that the factory stored for each eye. On my pair the picture then looks farther away. | Off |
| Crown | Light, Medium or Firm. A firmer crown needs a larger turn for each step. | Medium |
| Extra memory | Keeps the clock of the extra memory on while the glasses are open. It costs about 2 mA. | On |
| Dashboard | The built-in dashboard, or one that you made in Lens. | Built in |
| Eye fit | A cross for lining up the two eyes: the left picture up or down, the right one up or down, and both closer or apart. Two quick presses leave it without saving. | No change |
| About | The battery, the version and the state of the compass. | |
| Roll Back | Goes back to the stock firmware. Press, turn to "Roll back", and press again. | |

## Listening

The glasses listen with their own microphone and send speech to the phone. Lens never uses the
microphone of the phone. The glasses mark speech that is loud enough to be from the wearer. The
relay uses the marks to tell the wearer from other people. This is a guess from loudness, and a loud
person close to you can be marked too.

"Mark my own voice" in Lens, under Maintenance, adds a second sign: the bone-conduction pickup in
the temple. For now this switch only measures. It is not proven which of the two channels is the
microphone, so the glasses keep and send no sound while it is on. They do not listen then. It ends by
itself after 10 minutes and does not stay on over a restart. The levels go to the log, in the `[WEARER]`
lines. The sound of the pickup stays in the glasses. When the order of the channels is proven, a mark for
each 20 ms can go to the phone with the speech. Lens without a relay does not use the marks.

When the phone is away, the glasses keep the sound and send it later. With a relay, it goes into the
transcript of the day. Without one, the iPhone turns it into text, keeps the text and deletes the sound. Lens has a
pause, and so has the More page.

### Collect sound in blocks

"Collect sound in blocks" in Lens, under Maintenance, is a trial. The processor normally wakes eight
thousand times a second to read the microphone. With the trial on, the DMA unit collects the sound in
blocks, so that the processor can sleep more. I have not measured what it saves.

The switch is off at every start. If the unit does not deliver, or stops, the glasses switch the trial off
and listen as before. A crash in its first minute does not cost the latch: io-local starts again, with
the trial off, and refuses the trial until the next start. A second crash before that start has run for a
minute still ends in stock. None of this is proven on the glasses.

### Sound and settings on the storage chip

Sound is kept in the part of the storage chip that the stock firmware uses for its data, blocks 465
to 1003. io-local writes to no other block of this chip. Your own dashboards, the scripts of the
teleprompter and the to-do list are in blocks 996 to 999. The last four blocks hold the saved settings: Look
Around, Hold to open, Motion, Factory depth, Crown, Extra memory, Eye fit, the choice of dashboard, the rules for
notifications, and if there are agents to show. They also hold the compass, the alarms, the timers, what the clock needs after a
restart, the marks that the phone does not have yet, the last events, and a copy of the settings that the
batteries keep. The write waits three seconds after a change. Nothing is written in the first 75 seconds after a
start or during an update. The trial switches are never saved, so they are off after each start.

Brightness, picture distance and the other display settings are kept by Lens. Lens sends them to the
glasses each time it connects.

## The compass

The glasses have an MMC5603NJ compass chip at address 0x30 on I2C bus 1. Do not write to address
0x30 on bus 0. The driver of the status light is there.

The set-up takes about two minutes.

1. In Lens open Glasses, Maintenance, Compass and start the set-up.
2. Turn the glasses in your hand in all directions.
3. Put them on.
4. Face north, east, south and west when Lens asks. Use the Compass app of the phone beside you.

The glasses save the calibration, and Lens keeps a copy. If the glasses lose theirs, Lens sends its
copy. Lens also sends the difference between magnetic north and true north for the place where you
are.

You can put a known calibration back with a link that you open on the phone:

```
lens://compass-restore?c=-55,-225,-5&r=508&f=-360,828,-429&e=70
```

| Part | What it is | Unit |
|---|---|---|
| `c` | The centre, x, y and z | Tenths of a microtesla |
| `r` | The radius | Tenths of a microtesla |
| `f` | The direction in which the head faces | Thousandths |
| `e` | The error of the set-up. You can leave it out. | Tenths of a degree |

The numbers are an example from my pair. Do not use them on yours. The log of the glasses gives your
numbers after a set-up, in the lines that start with `[MAG]`.

The walking check compares the compass with the course of the phone while you walk. It takes twenty
walks of eight steady seconds. If they agree, Lens sends one correction of at most 15 degrees. The
check runs on a route on foot, or for 15 minutes from Maintenance. I have not yet seen it give a
correction.

## Battery and temperature

| When | What the glasses do |
|---|---|
| A battery is at 50 °C | They show a warning. It ends at 46 °C. |
| A battery is at 55 °C, or at -15 °C | They show a warning, close the microphone and stop charging. Eight seconds later the display goes dark. They start again by themselves at 50 °C or at -10 °C. Bluetooth stays on. |
| A battery is under 0 °C or over 60 °C | They do not charge that side. |
| A battery is at 4600 mV or more | They do not charge that side until it is at 4399 mV. |
| The batteries differ by more than 200 mV | They show a warning once. Both are still charged. |
| A battery is at 10% or less | They switch the display off. They restart when both are at 15%. |

A reading must come three times before the glasses act, except for the charging limits for
temperature. The tests check these rules as logic. I have not heated, cooled or overcharged the
glasses to see them act.

The glasses also answer the charging case and the charging cable. The cable works. I have no record
yet of an answer to the case.

Some chips in the glasses hold their settings only while a battery feeds them, such as how the batteries
charge. The glasses keep a copy and compare it at each start, about 90 seconds in, with the display on. Lens
shows the result in Maintenance, under "Settings the batteries keep". This section only reads. The glasses
put nothing back by themselves. It is not proven on the glasses.

Ship mode means that each battery cuts itself off, so that empty glasses do not drain further. Only a
charger then starts them. The firmware has it, but does not use it when a battery is empty. Lens has a button
to test it on the charger. The button is disabled, because the displays stayed dark after the test. It stays
disabled until a log shows that the displays come on at the first try after a start on the charger.

Lens has three battery trials in Maintenance: a slower processor while the display is off, a deeper rest while
folded, and deep sleep after 10 minutes folded. All are off at every start of the glasses. In the deeper rest the
radio sleeps between its events. An earlier trial of that sleep dropped the link in every test, so the link may drop
while the glasses are folded.

## Hosted apps

A hosted app is a script in an `.rpk` file. It runs on the phone, inside Lens. The glasses draw what
it sends and give it turns of the crown and presses. No code from an app runs on the glasses.

An app has no network until its manifest names a host and you switch that host on in Lens. Hosts in
China, hosts of RayNeo and TCL, and the large Chinese clouds are always refused. Lens has 11 of the
166 exports of RayNeo's `rapp`, so most apps made for the stock firmware do not run. An app can reach a device of
yours at home or over Tailscale after you type its address and switch it on. See
[examples/hosted/README.md](../examples/hosted/README.md).

## Mirror

The glasses can send a copy of what they show, so that you can watch it on your iPhone or computer and
make a video of it. It is off. You switch it on in Lens for 2, 5 or 15 minutes. Nothing on the glasses
can start it. While it is on, a ring with a dot is in the top right corner.

It ends by itself when the time is up, when you fold the glasses, when the phone is gone, when Lens does
not answer for 16 seconds, under 15% battery, when the glasses get too warm or too cold, and when an update
begins. It does not start in the first 75 seconds or during an update. With a relay you can watch it on
your computer: see [Mirror](../relay/README.md#mirror). Without one, use the screen recording of the iPhone.

The picture is one eye, 540 x 220 with 16 levels. Only rows that changed are sent, and all of them every
five seconds. Sound from the microphone always goes first. If the link is slow you get fewer pictures,
not late ones. Lens asks for 10 pictures a second at most. I expect 5 to 10 a second for the menu, and
3 to 6 when a full home page changes all at once. That is an estimate from the sizes. The log
has the real numbers in its `[MIRROR]` lines.

It costs battery, because the radio is busy. I have not measured how much. It has run only in the
simulator so far, not on the glasses.

## The link

If the link drops, the glasses start to advertise again and check that it worked. If it does not
work, they start the radio controller again, and after that they restart. They restart at most twice
until a phone has stayed for a minute, and only when the latch says that io-local starts again.

The glasses keep a record of the last 32 events: starts, lost links, restarts and the like. An event
is a time, a kind and one number. It has no text, names or addresses. The newest 15 are also saved
on the storage chip, not more than once a minute. The next start writes them in the log as `[LAST]`
lines.

The glasses also keep the last 20 ends of the link: when each came, the reason, and how long until the phone
was back. The log has them each time you read it. They survive a restart after a crash or an update. The
10-second hold of the crown and an empty battery clear them.

I have no proof yet that the recovery and these records work on the glasses.

## The log

A build made with `build-candidate.sh` does not hold the sentences of its log, which saves about
20 KB. A line leaves the glasses as a code and its values. The build writes the sentences to
`firmware/target/dual-10822/log-words/<name of the build>.json`. The relay reads that file and stores
the log as sentences. A published release carries the same file as `log-words.json`. For a build that you did
not make, the relay gets that file from the release on GitHub and checks its signature. Each line names its
build. The relay does not use the sentences of another build: without the right file it stores the codes,
marked `[log code, ...]`.

To read the log you need a relay. Ask for it on the desktop:

```bash
curl -X POST http://127.0.0.1:8460/api/glasses-log/ask
```

Lens sends the log the next time it asks the relay for news, if that is within ten minutes. The relay puts it in
`glasses-log.txt` in its data folder.

Crash messages, the first lines of a start and the `[LAST]` lines are always whole. A build without the
feature `log-codes` logs plain text.

## The extra memory

The glasses have 64 MB of memory that io-local does not use yet. The setting Extra memory keeps its
clock on, so that apps can use it later. It is on as it comes.

After the first 75 seconds of a start, the glasses look at the registers of the memory once and try
six words. If something is not as expected, the memory is not available until the next start. If this
check hangs, the next start switches the setting off. The clock is let go while the glasses are
folded or at rest, during an update, below 10% battery, and when the batteries are too hot or too
cold. This part is not proven on the glasses.

Lens has one test of the memory, in Maintenance under "Extra memory". It shows if the memory keeps its
contents while its clock is off. The setting Extra memory must be on and ready.

1. Choose how long the clock is off: 30 seconds, 10 minutes, 1 hour, or until you ask.
2. Press "Does the memory keep its contents with the clock off?". The glasses write a pattern to 1 MB and let
   the clock go.
3. Use the glasses or fold them. They count only the time that the clock is off.
4. Read the result in Lens. If you chose "Until I ask", press "Check the pattern now" first.

This test is not proven. Before it I read the registers, held the clock, tried six words and tested all 64 MB.
Those four steps passed on one pair, and they are no longer in the firmware. An earlier trial of this memory
hung the glasses, and only the 10-second hold of the crown brought them back. Nothing in io-local depends
on this memory. You do not need the test.

## Build and audit a candidate

You need the original stock update file for 1.0.8.22 from RayNeo, a zip. It is RayNeo's firmware, so
it is not in this tree and I cannot give it to you. The audit accepts only that one file and checks
its SHA-256. You also need Rust with the target `thumbv8m.main-none-eabihf`, `llvm-objcopy` and
Python 3. The build works offline, so get the crates first. Start at the top of the tree.

1. Add the target.

   ```bash
   rustup target add thumbv8m.main-none-eabihf
   ```

2. Get the crates.

   ```bash
   (cd io-local/firmware && cargo fetch --locked)
   ```

3. Build and audit.

   ```bash
   STOCK_ZIP=/path/to/the-stock-update.zip ./io-local/build-candidate.sh
   ```

The script builds the boot switcher and the firmware for the 1.0.8.22 layout. It packs them behind
the untouched stock image, makes the zip again and audits it. The zip and its audit report are in
`firmware/target/candidate/`. The part for an update through Lens is in
`firmware/target/dual-10822/`. The script never talks to the glasses. Each build has the date and
time in its name, so two builds are not the same byte for byte.

The audit (`tools/make_candidate.py`) fails unless: only `nuttx_ap.bin` and its manifest row differ
from stock; exactly the entry pointer and two call sites changed inside the stock image; the
io-local payload, radio blob and footer check out; and the trial latch is armed. A pass says that
the package is built as intended. It does not say that your glasses accept it or start it.

### Size

The slot for io-local on the glasses is 778,240 bytes. The last sizes in `tools/speed_baseline.json` are 687,468
bytes, with 43,432 bytes of RAM free. The working memory of the microphone and the frame of the mirror are in the
front of the update buffer, which only an update uses otherwise. So an update ends the mirror.

`firmware/Cargo.toml` sets the size: most crates have `opt-level = "z"`, the smallest code. The GPU crate has `3`. The others, such as the boot, storage and Bluetooth crates, stay at `s`. Do not
change the boot and storage crates to `z`, because part of their code runs from memory while the flash is busy.

A larger slot needs a full install again, because the radio image starts right after it.

`tools/speed_gate.sh` builds the firmware, draws each page on the computer, and compares size, free RAM and
drawing work with that file. It fails if something got worse. `--raise` saves the new numbers. It never talks to
the glasses.

### Where the code comes from

`firmware/` is [RayNeoOrange](https://github.com/std-microblock/RayNeoOrange) (MIT, see `LICENSE`)
imported at upstream commit `b6f5b93`, plus our changes. Compare `firmware/` with upstream at that commit to see
what differs.

To publish a build for people without a relay, see [RELEASING.md](RELEASING.md). `recovery/` is a recovery
program. I have run it in an emulator only, and nothing uses it.

## Tests

The tests that draw text need a Noto Sans `.ttf` file. Set `IO_LOCAL_TEST_FONT` to your copy. A
`.ttc` file does not work.

```bash
cd io-local/firmware
export IO_LOCAL_TEST_FONT=/usr/share/fonts/noto/NotoSans-Regular.ttf
cargo test --target x86_64-unknown-linux-gnu -p io-local-ui -p io-local-protocol -p io-local-shell \
  -p io-local-desktop-sim -p io-local-bt -p io-local-app-dashboard -p io-local-app-hub -p io-local-app-sdk \
  -p io-local-app-nav -p io-local-app-settings -p io-local-sensors -p io-local-hal \
  -p io-local-celt -p io-local-imu -p io-local-app-hosted -p io-local-layout -p io-local-display -p io-local-app-music \
  -p io-local-app-prompter

# Run this one alone. Its features clash with the others in one command.
cargo test --target x86_64-unknown-linux-gnu -p io-local-storage

# The relay's real transport against the real firmware responder (only the radio is replaced):
cargo build --target x86_64-unknown-linux-gnu -p io-local-desktop-sim --bin rnlink_stdio
cd ../.. && python3 -m unittest relay.test.rnlink_firmware_test

# The boot switcher's own machine code from the built candidate, on an emulated Cortex-M (about a minute):
python3 -m venv /tmp/uc && /tmp/uc/bin/pip install unicorn
/tmp/uc/bin/python io-local/tools/test_mux_10822.py
/tmp/uc/bin/python io-local/tools/test_latch_10822.py
```

```bash
# Lens's own glasses link code (Swift, built on the Mac) against the same responder:
./io-local/tools/test_lens_link.sh

# Every line of the log, coded by the firmware and put together again by the relay (needs Node):
python3 io-local/tools/test_log_codes.py
```

`test_lens_link.sh` runs the code that Lens uses to sign in, fill the dashboard and act on what the
wearer picks (`ios/Lens/Link/`) against the firmware's link code, shell and apps. It also runs the
sample hosted apps. It uses a scratch relay and a made-up microphone. It does not cover Bluetooth or
the real microphone.

`cargo run --target x86_64-unknown-linux-gnu -p io-local-desktop-sim --bin dashboard_png -- <dir>`
draws the views of the dashboard to PNG files with the simulator's renderer. `--bin menu_png --
<dir>` draws the menu and the settings. `--bin nav_png` draws the Navigation page. `--bin prompter_png -- <dir>` draws the teleprompter. `--bin made_png -- <dir> creator/test/golden.json --font
<file.ttf>` draws the dashboards in that file: the nine templates of the dashboard creator, one with every part for
music, and one with data cards.

`test_mux_10822.py` checks every boot decision (pending install, confirmed install, spent latch,
crash marker, missing or damaged payload, latch that does not stick, stuck flash controller) and
both hooks in the stock image. `test_latch_10822.py` checks the routines that erase and spend the
latch. The flash controller in both is a model of how the switcher drives it. The tests show that
the switcher agrees with itself. They do not show that the real chip agrees.
