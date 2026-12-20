#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ $# != 1 || ( $1 != example && $1 != goban ) ]]; then
    echo 'Usage: bash scripts/linux-example.sh example|goban' >&2
    exit 2
fi
mode=$1
if [[ ! -d .work/appload/.git ]]; then
    echo 'Run bash scripts/bootstrap.sh first to fetch the pinned AppLoad source.' >&2
    exit 1
fi

# Keep the host's build products, credentials and untracked changes out of Docker.
ctx=$(mktemp -d)
trap 'rm -rf "$ctx"' EXIT
mkdir "$ctx/appload"
echo "AppLoad Linux: $(git -C .work/appload rev-parse HEAD)"
git -C .work/appload archive HEAD | tar -xf - -C "$ctx/appload"
cp scripts/linux-smoke.qml "$ctx/"
if [[ $mode == goban ]]; then
    mkdir -p "$ctx/project/tests"
    cp -R Cargo.toml Cargo.lock crates "$ctx/project/"
    if [[ -d tests/fixtures ]]; then cp -R tests/fixtures "$ctx/project/tests/"; fi
    cp -R ui "$ctx/"
fi

image="goban-appload:$mode"
docker build -q --target "$mode" -t "$image" -f scripts/Linux.Dockerfile "$ctx"
docker run --rm --network none "$image" "$mode" 2>&1 | tee "$ctx/output"
grep -Fq "AppLoad smoke passed: $mode" "$ctx/output"
grep -Fq "Process for \"$mode\" finished with exit code 0 and status QProcess::NormalExit" "$ctx/output"
