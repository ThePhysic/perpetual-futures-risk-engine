"""Replay the same synthetic book, financing and price path under two IM schedules."""
import argparse
import json
from pathlib import Path
import subprocess


def tape(initial_bps):
    rows = []
    at = 0

    def emit(tag, payload):
        rows.append({"id": len(rows) + 1, "at": at, "action": {tag: payload}})

    def state(op, **fields):
        emit("State", {op: fields})

    def order(account, market, quantity, price, *, tag="Limit", reduce_only=False):
        emit(tag, dict(market=market, account=account, order=len(rows) + 100,
                       qty=quantity, limit=price, reduce_only=reduce_only))

    def price(market, value, sequence):
        state("Price", market=market, observation=dict(mark=value, index=value,
              observed=at, sequence=sequence))

    for market, mark in [(1, 1000), (2, 500)]:
        base = initial_bps if market == 1 else 1800
        tiers = [dict(upper=10000, initial_bps=base, maintenance_bps=600),
                 dict(upper=2**63 - 1, initial_bps=base + 400, maintenance_bps=900)]
        policy = dict(version=1, multiplier=1, tick=1, lot=1, max_order=1000,
                      max_position=2000, max_open_interest=10000, max_age=100,
                      max_basis_bps=200, max_funding_bps=100, funding_interval=10,
                      fee_bps=10, liquidation_fee_bps=100, tiers=tiers)
        state("Configure", market=market, policy=policy)
        state("Lifecycle", market=market, state="Active")
        price(market, mark, 1)
    for account, cash in [(1, 1600), (2, 20000), (3, 2200), (4, 20000)]:
        mode = {"Isolated": {"market": 1}} if account == 1 else "Cross"
        state("Open", account=account, mode=mode)
        state("Deposit", account=account, asset=0, amount=cash)
    state("Collateral", asset=9, version=1, scale=1, weight_bps=7000, max_age=100)
    state("CollateralPrice", asset=9, price=100, observed=at, sequence=1)
    state("Deposit", account=3, asset=9, amount=5)
    state("FundInsurance", amount=50)
    order(2, 1, -12, 1000)
    order(1, 1, 5, 1000)
    order(1, 1, 5, 1000)
    order(3, 1, 2, 1000)
    order(4, 2, 4, 500)
    order(3, 2, -4, 500)
    order(3, 2, 2, 475)
    order(1, 1, 100, 1000)
    state("Withdraw", account=1, asset=0, amount=1500)
    at = 10
    state("Funding", market=1, interval=1, rate_bps=10)
    state("SettleFunding", account=1, market=1)
    before_shock = len(rows)
    at = 11
    price(1, 800, 2)
    price(2, 550, 2)
    state("CollateralPrice", asset=9, price=70, observed=at, sequence=2)
    state("StartLiquidation", account=1)
    order(4, 1, 3, 790)
    order(1, 1, -10, 730, tag="Liquidate")
    order(1, 1, -7, 730, tag="Liquidate")  # depleted bid book
    order(4, 1, 7, 760)
    order(1, 1, -7, 730, tag="Liquidate")
    state("FinishLiquidation", account=1)
    state("Resolve", account=1)
    return rows, before_shock


def run(exe, directory, name, initial_bps):
    directory.mkdir(parents=True, exist_ok=False)
    db = directory / "venue.sqlite"
    rows, cut = tape(initial_bps)
    def cli(*args, stdin=None):
        return subprocess.run([exe, *args], input=stdin, text=True, check=True,
                              stdout=subprocess.PIPE).stdout
    def submit(batch):
        return [json.loads(line) for line in cli("run", db, stdin="".join(
            json.dumps(r) + "\n" for r in batch)).splitlines()]
    receipts = submit(rows[:cut])
    initial = json.loads(cli("inspect", db))
    # A consistent copy before the shock permits a reader to reproduce the tail independently.
    checkpoint = directory / "before-shock.sqlite"
    cli("snapshot", db, checkpoint)
    receipts.extend(submit(rows[cut:]))
    final = json.loads(cli("inspect", db))
    tail = "".join(json.dumps(r) + "\n" for r in rows[cut:])
    cli("run", checkpoint, stdin=tail)
    assert final == json.loads(cli("inspect", checkpoint))
    assert submit(rows) == receipts
    cli("verify", db)
    ledger = [json.loads(line) for line in cli("ledger", db).splitlines()]
    partials = [r for r, req in zip(receipts, rows) if "Liquidate" in req["action"]]
    fills = [f for r in partials for f in r["fills"]]
    health = initial["health"]["1"]["Ok"]
    summary = dict(policy=name, initial_bps=initial_bps, entry_lots=initial["accounts"]["1"]
                   ["positions"]["1"]["qty"], entry_margin=health["initial"],
                   funded_equity=health["marked_equity"], maintenance=health["maintenance"],
                   fills=fills, slippage_cost=sum((800-f["price"])*f["quantity"] for f in fills),
                   final_health=final["health"]["1"], status=final["accounts"]["1"]["status"],
                   fund_remaining=final["insurance"], uncovered=final["uncovered"],
                   rejections=[{"id":r["id"], "reason":r["reason"]} for r in receipts if not r["accepted"]])
    for file, data in [("input",rows), ("receipts",receipts), ("ledger",ledger),
                       ("before", initial), ("final",final), ("summary",summary)]:
        (directory / (file + ".json")).write_text(json.dumps(data, indent=2) + "\n")
    return summary


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    results = [run(args.binary.resolve(), args.output / name, name, bps)
               for name, bps in [("baseline",1000),("higher_initial",2200)]]
    assert results[0]["uncovered"] > 0 and results[1]["uncovered"] == 0
    print(json.dumps(results, indent=2))
