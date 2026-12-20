#!/usr/bin/env bash
# Rebuild backend/gnugo with Zig 0.14.1 on PATH: bash gnugo.sh <cache-directory>
# The cache holds gnugo-3.8.tar.gz and the resulting static gnugo executable.
set -euo pipefail
cache=$1
mkdir -p "$cache"
cache=$(cd "$cache" && pwd)
archive=$cache/gnugo-3.8.tar.gz
sha256=da68d7a65f44dcf6ce6e4e630b6f6dd9897249d34425920bfdd4e07ff1866a72
work=$(mktemp -d "$cache/build-gnugo.XXXXXX")
trap 'rm -rf "$work"' EXIT
if [[ ! -f $archive ]]; then
    curl -fsSL https://ftp.gnu.org/gnu/gnugo/gnugo-3.8.tar.gz -o "$work/source"
    echo "$sha256  $work/source" | shasum -a 256 -c -
    mv "$work/source" "$archive"
else
    echo "$sha256  $archive" | shasum -a 256 -c -
fi
key=$({ zig version; cat "$0"; } | shasum -a 256)
if [[ -x $cache/gnugo && -f $cache/gnugo.key && $(<"$cache/gnugo.key") == "$key" ]]; then exit 0; fi

# GNU Go runs five programs at build time to generate the pattern databases.
# Build them natively; the target make must never try to run an ARM executable.
echo 'Building GNU Go 3.8 for ARMv7...'
log=$cache/gnugo-build.log
build_engine() (
    cd "$work"
    mkdir native arm
    tar -xzf "$archive" -C native --strip-components=1
    tar -xzf "$archive" -C arm --strip-components=1
    configure=(--disable-color --disable-socket-support --disable-dependency-tracking)
    tools=(mkpat mkeyes joseki mkmcpat uncompress_fuseki)
    cd native
    ./configure "${configure[@]}" CFLAGS='-std=gnu11 -fcommon -O0'
    for dir in utils sgf engine; do make -j4 -C "$dir"; done
    make -j4 -C patterns "${tools[@]}"

    cd ../arm
    ./configure "${configure[@]}" --build="$(cc -dumpmachine)" --host=arm-linux-musleabihf \
        CC='zig cc -target arm-linux-musleabihf -mcpu=cortex_a7' RANLIB='zig ranlib' \
        CFLAGS='-std=gnu11 -fcommon -O2' LDFLAGS='-static -s'
    build=(make -j4 'AR=zig ar')
    "${build[@]}" -C utils libutils.a
    "${build[@]}" -C sgf libsgf.a
    "${build[@]}" -C engine libengine.a
    patterns=("${build[@]}" -C patterns)
    for tool in "${tools[@]}"; do
        cp "../native/patterns/$tool" patterns/
        patterns+=(-o "$tool")
    done
    # uncompress_fuseki writes unsigned longs. On a 64-bit host, split each
    # opening hash into the two 32-bit words used by ARM (engine/hash.c: low first).
    "${patterns[@]}" fuseki9.c fuseki13.c fuseki19.c
    sed -E -i.bak 's/\{\{\{0x([0-9a-f]{1,8})([0-9a-f]{8})\}\}/{{{0x\2,0x\1}}/' patterns/fuseki{9,13,19}.c
    "${patterns[@]}" libpatterns.a
    "${build[@]}" -C interface gnugo
    mv interface/gnugo "$cache/gnugo"
    echo "$key" > "$cache/gnugo.key"
) > "$log" 2>&1
trap 'tail -40 "$log" >&2' ERR
build_engine
