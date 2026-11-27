"""Current ordinary Project policy, managed output upgrades and exact HTTP replays."""
import copy
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
import uuid

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import bootstrap_local_stand as bootstrap
from factory_delivery_worker import prepare
from test_bootstrap_local_stand import ENROLLMENT


class PolicyClient:
    """HTTP contract: immutable mutation receipts precede current-version checks."""
    def __init__(self):
        self.version, self.policy = 1, None
        self.receipts, self.publications = {}, []
        self.reads = 0
        self.fail_after_commit = False
        self.before_publish = None

    def get(self, path):
        assert path == "/api/v1/projects/project/policy"
        self.reads += 1
        return {"project_id": "project", "version": self.version, "definition": copy.deepcopy(self.policy),
            "effective": {"sources": [{"project_id": "project", "version": self.version}],
                "policy": {"artifacts": copy.deepcopy(self.policy["artifacts"]["value"])}}}

    def post(self, path, key, body, **kwargs):
        if path == bootstrap.POOL_PATH:
            return {"resource": {"id": "verification", "version": 1, **body}}
        if path == bootstrap.ENROLLMENT_PATH:
            return {"disposition": "applied", "credential": ENROLLMENT, "pool_id": "verification",
                "pool_version": 1, "expires_at_unix_ms": 8000000000000}
        assert path == "/api/v1/projects/project/policy-versions"
        fingerprint = (body, kwargs)
        if key in self.receipts:
            expected, result = self.receipts[key]
            if expected != fingerprint:
                raise bootstrap.HttpStatusError("mutation fingerprint", 409)
            return copy.deepcopy(result)
        if self.before_publish is not None:
            callback, self.before_publish = self.before_publish, None
            callback()
        if kwargs.get("expected_version") != self.version:
            raise bootstrap.HttpStatusError("policy version", 409)
        self.version += 1
        self.policy = copy.deepcopy(body["policy"])
        self.publications.append(copy.deepcopy(body))
        result = {"resource": {"project_id": "project", "version": self.version}}
        self.receipts[key] = (copy.deepcopy(fingerprint), result)
        if self.fail_after_commit:
            self.fail_after_commit = False
            raise bootstrap.TransportError("reply lost after policy commit")
        return copy.deepcopy(result)

    def edit(self, artifact_count):
        self.version += 1
        self.policy["artifacts"]["value"]["artifact_count"] = artifact_count


@unittest.skipUnless(os.name == "posix", "stand state requires POSIX ownership")
class DeliveryOutputPolicyTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.client, self.namespace = PolicyClient(), uuid.uuid4()
        self.definition = {"allowed_pools": ["primary"], "runtime": {"class": "virtualization"},
            "artifacts": {"artifact_count": 4, "artifact_bytes": 33554432, "report_count": 4,
                "report_bytes": 33554432, "single_output_bytes": 33554432}}

    def prepare(self, count, **outputs):
        return prepare(self.root, self.client, "project", "repository", self.definition, self.namespace,
            output_permissions={"max_artifact_count": count, "max_artifact_bytes": 33554432,
                "max_report_count": 4, "max_report_bytes": 33554432, **outputs})

    def test_replay_rejects_a_later_manual_limit_reduction_without_overwriting_it(self):
        self.prepare(5)
        self.prepare(6)
        self.client.edit(2)
        before = copy.deepcopy(self.client.policy)
        with self.assertRaisesRegex(ValueError, r"artifact_count.*6.*2"):
            self.prepare(6)
        self.assertEqual(self.client.policy, before)
        self.assertEqual(self.client.version, 5)
        self.assertGreaterEqual(self.client.reads, 3)

    def test_updating_one_limit_does_not_claim_a_different_manually_raised_limit(self):
        self.prepare(5)
        self.client.edit(5)
        self.client.policy["artifacts"]["value"]["report_count"] = 6
        self.client.policy["concurrency"]["value"]["active_jobs"] = 1
        self.prepare(6)
        self.assertEqual(self.client.policy["concurrency"]["value"]["active_jobs"], 1)
        before = copy.deepcopy(self.client.policy)
        with self.assertRaisesRegex(ValueError, r"report_count.*7.*6"):
            self.prepare(6, max_report_count=7)
        self.assertEqual(self.client.policy, before)

    def test_successive_managed_increases_and_unchanged_restarts_publish_once_each(self):
        self.prepare(5)
        self.assertEqual(self.client.policy["artifacts"]["value"]["artifact_count"], 5)
        self.prepare(5)
        self.assertEqual(self.client.version, 3)
        self.prepare(6)
        self.assertEqual(self.client.policy["artifacts"]["value"]["artifact_count"], 6)
        self.prepare(6)
        self.assertEqual(self.client.version, 4)
        self.assertEqual(len(self.client.publications), 3)
        self.assertEqual(self.definition["artifacts"]["artifact_count"], 4)

    def test_sufficient_manual_policy_is_kept_and_never_adopted_as_managed(self):
        prepare(self.root, self.client, "project", "repository", self.definition, self.namespace)
        self.client.edit(9)
        self.client.policy["concurrency"]["value"]["active_jobs"] = 1
        before = copy.deepcopy(self.client.policy)
        self.prepare(5)
        self.assertEqual(self.client.policy, before)
        self.assertEqual(self.client.version, 3)
        with self.assertRaisesRegex(ValueError, r"artifact_count.*10.*9"):
            self.prepare(10)
        self.assertEqual(self.client.policy, before)

    def test_lost_publication_reply_recovers_before_the_next_managed_increase(self):
        prepare(self.root, self.client, "project", "repository", self.definition, self.namespace)
        self.client.fail_after_commit = True
        with self.assertRaises(bootstrap.TransportError):
            self.prepare(5)
        intent = self.root / "agent-validation/output-policy.json"
        self.assertEqual(intent.stat().st_mode & 0o777, 0o600)
        self.assertEqual(self.client.version, 3)
        self.prepare(6)
        self.assertEqual(self.client.version, 4)
        self.assertEqual(self.client.policy["artifacts"]["value"]["artifact_count"], 6)
        self.assertEqual(len(self.client.publications), 3)

    def test_a_late_commit_is_settled_before_the_next_managed_increase(self):
        class DelayedCommitClient(PolicyClient):
            delay_commit = False
            pending = None

            def post(self, path, key, body, **kwargs):
                if path == "/api/v1/projects/project/policy-versions" and key not in self.receipts:
                    if self.delay_commit:
                        self.delay_commit = False
                        self.pending = (path, key, copy.deepcopy(body), kwargs)
                        raise bootstrap.TransportError("reply lost while publication is still running")
                    if self.pending is not None:
                        # The old request commits after GET, before this publication resolves.
                        original, self.pending = self.pending, None
                        super().post(original[0], original[1], original[2], **original[3])
                return super().post(path, key, body, **kwargs)

        self.client = DelayedCommitClient()
        prepare(self.root, self.client, "project", "repository", self.definition, self.namespace)
        self.client.delay_commit = True
        with self.assertRaises(bootstrap.TransportError):
            self.prepare(5)
        self.assertEqual(self.client.get("/api/v1/projects/project/policy")["version"], 2)

        self.prepare(6)
        self.prepare(6)
        current = self.client.get("/api/v1/projects/project/policy")
        self.assertEqual(current["effective"]["policy"]["artifacts"]["artifact_count"], 6)
        self.assertEqual(current["version"], 4)
        self.assertEqual([row["policy"]["artifacts"]["value"]["artifact_count"]
            for row in self.client.publications], [4, 5, 6])

    def test_concurrent_manual_reduction_fences_the_write_and_is_checked_on_retry(self):
        prepare(self.root, self.client, "project", "repository", self.definition, self.namespace)
        self.client.before_publish = lambda: self.client.edit(2)
        with self.assertRaisesRegex(ValueError, "version changed"):
            self.prepare(5)
        with self.assertRaisesRegex(ValueError, r"artifact_count.*5.*2"):
            self.prepare(5)
        self.assertEqual(self.client.version, 3)
        self.assertEqual(self.client.policy["artifacts"]["value"]["artifact_count"], 2)

    def test_changed_unrelated_directive_survives_an_output_upgrade(self):
        prepare(self.root, self.client, "project", "repository", self.definition, self.namespace)
        self.client.edit(4)
        self.client.policy["concurrency"]["value"]["active_jobs"] = 1
        self.prepare(5)
        self.assertEqual(self.client.version, 4)
        self.assertEqual(self.client.policy["artifacts"]["value"]["artifact_count"], 5)
        self.assertEqual(self.client.policy["concurrency"]["value"]["active_jobs"], 1)

    def test_corrupted_intent_is_rejected_before_any_capacity_publication(self):
        self.prepare(5)
        path = self.root / "agent-validation/output-policy.json"
        intent = json.loads(path.read_text())
        intent["definition"]["artifacts"] = None
        path.write_text(json.dumps(intent))
        with self.assertRaisesRegex(ValueError, "intent is invalid"):
            self.prepare(6)
        self.assertEqual(self.client.version, 3)

    def test_a_fenced_request_cannot_claim_a_matching_manual_publication(self):
        prepare(self.root, self.client, "project", "repository", self.definition, self.namespace)
        self.client.before_publish = lambda: self.client.edit(5)
        with self.assertRaisesRegex(ValueError, "version changed"):
            self.prepare(5)
        self.prepare(5)
        with self.assertRaisesRegex(ValueError, r"artifact_count.*6.*5"):
            self.prepare(6)
        self.assertEqual(self.client.version, 3)

    def test_a_manual_individual_output_limit_is_checked_even_when_aggregate_limits_fit(self):
        self.prepare(5)
        self.client.edit(5)
        self.client.policy["artifacts"]["value"]["single_output_bytes"] = 1
        with self.assertRaisesRegex(ValueError, "single_output_bytes"):
            self.prepare(5)
        self.assertEqual(self.client.policy["artifacts"]["value"]["single_output_bytes"], 1)

    def test_intent_symlinks_are_rejected_without_reading_or_replacing_the_target(self):
        import local_stand_state as state
        self.prepare(5)
        path = self.root / "agent-validation/output-policy.json"
        target = self.root / "outside.json"
        path.rename(target)
        original = target.read_bytes()
        path.symlink_to(target)
        with self.assertRaises(state.StateError):
            self.prepare(6)
        self.assertEqual(target.read_bytes(), original)
        self.assertEqual(self.client.version, 3)

    def test_an_existing_lifecycle_owner_blocks_another_output_update(self):
        import local_stand_lifecycle as lifecycle
        prepare(self.root, self.client, "project", "repository", self.definition, self.namespace)
        with lifecycle.LifecycleState(self.root):
            with self.assertRaises(lifecycle.LockUnavailable):
                self.prepare(5)
        self.assertEqual(self.client.version, 2)
