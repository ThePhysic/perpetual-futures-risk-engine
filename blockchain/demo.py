"""Exercise compiled SBF, SPL transfers, failed transactions, finalized indexing and recovery."""
import argparse
import csv
import hashlib
import json
from pathlib import Path
import struct
import subprocess
import tempfile
import time

from solders.instruction import Instruction
from solders.keypair import Keypair
from solders.pubkey import Pubkey
from solders.system_program import create_account, CreateAccountParams

from local_rpc import LocalRpc, meta

TOKEN = Pubkey.from_string("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA")
HERE = Path(__file__).resolve().parent
MARKET_SIZE, TRADER_SIZE = 185, 105


def pack(tag, fmt="", *values):
    return bytes([tag]) + struct.pack("<" + fmt, *values)


def exercise(rpc, pid, indexer, tmp):
    admin = rpc.payer.pubkey()
    market, mint, vault = Keypair(), Keypair(), Keypair()
    owners = [Keypair(), Keypair()]
    wallets = [Keypair(), Keypair()]
    traders = [Keypair(), Keypair()]
    m, token_mint, v = (kp.pubkey() for kp in (market, mint, vault))
    a, b = [kp.pubkey() for kp in traders]
    custody, _ = Pubkey.find_program_address([b"custody", bytes(m)], pid)

    def allocate(key, size, program):
        rent = rpc.call("getMinimumBalanceForRentExemption", [size])
        return create_account(CreateAccountParams(from_pubkey=admin, to_pubkey=key.pubkey(),
                              lamports=rent, space=size, owner=program))

    def token_acct(name, key, owner):
        init = Instruction(TOKEN, bytes([18]) + bytes(owner), [meta(key.pubkey(), write=True), meta(token_mint)])
        rpc.send(name, [allocate(key, 165, TOKEN), init], [key])

    init_mint = Instruction(TOKEN, bytes([20, 6]) + bytes(admin) + bytes([0]), [meta(token_mint, write=True)])
    rpc.send("create six-decimal test mint", [allocate(mint, 82, TOKEN), init_mint], [mint])
    token_acct("create PDA-owned test vault", vault, custody)
    init_market = Instruction(pid, pack(0, "qqqqQ", 10_000_000, 2000, 1000, 10, 128),
                              [meta(m, write=True, sign=True), meta(admin, sign=True), meta(token_mint), meta(v)])
    rpc.send("initialize market", [allocate(market, MARKET_SIZE, pid), init_market], [market])

    def collateral_ix(i, data, token_wallet=None, signer=None):
        return Instruction(pid, data, [meta(m), meta(traders[i].pubkey(), write=True),
            meta(signer or owners[i].pubkey(), sign=True), meta(token_wallet or wallets[i].pubkey(), write=True),
            meta(token_mint), meta(v, write=True), meta(custody), meta(TOKEN)])

    def account_values():
        md, ad, bd = rpc.accounts(m, a, b)
        market_fields = struct.unpack_from("<QqQQQqqqqqQ", md, 97)
        trader_fields = [struct.unpack_from("<Qqqqq", raw, 65) for raw in (ad, bd)]
        return market_fields, trader_fields

    def fill_ix(qty, price, liq=False, seq=None):
        market_fields, (ta, tb) = account_values()
        seq = market_fields[-1] + 1 if seq is None else seq
        data = pack(8, "QQQQqq?", seq, market_fields[0], ta[0], tb[0], qty, price, liq)
        return Instruction(pid, data, [meta(m, write=True), meta(a, write=True), meta(b, write=True), meta(admin, sign=True)])

    def reject(label, ix, error, signers=()):
        keys = [m, a, b, v, wallets[0].pubkey(), wallets[1].pubkey()]
        before = rpc.accounts(*keys)
        rpc.send(label, [ix], signers, error=error)
        assert rpc.accounts(*keys) == before, f"{label}: application rollback"

    def admin_ix(code, fmt, *values, signer=None):
        return Instruction(pid, pack(code, fmt + "Q", *values, account_values()[0][0]),
                           [meta(m, write=True), meta(signer or admin, sign=True)])

    def mark_ix(price):
        return admin_ix(4, "qQ", price, rpc.call("getSlot", [{"commitment":"confirmed"}]))

    def snapshot(expected_slot, reverse=False):
        rpc.wait_finalized(expected_slot)
        unrelated = tmp / "index.pending"
        unrelated.write_text("separate operator file")
        registered = (b, a) if reverse else (a, b)
        subprocess.run([str(indexer), "once", rpc.url, str(tmp / "index.json"), str(pid), str(m), *map(str, registered)],
                       check=True, capture_output=True, text=True)
        assert unrelated.read_text() == "separate operator file"
        return json.loads((tmp / "index.json").read_text())

    for i, deposit in enumerate((25_000_000, 50_000_000)):
        user = owners[i].pubkey()
        wallet = wallets[i].pubkey()
        ta = traders[i].pubkey()
        token_acct(f"create wallet {i}", wallets[i], user)
        rpc.send(f"mint test collateral {i}", [
            Instruction(TOKEN, pack(7, "Q", deposit), [meta(token_mint, write=True), meta(wallet, write=True), meta(admin, sign=True)])
        ])
        rpc.send(f"initialize trader {i}", [allocate(traders[i], TRADER_SIZE, pid),
            Instruction(pid, pack(1), [meta(m), meta(ta, write=True, sign=True), meta(user, sign=True)])],
            [traders[i], owners[i]])
        rpc.send(f"deposit {i}", [collateral_ix(i, pack(2, "qQ", deposit, 1))], [owners[i]])

    def units(key):
        return struct.unpack_from("<Q", rpc.accounts(key)[0], 64)[0]

    assert units(v) == 75_000_000 and units(wallets[0].pubkey()) == 0
    reject("reject insufficient initial margin", fill_ix(1000, 10_000_000), 4)
    reject("reject unauthorized risk policy", admin_ix(5, "qqq", 2100, 1000, 10, signer=owners[0].pubkey()), 9, [owners[0]])
    reject("reject invalid policy", admin_ix(5, "qqq", 500, 1000, 10), 6)
    reject("reject substituted collateral destination", collateral_ix(0, pack(3, "qQQ", 1, 2, 1), wallets[1].pubkey()), 1, [owners[0]])

    reject("reject overflow in notional", fill_ix(2**62, 10_000_000), 3)
    reject("reject future oracle observation", admin_ix(4, "qQ", 10_000_000, 2**62), 5)
    reject("reject out-of-order oracle observation", admin_ix(4, "qQ", 10_000_000, 0), 5)
    reject("reject stale trader revision", collateral_ix(0, pack(3, "qQQ", 1, 1, 1)), 2, [owners[0]])

    opening = fill_ix(10, 10_000_000)
    slot = rpc.send("open paired positions", [opening], lose_response=True)
    assert account_values()[1] == [(3,24_900_000,10,100_000_000,0),(3,49_900_000,-10,100_000_000,0)]
    reject("reject duplicate fill", opening, 7)
    reject("reject premature liquidation", fill_ix(-2, 10_000_000, True), 8)
    reject("reject withdrawal of required margin", collateral_ix(0, pack(3, "qQQ", 20_000_000, 3, 2)), 4, [owners[0]])
    initial = snapshot(slot)
    assert initial["state"]["traders"][str(a)]["initial"] == 20_000_000

    # The index process has exited; these signed operations are missed by its local cache.
    rpc.send("advance cumulative funding", [admin_ix(6, "q", 100)])
    rpc.send("settle long funding", [Instruction(pid, pack(7, "QQ", 3, 3), [meta(m), meta(a, write=True)])])
    reject("reject duplicate funding settlement", Instruction(pid, pack(7, "QQ", 4, 3), [meta(m), meta(a, write=True)]), 7)
    slot = rpc.send("publish adverse mark", [mark_ix(8_000_000)])
    recovered = snapshot(slot, reverse=True)
    health = recovered["state"]["traders"][str(a)]
    assert (health["equity"], health["maintenance"], health["liquidation_eligible"]) == (3_900_000, 8_000_000, True)
    assert len(recovered["reconciliation"]["changes"]) == 3
    reject("reject voluntary close that deepens maintenance deficit", fill_ix(-1, 7_200_000), 4)

    rpc.send("partial liquidation", [fill_ix(-5, 7_900_000, True)])
    assert account_values()[1][0][1:4] == (13_360_500, 5, 50_000_000)
    rpc.send("liquidate residual exposure", [fill_ix(-5, 7_900_000, True)])
    mf, (ta, tb) = account_values()
    assert ta[1:4] == (2_821_000, 0, 0) and tb[1:4] == (71_821_000, 0, 0)
    assert ta[1] + tb[1] + mf[-2] == units(v)
    rpc.send("withdraw released collateral", [collateral_ix(0, pack(3, "qQQ", 1_000_000, ta[0], mf[0]))], [owners[0]])
    assert units(wallets[0].pubkey()) == 1_000_000 and units(v) == 74_000_000

    # Reuse repository-wide independent reference cases on the actual SBF runtime.
    rpc.send("set zero fees for shared vectors", [admin_ix(5, "qqq", 2000, 1000, 0)])
    rpc.send("set reference vector mark", [mark_ix(100)])
    rpc.send("vector basis step 1", [fill_ix(1, 100)])
    rpc.send("vector basis step 2", [fill_ix(2, 101)])
    with (HERE.parent / "research/vectors/fills.csv").open() as f:
        vectors = {r["name"]: r for r in csv.DictReader(f)}
    cases = []
    for long_name, short_name in [("partial_long", "partial_short"), ("close_long", "close_short")]:
        before = account_values()[1]
        reference = vectors[long_name]
        slot = rpc.send(f"{long_name} and {short_name}", [fill_ix(int(reference["delta_qty"]), int(reference["price"]))])
        after = account_values()[1]
        for name, old, new in zip((long_name, short_name), before, after):
            vec = vectors[name]
            assert old[2:4] == (int(vec["old_qty"]), int(vec["old_basis"]))
            assert (new[2], new[3], new[1] - old[1]) == (int(vec["new_qty"]), int(vec["new_basis"]), int(vec["realized"]))
            cases.append(name)

    mf, _ = account_values()
    expires = mf[2] + mf[3]
    deadline = time.monotonic() + 90
    while rpc.call("getSlot", [{"commitment": "confirmed"}]) <= expires:
        if time.monotonic() > deadline:
            raise TimeoutError("oracle age boundary not reached")
        time.sleep(0.25)
    reject("reject risk increase after oracle expiry", fill_ix(1, 100), 5)
    slot = rpc.send("restore fresh oracle observation", [mark_ix(100)])
    final = snapshot(slot)
    assert not snapshot(slot)["reconciliation"]["changes"]
    return {"market_account_bytes": MARKET_SIZE, "trader_account_bytes": TRADER_SIZE, "shared_vectors": cases,
            "index_before_interruption":initial["state"], "recovery":recovered, "final_state":final["state"],
            "vault_amount_atoms":units(v), "withdrawn_atoms":units(wallets[0].pubkey())}


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--program", type=Path, required=True)
    p.add_argument("--indexer", type=Path, required=True)
    p.add_argument("--validator", default="solana-test-validator")
    p.add_argument("--rpc-port", type=int, default=18899)
    p.add_argument("--output", type=Path, required=True)
    args = p.parse_args()
    payer, program_id = Keypair(), Keypair().pubkey()
    version = subprocess.check_output([args.validator, "--version"], text=True).strip()
    rpc = LocalRpc(args.rpc_port, payer)
    with tempfile.TemporaryDirectory(prefix="perp-solana-") as folder:
        tmp = Path(folder)
        with (tmp / "validator.log").open("w") as logs:
            proc = subprocess.Popen([args.validator, "--ledger", str(tmp / "ledger"), "--bind-address", "127.0.0.1",
                "--rpc-port", str(args.rpc_port), "--faucet-port", str(args.rpc_port + 2),
                "--gossip-port", str(args.rpc_port + 3),
                "--mint", str(payer.pubkey()), "--bpf-program", str(program_id), str(args.program.resolve()),
                "--quiet"], cwd=tmp, stdout=logs, stderr=logs)
            try:
                for _ in range(300):
                    if proc.poll() is not None:
                        raise RuntimeError((tmp / "validator.log").read_text()[-3000:] +
                            ((tmp / "ledger/validator.log").read_text()[-3500:] if (tmp / "ledger/validator.log").exists() else ""))
                    try:
                        if rpc.call("getHealth", []) == "ok":
                            break
                    except (OSError, RuntimeError):
                        pass
                    time.sleep(0.2)
                else:
                    raise TimeoutError("validator did not become healthy")
                report = exercise(rpc, program_id, args.indexer.resolve(), tmp)
                report.update({"validator":version, "genesis":rpc.call("getGenesisHash", []),
                    "program_id":str(program_id), "sbf_sha256":hashlib.sha256(args.program.read_bytes()).hexdigest(),
                    "transactions":rpc.receipts})
                args.output.parent.mkdir(parents=True, exist_ok=True)
                args.output.write_text(json.dumps(report, indent=2) + "\n")
                print(f"Recorded {len(rpc.receipts)} local transactions in {args.output}")
            finally:
                proc.terminate()
                try:
                    proc.wait(timeout=12)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()


if __name__ == "__main__":
    main()
