#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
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
export CARGO_ZIGBUILD_ZIG_PATH=$("$arm/bin/python" -c 'import ziglang, pathlib; print(pathlib.Path(ziglang.__file__).with_name("zig"))')
export PATH="$(dirname "$CARGO_ZIGBUILD_ZIG_PATH"):$PATH"
# The tablet has no shell launcher. Embed only the public OAuth client ID.
if [[ -z ${OGS_CLIENT_ID:-} && -f .env ]]; then source .env; fi
export GOBAN_TABLET_CLIENT_ID="${OGS_CLIENT_ID:-}"
if [[ -z $GOBAN_TABLET_CLIENT_ID ]]; then echo 'No OGS_CLIENT_ID: this build cannot sign in without a runtime client ID.' >&2; fi
cargo zigbuild --locked -p goban-app --release --target "$target"
mkdir -p dist/rm2
stage=$(mktemp -d "$PWD/dist/rm2/stage.XXXXXX")
trap 'rm -rf "$stage"' EXIT
bash scripts/stage.sh "$stage/goban" "$PWD/target/$target/release/goban"
bash scripts/host.sh verify "$stage/goban"
entry=$stage/goban/backend/entry
[[ -x $entry ]]
file "$entry"
"$readelf" -h -l -d -A "$entry" > .work/arm-elf.txt
grep -E 'Class:|Machine:|Flags:|CPU_arch|VFP_args' .work/arm-elf.txt
grep -Eq 'Class:.*ELF32' .work/arm-elf.txt
grep -Eq 'Machine:.*ARM' .work/arm-elf.txt
grep -Eiq 'hard-float|VFP registers|AAPCS VFP|Flags:.*0x5000400' .work/arm-elf.txt
grep -Eiq 'ARM v7|CPU_arch: v7|Description: v7' .work/arm-elf.txt
if grep -Eq 'INTERP|NEEDED' .work/arm-elf.txt; then echo 'Not static'; exit 1; fi
COPYFILE_DISABLE=1 tar -czf "$stage/goban.tar.gz" -C "$stage" goban
tar -tvzf "$stage/goban.tar.gz"
rm -rf dist/rm2/goban
mv "$stage/goban" "$stage/goban.tar.gz" dist/rm2/
