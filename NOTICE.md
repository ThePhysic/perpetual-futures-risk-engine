# Software terms and data attribution

The repository follows the original High-Performance Trading Simulator’s software licensing model. No separate software license has been granted by the repository owner. GitHub’s terms apply to use of the hosted repository. The third-party components and source datasets retain their own terms. [Upstream simulator](https://github.com/ThePhysic/high-performance-trading-simulator) · [GitHub guidance on repository licensing](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/customizing-your-repository/licensing-a-repository)

| Material | Attribution and terms |
| --- | --- |
| BTC daily reference prices | Maketo, *Bitcoin Historical Returns by Month and Year*, CC BY 4.0. The archived panel selects the UTC date and USD close for 2017–2025. The historical replay also shows three excerpted closes. [Original snapshot](https://github.com/Maketocom/bitcoin-historical-returns/tree/14aaff8310f28fe673ef6d8b5f4d7622c450aaf0) · [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| EUR and CHF reference prices | Federal Reserve Board H.10, via the pinned Quantitative Research Lab snapshot. The Board identifies its materials as public domain unless stated otherwise. CHF quotations are inverted to USD per CHF for the comparison. [Series and transformations](research/data/h10-manifest.json) · [Federal Reserve terms](https://www.federalreserve.gov/disclaimer.htm) |
| BTC liquidity evidence | Quantitative Research Lab aggregate session summaries of Bitstamp BTC/USD via Tardis.dev. Raw order book observations are outside the repository, Pages payload and release evidence bundle. [Session manifest](research/data/btc-quotes-manifest.json) · [Tardis.dev terms](https://docs.tardis.dev/legal/terms-of-service) |
| External software | Rust dependencies are listed in the Cargo lockfiles. The chain demonstration uses Agave, the SPL Token program and solders under their respective upstream terms. Release evidence consists of reports and replay outputs. [Local validator dependencies](blockchain/README.md#dependency-checks) |

Further provenance, retrieval dates and methodology are recorded alongside the study. [Calibration and data lineage](research/README.md#data-rights-and-lineage)
