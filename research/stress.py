"""Research experiments in USD. Deterministic integer settlement is tested separately."""
from collections import defaultdict
from dataclasses import dataclass, field
from datetime import time, timedelta
from math import ceil, floor
from statistics import correlation

from calibrate import BPS, END, utc

STATIC = {"BTC": (1000, 500), "EUR": (200, 100), "CHF": (200, 100)}


def margin(profile, usd, level, policy):
    if policy == "flat":
        return usd * STATIC[profile["asset"]][level == "maintenance"] / BPS
    lo, hi = profile["policy"]["tiers"]
    cut = lo["upper"] / profile["quote_atoms_per_usd"]
    key = f"{level}_bps"
    return (min(usd, cut) * lo[key] + max(usd - cut, 0) * hi[key]) / BPS


def heldout(rows, profile, policy):
    """Independent episodes. Open at IM, test next mark; delayed full exit at second mark."""
    cost_bp = profile["research"]["half_spread_bps"]
    fee_bp = profile["policy"]["liquidation_fee_bps"] + profile["policy"]["fee_bps"]
    effective = utc(profile["effective_utc"])
    # These experiments have date-only entry marks. Start at the first whole
    # UTC observation day covered by the policy, including a midnight effective date.
    first_entry = (effective.date() + timedelta(days=effective.time() != time.min)).isoformat()
    metrics = defaultdict(float, episodes=0, breaches=0, insolvencies=0, im_exceedances=0)
    worst = None
    for a, b, c in zip(rows, rows[1:], rows[2:]):
        if a.date < first_entry or c.date > END:
            continue
        for fraction in (.25, .9):
            lots = max(1, floor(fraction * profile["policy"]["max_position"]))
            qty = lots * profile["units_per_lot"]
            gross = qty * a.price
            initial = margin(profile, gross, "initial", policy)
            for side in (-1, 1):
                pnl = side * qty * (b.price - a.price)
                metrics["episodes"] += 1
                metrics["gross_entry_usd"] += gross
                metrics["required_collateral_usd"] += initial
                metrics["im_exceedances"] += -pnl > initial
                if initial + pnl >= margin(profile, qty * b.price, "maintenance", policy):
                    continue
                metrics["breaches"] += 1
                # The same tiered execution cost applies under both margin policies.
                value = qty * c.price
                cut = profile["policy"]["tiers"][0]["upper"] / profile["quote_atoms_per_usd"]
                crossing = (value * cost_bp + max(0, value - cut) * profile["research"]["assumed_extra_impact_bps"]) / BPS
                fill_value = value - side * crossing
                execution_cost = crossing + fill_value * fee_bp / BPS
                ending = initial + side * qty * (c.price - a.price) - execution_cost
                deficit = max(0, -ending)
                metrics["liquidated_usd"] += value
                metrics["execution_cost_usd"] += execution_cost
                metrics["insolvencies"] += ending < 0
                metrics["deficit_usd"] += deficit
                coverage = min(deficit, 250)
                metrics["insurance_usd"] += coverage
                metrics["uncovered_usd"] += deficit - coverage
                if worst is None or ending / gross < worst["ending_equity_fraction"]:
                    worst = {"entry": a.date, "trigger": b.date, "exit": c.date,
                             "direction": "long" if side == 1 else "short", "lots": lots,
                             "equity_usd": ending, "ending_equity_fraction": ending / gross}
    if not metrics["episodes"]:
        raise ValueError("empty holdout")
    for field_name in ("liquidated_usd", "execution_cost_usd", "deficit_usd", "insurance_usd", "uncovered_usd"):
        metrics.setdefault(field_name, 0.)
    return {**metrics, "collateral_per_100_gross": 100 * metrics["required_collateral_usd"] / metrics["gross_entry_usd"],
            "worst_liquidation_episode": worst}


def portfolio_history(panel):
    """Joint two-FX-leg stress; reset equal absolute USD exposure at each beginning mark."""
    eur = {r.date: r.price for r in panel["EUR"]}
    chf = {r.date: r.price for r in panel["CHF"]}
    dates = sorted(eur.keys() & chf.keys())
    intervals = [(d, eur[d]/eur[p]-1, chf[d]/chf[p]-1) for p, d in zip(dates, dates[1:])]
    windows = {"holdout": ("2022-01-01", END), "2022 UK fiscal episode": ("2022-09-20", "2022-10-14"),
               "2020 pandemic dislocation (training context)": ("2020-03-01", "2020-04-30")}
    result = {}
    for name, (lo, hi) in windows.items():
        sub = [row for row in intervals if lo <= row[0] <= hi]
        result[name] = {"intervals": len(sub), "correlation": correlation([r[1] for r in sub], [r[2] for r in sub])}
        for label, sign in (("long_long", 1), ("long_short", -1)):
            ret, day = min(((e + sign * c) / 2, d) for d, e, c in sub)
            result[name][label] = {"worst_loss_per_100_gross": -100 * ret, "date": day}
    return result


# Ratios to initial marks; BTC, EUR, CHF. Prices, volume and collateral shocks are designed.
SHOCKS = {
    # (BTC, EUR, CHF) mark ratios, collateral mark, available fraction, funding in bp on signed notional.
    "gap": [((.88, .96, .98), .90, .10, 8), ((.62, .92, 1.09), .74, .35, -5),
            ((.58, .90, 1.12), .70, 1.00, 0)],
    "rebound": [((.94, .985, 1.005), .98, .50, 8), ((.97, .995, 1.002), .99, .60, 0),
                ((.99, 1., 1.), 1., 1.00, -5)],
}


@dataclass
class Book:
    lots: dict[str, int]
    cash: float
    collateral: float
    execution_cost: float = 0.
    liquidated: float = 0.
    decisions: list = field(default_factory=list)

    def equity(self, prices, collateral_mark, profiles, haircut):
        pnl = sum(q * (prices[k] - 1) * profiles[k]["research"]["last_price"] * profiles[k]["units_per_lot"]
                  for k, q in self.lots.items())
        return self.cash + self.collateral * collateral_mark * (1 - haircut) + pnl

    def required(self, prices, profiles, level, policy):
        return sum(margin(profiles[k], abs(q) * prices[k] * profiles[k]["research"]["last_price"] *
                          profiles[k]["units_per_lot"], level, policy) for k, q in self.lots.items())


def synthetic(profiles, policy, mode, exit_policy, scenario, haircut=.15):
    initial_lots = {k: max(1, floor(p["policy"]["max_position"] / 3)) * (-1 if k == "CHF" else 1)
                    for k, p in profiles.items()}
    groups = [initial_lots] if mode == "cross" else [{k: q} for k, q in initial_lots.items()]
    flat = dict.fromkeys(profiles, 1.)
    books = []
    for group in groups:
        b = Book(dict(group), 0., 0.)
        required = b.required(flat, profiles, "initial", policy)
        b.cash, b.collateral = .6 * required, .4 * required / (1 - haircut)
        books.append(b)
    total_required = sum(b.required(flat, profiles, "initial", policy) for b in books)
    for step, (ratios, collateral_mark, capacity, funding_bp) in enumerate(SHOCKS[scenario], 1):
        prices = dict(zip(("BTC", "EUR", "CHF"), ratios, strict=True))
        for b in books:
            b.cash -= sum(q * prices[k] * profiles[k]["research"]["last_price"] * profiles[k]["units_per_lot"]
                          for k, q in b.lots.items()) * funding_bp / BPS
            def headroom():
                return (b.equity(prices, collateral_mark, profiles, haircut) -
                        b.required(prices, profiles, "maintenance", policy))

            before = headroom()
            if before >= 0 or not any(b.lots.values()):
                continue
            # Largest current absolute margin contribution first; price, fees, and quantity are explicit.
            def contribution(k):
                lot_value = prices[k] * profiles[k]["research"]["last_price"] * profiles[k]["units_per_lot"]
                return margin(profiles[k], abs(b.lots[k]) * lot_value, "maintenance", policy)

            fills = []
            for k in sorted(b.lots, key=contribution, reverse=True):
                q = b.lots[k]
                if not q:
                    continue
                profile = profiles[k]
                unit = profile["research"]["last_price"] * profile["units_per_lot"]
                mark = unit * prices[k]
                side = 1 if q > 0 else -1
                # Severe assumed executable half-spread during liquidity contraction, separate from historical data.
                spread = (profile["research"]["half_spread_bps"] + (120 if k == "BTC" else 35)) / BPS
                execution = mark * (1 - side * spread)
                fee_each = execution * (profile["policy"]["liquidation_fee_bps"] + profile["policy"]["fee_bps"]) / BPS
                max_fill = min(abs(q), max(1, floor(abs(initial_lots[k]) * capacity)))

                def margin_gain(n):
                    return (contribution(k) - margin(profile, (abs(q) - n) * mark, "maintenance", policy)
                            - n * (mark * spread + fee_each))

                n = max_fill
                if exit_policy == "partial":
                    deficit = -headroom()
                    # For these positive, progressive tiers and sampled costs, benefit is monotone.
                    if margin_gain(max_fill) >= deficit:
                        lo, hi = 1, max_fill
                        while lo < hi:
                            mid = (lo + hi) // 2
                            if margin_gain(mid) >= deficit:
                                hi = mid
                            else:
                                lo = mid + 1
                        n = lo
                b.cash += side * n * (execution - unit) - n * fee_each
                b.lots[k] -= side * n
                b.execution_cost += n * (mark * spread + fee_each)
                b.liquidated += n * mark
                fills.append({"asset": k, "lots": n, "unit_mark": mark, "unit_fill": execution, "fee": n * fee_each})
                if exit_policy == "partial" and headroom() >= 0:
                    break
            b.decisions.append({"step": step, "before_headroom": before, "after_headroom": headroom(), "fills": fills})
    # At the final mark, only flat portfolios can settle a bankruptcy. Collateral redeemed at its final mark.
    outcomes = []
    for b in books:
        equity = b.equity(prices, collateral_mark, profiles, 0)
        deficit = max(-equity, 0) if not any(b.lots.values()) else 0
        outcomes.append({"marked_equity": equity, "settled_deficit": deficit, "remaining_lots": b.lots,
                         "maintenance_headroom": headroom_for_book(b, prices, collateral_mark, profiles, haircut, policy),
                         "liquidations": b.decisions})
    total_deficit = sum(row["settled_deficit"] for row in outcomes)
    insurance = min(250, total_deficit)
    return {"scenario": scenario, "policy": policy, "mode": mode, "liquidation": exit_policy,
            "collateral_haircut": haircut, "initial_requirement_usd": total_required,
            "initial_lots": initial_lots, "liquidated_usd": sum(b.liquidated for b in books),
            "cost_usd": sum(b.execution_cost for b in books), "insurance_used": insurance,
            "uncovered_loss": total_deficit - insurance, "books": outcomes}


def headroom_for_book(book, prices, collateral_mark, profiles, haircut, policy):
    return (book.equity(prices, collateral_mark, profiles, haircut) -
            book.required(prices, profiles, "maintenance", policy))
