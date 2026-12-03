# Same-portfolio margin comparison

Two independent venue journals match five long lots in each of two markets at 1,000 quote atoms. Both start with 1,600 cash atoms, 10% initial margin, 5% maintenance and a 10 bp trading fee. The cross account pools the deposit. The isolated variant allocates 800 to each market. Market 1 falls to 800 while market 2 holds at 1,000. Both have access to a five-lot bid at 790, a 100 bp liquidation fee and a 50-atom insurance seed.

| Mode | Stage | Account | M1 / M2 lots | Marked equity | Initial | Maintenance | MM headroom | Withdrawable cash | Status |
|---|---|---:|---:|---:|---:|---:|---:|---:|---|
| cross | entry | 1 | 5 / 5 | 1590 | 1000 | 500 | 1090 | 590 | Healthy |
| cross | shocked | 1 | 5 / 5 | 590 | 900 | 450 | 140 | 0 | Healthy |
| cross | final | 1 | 5 / 5 | 590 | 900 | 450 | 140 | 0 | Healthy |
| isolated | entry | 1 | 5 / 0 | 795 | 500 | 250 | 545 | 295 | Healthy |
| isolated | entry | 2 | 0 / 5 | 795 | 500 | 250 | 545 | 295 | Healthy |
| isolated | shocked | 1 | 5 / 0 | -205 | 400 | 200 | -405 | 0 | Healthy |
| isolated | shocked | 2 | 0 / 5 | 795 | 500 | 250 | 545 | 295 | Healthy |
| isolated | final | 1 | 0 / 0 | -209 | 0 | 0 | -209 | 0 | Resolved |
| isolated | final | 2 | 0 / 5 | 795 | 500 | 250 | 545 | 295 | Healthy |

| Mode | 100-atom withdrawal preview on M2 account | M1 liquidation | Actual exit | Insurance remaining | Uncovered loss |
|---|---|---|---|---:|---:|
| cross | Margin | Ineligible | No fill | 50 | 0 |
| isolated | OK | OK | 5 @ 790 | 0 | 209 |

The combined entry initial requirement is identical under this additive margin schedule. With shared cash, collateral backing market 2 absorbs the first market’s loss. The cross book can maintain both positions, but the same loss consumes its available withdrawal capacity. With isolated cash, the trader can still withdraw from the second market’s allocation. The first allocation enters liquidation and retains the uncovered deficit after insurance. A negative maintenance headroom identifies a breach before the liquidation command changes its status. The withdrawal check uses a read-only preview in both journals.

All amounts are integer quote atoms. Each row comes from the platform’s inspect command. Matching receipts verify that position size and entry price agree across runs. The local simulator checks each journal’s account evaluations against a full rebuild.

```sh
python platform/examples/margin_modes.py /path/to/perp-platform
```
