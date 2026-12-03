"""Regenerate the complete frozen calibration, policy comparisons and onboarding report."""

import argparse
import json
from pathlib import Path

import calibrate
import onboard
import stress

HERE = Path(__file__).resolve().parent


def digestible(x):
    if isinstance(x, float):
        return round(x, 10)
    if isinstance(x, dict):
        return {k: digestible(v) for k, v in x.items()}
    if isinstance(x, list):
        return [digestible(v) for v in x]
    return x


def artifacts():
    panel = calibrate.marks()
    book = calibrate.liquidity()
    profiles = {k: calibrate.calibrate(k, rows, book) for k, rows in panel.items()}
    tests = {k: {policy: stress.heldout(panel[k], p, policy) for policy in ("flat", "calibrated")}
             for k, p in profiles.items()}
    cases = [stress.synthetic(profiles, policy, mode, liquidation, shock)
             for shock in stress.SHOCKS for policy in ("flat", "calibrated") for mode in ("cross", "isolated")
             for liquidation in ("partial", "full")]
    return digestible(profiles), digestible({"cutoff": calibrate.ORIGIN, "test_end": calibrate.END,
        "dataset_version": "perp-risk-research-v1", "training_btc_liquidity": book,
        "heldout": tests, "joint_fx": stress.portfolio_history(panel), "synthetic": cases})


def report(profiles, study):
    lines = ["# Market listing and policy evaluation", "",
        f"Candidates effective at {calibrate.ORIGIN} use earlier published inputs. "
        f"The held-out evaluation ends on {calibrate.END}.", "", "## Candidate markets", "",
        "| Market | Training marks through | Return intervals | One-mark volatility | Two-mark ES, long / short | "
        "First band USD | IM / MM (bp) | Second band IM / MM (bp) | Max lots |",
        "|---|---|---:|---:|---:|---:|---:|---:|---:|"]
    for k, p in profiles.items():
        d, cfg = p["research"], p["policy"]
        t, h = cfg["tiers"]
        es = d["es99_two_marks"]
        lines.append(f"| {k} | {d['last_mark']} | {d['intervals']:,} | {d['sigma_one_mark']:.2%} | "
                     f"{es['long']:.2%} / {es['short']:.2%} | {t['upper']/1e6:,.0f} | "
                     f"{t['initial_bps']} / {t['maintenance_bps']} | {h['initial_bps']} / {h['maintenance_bps']} | "
                     f"{cfg['max_position']:,} |")
    l = study["training_btc_liquidity"]
    lines.extend(["", "The proposed BTC tier boundary sizes the modeled trade to about one displayed best bid "
        f"({l['median_daily_bid_capacity_btc']:.3f} BTC at the last eligible close). Across "
        f"{l['quote_updates']:,} bid observations on two sampled sessions, the worst daily mean bid-crossing cost "
        f"was {l['worst_daily_mean_crossing_bps']:.2f} bp. In shallow books an average "
        f"{l['shallow_mean_unpriced_fraction']:.1%} of the session-median hypothetical sale exceeded the bid. "
        "A sampled level-one size leaves deeper execution cost uncertain. The second margin band carries an "
        "additional assumed 100 bp BTC impact allowance. FX sizing uses a hypothetical USD 25,000 boundary "
        "and 25 bp impact allowance because H.10 supplies no quotes or depth.", "",
        "All three configurations qualify for a controlled simulated listing in pending state. "
        "External listing is deferred. The BTC panel measures spot closing risk and two dates of best bids, "
        "with no independent derivatives oracle, ask-side execution study or reliable stress-depth floor. "
        "EUR and CHF reference marks span closures, arrive with a modeled publication lag and have no depth "
        "history. A continuously tradeable contract would need executable multi-session depth, timely independent "
        "prices, basis and funding evidence, and explicit closure windows. The proposed simulation oracle "
        "requires a fresh observation within 15 logical seconds and allows at most 100 bp mark/index divergence. "
        "Those limits belong to the controlled test feed.", "",
        "## Historical marks, simulated exits", "",
        "| Market | Policy | Episodes | Collateral per $100 gross | Maintenance breaches | Insolvencies | "
        "Execution cost USD | Insurance USD | Uncovered USD |",
        "|---|---|---:|---:|---:|---:|---:|---:|---:|"])
    for k, policies in study["heldout"].items():
        for policy, row in policies.items():
            lines.append(f"| {k} | {policy} | {row['episodes']:,} | {row['collateral_per_100_gross']:.2f} | "
                         f"{row['breaches']} | {row['insolvencies']} | {row['execution_cost_usd']:,.2f} | "
                         f"{row['insurance_usd']:,.2f} | {row['uncovered_usd']:,.2f} |")
    candidate = study["heldout"]["BTC"]["calibrated"]
    baseline = study["heldout"]["BTC"]["flat"]
    worst = candidate["worst_liquidation_episode"]
    lines.extend(["", f"BTC required {candidate['collateral_per_100_gross']:.2f} USD per 100 gross under the "
        f"candidate. A narrower entry-to-maintenance buffer for small positions raised breach counts from "
        f"{baseline['breaches']} to {candidate['breaches']}, while extra collateral reduced uncovered losses "
        f"from {baseline['uncovered_usd']:,.2f} to {candidate['uncovered_usd']:,.2f} USD. "
        f"The worst candidate BTC episode opened on {worst['entry']}, breached on {worst['trigger']} and "
        f"closed on {worst['exit']}. Funding, intraday barriers and price feedback are absent from this comparison. "
        "Episode totals sum independent hypothetical accounts with replenished insurance; counts overlap in time.", "",
        "## Constructed portfolio stress", "",
        "| Shock | Margin | Mode | Exit | Required USD | Mark notional closed USD | Cost USD | "
        "Insurance USD | Uncovered USD |", "|---|---|---|---|---:|---:|---:|---:|---:|"])
    for s in study["synthetic"]:
        lines.append(f"| {s['scenario']} | {s['policy']} | {s['mode']} | {s['liquidation']} | "
                     f"{s['initial_requirement_usd']:,.2f} | {s['liquidated_usd']:,.2f} | {s['cost_usd']:,.2f} | "
                     f"{s['insurance_used']:,.2f} | {s['uncovered_loss']:,.2f} |")
    lines.extend(["", "Each margin mode begins with identical positions and total adjusted collateral for a given "
        "policy. Isolated allocations cannot absorb another market's loss. In the severe gap, available liquidity "
        "is exhausted before partial and full exits can diverge materially. The rebound shows the execution "
        "cost of selling additional lots before prices recover. Per-step quantities, marks, actual modeled fills, "
        "fees, and ending exposure appear in the JSON.", "", "## Joint FX mark shocks", "",
        "| Window | Intervals | EUR/CHF correlation of USD returns | Worst loss per $100 long/long | "
        "Worst loss per $100 long/short |", "|---|---:|---:|---:|---:|"])
    for name, v in study["joint_fx"].items():
        lines.append(f"| {name} | {v['intervals']} | {v['correlation']:.3f} | "
                     f"{v['long_long']['worst_loss_per_100_gross']:.3f} | {v['long_short']['worst_loss_per_100_gross']:.3f} |")
    lines.extend(["", "Both portfolios reset equal absolute USD exposures at each joint mark. In a long/long "
        "book, synchronised moves can compound losses. In a long/short book they can offset each other, "
        "but the worst loss remains positive. These realized shocks inform the scenario report. Operational "
        "initial margin uses the summed, progressive requirements.", "",
        "![Historical collateral and residual losses](policy-comparison.png)", "",
        "[Reproduction, data rights and experiment assumptions](../README.md)"])
    return "\n".join(lines) + "\n"


def chart(study, dest):
    import matplotlib
    matplotlib.use("Agg")
    import matplotlib.pyplot as plt
    fig, axes = plt.subplots(1, 2, figsize=(9, 3.4), layout="constrained")
    for ax, key, title in zip(axes, ("collateral_per_100_gross", "uncovered_usd"),
                              ("Required USD per $100 gross", "Uncovered USD per $1m gross")):
        for i, (policy, color) in enumerate((("flat", "#58667b"), ("calibrated", "#167666"))):
            rows = [study["heldout"][k][policy] for k in ("BTC", "EUR", "CHF")]
            vals = [r[key] if key != "uncovered_usd" else r[key] * 1e6 / r["gross_entry_usd"] for r in rows]
            ax.bar([x + (i-.5)*.36 for x in range(3)], vals, .33, label=policy, color=color)
        ax.set_xticks(range(3), ("BTC", "EUR", "CHF"))
        ax.set_title(title)
        ax.spines[["top","right"]].set_visible(False)
        ax.grid(axis="y", alpha=.2)
    axes[0].legend(frameon=False)
    fig.suptitle("2022–2025 held-out marks · independent funded episodes")
    fig.savefig(dest, dpi=160)
    plt.close(fig)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=HERE / "results")
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--plot", action="store_true")
    parser.add_argument("--p5", type=Path, help="optional separate P5 v1 context, printed to stdout")
    parser.add_argument("--as-of", help="timezone-aware decision boundary for --p5")
    args = parser.parse_args()
    if args.p5:
        if not args.as_of:
            parser.error("--p5 requires --as-of")
        print(json.dumps(calibrate.p5_context(args.p5, args.as_of), indent=2, allow_nan=False))
        return
    profiles, study = artifacts()
    outputs = {"markets.json": json.dumps(profiles, indent=2, allow_nan=False) + "\n",
               "evaluation.json": json.dumps(study, indent=2, allow_nan=False) + "\n",
               "configure.ndjson": onboard.export(profiles), "REPORT.md": report(profiles, study)}
    if not args.check:
        args.out.mkdir(exist_ok=True, parents=True)
    for name, content in outputs.items():
        file = args.out / name
        if args.check:
            if file.read_text(encoding="utf-8") != content:
                raise SystemExit(f"stale artifact: {name}")
        else:
            file.write_text(content, encoding="utf-8", newline="\n")
    if args.plot:
        chart(study, args.out / "policy-comparison.png")


if __name__ == "__main__":
    main()
