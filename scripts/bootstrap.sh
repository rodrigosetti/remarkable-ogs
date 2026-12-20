#!/usr/bin/env bash
set -eu
cd "$(dirname "$0")/.."
mkdir -p .work
rev=df974a6d641f37492df04013c53df2e5d6403488
if [[ ! -d .work/appload/.git ]]; then
    git init -q .work/appload
    git -C .work/appload fetch --depth 1 https://github.com/asivery/rm-appload "$rev"
    git -C .work/appload switch --detach FETCH_HEAD
fi
[[ $(git -C .work/appload rev-parse HEAD) = "$rev" ]] || { echo 'AppLoad checkout differs from pin; move .work/appload aside' >&2; exit 1; }
if ! bash scripts/qt.sh >/dev/null 2>&1; then
    [[ $(uname) = Darwin ]] || { echo 'Install Qt 6 with Qt Quick, qmake, rcc, qmltestrunner'; exit 1; }
    uvx --from aqtinstall aqt install-qt mac desktop 6.9.3 clang_64 -O "$PWD/.work/qt"
fi
bash scripts/qt.sh
