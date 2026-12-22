#!/usr/bin/env bash
set -eu
for tool in "${QMAKE:-}" "$PWD/.work/qt/6.9.3/macos/bin/qmake" qmake6 qmake; do
    if [[ -n $tool ]] && command -v "$tool" >/dev/null && [[ $("$tool" -query QT_VERSION) = 6.* ]]; then
        qmake=$(command -v "$tool")
        break
    fi
done
: "${qmake:?Install Qt 6 or run make bootstrap}"
qtbin=$("$qmake" -query QT_INSTALL_BINS)
rcc=$("$qmake" -query QT_INSTALL_LIBEXECS)/rcc
[[ -x $rcc ]] || rcc=$qtbin/rcc
[[ -x $rcc && -x $qtbin/qmltestrunner ]] || { echo 'Missing rcc or qmltestrunner' >&2; exit 1; }
flags=(CONFIG-=app_bundle)
if [[ $(uname -sm) = 'Darwin arm64' ]]; then flags+=('QMAKE_CXXFLAGS+=-include arm_acle.h'); fi
if [[ $0 = *qt.sh ]]; then "$qmake" -v; fi
