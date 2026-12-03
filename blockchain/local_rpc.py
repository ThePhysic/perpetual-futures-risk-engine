"""Minimal loopback-only RPC client for the signed, isolated Agave demonstration."""
import base64
import json
import time
import urllib.error
import urllib.request

from solders.compute_budget import set_compute_unit_limit
from solders.hash import Hash
from solders.instruction import AccountMeta
from solders.transaction import Transaction


def meta(pubkey, *, write=False, sign=False):
    return AccountMeta(pubkey, sign, write)


class LocalRpc:
    def __init__(self, port, payer):
        self.url = f"http://127.0.0.1:{port}"
        self.payer = payer
        self.receipts = []

    def call(self, method, params):
        body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).encode()
        request = urllib.request.Request(self.url, body, {"Content-Type": "application/json"})
        with urllib.request.urlopen(request, timeout=5) as response:
            reply = json.load(response)
        if "error" in reply:
            raise RuntimeError(f"{method}: {reply['error']}")
        return reply["result"]

    def accounts(self, *keys):
        response = self.call("getMultipleAccounts", [
            [str(key) for key in keys], {"encoding": "base64", "commitment": "confirmed"}
        ])
        return [base64.b64decode(acct["data"][0]) for acct in response["value"]]

    def wait_finalized(self, slot):
        for _ in range(300):
            if self.call("getSlot", [{"commitment": "finalized"}]) >= slot:
                return
            time.sleep(0.2)
        raise TimeoutError(f"slot {slot} did not finalize")

    def send(self, label, instructions, signers=(), *, error=None, lose_response=False):
        recent = self.call("getLatestBlockhash", [{"commitment": "confirmed"}])["value"]
        # A distinct signed message proves protocol replay rejection beyond signature deduplication.
        ixs = [set_compute_unit_limit(180_000 + len(self.receipts)), *instructions]
        tx = Transaction.new_signed_with_payer(ixs, self.payer.pubkey(), [self.payer, *signers],
                                               Hash.from_string(recent["blockhash"]))
        signature = str(tx.signatures[0])
        payload = [base64.b64encode(bytes(tx)).decode(), {"encoding": "base64", "skipPreflight": True}]
        uncertain = False
        try:
            reply = self.call("sendTransaction", payload)
            if lose_response:
                raise TimeoutError("injected after successful RPC submission")
            if reply != signature:
                raise RuntimeError("submission signature mismatch")
        except (TimeoutError, urllib.error.URLError):
            uncertain = True
        for _ in range(300):
            # The signed identity is known before submission. Never issue a new logical fill on timeout.
            result = self.call("getTransaction", [signature, {"commitment": "confirmed", "encoding": "json",
                                                              "maxSupportedTransactionVersion": 0}])
            if result is not None:
                break
            time.sleep(0.2)
        else:
            raise TimeoutError(f"outcome unresolved; inspect signed transaction {signature}")
        data = result["meta"]
        err = data["err"]
        if error is None:
            assert err is None, (label, err, data["logMessages"])
        else:
            assert err and err.get("InstructionError", [None, None])[1] == {"Custom": error}, (label, err, data["logMessages"])
        self.receipts.append({"operation": label, "signature": signature, "slot": result["slot"], "error": err,
                              "transaction_fee_lamports": data["fee"], "compute_units": data["computeUnitsConsumed"],
                              "message_accounts": len(tx.message.account_keys), "resolved_after_timeout": uncertain})
        return result["slot"]
