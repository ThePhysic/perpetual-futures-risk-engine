# Native execution and portfolio risk measurements

## Release benchmark

The release benchmark measures financial implementation `60ede04` and reruns `10683cc` on the same host. The paired experiment used a Ryzen 9 7940HS pinned to logical CPU 4 under WSL2, with Rust 1.100.1 and GCC 15.2.0. Both binaries used locked dependencies and Cargo's release profile. Each binary received one discarded process run, followed by nine measured invocations with alternating order. Reported values are medians of the per-invocation percentiles. [Raw paired runs, workload counts and binary fingerprints](risk-benchmark-release.json)

| Native order phase and measurement boundary | `10683cc` p50 / p95 | `60ede04` p50 / p95 |
|---|---:|---:|
| Resting order through the C++ book and Rust callback | 0.421 / 0.761 µs | 0.381 / 0.661 µs |
| Resting order including pre-trade checks and margin reservation | 1.213 / 3.326 µs | 1.523 / 4.569 µs |
| Crossing order through the C++ book and Rust callback | 0.531 / 0.902 µs | 0.501 / 0.822 µs |
| Crossing order including pre-trade checks and complete paired settlement | 2.164 / 5.009 µs | 2.294 / 5.961 µs |

Each run processed 1,024 measured resting/crossing pairs with two accounts in one market. The callback-only path checks fill counts. The financial path includes risk checks, staging, positions, fees, ledger postings and receipt construction. The newer direct venue also retains request identities and receipts, so an idempotent retry returns its original receipt after later state changes. Resting admission p50 increased by 25.6% and paired settlement p50 by 6.0% in the comparison, with overlapping per-run p50 ranges for both paths. The measured change spans both revisions, including updated dependencies. Isolating the cost of receipt retention would require otherwise identical builds. SQLite commits, transport and asynchronous monitoring sit outside these orders' timing boundary. The operational design describes the separately exercised durable-admission path. [Operations](../OPERATIONS.md)

| Risk phase at `60ede04` · 256 accounts, eight markets | p50 / p95 |
|---|---:|
| Single-market price validation and ledger commit | 0.301 / 2.294 µs |
| One account's health and full contribution breakdown | 0.300 / 0.672 µs |
| Full portfolio repricing | 56.827 / 105.397 µs |
| Indexed portfolio repricing | 56.346 / 92.212 µs |

The indexed monitor evaluated 7,168 accounts' health across 128 measured updates, compared with 32,768 full evaluations. It avoided 78.1% of risk calculations while maintaining the dependency and expiry indices. Every invocation checked exact equality across 40,960 account-health comparisons, including warm-up. An entire portfolio epoch includes updating the health map. The price commit and one-account calculation are individually timed.

## Archived price commit optimization

A phase profile of 128 single-market price updates exposed a cost in the authoritative Rust ledger. Median price commit time increased from 2.36 µs with 16 accounts to 48.64 µs with 256 accounts. Each observation updates one market, yet the general atomic batch implementation copied the entire account population before applying it.

The specialized single-observation path validates the ID, clock, revision, sequence and source timestamp before publishing the price and its journal entry. It shares the observation transition with multi-command batches. Regression tests compare the two paths after fresh, duplicate, invalid and out-of-order observations. Paired settlements and multi-command updates still stage the entire state.

| Single-market price commit | `bd3f747` p50 | `10683cc` p50 | `bd3f747` p95 | `10683cc` p95 |
|---|---:|---:|---:|---:|
| 16 accounts | 2.364 µs | 0.140 µs | 3.938 µs | 0.711 µs |
| 256 accounts | 48.641 µs | 0.741 µs | 96.591 µs | 6.633 µs |

These measurements isolate financial admission, source validation and journal publication. Portfolio indexing and risk recomputation run in separately timed phases. Each process ran on an unpinned WSL2 CPU. Scheduling, cache pressure and other host workloads affect these short samples. The 256-account median improvement of 65.6× applies only to single-price commit in this experiment. General settlement still copies state, making account population a scalability constraint for that path. [Baseline measurements](risk-benchmark-baseline.json) · [Optimized measurements](risk-benchmark.json)

## Archived portfolio repricing at `10683cc`

The deterministic population generator distributes accounts across eight markets. Each long has a short counterparty. One quarter of the account pairs use isolated margin, the remaining pairs hold positions in two markets. Every third account also deposits a volatile collateral asset, and one trader in each pair has a resting order. A rotating market receives a new mark and index on every step. The full comparison updates a map of every account's health. The indexed monitor maintains its exposure and expiry indices while recalculating affected accounts. The benchmark alternates their execution order and compares every field of both result maps after every step, including warm-up.

| Population | Positions | Orders | Method | Risk evaluations across 128 updates | Per update p50 | Per update p95 |
|---|---:|---:|---|---:|---:|---:|
| 16 | 28 | 8 | Full | 2,048 | 2.485 µs | 3.055 µs |
| 16 | 28 | 8 | Indexed | 448 | 2.044 µs | 2.755 µs |
| 256 | 448 | 128 | Full | 32,768 | 92.623 µs | 124.032 µs |
| 256 | 448 | 128 | Indexed | 7,168 | 86.812 µs | 116.118 µs |

For 256 accounts, both methods agreed on 40,960 comparisons across 32 warm-up and 128 measured updates. The indexed version completed 12,221 measured update epochs per second. It avoided 78.1% of individual risk evaluations. Updating dependency and expiry indices consumes part of that saving. A standalone call to compute one account's full margin and contribution breakdown in that population measured 0.571 µs p50 and 0.831 µs p95. [Raw timing totals and percentiles](risk-benchmark.json)

## Archived matching and settlement at `10683cc`

A second experiment submits 1,024 measured resting/marketable order pairs following 32 warm-up pairs. The two traders alternate trade direction and return to flat after each two pairs. Both paths run the actual C++ price-time engine, Rust-to-C++ order call and C++-to-Rust fill callback. The comparison path accepts each callback after checking its fill count. The complete path creates reservations and atomically settles paired positions, fees and journal records.

| Path | p50 | p95 | Commands/s in timed phase |
|---|---:|---:|---:|
| Resting order, C++ and FFI callback | 0.411 µs | 0.692 µs | 1,899,124 |
| Resting order with Rust pre-trade margin and reservation | 1.213 µs | 3.597 µs | 608,156 |
| Crossing order, C++ and FFI callback | 0.511 µs | 0.822 µs | 1,886,320 |
| Crossing order with Rust pre-trade and paired settlement | 2.144 µs | 5.049 µs | 351,113 |

The difference includes financial state copying, risk calculation, journal writes and receipt construction. Both paths pay the native boundary crossing. The measurements exclude durable SQLite admission, network latency and the asynchronous monitor. The existing simulator's separately retained 300,000-command mixed spot benchmark reports 712,251 commands/s and 0.651 µs core p50 under its own command mix and serialization boundaries. [Original C++ benchmark](../../reports/linux/profile-candidate/bench-stat.json)

## Reproduction

### Original spot behavior and timing

Two Release builds compiled the original spot simulator at `82fce42` and the extended engine at `10683cc` with GCC 15.2.0 and identical flags (`-O3 -DNDEBUG -std=c++20 -Wall -Wextra -Wpedantic`). Each profile submitted 120,000 spot commands in direct mode, seed 42. The comparison pinned both processes to logical CPU 4 on the WSL2 host. Each binary received one untimed warm-up per profile and ten measured runs, alternating execution order. The simulator's elapsed interval includes canonical output processing. [Raw spot samples, build fingerprints and workload hashes](spot-comparison.json)

| Spot workload | Original median elapsed | Extended median elapsed | Change | Original / extended median core p95 |
|---|---:|---:|---:|---:|
| Crossing | 197.72 ms | 200.23 ms | +1.27% | 1,417.5 / 1,363 ns |
| Mixed submit, partial fill, replace and cancel | 143.09 ms | 147.33 ms | +2.96% | 1,077 / 1,107 ns |

Both binaries produced byte-identical event, state and journal files for each workload. The extended simulator also replayed the original journals against the historical event and state files. Every warm-up and measured digest matched its canonical file. Crossing trace/state digests were `babda3b97b496231` / `c02a847543a47daf`. Mixed trace/state digests were `99e8088737707205` / `05517b99fb713ab9`.

The extended median elapsed time rose slightly on both profiles. Across paired repetitions, crossing elapsed differences ranged from −11.41% to +13.73%, and mixed differences from −19.71% to +11.65%. Mean extended/original commands-per-second ratios were 1.006 and 0.993, respectively. This run establishes deterministic equivalence on these workloads and quantifies the timing variation. A tighter bound on small regressions would require more repetitions on a quieter host.

Build `hpts` from the two indicated revisions in separate directories using `-DCMAKE_BUILD_TYPE=Release -DBUILD_TESTING=OFF`. From the extended checkout, reproduce the comparison with the existing harness.

```sh
taskset -c 4 python3 tools/compare_binaries.py \
  --baseline /path/to/original/build/hpts --candidate /path/to/extended/build/hpts \
  --output-dir build/spot-comparison --profiles crossing mixed \
  --mode direct --count 120000 --seed 42 --repetitions 10
```

### Derivatives benchmark

The archived optimization used Linux 6.18.58.1-microsoft-standard-WSL2 on a Ryzen 9 7940HS, 16 logical CPUs, Rust 1.100.1, LLVM 23.1.5 and Ubuntu GCC 15.2.0. Both runs used the Cargo release profile. The source controls workload sizes, adaptive dependency updates, equality checks and warm-up. Percentiles use nearest rank on elapsed monotonic nanoseconds. Throughput divides measured sample count by the sum of timed intervals.

```sh
cargo run --locked --release --manifest-path platform/Cargo.toml --bin risk_bench
cargo test --locked --manifest-path risk-core/Cargo.toml --all-features
```

For the archived optimization, run the same benchmark from detached checkouts of `bd3f747` and `10683cc`. To repeat the release comparison on Linux, build the benchmark from detached checkouts of `10683cc` and `60ede04` with the same compiler and `cargo build --locked --release --manifest-path platform/Cargo.toml --bin risk_bench` in each checkout. Then run the paired collector with Python 3.11 or newer, choosing a CPU available on your host.

```sh
CXX=/usr/bin/g++ taskset -c 4 python3 tools/compare_risk_benchmarks.py \
  --baseline /path/to/baseline/platform/target/release/risk_bench \
  --baseline-revision 10683cc82ab30c739d0642cfb2ad627c9b35a8ab \
  --candidate /path/to/release/platform/target/release/risk_bench \
  --candidate-revision 60ede04f0beaf9819ff052ccf6cb369fe589a6cf \
  --repetitions 9 --output build/risk-benchmark-reproduction.json
```

Render the committed README figure with `python3 tools/generate_benchmark_figures.py` using Matplotlib 3.10.9. The two panels use their respective locked evidence files and latency scales. The original matching-only baseline has its own rebuild and profiling instructions. [Original simulator methodology](../../docs/PERFORMANCE.md)
