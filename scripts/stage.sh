#!/usr/bin/env bash
set -eu
source scripts/qt.sh
# Desktop Qt accepts these bindings, but the tablet rejects the entire component tree.
awk '/(^|[;{])[[:space:]]*Accessible[[:space:]]*[.{]/ {
    print FILENAME ":" FNR ": reMarkable Qt Quick lacks the Accessible attached type"
    exit 1
}' ui/*.qml >&2
app=$1
mkdir -p "$app/backend"
cp ui/{manifest.json,icon.png} "$app/"
install -m 755 "$2" "$app/backend/entry"
"$rcc" --binary --no-compress ui/resources.qrc -o "$app/resources.rcc"
