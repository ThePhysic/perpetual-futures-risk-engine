"""Compare two identical C++-matched portfolios with shared or isolated cash."""

import argparse
import json
from pathlib import Path
import subprocess
import tempfile


def experiment(binary, directory, isolated):
    db = directory / "venue.sqlite"
    directory.mkdir()
    ids = [1, 2] if isolated else [1]
    second = ids[-1]
    seq = 0
    now = 0

    def cli(*args, data=None):
        return subprocess.run([binary, *args], input=data, text=True, check=True,
                              stdout=subprocess.PIPE).stdout

    def request(action):
        nonlocal seq
        seq += 1
        return {"id": seq, "at": now, "action": action}

    def send(action, accept=True):
        result = json.loads(cli("run", db, data=json.dumps(request(action)) + "\n"))
        if result["accepted"] != accept:
            raise ValueError(f"unexpected receipt for {action}: {result}")
        return result

    def state(op, **fields):
        return send({"State": {op: fields}})

    def order(account, market, qty, price, action="Limit"):
        return send({action: {"market": market, "account": account, "qty": qty,
                             "limit": price, "order": seq + 1, "reduce_only": action == "Liquidate"}})

    def price(market, mark, number):
        state("Price", market=market, observation={"mark": mark, "index": mark,
              "observed": now, "sequence": number})

    def view():
        full = json.loads(cli("inspect", db))
        owners = {}
        for account in ids:
            a = full["accounts"][str(account)]
            h = full["health"][str(account)]["Ok"]
            owners[account] = {"status": a["status"], "lots": {k: p["qty"] for k, p in a["positions"].items()},
                               **{k: h[k] for k in ("collateral", "marked_equity", "initial", "maintenance",
                                                    "maintenance_headroom", "withdrawable_cash")}}
        return {"accounts": owners, "insurance": full["insurance"], "uncovered": full["uncovered"]}

    policy = dict(version=1, multiplier=1, tick=1, lot=1, max_order=100, max_position=100,
                  max_open_interest=1000, max_age=60, max_basis_bps=100, max_funding_bps=10,
                  funding_interval=30, fee_bps=10, liquidation_fee_bps=100,
                  tiers=[dict(upper=2**63 - 1, initial_bps=1000, maintenance_bps=500)])
    for market in (1, 2):
        state("Configure", market=market, policy=policy)
        state("Lifecycle", market=market, state="Active")
        price(market, 1000, 1)
    for account in ids:
        mode = {"Isolated": {"market": account}} if isolated else "Cross"
        state("Open", account=account, mode=mode)
        state("Deposit", account=account, asset=0, amount=800 if isolated else 1600)
    state("Open", account=99, mode="Cross")
    state("Deposit", account=99, asset=0, amount=20000)
    state("FundInsurance", amount=50)
    entries = []
    for market, account in [(1, 1), (2, second)]:
        order(99, market, -5, 1000)
        receipt = order(account, market, 5, 1000)
        entries.extend({"market": market, "qty": f["quantity"], "price": f["price"]} for f in receipt["fills"])
    entry = view()
    now = 1
    price(1, 800, 2)
    shocked = view()
    preview_file = directory / "withdrawal.json"
    preview_file.write_text(json.dumps(request({"State": {"Withdraw": {"account": second, "asset": 0, "amount": 100}}})))
    preview = json.loads(cli("preview", db, preview_file))["receipt"]
    if view() != shocked:
        raise ValueError("withdrawal preview changed committed state")
    order(99, 1, 5, 790)
    eligibility = send({"State": {"StartLiquidation": {"account": 1}}}, accept=isolated)
    exit_fills = []
    if eligibility["accepted"]:
        exit_fills = order(1, 1, -5, 790, "Liquidate")["fills"]
        state("FinishLiquidation", account=1)
        state("Resolve", account=1)
    final = view()
    cli("verify", db)
    return {"mode": "isolated" if isolated else "cross", "entry_fills": entries, "entry": entry,
            "shocked": shocked, "withdraw_preview": {"accepted": preview["accepted"], "reason": preview["reason"]},
            "liquidation_receipt": eligibility, "exit_fills": exit_fills, "final": final}


def report(rows):
    lines = ["# Same-portfolio margin comparison", "",
             "Two independent venue journals match five long lots in each of two markets at 1,000 quote atoms. "
             "Both start with 1,600 cash atoms, 10% initial margin, 5% maintenance and a 10 bp trading fee. "
             "The cross account pools the deposit. The isolated variant allocates 800 to each market. "
             "Market 1 falls to 800 while market 2 holds at 1,000. Both have access to a five-lot bid at 790, "
             "a 100 bp liquidation fee and a 50-atom insurance seed.", "",
             "| Mode | Stage | Account | M1 / M2 lots | Marked equity | Initial | Maintenance | MM headroom | "
             "Withdrawable cash | Status |", "|---|---|---:|---:|---:|---:|---:|---:|---:|---|"]
    for row in rows:
        for stage in ("entry", "shocked", "final"):
            for account, a in row[stage]["accounts"].items():
                lots = a["lots"]
                lines.append(f"| {row['mode']} | {stage} | {account} | {lots.get('1', 0)} / {lots.get('2', 0)} | "
                             f"{a['marked_equity']} | {a['initial']} | {a['maintenance']} | {a['maintenance_headroom']} "
                             f"| {a['withdrawable_cash']} | {a['status']} |")
    lines.extend(["", "| Mode | 100-atom withdrawal preview on M2 account | M1 liquidation | "
                  "Actual exit | Insurance remaining | Uncovered loss |", "|---|---|---|---|---:|---:|"])
    for r in rows:
        actual = ", ".join(f"{f['quantity']} @ {f['price']}" for f in r["exit_fills"]) or "No fill"
        decision = r["liquidation_receipt"]
        lines.append(f"| {r['mode']} | {r['withdraw_preview']['reason']} | {decision['reason']} | "
                     f"{actual} | {r['final']['insurance']} | {r['final']['uncovered']} |")
    lines.extend(["", "The combined entry initial requirement is identical under this additive margin schedule. "
                  "With shared cash, collateral backing market 2 absorbs the first market’s loss. The cross book "
                  "can maintain both positions, but the same loss consumes its available withdrawal capacity. "
                  "With isolated cash, the trader can still withdraw from the second market’s allocation. "
                  "The first allocation enters liquidation and retains the uncovered deficit after insurance. "
                  "A negative maintenance headroom identifies a breach before the liquidation command changes its status. "
                  "The withdrawal check uses a read-only preview in both journals.", "",
                  "All amounts are integer quote atoms. Each row comes from the platform’s inspect command. "
                  "Matching receipts verify that position size and entry price agree across runs. "
                  "The local simulator checks each journal’s account evaluations against a full rebuild.", "",
                  "```sh", "python platform/examples/margin_modes.py /path/to/perp-platform", "```"])
    return "\n".join(lines) + "\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--json", action="store_true", help="print machine-readable observations")
    parser.add_argument("--out", type=Path, help="save the comparison to a file")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        results = [experiment(args.binary.resolve(), Path(tmp) / mode, mode == "isolated")
                   for mode in ("cross", "isolated")]
    expected = [{"market": m, "qty": 5, "price": 1000} for m in (1, 2)]
    if any(r["entry_fills"] != expected for r in results):
        raise SystemExit("different entry executions")
    if [r["withdraw_preview"]["accepted"] for r in results] != [False, True]:
        raise SystemExit("unexpected withdrawal decisions")
    output = json.dumps(results, indent=2) + "\n" if args.json else report(results)
    if args.out:
        args.out.write_text(output, encoding="utf-8", newline="\n")
    else:
        print(output, end="")
