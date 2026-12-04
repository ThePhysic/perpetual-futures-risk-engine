# Risk calibration and new-market onboarding

The study turns historical BTC, EUR and CHF reference prices into dated, integer-valued simulator policies. The listing report follows those policies through later market observations and two constructed portfolio paths. All numerical results can be reproduced offline with Python 3.11 or later. [Listing report](results/REPORT.md) · [Parameter estimates and engine policies](results/markets.json) · [Episode results and fill histories](results/evaluation.json)

```sh
python research/study.py --check
python research/reference.py --check
python -m unittest discover -s research -p test_research.py -v
python research/study.py --out research/results
```

Add `--plot` to regenerate the figure with Matplotlib (rendered with 3.10.9). The numeric report uses the standard library. The CSV reference cases exercise integer-atom settlement independently of the floating-point research estimates. [Exact reference model](reference.py) · [Golden vectors](vectors)

## From observations to a listing decision

Each contract settles in USD with one million quote atoms per USD. One BTC lot represents 0.001 BTC. An EUR or CHF lot represents one unit of its underlying. The engine's integer price is micro-USD per lot, with multiplier one. For example, USD 47,000 per BTC maps to 47,000,000 quote atoms per BTC lot. Configure events use market identifiers 1 (BTC), 2 (EUR) and 3 (CHF). [Ready-to-replay requests](results/configure.ndjson)

1. Freeze available observations strictly before 2022-01-01 00:00 UTC. For H.10, use modeled publication timestamps. For BTC, a UTC day's close becomes observable at the following midnight under the research assumption. Use the mean of the worst 1% of the empirical loss distribution, including fractional probability at the boundary. Estimate both long and short risks over one and two consecutive mark intervals. Gaps across market closures remain part of the return. Underlying daily volatility and a trailing 500-interval sensitivity estimate accompany each policy.
2. Set first-band maintenance margin to the larger of long and short one-mark expected shortfall, rounded upward to basis points, plus assumed half spread, 2 bp trading fees and 10 bp liquidation fees. Initial margin covers two-mark expected shortfall plus the same exit budget and a 25 bp model buffer, subject to a floor of maintenance plus 25 bp. The second, marginal band adds a specified impact allowance. The first band stays in force for the first tranche of a large position.
3. For BTC, multiply the median of two daily median displayed best-bid quantities by the last eligible price for the first band. Take the ceiling of the worst daily average bid-crossing cost in bp. Assume equivalent asks for buybacks. Apply a 100 bp extra impact budget beyond the first band. For EUR and CHF, use a scenario book with a USD 25,000 boundary, 5 bp crossing and 25 bp extra impact. Two isolated BTC sessions cannot identify a stable impact curve. FX reference observations do not measure spread, volume or executable capacity.
4. Convert the latest eligible price per contract to quote atoms, rounding upward for sizing. Divide twice the first-band USD budget by this price and round down to whole lots. A mark below one price tick or a limit outside the engine's integer range defers the listing. Cap an order at half the position limit (at least one lot) and open interest at four times the position limit. Market-wide capacity and the 25 bp buffer are explicit scenario assumptions. A larger or differently composed population requires another capacity study.
5. Gate the simulation export on data sufficiency and valid core policy bounds. Less than 500 published returns, a stale training panel, a margin estimate above full notional, or a size budget below one lot defers the listing. The initial state is pending. A later, authorized lifecycle action and a fresh controlled price are needed to trade. Every external listing remains deferred for the reasons in its report. The simulated oracle age and basis limits assume a controlled upstream publisher. Funding uses a bounded, hypothetical eight-hour interval.

Re-emit the packaged candidates with `python research/onboard.py research/results/markets.json`. A single-market export can be remapped to another positive ID. Each emitted request targets a fresh journal at logical time zero. Assign unique operation IDs and an appropriate logical time when composing requests with prior journal history.

For a dated alternative policy, the held-out evaluator begins with the first complete UTC entry day on or after its effective time. An intraday policy change therefore takes effect in the next day's research episode. Calibration excludes prices published at or after its decision time and requires completed BTC liquidity sessions as of that boundary.

```sh
python research/onboard.py research/results/markets.json --asset CHF --market-id 17
python research/listing.py market-spec.json marks.csv --as-of 2025-01-01T00:00:00Z > candidate.json
python research/onboard.py candidate.json --asset AGRI-X --market-id 4
```

For an additional linear instrument, provide strictly ordered `date,published_utc,price_usd` observations, one per observed session. The following example describes the fields for a controlled commodity-linked market. Its depth and operating hours are supplied by the experiment designer. Its policy is estimated from the supplied marks. Market-specific session schedules and operational restrictions must be enforced by the caller when enabling the market.

```json
{
  "asset": "AGRI-X", "data_kind": "synthetic", "source": "controlled session generator",
  "dataset_version": "session-v1", "license": "project-owned synthetic observations",
  "trading_session": "weekdays only",
  "execution": {"half_spread_bps": 10, "tier_usd": 10000, "extra_impact_bps": 50,
                "units_per_lot": 1, "max_age_seconds": 15, "liquidity_source": "assumed book"}
}
```

## How the experiments are scored

**Historical mark replay.** A fresh hypothetical trader enters at each eligible 2022–2025 reference mark at the applicable initial-margin requirement after opening costs. For each asset, simulate long and short positions of 25% and 90% of the frozen position limit, rounded down to lots. The quantile-based and flat policies receive identical gross exposures and mark paths. The benchmark requires 10% initial and 5% maintenance on BTC, and 2% / 1% on each FX leg. The scenario assumes entry capacity (slicing orders where needed), cash collateral and zero periodic funding. At the next observed mark a strict maintenance breach schedules a full exit at the following observed mark. Each exit crosses the assumed spread, pays deeper-level impact on the additional tranche and fees on actual executed value. This models a two-mark resolved horizon, with price risk between trigger and execution. A position still healthy at the first mark exits the risk experiment without a liquidation order.

Each episode resets collateral and USD 250 of loss coverage. Many episodes share the same marks or overlap in time, so their outcomes are dependent. Aggregated uncovered losses and capital per gross dollar compare alternatives on a common population of hypothetical accounts. Portfolio-wide concurrent liquidity demand, last-look behavior, funding, intraday margin calls, entry capacity exhaustion and actual exchange fills are outside this historical comparison. The experiment uses reference observations to value hypothetical continuously margined contracts. Futures basis history and point-in-time published vintages are unavailable here.

**Constructed portfolio paths.** Long BTC, long EUR and short CHF positions begin at one third of their respective lot caps. Allocate 60% of required equity to USD cash and 40% to volatile collateral after a 15% haircut. Both margin modes begin with the same positions and total risk-adjusted collateral for a given policy. On each step, revalue collateral, settle a signed funding transfer against marked exposure, then evaluate health. A breach sells or buys back the highest-margin leg first. Partial exit seeks the smallest whole-lot execution that restores the maintenance threshold subject to available depth. Full exit attempts the entire eligible exposure at that step. Both pay the same stressed spread (an extra 120 bp for BTC and 35 bp for FX), fees and liquidity limit per step. The model assumes uniform execution prices within the available quantity. Remaining volume is explicitly retained. After a flat account's volatile collateral is redeemed at the final scenario mark, the USD 250 insurance balance is shared across all its modeled books. The output includes residual lots, equity, per-fill prices, eligibility, fees, remaining headroom and uncovered deficits. [Shock paths and cash-flow model](stress.py)

**Joint historical FX stress.** Reset the beginning-mark absolute USD weights to one half per leg. Compare long EUR and long CHF with long EUR and short CHF using simultaneous New York noon observations. A separately reported training episode supplies dependence context. BTC daily closes have a different observation time, so BTC/FX joint shocks appear only in the explicitly constructed scenarios.

**Model limitations.** A two-mark liquidation horizon can span several calendar days. Expected shortfall depends on sample composition and on very few extreme observations. Rolling window sensitivity is descriptive, with no adjustment for overlapping two-mark intervals. The current-vintage sources can include revisions. Transfer from spot to derivatives leaves basis, funding, oracle, collateral and liquidation latency risks. Simulated price steps, populations and insurance resources are designed experiments. JSON stores unrounded integer policy parameters and research metrics rounded to ten decimal places. The shared Rust library owns deterministic settlement and margin decisions.

## Data rights and lineage

| Dataset | Provenance and use |
|---|---|
| BTC reference marks | Maketo, *Bitcoin Historical Returns by Month and Year*. CC BY 4.0. We selected UTC date and USD close for 2017–2025 and omitted other fields. The source snapshot is pinned in `freeze_btc.py`; the normalized CSV digest is verified on each run. Retrieved 2026-12-02 US Pacific. [Maketo](https://maketo.com/bitcoin/historical-returns) · [Pinned original](https://github.com/Maketocom/bitcoin-historical-returns/tree/14aaff8310f28fe673ef6d8b5f4d7622c450aaf0) · [License](https://creativecommons.org/licenses/by/4.0/) |
| H.10 | Federal Reserve Board USD bilateral exchange rates. Board content is public domain unless otherwise indicated. The Quantitative Research Lab provided the compressed snapshot and source manifest. Invert CHF/USD source quoting to USD per CHF and use published USD per EUR directly. Omit declared absences. The original study models availability conservatively using weekly calendars. The manifest pins a December 2026 vintage, source retrieval date, upstream hashes, series and transformations. [Source manifest](data/h10-manifest.json) · [Board H.10](https://www.federalreserve.gov/releases/h10/) · [Board terms](https://www.federalreserve.gov/disclaimer.htm) |
| BTC displayed liquidity | Quantitative Research Lab summaries of Bitstamp BTC/USD best bids from Tardis.dev. Eight full UTC sessions from January and July 2021–2024 yield aggregate summaries per date and condition. The frozen calibration uses only the two 2021 dates. The source manifest pins the raw-session archive digests. Only full-session summaries are bundled. Clauses 9.3 and 9.5 govern distribution and restrict model-training use. [Vendor terms](https://docs.tardis.dev/legal/terms-of-service) · [Source-session manifest](data/btc-quotes-manifest.json) |

The upstream inputs came from Quantitative Research Lab revision `2124df75bcf355e614fc97a04a98d1bc234f9107`. To rebuild the BTC daily panel from the pinned upstream file, run `python research/freeze_btc.py`. To reconstruct the Board snapshot and liquidity summaries in that lab revision use `python -m qlab.daily fetch` and `python -m qlab.risk_data --cache data/raw/risk --profiles-out artifacts/risk-profile-check.json`. The archived manifests and local snapshots support the full standalone study. [Upstream source](https://github.com/ThePhysic/quantitative-research-lab/tree/2124df75bcf355e614fc97a04a98d1bc234f9107)

A separately dated reader consumes long-side 97.5% expected shortfall for EUR and CHF from the lab's version 1.0.0 research export. It validates schema version, asset mappings, units, sign convention, confidence, and the forecast and publication times against the caller's as-of instant. It emits the input digest and selected estimates for independent analysis. The December 2025 forecast is too late to enter the January 2022 calibration. The CLI flag and upstream export filename retain their original identifiers for compatibility.

```sh
python research/study.py --p5 ../quantitative-research-lab/reports/risk/p6-v1.json --as-of 2025-12-30T12:00:00Z
```
