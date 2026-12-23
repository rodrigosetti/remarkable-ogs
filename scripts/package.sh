#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ ${1:-} = --release ]]; then
    if [[ ! ${OGS_CLIENT_ID:-} =~ [^[:space:]] ]]; then
        echo 'Release packaging requires OGS_CLIENT_ID in the environment (public OAuth client ID).' >&2
        exit 1
    fi
elif [[ -z ${OGS_CLIENT_ID:-} && -f .env ]]; then
    # Optional private configuration, never input to static analysis.
    # shellcheck source=/dev/null
    source .env
fi
# The tablet has no shell launcher. Embed only the public OAuth client ID.
export GOBAN_TABLET_CLIENT_ID="${OGS_CLIENT_ID:-}"
if [[ -z $GOBAN_TABLET_CLIENT_ID ]]; then echo 'No OGS_CLIENT_ID: this build cannot sign in without a runtime client ID.' >&2; fi
target=armv7-unknown-linux-musleabihf
arm=$PWD/.work/arm
export PATH="$arm/bin:$PATH"
if ! rustup target list --installed | grep -qx "$target"; then rustup target add "$target"; fi
if [[ ! -x $arm/bin/cargo-zigbuild ]]; then
    uv venv "$arm"
    uv pip install --python "$arm/bin/python" ziglang==0.14.1
    cargo install --locked --root "$arm" cargo-zigbuild --version 0.25.1
fi
readelf=$(command -v llvm-readelf || command -v readelf || echo "$(brew --prefix llvm)/bin/llvm-readelf")
[[ -x $readelf ]] || { echo 'Install llvm-readelf or readelf'; exit 1; }
# Use Zig's ARM C compiler for ring as well as the final Rust link.
CARGO_ZIGBUILD_ZIG_PATH=$("$arm/bin/python" -c 'import ziglang, pathlib; print(pathlib.Path(ziglang.__file__).with_name("zig"))')
export CARGO_ZIGBUILD_ZIG_PATH
zigdir=$(dirname "$CARGO_ZIGBUILD_ZIG_PATH")
export PATH="$zigdir:$PATH"
bash scripts/gnugo.sh "$arm"
cargo zigbuild --locked -p goban-app --release --target "$target"
mkdir -p dist/rm2
stage=$(mktemp -d "$PWD/dist/rm2/stage.XXXXXX")
trap 'rm -rf "$stage"' EXIT
bash scripts/stage.sh "$stage/goban" "$PWD/target/$target/release/goban"
install -m 755 "$arm/gnugo" "$stage/goban/backend/gnugo"
# Ship the separate GPLv3+ engine with its corresponding source and build script.
tar -xzf "$arm/gnugo-3.8.tar.gz" -C "$stage/goban" gnugo-3.8/{COPYING,AUTHORS}
sources=$stage/goban/gnugo-3.8
cp "$arm/gnugo-3.8.tar.gz" scripts/gnugo.sh "$sources/"
cp "$zigdir/LICENSE" "$sources/zig-LICENSE"
cp "$zigdir/lib/libc/musl/COPYRIGHT" "$sources/musl-COPYRIGHT"
bash scripts/host.sh verify "$stage/goban"
for name in entry gnugo; do
    executable=$stage/goban/backend/$name
    report=.work/arm-$name-elf.txt
    [[ -x $executable ]]
    file "$executable"
    "$readelf" -h -l -d -A "$executable" > "$report"
    grep -E 'Class:|Machine:|Flags:|CPU_arch|VFP_args' "$report"
    grep -Eq 'Class:.*ELF32' "$report"
    grep -Eq 'Machine:.*ARM' "$report"
    grep -Eiq 'hard-float|VFP registers|AAPCS VFP|Flags:.*0x5000400' "$report"
    grep -Eiq 'ARM v7|CPU_arch: v7|Description: v7' "$report"
    if grep -Eq 'INTERP|NEEDED' "$report"; then echo "$name is not static"; exit 1; fi
done
COPYFILE_DISABLE=1 tar -czf "$stage/goban.tar.gz" -C "$stage" goban
tar -tvzf "$stage/goban.tar.gz"
(cd "$stage"; shasum -a 256 goban.tar.gz > SHA256SUMS)
rm -rf dist/rm2/goban
mv "$stage/goban" "$stage/goban.tar.gz" "$stage/SHA256SUMS" dist/rm2/
