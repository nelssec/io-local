#!/usr/bin/env bash
# The tests of Lens without a relay (Lens/OnPhone), run on the Mac: LENS_MAC_HOST is its ssh name, as in
# io-local/tools/test_lens_link.sh. They are a package of their own, put together on the Mac, so that the other
# harness is left as it is. Nothing here asks a provider anything: the network is a stand-in.
#
# What is said to the recogniser is spoken by the Mac's own voice into files, never through a speaker or a microphone.
# What is in Lens/OnPhone/App leans on the rest of Lens and is only compiled with the app.
# The rules and prompts shared with the relay are the copies in the app, run in JavaScriptCore against shared/prompts/vectors.json.
set -euo pipefail
cd "$(dirname "$0")/../.."
[ -f local.env ] && . ./local.env
MAC="${LENS_MAC_HOST:-mac}"
# The folder on the Mac. Name another, or only an end for it, for a second copy of this tree at the same time.
THERE="${LENS_ONPHONE_FOLDER:-${LENS_ONPHONE_DIR:-Developer/lens-onphone${LENS_MAC_SUFFIX:-}}}"
ios/OnPhoneHarness/prompts.sh --check
timeout 900 ssh -o BatchMode=yes "$MAC" "mkdir -p $THERE/Lens/Link $THERE/shared"
timeout 300 rsync -a --delete ios/Lens/OnPhone "$MAC":$THERE/Lens/
# What Lens/OnPhone/Install says to the glasses, it says with this.
timeout 300 rsync -a ios/Lens/Link/RNLink.swift "$MAC":$THERE/Lens/Link/
timeout 300 rsync -a --delete ios/OnPhoneHarness "$MAC":$THERE/
# The recovery code among the install files speaks to the glasses in the link's own envelopes.
timeout 300 rsync -a ios/Lens/Link/RNLink.swift "$MAC":$THERE/Lens/Link/
timeout 300 rsync -a --delete ios/Lens/Resources/prompts shared/prompts/vectors.json shared/prompts/media-cases.json ios/Lens/Resources/ai-prices.json "$MAC":$THERE/shared/
timeout 900 ssh -o BatchMode=yes "$MAC" 'cd '$THERE' && cat > Package.swift <<"P"
// swift-tools-version:6.0
import PackageDescription
let package = Package(name: "LensOnPhone", platforms: [.macOS(.v14)], targets: [
    .executableTarget(name: "OnPhoneHarness", path: ".", exclude: ["OnPhoneHarness/test.sh", "OnPhoneHarness/prompts.sh", "OnPhoneHarness/passage.txt", "shared", "spoken",
                                                                     "Lens/OnPhone/App"],
                      sources: ["Lens/OnPhone", "Lens/Link/RNLink.swift", "OnPhoneHarness"]),
])
P
mkdir -p spoken
speak() { [ -f "spoken/$1.wav" ] && [ "spoken/$1.wav" -nt OnPhoneHarness/passage.txt ] && return 0; say -v "$2" -o "spoken/$1.aiff" "$3" && afconvert -f WAVE -d LEI16@16000 -c 1 "spoken/$1.aiff" "spoken/$1.wav" && rm "spoken/$1.aiff"; }
speak ask Samantha "So anyway, that is done. Hey Claude, how many ounces are in a pound?"
speak names Samantha "Okay Zorbina, please tell Kaiserslautern that Priya has booked the crane."
speak passage Samantha "$(cat OnPhoneHarness/passage.txt)"
swift build -c release > build.log 2>&1; built=$?
grep -E "error:|warning: " build.log | grep -v SwiftDriver | grep "^/" | sed "s/$(printf "\\033")\[[0-9;]*m//g" | sort -u | cut -c1-300 | head -40
[ $built -eq 0 ] && cp shared/prompts/* shared/ai-prices.json .build/release/ && .build/release/OnPhoneHarness'
