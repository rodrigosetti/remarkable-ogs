#!/usr/bin/env bash
set -euo pipefail

bash scripts/setup-ubuntu.sh
mkdir -p .work
curl -fsSLo .work/rustup-init.sh https://sh.rustup.rs
sh .work/rustup-init.sh -y --no-modify-path --profile minimal --component rustfmt,clippy --default-toolchain 1.100.0
curl -fsSLo .work/uv-install.sh https://astral.sh/uv/0.13.5/install.sh
UV_UNMANAGED_INSTALL="$PWD/.work/bin" sh .work/uv-install.sh
printf '%s\n' /usr/games "$CARGO_HOME/bin" "$PWD/.work/bin" >> "$GITHUB_PATH"
