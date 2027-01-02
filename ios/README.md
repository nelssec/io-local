# Lens

Lens is the iPhone app for the glasses. It holds the Bluetooth link to them, listens through their microphone,
sends the dashboard, runs small apps and updates the firmware. It thinks in one of two places: on the iPhone
alone, or on your own relay.

Read this if you want to build Lens, set it up, or look up what a switch does. The next step is [Build](#build).
If you have Lens already, go to [Set up Lens without a relay](#set-up-lens-without-a-relay) or
[Set up Lens with a relay](#set-up-lens-with-a-relay). Every switch is under
[What can be controlled from the app](#what-can-be-controlled-from-the-app).

## Build

You need a Mac with Xcode 16 or later. The app is for iOS 17 or later. Lens without a relay needs iOS 26 or
later. The Xcode project is not in the tree. XcodeGen makes it from `project.yml`.

1. Install XcodeGen.

   ```bash
   brew install xcodegen
   ```

2. Copy `Local.example.xcconfig` to `Local.xcconfig`. Git ignores the copy.
3. Put your values in the copy.

   | Setting | What to put there |
   |---|---|
   | `DEVELOPMENT_TEAM` | Your Apple team ID. It has 10 characters. |
   | `BUNDLE_ID_PREFIX` | A domain that you own, in reverse. The app is `<prefix>.glasses` and the share extension is `<prefix>.glasses.share`. Apple lets only one team use a bundle identifier, so you cannot sign with mine. |

4. On developer.apple.com turn on the WeatherKit capability for your app identifier. This needs a paid Apple
   Developer Program membership. I did not try a free account. If you use one, remove the
   `com.apple.developer.weatherkit` line from `project.yml`. The weather then does not work.
5. Make the project and open it.

   ```bash
   cd ios
   xcodegen generate
   open Lens.xcodeproj
   ```

6. Connect the iPhone and select it in Xcode.
7. Run the `Lens` scheme. The first time, the iPhone asks you to trust the developer.

Run `xcodegen generate` again after you add a file or change `project.yml`.

The address of your relay is not in the build. You type it in Lens. A `RELAY_HOST` line left in
`Local.xcconfig` does nothing.

## Set up Lens without a relay

I have not tried this way on an iPhone yet, and I have not used it with a real AI provider.

1. Open Lens. On "Welcome to Lens" choose "On this phone".
2. Press "Allow speech recognition". iOS asks for permission. Then it asks for access to Reminders. Lens uses
   the microphone of the glasses and never the microphone of the iPhone.
3. Choose the language that you speak. If Lens offers a download from Apple, take it.
4. Under "Who answers", choose Apple's model, Claude, OpenAI, Gemini or "My own AI server".
5. If you chose a provider, paste your key and press "Keep the key". Then press "Check".
6. Press "Done". Do the steps in [Connect the glasses](#connect-the-glasses).

You can change all of this later in Settings, "What thinks for Lens".

- The key is in the keychain of the iPhone. It is in no backup and goes only to its provider.
- With Apple's model no text goes to a provider. It cannot search the web, set a time for a reminder, or make
  cards. It is small, and it makes more mistakes.
- A provider gets your questions, with the name of your town and the weather. It also gets the text to translate
  when Apple cannot do it, and the text of a meeting once the meeting is over. Your calendar and your reminders do
  not go to it.
- "Use what was said" is off. When it is on, the text of the day goes to your provider once a day, or twice if
  much was added.
- "Cards that come up by themselves" is off. When it is on, every sentence that is heard near you goes to your
  provider.
- "Stop at a limit" is on, at $1 a day. You can set it from $0.25 to $50. The cost in Lens is an estimate. What
  the provider bills you counts.
- "Keep the text of everything heard" is off. Lens then keeps only the text of meetings and of the sound that the
  glasses kept while the phone was away. Memory can search only what is kept.

Meetings, Memory, the morning briefing, the card before a meeting, translation and the streets on a route all work
without a relay. These need one:

- The write-up of each day, week and month.
- Notes on the glasses while a meeting goes on.
- Telling voices apart by name.
- The agents on your computer.
- A copy of everything in the storage of the glasses. The backup on the phone takes only about half a megabyte of
  it.
- Languages that Apple's speech recognition cannot hear.

## Set up Lens with a relay

1. Set up the relay. See [Set it up](../relay/README.md#set-it-up).
2. Open Lens. On "Welcome to Lens" choose "My own relay".
3. Type the `https://` address of your relay and press Check. Then press Save. There is a field for the address at
   home and one for the address away. One of them is enough. If you fill in both, they must lead to the same relay.
   Lens uses the one at home while it answers.
4. Do the steps in [Connect the glasses](#connect-the-glasses).

## Connect the glasses

The dashboard needs io-local on the glasses. If they run the stock firmware, read all of
[io-local/README.md](../io-local/README.md) and do the [first install](../io-local/README.md#first-install). The
install writes to the flash of the glasses.

1. Lens says what listening does and asks if it may start. Press "Start listening" if you agree. Lens does not
   listen before that.
2. Open Glasses and turn on "Connect from this phone". iOS asks for Bluetooth permission.
3. Lens asks if the glasses may keep sound while the phone is away. A yes takes over the area where the stock
   firmware keeps its data. What was saved there is lost, and you cannot undo that. The stock firmware itself
   is not touched.
4. Answer "Yes" or "Not now". With "Not now" nothing is written, and the glasses do not save their settings or
   dashboards either.

The switch for kept sound is in Maintenance. Lens does not ask if the glasses keep sound already.

## TestFlight

TestFlight needs a paid Apple Developer Program membership and an app record in App Store Connect
with your bundle identifier.

The plain way is Xcode: Product > Archive, then Distribute App > TestFlight.

`upload.sh` does the same from a Linux machine that can reach a Mac with ssh. I use it because I
edit on Linux.

1. Copy `ExportOptions.example.plist` to `ExportOptions.plist` and put your team ID in it.
2. Put the ssh name of the Mac in `local.env` at the top of the tree.

   ```
   LENS_MAC_HOST=my-mac
   ```

3. Sign in to your Apple account in Xcode on the Mac.
4. Run it. This uploads a build to Apple.

   ```bash
   ./ios/upload.sh
   ```

The script does these things:

1. It copies `ios/` to `~/Developer/lens/` on the Mac with `rsync --delete`. An edit made only on
   the Mac is lost, so edit on the Linux machine.
2. It runs `xcodegen generate` and makes an archive without a signature. The build number is the
   date and time.
3. It stops if the name of a real relay is in the app. Then it puts the entitlements into the archive. An archive
   without a signature has none.
4. It exports and uploads with `xcodebuild -exportArchive`. Apple signs the app at this step.
5. It keeps the symbols of the last eight builds in `~/Developer/lens-symbols/` on the Mac.

The script prints `build YYYYMMDDHHMM` and then `Upload succeeded`. If it prints `error:` lines,
the Swift build failed, and the full log is `/tmp/tf-lens-archive.log` on the Mac. If there is no
`Upload succeeded`, read `/tmp/tf-lens-upload.log` on the Mac. Apple can ask for a sign-in or a new
agreement there.

For people outside your team, use `LENS_PUBLIC=1 ./ios/upload.sh`. That build is made from
`project-public.yml` and has no share extension. The extension opens Lens with a call that Apple hides
from extensions, and Apple can reject a build for that. The script stops if the call is in the app.
In that build, use the Drive tab or "Drive To" in Shortcuts. For the teleprompter, paste the text into a script.

Apple processes a build for 5 to 15 minutes. Then the build is in the TestFlight app on the phone.

`.github/workflows/lens.yml` builds Lens and runs its tests on GitHub's Macs, for a branch that you push as
`ci/<name>`. It signs and uploads nothing.

To change the version, set `MARKETING_VERSION` in `project.yml`.

## What the app asks for

All of this is in `project.yml`. XcodeGen writes `Lens/Info.plist` and `Lens/Lens.entitlements`
from it.

| Item | Why |
|---|---|
| Background mode `bluetooth-central` | Lens keeps the link to the glasses while the phone is locked. |
| Background mode `location` | Lens gives directions while the phone is locked. |
| Bluetooth | The link to the glasses, and the sound of their microphone. |
| File types `.rpk` and `.iodash` | You can open a hosted app or a dashboard from Files or the share sheet. |
| Calendar | The next entries on the glasses, from the calendars that you choose. If you use a relay, they go to it as well. This is off until you turn it on in Settings. |
| Location when in use | The weather, drive times and directions from Apple, the check of the compass, and the streets near you, also with no route while the Navigation page is in front. The streets come from your relay, or from Apple Maps without one. Your relay gets the name of your town with the weather. Without a relay, your AI provider gets them with a question. |
| Local network | A relay or an AI server in your own network, and hosted apps that you allow to talk to a device there. iOS asks only if you use one. |
| Speech recognition | Turning what the glasses hear into text on the phone. Lens without a relay uses it, and so do "Follow my voice" in the teleprompter and "Speech trial" in Maintenance. |
| Reminders | Lens adds reminders for things you say you will do. It shows the lists that you choose on the glasses, and ticks off what you tick there. |
| Notifications | Lens tells you when a timer or an alarm rings and when it lost the glasses. A reply that you chose on the glasses waits here for your tap. With a relay Lens also posts the notes of a meeting. |
| WeatherKit entitlement | Apple Weather for the dashboard. |
| URL scheme `lens` | The share extension gives a place to the app with `lens://drive?...` and a text with `lens://script?...`. A `lens://compass-restore?...` link puts a compass calibration back, after Lens has asked you. |

## How the app is structured

Lens is a SwiftUI app for iPhone. The Xcode project is generated from `ios/project.yml` with XcodeGen. There are two targets: the app (`Lens`) and a share extension (`LensShare`). `project-public.yml` leaves the extension out. A Swift package (`ios/Package.swift`) builds the link code as a Mac command-line tool for testing.

### Folders and files

| Path | What it holds |
|---|---|
| `ios/project.yml` | The XcodeGen spec: targets, background modes, the permission texts, the `lens://` URL scheme. |
| `ios/Config.xcconfig`, `ios/Local.example.xcconfig` | The build settings that are different for each person. See [Build](#build). |
| `ios/Lens/App/LensApp.swift` | The app's entry point. Starts everything that keeps running (the glasses link first, then reminders, dashboard feed, pause, timers, alarms, briefing and nudges, the microphone, all-day listening, and a meeting that Lens was closed in). Also `RootView`: the five tabs (Record, Drive, Memory, Glasses, Settings) and the bar shown while a route runs. |
| `ios/Lens/App/Crumbs.swift` | A trail of what Lens did as it opened, written to a file. If the last opening ended early (not because you put Lens away), the next one shows that trail (`OpeningTroubleView`) instead of starting everything again. |
| `ios/Lens/App/LensLaunch.swift`, `ios/Lens/Link/LaunchNote.swift` | The first line that each start writes to the journal: the version, and why iOS started Lens. |
| `ios/Lens/Link/` | The glasses link, with no UIKit or CoreBluetooth in it, so it also builds on a Mac. |
| `ios/Lens/Link/RNLink.swift` | The byte-level protocol: frames, CRC, the sign-in fields, envelopes. |
| `ios/Lens/Link/GlassesSession.swift` | One signed-in conversation with the glasses: sign-in, requests and answers, settings, clock, log, audio, storage, firmware update. Defines `LinkTransport`, the protocol a transport must meet. |
| `ios/Lens/Link/GlassesWire.swift` | Names and size limits of the dashboard fields and lists Lens sends, and the actions the glasses send back. |
| `ios/Lens/Link/GlassesBridge.swift` | Keeps the dashboard on the glasses up to date and does what the wearer asks from it (refresh, tick a to-do, open or answer an agent, listen, translate, pause). |
| `ios/Lens/Link/GlassesAudio.swift` | The glasses' microphone stream: blocks, acknowledgement, decoding (ADPCM, and Opus from glasses with an older build), the on-phone store of blocks. |
| `ios/Lens/Link/GlassesStorage.swift` | Sound kept on the glasses' own storage: the storage test, the keep switch and whether you agreed to it, forgetting, fetching kept blocks. |
| `ios/Lens/Link/LensDefaults.swift` | The switches kept on the phone and what each is before anyone has touched it: listening, "Only with the glasses" and "Leave out TV and podcasts" on, every battery trial off. |
| `ios/Lens/Link/ListeningConsent.swift`, `AssistantName.swift`, `OpeningMarker.swift` | Whether you agreed to listening; what the assistant is called and its usual wake phrase; the mark of an opening that has not ended well yet. |
| `ios/Lens/Link/RelayAddress.swift`, `RelayRoute.swift`, `RelayCall.swift` | The addresses you type; which of the two is used now; one request to the relay, and the words for a failure. A request that was called off, for example because you left the page, is no failure. |
| `ios/Lens/Link/WakeLook.swift` | When the start of your own sentence is sent to the relay to look for the wake phrase, so that the box comes up before you have finished; and how long the box took, in milliseconds. |
| `ios/Lens/Link/HandedOver.swift`, `LaterAsks.swift` | What the relay handed over, so that Lens takes each thing once; and how long Lens stays awake for what a sentence left to be finished. |
| `ios/Lens/Link/AskTalk.swift`, `SpokenPrompt.swift`, `ios/Lens/Model/AskAwake.swift` | The conversation on the Ask page, kept in memory only and for five minutes after the last answer; how taking down a spoken question is getting on; and keeping Lens running meanwhile. |
| `ios/Lens/Link/LivePage.swift`, `LiveTiming.swift`, `ios/Lens/OnPhone/LiveHearing.swift` | Translate: what the page shows next, how long each stage of a sentence took (numbers only), and words that show while a sentence is still being said. |
| `ios/Lens/Link/BrainMode.swift` | Which of the two does the thinking: the relay or this phone. |
| `ios/Lens/Link/AudioAside.swift`, `KeptFetch.swift` | Sound that waits for the relay, put aside while Lens works without one; and the reading of sound that the glasses kept, for Lens without a relay. |
| `ios/Lens/Link/PieceQueue.swift` | The pieces of a meeting that wait for the relay. A piece stays until the relay takes it or refuses it. |
| `ios/Lens/Link/PieceShelf.swift`, `SentenceKeeper.swift`, `PackedSound.swift` | What waits on the phone's disk for the relay: the pieces of a meeting for up to 28 days, and the sentences of all-day listening. Both are packed to a quarter of their size. |
| `ios/Lens/Link/KeptFolder.swift`, `KeptPassed.swift` | The folder for what Lens keeps, which is in no backup; and which kept blocks Lens has had already, so that it uses none twice. |
| `ios/Lens/Link/LinkPower.swift`, `LostGlassesRule.swift`, `RefreshPace.swift`, `PhoneState.swift` | The rules of the link: what it does when Bluetooth goes off and on, when to say that the glasses are lost, how often to ask the relay for the dashboard, and when to tell the glasses the time and the phone's battery again. |
| `ios/Lens/Link/SavedSettings.swift` | Which saved settings Lens writes back when the glasses have older or newer firmware than before. |
| `ios/Lens/Link/CompassSetup.swift` | The set-up of the glasses' compass: asking for each step, reading how it went, and saying the result in plain words. |
| `ios/Lens/Link/CompassKeep.swift` | What Lens keeps for the glasses' compass and the sums around it: the copy of the calibration (`CompassKept`, and the `lens://compass-restore` link that puts one in, `CompassLink`), what to send when the glasses and Lens differ (`CompassSync.plan`), and the check against the way the wearer walks (`WalkCheck`). No Apple frameworks, so the link harness tests it. |
| `ios/Lens/Model/CompassKeeper.swift` | The compass once it is set up: keeps Lens's copy in this phone's settings and gives it back to glasses that lost theirs, sends the declination (the phone's own true heading minus magnetic heading, asked at most once a day) and the trim, and feeds `WalkCheck` from the phone's course while walking. |
| `ios/Lens/Link/OwnSettings.swift` | The settings that the glasses save themselves: the message, and what Lens shows while it waits for the answer. |
| `ios/Lens/Link/AlertRules.swift` | When the glasses show an alert and when they hold it, how long the dashboard stays, and how far up you look for it. |
| `ios/Lens/Link/WakeAlarm.swift`, `ios/Lens/Model/WakeAlarms.swift` | Alarms: the messages, with the time zone and the next clock change; the list on the phone and its notifications. |
| `ios/Lens/Link/DayLists.swift`, `ios/Lens/Model/DayKeeper.swift` | The to-dos and calendar entries from the phone, and which lists and calendars you chose. |
| `ios/Lens/Link/TodoBoard.swift`, `QuickTodos.swift`, `ios/Lens/Model/TodoPlaces.swift` | The page To-dos in Lens; the items that you can add on the glasses; and where a to-do is kept, in Apple Reminders or on the relay. |
| `ios/Lens/Link/ReadyReply.swift`, `ios/Lens/Model/ReplyCenter.swift`, `ReplyIntents.swift` | Ready replies: the texts, which message one answers, how it goes out, and the steps of the shortcut. |
| `ios/Lens/Link/DataCards.swift` | The data cards of a dashboard: the address, the value in its answer, and how often it is fetched. |
| `ios/Lens/Link/PrompterWire.swift`, `ScriptFiles.swift`, `SharedScript.swift`, `ios/Lens/Model/Teleprompter.swift` | The teleprompter: the messages, the scripts on the phone, a text that came from the share sheet, and the state of the page. |
| `ios/Lens/Model/VoiceFollow.swift`, `ios/Lens/OnPhone/ScriptAligner.swift` | The teleprompter that follows your voice: the listening, and finding the place in the script. |
| `ios/Lens/Link/GlassesMark.swift` | A moment that you marked on the glasses. |
| `ios/Lens/Link/DashboardFiles.swift`, `CreatorPage.swift`, `DashboardWire.swift` | Dashboards you design: the files on the phone, the web view for the creator page with no network, and the messages that show, store, list, rename and delete them on the glasses (`DashboardDesk`). |
| `ios/Lens/Link/MirrorWire.swift`, `ios/Lens/Model/GlassesMirror.swift`, `ios/Lens/Views/MirrorView.swift` | The mirror: the messages, putting the picture together and what goes to the relay; its state; its page and the bar above the tabs. |
| `ios/Lens/Link/ExtraMemory.swift` | The test of the extra memory: does it keep its contents with the clock off. |
| `ios/Lens/Link/HeldRecord.swift` | The settings that some chips hold only while a battery feeds them, and how they compare. |
| `ios/Lens/Link/WearerMark.swift`, `MicBlocks.swift`, `ShipMode.swift` | The switches "Mark my own voice" and "Collect sound in blocks", and why the test of ship mode is switched off. |
| `ios/Lens/Link/GlassesBackup.swift` | Carries the read-only backup of the glasses' storage chips to the relay. |
| `ios/Lens/Link/PhoneBackupDesk.swift` | Reads what only these glasses have, about half a megabyte, for a backup on the phone. |
| `ios/Lens/Link/FirmwareInstall.swift` | The phone's side of an install onto glasses that run the stock firmware. |
| `ios/Lens/OnPhone/` | Lens without a relay: speech into text (`AppleSpeech.swift`, and `AnyTongue.swift` for a language that is not known yet), the wake phrase, the AI providers and Apple's model, the key in the keychain (`KeyStore.swift`), translation, the cost (`UsageMeter.swift`), the text of kept sound, search and questions about it (`KeptSearch.swift`, `MemoryQuestion.swift`, `PhoneMemory.swift`), the briefing and the notes of a day (`PhoneAhead.swift`, `AheadRules.swift`, `DayNotes.swift`), streets from Apple Maps (`PhoneStreets.swift`), and the backup file (`LensBackup.swift`). |
| `ios/Lens/OnPhone/MediaRule.swift`, `KeptMedia.swift`, `SoundScene.swift`, `MarkedMoments.swift` | Used with a relay as well: telling TV and podcasts from people, and the moments that you marked. |
| `ios/Lens/OnPhone/Meetings/` | Meetings without a relay: the store, turning the sound into text, and the write-up. |
| `ios/Lens/OnPhone/Day/` | Apple Reminders and the calendars: access, which lists and entries to show, and the to-dos of the relay beside them. |
| `ios/Lens/OnPhone/App/` | The screens and the running of it: `BrainModeView.swift` (the first question and the choice in Settings), `PhoneSetupView.swift`, `PhoneBrain.swift`, `KeptRunner.swift`, `PhoneMeetings.swift` and `PhoneMeetingsView.swift`, `PhoneMemoryView.swift`, `AheadOnPhone.swift`, `StreetFinder.swift`, `TonguesView.swift`, `LensBackupView.swift`, `MediaHere.swift`, `MomentsRunner.swift`, and the speech trial. |
| `ios/Lens/OnPhone/Install/`, `ios/Lens/Link/FirstInstallLink.swift`, `ios/Lens/Model/FirstInstallGlasses.swift` | The first install and updates with no relay: signed releases from GitHub (`PublishedRelease.swift`), RayNeo's own file (`StockFile.swift`), the package made on the phone, and the steps in order (`FirstInstall.swift`). See [RELEASING.md](../io-local/RELEASING.md). |
| `ios/Lens/Link/Hosted*.swift` | Apps whose script runs on the phone while the glasses draw. The script runs in a web view that is not shown, in a process of its own, not inside Lens: the messages and drawing (`HostedWire`), reading an `.rpk` (`HostedPackage`), the hosts one may reach (`HostedNet`), the web view that the script runs in and its limits (`HostedSandbox`, `HostedPrelude`), the form on the phone and the lists that an app fills (`HostedSettings`, `HostedForm`), saved data (`HostedStorage`), devices at home and over Tailscale (`HostedHome`), the notice of a closed app (`HostedNotices`), and the running of one (`HostedRunner`). How to write one: [examples/hosted/README.md](../examples/hosted/README.md). |
| `ios/Lens/Link/NavMap.swift`, `OffRoute.swift`, `SharedPlace.swift`, `NotifyApps.swift`, `LinkJournal.swift` | The driving map frame; when you are off the route and when to ask for another; a place shared from a maps app; the list of apps whose notifications the glasses show; the phone's own journal of the link. |
| `ios/Lens/Link/IdleMap.swift`, `MapMarks.swift`, `NearText.swift`, `TravelMode.swift`, `TurnKind.swift`, `BendFinder.swift`, `Arrival.swift` | The Navigation page: the map with no route, the signs on it, a search by voice, driving or walking, which arrow a turn gets, the bends ahead, and the arrival. |
| `ios/Lens/Model/StreetMap.swift`, `MarkFinder.swift`, `NearbyPlaces.swift`, `Travel.swift` | The same page with the phone's position and Apple Maps. |
| `ios/Lens/Link/RecordArea.swift` | "Look at the record area" in Maintenance. |
| `ios/Lens/Model/` | App state and services. |
| `ios/Lens/Model/BluetoothLink.swift` | The CoreBluetooth transport (`BluetoothCentral`, `BluetoothLink`). |
| `ios/Lens/Model/GlassesLink.swift` | Keeps Lens connected to the glasses, reconnects, restores saved settings, and offers the actions the screens call. |
| `ios/Lens/Model/LostGlasses.swift`, `PhoneLogUpload.swift` | The notification that Lens lost the glasses; the phone's journal on its way to the relay. |
| `ios/Lens/Model/GlassesEars.swift` | Listening through the glasses' microphone, which is the only one listened to, and the battery switches of Maintenance. |
| `ios/Lens/Model/TranslateSaid.swift`, `WakePhrase.swift` | What Translate last gave to say aloud; the wake phrase, kept on the phone and on the relay. |
| `ios/Lens/Model/DashboardLibrary.swift`, `GlassesDashboards.swift` | What the creator page asks for, and the dashboards on the glasses as the glasses last said. |
| `ios/Lens/Model/HostedApps.swift` | The hosted apps kept on the phone and what each is allowed. |
| `ios/Lens/Model/Relay.swift` | The HTTPS client for the relay. |
| `ios/Lens/Model/MeetingRecorder.swift`, `PhoneMicrophone.swift`, `LiveMicrophone.swift`, `ProactiveCards.swift`, `ListeningPause.swift` | Meeting recording, what is done with what the glasses hear (Ask, Translate, voice samples, cards), sentence cutting, cards, and the pause. All of it is from the glasses' microphone. Lens never uses the phone's. |
| `ios/Lens/Model/DashboardFeed.swift`, `Ahead.swift`, `Reminders.swift`, `Timers.swift` | The calendar, weather and battery feed; the morning briefing, nudges and pre-meeting card; Apple Reminders; timers. |
| `ios/Lens/Model/Navigator.swift`, `PlaceSearch.swift` | Directions for driving and walking (Apple Maps) and place search. |
| `ios/Lens/Model/FirmwareUpdater.swift`, `BackupRun.swift`, `VoiceBook.swift` | State behind the Maintenance and Voices screens. |
| `ios/Lens/Model/Intents.swift` | Shortcuts and Siri actions. |
| `ios/Lens/Views/` | The screens: `Views.swift` (Record, Ask, Meetings, Settings), `NavigateView.swift` (Drive), `MemoryView.swift`, `GlassesView.swift`, `OwnSettingsSection.swift`, `NotificationsView.swift`, `MaintenanceView.swift`, `FirmwareUpdateView.swift`, `FirstInstallView.swift`, `PublishedVersionsView.swift`, `VoicesView.swift`, `HostedAppsView.swift`, `HostedSetupView.swift`, `DashboardCreatorView.swift`, `GlassesDashboardsView.swift`, `CompassSetupView.swift`, `TranslateSaidView.swift`, `WakePhraseSection.swift`, `AlarmsView.swift`, `AlertRulesSection.swift`, `DayListsView.swift` (To-dos, calendars and lists), `RepliesView.swift`, `DataCardView.swift`, `TeleprompterView.swift`, `FollowViews.swift`, `AgentsView.swift`, `WriteUpView.swift`, `RelayAddressView.swift`, `ListeningConsentView.swift` (the question before listening, and Privacy), `FirstQuestions.swift` (the questions before the storage area is taken and before a link replaces the compass set-up). `Fold.swift` shows two panes on a wide screen and one on a narrow one. `Theme.swift` holds colours and shared controls. |
| `ios/Lens/Resources/Assets.xcassets` | The app icon and accent colour. |
| `ios/Lens/Resources/prompts/`, `ai-prices.json`, `PRIVACY.md`, `creator.html`, `alarm.wav`, `PrivacyInfo.xcprivacy` | The copy of `shared/prompts/`, the prices for the estimate of the cost, the copy of the privacy statement, the page that designs a dashboard, the sound of an alarm, and the privacy manifest for Apple. |
| `ios/Lens/Lens-Bridging-Header.h` | Exposes the C Opus decoder to Swift. |
| `ios/Vendor/opus-celt/` | The CELT layer of libopus, in C, with its licence and authors files. Used to decode sound from the glasses. |
| `ios/LensShare/ShareViewController.swift` | The "Send to Lens" share extension. It reads a shared place or a text. It opens Lens with a `lens://drive` or a `lens://script` link and closes. It keeps and sends nothing itself. |
| `ios/LinkHarness/` and `ios/Package.swift` | A Mac command-line tool built from `Lens/Link`, `Lens/OnPhone/Install`, `Lens/OnPhone/Day` and the harness. It runs the app's link code against the firmware's own responder over stdin and stdout, so the protocol can be tested without a phone or glasses. |
| `ios/InstallHarness/`, `ios/OnPhoneHarness/` | The tests of the first install and of Lens without a relay. Run `test.sh` in each. They need the Mac. |
| `ios/upload.sh` | Builds on a Mac from a Linux machine and uploads to TestFlight. See [TestFlight](#testflight). |

`Lens/Info.plist` and `Lens/Lens.entitlements` are not in the repository. `project.yml` names them and XcodeGen writes them.

### How the app talks to the glasses

Lens talks to the glasses over Bluetooth LE. It needs the io-local firmware on the glasses for the dashboard; the stock firmware answers only the sign-in, status and install messages.

`Model/BluetoothLink.swift` connects to GATT service `0xB81D`. It writes to one characteristic, takes notifications from a second, and reads a 20-byte pairing descriptor from a third. The firmware side is `io-local-bt/src/gatt.rs` (the attribute table) and `io-local-bt/src/ble.rs`. The central is created with a restore identifier, so iOS can start Lens again in the background when the glasses answer.

`Link/RNLink.swift` and `io-local-bt/src/rnlink.rs` agree on the frame: magic `AA 55`, a big-endian length, a body (sequence number, a flags byte, a business id, the payload) and a CRC-16/XMODEM over the body. Frames that start `55 AA` are acknowledgements; the app drops them. Most payloads are an "envelope": a kind number, a little JSON and optional bytes.

`GlassesSession.signIn()` reads the pairing descriptor (its first six bytes are the glasses' address), then sends two messages on business `0x10`. The first is a hello with a six-byte phone id that Lens makes up once. The second is a challenge: each side proves itself with a SHA-256 over the other's random bytes, both addresses and a fixed salt. The salt is public, so the handshake identifies the glasses and keeps nothing secret. Lens signs in as a guest and refuses glasses that say they are tied to an account. The firmware side is the guest authentication in `io-local-bt/src/link_service.rs`.

Phone notifications need a bonded, encrypted link. That is ordinary Bluetooth pairing, done by iOS and by `io-local-bt/src/smp.rs`. The glasses then read notifications from the phone themselves (`io-local-bt/src/ancs.rs`). Lens only tells the glasses which apps to let through.

The channels. The firmware calls them business ids.

| Business | Carries | Swift | Firmware |
|---|---|---|---|
| `0x10` pairing | The sign-in handshake. | `RNLink.swift`, `GlassesSession.swift` | `link_service.rs` |
| `0x0F` system | Clock, phone battery and presence, and the settings record (12 bytes or more, newer firmware adds to the end: picture distance, brightness, look-up angle, captions, translation, screen height). Tag 7 is a separate message for the settings that the glasses save themselves: Look Around, Motion, Crown, Hold to open, Extra memory and Eye fit. A value of 255 means "do not change". The glasses answer with all values and a byte that says how the extra memory stands. Eye fit is the last three bytes, and older firmware does not have them. Tag 8 is the time in UTC, the zone and the next clock change. Tag 9 is the alarms, both ways: up to four with their time and days, and what was stopped, snoozed or missed. Their names stay on the phone. Tag `0x0C` is the rules for alerts, how long the dashboard stays, and how far up the head looks now. | `GlassesSession.swift`, `OwnSettings.swift`, `WakeAlarm.swift`, `AlertRules.swift`, `Model/GlassesLink.swift` | `rnlink.rs` names the business, `io-local-protocol/src/system.rs`, `time.rs`, `alarms.rs` and `alerts.rs` the messages. |
| `0x09` update service | Firmware name and battery level. Also the stock firmware's own install: the glasses ask for the file list and file ranges, and the phone answers. | `GlassesSession.swift`, `FirmwareInstall.swift` | `link_service.rs` (read-only answers on io-local) |
| `0xF2` dashboard | Kind 5: one ready-made text field, or one row of a list (calendar, weather, reminders, to-dos, meetings, agents, navigation, notification apps, live lines, pause, timers, data cards, ready replies). The field `hasAgents` is `1` or `0`: whether there are coding agents to show. `fresh` has the age of each part in minutes. Kind 7: one thing the wearer did on the glasses, such as ticking a to-do, marking a moment or choosing a reply. "map" says that the Navigation page is in front, and what was pressed there. | `GlassesWire.swift`, `GlassesBridge.swift`, `NavMap.swift` | `dashboard_wire.rs` |
| `0xF3` diagnostics | Everything else, by kind. See below. | `GlassesSession.swift` and the files named below | `link_service.rs` |
| `0xF1` apps | Hosted apps: the list, the screens they send, and the turns and presses that come back. | `HostedWire.swift`, `GlassesSession.swift` | `io-local-protocol/src/hosted.rs` |
| `0xF1` tag 5 | Dashboards made in Lens: parts of 440 bytes, preview, store, delete, rename, use. The glasses answer each, and say how the eight places stand. Older firmware does not answer, and Lens then hides this. | `DashboardWire.swift` | `io-local-layout/src/link.rs` |
| `0xF1` tag 6 | The mirror: start, stop, "send all rows again" and "still here" from Lens; the state and the pictures from the glasses. Older firmware does not answer. | `MirrorWire.swift` | `io-local-protocol/src/mirror.rs` |
| `0xF1` tag 7 | The teleprompter: scripts in parts of 440 bytes, eight places of up to 15,872 bytes, show, run, pause and delete. Message 8 carries the place that your voice has reached. Older firmware does not answer. | `PrompterWire.swift` | `io-local-protocol/src/prompter.rs` |
| `0xF4` bulk | Pieces of recorded sound the glasses send without being asked. | `GlassesAudio.swift` | `bulk.rs` |

The kinds on the diagnostics channel, `0xF3`.

| Kind | What | Swift | Firmware |
|---|---|---|---|
| 1 | Link report. | `GlassesSession.storageWindow()` | `link_service.rs` |
| 4 | A piece of the glasses' log. | `GlassesSession.log()` | `link_service.rs` |
| 10, 11, 12 | Update of io-local from the phone: begin (size, CRC-32, SHA-256), data pieces, commit. | `GlassesSession.install()` | `link_service.rs` |
| 20 to 23 | Read-only backup of the storage chips. | `GlassesBackup.swift` | `io-local-storage/src/backup.rs`, re-exported by `io-local-bt` as `store_backup` |
| 24 to 28 | Storage for kept sound: test, status, forget, keep switch, reading the kept sound. | `GlassesStorage.swift` | Dispatched in `link_service.rs` (kinds 20 to 28 go to the storage provider) |
| 32, 33, 34 | Microphone stream: control and status, read a block, "blocks are waiting". Kind 32 also carries the battery switches of Maintenance. | `GlassesAudio.swift`, `Model/GlassesEars.swift` | `link_service.rs` |
| 30, 31, 35, 36, 37, 40 | Retired. The firmware does not answer them, and the numbers are not used again. | None | None |
| 38 | The test of the extra memory. `{"step":5}` (30 s), 6 (10 min), 7 (1 h) or 8 (until asked) starts it, `{"step":9}` reads the pattern back now, `{}` asks how it stands. Steps 1 to 4 and `release` are retired, and their numbers are not used again. The answer has how the test stands (`r5`: 0 or absent not made, 1 going, 2 passed, 3 failed, 4 stopped), `off` and `want` in seconds, `lies` while the pattern waits, `chg` words and `flip` bits changed, `w5` the reason, `at` the address of a wrong word, and `no` with the reason when it is refused. | `ExtraMemory.swift` | `link_service.rs`, `io-local-hal/src/psram_trial.rs`, `io-local-firmware/src/extra_memory.rs` |
| 50 | The compass. `{"mark":N}` asks for a step of the set-up (1 to 6 a pose: north, east, south, west, looking down, leaning right; 7 and 8 start and end turning the glasses in the hand; 9 forgets the poses and the saved direction); `{"cx":..,"cy":..,"cz":..,"cr":..,"fx":..,"fy":..,"fz":..}` hands the glasses a calibration to take up and save (tenths of a microtesla, thousandths; out of range is refused); `{"decl":D}` the declination and `{"trim":T}` the walking correction, tenths of a degree (at most 40 and 15 either way), both saved; `{"live":1}` asks for the heading and keeps the compass read for five seconds more with the display asleep; `{}` only asks how it stands. Keys may go together. The answer is two pieces of JSON: the first with the state, the heading (`hd`, -1 for none), whether it counts from true north (`tn`), the declination (`dc`, 9999 for none) and the trim (`tr`); the second, in the bytes, with the last pose's readings, the fit, the mount angles, the mapping found, and what is kept and from where (`cal`: 1 the saved settings, 2 the phone, 3 a set-up). | `CompassSetup.swift`, `CompassKeep.swift` | `link_service.rs`, `io-local-imu/src/mag_setup.rs`, `io-local-firmware/src/compass.rs` |
| 51 | The settings that chips keep only while a battery feeds them. Lens sends `{}` and only asks. The answer has how they compare (`st`: 0 not looked yet, 1 the same, 2 different, 3 taken in at this start, 4 failed), how many differ (`diff` of `of`), and which chips were read. | `HeldRecord.swift` | `held.rs` |
| 52 | Mark my own voice: `{"on":1}` or `{"on":0}` switches it, `{}` only asks. The answer has whether it is on (`on`), whether the pickup is open now (`open`), and whether the glasses only measure and do not listen (`only`). It also has whether levels are logged each second (`mea`), the last levels of the microphone and the pickup (`l`, `p`), how many of how many frames were marked (`n`, `of`), and why it is not used (`why`: `open`, `full`, `reset` or `time`). | `WearerMark.swift` | `link_service.rs`, `wearer.rs` |
| 60 | Collect sound in blocks: `{"on":1}` or `{"on":0}` switches it, `{}` only asks. The answer has `on`, `reads`, and why it went off by itself (`why`). It is off at every start of the glasses. | `MicBlocks.swift` | `link_service.rs`, `io-local-hal/src/mic_blocks.rs` |

The glasses record into blocks and keep each one until the phone says it has it. The phone writes a block to its own disk before it acknowledges it. Sound is ADPCM. Glasses with an older build could be asked for Opus, so Lens can still decode it.
When a link that worked drops, Lens asks for the glasses again at once. iOS holds that request while Lens sleeps. If the link did not work for ten seconds, Lens waits five seconds first. With Bluetooth off it waits until Bluetooth is on. After a restart of the iPhone it starts once you have unlocked the phone. If the glasses were open and are gone for 15 minutes, Lens posts "Lens lost the glasses. Open Lens to bring them back.", at most once in 24 hours.

io-local starts with its own defaults for the settings record: brightness, picture distance and the like. Lens saves the last record it wrote and writes it back on the next connection (`GlassesLink.ready`). If the firmware changed in between, it writes only the settings that both versions know. The settings made on the glasses, such as Look Around, Motion, Crown, Extra memory and Eye fit, and the compass calibration are saved on the glasses' own storage chip. Lens reads these settings from the glasses and changes one at a time. It does not keep them and does not send them at a connection.

The menu on the glasses is Navigation, Apps, Teleprompter, Settings, Ask, Dashboard, To-dos, Live, Translate, Agents, Day. Agents is there only when the relay has Herdr or Orca. The relay says so in `hasAgents` of `/api/glance`. Lens sends it on as the dashboard field `hasAgents`, once after each connection and then only when it changes. The glasses save it (`saved.rs`, key 16) and use it the next time the menu opens. Without a relay Lens sends `0`. When the relay is older and does not say, or cannot be reached, Lens sends nothing and the glasses keep what they have. Firmware without this field refuses it and shows Agents always.

### How the app talks to the relay

This part is for Lens with a relay. On this phone, Lens calls the AI provider itself (`OnPhone/ProviderClient.swift`) and asks the relay for nothing.

`Model/Relay.swift` is the client. The relay is your own (`relay/server.mjs`). The app reaches it over HTTPS at the address that you typed, or at one of the two. Each must be an `https://` URL. With two addresses, Lens tries the one at home first when the network changes, and goes to the other if there is no answer in 1.5 seconds.

The relay holds the AI key, so Lens needs none. The relay binds to localhost. `tailscale serve` publishes it and tells it which account calls. The relay answers only its owner.

If you chose the relay and gave no address, the glasses still connect. All-day listening does not start, and nothing is sent.
If the relay does not answer, Lens keeps each sentence on the phone's disk and says "The relay does not answer. Lens keeps what you say." It keeps up to 200 MB, about seven hours of speech, and sends the sentences when the relay is back. They go into the transcript of the day at their own time, without cards. When you turn listening off, Lens deletes them. The pieces of a meeting wait in the same way.

Lens asks for the dashboard every 15 seconds while you use the glasses, and every five minutes otherwise.

The app calls these kinds of endpoint:

- Health: `/api/health`. It also says which model answers and what the assistant is called.
- Meetings and listening: start, upload audio pieces, finish, list, read and delete meetings, and correct what was TV (`/api/meetings...`). `/api/proactive` takes one sentence and may return a card. `/api/transcribe` and `/api/translate` serve Ask and Translate on the glasses. Translate asks with `early=1`, which gives the words first, and gets the rest from `/api/translate/rest/<id>`.
- Ask: `/api/ask`. The earlier turns of the conversation go with the question.
- Memory: `/api/memory/...`, `/api/briefing/...`, `/api/nudges`, `/api/prep`. `/api/proactive/later/<id>` gives the card for the talk a sentence was part of, asked for once when the talk pauses. DELETE on it, when you pause listening, stops that card.
- Voices: list, enrol, rename, merge and delete (`/api/voices...`).
- Names and terms: `/api/vocabulary`.
- Wake phrase: `/api/wake-phrase`.
- Dashboard feed: the phone's calendar, weather, battery and reminders go up (`/api/dashboard`, `/api/reminders`). The glance feed, agents, recent meetings and to-dos come down (`/api/glance`, `/api/agents...`, `/api/recent`, `/api/todos`, `/api/todos/done`). A to-do that you add or remove in Lens goes up to `/api/todos`.
- Navigation: street lines around a position (`/api/roads`), on a route, and with no route if you switched that on.
- Marked moments: `/api/marks...`.
- Glasses maintenance: the io-local update and its payload, the stock install package and its files, firmware and dashboard-app status when the desktop holds the link, glasses settings through the desktop, and "release the glasses" (`/api/glasses/...`).
- Mirror: `/api/mirror`, only while the mirror is on.
- Hosted apps: `/api/hosted-apps` and `/api/hosted-apps/<name>.rpk`.
- Backup: `/api/glasses-backup/next` (from `GlassesBackup.swift`).
- Logs: `/api/glasses-log` and `/api/phone-log`.

The phone calls the Apple services itself: WeatherKit, MapKit and EventKit (calendar and reminders). These calls do not go through the relay. A hosted app that you allowed to reach a host also calls it from the phone, and so does a data card.

## What can be controlled from the app

The defaults are the ones in the code. "Off" means the stored value is false until the user changes it. "Glasses connected" means the control is disabled until the phone holds the link.

The risk notes repeat the text that the app shows and the comments in the source. I did not test each risk on the glasses.
I have not tried these on an iPhone yet: Lens without a relay, alarms, the teleprompter, replies, data cards, marked moments, "Leave out TV and podcasts", the rules for alerts, the choice of calendars and reminder lists, and "Collect sound in blocks".

### Record tab (`Views/Views.swift`, `RecordView`)

Voices by name need a relay. On this phone, all-day listening waits for the wake phrase and lets the rest go, unless "Keep the text of everything heard" is on. Cards are off there until you turn them on.

| Screen | Control | What it does | Default / notes |
|---|---|---|---|
| Record | Round button: Start meeting / Stop and write up | Phone, and relay if you use one. With a relay, `MeetingRecorder.start()` opens a meeting on the relay and uploads pieces of what the glasses' microphone hears, as WAV files. `stop()` asks the relay to finish and write it up. Without a relay, the phone turns the sound into text a stretch at a time and deletes the sound. When you stop, your AI provider or Apple's model writes it up. | Not recording. The glasses must be connected. If they are not, Lens says so and records nothing. If they go away during a meeting, it waits for them. Without a relay, a meeting goes on after Lens was closed if you open Lens within three hours of the last word. |
| Record | Listen all day | Phone, and relay if you use one. `ProactiveCards.on`. With a relay, each finished sentence goes to it. A card may come back and is shown on the glasses. The day's transcript is kept on the relay. Off also stops the all-day session. | On, but nothing is heard before you agreed (`ListeningConsent`). An install that listened before there was a question goes on. A value switched by hand is kept. |
| Record | Only people I've named | Relay. `ProactiveCards.namedOnly`. Uploads carry `known=1`, and the relay leaves out voices that have no name. | Off. Disabled until the relay knows your voice. Not shown without a relay. |
| Record | Leave out TV and podcasts | Phone, and relay if you use one. `leaveOutMedia`. Speech that sounds like a TV or a recording is shown in grey. It makes no card, task or memory. In the transcript you can correct a stretch with "This was real" or "This was TV or a recording". | On. It can be wrong both ways. |
| Record | Only with the glasses | Phone. `ProactiveCards.withGlassesOnly`. Nothing heard leaves the phone while the glasses are not connected (a drop of under two minutes does not count). | On, for a new install too (`LensDefaults.onlyWithGlasses`). A value switched by hand is kept. |
| Record | Pause for 30 minutes / Resume now | Phone and glasses. `ListeningPause`. Nothing heard is kept or sent until the pause ends. The glasses are told the end time. A meeting you record yourself carries on. | Not paused. |
| Record | Timers: Cancel | Phone and glasses. `Timers.cancel`. Removes the timer and tells the glasses. The glasses show the three that end first. When one ends, the phone rings too, with a notification. | Shown only while a timer runs. |
| Record | Write-up link | Opens the meeting that just ended. | Shown after a meeting. |
| Record | Ask (toolbar) | Opens the Ask screen. | |
| Ask | Text field and Ask | Relay, or your AI provider or Apple's model without one. Shows the answer. Without a relay, an answer about the past has a "Where this was said" link. A reminder or timer in the answer is added on the phone. | |

### Drive tab (`Views/NavigateView.swift`)

| Screen | Control | What it does | Default / notes |
|---|---|---|---|
| Drive | Driving / Walking | Phone. How you travel. Apple Maps is asked for a route of that kind. You can also change it on the glasses. | Driving. |
| Drive | Where to? field, suggestions, Search | Phone and glasses. `Navigator.start`. Apple Maps finds the place and the route. The next turn and a small map go to the glasses. Street lines come from the relay. Without one they come from Apple Maps, and only near the turns ahead. If you leave the route, Lens finds another by itself. | Asks for location permission. If iOS ends Lens during a route, the glasses ask you to open Lens, and the route then goes on. |
| Drive | Clear (x) | Empties the field. | |
| Drive | From your calendar | Starts a route to the place of a coming calendar entry. | Shown only if calendar access was already given. |
| Drive | Recent | Starts a route to a recent place. Long-press, Remove: forgets it. | Kept on the phone. |
| Drive | End route | `Navigator.stop()`. Takes the route off the glasses. | |
| Drive | Show the map with no route | Phone, and relay if you use one. The Navigation page on the glasses shows the streets around you. It works while Lens is open on the phone and that page is in front. Your position goes to Apple, and with a relay to the relay too. | On without a relay. Off with one until you turn it on. |
| Drive | Speed while driving | Phone. As your region, mph or km/h. No speed limit is shown. | As your region. |
| Any tab | Driving or walking bar: tap, or End | Tap shows the Drive tab. End stops the route. | Shown while a route runs and another tab is open. |
| Share sheet | Send to Lens | The share extension hands a place to Lens, which starts the route. A text opens as a new script in the teleprompter. | Not in the build from `project-public.yml`. |

### Memory tab (`Views/MemoryView.swift`)

With a relay the tab shows the write-ups that the relay makes. Without one it searches the text that is kept on the phone, and there are no write-ups of a day.

With a relay:

| Screen | Control | What it does | Default / notes |
|---|---|---|---|
| Memory | Day / Week / Month | Picks the span. The relay writes it up on first asking (`Relay.memory`). | Day. |
| Memory | Earlier, Later, and a day on the calendar | Picks the date. | Today. Days ahead are disabled. |
| Memory | Still open: Done / Later / Drop | Relay. `Ahead.answer` posts the answer for that item. | Shown when nudges are on and there are any. |
| Memory | This morning | The lines of the morning briefing. | Shown on a day that has a briefing. |
| Memory | Marked: Delete this mark | Phone and relay. The moments that you marked that day, each with the words of the two minutes before it. You mark one with two taps on the temple, or with the wake phrase and "mark that". | Shown when there are any, also without a relay. The glasses keep a mark until the phone has it. |
| Memory | Day by day row | Opens that day. | In a week or month write-up. |
| Memory | Share this report | Shares the write-up as plain text through the iOS share sheet. | |
| Memory | Recordings (toolbar) | Opens the list of meetings. | |
| Memory | Voices | Opens Voices. | In the People panel. |
| Memory | Pull to refresh | Reloads from the relay. | |
| Meetings | A row | Opens the meeting: the main point, decisions, tasks, summary and open questions, what you marked, and a Transcript disclosure. Tap a line of the write-up to see the words that it comes from. | |
| Meeting | Add to Reminders | Phone. Adds one task of the write-up to Apple Reminders. | |
| Meetings | Swipe to delete | Relay. Deletes the meeting there. | No confirmation. |
| Meeting | Share (toolbar) | Shares the write-up. | |
Without a relay (`OnPhone/App/PhoneMemoryView.swift`, `PhoneMeetingsView.swift`):

| Screen | Control | What it does | Default / notes |
|---|---|---|---|
| Memory | Search, or ask what was said | Phone. As you type it searches the kept text by word and by time. Ask sends the question and the passages that it found to your AI provider, or to Apple's model. The answer names the lines that it comes from. | The search stays on the phone. If nothing fits, the glasses say "Not in what I heard." |
| Memory | Clear | Removes the answers from the page. | |
| Memory | Keep the text of everything heard | Phone. The same switch as in Settings, This phone. | Off. Shown here only while it is off. |
| Memory | Day / Week / Month, and the calendar | Shows the conversations of a day, or the days of a week or month. | Day. |
| Memory | A conversation | Opens the text of that day. Swipe a line to delete it. The menu of a conversation deletes all of it. | |
| Memory | Delete this day | Phone. Deletes the text of that day. | Asks to confirm. |
| Meeting | Write it up now, Write it up with your AI key, Write it up with Apple's model | Phone. Makes the write-up, or makes it again. | A write-up that failed is tried again when you open Lens. Apple's model can miss a decision, or who took on a task. |
| Meeting | Add to Reminders | Phone. Adds one task to Apple Reminders. | When your AI provider wrote it up, your own tasks go there by themselves. |
| Meeting | Share, Delete | Phone. | Delete asks to confirm. |

### Glasses tab (`Views/GlassesView.swift`)

| Screen | Control | What it does | Default / notes |
|---|---|---|---|
| Glasses | Apple Weather mark, Other data sources | Shown under the small dashboard while it has weather. The link opens Apple's page of weather sources. | Apple asks for both where its weather is shown. |
| Glasses | Connect from this phone | Phone. `GlassesLink.enabled`. On: Lens asks the relay to let go of the glasses and holds the Bluetooth link itself. Off: the desktop keeps the link and Lens changes settings through the relay. | Off. Turning it on is what asks for Bluetooth permission. |
| Glasses | Press to send what I say | Phone. `confirmBeforeSending`. On: a dictated draft waits for a press on the glasses. Off: it is sent after three seconds. | Off. |
| Glasses | Always translate | Phone. `PhoneMicrophone.spokenLanguage`. The language of the other person for Translate. "Any language, both ways" learns the other person's language from what they say, or from you when you say "in German". Then your English comes back in it. Without a relay it tells apart up to four languages besides English, those whose speech from Apple is on the phone, and it answers at the end of a sentence. "English" shows captions. The other choices are one language, or one language and English. Applies the next time Translate starts. | Any language, both ways. |
| Glasses | Show how to say it | Phone and relay. `TranslateSaid.wanted`. What you say in English comes back with a say-it line to read aloud, such as "GOO-ten MOR-gen". A language that the glasses cannot draw always comes that way. Lens shows it as written. | On. |
| Glasses | Brightness | Glasses. Written to the settings record. | Read from the glasses. A brightness that you set stays for five seconds and then follows the light, unless automatic brightness is off. |
| Glasses | Automatic brightness | Glasses. The brightness follows the light. Turn it off to hold one level. | Read from the glasses. |
| Glasses | Screen height | Glasses. Where the picture sits on the panel. | Shown only if the firmware has the setting. |
| Glasses | Picture distance: Near / Middle / Far | Glasses. | Read from the glasses. |
| Glasses | Look up to wake | Glasses. The head-up angle, 0 to 60 degrees, with a slider or in steps of 2. "Set from where I look now" counts four seconds and sets it two degrees below where your head is. It refuses an angle under 5. | 20 in the app's model until read from the glasses. |
| Glasses | Dashboard stays | Glasses. How long the dashboard stays after you look up: 3, 5, 10, 12 or 15 seconds, or until dismissed. | 12 seconds. "Until dismissed" ends after ten minutes. Not shown for older firmware. |
| Glasses | On the glasses: Look Around, Motion (Full / Reduced), Crown (Light / Medium / Firm), Hold to open, Extra memory | Glasses. The same settings as in the Settings list on the glasses, saved there. A change on the phone applies at once. Extra memory keeps the clock of 64 MB of memory on while the glasses are open, at about 2 mA. That is about a tenth of the battery in a day. Nothing uses the memory yet. A line under the switch says if it is ready, and why not. | Read from the glasses. Disabled when the glasses are not connected. Not shown if the firmware does not have the message. |
| Glasses | Left eye, Right eye, Side to side, Back to how it comes | Glasses. Lines up the pictures of the two eyes. The same setting as Eye fit on the glasses. | No change. Not shown if the firmware does not have it. |
| Glasses | Save | Relay. Sends the settings to the desktop, which passes them on. | Only when Connect from this phone is off. |
| Glasses | Phone notifications, To-dos, Alarms, Apps, Teleprompter, Dashboards, Mirror, Maintenance | Open those pages. | |
| Glasses | Pull to refresh; Retry on an error | Reads settings again. | |
| Glasses, Dashboards | The creator page | Phone. Designs are files in Lens. While the page is open the glasses show the design and store nothing. | The glasses get their home back when you leave the page. |
| Glasses, Dashboards | Send to glasses, and the list On the glasses | Glasses. Stores a design in one of eight places and makes it the home page. The list can choose, rename and delete. | Built in. The glasses can store a design only if they keep sound (see Maintenance). Not shown for older firmware. Not yet run on the real glasses. |
| Glasses, Dashboards | Set up a data card | Phone. A label, an `https` address, which value of the answer to show, and how often to fetch it: every 5, 15 or 30 minutes, hour, 3 hours or 12 hours. You switch on the address yourself. | Three cards. Opened from the creator page. Fetched only while the glasses are connected. |
| Glasses, To-dos | Add a to-do; tap; swipe left; Done just now | Phone, and relay if your to-dos are there. Adds one, finishes one, removes one, or puts one back. | The to-dos are in Apple Reminders or on the relay, as you chose in Settings. |
| Glasses, Mirror | Start for 2, 5 or 15 min; Stop | Glasses. They send a copy of what they show, up to 10 pictures a second. It ends by itself when the time is up, when you fold the glasses, when the link or Lens is gone, under 15 percent battery, or too warm or too cold. | Off. Needs firmware with the mirror. Not yet run on the real glasses. |
| Glasses, Mirror | Green / Grey | Phone. How the picture looks here. | Green. |
| Glasses, Mirror | On your computer | Shows the address of the relay's `/mirror` page, which shows and records the picture. | Only with a relay. Pictures go there only while the page is open. |
| Any tab | Mirror on, Stop | A bar at the top while the mirror is on. The glasses show a ring with a dot. | |
| Glasses, Alarms | Add an alarm, On, Delete | Phone and glasses. A time, the days or once, and a name. The glasses ring by themselves, with a light and a page for a minute, also when the phone is away. You can also set one by voice. | At most four. The name stays on the phone. Folded glasses wait until you open them. The iPhone rings too, with a notification, for half a minute. Silent mode and a Focus mute it. |
| Glasses, Alarms | Stop, Snooze 9 minutes; OK on a missed one | Phone and glasses. On the glasses, press the crown to stop. A turn or a tap snoozes. | Shown while an alarm rings or was missed. |
| Glasses, Teleprompter | New script, Edit, Delete | Phone. The scripts are files in Lens. | At most 200. Delete can also remove the script from the glasses. |
| Glasses, Teleprompter | Send to glasses, Take off the glasses | Glasses. Stores the script there, so it can be read without the phone. | Eight places. The glasses can store a script only if they keep sound (see Maintenance). |
| Glasses, Teleprompter | Start, Pause | Glasses. Opens the script, which scrolls after three seconds. On the glasses, press the crown to scroll or pause, turn it for the speed or one line, and tap the temple to go back a paragraph. | 130 words a minute until you change it. |
| Glasses, Teleprompter | Follow my voice, On the glasses (Scrolling / Line by line), Language | Phone and glasses. The script moves with your voice. Apple's speech recognition on the iPhone finds the place, also with a relay. The words are not kept and go nowhere. | Off, for each script. Needs newer firmware. Not yet tried on real glasses. |
| Glasses, Teleprompter | Practise following | Phone. Shows on the phone how a script follows. You read aloud with the glasses on, or type. | |
| Notifications | Show phone notifications | Glasses. Lens sends the list of allowed apps. iOS asks to pair on first use. The notifications go from the phone to the glasses directly. | Off. |
| Notifications | One switch per app | Glasses. Adds or removes that app. | Messages, Phone, Teams and Outlook on; the rest off. An app that is not in the list needs "All other apps". |
| Notifications | All other apps | Glasses. Lets through every app not in the list. | Off. |
| Notifications | Answer messages | Opens the page for ready replies. See [Answer messages](#answer-messages). | |
| Notifications | Show an alert for | Glasses. 5, 7 or 10 seconds. | 7 seconds. This row and the three below are not shown for older firmware. |
| Notifications | Do not disturb: In a meeting, With the teleprompter open, While navigating, While the mirror is on | Glasses. Holds alerts at those times. The glasses keep the last 20 alerts until they are switched off. | All off. |
| Notifications | Quiet hours, From, To | Glasses. Holds alerts between two times. | Off. 22:00 to 07:00. |
| Notifications | Let through: Calls, Alarms | Glasses. Shows these although alerts are held. | Off. Shown when something is held. They need the switch of the Phone or the Clock app. |
| Apps | Choose a file on this phone, Look on my computer, Add | Phone and relay. Adds a hosted app from an `.rpk` file. | At most 8 apps. |
| Apps | See my next calendar entries | Phone. Lets the app read the next timed entries. | Off. Shown only if the app asks. It also needs the calendar switch in Settings. |
| Apps | Reach (a host) | Phone. Lets the app reach that host over https. | Off. One switch for each host that the app names. Hosts on the refused list have no switch. |
| Apps | Set up | Phone. The form that the app asks for, such as an address, a token, or a choice from a list that the app fills. | Shown only if the app has a form. Secrets are in the keychain. |
| Apps | Talk to (an address) | Phone. Lets the app reach one device on the home network, or one of yours over Tailscale. The switch is in the form too. | Off. Off again after the address changes. A Tailscale address works only while Tailscale is on. |
| Apps | Show a notice when it is closed | Phone. Lets the app leave one notice with Lens. | Off. Shown only if the app asks. At most 6 an hour are shown, for all apps together. |
| Apps | Clear saved data | Phone. Empties what the app saved for itself. | |
| Apps | Remove | Phone. Deletes the app and what you allowed it. | |

### Answer messages

This is for Messages, WhatsApp and Telegram. You choose a ready reply on the glasses, and it waits on the iPhone as a
notification. Tap it to send. iOS does not let Lens send a message by itself.

| Control | What it does | Default / notes |
|---|---|---|
| Ready replies | Phone. Up to three texts of at most 40 letters. The glasses get them when you open Reply. | Yes, On my way, Call you later. |
| Send without a tap | Phone. Your own shortcut sends the reply in Messages. | Off. Needs iOS 27, the shortcut, and a test that went through. |
| Make the shortcut | The steps for the shortcut "Lens Reply". It looks the name up in your contacts and sends only if exactly one contact has it. | |
| Test it | Sends a real message to the contact that you name. Name yourself. | |

Without the tap, Lens sends nothing until it has seen a group message that the iPhone marked as one. A reply to a group
always waits for your tap, and so does one in WhatsApp or Telegram.

### Maintenance (`Views/MaintenanceView.swift`)

The screen calls these "the things done rarely and with care".

| Screen | Control | What it does | Default / notes |
|---|---|---|---|
| Maintenance | Update the glasses | **Firmware write.** Fetches the io-local build from the relay, or without a relay the newest signed release from GitHub, checks its size and SHA-256, and sends it over the link (`GlassesSession.install`). The glasses check it whole, write it and restart. | Shown when the relay's build differs from the one on the glasses. Glasses connected. App text: the stock firmware beside it is not touched; if the update was not written whole the glasses fall back to the stock firmware. The glasses refuse below 20% battery. |
| Maintenance | Other versions | **Firmware write.** Puts another published io-local on the glasses, also an older one. | Shown without a relay, once a release was found. |
| Maintenance | Install from the stock firmware | With a relay, opens Install firmware. Without one, opens Install io-local. Both are below. | For a first install or after a roll back. |
| Maintenance | Back up the glasses / Stop | Needs a relay. Copies the glasses' storage chips to the relay. The relay decides what to ask; the phone only carries. Stop keeps what was copied and a later run carries on. Without a relay it says so and copies nothing. Use Settings, This phone, Backup there. | **Read-only**: nothing on the glasses is changed. Takes half an hour to an hour. The copy holds the glasses' pairing keys, so keep it private. |
| Maintenance | Compass | A status line: "Compass: set up · error about N° · facing D° true" (`CompassKeeper.statusWords`), and under it "Checked while walking: off by about N° (M walks)". Each time the glasses connect and each time this screen opens Lens asks how the compass stands (`CompassKeeper.sync`): a calibration of the glasses' that Lens does not hold is copied into this phone's settings; glasses that report none are sent Lens's copy; the declination goes when it differs by more than a degree, and the trim when it differs. "Check while I walk, for 15 minutes" turns the phone's location on for that long so walks can be taken without a route; walks are taken during any route on foot as well. Twenty walks of eight steady seconds are taken after a set-up, then it stops; if they agree (scatter of 6° or less) one correction of at most 15° is sent and saved on the glasses. "Set up again" asks first, then forgets the direction on the glasses and in Lens and opens the guided screen (`Views/CompassSetupView.swift`). A link `lens://compass-restore?c=X,Y,Z&r=R&f=X,Y,Z[&e=E]` (tenths of a microtesla, thousandths, tenths of a degree, as the glasses' log gives them) puts a known calibration into Lens, which sends it to the glasses in place of what they hold. Lens shows the numbers and asks first. It refuses numbers that cannot be right. | Glasses connected. The glasses write only their compass chip's four usual registers. The glasses save the calibration, the declination and the trim in their saved settings and keep them through a restart. The phone's location is used only on the phone: the declination and the bearing to walk go to the glasses, sums of angles go to the journal, never a place. |
| Maintenance | Slower processor while the display is off | **Battery trial.** Allows half clock speed while the display is off. | Off, and off at every start of the glasses. Risk (app text): listening may stutter or lose a little sound; the glasses go back to full speed by themselves. |
| Maintenance | Deeper rest while folded | **Battery trial.** After twenty seconds folded: half clock speed, the phone is asked to wait up to 1.5 seconds for the glasses, and the radio sleeps between its events. | Off, and off at every start. Risk: the link may drop while folded; opening the glasses puts everything back. |
| Maintenance | Deep sleep after 10 minutes folded | **Battery trial.** The glasses end the link and stop advertising until opened or put on a charger. Nothing reaches them meanwhile. | Off, and off at every start. |
| Maintenance | Settings the batteries keep | Glasses. Shows if the settings that some chips hold only while a battery feeds them are the same as in the copy on the glasses. | **Read-only**. The glasses compare them about 1.5 minutes after a start. |
| Maintenance | Look at the record area | Glasses. Reads 16 places in the glasses' memory and says which are empty. | **Read-only**. |
| Maintenance | Mark my own voice | **Trial.** `WearerMark.ask`. The glasses open the bone-conduction pickup in the temple and measure how loud it hears you. They only measure for now. **They do not listen while this is on**: nothing is written down and the wake phrase is not heard. The sound of the pickup stays in the glasses. | Off. It ends by itself after ten minutes. |
| Maintenance | Collect sound in blocks | **Trial.** `MicBlocks`. The microphone fills blocks of sound by itself, so that the processor of the glasses sleeps more while they listen. | Off, and off at every start of the glasses. Not used while "Mark my own voice" is on. If it does not work, the glasses go back to the usual way. |
| Maintenance | Speech trial | Phone. Opens a page that tests if the iPhone can turn what the glasses hear into text by itself, also while it is locked. | No sound leaves the phone for it. It needs iOS 26 or later. |
| Maintenance | Extra memory: Clock off for, Does the memory keep its contents with the clock off? | **Trial.** `ExtraMemory`. Writes a pattern to 1 MB, lets the clock go for 30 s, 10 min, 1 h or until you ask, and reads it back. The glasses do this alone and keep the result until they restart. The extra memory is not ready meanwhile. With a relay, a copy of the glasses' log goes to it after the test. | Needs the Extra memory switch on and ready. The glasses refuse in their first 75 seconds, when folded, during an update, with a battery under 20%, or when the batteries are warm. Not proven on the glasses. |
| Maintenance | Extra memory: Check the pattern now | Trial. Reads the pattern back at once. | Enabled while the pattern waits. |
| Maintenance | Test ship mode (on the charger) | **Trial, switched off.** Asks each battery to cut itself off, once. | The button cannot be pressed. After this test the displays stayed dark. It comes back when a log from the glasses confirms a clean start on the charger. |
| Maintenance | Keep sound on the glasses while the phone is away | `GlassesStorage.keepByDefault`, each time the glasses connect. If they do not keep sound yet, Lens asks once before anything is written. After a yes, Lens switches it on by itself unless it was switched off here (the storage test if needed, where the glasses erase, write and read back one unused block, then the takeover of the stock firmware's data area, which cannot be undone). The glasses remember it as a mark on their storage chip, so after a restart they keep sound before the phone is back. Sound heard away from the phone is then kept for hours and fetched later, and the glasses' saved settings and compass are written to the last four blocks of the same area. | Off until you say yes. "Not now" is not asked again, and the switch here asks the same question. Where the glasses kept sound already, it is on and nothing is asked. Off asks to confirm: sound heard while the phone is away is then lost after a few minutes, and what the glasses hold is erased. An off made here is noted (`glassesKeepSound` = "off") and Lens does not switch it back on. The glasses refuse in their first 75 seconds and during an update; Lens tries again. Settings already saved on the glasses go on being saved while this is off. Dashboards and scripts can be stored on the glasses only after a yes. |
| Maintenance | Forget what the glasses are holding | **Destructive.** Erases the sound held on the glasses. | Asks to confirm. What the phone has not fetched is lost. |

How the trials behave, from `Model/GlassesEars.swift` and `io-local-bt/src/link_service.rs`:

- The three battery switches go with the audio control message (diagnostics kind 32).
- The firmware starts with every battery trial and "Collect sound in blocks" off.
- If the glasses restart while a trial is on, Lens switches all the battery switches off and says so.
- The app's text says a switch is taken up within ten seconds while Lens is listening.

### Install firmware (`Views/FirmwareUpdateView.swift`)

| Screen | Control | What it does | Default / notes |
|---|---|---|---|
| Install firmware | Download and check | Fetches the install package from the relay, checks every file's size and SHA-256, opens a fresh link and asks the glasses whether they would take it. | Writes nothing. If the glasses already run the custom firmware, the page says so in one message and has a Go back button. |
| Install firmware | Confirmation field and Install on the glasses | **Firmware write.** Sends the package. The glasses pull the files and install by themselves. | Enabled only after a passing check and after typing the first eight characters of the package hash. Keep the glasses awake, charging and next to the phone, with Lens open, until they restart. |

The page also has "Install without the relay", which opens the page below.

### Install io-local (`Views/FirstInstallView.swift`)

The steps are in [Install from the iPhone alone](../io-local/README.md#install-from-the-iphone-alone).

| Screen | Control | What it does | Default / notes |
|---|---|---|---|
| Install io-local | Check the glasses | Asks the glasses for their version, battery and room. | Fetches and writes nothing. |
| Install io-local | Go on with the trial | For glasses on a newer 1.0 version. You type "trial" first. | Risk (app text): the glasses may not start again, and there may be no way back. |
| Install io-local | Download from RayNeo, Allow mobile data | Phone. Gets the stock file, about 11.5 MB, from RayNeo's server, and io-local from GitHub. | Asks before it fetches. RayNeo sees your internet address. |
| Install io-local | Choose the file | Phone. Takes your copy of the stock file. | Only the original is accepted. |
| Install io-local | Confirmation field and Install on the glasses | **Firmware write.** Sends the package that Lens made. | Enabled after every check passed and after typing 8 characters of the hash. Not yet run on real glasses. |

### Settings tab (`Views/Views.swift`, `SettingsView`)

| Screen | Control | What it does | Default / notes |
|---|---|---|---|
| Settings | What thinks for Lens | Chooses "My own relay" or "On this phone", and shows what each can do. | Asked the first time Lens opens. Nothing is lost when you change it. |
| Settings | Relay: At home, Away, Save | Phone. The HTTPS addresses of your relay. One is enough. | Empty until you type them. Lens asks when you choose the relay on the first opening. |
| Settings | Check | Relay. Calls the health endpoint of each address you typed and says whether speech-to-text is running. | |
| Settings | Coding agents | Relay. Says if the relay finds Herdr and Orca and how many agents there are, and how to add one. Adds and removes Orca servers. | Only with a relay. |
| Settings | Live notes during meetings | Relay. Audio uploads ask for notes as the meeting goes. | On. Not shown without a relay. |
| Settings | Wake phrase, Save wake phrase, Use the usual phrase | Phone, and relay if you use one. What you say to ask something while Lens listens all day. 2 to 4 words, letters only, at least 3 syllables, at most 32 characters, and not only everyday words. A phrase that breaks these rules is refused, with the reason. | Hey Claude when Claude answers, or Hey Assistant with another model. A phrase you typed is never changed. Not measured with real speech for other phrases. |
| Settings | Send notes as notifications | Phone. Each note is posted as a phone notification, which the glasses can mirror. | On. Not shown without a relay. |
| Settings | Show my calendar on the glasses | Phone, and relay if you use one. Adds coming calendar entries to the dashboard feed. | Off. Asks for calendar access. |
| Settings | Calendars | Phone. Which calendars are shown. | Shown while the calendar switch is on. All are on, also one that you add later. Entries that were cancelled or that you declined are not shown. |
| Settings | Show Apple Reminders as my to-dos | Phone and glasses. The to-dos on the glasses are your reminders, up to two weeks ahead. What you tick on the glasses is ticked in Reminders. | On without a relay, off with one. The glasses keep a tick while the phone is away. |
| Settings | Reminder lists: one switch per list, New ones go to | Phone. Which lists are shown, and where Lens puts a new reminder. | |
| Settings | Reminder lists: Quick items | Phone and glasses. Short things that you can add on the glasses, under "Add" at the end of To-dos. | At most 6, with 20 letters each. |
| Settings | Show the weather on the glasses | Phone, and relay if you use one. Adds Apple Weather to the feed. | Off. Uses location. |
| Settings | Show when to leave for the next event | Phone, and relay if you use one. Adds a drive time from Apple Maps. | Off. Uses location. |
| Settings | Send now, or Bring up to date without a relay | Sends the feed at once. | |
| Settings | Weather data link | Opens Apple's weather attribution page. | |
| Settings | Morning briefing | A few lines shown once when the glasses first connect after 5 in the morning. | On. |
| Settings | A nudge about what is still open | One open item a day. | On with a relay. Without one it is off, and it needs "Use what was said", an AI key and kept text. |
| Settings | A card before a meeting | With a relay, a card ten minutes before a calendar entry the relay knows something about. Without one, before an entry with other people. | On. Needs the calendar switch. |
| Settings | Evening summary | Without a relay. At most six lines about the day, after 20:00. | Off. |
| Settings | Use what was said | Without a relay. Sends the text of the day to your AI provider, for the briefing, the summary and the nudge. | Off. Needs an AI key. |
| Settings | Today | Without a relay. Shows the briefing and what is still open, with Done, Later and Drop. "Look back on today now" makes the summary at once. | |
| This phone | Allow speech recognition, the language you speak | Phone, without a relay. Turning the sound of the glasses into text. | iOS asks once. A language may need a download from Apple. |
| This phone | Who answers, Keep the key, Remove the key | Phone, without a relay. Apple's model, Claude, OpenAI, Gemini or your own AI server, and the key for it. | Apple's model needs no key. |
| This phone | Models, Check, Show the models I can use | Phone, without a relay. Check sends one or two tiny requests to the provider. | |
| This phone | May search the web | Phone, without a relay. For OpenAI and Gemini. | |
| This phone | Cards that come up by themselves | Phone, without a relay. Every sentence heard goes to the provider. | Off. |
| This phone | Translation | Phone, without a relay. The languages for Translate, with "Get speech from Apple" and "Get translation from Apple". "Every language" lists all that Apple can hear, and those that need a relay. | Each needs a download from Apple. iOS holds the speech of about five languages at a time. |
| This phone | Stop at a limit | Phone, without a relay. Nothing more is sent when the estimate reaches the limit. "At most a day" sets it, from $0.25 to $50. | On, $1 a day. Cards stop at four fifths of it. |
| This phone | While the phone was away | Phone, without a relay (`KeptRunner`). How much sound the glasses kept while the phone was away still waits, how much is text, and why it waits. Up to 15 minutes are done at once; of more, 10 minutes an hour, and all of it while the phone charges. | The sound stays on the glasses until its text is saved. |
| This phone | Keep the text of everything heard | Phone, without a relay. The text of live sound goes to the same place. | Off. |
| This phone | Text on this iPhone, Delete all of the text | Phone, without a relay. What was heard, a day at a time (`KeptText`). In no backup. | Asks to confirm. |
| This phone | Meetings on this iPhone, Delete all meetings | Phone, without a relay. The list of meetings. | Asks to confirm. |
| This phone | Backup: Make a backup, Put it back | Phone, without a relay (`LensBackup`). One file, locked with a passphrase, that you save with Files. It holds the settings, dashboards, kept text and day notes, and what only these glasses have if you leave that switch on. | The passphrase has at least 10 characters, and nobody can open the file without it. The AI key, sound, meetings, scripts, alarms and marks are not in it. Lens cannot put the part from the glasses back. |
| Settings | Voices | Opens Voices. | Only with a relay. |
| Settings | What listening does | Shows again what you agreed to. | |
| Settings | Privacy | Shows `PRIVACY.md`, which is in the app, and its address. | Works with no connection. |
| Settings | Names and terms, Save names and terms | Relay, or phone without one. Saves the list used to spell names in transcripts and write-ups. | Loaded from the relay. On the phone it holds at most 200. |

### Voices (`Views/VoicesView.swift`)

| Screen | Control | What it does | Default / notes |
|---|---|---|---|
| Voices | Teach my voice / Add more | Opens the sample sheet for your own voice. | Disabled until the relay has its voice models. |
| Voices | A person or an unnamed voice | Opens that voice. | |
| Voices | Only people I've named | The same switch as on the Record tab. | Off. |
| Voice | Name field, Save name / Name this voice | Relay. Names or renames the voice. | |
| Voice | This is (a named person) | Relay. Merges an unnamed voice into that person. | Asks to confirm. |
| Voice | This is me | Relay. Marks the voice as the wearer's. | |
| Voice | Add a sample | Opens the sample sheet for this voice. | |
| Voice | Merge into another person | Relay. Merges two entries for one person. | Asks to confirm. |
| Voice | Delete voiceprint / Forget this voice | Relay. Deletes the voiceprint. Old transcripts keep the name. | Asks to confirm. |
| Sample sheet | Name, Start recording, Stop, Record another, Try again, Done, Cancel | Phone and relay. Records 10 to 30 seconds from the glasses' microphone and sends it to the relay to learn. | Stop is enabled after 10 seconds. Recording stops by itself at 30. |

### Opening trouble (`App/Crumbs.swift`)

| Screen | Control | What it does | Default / notes |
|---|---|---|---|
| Lens closed while opening | Send this to your relay | Relay. Sends the opening trail to the glasses-log endpoint. | Shown only if the last opening ended by itself within 15 seconds. |
| Lens closed while opening | Open Lens normally | Starts the app as usual. | |

### Shortcuts (`Model/Intents.swift`)

| Screen | Control | What it does | Default / notes |
|---|---|---|---|
| Shortcuts app / Siri | Start Meeting Notes, Stop Meeting Notes | Start or stop a meeting recording. | Start opens the app. |
| Shortcuts app / Siri | Start Listening | Starts all-day listening. | Opens the app. |
| Shortcuts app / Siri | Pause Listening, Resume Listening | Pause for a number of minutes, or end the pause. | 30 minutes; 1 to 720 allowed. |
| Shortcuts app / Siri | Drive To | Starts directions to a place. | Opens the app. |
| Shortcuts app / Siri | Ask Lens | Asks a question and returns the answer. It works with a relay and without one. | |
| Shortcuts app | Get Reply from the Glasses, Check Who Gets the Reply, Reply Was Sent | The three steps of the shortcut that sends a ready reply (`Model/ReplyIntents.swift`). | See [Answer messages](#answer-messages). |

### Debug-only launch arguments

Debug builds read `-openVoices`, `-voicesShow` and `-memoryShow` for simulator screenshots. `-startTab` picks the first tab in any build. None of them is a user-facing control.
