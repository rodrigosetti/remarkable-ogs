#!/usr/bin/env bash
set -eu
uname -sm
if [[ $(uname) = Darwin ]]; then sw_vers; xcode-select -p; fi
for t in git clang make rustc cargo; do "$t" --version | head -1; done
bash scripts/qt.sh
if [[ -n ${OGS_CLIENT_ID:-} ]] || { [[ -f .env ]] && grep -Eq '^OGS_CLIENT_ID=.+$' .env; }; then
    echo 'OGS_CLIENT_ID configured (not authenticated)'
else
    echo 'Live only: OGS_CLIENT_ID not set; see .env.example'
fi
for t in docker uv rustup; do command -v "$t" || echo "Optional tool missing: $t"; done
if command -v rustup >/dev/null; then rustup target list --installed; fi
