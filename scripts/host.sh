#!/usr/bin/env bash
set -eu
cd "$(dirname "$0")/.."
source scripts/qt.sh
build=.work/host
if [[ $1 = verify ]]; then build=.work/verify; fi
mkdir -p "$build"
(
    cd "$build"
    "$qmake" ../../host/host.pro "${flags[@]}"
    # qmake doesn't invalidate old objects when only compiler flags change.
    if [[ $1 = quality ]]; then make -s clean; fi
    make -s -j4
)
if [[ $1 = quality ]]; then exit 0; fi
if [[ $1 = verify ]]; then exec "$build/goban-host" verify "$2"; fi
if [[ $1 = board-acceptance ]]; then
    export QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software QT_SCALE_FACTOR=1
    export GOBAN_TEST_DIR=dist/acceptance-board
    mkdir -p "$GOBAN_TEST_DIR"
    exec python3 -B tests/acceptance_board.py "$build/goban-host"
fi
if [[ $1 = acceptance || $1 = acceptance-correspondence || $1 = acceptance-tap-to-play || $1 = acceptance-beta || $1 = acceptance-result-save || $1 = acceptance-library-lifecycle || $1 = offline-acceptance || $1 = remote-acceptance || $1 = library-acceptance ]]; then
    export QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software QT_SCALE_FACTOR=1
    if [[ $1 = offline-acceptance || $1 = remote-acceptance || $1 = library-acceptance ]]; then
        command -v gnugo >/dev/null || { echo 'GNU Go is required on PATH' >&2; exit 1; }
        suite="acceptance-${1%-acceptance}"
        app="$PWD/.work/$suite"
        bash scripts/stage.sh "$app" "$PWD/target/debug/goban"
        settings=$(mktemp -d "$PWD/$build/settings.XXXXXX")
        trap 'rm -rf "$settings"' EXIT
        export GOBAN_OFFLINE_DIR="$settings" GOBAN_PAIRING=0 GOBAN_TEST_DIR="dist/$suite"
        mkdir -p "$GOBAN_TEST_DIR"
        if [[ $1 = library-acceptance ]]; then
            python3 -B tests/library.py "$build/goban-host" "$app"
            exit 0
        fi
        if [[ $1 = remote-acceptance ]]; then
            rm -f "$GOBAN_TEST_DIR"/*-failure.png
            python3 -B tests/remote.py "$build/goban-host" "$app"
            exit 0
        fi
        rm -f "$GOBAN_TEST_DIR"/{9,13,19}-{black,white}-failure.png
        offline() {
            GOBAN_TEST_PLAYER=$1 GOBAN_TEST_SIZE=$2 GOBAN_TEST_SAVED_SIZE=$3 GOBAN_TEST_SAVED_LEVEL=$4 \
                "$build/goban-host" offline-acceptance "$app"
        }
        export GOBAN_OFFLINE_DIR="$settings/fresh"
        offline black 9 19 3
        offline white 9 9 0

        export GOBAN_OFFLINE_DIR="$settings/legacy"
        mkdir "$GOBAN_OFFLINE_DIR"
        printf '0\n' >"$GOBAN_OFFLINE_DIR/gnugo-level"
        offline black 13 19 0
        offline white 13 13 0
        offline black 19 13 0
        offline white 19 19 0
        echo "PASS offline GNU Go — $GOBAN_TEST_DIR"
        exit 0
    fi
    bash scripts/stage.sh "$PWD/.work/acceptance" "$PWD/target/debug/goban"
    exec uv run --script tests/acceptance.py "$1"
fi
bash scripts/stage.sh "$PWD/.work/native" "$PWD/target/debug/goban"
case $1 in
    probe|profile|signin) export QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software QT_SCALE_FACTOR=1 ;;
    dev|live) ;;
    *) exit 2 ;;
esac
exec .work/host/goban-host "$1" "$PWD/.work/native"
