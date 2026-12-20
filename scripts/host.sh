#!/usr/bin/env bash
set -eu
cd "$(dirname "$0")/.."
source scripts/qt.sh
build=.work/host
if [[ $1 = verify ]]; then build=.work/verify; fi
mkdir -p "$build"
(cd "$build"; "$qmake" ../../host/host.pro "${flags[@]}"; make -j4) >"$build/build.log" 2>&1 || { tail -40 "$build/build.log"; exit 1; }
if [[ $1 = verify ]]; then exec "$build/goban-host" verify "$2"; fi
if [[ $1 = acceptance || $1 = acceptance-beta ]]; then
    bash scripts/stage.sh "$PWD/.work/acceptance" "$PWD/target/debug/goban"
    export QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software QT_SCALE_FACTOR=1
    unset OGS_CLIENT_ID
    exec uv run --script tests/acceptance.py "$1"
fi
bash scripts/stage.sh "$PWD/.work/native" "$PWD/target/debug/goban"
case $1 in
    probe|profile|signin) export QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software QT_SCALE_FACTOR=1 ;;
    dev|live) ;;
    *) exit 2 ;;
esac
exec .work/host/goban-host "$1" "$PWD/.work/native"
