#!/usr/bin/env bash
set -eu
cd "$(dirname "$0")/.."
bash scripts/bootstrap.sh
export QT_QUICK_CONTROLS_STYLE=Basic
source scripts/qt.sh
root=$PWD
emu=$root/.work/desktop
mkdir -p "$emu"/applications_root "$emu"/testing_extensions
if [[ ! -x $emu/appload || $0 -nt $emu/appload || .work/appload/.git/HEAD -nt $emu/appload ]]; then
    git -C .work/appload archive HEAD | tar -x -C "$emu"
    if [[ $(uname) = Darwin ]]; then
        # Darwin lacks Unix SEQPACKET. Preserve native headers over a byte stream.
        sed -i.bak -e 's/SOCK_SEQPACKET/SOCK_STREAM/' \
            -e 's/read(clientFD, \&header, sizeof(header))/recv(clientFD, \&header, sizeof(header), MSG_WAITALL)/' \
            -e 's/read(clientFD, inboundBuffer, header.messageLength)/recv(clientFD, inboundBuffer, header.messageLength, MSG_WAITALL)/' \
            -e 's/delete\[\] sockPath/free(sockPath)/' "$emu/src/management.cpp"
        sed -i.bak '/qtfb::management::start();/d' "$emu/src/main.cpp"
    fi
    (cd "$emu"; "$qmake" . "${flags[@]}"; make -j6) >.work/emulator-build.log 2>&1 || { tail -40 .work/emulator-build.log; exit 1; }
fi
id=goban
if [[ ${1:-} = example ]]; then
    id=example
    app=$emu/applications_root/example
    mkdir -p "$app/backend"
    cd "$emu/examples/appload/full"
    if [[ $(uname) = Darwin ]]; then
        client=../../../backends/appload-clients/rust-backend/src/lib.rs
        if grep -q SOCK_SEQPACKET "$client"; then
            sed -i.bak -e 's/SOCK_SEQPACKET/SOCK_STREAM/g' -e 's/sun_family: AF_UNIX as u16,/sun_len: 0, sun_family: AF_UNIX as u8,/' -e 's/\[0; 108\]/[0; 104]/' -e '/libc::recv(/,/^ *)$/s/^ *0,$/                    libc::MSG_WAITALL,/' "$client"
        fi
    fi
    (cd backend; cargo build --locked)
    cp backend/target/debug/backend "$app/backend/entry"
    cp manifest.json icon.png "$app"
    "$rcc" -binary application.qrc -o "$app/resources.rcc"
else
    bash scripts/stage.sh "$emu/applications_root/goban" "$root/target/debug/goban"
fi
cd "$emu"
export GOBAN_MODE=dev
if [[ $id = example || ${GOBAN_SMOKE:-} = 1 ]]; then
    mkdir -p smoke/testing_extensions
    [[ -L smoke/applications_root ]] || ln -s ../applications_root smoke/applications_root
    cp "$root/scripts/linux-smoke.qml" smoke/Smoke.qml
    sed '/id: window/a\
    Smoke { view: loader.item }
    ' _start.qml >smoke/_start.qml
    cd smoke
    export QT_QPA_PLATFORM=offscreen
fi
exec "$emu/appload" "$id"
