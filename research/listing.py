"""Evaluate a candidate USD-linear research instrument from dated reference marks."""

import argparse
import csv
import hashlib
import io
import json
from pathlib import Path

from calibrate import Mark, calibrate, utc
from onboard import validate


def assess(spec, payload, origin):
    """Use caller-supplied depth/cost budgets with complete data provenance."""
    for key in ("asset", "source", "license", "dataset_version", "trading_session", "data_kind"):
        if not isinstance(spec.get(key), str) or not spec[key].strip():
            raise ValueError(f"missing {key}")
    if spec["data_kind"] not in ("historical", "synthetic"):
        raise ValueError("identify historical or synthetic marks")
    rows = csv.DictReader(io.StringIO(payload.decode("utf-8-sig")))
    if rows.fieldnames != ["date", "published_utc", "price_usd"]:
        raise ValueError("expected date,published_utc,price_usd")
    boundary = utc(origin)
    marks = [Mark(r["date"], r["published_utc"], float(r["price_usd"])) for r in rows
             if utc(r["published_utc"]) < boundary]
    profile = calibrate(spec["asset"], marks, None, origin, assumptions=spec["execution"])
    profile["dataset"] = {k: spec[k] for k in ("source", "license", "dataset_version", "trading_session", "data_kind")}
    profile["dataset"]["sha256"] = hashlib.sha256(payload).hexdigest()
    profile["decision_utc"] = origin
    if profile["status"] == "simulation_only":
        validate(profile)
    return {spec["asset"]: profile}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("spec", type=Path)
    parser.add_argument("marks", type=Path)
    parser.add_argument("--as-of", required=True)
    args = parser.parse_args()
    print(json.dumps(assess(json.loads(args.spec.read_text()), args.marks.read_bytes(), args.as_of),
                     indent=2, allow_nan=False))
