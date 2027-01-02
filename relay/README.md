# The relay

The relay is a program that runs on your Linux desktop. Lens sends it what the glasses hear. The relay turns
the sound into text with a local Whisper server and asks a language model for answers, live notes and
write-ups. It keeps your meetings, to-dos and voices on that computer.

Read this if you want to run a relay. Lens can also work without one: see
[Two ways to run it](../README.md#two-ways-to-run-it).

## Set it up

You need Node 22.18 or later, [Tailscale](https://tailscale.com) and `python3`. You also need the server of
whisper.cpp, or one that answers the same requests (`/inference` and `/health`), on `127.0.0.1:8178`. For
another address set `GLASSES_WHISPER_URL`. The Claude sign-in with `ant auth login` needs the `ant` program.
An API key does not. Lens sends WAV files, which the relay reads itself. For any other kind of sound file it needs
`ffmpeg`.

1. Start your Whisper server.
2. Get the packages. Start at the top of the tree.

   ```bash
   cd relay && npm ci
   ```

3. Give the relay your Claude key. Make the file `~/.config/glasses-relay/env` with mode 600, and put this
   line in it. Or sign in with `ant auth login`. For another provider, do the steps in
   [Choosing the AI](#choosing-the-ai).

   ```
   ANTHROPIC_API_KEY=...
   ```

4. Install the service. The unit file expects this tree in `~/Projects/glasses`. If yours is somewhere else,
   change `ExecStart` in the copy before the second line.

   ```bash
   mkdir -p ~/.config/systemd/user && cp glasses-relay.service ~/.config/systemd/user/
   systemctl --user enable --now glasses-relay
   ```

5. Put the relay on your tailnet. You do this once.

   ```bash
   sudo tailscale serve --bg --https=8460 http://127.0.0.1:8460
   ```

6. Ask the relay how it is.

   ```bash
   curl -s http://127.0.0.1:8460/api/health
   ```

7. In Lens open Settings, "What thinks for Lens", and choose "My own relay".
8. In Lens open Settings and type the address of your relay, such as `https://relay.example.ts.net:8460`.
   Press Check, then Save.
9. If you want names on what people say, get the voice models. See [Voices](#voices).

The relay listens on `127.0.0.1:8460` only. `GLASSES_RELAY_PORT` names another port. `tailscale serve` puts it on
your tailnet and tells it who calls. Over the tailnet the relay answers only the owner of the node. A program that
runs on the same computer can call it without a sign-in.

## After a change

```bash
node --check relay/server.mjs
systemctl --user restart glasses-relay
journalctl --user -u glasses-relay -n 20 --no-pager
```

While the relay restarts, Lens keeps what it could not send and sends it when the relay answers again. It gets no
card and no answer for those sentences. Cards, reminders, timers and answers that are ready and wait for the phone are
lost. What still waits for the model is in `waiting.json` and is done after the restart. Do not restart during a meeting.

`npm test` runs `shared/prompts/check.mjs` and then the tests. They use a made-up Whisper and made-up models.
Some of them need the settings core, so run `cargo build` in `control/` first.

## Choosing the AI

With nothing set, the relay uses Claude. To use OpenAI, Google Gemini, or a model on your own computer:

1. Put the key in `~/.config/glasses-relay/env` (mode 600), as `NAME=value`. The relay reads keys from its
   environment only. It refuses to use a `local.json` with a key in it.

   | Provider | `provider` | Environment |
   | --- | --- | --- |
   | Claude | `anthropic` | `ANTHROPIC_API_KEY`, or `ant auth login` |
   | OpenAI | `openai` | `OPENAI_API_KEY` |
   | Google Gemini | `gemini` | `GEMINI_API_KEY` |
   | Ollama, LM Studio, llama.cpp, or anything else that speaks OpenAI's Chat Completions | `compatible` | `GLASSES_AI_BASE_URL`, unless `baseUrl` is in `local.json`; `GLASSES_AI_API_KEY` if the server wants a key |

2. Make `local.json` beside this file with an `ai` part. `local.example.json` has one example for each. Take only
   the `ai` part unless you also use the old Bluetooth path.

       { "ai": { "provider": "openai", "models": { "smart": "...", "fast": "..." } } }

   `smart` writes answers, translations and write-ups. `fast` does cards, sorting and web searches, and it has to
   answer within 8 seconds. `draft` is optional, for Hindi and Marathi while they are being said. Without `fast`,
   `smart` does everything. The relay has no list of models, because they change. Current names are at
   [OpenAI](https://developers.openai.com/api/docs/models) and [Google](https://aistudio.google.com/docs/models),
   and `ollama list` shows your own. For Claude the relay has a model for each. `GLASSES_MODEL`,
   `GLASSES_QUICK_MODEL` and `GLASSES_DRAFT_MODEL` in the environment name others, and count before `local.json`.
3. Run `npm run check-ai`. It sends each model one short question with nothing of yours in it, and says what is
   wrong if it fails. A paid provider charges for it. The relay never runs it by itself.
4. Run `systemctl --user restart glasses-relay`.

If a setting is wrong, the relay still runs, but everything that needs the model says what to fix. It does not fall
back to another provider.

Other settings in `ai`, all optional. The last five, from `search` on, are not for Claude. If one of them is set with
Claude, the relay calls it a wrong setting.

- `use`: another provider or model for one purpose: `cards`, `ask`, `translate`, `notes`, `summaries`, `memory` or
  `agents`. For example, `"use": { "cards": { "provider": "compatible", "baseUrl": "...", "models": { ... } } }`
  keeps the cards on your own computer. With the same provider, say only what is different.
- `assistant`: the name it goes by. It is `Claude` with Claude and `Assistant` otherwise. The wake phrase starts as
  "Hey" and that name, until Lens sends another. If Lens already has a phrase, change it there.
- `search`: `true` lets OpenAI or Gemini search the web. It is off at first, because both ask for something the
  glasses cannot do: OpenAI wants its sources shown as links, and
  [Google's terms](https://aistudio.google.com/docs/terms) want its search suggestions shown with the answer and the
  answer left unchanged. The relay shows a short answer alone. Read the terms and decide for yourself.
- `quickEffort`: how hard to think where speed matters. OpenAI starts at `low` and Gemini at `minimal`. Some models
  take `none`. A `compatible` server is told nothing unless you set this.
- `quickSeconds`: how long a card may take: 8, or 20 for `compatible`.
- `maxOutput`: the most tokens for one answer, thinking included: 32000, or 8192 for `compatible`.
- `maxInput`: the most characters to send at once. Longer text loses its middle. Set this for a local model. A day's
  write-up can send several hundred thousand characters, and a server with a small context can drop the start, where
  the instructions are, without saying so.

### What works with which

Only Claude has been used for real. The other three are tested **only against made-up servers**, written from the
providers' documentation in December 2026. I had no key to try them with.

| | Claude | OpenAI | Gemini | Compatible |
| --- | --- | --- | --- | --- |
| Tried for real | yes | no | no | no |
| Cards, answers, translation, notes | works | works | works | works; quality is up to the model |
| Web search | works | works with `"search": true` | works with `"search": true` | not supported |
| Sorting a question (tools) | works | works | works | works; in words if the model has no tools |
| Write-ups of meetings and days, briefing, nudges (JSON) | works | works | works | works; JSON mode or plain words if there is no schema |
| Long write-ups (streaming) | works | works | works | works |
| Rules kept ready between requests (caching) | works | works without the relay's marker; up to OpenAI | works without the relay's marker; up to Google | up to the server |
| How hard to think | works | works; left out if the model refuses it | works; left out if the model refuses it | only `quickEffort` |
| Another model when one cannot answer | works | not supported | not supported | not supported |

- Without web search, a question that needs it is answered from what the model knows, and the answer starts with
  "Not looked up:". A card that needs it is not shown.
- With every provider but Claude, JSON is checked, and asked for once more if it does not fit.
- When a model refuses one of these extras, the relay goes on without it and says so once in the log.

### Where your words go

The provider that you choose gets the text of what the glasses hear.

- Sound is turned into text by your Whisper server, on this computer unless you set `GLASSES_WHISPER_URL` to another
  one. The recordings and the voiceprints are never sent to a provider.
- The provider gets text:
  - what was heard, with the names of the people you have named. With cards on, this is each sentence with up to 39
    before it and the cards already shown. Live notes and write-ups send the transcript.
  - your questions, and with each question the town and the weather your phone last reported, if they are less than
    three hours old. A question on the Ask page also takes the earlier questions and answers of that conversation with
    it, at most eight and 6,000 characters.
  - lines to translate, with the few before them.
  - for a question about the past: write-ups of days, open to-dos, moments you marked with your notes, and lines of
    the transcripts.
  - for the write-up of a day: the transcripts of that day, with the titles and write-ups of the meetings you recorded.
  - for to-dos, the briefing, nudges and the lines before a meeting: earlier write-ups and to-dos.
  - what a coding agent's terminal shows, at most the last 6,000 characters.
  - your `profile.txt` and your vocabulary, with many of these.
- Text marked as television, radio or a recording is left out of cards, notes and write-ups. It is sent when you ask
  about something you watched or listened to. The relay needs some time to recognise a broadcast, so the first
  sentences of one can be sent.
- Calendar entries are not sent. They are matched on this computer. What is said aloud about a meeting is sent like
  anything else.
- The list of Apple Reminders that Lens gives the relay is not sent. The relay's own to-dos are, as said above. See
  [To-dos and Apple Reminders](#to-dos-and-apple-reminders).
- When a card or a question needs the web, the provider does the search. The relay contacts no search engine.
- The relay asks OpenAI and Google not to store the requests (`store: false`). They still keep logs for a while to
  look for abuse: see [OpenAI](https://developers.openai.com/api/docs/guides/your-data) and
  [Google](https://aistudio.google.com/docs/terms).
- **With Gemini's free quota, Google uses what you send to improve its products, and people may read it.** That is
  other people's conversations too. Use a project with billing on.
- With `compatible` at an address on this computer, nothing leaves it, as long as the server runs the model itself.
  Ollama can also pass requests to models in its cloud. `use` can still send one purpose elsewhere. For the log of
  the glasses the relay can also contact GitHub: see [The log of the glasses](#the-log-of-the-glasses).
- Plain `http://` is accepted only for your own machine and network. The key and the text go to the address you set
  and are not sent on to another if the server redirects.

## What is kept, and where

The data folder is `~/.local/share/glasses-relay/`. What is in it is private. Do not paste it into logs or bug
reports.

| What | Where |
| --- | --- |
| Meetings with their write-ups, and the transcript of the day, one JSON file each. The audio is not kept. | `meetings/` |
| Write-ups of days, weeks and months, the morning briefing, and what you answered to nudges | `memory/` |
| Moments you marked: the time, and the words of a note | `marks.json` |
| Open to-dos, and those ticked off in the last month | `todos.json`, `todos-done.json` |
| Upcoming Apple Reminders, as Lens last sent them | `reminders.json` |
| Calendar entries, weather with the town, and the battery of the phone, as Lens last sent them | `dashboard.json` |
| The last question and its answer | `last-answer.json` |
| What waits for the model: lines for cards, look-ups, reminders, to-dos and notes | `waiting.json` |
| What your corrections taught about television and radio: numbers and voice ids, no words | `media.json` |
| Voiceprints | `voices.json` |
| The wake phrase | `wake-phrase.txt` |
| Names and terms you typed in Lens | `vocabulary.txt` |
| A few lines about you, for the model. You write this file yourself. It is optional. | `profile.txt` |
| The coding agent you last spoke to | `last-pane.txt` |
| Settings of the glasses, and what the relay knows of their firmware | `glasses-control.json` |
| The log of the glasses, and the words for it | `glasses-log.txt`, `glasses-logs/`, `log-words/` |
| The journal of Lens, the last 4,000 lines | `phone-log.txt`, `phone-log.json` |
| Backups of the glasses. They hold pairing keys. | `backup/` |
| The voice models, the unpacked firmware package and the road database | `models/`, `firmware/`, `roads/` |

`GLASSES_DATA_DIR` names another data folder. The transcripts of all-day listening stay until you delete them. With
`GLASSES_AMBIENT_DAYS=30` the relay deletes each one 30 days after it ended. The write-ups stay.

## Files

| File | What it is |
| --- | --- |
| `server.mjs` | The service. |
| `agents.mjs`, `orca.mjs`, `approvals.mjs` | Coding agents in Herdr, those in Orca and on its servers, and which key answers what they ask. |
| `llm.mjs`, `llm-config.mjs`, `llm-http.mjs`, `llm-claude.mjs`, `llm-openai.mjs`, `llm-gemini.mjs` | The one way the relay asks a language model anything, and one file for each way of asking. |
| `marks.mjs`, `media.mjs`, `own.mjs`, `voices.mjs` | Marked moments, television and radio, which words are the wearer's, and voices. |
| `turns.mjs`, `work-queue.mjs`, `handover.mjs` | Sentences gathered into a turn, the work that waits for the model, and what waits for the phone. |
| `nonspeech.mjs` | Clicks, typing and other sounds that are not speech, kept out of the transcript. |
| `live-first.mjs`, `live-timing.mjs` | Translation: the words before the translation, and how long each stage takes. |
| `release-words.mjs`, `glasses-log.mjs` | The words for the log of the glasses, and the log made readable. |
| `../shared/prompts/` | The prompts and small rules that the relay and Lens without a relay both use. `prompts.json` has the prompts, `rules.mjs` the rules, `media.mjs` the rule for television and radio, and `vectors.json` what each rule must give. The relay does not start without this folder. |
| `glasses-relay.service` | The user unit for systemd. |

`shared/prompts/VERSION` has the version of the prompts and rules, 1.5.0, and a hash. The relay writes both in its log
when it starts. If you change a prompt or a rule on purpose, raise the number and run
`node shared/prompts/check.mjs --write`.

## The old Bluetooth path and road lines

The old Bluetooth path from this computer to stock glasses (`rnlink_transport.py`) needs the address of your
glasses and six bytes that name this computer to them. Copy `local.example.json` to `local.json` and put them
there, or set `GLASSES_BLE_ADDRESS` and `GLASSES_BLE_PHONE_ID`. Git ignores `local.json`. Lens does not use
this path.

`GET` and `PUT /api/glasses/settings` (also `/config`) read and change the settings that the relay keeps for the
glasses. `PUT` also tries to write them to the glasses over this path. `GET /api/glasses/firmware`, `POST .../check` and `POST .../install` show the state of the firmware and
check it. An install from this path is locked. To install io-local, use Lens or `io-local/tools/install_trial.py`.

Road lines for the glasses' driving map (`GET /api/roads?lat=&lon=&radius=`) come from a local OpenStreetMap
database, `~/.local/share/glasses-relay/roads/roads.db` (`GLASSES_ROADS_DB` overrides the path). To rebuild it:

    cd ~/.local/share/glasses-relay/roads
    curl -fLo src/region-latest.osm.pbf https://download.geofabrik.de/<your region>-latest.osm.pbf
    venv/bin/python -I <this repo>/relay/tools/import_roads.py src/region-latest.osm.pbf roads.db

The venv only holds pyosmium (`uv venv venv && uv pip install --python venv/bin/python osmium`). The relay picks up
a new database without a restart.

## Voices

Before Whisper is given a recording, Silero VAD says whether anyone speaks in it; a recording with no speech
is not transcribed, because Whisper writes a sentence for music and noise all the same. Speech is then matched
against the voices the wearer has named, so lines can carry who said them. All of this runs on this machine's
processor through `sherpa-onnx-node` (`voices.mjs`, `voices-worker.mjs`); nothing about a voice is sent anywhere.

`./fetch-voice-models.sh` downloads the two models into `~/.local/share/glasses-relay/models/` and checks
their sums. Without them the relay starts and works as before, with one line in the log saying voices are off.
`GLASSES_VOICE_MODELS` points somewhere else; `GLASSES_VOICE_THREADS` (default 4) is how many threads the
speaker model may use.

Voiceprints are kept in `voices.json` in the data folder (mode 0600). They are biometric data: they are never
logged and no route returns them. The log has names, scores and timings only.

- `GET /api/voices` gives `{ ready, voices: [{ id, name, known, me, clips, seconds, lastHeard }] }`.
- `POST /api/voices/enrol?name=Sam[&me=1][&id=...]` with 10 to 40 seconds of one person talking.
- `PUT /api/voices/<id>` with `{ name?, me?, mergeInto? }`; `DELETE /api/voices/<id>`.
- `POST /api/proactive?known=1` and, for all-day listening, `POST /api/meetings/<id>/audio?known=1` keep
  only what a named person said. Anything else, the television included, is dropped and not kept.

The glasses mark the speech that is loud enough to be the wearer's, and the phone sends the marks with the sound.
A sentence that is plainly marked is the wearer's, whatever the voiceprint says. The relay also learns the
wearer's voice from such sentences (`own.mjs`).

With "Mark my own voice" on in Lens, the glasses also mark where their bone-conduction pickup heard the wearer
speak, and the phone sends those marks as `bone=` beside `own=`. The pickup is not proven yet, so it does not decide
who spoke. The relay writes what it marked in its log, beside the loudness, and changes no name because of it.
`PICKUP_DECIDES` in `own.mjs` is `false`. The voice is never learnt from these marks.

The thresholds in `voices.mjs` were measured on 19 real speakers reading aloud (9 English from LibriSpeech,
10 German from Multilingual LibriSpeech; 268 clips of 3 to 8 seconds). Against a profile made from four
clips, no other speaker scored above 0.53 and the right speaker fell below 0.55 in 1 clip in a hundred
(2 with noise added at 10 dB, 6 to 7 when cut to 1.5 or 2 seconds). A voice is given a name at 0.55 or more, and only if it
is 0.08 more like that person than like any other named person. Two single clips of different people reached
0.60 in none of 33,481 pairs, which is the line for counting an unnamed voice as one heard before. These are
clean recordings of people reading: a noisy room, a far microphone and overlapping talk will do worse.
Synthetic voices (espeak-ng) are not told apart by the model at all and say nothing about people.

## Asking, keeping and approving

`POST /api/ask` with `{ question, talk }` takes one thing said to the glasses and answers
`{ answer, from, when }`. The quick model sorts it while the plain answer is already being written, so a
plain question takes no longer than before. `talk` is optional. It has the earlier turns of the conversation, oldest
first, as `[{ question, answer }]`. The relay uses the last eight, at most 6,000 characters, and keeps none of them.

- `from: "general"`: answered from what the model knows.
- `from: "memory"`: a question about the wearer's own past ("what did Dana say about the deadline"). It is
  answered only from what this machine kept: the days already written up (the last 14 unless a day was
  named, 31 at most), the open to-dos, the moments you marked, and the transcript lines that carry the words asked
  about, at most 30,000 characters in all. What an unnamed voice said in an all-day record is left out once voices are
  named, as it is from the day's write-up. The answer ends with when it was said, `(Tue 2:14 PM)`, and
  `when` is that moment as ISO 8601, or `""`. What is not there is answered `Not in what I heard.`
- `from: "web"`: needed looking up today. Without web search it is `general`, and starts with "Not looked up:".
- `from: "capture"`: "note buy stamps", "make a note to …", "remember to …", "remind me to …", "add … to my list",
  "to-do …" put a to-do on the list the glance screen reads (`from: "said"`) and answer `Added: …`; the reply then also
  carries `captured: { title, due }` (`due` ISO 8601 or `null`). Only those openings do this
  (`isCapture` in `shared/prompts/rules.mjs`): "remember when we …?" is a question. Something already on the list is not
  added again and comes back without `captured`.
- `from: "timer"`: "set a timer for ten minutes", "timer 3 minutes pasta", "cancel the timer". Worked
  out from the words alone (`timerSaid` in `shared/prompts/rules.mjs`), with no call to the model: seconds, minutes and hours, in figures
  or words, "half an hour", "a minute and a half". The reply carries `timer: { seconds, label, at }` to
  start one (`at` is when it was asked for) or `timer: { cancel: true, label, all }` to stop one; the
  phone runs the timer and tells the glasses. One that cannot be set (no length, a day or more) is
  answered without `timer`. Asked for with the wake phrase while listening all day, the timer goes to the phone
  as `timers: [...]` on its next piece of audio or sentence, beside `reminders`.
- An alarm is also `from: "timer"`: "set an alarm for seven", "wake me up at half past six on weekdays", "cancel my
  7 AM alarm", "snooze" (`alarmSaid` in the same file, no call to the model). The reply then has
  `timer: { alarm: { minute, days, date, label } }`. `minute` is counted from midnight. `days` has a bit for each day
  of the week from Monday, and `date` is for an alarm that rings once. Lens keeps the alarms and gives them to the
  glasses.
- `from: "mark"`: "mark that" or "note: …". See [Marks](#marks).

The relay works out times in the time zone of the computer it runs on. The phone does not send its own. If you travel
and that computer is in another time zone, an alarm "in twenty minutes" gets the wrong time or is refused, and "today"
or "tomorrow" can be the wrong day. The due times of to-dos and the times written in answers have the same limit. A timer
is a length of time and is right everywhere.

"Hey Claude" is what wakes it ("Hey Assistant" with another AI) unless another phrase is chosen in Lens: `GET /api/wake-phrase` gives `{ phrase }`,
and `PUT` with `{ phrase }` changes it or answers 400 with the reason in `error` and keeps the old one. It is
kept in `wake-phrase.txt` in the data folder. The rules and the matching are in `shared/prompts/rules.mjs`. A phrase has 2 to 4
words, letters only, at least 3 syllables and at most 32 characters, and not only everyday words. A phrase of
your own is matched by its sound as well as its spelling, so a word that Whisper writes wrong can still count.
"Hey", "hi" and "okay" in front count as the same word. Without one of them in front, the same words in ordinary
talk also wake it. "Hey Claude" also works while the phrase is "Hey Assistant". If only the phrase is said, what is said in
the next 20 seconds is the question. The matching is tested with written text only. I have not measured it with real speech.

Every answer fits the 240 bytes the glasses hold. The journal has which way a question went, sizes and
timings, never the words.

`GET /api/agents/<pane>/reply` carries `needs` when the agent is waiting on the wearer, `null` otherwise:
`{ text, options, kind, id }`. `text` is what it asks, word for word from its pane, at most 240 bytes;
`kind` is `permission`, `confirm` (y or n), `question` or `unknown`; `options` are the answers that can be
given from the glasses, out of `yes`, `no` and `stop`; `id` marks that prompt. `POST` to the same path with
`{ choice, prompt: <id> }` sends the key that prompt takes for that answer. It is refused with 409 when the
pane no longer shows the prompt the `id` was made from, when the agent is no longer waiting, for
`continue`, and for any answer whose key is not certain (`approvals.mjs`): a plain yes is never the option
that stops asking, a number is pressed only in Claude Code, and other agents are answered only with a key
their own prompt names. The journal has the agent, the pane, the kind and the choice, never the command.

## Marks

A mark is a moment you want to find again. Tap twice on the temple of the glasses while the dashboard is in front, or
say "Hey Claude, mark that". "Hey Claude, note: the blue one was better" makes a mark with a note. Say it with a pause
after "note". Without the pause, "note buy stamps" is a to-do.

The relay keeps the time and the note in `marks.json`. What was said in the two minutes before is looked up in the
transcripts each time it is shown. If you delete a recording, its words are gone from the mark too. A mark made in a
meeting gets a line in the "Marked" part of its write-up. The marks of a day are in Memory in Lens.

- `POST /api/marks` with `{ id, at, note? }` makes one. The same `id` sent again is the same mark, and so is a tap
  within two seconds of another. The answer is `{ mark, added }`.
- `GET /api/marks/<YYYY-MM-DD>` gives `{ day, marks }`, each with its `passage`: the lines said then.
- `DELETE /api/marks/<id>` takes one away, also out of the write-up.

## Meeting write-ups

`POST /api/meetings/<id>/finish` ends a recorded meeting and writes it up. All-day listening is cut into conversations
where nobody spoke for five minutes. Each one that is long enough and worth it gets the same write-up.

The write-up has a title, the main point, a summary, decisions, tasks and open questions. A task says who does it and by
when, if that was said. The owner is a name that was heard, "you" for the wearer, or "someone" when it is not clear. The
model must name the lines of the transcript that each line comes from. The relay drops a line that names none. This
shows where a line is from. It does not prove that the line is right.

The meeting's file has this as `writeUp`: `{ title, point, summary, decisions, tasks, questions }`. Each entry has
`spans`, the times of the first and last line of each source. A task also has `who`, `task`, `due` (the words that were
said) and `when` (the same as a date, worked out by the model). `summary` in the same file is the write-up as text with
headings.

## Television, radio and podcasts

The glasses also hear what is played near you. In all-day listening and cards, the relay marks what sounds like
television, radio, a podcast or a song. The words stay in the transcript, in grey in Lens. No card, live note, task or
write-up is made of them, and they are not in the memory of the day.

The rule is in `../shared/prompts/media.mjs`. It adds up signs, such as music under the speech, words that only a
presenter says, and a voice that was heard in a broadcast before. Length, loudness and voices alone never decide it, because
a lecture sounds the same. When in doubt, the words count as real. The rule can be wrong in both ways. A meeting
that you record is kept whole.

- In Lens, one tap on a line says "This was real" or "This was TV or a recording". Lens sends that to
  `POST /api/meetings/<id>/media` with `{ from, to, media }`. The relay keeps your word over its own, makes the write-ups
  again and learns from it.
- "Leave out TV and podcasts" in Lens switches it off. Lens then sends `media=0` with the sound.

The wake phrase still works when it comes from a television.

## To-dos and Apple Reminders

The relay has its own list of to-dos. They come from write-ups and from what you ask it to keep. `GET /api/todos` gives
`{ todos, done }`, each to-do with an `id`, and `POST /api/todos/done` with `{ title }` ticks one off. A to-do leaves the
list after seven days, but one that you wrote in Lens stays until it is done or removed.

`POST /api/todos` with `{ title, due }` adds one from Lens, or puts back one that was done. `DELETE /api/todos/<id>` removes
one.

"Show Apple Reminders as my to-dos" in Lens is off at first when you use a relay. With it on, the glasses show your
reminders in place of the relay's list. Lens adds the relay's to-dos to Reminders, and what you tick off in one is
ticked off in the other. The iPhone does this, through the two routes above.

`PUT /api/reminders` takes the upcoming reminders from Lens, title and due time. The relay keeps the last list it got
and uses it for the "next reminder" line of the glasses. Lens sends the list whenever iOS lets it read Reminders, also
with the switch off. Then it holds reminders from all your lists, at most 30. The relay sends none of it to the AI
provider. The relay's own to-dos do go there: see [Where your words go](#where-your-words-go).

## Coding agents

The Agents page on the glasses shows the coding agents that run on this computer, and on other computers that you use
through Orca. It shows the name of each one and whether it works, is done or needs you. Open one to read what it said
last or the text in its terminal. You can answer it, or speak a prompt.

This part is optional. The relay needs Herdr or Orca on the same computer. With both, the agents of both are in one list.

### Herdr

Herdr runs coding agents in terminal panes. Its home page is https://herdr.dev. The relay looks for it at
`~/.local/bin/herdr`. If yours is somewhere else, put the path in `GLASSES_HERDR`.

The glasses show Agents in the menu only when the relay finds Herdr or Orca. `GET /api/glance` says so in `hasAgents`.
The relay runs `herdr --version` when it starts, and again at most every ten minutes. `hasAgents` is true when that
works, also when no agent runs. If you remove Herdr, Agents goes after the second look that fails. The text in the
agent's terminal goes to your AI provider, which makes it short enough for the glasses.

### Orca

If Orca is installed on this computer, there is nothing to set up. Orca runs on Linux, macOS and Windows, and its servers
can be any of them. The relay looks for the command in your `PATH`, and then here:

| System | Command | Where else the relay looks |
| --- | --- | --- |
| Linux | `orca-ide`, then `orca` | `~/.local/bin`, `/usr/local/bin`, `/usr/bin`, `/opt/Orca/resources/bin` |
| macOS | `orca` | `~/.local/bin`, `/opt/homebrew/bin`, `/usr/local/bin`, the app in `/Applications` |
| Windows | `orca.exe` | `%LOCALAPPDATA%\Programs\Orca\resources\bin`, `%ProgramFiles%\Orca\resources\bin` |

On a Linux desktop the command is `orca-ide`, because `orca` is also the name of a screen reader. A Linux server without
a screen has `orca`. Put another path in `GLASSES_ORCA`. On Windows that must be an `.exe`: the relay does not run a
`.cmd` file, because that goes through a shell. The relay itself has not been tried on Windows.

- The list has the agents that are open in Orca on this computer, and on every Orca server that this computer is paired
  with (`orca environment list`). Each row has the name of its computer in `server`, and the glasses make a tab of each.
  Agents in Herdr are under "This computer". The title of an agent on a server also starts with the name of the server,
  for glasses and a Lens from before the tabs.
- The glasses hold sixteen agents in all. With more, those that wait for you are kept first. A server without an agent has no tab.
- To add a server, type `orca pair --address <its Tailscale address>` on the server (`orca-ide pair` on a Linux desktop). Then give the link in Lens under
  Settings > Coding agents > Add a server. Leave out `--mobile`. You can also add it
  in the Orca app on this computer, under Settings > Remote Orca Servers > Add Server, or with `orca environment add`. All three
  write to the same list.
- The link holds the address of the server. If that address changes, the server shows "No answer": remove it and add it with a new link.
- Orca on this computer keeps the list and the keys. The relay does not store the link or write it to the journal. While a server
  is added, the link is an argument of the `orca` command, which other users of this computer can see in the list of processes.
- Removing a server in Lens also removes it from Orca on this computer.
- A server that is off does not hold up the others. Its agents stay in the list for a minute and then go. The relay asks it
  again after 30 seconds.
- An agent that is a chat in Orca, not a terminal, can be read and spoken to. What it asks is answered in Orca.
- A key is pressed only when Orca can show the window as it is drawn now, and the same rules as for Herdr apply.

`GET /api/agents/servers` gives `{ orca, servers }`, each server with `id`, `name`, `local`, `online`, `agents`, `needsYou`
and `working`. `POST` with `{ name, link }` adds one. `DELETE /api/agents/servers/<id>` removes one.

### One answer for all

Lens asks for `/api/glance?with=agents,recent`, which adds the agents and the latest meetings. The answer has a `mark`.
If Lens sends that back as `&mark=` and nothing changed, the relay answers only `{ same: true, mark }`.

## Translation

`POST /api/translate` takes a WAV file of one sentence and answers `{ heard, english }`. `?from=` names the
language, such as `de`, or a conversation in two languages: `de-en`, `es-en`, `hi-en` or `mr-en`. `auto` lets the
relay find out. `?partial=1` is the sentence so far, sent while the person is still talking.

- With `early=1` the answer comes as soon as the words are heard: `{ heard, english: "", pending }`. `GET
  /api/translate/rest/<pending>` then gives the rest. It waits for up to 28 seconds. The relay keeps the rest in memory
  for two minutes. If the translation is ready at once, the first answer has all of it.
- `waited=` and `shown=` are times in ms that Lens measured. `translation` in `/api/health` has the middle and the slow end
  (`median`, `p90`) of each stage for the last 50 sentences. These are numbers only.

- With `from=auto` and `two=1` the relay learns the language of the other person from what they say. The wearer
  can also name it aloud: "in German". What the wearer then says in English comes back in that language. It is
  forgotten after ten quiet minutes, or when Translate starts again.
- With `say=1` the answer to the wearer's English also has a say-it line: how to say it, in plain letters with
  the stressed part in capitals, such as `GOO-ten MOR-gen`. The glasses cannot draw Hindi, Marathi or Russian
  letters, so for those languages the say-it line is what they show.
- Who spoke is worked out from how loud the speech was at the glasses (`own.mjs`). It is a guess. A sentence that
  is not clear counts as the wearer's.

Whisper hears the words, and the model does the finished sentence. For a sentence so far, the relay uses Whisper's
own English or a quicker model. The relay does not keep the audio. The log has language codes, sizes and
timings, never the words. I have not measured how good the say-it lines are in each language.

## Firmware for the glasses

`io-local/build-candidate.sh` puts its results where the relay looks for them. The relay does not send them to
the glasses. Lens fetches them and does that. Lens without a relay gets signed releases from GitHub instead: see
[RELEASING.md](../io-local/RELEASING.md).

- `GET /api/glasses/firmware/update` gives the name, size and sums of the update for glasses that run io-local.
  `GET .../update/payload` gives the file.
- `GET /api/glasses/firmware/package` lists the files of the package for glasses that run stock, and `GET
  .../package/<name>` gives one of them.

The relay offers neither until the package matches an audit report that says `PASS`. `GLASSES_FIRMWARE_CANDIDATE`
and `GLASSES_IO_LOCAL_PAYLOAD` name other folders.

`POST /api/glasses-backup/next` takes the read-only backup that Lens carries from the glasses. It is kept in
`backup/` in the data folder. It holds the pairing keys of the glasses, so keep it private. `node
relay/tools/verify-backup.mjs` checks it. The comparison with stock's files needs RayNeo's package, unpacked
(`GLASSES_STOCK_PACKAGE` for the relay, `--package` for the tool).

### The log of the glasses

`POST /api/glasses-log` takes the log that Lens reads from the glasses and keeps it in the data folder as
`glasses-log.txt`, with the last thirty under `glasses-logs/`. Firmware from `build-candidate.sh` logs codes. The
relay writes the sentences in their place. For firmware built on this computer, the words are in the file that the same
build put in `log-words/` beside its payload. The relay keeps a copy of those files in `log-words/` in the data folder.

For firmware built somewhere else, such as a release, the relay gets the words from GitHub. It is on unless you switch it
off. The relay looks at the releases that the log names, then the latest one, then up to ten before it. It takes
`log-words.json` from the release that has the words for that build, and checks my signature on the release and the
hash of the file. Then it keeps the file in the data folder's `log-words/` and does not ask for that build again.

- Apart from the AI provider, this is the only case where the relay contacts a server on the internet by itself.
- GitHub sees the internet address of the relay and which releases it asks for. It gets no part of the log.
- The upload of the log waits for this, at most 15 seconds. If no release has the words, the relay asks again after 6
  hours at the earliest. If GitHub does not answer or a check fails, it asks again after 10 minutes at the earliest.
  It asks only when a log comes in. A restart of the relay forgets these waits.
- `GLASSES_RELEASE_WORDS=off` in `~/.config/glasses-relay/env` stops it.

Releases made before `log-words.json` existed have no words. A line whose words the relay does not have, or that is
damaged, stays as codes and is marked `[log code, ...]`.

### The journal of Lens

Lens keeps a journal of its link to the glasses and sends it in parts. `POST /api/phone-log?journal=<name>&from=<number>`
adds the lines to `phone-log.txt`. `from` is the number of the first line sent, and `next` in the answer is the number of
the line the relay wants next. A part that comes twice is written once. If lines are missing, the file says how many.

## Hosted apps

`GET /api/hosted-apps` lists the `.rpk` files in `build/hosted/`, and `GET /api/hosted-apps/<name>.rpk` gives
one. `GLASSES_HOSTED_APPS` names another folder. The relay does not run them. See
[examples/hosted/README.md](../examples/hosted/README.md).

## Mirror

`/mirror` on the relay is a page that shows live what the glasses show. It has not run with the real glasses yet.

1. On your computer open the address of your relay with `/mirror` at the end.
2. In Lens open Glasses, Mirror, and start it for 2, 5 or 15 minutes.
3. Press "Record" for a video or "Save PNG" for a picture. Your browser makes both and saves them on that computer.

You can choose the size (1x, 2x, 3x) and green or grey.

The page follows the same rule as the rest of the relay: only the owner gets it. The relay passes the
pictures on and keeps none. It writes nothing of them to disk and has no line for them in the journal. Lens
sends pictures only while a page is open. A page that cannot keep up misses some, and then gets a whole
picture again.

Lens posts to `POST /api/mirror`. The answer says how many pages watch and if one needs a whole picture. The
page listens at `GET /api/mirror/watch` (server-sent events). The code is in `mirror.mjs` and `mirror/`. To
write the test's pictures again after a change of the format, run the firmware test `mirror` with
`IO_LOCAL_MIRROR_OUT=<path>/relay/test/fixtures/mirror.json`.

## Brought up before it is asked for

Three things Lens asks for by itself and puts on the glasses' Live page. Each is written from the days
already written up and the to-do list; what to look at is worked out in `ahead.mjs` and the model only words
it. Every line is at most 120 bytes. A calendar entry is matched against what was kept on this machine and
is never sent to a model. The journal has counts and timings, never the lines.

- `GET /api/briefing/<YYYY-MM-DD>` gives `{ lines, written }`: at most five lines for the morning of that
  day. Up to three say what is necessary, from the day before's write-up (`necessary`, `mine`) and the open
  to-dos due that day or overdue; then the first timed calendar entry of the day and, for today, the
  weather, both as the phone last reported them. It is written once and kept in `memory/briefing-<day>.json`,
  so it reads the same all day. One with no lines is not kept and is made again when asked for.
- `GET /api/nudges` gives `{ nudges: [{ id, what, since, who? }] }`, three at most: what the last 14 days'
  write-ups have under `mine` or `necessary`, said a whole day and 24 hours ago or more, with no to-do
  ticked off for it since. The matching is by the words the two share, not by the model, which is asked once
  for each to word it. `since` is the day it was first said; `who` is who asked, when the write-up named
  them. `POST /api/nudges/<id>` with `{ action }` answers one: `done` (also ticks off the to-do it was),
  `later` (back in 24 hours) or `drop`. It replies with what is open after that. To-dos ticked off are
  kept for a month in `todos-done.json`, which is what tells a kept promise from an open one.
- `POST /api/prep` with `{ title, start, people? }` gives `{ lines }`, three at most, for a meeting about
  to start: what was decided last time and what is owed either way, from the lines of the last 60
  written-up days and the earlier meeting write-ups that name one of the people or carry the title's
  words. A title that says nothing ("Weekly sync") is matched by its people alone. When nothing was kept
  about it the lines are empty and the model is not asked.

## Cards for talk, and what waits for the phone

With `GLASSES_TURN_QUIET_MS=6000` in the relay's environment, sentences said close together are put to the model as one
turn, when nobody has spoken for six seconds. A question ends the turn after 2.5 seconds. A turn has at most 20 seconds or
8 lines. I have not tried this on a real phone. It is 0 unless you set it: then each sentence is put to it by itself.

- The reply to `POST /api/proactive` carries `pending`, a number, when something is still being made. With turns, all
  sentences of a turn give the same number, and `askIn` says in how many ms the turn ends if nobody speaks.
  `GET /api/proactive/later/<number>` answers when it is done, so the phone asks once for a turn.
- `POST /api/wake` takes the first second or two of a sentence the wearer is still saying and answers `called`, whether it
  begins with the wake phrase, and `more`, whether a longer start is worth sending. Lens then shows the box at once. Nothing
  is kept of it: the question is found in the whole sentence, as ever. `?quiet=1` says the speaker has paused.
- `DELETE` on `/api/proactive/later/<number>` is for when listening is paused. No card is made of the turn under way, and requests that wait
  end at once.
- Cards, answer lines, reminders and timers stay on the relay until the phone has them (`handover.mjs`). If the connection
  closes before the reply is out, they go with the next one. A phone that sends `?got=` with the `ids` it has had is also
  sent again what it does not name. A card goes out for three minutes after the talk it is about, a line for an hour.

## Sound that arrives late

The glasses keep what their microphone hears while the phone is away. The phone sends it to the relay when the
glasses are back. Each such piece says when it was recorded, and that it is late:

- `POST /api/meetings/<id>/audio?at=<ISO time>&late=1` (a WAV file) puts the words into the day's
  transcript at the time they were said. If `<id>` is today's listening session and
  the time belongs to another day's, the piece goes to that day's. The answer carries `late: true`
  and the `session` it went to.
- Nothing else is done about late sound: no note, no card, no answer to the wake phrase, no reminder, and
  nothing waiting for the phone is handed over with the answer.
- `POST /api/proactive?at=<ISO time>` keeps a sentence at the time given.
- A time more than 30 days back or more than two minutes ahead is ignored, and the piece is kept as
  if it had just been said.

Sound from the phone can come packed, as a WAV file of IMA ADPCM with a quarter of the bytes. The relay unpacks it
itself (`adpcm.mjs`).

The phone sends a sentence or a piece again when it got no answer. It gives each one a name (`?clip=`), and the relay
keeps the name with the lines in the transcript. A piece for `/audio` that is in the transcript already is not listened to
again: the relay answers with the words it has. So a sentence that is sent again is in the transcript once.

Write-ups follow. Lines are kept in order of time; a session's write-up waits two minutes after its
last late piece (`GLASSES_LATE_SETTLE_MS`), and the place it has written up to is kept as a time as
well as a count, so a line that lands before that place does not shift what is written next. A late
line that falls inside a conversation already written up marks it `stale`, and it is written again
with the line in it. Its to-dos are not gathered a second time and nothing is pushed to the phone.

Not done yet: a late line that falls where no conversation was written up (before the first, or
between two) joins the next write-up out of place; a day with no session at all gets none made for
it; one piece has one time, so a long piece with quiet inside drifts by the quiet left out.
