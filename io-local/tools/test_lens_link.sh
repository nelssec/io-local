#!/usr/bin/env bash
# Run Lens's glasses link code (Swift, built on the Mac) against the firmware's own responder
# (Rust, built here). Only Bluetooth and the microphone are replaced. Needs ssh access to the Mac:
# LENS_MAC_HOST is its ssh name (default: mac). Set it in local.env.
#
# The backup of the glasses' storage is tested end to end as well: the responder answers from
# made-up flash chips, and a scratch relay started here (never the live one) is forwarded to the
# Mac for the harness to carry the answers to. Without node that part is skipped, and says so.
set -euo pipefail
cd "$(dirname "$0")/../.."
[ -f local.env ] && . ./local.env
MAC="${LENS_MAC_HOST:-mac}"
# The folder on the Mac. Name another, or only an end for it (LENS_MAC_SUFFIX), to run this from two
# copies of the repository at once.
THERE="${LENS_LINK_FOLDER:-Developer/lens-link${LENS_MAC_SUFFIX:-}}"
# The app shows its own copy of the privacy statement; both have to say the same.
cmp PRIVACY.md ios/Lens/Resources/PRIVACY.md
RESPONDER=io-local/firmware/target/x86_64-unknown-linux-gnu/debug/rnlink_stdio
(cd io-local/firmware && cargo build -q --offline --target x86_64-unknown-linux-gnu -p io-local-desktop-sim --bin rnlink_stdio)
timeout 300 rsync -a --delete --exclude build --exclude DerivedData --exclude .build --exclude '*.xcodeproj' ios/ "$MAC":"$THERE"/
# A failed build must stop here: the last good binary is still on the Mac and would run in its place.
timeout 900 ssh -o BatchMode=yes "$MAC" 'cd ~/'"$THERE"' && swift build -q > .build.log 2>&1; built=$?
grep -E "error:|warning: unre|warning: var" .build.log | cut -c1-300 | head -40; exit $built'

work=$(mktemp -d)
relay_pid=
trap '[ -n "$relay_pid" ] && kill "$relay_pid" 2>/dev/null; rm -rf "$work"' EXIT
forward=() desk=
if command -v node >/dev/null && node relay/tools/make-sim-glasses.mjs "$work/store" "$work/package"; then
    port=$((20000 + RANDOM % 5000))
    GLASSES_RELAY_PORT=$port GLASSES_DATA_DIR="$work/data" GLASSES_STOCK_PACKAGE="$work/package" \
        node relay/server.mjs > "$work/relay.log" 2>&1 &
    relay_pid=$!
    for _ in $(seq 100); do grep -q "glasses relay on" "$work/relay.log" && break; sleep 0.1; done
    if grep -q "glasses relay on" "$work/relay.log"; then
        export IO_LOCAL_SIM_STORE="$work/store"
        forward=(-R "127.0.0.1:$port:127.0.0.1:$port")
        desk="LENS_BACKUP_DESK=http://127.0.0.1:$port "
    fi
fi

# The sample hosted apps, packed here and run there; and the owner's own .rpk, if it has been
# built, to read a file made with RayNeo's tools. IO_LOCAL_SIM_SHOTS=<folder here>: pictures of them.
if command -v node >/dev/null && node examples/hosted/pack.mjs "$work/apps" >/dev/null; then
    [ ! -f build/glasses.rpk ] || cp build/glasses.rpk "$work/apps/built.rpk"
    timeout 300 rsync -a --delete "$work/apps/" "$MAC":"$THERE"/.build/hosted-apps/
    desk="${desk}LENS_HOSTED_APPS=$THERE/.build/hosted-apps "
fi

# On the iPhone JavaScript is interpreted, never compiled; so it is here, for the tests of what
# breaks off a script that hangs.
desk="${desk}JSC_useJIT=0 "

# LENS_AUDIO_OUT=<a path on the Mac>: the harness writes there what it decoded of the stand-in's
# microphone (IO_LOCAL_STANDIN_WAV, read by the responder here, says what that hears).
[ -z "${LENS_AUDIO_OUT:-}" ] || desk="${desk}LENS_AUDIO_OUT=$LENS_AUDIO_OUT "
pipe="$work/pipe" && mkfifo "$pipe"
set +e
timeout 900 ssh -o BatchMode=yes "${forward[@]}" "$MAC" "${desk}$THERE/.build/debug/LinkHarness" < "$pipe" | "$RESPONDER" > "$pipe"
status=${PIPESTATUS[0]}
set -e
[ "$status" -eq 0 ] || exit "$status"
if [ -n "$relay_pid" ] && [ -d "$work/data" ]; then
    node relay/tools/make-sim-glasses.mjs --check "$work/data/backup/020000000001"
fi
