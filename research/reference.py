"""Independent, exact rational reference for the simulator's settlement conventions."""

import argparse
import csv
import io
from fractions import Fraction
from math import ceil, floor
from pathlib import Path

VECTORS = Path(__file__).with_name("vectors")
MAX = 2**63 - 1


def amount(value):
    if not -MAX - 1 <= value <= MAX:
        raise OverflowError("signed 64-bit amount")
    return value


def fill(qty, basis, delta, price, multiplier):
    if basis < 0 or ((qty == 0) != (basis == 0)) or not delta or min(price, multiplier) <= 0:
        raise ValueError("invalid position or fill")
    amount(abs(qty))
    unit = amount(price * multiplier)
    amount(abs(delta) * unit)
    final = amount(qty + delta)
    amount(abs(final))
    if qty * delta >= 0:
        return final, amount(basis + abs(delta) * unit), 0
    closed = min(abs(delta), abs(qty))
    released = floor(Fraction(basis * closed, abs(qty)))
    pnl = (closed * unit - released) * (1 if qty > 0 else -1)
    remaining = basis - released + (abs(delta) - closed) * unit
    return final, amount(remaining), amount(pnl)


def funding(qty, price, multiplier, rate_bps, old):
    if min(price, multiplier) <= 0 or not -10_000 <= rate_bps <= 10_000:
        raise ValueError("invalid reference")
    delta = int(Fraction(amount(price * multiplier) * rate_bps, 10_000))
    return amount(old + amount(delta)), amount(-qty * delta)


def charge(notional, rate):
    if not 0 <= rate <= 10_000 or notional < 0:
        raise ValueError("invalid charge")
    return amount(ceil(Fraction(notional * rate, 10_000))),


def tiers(notional, first_band, im1, mm1, im2, mm2):
    first = min(first_band, notional)
    second = notional - first
    return tuple(charge(first, low)[0] + charge(second, high)[0]
                 for low, high in ((im1, im2), (mm1, mm2)))


CASES = {
    "fills": (fill, "name,old_qty,old_basis,delta_qty,price,multiplier,new_qty,new_basis,realized", 3, [
        ("open_long", 0, 0, 3, 100, 5), ("open_short", 0, 0, -3, 100, 5),
        ("average_long", 3, 1500, 2, 105, 5), ("average_short", -3, 1500, -2, 105, 5),
        ("partial_long", 3, 302, -1, 106, 1), ("partial_short", -3, 302, 1, 106, 1),
        ("close_long", 2, 202, -2, 95, 1), ("close_short", -2, 202, 2, 95, 1),
        ("reverse_short", -2, 202, 5, 103, 1), ("reverse_long", 2, 202, -5, 95, 1),
        ("large_valid", 0, 0, 10**6, 10**9, 1000), ("zero_price", 0, 0, 1, 0, 1),
        ("overflow_basis", 0, 0, 2, MAX, 1), ("overflow_qty", MAX, MAX, 1, 1, 1),
    ]),
    "funding": (funding, "name,qty,price,multiplier,rate_bps,old_index,new_index,payment", 2, [
        ("long_pays", 3, 10100, 5, 4, 20), ("short_receives", -3, 10100, 5, 4, 20),
        ("negative_rate", 3, 10100, 5, -4, 20), ("negative_dust", 100, 9999, 1, -1, 0),
        ("no_position", 0, 10000, 1, 200, 444), ("invalid_price", 1, -1, 1, 10, 0),
        ("index_overflow", 2, 10000, 1, 1, MAX), ("payment_overflow", MAX, 10000, 1, 2, 0),
    ]),
    "charges": (charge, "name,amount,rate_bps,charge", 1, [
        ("positive_dust", 1, 1), ("whole", 10000, 99), ("rounded_up", 10001, 99),
        ("zero", 9, 0), ("unit_rate", MAX, 10000), ("signed_liability", -1, 10),
        ("bad_rate", 10000, 10001),
    ]),
    "tiers": (tiers, "name,notional,band1_end,im1_bps,mm1_bps,im2_bps,mm2_bps,initial,maintenance", 2, [
        (name, n, 10001, 1000, 500, 2000, 1000)
        for name, n in (("empty", 0), ("under", 10000), ("boundary", 10001),
                        ("above", 10002), ("both_bands", 31415))
    ])
}


def render(spec):
    method, header, output_count, cases = spec
    stream = io.StringIO(newline="")
    writer = csv.writer(stream, lineterminator="\n")
    writer.writerow(header.split(","))
    for label, *inputs in cases:
        try:
            outputs = method(*inputs)
        except (OverflowError, ValueError):
            outputs = ["ERR"] * output_count
        writer.writerow([label, *inputs, *outputs])
    return stream.getvalue()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    if not args.check:
        VECTORS.mkdir(exist_ok=True)
    for kind, spec in CASES.items():
        dest = VECTORS / f"{kind}.csv"
        content = render(spec)
        if args.check:
            if dest.read_text(encoding="ascii") != content:
                raise SystemExit(f"stale vector: {dest.name}")
        else:
            dest.write_text(content, encoding="ascii", newline="\n")
