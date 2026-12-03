"""Integration contracts through the real C++ book, Rust authority and SQLite gateway."""
import csv
from concurrent.futures import ThreadPoolExecutor
import json
import sqlite3
from pathlib import Path
import subprocess
import sys
import tempfile
from threading import Barrier
import time
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "platform/examples"))
from stress import tape

EXE = Path(sys.argv.pop(1)).resolve()


class Gateway(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.db = Path(self.tmp.name) / "test.sqlite"
        self.key = 0

    def request(self, action, at=0):
        self.key += 1
        return dict(id=self.key, at=at, action=action)

    def submit(self, *rows):
        stdout = subprocess.check_output([EXE, "run", self.db], text=True,
            input="".join(json.dumps(row) + "\n" for row in rows))
        return [json.loads(line) for line in stdout.splitlines()]

    def state(self):
        return json.loads(subprocess.check_output([EXE, "inspect", self.db]))

    def setup_market(self, multiplier=1):
        rows, _ = tape(1000)
        rows = rows[:18]
        for row in rows:
            if cfg := row["action"]["State"].get("Configure"):
                cfg["policy"].update(multiplier=multiplier, fee_bps=0)
        self.key = len(rows)
        self.assertTrue(all(x["accepted"] for x in self.submit(*rows)))

    def order(self, account, qty, limit, **kw):
        return self.request({"Limit":dict(account=account, qty=qty, limit=limit,
                                          market=1, order=self.key+100, **kw)})

    def trade(self, qty, price):
        return [self.order(2,-qty,price), self.order(4,qty,price)]

    def test_python_financial_vectors_through_fifo(self):
        # Seed weighted average entry basis with adjacent integer execution prices.
        with (ROOT / "research/vectors/fills.csv").open() as f:
            vectors = [v for v in csv.DictReader(f) if v["new_qty"] != "ERR"
                       and abs(int(v["delta_qty"])) <= 100]
        for vector in vectors:
            with self.subTest(vector=vector["name"]):
                self.db = Path(self.tmp.name) / (vector["name"] + ".sqlite")
                multiplier = int(vector["multiplier"])
                self.setup_market(multiplier)
                old = int(vector["old_qty"])
                rows = []
                if old:
                    cost = int(vector["old_basis"]) // multiplier
                    price, premium_lots = divmod(cost,abs(old))
                    sign = 1 if old>0 else -1
                    rows.extend(self.trade(sign*(abs(old)-premium_lots),price))
                    if premium_lots:
                        rows.extend(self.trade(sign*premium_lots,price+1))
                rows.extend(self.trade(int(vector["delta_qty"]),int(vector["price"])))
                # Mark individual test batches to the matching economic price scale.
                quote = self.request({"State":{"Price":{"market":1,"observation":{
                    "sequence":2,"observed":0,"mark":100,"index":100}}}})
                receipts = self.submit(quote,*rows)
                self.assertTrue(all(r["accepted"] for r in receipts),receipts)
                account = self.state()["accounts"]["4"]
                pos = account["positions"].get("1",dict(qty=0,basis=0))
                self.assertEqual((pos["qty"],pos["basis"],account["balances"]["0"]-20000),
                    tuple(int(vector[key]) for key in ("new_qty","new_basis","realized")))

    def test_concurrent_withdrawals_and_ambiguous_ack(self):
        self.setup_market()
        rows = [self.request({"State":{"Withdraw":dict(account=1,asset=0,amount=1000)}})
                for _ in range(2)]
        children = [subprocess.Popen([EXE,"run",self.db], text=True, stdin=subprocess.PIPE,
                                     stdout=subprocess.PIPE) for _ in rows]
        for p,row in zip(children,rows):
            p.stdin.write(json.dumps(row)+"\n")
            p.stdin.flush()
        receipts = [json.loads(p.stdout.readline()) for p in children]
        for p in children:
            p.kill()
            p.communicate()
        self.assertEqual(sum(r["accepted"] for r in receipts),1)
        self.assertEqual(self.submit(*rows),receipts)
        self.assertEqual(self.state()["accounts"]["1"]["balances"]["0"],600)
        altered = dict(rows[0],at=1)
        p = subprocess.run([EXE,"run",self.db],input=json.dumps(altered),text=True,capture_output=True)
        self.assertNotEqual(p.returncode,0)
        self.assertIn("conflicting payload",p.stderr)

    def test_oracle_loss_and_recovery_keeps_cancellation_available(self):
        self.setup_market()
        resting = self.order(1,1,990)
        quote = dict(asset_market=1,price=1000,confidence_bps=1,observed=0)
        feed = dict(market=1,sequence=2,reference_a=quote,reference_b=None,midpoint=quote)
        rejected = self.order(1,1,995)
        rows = [resting,self.request({"Observe":feed}),rejected,
                self.request({"Cancel":{"market":1,"account":1,"order":resting["action"]["Limit"]["order"]}}),
                self.request({"Observe":dict(feed,sequence=3,reference_b=quote)}),
                self.order(1,1,995)]
        self.assertEqual([r["accepted"] for r in self.submit(*rows)],[True,True,False,True,True,True])
        # The next unrelated event advances the clock past expiry.
        self.submit(self.request({"State":{"FundInsurance":{"amount":1}}},at=101))
        self.assertEqual(self.state()["health"]["1"],{"Err":"StalePrice"})
        subprocess.run([EXE,"verify",self.db],check=True,stdout=subprocess.DEVNULL)

    def test_financial_rejection_retains_fifo_maker_and_releases_taker(self):
        self.setup_market()
        maker = self.order(1,10,1000)
        move = self.request({"State":{"Price":{"market":1,"observation":{
            "sequence":2,"observed":0,"mark":500,"index":500}}}})
        taker = self.order(2,-10,1000)
        receipts = self.submit(maker,move,taker)
        self.assertEqual([r["accepted"] for r in receipts],[True,True,False])
        state = self.state()["accounts"]
        self.assertIn(str(maker["action"]["Limit"]["order"]),state["1"]["orders"])
        self.assertEqual(state["2"]["orders"],{})
        cancel = self.request({"Cancel":dict(account=1,market=1,order=maker["action"]["Limit"]["order"])})
        self.assertTrue(self.submit(cancel)[0]["accepted"])

    def test_monitor_expires_at_last_representable_tick(self):
        last = 2**64-1
        for observed in (last-101, last-100):
            # Test separate clocks. Both observations are fresh at the preceding tick.
            with self.subTest(observed=observed):
                self.db = Path(self.tmp.name) / f"boundary-{observed}.sqlite"
                self.setup_market()
                self.submit(self.order(1,1,990))
                quote = self.request({"State":{"Price":{"market":1,"observation":{
                    "sequence":2,"observed":observed,"mark":1000,"index":1000}}}},at=last-1)
                self.assertTrue(self.submit(quote)[0]["accepted"])
                self.assertIn("Ok", self.state()["health"]["1"])
                tick = self.request({"State":{"FundInsurance":{"amount":1}}},at=last)
                self.assertTrue(self.submit(tick)[0]["accepted"])
                self.assertEqual("Err" in self.state()["health"]["1"], observed==last-101)
                subprocess.run([EXE,"verify",self.db],check=True,stdout=subprocess.DEVNULL)

    def test_feed_outage_preserves_sequence_without_advancing_source_time(self):
        self.setup_market()
        def batch(seq, source_time, receipt_time, missing=False):
            q = dict(asset_market=1,price=1000,observed=source_time,confidence_bps=0)
            return self.request({"Observe":dict(market=1,sequence=seq,reference_a=q,
                reference_b=None if missing else q,midpoint=q)},at=receipt_time)
        first = batch(2,98,99)
        outage = batch(3,100,100,missing=True)
        self.assertTrue(all(r["accepted"] for r in self.submit(first,outage)))
        market = self.state()["markets"]["1"]
        self.assertFalse(market["valid"])
        self.assertEqual((market["price"]["observed"],market["price"]["sequence"]),(98,3))
        old_sequence = batch(2,100,101)
        old_source = batch(4,97,101)
        recovery = batch(4,99,101)
        self.assertEqual([r["accepted"] for r in self.submit(old_sequence,old_source,recovery)],
                         [False,False,True])
        market = self.state()["markets"]["1"]
        self.assertTrue(market["valid"])
        self.assertEqual(market["price"]["observed"],99)
        expired = batch(5,99,200)
        self.assertTrue(self.submit(expired)[0]["accepted"])
        self.assertFalse(self.state()["markets"]["1"]["valid"])
        self.assertFalse(self.submit(batch(5,199,201))[0]["accepted"])
        self.assertTrue(self.submit(batch(6,199,201))[0]["accepted"])
        self.assertTrue(self.state()["markets"]["1"]["valid"])

    def test_lost_ack_and_failure_before_commit(self):
        self.setup_market()
        row = self.request({"State":{"Withdraw":dict(account=1,asset=0,amount=300)}})
        db = sqlite3.connect(self.db, isolation_level=None)
        self.addCleanup(db.close)
        db.execute("CREATE TRIGGER interrupt BEFORE INSERT ON requests BEGIN SELECT RAISE(ABORT,'fault'); END")
        failure = subprocess.run([EXE,"run",self.db],text=True,input=json.dumps(row),capture_output=True)
        self.assertNotEqual(failure.returncode,0)
        self.assertEqual(self.state()["accounts"]["1"]["balances"]["0"],1600)
        db.execute("DROP TRIGGER interrupt")
        # The client deliberately loses its response stream. Only the journal can
        # distinguish an applied withdrawal from an uncommitted one on restart.
        p = subprocess.Popen([EXE,"run",self.db],text=True,stdin=subprocess.PIPE,stdout=subprocess.DEVNULL)
        try:
            p.stdin.write(json.dumps(row)+"\n")
            p.stdin.flush()
            deadline = time.monotonic()+10
            while not db.execute("SELECT 1 FROM requests WHERE id=?",(str(row["id"]),)).fetchone():
                self.assertLess(time.monotonic(),deadline)
                time.sleep(.01)
        finally:
            p.kill()
            p.communicate()
        self.assertTrue(self.submit(row)[0]["accepted"])
        self.assertEqual(self.state()["accounts"]["1"]["balances"]["0"],1300)

    def test_explain_rejected_request_and_price_based_funding(self):
        self.setup_market()
        q = self.order(1,30,1000)
        candidate = Path(self.tmp.name) / "request.json"
        candidate.write_text(json.dumps(q))
        preview = json.loads(subprocess.check_output([EXE,"preview",self.db,candidate]))
        self.assertEqual(preview["receipt"]["reason"],"Margin")
        self.assertLess(preview["projected_resting_order_health"]["Ok"]["initial_headroom"],0)
        self.assertEqual(preview["health_before"],preview["health_after"])
        self.assertEqual(self.state()["accounts"]["1"]["orders"],{})
        def quote(price):
            return dict(asset_market=1,price=price,observed=10,confidence_bps=0)
        feed = dict(market=1,sequence=2,reference_a=quote(998),reference_b=quote(1002),
                    midpoint=quote(1010))
        results = self.submit(self.request({"Observe":feed},at=10),
                              self.request({"AccrueFunding":dict(market=1,interval=1)},at=10))
        self.assertTrue(all(r["accepted"] for r in results),results)
        self.assertEqual(self.state()["markets"]["1"]["funding_index"],10)

    def test_verify_detects_divergent_posting_and_unknown_journal_version(self):
        self.setup_market()
        with sqlite3.connect(self.db) as db:
            seq, encoded = db.execute("SELECT seq,events FROM requests WHERE request LIKE '%Deposit%' ORDER BY seq LIMIT 1").fetchone()
            events = json.loads(encoded)
            events[0]["postings"][0]["amount"] += 1
            db.execute("UPDATE requests SET events=? WHERE seq=?",(json.dumps(events),seq))
        result = subprocess.run([EXE,"verify",self.db],text=True,capture_output=True)
        self.assertNotEqual(result.returncode,0)
        self.assertIn("divergence",result.stderr)
        with sqlite3.connect(self.db) as db:
            db.execute("PRAGMA user_version=999")
        result = subprocess.run([EXE,"inspect",self.db],text=True,capture_output=True)
        self.assertNotEqual(result.returncode,0)
        self.assertIn("version",result.stderr)

    def test_snapshot_publishes_one_complete_copy_under_competing_writers(self):
        self.setup_market()
        target = Path(self.tmp.name) / "checkpoint.sqlite"
        processes = [subprocess.Popen([EXE,"snapshot",self.db,target],stdout=subprocess.PIPE,
                                      stderr=subprocess.PIPE) for _ in range(2)]
        for p in processes:
            p.communicate(timeout=20)
        self.assertEqual(sum(p.returncode==0 for p in processes),1)
        self.assertEqual(json.loads(subprocess.check_output([EXE,"inspect",target])),self.state())
        if sys.platform == "linux":
            alias = target.with_suffix(".link")
            missing = target.with_suffix(".missing")
            alias.symlink_to(missing)
            status = subprocess.run([EXE,"snapshot",self.db,alias],capture_output=True)
            self.assertNotEqual(status.returncode,0)
            self.assertFalse(missing.exists())
            self.assertTrue(alias.is_symlink())

    def test_v1_migration_preserves_decisions_and_uses_current_rules_on_append(self):
        # V1 admitted a market whose minimum quantity exceeds its maximum order.
        # A one-record journal has a manually checkable receipt and no cash postings.
        config = tape(1000)[0][0]["action"]["State"]["Configure"]
        config["policy"]["lot"] = config["policy"]["max_order"]+1
        cmd = {"Configure":config}
        old = self.request({"State":cmd})
        receipt = dict(id=1,accepted=True,reason="OK",before=0,after=1,fills=[])
        events = [dict(id=1,revision=1,now=0,command=cmd,postings=[])]
        original = tuple(json.dumps(x,separators=(",",":")) for x in (old,receipt,events))
        with sqlite3.connect(self.db) as db:
            db.executescript("""PRAGMA application_id=0x50525031; PRAGMA user_version=1;
                CREATE TABLE requests (seq INTEGER PRIMARY KEY,id TEXT NOT NULL UNIQUE,
                request TEXT NOT NULL, receipt TEXT NOT NULL, events TEXT NOT NULL);""")
            db.execute("INSERT INTO requests VALUES(1,'1',?,?,?)",original)
        self.assertEqual(self.state()["revision"],1)
        with sqlite3.connect(self.db) as db:
            self.assertEqual(db.execute("PRAGMA user_version").fetchone()[0],1)
        fresh = self.request({"State":{"Configure":dict(config,market=2)}})
        replayed, new = self.submit(old,fresh)
        self.assertEqual(replayed,receipt)
        self.assertEqual((new["accepted"],new["reason"]),(False,"Invalid"))
        with sqlite3.connect(self.db) as db:
            self.assertEqual(db.execute("PRAGMA user_version").fetchone()[0],2)
            self.assertEqual(db.execute("SELECT request,receipt,events FROM requests WHERE seq=1").fetchone(),original)
            self.assertEqual(db.execute("SELECT rules FROM requests ORDER BY seq").fetchall(),[(1,),(2,)])
        self.assertEqual(self.submit(fresh)[0],new)
        subprocess.run([EXE,"verify",self.db],check=True,stdout=subprocess.DEVNULL)

    def test_concurrent_writers_can_create_and_use_one_new_journal(self):
        rows = [self.request({"State":{"FundInsurance":{"amount":1}}}) for _ in range(12)]
        start = Barrier(len(rows))
        def writer(row):
            start.wait(timeout=10)
            return subprocess.run([EXE,"run",self.db],input=json.dumps(row),
                                  capture_output=True,text=True,timeout=25)
        with ThreadPoolExecutor(max_workers=len(rows)) as workers:
            for result in workers.map(writer,rows):
                self.assertEqual(result.returncode,0,result.stderr)
                self.assertTrue(json.loads(result.stdout)["accepted"])
        self.assertEqual(self.state()["insurance"],len(rows))


if __name__ == "__main__":
    unittest.main()
