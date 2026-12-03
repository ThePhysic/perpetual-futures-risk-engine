# BTC historical drawdown through the matching engine

A simulated trader deposits $435 and buys 100 lots (0.1 BTC) from a funded counterparty. The venue enforces the frozen January 2022 BTC schedule and its 15-second maximum oracle age. All three reference closes fall in the held-out sample. A single controlled publisher sets index and mark to the Maketo USD close at an assumed receipt time of the following midnight UTC. No observations arrive between daily closes. All orders that execute use a fresh mark.

| Price date | Assumed receipt (UTC) | USD per BTC | Marked equity USD | IM USD | MM USD | MM headroom USD |
|---|---|---:|---:|---:|---:|---:|
| 2022-11-07 | 2022-11-08 00:00 | 20,590.565 | 434.588188 | 424.371545 | 329.860852 | 104.727336 |
| 2022-11-08 | 2022-11-09 00:00 | 18,548.615 | 230.393188 | 382.286956 | 297.148813 | -66.755625 |
| 2022-11-09 | 2022-11-10 00:00 | 15,906.480 | -33.820312 | 327.832553 | 254.821810 | -288.642122 |

At 16 seconds the venue rejected an additional one-lot order with `StalePrice`. At the November 8 close the account breached maintenance. The first close-out attempt returned `no executable liquidation liquidity`. The assumed exit book at the next close offered 100 lots at USD 15,858.760 per BTC, a 30 bp discount rounded down to the engine tick. C++ matched the entire sale. Both the entry liquidity and this delayed exit are constructed. The observed spot prices supply no perpetual funding, basis or executable depth. Modeled funding is zero throughout.

The ledger charged USD 0.728988 in trading fees and USD 1.585876 in liquidation fees to the trader. Insurance paid USD 21.585876, including its seed and the liquidation fee. The final uncovered loss is USD 18.909488.

Two independent journals agreed on all 19 request receipts, 18 financial events, account state and risk results. Canonically sorted financial-event JSON has SHA-256 `f90440ee21a2568219e8b2c25c68aecae6ef254db1e86fc141d2ad0831562735`.

[Data rights and calibration](../README.md) · [Frozen market configurations](markets.json)

```sh
python research/historical_replay.py /path/to/perp-platform --check
```
