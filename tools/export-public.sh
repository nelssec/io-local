#!/usr/bin/env bash
# Copy this tree to a folder that can be made public, then look for private values in the copy.
#
#   tools/export-public.sh <folder>
#
# The copy has the files that git tracks, and the new files that git does not ignore, as they are
# in the working tree now. The files in LEAVE_OUT are not copied. The script does not start a git
# repository in the folder and does not send anything anywhere.
#
# The scan has two parts. The first part is the patterns below: host names, home folders, device
# addresses, keys. The second part is your own list, local/private-strings.txt, with one string on
# each line. A line that starts with "re:" is a regular expression. Git ignores that file, so this
# script holds no private value. The script stops with status 1 if the scan finds something.
set -euo pipefail

# 1 puts control/docs/REVERSE_ENGINEERING.md in the copy.
REVERSE_ENGINEERING_NOTES=0

LEAVE_OUT=(
    DEPLOY.md
    .mcp.json
)
[ "$REVERSE_ENGINEERING_NOTES" = 1 ] || LEAVE_OUT+=(control/docs/REVERSE_ENGINEERING.md)

# Values that are in the tree on purpose.
PLACEHOLDER_HOST='(relay|computer|ha)\.example\.ts\.net|desk\.tail1(234)?\.ts\.net|(home|lan|public|six|mixed)\.net-1\.ts\.net|ha\.tailnet-name\.ts\.net|home\.your-net\.ts\.net|home\.ts\.net'
# Keys that the tests make up.
MADE_UP_KEYS='sk-test-0123456789abcdef|sk-ant-api03-abcdefghij"'
MADE_UP_ADDRESSES='02:00:00:4E:52:01|02:00:00:00:00:01'
MADE_UP_TEAM='ABCDE12345'
MADE_UP_HOME='/home/dev/'

[ $# -eq 1 ] || { echo "Usage: tools/export-public.sh <folder>" >&2; exit 2; }
root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$1"
dest=$(cd "$1" && pwd)
case "$dest/" in "$root"/*) echo "The folder must be outside this tree." >&2; exit 2 ;; esac
if [ -n "$(ls -A "$dest")" ]; then echo "$dest is not empty. Empty it first." >&2; exit 2; fi

cd "$root"
copied=0
while IFS= read -r -d '' file; do
    [ -f "$file" ] || continue
    skip=0
    for out in "${LEAVE_OUT[@]}"; do [ "$file" = "$out" ] && skip=1; done
    [ "$skip" = 1 ] && continue
    mkdir -p "$dest/$(dirname "$file")"
    cp -p "$file" "$dest/$file"
    copied=$((copied + 1))
done < <(git ls-files -z --cached --others --exclude-standard)
echo "Copied $copied files to $dest."

cd "$dest"
hits=0
report() {   # report <what> <lines>
    [ -n "$2" ] || return 0
    echo
    echo "$1:"
    echo "$2" | cut -c1-220 | sed 's/^/  /'
    hits=$((hits + $(echo "$2" | wc -l)))
}
# look <what> <pattern> [<allowed pattern>]
look() {
    local found
    found=$(grep -rnIP -e "$2" . 2>/dev/null || true)
    [ -z "${3:-}" ] || found=$(echo "$found" | grep -vP -e "$3" || true)
    report "$1" "$found"
}

look "Tailscale host name" '[A-Za-z0-9-]+\.ts\.net' "$PLACEHOLDER_HOST"
look "Home folder" '(/home/[a-z][a-z0-9_-]*/|/Users/[A-Za-z])' "$MADE_UP_HOME"
look "Device address" '(?<![0-9A-Fa-f:-])([0-9A-Fa-f]{2}[:-]){5}[0-9A-Fa-f]{2}(?![0-9A-Fa-f:-])' "$MADE_UP_ADDRESSES"
look "Apple team" 'DEVELOPMENT_TEAM\s*[:=]\s*[A-Z0-9]{10}\b|teamID</key><string>[A-Z0-9]{10}<|\b[A-Z0-9]{10}\.(com|dev|org|net|io)\.[a-z]' "$MADE_UP_TEAM"
look "App Store Connect key" 'AuthKey_[A-Z0-9]{10}|(?i)issuer[_ ]?id\W{0,6}[0-9a-f]{8}-[0-9a-f]{4}-'
look "Key or token" 'sk-ant-[A-Za-z0-9_-]{8,}|\bsk-[A-Za-z0-9]{20,}|\bAKIA[0-9A-Z]{16}\b|\bgh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{20,}|\bxox[abeprs]-[A-Za-z0-9-]{10,}|\bAIza[0-9A-Za-z_-]{35}|eyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.|-{5}BEGIN' "$MADE_UP_KEYS"
look "Value given to a key, secret, token or password" '(?i)(key|secret|token|passw(or)?d|auth|credential)[A-Za-z0-9_]*["'"'"']?\s*[:=]\s*["'"'"'](?=[A-Za-z+/=_-]*[0-9])[A-Za-z0-9+/=_-]{24,}["'"'"']' "$MADE_UP_KEYS"
look "Bluetooth pairing key" '(?i)\b(link_?key|ltk|irk|csrk)\b.{0,24}[0-9a-f]{32}'
look "Wi-Fi name or password" '(?i)\b(ssid|wpa_?psk|wifi_?pass(word)?)\b\s*[:=]\s*["'"'"'][^"'"'"']+'

files=$(find . -type f \( -name '.env' -o -name '*.env' -o -name '.env.*' -o -name '*.p8' -o -name '*.p12' -o -name '*.pem' \
    -o -name '*.key' -o -name '*.mobileprovision' -o -name '*.provisionprofile' -o -name 'id_rsa*' -o -name 'id_ed25519*' \
    -o -name 'local.json' -o -name 'Local.xcconfig' -o -name 'ExportOptions.plist' -o -name 'private-strings.txt' \) | sort)
report "File that must stay private" "$files"

list="$root/local/private-strings.txt"
if [ -f "$list" ]; then
    while IFS= read -r line; do
        case "$line" in ''|'#'*) continue ;; esac
        case "$line" in
            re:*) found=$(grep -rnIP -e "${line#re:}" . 2>/dev/null || true) ;;
            *) found=$(grep -rnIiF -e "$line" . 2>/dev/null || true) ;;
        esac
        # The string is not printed, only where it is.
        [ -z "$found" ] || report "A string from your private list" "$(echo "$found" | cut -d: -f1,2)"
        names=$(find . -iname "*$line*" 2>/dev/null | sort || true)
        case "$line" in re:*) names= ;; esac
        [ -z "$names" ] || report "A file name with a string from your private list" "$names"
    done < "$list"
else
    echo
    echo "local/private-strings.txt is not there, so only the patterns were used."
fi

echo
if [ "$hits" -gt 0 ]; then
    echo "The scan found $hits places. Correct them in this tree, empty $dest and run the script again."
    exit 1
fi
echo "The scan found nothing. $dest has no git repository. Nothing was sent anywhere."
