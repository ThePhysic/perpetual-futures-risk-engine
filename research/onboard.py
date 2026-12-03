"""Export dated simulation candidates to the venue's Configure request stream."""

import argparse
import json
from pathlib import Path

MAX = 2**63 - 1
MARKETS = {"BTC": 1, "EUR": 2, "CHF": 3}


def validate(candidate):
    if candidate.get("status") != "simulation_only":
        raise ValueError(f"{candidate.get('asset')}: insufficient evidence for a simulator candidate")
    if candidate["controls"]["opening_state"] != "Pending":
        raise ValueError("candidate must enter pending state")
    p = candidate["policy"]
    integers = ("version", "multiplier", "tick", "lot", "max_order", "max_position",
                "max_open_interest", "max_age", "funding_interval")
    if any(type(p[k]) is not int or not 0 < p[k] <= MAX for k in integers):
        raise ValueError("invalid positive policy integer")
    if not p["lot"] <= p["max_order"] <= p["max_position"] <= p["max_open_interest"]:
        raise ValueError("inconsistent size limits")
    for k in ("max_basis_bps", "max_funding_bps", "fee_bps", "liquidation_fee_bps"):
        if type(p[k]) is not int or not 0 <= p[k] <= 10000:
            raise ValueError("invalid rate")
    last, im, mm = 0, 0, 0
    for t in p["tiers"]:
        vals = t["upper"], t["initial_bps"], t["maintenance_bps"]
        upper, initial, maintenance = vals
        if (any(type(x) is not int for x in vals) or not last < upper <= MAX or
                not 0 < maintenance < initial <= 10000 or initial < im or maintenance < mm):
            raise ValueError("invalid progressive margin schedule")
        last, im, mm = vals
    if last != MAX:
        raise ValueError("incomplete final margin band")


def export(markets, mapping=None):
    requests = []
    for asset, market in (MARKETS if mapping is None else mapping).items():
        if type(market) is not int or not 0 < market <= MAX:
            raise ValueError("market ID must be a positive signed 64-bit value")
        candidate = markets[asset]
        validate(candidate)
        if asset != candidate["asset"]:
            raise ValueError("market mapping mismatch")
        requests.append({"id": market, "at": 0, "action": {"State": {"Configure": {
            "market": market, "policy": candidate["policy"]}}}})
    if len({r["id"] for r in requests}) != len(requests):
        raise ValueError("duplicate market identifier")
    return "".join(json.dumps(r, separators=(",", ":")) + "\n" for r in requests)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("markets", type=Path)
    parser.add_argument("--asset", help="export one candidate with --market-id")
    parser.add_argument("--market-id", type=int)
    args = parser.parse_args()
    if bool(args.asset) != (args.market_id is not None):
        parser.error("--asset and --market-id are used together")
    mapping = {args.asset: args.market_id} if args.asset else None
    print(export(json.loads(args.markets.read_text()), mapping), end="")
