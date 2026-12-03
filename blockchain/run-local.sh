#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Override the cargo cache or report destination on CI runners and WSL.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/blockchain/.local/target}"
report="${1:-$PWD/blockchain/.local/local-validator.json}"
cargo build-sbf --manifest-path blockchain/program/Cargo.toml --sbf-out-dir "$PWD/blockchain/.local/deploy" -- --locked
cargo build --locked --manifest-path blockchain/indexer/Cargo.toml
if command -v uv >/dev/null; then
    python=(uv run --isolated --no-project --with solders==0.26.0 python)
else
    python3 -m venv blockchain/.local/venv
    blockchain/.local/venv/bin/python -m pip install solders==0.26.0
    python=(blockchain/.local/venv/bin/python)
fi
"${python[@]}" -m unittest discover -s blockchain -p test_local_rpc.py
"${python[@]}" blockchain/demo.py --program blockchain/.local/deploy/perp_local_margin.so \
    --indexer "$CARGO_TARGET_DIR/debug/perp-local-index" --output "$report"
