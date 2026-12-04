#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/build/perpetuals}"
for crate in risk-core platform; do
    cargo fmt --manifest-path "$crate/Cargo.toml" --check
    cargo clippy --locked --manifest-path "$crate/Cargo.toml" --all-features --all-targets -- -D warnings
    cargo test --locked --manifest-path "$crate/Cargo.toml" --all-features
done
cargo check --locked --manifest-path risk-core/Cargo.toml --no-default-features
cargo build --release --locked --manifest-path platform/Cargo.toml --bin perp-platform
binary="$CARGO_TARGET_DIR/release/perp-platform"
python3 platform/tests/test_gateway.py "$binary"
python3 research/reference.py --check
python3 research/study.py --check
python3 research/historical_replay.py "$binary" --check
python3 -m unittest discover -s research -p test_research.py
if [[ $# -gt 1 ]]; then
    echo "usage: $0 [new-output-directory]" >&2
    exit 2
fi
if [[ $# -eq 1 ]]; then
    work=$1
    mkdir -- "$work"
else
    work=$(mktemp -d)
fi
python3 platform/examples/stress.py "$binary" "$work/stress" > "$work/stress.json"
python3 platform/report.py "$work/stress" > "$work/operator.md"
python3 platform/examples/margin_modes.py "$binary" > "$work/modes.md"
diff -u platform/reports/margin-modes-operator.md "$work/operator.md"
diff -u platform/reports/margin-modes.md "$work/modes.md"
python3 - "$work/stress.json" <<'PY'
import json
import sys
from pathlib import Path
assert json.loads(Path(sys.argv[1]).read_text()) == json.loads(Path("platform/reports/stress.json").read_text())
PY
"$binary" run "$work/listing.sqlite" research/results/configure.ndjson > "$work/listings.ndjson"
python3 - "$work/listings.ndjson" <<'PY'
import json
import sys
from pathlib import Path
rows = list(map(json.loads,Path(sys.argv[1]).read_text().splitlines()))
assert len(rows) == 3 and all(row["accepted"] for row in rows), rows
PY
"$binary" verify "$work/listing.sqlite"
echo "Validation artifacts in $work"
