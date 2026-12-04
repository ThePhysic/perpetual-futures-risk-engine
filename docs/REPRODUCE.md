# Reproduce the evidence

Start at the tagged release for a fixed source and evidence pair. Use Linux x86-64 or WSL2 for the derivatives simulator and validator. Under WSL2, clone into the Linux filesystem for the build and SQLite experiments. The standalone C++ spot simulator also runs on Windows with MSVC.

| Path | Toolchain and resources |
| --- | --- |
| Native derivatives and explorer | Tested with Rust 1.100.1, GCC 15.2 and Python 3.14 on WSL2, plus hosted Ubuntu 24.04. Research scripts support Python 3.11+. Reserve a few GB for Cargo builds and caches. The explorer runs without a server-side application after generation. |
| Original spot build | CMake, a C++20 compiler, and Python for CLI tests. CI covers GCC 13 on Ubuntu 24.04, GCC 15 sanitizer builds on Ubuntu 26.04 and MSVC on Windows 2025. |
| Local Solana | Agave 2.3.13, SBF platform-tools v1.48, native Rust and Python with uv or venv. Plan on several GB of free disk for toolchains and caches. The harness uses loopback port 18899. [Checksummed setup](../blockchain/README.md#reproduce-the-experiment) |

For a hosted equivalent of the flagship and historical workflows, run:

```sh
bash tools/validate_perpetuals.sh
cargo build --release --locked --manifest-path platform/Cargo.toml --bin perp-platform
venue=platform/target/release/perp-platform
python3 research/historical_replay.py "$venue" --check
python3 platform/examples/margin_modes.py "$venue"
```

The validator prints the scratch output directory. Inspect its `stress/baseline` and `stress/higher_initial` subdirectories for input requests, all receipts, the financial ledger and before/after snapshots. The baseline report shows 689 quote atoms uncovered, while the higher-initial-margin policy reports zero. The historical check verifies the committed BTC report against a newly executed pair of journals.

## Explore the same evidence in a browser

```sh
python3 explorer/build.py --binary "$venue" --output build/explorer
python3 -m http.server 8000 --directory build/explorer
```

Open [http://localhost:8000](http://localhost:8000). The browser requests a local JSON projection and renders evidence from the native harness and archived results. The file is also downloadable from the explorer.

## Troubleshooting

- Start the scenario with a fresh output path. A replay refuses an existing scenario directory to prevent mixing evidence from different genesis states.
- If Cargo reports that the lockfile needs an update, check the toolchain and use the committed lockfile. Initial builds require access to the declared registries. The research checks use the checked-in normalized snapshots offline.
- If the local validator cannot bind loopback port 18899, close the process already serving that port. For an SBF toolchain or signing dependency error, compare versions and checksums with the local-validator guide.
- Serve the explorer over HTTP. Opening the HTML directly from disk can prevent the browser from loading its local evidence JSON.
- Run performance experiments outside heavily shared or active build environments. Record the measured revision, hardware, timed interval and sample count with any result. [Native measurement protocol](../platform/reports/performance.md) · [Spot profiling](PERFORMANCE.md)
