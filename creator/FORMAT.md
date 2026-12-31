# Dashboards for the glasses: the format

Versions 1 to 3, 29 December 2026. A dashboard is a home page and, if wanted, a left and a right page. A person makes it with
`creator.html`, in Lens or in a browser. The glasses draw it from a few hundred bytes.

**State.** The firmware reads versions 1 to 3 (`io-local-layout`). Version 2 adds what the phone plays (section 3, "Music").
Version 3 adds data cards (section 3, "Data cards"). Lens takes all three too (`ios/Lens/Link/DashboardFiles.swift`).

`layout.mjs` is the reference. If this text and that file disagree, the file is right and this text has a mistake.

| Path | What |
|---|---|
| `layout.mjs` | Limits, check, packer, unpacker, `fit`. Used by the page and by the tests. No dependencies |
| `src/` | The page: `page.html`, `style.css`, `glass.js` (the picture), `editor.js`, `font.mjs` (made, see section 5) |
| `templates/` | The nine templates, as files a person could open |
| `build.mjs` | Puts `creator.html` together, and the same file into `ios/Lens/Resources/`. Never edit those two |
| `test/` | `node --test creator/test/`. `golden.json` has the bytes and checksum of each template, of `music-parts`, a layout with music in every way, and of `data-parts`, one with data cards |
| `tools/browser.mjs` | Uses the page in a headless Chromium and takes pictures |
| `tools/glyphs/` | Makes `src/font.mjs` from the glasses' font with the firmware's own rasteriser |

## 1. The screen

- 540 x 220 pixels. One colour, 16 levels.
- **Clear part:** x 56 to 484, y 12 to 212. Every widget lies wholly inside it.
- **Signs' corner:** x 406 to 484, y 12 to 44. No widget may touch it. The glasses draw the microphone or pause sign, a
  battery sign under 20%, a sign for a lost link, a bell for a missed alarm and a dim clock for old data there, on every
  page, last, over cleared pixels. A layout cannot remove, move or cover them.
- All places and sizes are whole numbers of pixels. There are no fractions in the file, in the bytes or in the preview.

## 2. The file (`.iodash`)

JSON, UTF-8, at most 32,768 bytes.

```json
{
 "format": 1,
 "name": "Clock and next",
 "pages": {
  "home": [
   {"kind":"clock","box":[56,12,176,64]},
   {"kind":"text","box":[56,100,428,28],"text":"{next.start} {next.title}","size":22,"when":"soon"}]
 },
 "when": {"soon":"next.in_min <= 10"}
}
```

- `name`: 1 to 20 characters from space to `~`.
- `pages`: `home` is needed and is not empty. `left` and `right` may be missing: the glasses then keep their own page there.
- `box`: `[x, y, width, height]`.
- `when` on a widget names a condition in `when` of the file. No `when` means always.
- **The order of the widgets matters.** It is the order the crown goes in, and the first urgent widget is the bright one.
  The creator writes them top to bottom, then left to right.
- A property at its default is left out. A key that is not known is an error in the check. `openFile` leaves it out.
- The file holds places, field names and the words the person typed. It never holds calendar entries, to-dos,
  notifications or any other data shown.

### Limits

| | Most |
|---|---|
| Bytes for the glasses | 1,984 |
| Widgets, all pages / one page | 48 / 32 |
| Conditions | 16 |
| Different texts | 48, each at most 64 bytes packed |

## 3. Widgets

`size` is 16, 19 or 22. `tier` is `quiet`, `text` (default) or `peak`. `align` is `left` (default), `center` or `right`.
Every widget is clipped to its box. "Line" is 20, 24 or 28 pixels for size 16, 19 or 22.

| Kind | Id | Least width | Height | Own properties | Draws |
|---|---|---|---|---|---|
| `text` | 1 | 24 | line x `lines` | `text` (needed), `size` 19, `lines` 1-8, `tier`, `align`, `icon`, `press` open:* | Words and fields. Wraps, then `...` |
| `clock` | 2 | 40 | 20-120 | `date`, `tier`, `align` | Stroke numerals; date beside it, size 19, 10 px away, Quiet |
| `number` | 3 | 40 | 20-120 | `field` number or time (needed), `tier`, `align` | Stroke numerals; a degree ring after `temp` |
| `countdown` | 4 | 40 | 20-120 | `field` number (needed), `far` time, `tier`, `align` | Minutes and "min". Over 10 minutes: the time in `far`, if given |
| `icon` | 5 | 16 | 16-64, square | `icon` (needed), `tier` | One icon |
| `line` | 6 | 16 | 2 | `tier`: `trace` (default) or `quiet` | A level line |
| `bar` | 7 | 40 | 8 | `field` number (needed), `max` 1-255 (100), `tier` | A bar |
| `ring` | 8 | 32 | 32-120, square | `field` number (needed), `max` 1-255 (100), `tier` | A ring; the number inside from 44 px |
| `list` | 9 | 120 | line x `rows` | `from` (needed), `rows` 1-8 (3), `size` 19, `style` plain/times, `skip_next`, `tier`, `press` tick/item | Events, to-dos, both, or agents |
| `live` | 10 | 90 | 20 x `rows` | `from` (needed), `rows` 1-3 (3), `tier`, `press` item | What runs now: agents, timers, notifications |
| `dayline` | 11 | 200 | 44 | `tier` | The day from 7 to 21 with its events |
| `rain` | 12 | 96 | 24-64 | `tier` | 12 bars, five minutes each |
| `turn` | 13 | 200 | 88 | `tier` | Arrow, distance, road (size 22, or 19 if 22 does not fit) |
| `focus` | 14 | 160 | 52 | `words`, `tier` | The next event, large. `words`: its time as words, not numerals |
| `weather` | 15 | 64 | 24 | `words`, `tier`, `align` | Icon and temperature; words if there is room for all of them |
| `notes` | 16 | 160 | line x (`rows` + 1 with `show_text`) | `rows` 1-5 (3), `size` 19, `show_text`, `skip_next`, `within` 0-255 (0), `tier`, `press` item | Notifications, a row each |
| `note` | 17 | 160 | 52 | `show_text`, `within` 0-255 (0), `tier`, `press` item | The newest notification, large |
| `music` | 18 | 160 | line x `lines` | `size` 19, `lines` 1-2 (2), `player`, `tier`, `press` item | Version 2. What the phone plays |
| `data` | 19 | 96 | 20 + line | `field` data (needed), `size` 19, `tier` | Version 3. A data card: its label, and one value under it |

- Size 16 and `live` cannot be `quiet`: small quiet words vanish in daylight.
- `style: times`, `skip_next` on a `list`: only for `today` and `agenda`. `press: tick`: only for `today` and `todos`.
- Icons: sun 1, moon 2, partly 3, cloud 4, rain 5, snow 6, calendar 7, timer 8, bell 9, mic 10, pause 11, battery 12,
  linklost 13, todo 14, spark 15, left 16, right 17, sky 64 (the weather now). The ids are in `ICONS`; the shapes are `Glyph::ALL` in
  `io-local-ui/src/stroke.rs`.
- Presses: tick 1, item 2, open:agents 3, open:cards 4, open:reminders 5, open:agenda 6, open:navigation 7,
  open:notifications 8 (`PRESSES`). A press with nothing chosen always opens the app menu.

### Notifications

- The glasses get these from the phone directly and keep the newest 20 themselves
  (`io-local-app-dashboard/src/history.rs`, `Notice`: app 16 bytes, from 40, body 240, minute). One that goes from the
  phone goes from the glasses too. Lens has no part in it.
  So Lens cannot show the owner's real ones in "My day right now".
- A row is `app - from` and the age at the right. An empty app is left out. A filled mark is new, an open ring is seen.
- **What a notification says is hidden unless `show_text` is on.** It is off by default. No text field has it, so no other
  widget can show it. With `show_text`, `notes` gives the newest one a second line, and `note` shows it under the sender.
- `within`: only those at most this many minutes old. 0 is any age. `skip_next` on `notes`: leave out the newest.
- Never a hole: "No notifications" when there are none, "Nothing new" when all are older than `within`, "Nothing earlier"
  when only the newest is left out.
- `press: item` opens the Notifications page at that item.

### Music

- Version 2. The iPhone itself tells the glasses what plays, in any app (`io-local-bt/src/ams.rs`). Lens has no part in it, so
  Lens cannot show the real song in "My day right now".
- `lines: 2`: a sign and the title, and the artist at size 16 under it. `lines: 1`: `Title - Artist`. The sign says what it
  does now: a triangle while it plays, two bars while it is paused.
- `player`: the name of the app at the right, size 16. It is left out if it needs more than a third of the width.
- Never a hole: "Nothing playing" when nothing does. Nothing at all is drawn while the phone is not linked. To hide the
  widget, use the condition `music.title present`.
- A song without a title has the name of its app as its title.
- `press: item` opens the Music page.
- The glasses keep 64 bytes of the title, 48 of the artist and the album, 24 of the app. A longer one ends in `...`.
- The place in the song is not a field: it would mean a new picture every second.
- **The glasses ask the phone for music only while a dashboard in use has something of it.** One without it costs nothing.

### Data cards

- Version 3. There are three, `data.1` to `data.3`. You set up each one in Lens, with a label and an `https` address, and
  Lens fetches one value from there (`ios/Lens/Link/DataCards.swift`), every five minutes at most.
- The file and the glasses know only which of the three it is. The address is never in the file, so a dashboard that you share
  does not have it.
- The label is at size 16, at most 16 letters. The value is under it, at most 20.
- An old value gets a small clock at the right of the label.
- Never a hole: "Set up in Lens" for a card with nothing in it, "No value yet" before the first value.

## 4. Fields and conditions

Text may mix words and `{field}`. **If one field in a text is not known, the whole text is not drawn.** Times are written
as `9:41`. Until the glasses know the time, `time` is `--:--` in a text, `date` is not known, and a comparison with `time` is
false.

| Field (id) | Type | Meaning |
|---|---|---|
| time 1, date 2, weekday 3 | time, text, text | `Tue 14 Oct`, `Tue` |
| next.title 10, next.start 11, next.in_min 12, next.in 13, next.due 14, next.leave 15 | text, time, number, text, text, time | The next event today that has not begun. `next.in`: "in 1 h 5 min". `next.due`: "11:30", or "6 min" from 10 minutes on |
| then.title 16, then.start 17, events.left 18 | text, time, number | The event after it; how many are left |
| todos.count 20, todos.line 21, reminder 22, reminder.late 23 | number, text, text, flag | `todos.line`: "3 to-dos", missing at none |
| temp 30, sky 31, sky.icon 32, rain.in_min 33, sunset 34, place 35 | number, text, icon, number, time, text | |
| agents.waiting 40, agents.line 41, agent.needs 42, agent.what 43 | number, text, text, text | `agents.waiting` is 0, not missing, when none waits and the phone is connected |
| battery 50, phone.battery 51, linked 52 | number, number, flag | |
| card 60 | text | The last card |
| nav.distance 70, nav.road 71, nav.trip 72 | text | Missing without a route |
| timer.in_min 80, timer.name 81 | number, text | The timer that ends first |
| notifications.count 90, notifications.new 91, notifications.line 92 | number, number, text | Kept (`notices().len()`); not looked at yet (`unread()`); "3 new", missing at none |
| notification.app 93, notification.from 94, notification.age 95, notification.age_min 96 | text, text, text, number | The newest one. Age: "now", "2 min" |
| today 100, agenda 101, todos 102, agents 103 | list | Only for `list` |
| live.all 110, live.agents 111 | live | Only for `live` |
| music.title 120, music.artist 121, music.state 122, music.app 123, music.playing 124, music.album 125 | text, text, text, text, flag, text | Version 2. Missing when nothing plays. `music.state`: "Playing", "Paused". `music.playing` is 1 while it plays, and 0 while paused |
| data.1 130, data.2 131, data.3 132 | data | Version 3. Only for `data`. Not in a text, and not in a condition |

A condition is one test, or two joined by `and`: `field <= n`, `> n`, `>= n`, `== n`, `field missing`, `field present`.
`n` is 0 to 65535. A time is in minutes after midnight. A comparison with a value that is not known is false. Examples:
`notifications.count > 0`, `notification.age_min <= 30` for "the newest is at most 30 minutes old", `music.playing == 1` for
"music is playing" and `music.title present` for "music is playing or paused".

## 5. Sharp text

Small letters on the glasses were soft once. The cause is known and is in the firmware's source
(`io-local/firmware/crates/`):

- Letters are copied with a smoothing filter. A letter between two pixels is spread over both
  (`FilterMode::BiLinear` in `io-local-gpu/src/canvas.rs`). The cure is `snap` in `draw_text_scaled`,
  `io-local-gpu-backend/src/backend.rs`: text at its
  own size starts on a whole pixel, stands on a whole row, and each letter is a whole number of pixels from the start.
- That cure works only at scale 1. Scaled text is resampled and soft (`select_raster_bucket`, `backend.rs`).
- Lines and numerals are **not** moved to whole pixels, and the offset for depth can be half a pixel (`sync_offset`,
  `backend.rs`).

So the format does this:

1. Text is 16, 19 or 22 px and nothing else. It is never scaled or turned.
2. The letters stand on row `y + 15`, `+ 18` or `+ 21` for size 16, 19 or 22. `draw_text` takes the middle of the line:
   pass `baseline - 0.3615 x size`.
3. A line is a box with whole edges and is 2 px thick at least. Its middle passes between two rows, so it covers two rows exactly.
4. Numerals of height `h`: stroke `s = max(2, floor((190 h + 9000) / 4000))`. The shape is `h - s` tall and starts `s / 2`
   inside the box, so all light is in the box. Each digit starts on a whole pixel.
5. **A created dashboard is drawn at depth 0, or at a depth that moves it by whole pixels.** The firmware must see to it.

The display driver itself widens an update to even rows (`present_eye_rows_async`, `io-local-display/src/driver.rs`), and grey is rounded to 16
levels without dithering (`DitherMode::Round`, `io-local-firmware/src/main.rs`). A layout need not care about either.

The preview follows the same rules. It draws the font's own letters, made by the firmware's rasteriser, at a whole-number
zoom of the screen's own pixels, without smoothing. The widths it measures with are the font's (`SourceHanSansCN_Regular.ttf`
from the glasses, 1,000 units an em).

`src/font.mjs` holds pictures of 95 letters of that font in three sizes. The font is Adobe's Source Han Sans, under the SIL
Open Font License 1.1.

## 6. The bytes

Little-endian. In this order: header, pages, widgets, conditions, strings. The length must fit exactly.

**Header, 32 bytes:** `44 4C` ("DL"); version 1, 2 or 3; 0; number of pages, widgets, conditions, strings (1 byte each); bytes of
all strings (u16); 0 (u16); name, 20 bytes, filled with 0.

**Page, 4 bytes:** which (home 0, left 1, right 2), first widget, number of widgets (not 0), 0. Pages come in that order and
cover all widgets without gaps.

**Widget, 16 bytes:**

| Byte | Content |
|---|---|
| 0 | Kind |
| 1 | Bits 0-1 size (16, 19, 22 = 0, 1, 2); 2-3 tier (trace, quiet, text, peak); 4-5 align (left, center, right); 6-7 zero |
| 2-3, 4, 5, 6-7 | x (u16), y, height, width (u16) |
| 8 | String, 255 for none |
| 9 | Field (`field` or `from`), 0 for none |
| 10 | Condition, 255 for always |
| 11 | Press, 0 for none |
| 12 | Icon, 0 for none |
| 13 | Flags: 1 `date`, 2 `words`, 4 `skip_next`, 8 `show_text`, 16 `player` |
| 14 | `rows` or `lines`, else 0 |
| 15 | `max`; or `within`; or the field id of `far`; or 1 for `style: times`; else 0 |

**Condition, 8 bytes:** two tests of field, comparison, value (u16). Comparisons: `<=` 1, `>` 2, `>=` 3, `==` 4, missing 5,
present 6. A second test of four zeros is none.

**String:** length (1 to 64), then the bytes 0x20 to 0x7E, without braces. `01 id` stands for a field.

Every byte a kind does not use has the value above for "none". Anything else is refused. A CRC-32 (as in ZIP) goes with the
bytes over the link and into storage; it is not part of the layout.

**Versions.** An id is never used again for something else. A new id, or a new meaning, is a new version. The glasses refuse
a version they do not know. A packer writes the lowest version that can hold the layout. Bytes that say version 1 and hold
an id of version 2 (kind 18, fields 120 to 125) are refused, and so are bytes that say 1 or 2 and hold an id of version 3
(kind 19, fields 130 to 132).

## 7. The check

`validate` returns all that is wrong, each with page, widget and words for the person. It runs on every change, before
saving, before sharing and before sending. A layout that fails goes nowhere. Lens checks the header and the length once more.
The glasses must check all of it again: `unpack` does what they should. `fit` gives the nearest box a widget may have;
every drag, resize and typed number goes through it, so a widget stops at the edge and beside the signs.

**Only warned about,** on seven sample days and today's: things that overlap, words cut short, more than one bright thing,
more than 7% light, more than 6 rows or 20 pieces of text on a page, a home page that is empty on some day, and too much to draw.

### Too much to draw

The command buffer has 12,288 words for an eye (`GPU_CMD_WORDS`, `io-local-gpu/src/lib.rs`). Measured through the real
encoder: empty frame 30; a text 22 and about 24 a letter; a line 54; a circle 106; a dot 74; numerals 80 to 364 a digit;
icons 160 to 808. The creator adds up what is drawn and warns from 9,216, which leaves a quarter for banners. This is not in
the check, because the worst case by limits alone would refuse a copy of today's home. Of the templates, "Focus + list" is the
fullest: 8,474 on the busy day, 11,638 with long titles. **The firmware must survive an overflow.**

## 8. Brightness

One thing is at Peak. If a widget shows something urgent, the first such widget in the file is drawn at Peak: an event in
10 minutes or less, an agent that waits, a late reminder or to-do, a turn within 99 ft. A notification alone is not urgent.
Everything else keeps its tier.

## 9. For the firmware

### Must do

- Keep today's home as layout 0. It does not go through this format, cannot be deleted, and is used if a layout fails.
- Check every byte as in section 6, then draw as in sections 3, 5 and 8. Test against `test/golden.json`.
- Draw the signs last, on every page.
- Have something for an overflow (`had_overflow`): flush part of the frame, or leave out widgets from the end, or go to layout 0.

### To the glasses

App tag `0x05` on the application channel, parts of at most 440 bytes: list, part, preview (shown, not kept), going (still
wanted), over, store, delete, rename, use. The messages and their answers are in `io-local-layout/src/link.rs`; Lens's side is
`ios/Lens/Link/DashboardWire.swift`. An answer says done, busy, send again, or refused with a reason and the widget's number.

### Decided

1. Storage: blocks 996-999, eight layouts, beside the scripts of the teleprompter. Settings key 11 for the one in use (the slot, and whether it is trusted).
2. Presses open the agents or one agent, Live for a card, the to-dos, the day, the notifications, and the driving screen or the
   Nav app for a route.
3. The age of a notification is counted from when the glasses are on. After a day it says `1 d+`.
4. Notifications stop being new only when their page is opened.
5. A 12-hour clock without AM or PM, as on the built-in home.
6. `focus` shows only the next event to begin.
7. Accented Latin letters are drawn plain. Other letters outside ASCII are left out.
8. Each widget is laid out again only when what it shows changes; a frame is sent whole. Over 60 ms for one eye, five times
   running, switches the dashboard off.
9. A preview is marked by a short dim line at the bottom. It ends when Lens says so, when the link drops, or after 60 s without
   a word from Lens.
10. If the weather, the calendar, the to-dos, the agents or the battery of the phone are on the dashboard and are old, a small dim
    clock shows with the signs.

## 10. Lens and the page

The page is a file in the app, in a web view that can reach nothing (`ios/Lens/Link/CreatorPage.swift`). It talks to Lens only
through the message `lens`, and each message has an answer:

| `do` | With | Answer |
|---|---|---|
| ready | | `{preview}`: whether the glasses can show a preview |
| list / load | - / id | `[{id, name, text}]` / text |
| save | id or null, text | id |
| rename / delete | id, name / id | |
| draft / getDraft | text / - | - / text |
| share / import | name, text / - | - / text, or null |
| send | name, bytes (base64) | `{shown, message}`; both empty when the sheet was closed |
| preview | bytes (base64), page (0 home, 1 left, 2 right) | `{shown, message}` |
| data | card (1 to 3) | Opens the set-up of that data card |
| tap | | A small tap in the hand |

Lens calls `lensOpen(text)` for a file opened from outside, `lensLive(on)` when a preview can begin or is to stop, and `lensDay(day)` with today's data. The day stays in the page's
memory and is checked there like any other input.

## 11. What changed from the three studies

- **Format study.** Kept: the header, 16 bytes a widget, the limits, conditions, strings. Dropped: `box`, `chips`, `battery`
  (text, bar and ring do it), row templates in lists, motion in the file (the renderer decides), stroke width (follows from the height), the hosted icons
  (only the glasses' own), and the cap on cost, for the reason in section 7.
- **Editor study.** Added: `weather`, `live`, `focus`, the clock's date, `far`, icon and lines in a text, `skip_next`. Changed:
  no grid of 8 pixels. Dragging is free, on whole pixels, and snaps to edges, corners, middles, widgets and baselines.
- **Widget study.** Its shelves and budgets are warnings. Its rules on tiers, small quiet words and boxes are in the check.
  It had left out what notifications say; that is in now, off by default.
