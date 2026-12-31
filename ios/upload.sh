#!/usr/bin/env bash
# Send Lens to TestFlight. Run on the Linux machine: copies ios/ to the Mac, archives unsigned there,
# then exports and uploads (Apple signs it on upload). Local.xcconfig goes to the Mac with the rest.
#
# LENS_MAC_HOST is the ssh name of the Mac (default: mac). LENS_EXPORT_OPTIONS is the export options
# file on the Mac, from its home folder unless the path starts with a slash (default:
# Developer/lens/ExportOptions.plist, which is ios/ExportOptions.plist here). Set both in local.env.
#
# Both builds bring the io-local that io-local/build-candidate.sh made last (bundle-firmware.sh). With no
# such build, or one that did not pass its audit, nothing is uploaded.
#
# LENS_PUBLIC=1 makes the build for the public link, which Apple reviews: without the share extension
# (project-public.yml), and stopped if the call it uses is anywhere in the app.
set -euo pipefail
cd "$(dirname "$0")"
[ -f ../local.env ] && . ../local.env
MAC="${LENS_MAC_HOST:-mac}"
OPTIONS="${LENS_EXPORT_OPTIONS:-Developer/lens/ExportOptions.plist}"
./bundle-firmware.sh
PAYLOAD=$(sha256sum Lens/Resources/Firmware/io-local-payload.bin | cut -d" " -f1)
rsync -a --delete --exclude build --exclude DerivedData --exclude '*.xcodeproj' ./ "$MAC":Developer/lens/
ssh -o BatchMode=yes "$MAC" "OPTIONS=$(printf %q "$OPTIONS") PUBLIC=$(printf %q "${LENS_PUBLIC:-}") PAYLOAD=$PAYLOAD"' ; set -e
case "$OPTIONS" in /*) ;; *) OPTIONS="$HOME/$OPTIONS" ;; esac
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer LANG=en_US.UTF-8 PATH=/opt/homebrew/bin:$PATH
SPEC=project.yml; [ "$PUBLIC" != 1 ] || SPEC=project-public.yml
cd ~/Developer/lens && xcodegen generate --spec $SPEC >/dev/null
B=$(date +%Y%m%d%H%M); echo "build $B"
xcodebuild -project Lens.xcodeproj -scheme Lens -configuration Release -destination generic/platform=iOS \
  -archivePath /tmp/tf-lens.xcarchive -derivedDataPath /tmp/tf-dd-lens CURRENT_PROJECT_VERSION=$B CODE_SIGNING_ALLOWED=NO archive \
  > /tmp/tf-lens-archive.log 2>&1 || { grep -E "error:" /tmp/tf-lens-archive.log | head -8; exit 1; }
[ "$(shasum -a 256 < /tmp/tf-lens.xcarchive/Products/Applications/Lens.app/io-local-payload.bin | cut -d" " -f1)" = "$PAYLOAD" ] || { echo "error: the app does not hold the io-local it was given"; exit 1; }
# No build may hold the name of a real relay: the address is typed in the app. RELAY_HOST in Local.xcconfig is that of the owner.
HOST=$(sed -n "s/^RELAY_HOST *= *//p" Local.xcconfig | tr -d " ")
[ -z "$HOST" ] || ! grep -rqaF "$HOST" /tmp/tf-lens.xcarchive/Products/Applications/Lens.app || { echo "error: the relay name of Local.xcconfig is in the app"; exit 1; }
! grep -rqaE "[a-z0-9-]+\.tail[a-z0-9]{4,}\.ts\.net" /tmp/tf-lens.xcarchive/Products/Applications/Lens.app || { echo "error: a Tailscale name is in the app"; exit 1; }
# An unsigned archive carries no entitlements and export keeps only what the binary has, so add them here.
if [ "$PUBLIC" = 1 ]; then
  [ ! -e /tmp/tf-lens.xcarchive/Products/Applications/Lens.app/PlugIns ] || { echo "error: the share extension is in the public build"; exit 1; }
  ! grep -rqa "openURL:options:completionHandler:" /tmp/tf-lens.xcarchive/Products/Applications/Lens.app || { echo "error: the hidden call is in the public build"; exit 1; }
else
  codesign -f -s - /tmp/tf-lens.xcarchive/Products/Applications/Lens.app/PlugIns/LensShare.appex
fi
codesign -f -s - --generate-entitlement-der --entitlements Lens/Lens.entitlements /tmp/tf-lens.xcarchive/Products/Applications/Lens.app
xcodebuild -exportArchive -archivePath /tmp/tf-lens.xcarchive -exportOptionsPlist "$OPTIONS" \
  -exportPath /tmp/tf-lens-up -allowProvisioningUpdates > /tmp/tf-lens-upload.log 2>&1 || true
grep -E "Upload succeeded|error:|EXPORT FAILED" /tmp/tf-lens-upload.log | tail -3
# Keep the symbols, so an address in a crash can be turned back into a line of code.
mkdir -p ~/Developer/lens-symbols && rm -rf ~/Developer/lens-symbols/$B && cp -R /tmp/tf-lens.xcarchive/dSYMs ~/Developer/lens-symbols/$B
ls -t ~/Developer/lens-symbols | tail -n +9 | while read old; do rm -rf ~/Developer/lens-symbols/"$old"; done
rm -rf /tmp/tf-dd-lens /tmp/tf-lens.xcarchive /tmp/tf-lens-up'
