#!/usr/bin/env bash
set -eu
# Supplied by Ubuntu, not present on macOS.
# shellcheck source=/dev/null
source /etc/os-release
if [[ $ID != ubuntu || $VERSION_ID != 24.04 || $(dpkg --print-architecture) != amd64 ]]; then
    echo 'This setup requires Ubuntu 24.04 (amd64)' >&2
    exit 1
fi

apt=(apt-get)
if (( EUID != 0 )); then apt=(sudo apt-get); fi
"${apt[@]}" update
"${apt[@]}" install -y --no-install-recommends \
    build-essential ca-certificates curl file git python3 \
    qt6-base-dev qt6-declarative-dev qt6-declarative-dev-tools qt6-qpa-plugins \
    qml6-module-qtqml qml6-module-qtqml-models qml6-module-qtqml-workerscript \
    qml6-module-qtquick qml6-module-qtquick-window qml6-module-qttest \
    fonts-dejavu-core gnugo
