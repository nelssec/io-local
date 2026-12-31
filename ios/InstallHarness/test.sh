#!/usr/bin/env bash
# The tests of the first-install package made by Lens and of its talk with the recovery program
# (Lens/OnPhone/Install), run on the Mac:
# LENS_MAC_HOST is its ssh name, as in io-local/tools/test_lens_link.sh.
#
# With --fixtures, RayNeo's stock file (STOCK_ZIP, as for io-local/build-candidate.sh) and a release and
# whole package made from the desktop's last build are first copied to ~/Developer/install-fixtures on the Mac, readable by its user
# only, and the tests compare with them. They hold RayNeo's firmware: never put them in the repo, and
# delete that folder when it is no longer needed. Without them a made-up stock file is used alone.
set -euo pipefail
cd "$(dirname "$0")/../.."
[ -f local.env ] && . ./local.env
MAC="${LENS_MAC_HOST:-mac}"
# LENS_MAC_SUFFIX: an end for the folder, for a second copy of this tree at the same time.
THERE="Developer/lens-install-check${LENS_MAC_SUFFIX:-}"
if [ "${1:-}" = --fixtures ]; then
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    stock="${STOCK_ZIP:-$HOME/.hermes/work/rayneo-io-re/firmware/Strix-OS-1.0.8.22-original.zip}"
    built=io-local/firmware/target
    cp "$stock" "$work/stock.zip"
    # The release as the owner makes it, from the desktop's last build, signed with a key for this run only.
    (umask 077; openssl genpkey -algorithm ed25519 -out "$work/key.pem")
    python3 -B io-local/tools/make_release.py --stock-zip "$stock" --key "$work/key.pem" --min-lens 1 --out "$work/release" --keep-package "$work/desktop.zip" >/dev/null
    openssl pkey -in "$work/key.pem" -pubout -outform DER | tail -c 32 | base64 > "$work/release.pub"
    mv "$work"/release/* "$work/" && rmdir "$work/release" && rm "$work/key.pem"
    timeout 900 ssh -o BatchMode=yes "$MAC" 'mkdir -p -m 700 ~/Developer/install-fixtures && chmod 700 ~/Developer/install-fixtures'
    timeout 300 rsync -a --delete --chmod=D700,F600 "$work/" "$MAC":Developer/install-fixtures/
fi
timeout 900 ssh -o BatchMode=yes "$MAC" "mkdir -p $THERE/Lens/OnPhone $THERE/Lens/Link"
timeout 300 rsync -a --delete ios/Lens/OnPhone/Install "$MAC":$THERE/Lens/OnPhone/
timeout 300 rsync -a ios/Lens/Link/RNLink.swift "$MAC":$THERE/Lens/Link/
timeout 300 rsync -a --delete ios/InstallHarness "$MAC":$THERE/
timeout 900 ssh -o BatchMode=yes "$MAC" 'cd '$THERE' && cat > Package.swift <<"P"
// swift-tools-version:6.0
import PackageDescription
let package = Package(name: "LensInstall", platforms: [.macOS(.v14)], targets: [
    .executableTarget(name: "InstallHarness", path: ".", exclude: ["InstallHarness/test.sh"],
                      sources: ["Lens/OnPhone/Install", "Lens/Link/RNLink.swift", "InstallHarness"]),
])
P
swift build -c release > /tmp/lens-install-build.log 2>&1; built=$?
grep -E "error:|warning: " /tmp/lens-install-build.log | sort -u | cut -c1-300 | head -40
[ $built -eq 0 ] || exit 1
# A disk of 30 MB, which the work does not fit on.
hdiutil create -quiet -size 30m -fs APFS -volname lens-install-small -ov .build/small.dmg
disk=$(mktemp -d)
hdiutil attach -quiet -nobrowse -mountpoint "$disk" .build/small.dmg
trap "hdiutil detach -quiet \"$disk\"; rm -f .build/small.dmg" EXIT
[ -f ~/Developer/install-fixtures/release.json ] && export INSTALL_FIXTURES=~/Developer/install-fixtures
INSTALL_ONLY='"${INSTALL_ONLY:-}"' INSTALL_SMALL_DISK="$disk" .build/release/InstallHarness'
