#!/usr/bin/env bash
set -eu
source scripts/qt.sh
app=$1
mkdir -p "$app/backend"
cp ui/{manifest.json,icon.png} "$app/"
install -m 755 "$2" "$app/backend/entry"
"$rcc" --binary --no-compress ui/resources.qrc -o "$app/resources.rcc"
