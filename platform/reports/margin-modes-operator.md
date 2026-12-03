# Venue stress investigation

The simulator records all amounts in integer quote atoms. The policy comparison follows account 1 under each replay of the submitted order and price path. A tighter policy can reject an entry and change the positions present when prices fall.

| Policy | M1 IM (bp) | Entry lots | Entry IM | Equity before shock | Lots liquidated | Slippage vs mark | Final equity | Insurance paid | Uncovered loss |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| baseline | 1000 | 10 | 1000 | 1580 | 10 | 310 | -689 | 128 | 689 |
| higher_initial | 2200 | 5 | 1100 | 1590 | 0 | 0 | 590 | 0 | 0 |

## baseline

### Markets after stress

| Market | State | Policy v. | Index | Mark | Age (ticks) | Open interest | Funding index |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | Active | 1 | 800 | 800 | 0 | 12 | 1 |
| 2 | Active | 1 | 550 | 550 | 0 | 4 | 0 |

### Account risk

| Stage | Account | Status | Marked equity | Adjusted collateral | Risk equity | Gross | IM | MM | Reserved | MM headroom | Withdrawable |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Before shock | 1 | Healthy | 1580 | 1580 | 1580 | 10000 | 1000 | 600 | 0 | 980 | 580 |
| Before shock | 2 | Healthy | 20000 | 19988 | 20000 | 12000 | 1280 | 780 | 0 | 19220 | 18720 |
| Before shock | 3 | Healthy | 2694 | 2546 | 2544 | 4000 | 562 | 240 | 2 | 2304 | 1982 |
| Before shock | 4 | Healthy | 19998 | 19998 | 19998 | 2000 | 360 | 120 | 0 | 19878 | 19638 |
| Final | 1 | Resolved | -689 | -689 | -689 | 0 | 0 | 0 | 0 | -689 | 0 |
| Final | 2 | Healthy | 22400 | 19988 | 22400 | 9600 | 960 | 576 | 0 | 21824 | 19040 |
| Final | 3 | Healthy | 1944 | 2441 | 1839 | 3800 | 558 | 228 | 2 | 1611 | 1281 |
| Final | 4 | Healthy | 20499 | 19989 | 20499 | 10200 | 1196 | 612 | 0 | 19887 | 18793 |

### Liquidation attempts

| Request | Financial rev. | Valuation mark | Filled lots | Execution price | Trading fee | Liquidation fee | Outcome |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 35 | 37 | 800 | 3 | 790 | 3 | 24 | Filled |
| 36 | — | 800 | 0 | — | 0 | 0 | no executable liquidation liquidity |
| 38 | 39 | 800 | 7 | 760 | 6 | 54 | Filled |

### Posted movements involving account 1

| Financial rev. | Operation | Asset | Debit | Credit | Amount |
| --- | --- | --- | --- | --- | --- |
| 8 | Deposit | 0 | External | Trader 1 | 1600 |
| 21 | Fill | 0 | Trader 1 | Fees | 5 |
| 23 | Fill | 0 | Trader 1 | Fees | 5 |
| 31 | SettleFunding | 0 | Trader 1 | Funding | 10 |
| 37 | Fill | 0 | Trader 1 | Clearing | 630 |
| 37 | Fill | 0 | Trader 1 | Fees | 3 |
| 37 | Fill | 0 | Trader 1 | Insurance | 24 |
| 39 | Fill | 0 | Trader 1 | Clearing | 1680 |
| 39 | Fill | 0 | Trader 1 | Fees | 6 |
| 39 | Fill | 0 | Trader 1 | Insurance | 54 |
| 41 | Resolve | 0 | Insurance | Trader 1 | 128 |

The final insurance balance is 0 and the system records 689 in uncovered losses.

### Rejected requests

| Request | Operation | Reason |
| --- | --- | --- |
| 26 | Limit | Margin |
| 27 | Withdraw | Margin |
| 36 | Liquidate | no executable liquidation liquidity |

## higher_initial

### Markets after stress

| Market | State | Policy v. | Index | Mark | Age (ticks) | Open interest | Funding index |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | Active | 1 | 800 | 800 | 0 | 7 | 1 |
| 2 | Active | 1 | 550 | 550 | 0 | 4 | 0 |

### Account risk

| Stage | Account | Status | Marked equity | Adjusted collateral | Risk equity | Gross | IM | MM | Reserved | MM headroom | Withdrawable |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Before shock | 1 | Healthy | 1590 | 1590 | 1590 | 5000 | 1100 | 300 | 0 | 1290 | 490 |
| Before shock | 2 | Healthy | 20000 | 19993 | 20000 | 7000 | 2725 | 420 | 1185 | 19580 | 17275 |
| Before shock | 3 | Healthy | 2694 | 2546 | 2544 | 4000 | 802 | 240 | 2 | 2304 | 1742 |
| Before shock | 4 | Healthy | 19998 | 19998 | 19998 | 2000 | 360 | 120 | 0 | 19878 | 19638 |
| Final | 1 | Healthy | 590 | 1590 | 590 | 4000 | 880 | 240 | 0 | 350 | 0 |
| Final | 2 | Healthy | 21400 | 19993 | 21400 | 5600 | 2117 | 336 | 885 | 21064 | 17883 |
| Final | 3 | Healthy | 1944 | 2441 | 1839 | 3800 | 750 | 228 | 2 | 1611 | 1089 |
| Final | 4 | Healthy | 20198 | 19998 | 20198 | 2200 | 2166 | 132 | 1770 | 20066 | 17832 |

### Liquidation attempts

| Request | Financial rev. | Valuation mark | Filled lots | Execution price | Trading fee | Liquidation fee | Outcome |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 35 | — | 800 | 0 | — | 0 | 0 | ineligible liquidation quantity or account |
| 36 | — | 800 | 0 | — | 0 | 0 | ineligible liquidation quantity or account |
| 38 | — | 800 | 0 | — | 0 | 0 | ineligible liquidation quantity or account |

### Posted movements involving account 1

| Financial rev. | Operation | Asset | Debit | Credit | Amount |
| --- | --- | --- | --- | --- | --- |
| 8 | Deposit | 0 | External | Trader 1 | 1600 |
| 21 | Fill | 0 | Trader 1 | Fees | 5 |
| 29 | SettleFunding | 0 | Trader 1 | Funding | 5 |

The final insurance balance is 50 and the system records 0 in uncovered losses.

### Rejected requests

| Request | Operation | Reason |
| --- | --- | --- |
| 21 | Limit | Margin |
| 26 | Limit | Margin |
| 27 | Withdraw | Margin |
| 33 | StartLiquidation | Ineligible |
| 35 | Liquidate | ineligible liquidation quantity or account |
| 36 | Liquidate | ineligible liquidation quantity or account |
| 38 | Liquidate | ineligible liquidation quantity or account |
| 39 | FinishLiquidation | Ineligible |
| 40 | Resolve | Ineligible |

### Reproduce

```sh
python platform/examples/stress.py /path/to/perp-platform /tmp/perp-stress
python platform/report.py /tmp/perp-stress
```
