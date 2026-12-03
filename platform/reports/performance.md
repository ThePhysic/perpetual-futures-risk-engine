# Native execution and portfolio risk measurements

A phase profile of 128 single-market price updates exposed a cost in the authoritative Rust ledger. Median price commit time increased from 2.36 µs with 16 accounts to 48.64 µs with 256 accounts. Each observation updates one market, yet the general atomic batch implementation copied the entire account population before applying it.

The specialized single-observation path validates the ID, clock, revision, sequence and source timestamp before publishing the price and its journal entry. It shares the observation transition with multi-command batches. Regression tests compare the two paths after fresh, duplicate, invalid and out-of-order observations. Paired settlements and multi-command updates still stage the entire state.

| Single-market price commit | Baseline p50 | New p50 | Baseline p95 | New p95 |
|---|---:|---:|---:|---:|
| 16 accounts | 2.364 µs | 0.140 µs | 3.938 µs | 0.711 µs |
| 256 accounts | 48.641 µs | 0.741 µs | 96.591 µs | 6.633 µs |

These measurements isolate financial admission, source validation and journal publication. Portfolio indexing and risk recomputation run in separately timed phases. Each process ran on an unpinned WSL2 CPU. Scheduling, cache pressure and other host workloads affect these short samples. The 256-account median improvement of 65.6× applies only to single-price commit in this experiment. General settlement still copies state, making account population a scalability constraint for that path. [Baseline measurements](risk-benchmark-baseline.json) · [Optimized measurements](risk-benchmark.json)

## Portfolio repricing

The deterministic population generator distributes accounts across eight markets. Each long has a short counterparty. One quarter of the account pairs use isolated margin, the remaining pairs hold positions in two markets. Every third account also deposits a volatile collateral asset, and one trader in each pair has a resting order. A rotating market receives a new mark and index on every step. The full comparison updates a map of every account's health. The indexed monitor maintains its exposure and expiry indices while recalculating affected accounts. The benchmark alternates their execution order and compares every field of both result maps after every step, including warm-up.

| Population | Positions | Orders | Method | Risk evaluations across 128 updates | Per update p50 | Per update p95 |
|---|---:|---:|---|---:|---:|---:|
| 16 | 28 | 8 | Full | 2,048 | 2.485 µs | 3.055 µs |
| 16 | 28 | 8 | Indexed | 448 | 2.044 µs | 2.755 µs |
| 256 | 448 | 128 | Full | 32,768 | 92.623 µs | 124.032 µs |
| 256 | 448 | 128 | Indexed | 7,168 | 86.812 µs | 116.118 µs |

For 256 accounts, both methods agreed on 40,960 comparisons across 32 warm-up and 128 measured updates. The indexed version completed 12,221 measured update epochs per second. It avoided 78.1% of individual risk evaluations. Updating dependency and expiry indices consumes part of that saving. A standalone call to compute one account's full margin and contribution breakdown in that population measured 0.571 µs p50 and 0.831 µs p95. [Raw timing totals and percentiles](risk-benchmark.json)

## Matching and settlement boundary

A second experiment submits 1,024 measured resting/marketable order pairs following 32 warm-up pairs. The two traders alternate trade direction and return to flat after each two pairs. Both paths run the actual C++ price-time engine, Rust-to-C++ order call and C++-to-Rust fill callback. The comparison path accepts each callback after checking its fill count. The complete path creates reservations and atomically settles paired positions, fees and journal records.

| Path | p50 | p95 | Commands/s in timed phase |
|---|---:|---:|---:|
| Resting order, C++ and FFI callback | 0.411 µs | 0.692 µs | 1,899,124 |
| Resting order with Rust pre-trade margin and reservation | 1.213 µs | 3.597 µs | 608,156 |
| Crossing order, C++ and FFI callback | 0.511 µs | 0.822 µs | 1,886,320 |
| Crossing order with Rust pre-trade and paired settlement | 2.144 µs | 5.049 µs | 351,113 |

The difference includes financial state copying, risk calculation, journal writes and receipt construction. Both paths pay the native boundary crossing. The measurements exclude durable SQLite admission, network latency and the asynchronous monitor. The existing simulator's separately retained 300,000-command mixed spot benchmark reports 712,251 commands/s and 0.651 µs core p50 under its own command mix and serialization boundaries. [Original C++ benchmark](../../reports/linux/profile-candidate/bench-stat.json)

## Reproduction

The retained native results used Linux 6.18.58.1-microsoft-standard-WSL2 on a Ryzen 9 7940HS, 16 logical CPUs, Rust 1.100.1, LLVM 23.1.5 and Ubuntu GCC 15.2.0. Both runs used the Cargo release profile. The source controls workload sizes, adaptive dependency updates, equality checks and warm-up. Percentiles use nearest rank on elapsed monotonic nanoseconds. Throughput divides measured sample count by the sum of timed intervals.

```sh
cargo run --locked --release --manifest-path platform/Cargo.toml --bin risk_bench
cargo test --locked --manifest-path risk-core/Cargo.toml --all-features
```

For the pre-optimization version, run the same benchmark from a detached checkout of `bd3f747`. This revision contains the benchmark, native gateway, and full-state price staging. The original matching-only baseline has its own rebuild and profiling instructions. [Original simulator methodology](../../docs/PERFORMANCE.md)

