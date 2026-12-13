#!/usr/bin/env bash
set -euo pipefail

repo_root="${1:-$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)}"
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
export PATH="$CARGO_HOME/bin:$PATH"

if ! command -v cargo >/dev/null 2>&1; then
    command -v curl >/dev/null 2>&1 || { echo "curl is required to install Rust" >&2; exit 2; }
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | \
        sh -s -- -y --profile minimal --default-toolchain stable --no-modify-path
    export PATH="$CARGO_HOME/bin:$PATH"
fi

command -v cargo >/dev/null 2>&1 || { echo "cargo unavailable after rustup setup" >&2; exit 2; }
cargo --version
rustc --version
cd "$repo_root"
cargo build --manifest-path integration/bridge/Cargo.toml --release --bin dataset --locked
