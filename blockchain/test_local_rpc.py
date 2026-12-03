import unittest
from unittest.mock import Mock, patch

from local_rpc import LocalRpc


class OutcomeResolution(unittest.TestCase):
    def test_transient_confirmation_failure_retries_the_same_signed_identity(self):
        rpc = LocalRpc(18899, None)
        finalized = {"slot": 23, "meta": {"err": None}}
        rpc.call = Mock(side_effect=[ConnectionResetError(), RuntimeError("node unavailable"), None, finalized])
        with patch("local_rpc.time.sleep"):
            self.assertEqual(rpc.wait_transaction("signed-id", "finalized"), finalized)
        for call in rpc.call.call_args_list:
            method, params = call.args
            self.assertEqual((method, params[0], params[1]["commitment"]),
                             ("getTransaction", "signed-id", "finalized"))

    def test_persistently_unavailable_rpc_reports_the_known_identity(self):
        rpc = LocalRpc(18899, None)
        rpc.call = Mock(side_effect=TimeoutError())
        with self.assertRaisesRegex(TimeoutError, "signed-id"):
            rpc.wait_transaction("signed-id", "finalized", timeout=0)
