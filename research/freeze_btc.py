"""Recreate the compact Bitcoin mark panel from the pinned CC BY source."""
import argparse
import csv
import hashlib
import io
from pathlib import Path
from urllib.request import urlopen

REV = "14aaff8310f28fe673ef6d8b5f4d7622c450aaf0"
URL = f"https://raw.githubusercontent.com/Maketocom/bitcoin-historical-returns/{REV}/bitcoin_daily_prices.csv"
SHA = "e2a3c285a9dcc88f18fada8e4e602ba1b53eaa8eb74ed53e91bf30535cf1f724"


def normalize(source):
    if hashlib.sha256(source).hexdigest() != SHA:
        raise ValueError("Bitcoin source digest mismatch")
    buf = io.StringIO(newline="")
    writer = csv.writer(buf, lineterminator="\n")
    writer.writerow(["date", "close_usd"])
    for row in csv.DictReader(io.StringIO(source.decode("utf-8-sig"))):
        if "2017-01-01" <= row["date"] <= "2025-12-31":
            writer.writerow([row["date"], row["close_usd"]])
    return buf.getvalue()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, help="exact downloaded upstream file")
    parser.add_argument("--out", type=Path, default=Path(__file__).with_name("data") / "btc-daily.csv")
    args = parser.parse_args()
    if args.source:
        payload = args.source.read_bytes()
    else:
        with urlopen(URL, timeout=60) as response:
            payload = response.read()
    args.out.write_text(normalize(payload), encoding="ascii", newline="\n")
