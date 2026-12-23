#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

tools=.work/quality/bin
for tool in pyright ruff shellcheck pyside6-qmllint; do
    if [[ ! -x $tools/$tool ]]; then
        echo "Missing $tools/$tool; run make quality-tools" >&2
        exit 1
    fi
done

# Include new files before commit, but never generated or downloaded dependencies.
sources() {
    git ls-files -z --cached --others --exclude-standard -- "$1"
}

cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked --workspace --all-targets --features acceptance -- -D warnings
cargo test --locked --release -p goban-core --test overflow

bash scripts/host.sh quality
sources '*.qml' | xargs -0 "$tools/pyside6-qmllint" --ignore-settings -I host/imports \
    --max-warnings 0 --unused-imports warning --multiline-strings warning
sources '*.py' | xargs -0 "$tools/pyright" --warnings
sources '*.py' | xargs -0 "$tools/ruff" check
sources '*.py' | xargs -0 "$tools/ruff" format --check
sources '*.sh' | xargs -0 "$tools/shellcheck" -x
