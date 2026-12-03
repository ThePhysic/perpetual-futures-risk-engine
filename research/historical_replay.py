"""Replay observed held-out BTC closes through the C++/Rust venue with a modeled exit book."""
import argparse
import csv
from datetime import date, timedelta
from decimal import Decimal, ROUND_FLOOR
import hashlib
import io
import json
from pathlib import Path
import subprocess
import tempfile

import calibrate
import onboard

ROOT = Path(__file__).resolve().parent
REPORT = ROOT / "results" / "historical-replay.md"
DAYS = ("2022-11-07", "2022-11-08", "2022-11-09")


def replay(binary, directory):
    profile = json.loads((ROOT / "results" / "markets.json").read_text())["BTC"]
    if profile["effective_utc"][:10] >= DAYS[0]:
        raise ValueError("policy was unavailable at entry")
    seed = json.loads(onboard.export({"BTC": profile}, {"BTC": 1}))
    raw = (ROOT / "data" / "btc-daily.csv").read_bytes().replace(b"\r\n", b"\n")
    calibrate.verified(raw, "501b95bd42b44f714e6954d7168a54ec780a44aadf549cf96e54fa91111f1c06")
    prices = {r["date"]: Decimal(r["close_usd"]) for r in csv.DictReader(io.StringIO(raw.decode("ascii")))}
    scale = Decimal(profile["quote_atoms_per_usd"]) * Decimal(str(profile["units_per_lot"]))
    scaled = [prices[d] * scale for d in DAYS]
    if any(value != int(value) for value in scaled):
        raise ValueError("close cannot be represented exactly in this contract's price ticks")
    marks = list(map(int, scaled))
    at = 0
    tape = [seed]
    receipts = []
    db = directory / "venue.sqlite"

    def cli(verb, path, data=None):
        return subprocess.run([binary, verb, path], text=True, input=data, stdout=subprocess.PIPE, check=True).stdout

    def submit(row):
        receipt = json.loads(cli("run", db, json.dumps(row) + "\n"))
        receipts.append(receipt)
        return receipt

    def emit(tag, payload, reject=None):
        row = {"id": len(tape) + 1, "at": at, "action": {tag: payload}}
        tape.append(row)
        receipt = submit(row)
        if receipt["accepted"] != (reject is None) or (reject and reject.lower() not in receipt["reason"].lower()):
            raise ValueError(f"unexpected admission: {row} {receipt}")
        return receipt

    def state(cmd, **fields):
        return emit("State", {cmd: fields})

    def price(i):
        state("Price", market=1, observation={"mark": marks[i], "index": marks[i], "observed": at, "sequence": i+1})

    def order(account, qty, limit, *, liquidate=False, reject=None):
        return emit("Liquidate" if liquidate else "Limit", {"market": 1, "account": account,
                    "order": len(tape)+1, "qty": qty, "limit": limit, "reduce_only": liquidate}, reject)

    def health():
        return json.loads(cli("inspect", db))["health"]["1"]["Ok"]

    if not submit(seed)["accepted"]:
        raise ValueError("listing was rejected")
    state("Lifecycle", market=1, state="Active")
    price(0)
    for account, usd in ((1, 435), (2, 10000)):
        state("Open", account=account, mode="Cross")
        state("Deposit", account=account, asset=0, amount=usd * 1_000_000)
    state("FundInsurance", amount=20_000_000)
    order(2, -100, marks[0])
    entry = order(1, 100, marks[0])
    observations = [health()]
    # This request would have raised exposure with stale prices even though it is small.
    at = profile["policy"]["max_age"] + 1
    stale = order(1, 1, marks[0], reject="stale")
    at = 86400
    price(1)
    observations.append(health())
    state("StartLiquidation", account=1)
    # A valid close-out request has no executable bid in this assumed first book.
    empty = order(1, -100, int(marks[1] * 99 // 100), liquidate=True, reject="liquidity")
    at = 2 * 86400
    price(2)
    observations.append(health())
    bid = int((Decimal(marks[2]) * Decimal("0.997")).to_integral_value(rounding=ROUND_FLOOR))
    order(2, 100, bid)
    close = order(1, -100, bid, liquidate=True)
    state("FinishLiquidation", account=1)
    state("Resolve", account=1)
    final = json.loads(cli("inspect", db))
    ledger = [json.loads(line) for line in cli("ledger", db).splitlines()]
    # A fresh journal from the identical ordered inputs must reproduce every receipt and posting.
    reference_db = directory / "replay.sqlite"
    history = "".join(json.dumps(row) + "\n" for row in tape)
    replayed = [json.loads(x) for x in cli("run", reference_db, history).splitlines()]
    rebuilt = [json.loads(x) for x in cli("ledger", reference_db).splitlines()]
    if (receipts != replayed or ledger != rebuilt or json.loads(cli("inspect", reference_db)) != final
            or [(f["quantity"], f["price"]) for f in entry["fills"]] != [(100, marks[0])]
            or [(f["quantity"], f["price"]) for f in close["fills"]] != [(100, bid)]):
        raise ValueError("financial replay or C++ execution divergence")
    for path in (db, reference_db):
        cli("verify", path)
    a = {"Trader": 1}
    coverage = sum(p["amount"] for e in ledger for p in e["postings"] if p["debit"] == "Insurance" and p["credit"] == a)
    trading_fee = sum(p["amount"] for e in ledger for p in e["postings"] if p["debit"] == a and p["credit"] == "Fees")
    liq_fee = sum(p["amount"] for e in ledger for p in e["postings"] if p["debit"] == a and p["credit"] == "Insurance")
    digest = hashlib.sha256(json.dumps(ledger, separators=(",", ":"), sort_keys=True).encode()).hexdigest()
    lines = ["# BTC historical drawdown through the matching engine", "",
             "A simulated trader deposits $435 and buys 100 lots (0.1 BTC) from a funded counterparty. "
             "The venue enforces the frozen January 2022 BTC schedule and its 15-second maximum oracle age. "
             "All three reference closes fall in the held-out sample. A single controlled publisher sets index "
             "and mark to the Maketo USD close at an assumed receipt time of the following midnight UTC. "
             "No observations arrive between daily closes. All orders that execute use a fresh mark.", "",
             "| Price date | Assumed receipt (UTC) | USD per BTC | Marked equity USD | IM USD | MM USD | MM headroom USD |",
             "|---|---|---:|---:|---:|---:|---:|"]
    for d, h in zip(DAYS, observations, strict=True):
        next_day = date.fromisoformat(d) + timedelta(days=1)
        vals = " | ".join(f"{h[k]/1e6:,.6f}" for k in ("marked_equity", "initial", "maintenance", "maintenance_headroom"))
        lines.append(f"| {d} | {next_day} 00:00 | {prices[d]:,.3f} | {vals} |")
    lines.extend(["", f"At 16 seconds the venue rejected an additional one-lot order with "
                  f"`{stale['reason']}`. At the November 8 close the account breached maintenance. "
                  f"The first close-out attempt returned `{empty['reason']}`. The assumed exit book "
                  f"at the next close offered 100 lots at USD {Decimal(bid)/scale:,.3f} per BTC, a 30 bp "
                  "discount rounded down to the engine tick. C++ matched the entire sale. Both the "
                  "entry liquidity and this delayed exit are constructed. The observed spot prices supply "
                  "no perpetual funding, basis or executable depth. Modeled funding is zero throughout.", "",
                  f"The ledger charged USD {trading_fee/1e6:.6f} in trading fees and "
                  f"USD {liq_fee/1e6:.6f} in liquidation fees to the trader. Insurance paid "
                  f"USD {coverage/1e6:.6f}, including its seed and the liquidation fee. The final uncovered "
                  f"loss is USD {final['uncovered']/1e6:.6f}.", "",
                  f"Two independent journals agreed on all {len(receipts)} request receipts, "
                  f"{len(ledger)} financial events, account state and risk results. Canonically sorted "
                  f"financial-event JSON has SHA-256 `{digest}`.", "",
                  "[Data rights and calibration](../README.md) · [Frozen market configurations](markets.json)", "",
                  "```sh", "python research/historical_replay.py /path/to/perp-platform --check", "```", ""])
    return "\n".join(lines)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--check", action="store_true", help="compare replay results with the committed evidence")
    parser.add_argument("--out", type=Path, help="write Markdown output")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        evidence = replay(args.binary.resolve(), Path(tmp))
    if args.check and REPORT.read_text(encoding="utf-8") != evidence:
        raise SystemExit("historical replay differs from the recorded report")
    if args.out:
        args.out.write_text(evidence, encoding="utf-8", newline="\n")
    elif not args.check:
        print(evidence, end="")
