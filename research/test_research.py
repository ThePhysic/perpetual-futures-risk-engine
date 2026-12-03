import copy
import json
import math
import tempfile
import unittest
from pathlib import Path
from datetime import date, timedelta

import calibrate
import listing
import onboard
import reference
import stress


class ResearchTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.panel = calibrate.marks()
        cls.liquidity = calibrate.liquidity()
        cls.profiles = {k: calibrate.calibrate(k, rows, cls.liquidity) for k, rows in cls.panel.items()}

    def test_independent_fills_and_posted_funding(self):
        # Buy 3 at 10 and 1 at 12. Close half at 11: release exactly 21 basis, +1 cash.
        self.assertEqual(reference.fill(3, 30, 1, 12, 1), (4, 42, 0))
        self.assertEqual(reference.fill(4, 42, -2, 11, 1), (2, 21, 1))
        self.assertEqual(reference.fill(2, 21, -3, 9, 1), (-1, 9, -3))
        self.assertEqual(reference.funding(-3, 10500, 1, 4, 19), (23, 12))
        self.assertEqual(reference.funding(3, 10500, 1, 4, 19), (23, -12))

    def test_signed_tail_fraction_and_gaps(self):
        self.assertAlmostEqual(calibrate.tail([10, 4, 1], .5), 8)
        self.assertAlmostEqual(calibrate.tail([-.5, -.3, -.1], 1), -.3)
        self.assertEqual(calibrate.tail([1e308] * 4, .5), 1e308)
        rows = [calibrate.Mark(day, "", p) for day, p in [("2022-01-07", 100), ("2022-01-10", 110),
                                                           ("2022-01-11", 99)]]
        self.assertAlmostEqual(calibrate.returns(rows, 2)[0], -.01)
        self.assertEqual(len(self.panel["BTC"]), 3287)

    def test_change_unpublished_marks_cannot_move_calibration(self):
        for k, rows in self.panel.items():
            mutated = [r if r.release < calibrate.ORIGIN else calibrate.Mark(r.date, r.release, float("nan"))
                       for r in rows]
            self.assertEqual(calibrate.calibrate(k, mutated, self.liquidity), self.profiles[k])
        self.assertEqual(self.liquidity["sessions"], ["2021-01-01", "2021-07-01"])
        with self.assertRaisesRegex(ValueError, "completed sessions"):
            calibrate.calibrate("BTC", self.panel["BTC"], self.liquidity, "2021-06-01T00:00:00Z")

    def test_candidate_source_and_policy_gate(self):
        spec = {"asset": "AGRI-X", "source": "controlled fixture", "license": "project fixture",
                "dataset_version": "1", "trading_session": "business days only", "data_kind": "synthetic",
                "execution": {"half_spread_bps": 5, "tier_usd": 3000, "liquidity_source": "assumed depth",
                              "units_per_lot": 1, "max_age_seconds": 10, "extra_impact_bps": 50}}
        data = b"date,published_utc,price_usd\n2021-01-04,2021-01-05T12:00:00Z,42\n"
        result = listing.assess(spec, data, calibrate.ORIGIN)
        self.assertEqual(result["AGRI-X"]["status"], "defer")
        with self.assertRaises(ValueError):
            onboard.export(result, {"AGRI-X": 4})
        # The generic path can generate and gate an additional configured market.
        header = data.splitlines()[0].decode() + "\n"
        source = header + "".join(f"{r.date},{r.release},{r.price}\n" for r in self.panel["EUR"])
        ok = listing.assess(spec, source.encode(), calibrate.ORIGIN)
        self.assertEqual(json.loads(onboard.export(ok, {"AGRI-X": 4}))["id"], 4)
        future = source + "2026-01-01,2026-01-02T00:00:00Z,unavailable\n"
        self.assertEqual(listing.assess(spec, future.encode(), calibrate.ORIGIN)["AGRI-X"]["policy"],
                         ok["AGRI-X"]["policy"])
        spec["execution"]["units_per_lot"] = 1.e-8
        self.assertEqual(listing.assess(spec, source.encode(), calibrate.ORIGIN)["AGRI-X"]["status"], "defer")

    def test_export_limits_and_identity(self):
        exported = list(map(json.loads, onboard.export(self.profiles).splitlines()))
        self.assertEqual([r["id"] for r in exported], [1, 2, 3])
        for r, p in zip(exported, self.profiles.values()):
            self.assertEqual(r["action"]["State"]["Configure"]["policy"], p["policy"])
        bad = copy.deepcopy(self.profiles)
        bad["BTC"]["policy"]["tiers"][1]["upper"] -= 1
        with self.assertRaises(ValueError):
            onboard.export(bad)
        with self.assertRaises(ValueError):
            onboard.export(self.profiles, {"BTC": 3, "EUR": 3})
        bad = copy.deepcopy(self.profiles)
        bad["BTC"]["policy"]["version"] = 2
        with self.assertRaisesRegex(ValueError, "version 1"):
            onboard.export(bad)
        bad = copy.deepcopy(self.profiles)
        bad["BTC"]["quote_atoms_per_usd"] = 100
        with self.assertRaisesRegex(ValueError, "contract units"):
            onboard.export(bad)
        self.assertEqual(json.loads(onboard.export(self.profiles, {"BTC": 2**64 - 1}))["id"], 2**64 - 1)

    def test_no_future_p5_forecast(self):
        sample = {"schema_version": "1.0.0", "currency": "USD", "horizon": "one joint observed FX mark interval",
                  "loss_convention": "negative simple USD spot return on long asset", "confidence": .975,
                  "last_publication_used_utc": "2025-12-23T12:00:00Z", "forecast_origin_utc": "2025-12-30T00:00:00Z",
                  "asset_order": ["DEXSZUS", "DEXUSEU"],
                  "profiles": {k: {"es_loss_fraction": .01} for k in ("DEXSZUS", "DEXUSEU")}}
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "p6-v1.json"
            path.write_text(json.dumps(sample))
            with self.assertRaises(ValueError):
                calibrate.p5_context(path, calibrate.ORIGIN)
            self.assertEqual(calibrate.p5_context(path, "2025-12-30T00:00:00Z")["es975_one_mark_long_usd"],
                             {"DEXUSEU": .01, "DEXSZUS": .01})
            sample["profiles"]["DEXSZUS"]["es_loss_fraction"] = True
            path.write_text(json.dumps(sample))
            with self.assertRaisesRegex(ValueError, "expected shortfall"):
                calibrate.p5_context(path, "2025-12-30T00:00:00Z")

    def test_later_policy_is_first_scored_on_eligible_entry(self):
        profile = copy.deepcopy(self.profiles["BTC"])
        rows = [calibrate.Mark((date(2024, 1, 1) + timedelta(days=i)).isoformat(), "", 100)
                for i in range(7)]
        profile["effective_utc"] = "2024-01-03T09:00:00Z"
        # Jan 4 and Jan 5 are the only full entry dates with two subsequent marks.
        self.assertEqual(stress.heldout(rows, profile, "calibrated")["episodes"], 8)

    def test_synthetic_loss_waterfall_and_partial_execution(self):
        partial = stress.synthetic(self.profiles, "calibrated", "cross", "partial", "rebound")
        full = stress.synthetic(self.profiles, "calibrated", "cross", "full", "rebound")
        self.assertLess(partial["liquidated_usd"], full["liquidated_usd"])
        self.assertLess(partial["cost_usd"], full["cost_usd"])
        for mode in ("cross", "isolated"):
            out = stress.synthetic(self.profiles, "calibrated", mode, "partial", "gap")
            deficit = sum(b["settled_deficit"] for b in out["books"])
            self.assertAlmostEqual(deficit, out["insurance_used"] + out["uncovered_loss"])
            self.assertLessEqual(out["insurance_used"], 250)
            self.assertGreater(out["uncovered_loss"], 0)

    def test_historical_denominators_and_loss_accounting(self):
        profile = self.profiles["BTC"]
        a, b = [stress.heldout(self.panel["BTC"], profile, p) for p in ("flat", "calibrated")]
        self.assertEqual(a["episodes"], b["episodes"])
        self.assertEqual(a["gross_entry_usd"], b["gross_entry_usd"])
        self.assertAlmostEqual(a["required_collateral_usd"] / a["gross_entry_usd"], .1)
        self.assertAlmostEqual(b["deficit_usd"], b["insurance_usd"] + b["uncovered_usd"])
        self.assertTrue(all(math.isfinite(x) for x in b.values() if isinstance(x, float)))


if __name__ == "__main__":
    unittest.main()
