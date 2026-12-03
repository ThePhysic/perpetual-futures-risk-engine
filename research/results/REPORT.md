# Market listing and policy evaluation

Candidates effective at 2022-01-01T00:00:00Z use earlier published inputs. The held-out evaluation ends on 2025-12-31.

## Candidate markets

| Market | Training marks through | Return intervals | One-mark volatility | Two-mark ES, long / short | First band USD | IM / MM (bp) | Second band IM / MM (bp) | Max lots |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| BTC | 2021-12-30 | 1,824 | 4.27% | 19.31% / 20.20% | 32,745 | 2061 / 1602 | 2161 / 1702 | 1,389 |
| EUR | 2021-12-23 | 5,261 | 0.59% | 2.67% / 2.67% | 25,000 | 310 / 214 | 335 / 239 | 44,169 |
| CHF | 2021-12-23 | 5,261 | 0.66% | 2.95% / 3.40% | 25,000 | 382 / 256 | 407 / 281 | 45,929 |

The proposed BTC tier boundary sizes the modeled trade to about one displayed best bid (0.695 BTC at the last eligible close). Across 335,599 bid observations on two sampled sessions, the worst daily mean bid-crossing cost was 2.83 bp. In shallow books an average 92.7% of the session-median hypothetical sale exceeded the bid. A sampled level-one size leaves deeper execution cost uncertain. The second margin band carries an additional assumed 100 bp BTC impact allowance. FX sizing uses a hypothetical USD 25,000 boundary and 25 bp impact allowance because H.10 supplies no quotes or depth.

All three configurations qualify for a controlled simulated listing in pending state. External listing is deferred. The BTC panel measures spot closing risk and two dates of best bids, with no independent derivatives oracle, ask-side execution study or reliable stress-depth floor. EUR and CHF reference marks span closures, arrive with a modeled publication lag and have no depth history. A continuously tradeable contract would need executable multi-session depth, timely independent prices, basis and funding evidence, and explicit closure windows. The proposed simulation oracle requires a fresh observation within 15 logical seconds and allows at most 100 bp mark/index divergence. Those limits belong to the controlled test feed.

## Historical marks, simulated exits

| Market | Policy | Episodes | Collateral per $100 gross | Maintenance breaches | Insolvencies | Execution cost USD | Insurance USD | Uncovered USD |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| BTC | flat | 5,836 | 10.00 | 194 | 41 | 37,372.28 | 8,671.70 | 31,690.29 |
| BTC | calibrated | 5,836 | 21.05 | 266 | 4 | 60,351.78 | 562.87 | 330.28 |
| EUR | flat | 3,992 | 2.00 | 124 | 26 | 8,358.58 | 2,747.47 | 690.92 |
| EUR | calibrated | 3,992 | 3.18 | 132 | 2 | 8,895.79 | 35.70 | 0.00 |
| CHF | flat | 3,992 | 2.00 | 106 | 30 | 8,115.71 | 4,338.70 | 3,176.51 |
| CHF | calibrated | 3,992 | 3.91 | 56 | 2 | 4,301.35 | 331.25 | 47.13 |

BTC required 21.05 USD per 100 gross under the candidate. A narrower entry-to-maintenance buffer for small positions raised breach counts from 194 to 266, while extra collateral reduced uncovered losses from 31,690.29 to 330.28 USD. The worst candidate BTC episode opened on 2022-11-07, breached on 2022-11-08 and closed on 2022-11-09. Funding, intraday barriers and price feedback are absent from this comparison. Episode totals sum independent hypothetical accounts with replenished insurance; counts overlap in time.

## Constructed portfolio stress

| Shock | Margin | Mode | Exit | Required USD | Mark notional closed USD | Cost USD | Insurance USD | Uncovered USD |
|---|---|---|---|---:|---:|---:|---:|---:|
| gap | flat | cross | partial | 2,848.52 | 47,084.30 | 357.62 | 250.00 | 8,720.35 |
| gap | flat | cross | full | 2,848.52 | 47,084.30 | 357.62 | 250.00 | 8,720.35 |
| gap | flat | isolated | partial | 2,848.52 | 47,317.48 | 358.83 | 250.00 | 8,955.66 |
| gap | flat | isolated | full | 2,848.52 | 47,317.48 | 358.83 | 250.00 | 8,955.66 |
| gap | calibrated | cross | partial | 5,650.13 | 47,084.30 | 357.62 | 250.00 | 6,116.50 |
| gap | calibrated | cross | full | 5,650.13 | 47,084.30 | 357.62 | 250.00 | 6,116.50 |
| gap | calibrated | isolated | partial | 5,650.13 | 47,317.48 | 358.83 | 250.00 | 6,351.80 |
| gap | calibrated | isolated | full | 5,650.13 | 47,317.48 | 358.83 | 250.00 | 6,351.80 |
| rebound | flat | cross | partial | 2,848.52 | 5,227.08 | 70.49 | 0.00 | 0.00 |
| rebound | flat | cross | full | 2,848.52 | 26,814.25 | 224.22 | 0.00 | 0.00 |
| rebound | flat | isolated | partial | 2,848.52 | 13,346.15 | 111.93 | 0.00 | 0.00 |
| rebound | flat | isolated | full | 2,848.52 | 18,440.34 | 180.63 | 0.00 | 0.00 |
| rebound | calibrated | cross | partial | 5,650.13 | 841.65 | 11.35 | 0.00 | 0.00 |
| rebound | calibrated | cross | full | 5,650.13 | 26,814.25 | 224.22 | 0.00 | 0.00 |
| rebound | calibrated | isolated | partial | 5,650.13 | 7,352.96 | 47.01 | 0.00 | 0.00 |
| rebound | calibrated | isolated | full | 5,650.13 | 18,440.34 | 180.63 | 0.00 | 0.00 |

Each margin mode begins with identical positions and total adjusted collateral for a given policy. Isolated allocations cannot absorb another market's loss. In the severe gap, available liquidity is exhausted before partial and full exits can diverge materially. The rebound shows the execution cost of selling additional lots before prices recover. Per-step quantities, marks, actual modeled fills, fees, and ending exposure appear in the JSON.

## Joint FX mark shocks

| Window | Intervals | EUR/CHF correlation of USD returns | Worst loss per $100 long/long | Worst loss per $100 long/short |
|---|---:|---:|---:|---:|
| holdout | 1000 | 0.746 | 1.580 | 1.164 |
| 2022 UK fiscal episode | 18 | 0.522 | 1.038 | 0.569 |
| 2020 pandemic dislocation (training context) | 44 | 0.953 | 1.715 | 0.301 |

Both portfolios reset equal absolute USD exposures at each joint mark. In a long/long book, synchronised moves can compound losses. In a long/short book they can offset each other, but the worst loss remains positive. These realized shocks inform the scenario report. Operational initial margin uses the summed, progressive requirements.

![Historical collateral and residual losses](policy-comparison.png)

[Reproduction, data rights and experiment assumptions](../README.md)
