# Perpetual Futures Trading & Portfolio Risk Engine

A local derivatives exchange simulator that matches orders in C++20, settles both counterparties in Rust, and explains account risk at each financial revision. A separate Solana program enforces a bounded version of the rules against real local-validator accounts and SPL test collateral.

In the flagship replay, an isolated trader deposited 1,600 quote atoms and bought ten contracts at 1,000. Funding and fees reduced equity to 1,580 before the mark fell to 800. The book offered only three lots at 790. The next liquidation attempt found no bid. Seven lots eventually executed at 760. After liquidation fees and insurance coverage, the ledger retained a 689-atom uncovered loss. Replaying the same requests with 22% initial margin admitted five lots and left 350 atoms of maintenance headroom after the shock. [Recorded decisions and fills](platform/reports/stress.json)

## Run the demonstration

From the repository root on Linux or WSL, use Rust with Cargo, a C++20 compiler and Python 3.11 or newer. The output directory must be fresh so each experiment starts from its specified genesis.

```sh
cargo build --release --locked --manifest-path platform/Cargo.toml --bin perp-platform
venue=platform/target/release/perp-platform
run=$(mktemp -d)
python3 platform/examples/stress.py "$venue" "$run/stress"
python3 platform/report.py "$run/stress"
python3 platform/examples/margin_modes.py "$venue"
"$venue" inspect "$run/stress/baseline/venue.sqlite"
"$venue" ledger "$run/stress/baseline/venue.sqlite"
"$venue" verify "$run/stress/baseline/venue.sqlite"
```

The run writes requests, receipts, journal snapshots, positions, health breakdowns and insurance outcomes for both policies. It restarts each scenario from its pre-shock snapshot, compares final account state, and retries every request to check idempotency. For hypothetical orders and withdrawals, use `preview` with a new request ID. [Operator commands and recovery model](platform/OPERATIONS.md)

## Architecture

```mermaid
flowchart LR
    D[Historical data] --> P[Versioned market policies]
    P --> S[Simulator writer]
    O[Orders and market observations] --> S
    S --> B[C++20 price-time book]
    B -->|Staged FIFO fills| R[Rust financial core]
    R -->|Portfolio decision| B
    S --> J[SQLite financial journal]
    J --> V[Indexed portfolio risk and replay]
    R -->|Bounded arithmetic| L[Local Solana margin program]
    L -->|Finalized account snapshots| I[Rust reconciliation service]
```

The simulator journal is authoritative for simulated portfolios. Committed Solana accounts are authoritative for the local protocol. Shared arithmetic and independent financial test vectors connect the two environments. Each can run independently.

| Engineering question | Implementation and evidence |
|---|---|
| Can a trader increase exposure or withdraw? | Initial and maintenance headroom, cross and isolated allocations, multi-asset haircuts, open-order reservations, progressive tiers, market limits and stale-price restrictions. [Accounting and margin specification](risk-core/SPECIFICATION.md) |
| What survives a crash or a racing request? | Serialized, idempotent admission with durable receipts and postings. Fault tests exercise simultaneous withdrawals, a failed append, an unseen acknowledgment and a stale maker. [Gateway integration tests](platform/tests/test_gateway.py) |
| Where does a cross-market loss go? | With identical fills and 1,600 collateral atoms, the cross portfolio retained both positions. Isolation preserved the other market's 295 atoms of withdrawal capacity while the distressed allocation exhausted its collateral. [Same-portfolio comparison](platform/reports/margin-modes.md) · [Liquidation investigation](platform/reports/margin-modes-operator.md) |
| How should a new market be configured? | Historical BTC, EUR and CHF observations, tail loss and liquidity estimates, frozen policies, held-out evaluation and listing dispositions. [Calibration and data provenance](research/README.md) |
| Can a frozen policy be replayed through the real book? | Dated held-out BTC marks drive limit orders, a maintenance breach and liquidation with explicit scenario liquidity. Independent runs agree on receipts, ledger entries and ending state. [Historical execution replay](research/results/historical-replay.md) |
| What does stronger margin buy? | In 5,836 modeled BTC episodes, collateral per $100 gross rose from $10.00 to $21.05. Maintenance breaches rose from 194 to 266 while uncovered loss fell from $31,690 to $330. Execution costs and fills in this study are modeled. [Policy comparison and limitations](research/results/REPORT.md) |
| Does the chain independently enforce risk? | Signed paired fills, margin-gated test-token withdrawals, funding and liquidation. The local validator exercised rollback on rejected instructions. A stopped indexer recovered missed observations from finalized accounts. [Solana architecture and measured transactions](blockchain/README.md) |
| Where is computation spent? | Timed pre-trade checks, paired fills, C++ integration and exposure-indexed repricing, with full recomputation as the correctness reference. [Native performance measurements](platform/reports/performance.md) |

## Verify and reproduce

```sh
bash tools/validate_perpetuals.sh
cmake -S . -B build/spot -DCMAKE_BUILD_TYPE=Release
cmake --build build/spot --parallel
ctest --test-dir build/spot --output-on-failure
```

The native validation runs financial invariants and reference vectors, C++/Rust gateway and crash-recovery cases, both policy replays and the calibration study. It imports the research configurations through the simulator API. For the local chain demonstration, install the pinned Agave tools and run `bash blockchain/run-local.sh`. The validator creates fresh local accounts and reports transaction signatures, compute units, fees and finalized state. [Local chain reproduction](blockchain/README.md)

## Existing trading simulator

The original `hpts` binary remains the spot execution and replay entry point. Its price-time matching, self-trade checks, order identities and bounded queues underlie the derivatives extension. Existing spot benchmarks measure a different workload from the portfolio risk benchmarks. [CLI and replay format](docs/USAGE.md) · [Execution design](docs/DESIGN.md) · [Original serialization experiment](reports/linux/SERIALIZATION_EXPERIMENT.md) · [Spot validation](reports/VALIDATION.md)

All evidence comes from local simulation, historical observations or labeled synthetic experiments. Calibration depends on the observed regime and the stated liquidity assumptions. The on-chain demonstration trusts a local pricing and matching authority and uses test tokens. Security and economic validation for real funds are outside the project scope.
