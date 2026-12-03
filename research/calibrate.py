"""Estimate candidate linear-perpetual policies from frozen spot observations."""

import csv
import gzip
import hashlib
import io
import json
import math
import statistics
from dataclasses import dataclass
from datetime import date, datetime, timedelta
from fractions import Fraction
from pathlib import Path

DATA = Path(__file__).with_name("data")
ORIGIN = "2022-01-01T00:00:00Z"
END = "2025-12-31"
BPS = 10_000
QUOTE_ATOMS = 1_000_000
MAX_AMOUNT = 2**63 - 1


def verified(data, expected):
    if hashlib.sha256(data).hexdigest() != expected:
        raise ValueError("Historical data checksum mismatch")
    return data


@dataclass(frozen=True)
class Mark:
    date: str
    release: str
    price: float


def marks():
    """One BTC close at UTC midnight; both FX series at the same New York noon mark."""
    btc_csv = (DATA / "btc-daily.csv").read_bytes().replace(b"\r\n", b"\n")
    verified(btc_csv, "501b95bd42b44f714e6954d7168a54ec780a44aadf549cf96e54fa91111f1c06")
    panel = {"BTC": [], "EUR": [], "CHF": []}
    for row in csv.DictReader(io.StringIO(btc_csv.decode("ascii"))):
        release = date.fromisoformat(row["date"]) + timedelta(days=1)
        panel["BTC"].append(Mark(row["date"], f"{release}T00:00:00Z", float(row["close_usd"])))
    raw = gzip.decompress((DATA / "h10-2001-2025.csv.gz").read_bytes())
    manifest = json.loads((DATA / "h10-manifest.json").read_text())
    verified(raw, manifest["canonical_csv_sha256"])
    for row in csv.DictReader(io.StringIO(raw.decode("ascii"))):
        if row["DEXUSEU"] and row["DEXSZUS"]:
            panel["EUR"].append(Mark(row["date"], row["available_at"], float(row["DEXUSEU"])))
            panel["CHF"].append(Mark(row["date"], row["available_at"], 1 / float(row["DEXSZUS"])))
    return panel


def liquidity(cutoff=ORIGIN):
    raw = (DATA / "risk-btcusd-liquidity-v1.json").read_bytes().replace(b"\r\n", b"\n")
    obj = json.loads(verified(raw, "9e8a8d5be104fc5db0311380fb111c062b1ec8f63f224a0ea49b1a32ba411d5f"))
    rows = [dict(zip(obj["columns"], record, strict=True)) for record in obj["rows"]]
    subset = [r for r in rows if r["date"] < cutoff[:10]]
    all_rows = [r for r in subset if r["condition"] == "all"]
    shallow = [r for r in subset if r["condition"] == "shallow"]
    if not all_rows or not shallow:
        raise ValueError("No eligible BTC session profiles")
    return {
        "sessions": [r["date"] for r in all_rows], "quote_updates": sum(r["quotes"] for r in all_rows),
        "median_daily_bid_capacity_btc": statistics.median(r["median_bid_size"] for r in all_rows),
        "worst_daily_mean_crossing_bps": max(r["mean_bid_crossing_bps"] for r in all_rows),
        "shallow_mean_unpriced_fraction": statistics.mean(r["mean_unpriced_fraction"] for r in shallow),
    }


def returns(rows, horizon):
    return [end.price / start.price - 1 for start, end in zip(rows, rows[horizon:])]


def tail(values, mass=.01):
    """Mean worst mass of an empirical distribution, with fractional boundary weight."""
    if not values or not 0 < mass <= 1:
        raise ValueError("empty sample or invalid probability")
    descending = sorted(values, reverse=True)
    total = mass * len(descending)
    count = math.floor(total)
    fraction = total - count
    # Normalize before summing so finite tail means remain representable even
    # when the unnormalized sum would overflow the research float.
    weighted = [value / total for value in descending[:count]]
    if fraction:
        weighted.append((fraction / total) * descending[count])
    return math.fsum(weighted)


def directional_es(rows, horizon):
    observed = returns(rows, horizon)
    return {"long": tail([-r for r in observed]), "short": tail(observed)}


def utc(value):
    instant = datetime.fromisoformat(value.replace("Z", "+00:00"))
    if instant.utcoffset() != timedelta(0):
        raise ValueError("UTC boundary required")
    return instant


def calibrate(asset, rows, book, origin=ORIGIN, assumptions=None):
    boundary = utc(origin)
    prior = None
    sample = []
    for row in rows:
        released = utc(row.release)
        if released >= boundary:
            continue
        mark_day = date.fromisoformat(row.date)
        if (not math.isfinite(row.price) or row.price <= 0 or (prior and mark_day <= prior) or
                released.date() < mark_day):
            raise ValueError("invalid price, mark order or publication time")
        prior = mark_day
        sample.append(row)
    if len(sample) < 501:
        return {"asset": asset, "status": "defer", "reason": "fewer than 500 eligible returns"}
    if boundary.date() - date.fromisoformat(sample[-1].date) > timedelta(days=30):
        return {"asset": asset, "status": "defer", "reason": "latest eligible mark over 30 days old"}
    one = directional_es(sample, 1)
    two = directional_es(sample, 2)
    if max(*one.values(), *two.values()) >= 1:
        return {"asset": asset, "status": "defer", "reason": "stress margin exceeds full notional"}
    # EUR/CHF lack a book. Their sizing and crossing inputs are transparent scenario budgets.
    if assumptions is not None:
        half_spread, tier_usd = assumptions["half_spread_bps"], assumptions["tier_usd"]
        liquidity_source = assumptions["liquidity_source"]
        lot, stale = assumptions["units_per_lot"], assumptions["max_age_seconds"]
        impact = assumptions["extra_impact_bps"]
        if (not all(type(n) is int and n > 0 for n in (half_spread, tier_usd, stale, impact)) or
                type(lot) not in (int, float) or lot <= 0 or (type(lot) is float and not math.isfinite(lot)) or
                not isinstance(liquidity_source, str) or not liquidity_source.strip()):
            raise ValueError("invalid execution assumptions")
    elif asset == "BTC":
        if not book["sessions"] or max(date.fromisoformat(day) for day in book["sessions"]) >= boundary.date():
            raise ValueError("BTC liquidity requires completed sessions before the calibration boundary")
        half_spread = math.ceil(book["worst_daily_mean_crossing_bps"])
        tier_usd = max(1, math.floor(book["median_daily_bid_capacity_btc"] * sample[-1].price))
        liquidity_source = "Bitstamp BTC spot; displayed best bids from two 2021 sessions"
        lot, stale = .001, 15
        impact = 100
    elif asset in ("EUR", "CHF"):
        half_spread, tier_usd = 5, 25000
        liquidity_source = "assumed small simulated FX book; depth and spread unobserved"
        lot, stale = 1., 15
        impact = 25
    else:
        raise ValueError("a new instrument needs explicit execution and session assumptions")
    trading_fee, liquidation_fee, model_buffer = 2, 10, 25
    exit_cost = trading_fee + liquidation_fee + half_spread
    mm = math.ceil(BPS * max(one.values())) + exit_cost
    im = max(mm + model_buffer, math.ceil(BPS * max(two.values())) + exit_cost + model_buffer)
    # Additional per-unit cost budget for selling into deeper levels, based on assumed impact.
    if im + impact > BPS:
        return {"asset": asset, "status": "defer", "reason": "stress margin exceeds full notional"}
    # Convert the dated mark into an integer-atom price before sizing. Rounding up
    # makes the proposed position limit conservative at a fractional quote tick.
    atom_price = Fraction(str(sample[-1].price)) * Fraction(str(lot)) * QUOTE_ATOMS
    band_atoms = tier_usd * QUOTE_ATOMS
    if not 1 <= atom_price <= MAX_AMOUNT or band_atoms >= MAX_AMOUNT or stale >= 2**64:
        return {"asset": asset, "status": "defer", "reason": "price, tier or oracle age outside engine units"}
    max_lots = 2 * band_atoms // math.ceil(atom_price)
    if max_lots < 1:
        return {"asset": asset, "status": "defer", "reason": "one lot exceeds size budget"}
    if 4 * max_lots > MAX_AMOUNT or max_lots * math.ceil(atom_price) > MAX_AMOUNT:
        return {"asset": asset, "status": "defer", "reason": "exposure exceeds the engine's integer range"}
    spec = {
        "schema_version": 1, "asset": asset, "status": "simulation_only", "effective_utc": origin,
        "quote_currency": "USD", "quote_atoms_per_usd": QUOTE_ATOMS, "units_per_lot": lot,
        "research": {"first_mark": sample[0].date, "last_mark": sample[-1].date,
                     "latest_input_publication": max(sample, key=lambda r: utc(r.release)).release,
                     "intervals": len(sample) - 1, "last_price": sample[-1].price,
                     "sigma_one_mark": statistics.stdev(returns(sample, 1)), "es99_one_mark": one,
                     "es99_two_marks": two, "two_mark_intervals": len(sample) - 2,
                     "es99_two_mark_last_500": directional_es(sample[-502:], 2),
                     "liquidity": liquidity_source, "half_spread_bps": half_spread,
                     "assumed_extra_impact_bps": impact, "model_buffer_bps": model_buffer},
        "policy": {"version": 1, "multiplier": 1, "tick": 1, "lot": 1, "max_order": max(1, max_lots // 2),
                   "max_position": max_lots, "max_open_interest": 4 * max_lots,
                   "max_age": stale, "max_basis_bps": 100, "max_funding_bps": 10, "funding_interval": 28800,
                   "fee_bps": trading_fee, "liquidation_fee_bps": liquidation_fee,
                   "tiers": [{"upper": band_atoms, "initial_bps": im, "maintenance_bps": mm},
                             {"upper": MAX_AMOUNT, "initial_bps": im + impact, "maintenance_bps": mm + impact}]},
        "controls": {"opening_state": "Pending", "reference": "controlled simulated oracle",
                     "degraded": "restrict increases and withdrawals; await fresh mark for liquidation",
                     "external_listing": "defer", "funding": "synthetic 8-hour convention; no observed basis history",
                     "insurance": "simulated dedicated research budget; loss coverage capped by balance"},
    }
    return spec


def p5_context(path, as_of):
    """Import only the dated P5 v1 profile fields used below; exclude ex-post diagnostics."""
    from datetime import datetime

    def timestamp(value):
        result = datetime.fromisoformat(value.replace("Z", "+00:00"))
        if result.tzinfo is None:
            raise ValueError("timezone required")
        return result

    raw = Path(path).read_bytes()
    obj = json.loads(raw)
    if (obj["schema_version"] != "1.0.0" or obj["currency"] != "USD" or
            obj["horizon"] != "one joint observed FX mark interval" or
            obj["loss_convention"] != "negative simple USD spot return on long asset" or
            obj.get("confidence") != .975 or
            not timestamp(obj["last_publication_used_utc"]) < timestamp(obj["forecast_origin_utc"]) <= timestamp(as_of)):
        raise ValueError("P5 units, version, probability or time boundary mismatch")
    required = ["DEXUSEU", "DEXSZUS"]
    order = obj["asset_order"]
    if not isinstance(order, list) or not all(isinstance(item, str) for item in order) or len(set(order)) != len(order):
        raise ValueError("invalid P5 asset order")
    result = {}
    for name in required:
        if name not in obj["asset_order"]:
            raise ValueError("P5 asset missing")
        value = obj["profiles"][name]["es_loss_fraction"]
        if type(value) not in (float, int) or not math.isfinite(value) or value < 0:
            raise ValueError("P5 invalid expected shortfall")
        result[name] = value
    return {"forecast_origin_utc": obj["forecast_origin_utc"], "as_of": as_of,
            "es975_one_mark_long_usd": result,
            "source_sha256": hashlib.sha256(raw).hexdigest()}
