# Perpetual Futures Risk Engine

[![Spot CI](https://github.com/ThePhysic/perpetual-futures-risk-engine/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ThePhysic/perpetual-futures-risk-engine/actions/workflows/ci.yml)
[![Derivatives CI](https://github.com/ThePhysic/perpetual-futures-risk-engine/actions/workflows/derivatives.yml/badge.svg?branch=main)](https://github.com/ThePhysic/perpetual-futures-risk-engine/actions/workflows/derivatives.yml)
[![Risk explorer](https://github.com/ThePhysic/perpetual-futures-risk-engine/actions/workflows/pages.yml/badge.svg?branch=main)](https://github.com/ThePhysic/perpetual-futures-risk-engine/actions/workflows/pages.yml)
![C++20](https://img.shields.io/badge/C%2B%2B-20-00599C)
![Rust](https://img.shields.io/badge/Rust-risk%20core-963C21)
![Solana](https://img.shields.io/badge/Solana-local%20SBF-6845C5)

A C++20 matching engine and a deterministic Rust financial ledger model how a perpetual futures venue admits exposure, settles paired fills and manages losses when the book runs out of liquidity. A separate local Solana program enforces a bounded margin policy against signed transactions and SPL test collateral.

**[Open the interactive risk explorer](https://thephysic.github.io/perpetual-futures-risk-engine/)** · [Reproduce the flagship replay](#reproduce-the-flagship-replay) · [Download release evidence](https://github.com/ThePhysic/perpetual-futures-risk-engine/releases/latest)

## Liquidation with an empty book

An isolated trader deposits 1,600 quote atoms and buys ten lots at 1,000. Fees and funding leave 1,580 atoms of equity. The mark falls to 800, but only three lots execute at 790. The next liquidation attempt finds an empty bid book. The remaining seven lots eventually execute at 760. After insurance pays 128 atoms, the ledger still records a **689-atom uncovered loss**.

| Isolated-account policy | Lots admitted | Entry IM | Lots liquidated | Insurance paid | Uncovered loss |
| --- | ---: | ---: | ---: | ---: | ---: |
| 10% initial margin | 10 | 1,000 | 10 | 128 | 689 |
| 22% initial margin | 5 | 1,100 | 0 | 0 | 0 |

The same submitted orders and shock under the tighter policy leave 350 atoms of maintenance headroom. Both paths use a constructed order book, with all amounts in integer quote atoms. The replay records each rejected request, execution price, fee, funding payment and insurance transfer. [Flagship replay and operator report](platform/reports/margin-modes-operator.md) · [Machine-readable outcomes](platform/reports/stress.json)

### Cross versus isolated margin

A second native replay starts both configurations with five lots in each of two markets, 1,600 cash atoms and a combined initial margin requirement of 1,000 atoms. Market 1 falls 20%. Shared collateral keeps both positions open under cross margin and leaves no capacity for a withdrawal. The isolated allocation for market 1 liquidates five lots at 790, exhausts its insurance and records 209 atoms of uncovered loss. Market 2 keeps its 295 atoms of withdrawal capacity. [Matched fills and account breakdowns](platform/reports/margin-modes.md)

## Historical observations and calibrated policies

The research estimates dated margin tiers and lot limits from BTC, EUR and CHF reference prices. It compares frozen policies on 2022–2025 mark paths with modeled execution costs. Each maintenance breach triggers a modeled liquidation at the following reference mark. The hypothetical episodes overlap in time and reset collateral and insurance between episodes.

| Market | Episodes per policy | Collateral per $100 gross, flat → calibrated | Breaches | Insolvencies | Uncovered USD |
| --- | ---: | ---: | ---: | ---: | ---: |
| BTC | 5,836 | $10.00 → $21.05 | 194 → 266 | 41 → 4 | $31,690.29 → $330.28 |
| EUR | 3,992 | $2.00 → $3.18 | 124 → 132 | 26 → 2 | $690.92 → $0.00 |
| CHF | 3,992 | $2.00 → $3.91 | 106 → 56 | 30 → 2 | $3,176.51 → $47.13 |

The BTC calibration raises collateral and narrows the entry-to-maintenance buffer for small positions. The resulting policy triggers more liquidations and leaves fewer modeled insolvencies. The study uses two pre-calibration BTC sessions for best-bid summaries and an assumed execution book for FX. [Research methodology and data attribution](research/README.md) · [Policy results and listing dispositions](research/results/REPORT.md)

**Through the matching engine.** A separate replay follows the November 7–9, 2022 BTC drawdown with the frozen BTC policy. A stale-price order is rejected. The first attempt to liquidate a 100-lot position finds no bid, and the next day a constructed bid closes it at a USD 15,858.760 BTC-equivalent price. The reference closes are historical observations. Opening liquidity, the exit bid and the fills are simulated. Two independent journals match all 19 receipts and 18 financial events, ending with $18.909488 of uncovered loss. [Historical replay, marks and journal digest](research/results/historical-replay.md)

## Financial and systems evidence

| Boundary | What was verified |
| --- | --- |
| Deterministic settlement | Checked integer arithmetic, independent Python reference vectors, balanced postings, explicit fee and funding treatment, and versioned replay of legacy financial decisions. [Financial specification](risk-core/SPECIFICATION.md) |
| Durable admission | SQLite commits request, receipt and postings together. Integration tests exercise simultaneous withdrawals, a failed append, a lost acknowledgment and deterministic retries. [Transaction sequence and recovery model](platform/OPERATIONS.md#simulator-authority-pricing-and-recovery) · [Gateway tests](platform/tests/test_gateway.py) |
| Local Solana validator | Agave 2.3.13 processed 39 signed transactions, including 14 expected rejections with verified application-state rollback. A recorded paired open consumed 6,792 compute units. The residual liquidation consumed 7,790. An indexer interruption recovered missed changes from finalized account snapshots, and a lost submission reply was resolved by signature. [Measured transactions and trust model](blockchain/README.md#recorded-run) |

The local Solana run uses a controlled price publisher, authorized paired settlements and SPL test tokens. Its compute units measure individual transactions on one local validator. The simulator and local validator own independent financial states.

### Native performance

![Recorded native benchmark timings grouped by execution boundary](docs/media/native-benchmark.png)

The original profile-guided optimization reduced median single-market mark commit from **48.641 µs to 0.741 µs** at 256 accounts between revisions **bd3f747 and 10683cc**. That phase includes checked price admission and publication to the in-memory journal. Portfolio repricing is measured separately. In the same 256-account benchmark, indexed repricing performed 7,168 account evaluations versus 32,768 for full recomputation over 128 measured updates, with the risk maps compared throughout.

Nine paired runs refreshed the native timings at the final financial implementation revision **60ede04**. The median run's p50 statistic was **0.300 µs** for an account's full margin breakdown in a 256-account venue, **0.501 µs** for a crossing order with a counted C++/Rust fill callback, and **2.294 µs** for a crossing order with complete in-memory financial settlement. In the paired comparison the earlier full-settlement p50 statistic was 2.164 µs. The current path includes request and receipt retention for retry correctness, alongside other changes between the measured revisions.

The C++/Rust measurements separate matching with a counted fill callback from matching with full in-memory financial settlement. Full settlement includes reservation, both sides of the fill, fees and receipt construction. Durable SQLite admission and network I/O sit outside these intervals. Spot timing, historical replay results and Solana compute units each have their own measurement boundary. [Revision-specific results, correctness costs and methodology](platform/reports/performance.md) · [Spot performance and profiling](docs/PERFORMANCE.md)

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

Follow one order from the durable writer through FIFO planning, paired financial settlement and the final acknowledgment in the [transaction sequence diagram](platform/OPERATIONS.md#simulator-authority-pricing-and-recovery).

## Reproduce the flagship replay

Use Linux or WSL2 with Cargo and Rust, a C++20 compiler and Python 3.11+. A cold Cargo build downloads locked dependencies. The explorer and research scripts use the Python standard library. [Toolchains, resource sizing and troubleshooting](docs/REPRODUCE.md)

```sh
cargo build --release --locked --manifest-path platform/Cargo.toml --bin perp-platform
venue=platform/target/release/perp-platform
run=$(mktemp -d)
python3 platform/examples/stress.py "$venue" "$run/stress" > "$run/stress.json"
python3 platform/report.py "$run/stress"
"$venue" verify "$run/stress/baseline/venue.sqlite"
```

The baseline report shows `3 @ 790`, a rejected attempt with `no executable liquidation liquidity`, `7 @ 760`, `128` atoms of insurance paid and `689` uncovered. The replay verifies snapshot recovery and identical receipts when every request is retried. The verification guide also covers the historical BTC replay, local validator, spot executable and explorer build.

## Project lineage and further reading

- **High-Performance Trading Simulator** supplies the C++ price-time engine, order identity, replay tools and standalone spot executable. The extension reuses matching and preserves the spot account rules. [Upstream simulator](https://github.com/ThePhysic/high-performance-trading-simulator) · [Spot CLI and replay format](docs/USAGE.md)
- **Quantitative Research Lab** supplies pinned H.10 input and sampled BTC best-bid summaries. This repository maps the observations into enforceable configurations, validates frozen policies out of sample and retains a standalone research run. [Upstream research lab](https://github.com/ThePhysic/quantitative-research-lab) · [Source manifests and optional compatibility interface](research/README.md#data-rights-and-lineage)
- **The derivatives extension** adds the Rust perpetual ledger, portfolio reservations and margin, priced liquidation and insolvency, versioned gateway recovery, an SBF risk program and a Rust indexer. [Financial specification](risk-core/SPECIFICATION.md) · [Operations](platform/OPERATIONS.md) · [Validation](docs/CI.md) · [Software and data terms](NOTICE.md)
