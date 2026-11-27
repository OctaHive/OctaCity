"""Delivery checks have an independent ordinary Agent and bounded Pool."""
import copy
import json
import os
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest import mock
import uuid

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

class DeliveryWorkerTests(unittest.TestCase):
    @unittest.skipUnless(os.name == "posix", "private credentials require POSIX")
    def test_pending_enrollment_does_not_bypass_registration_or_pool_guards(self):
        import bootstrap_local_stand as bootstrap
        from test_bootstrap_local_stand import ENROLLMENT, REGISTRATION
        pool = "66666666-6666-4666-8666-666666666666"
        detail = {"name":"owned-agent", "pool_id":pool, "pool_version":1,
            "enabled":True, "current_execution":None, "resources":{"registration_expires_at":1}}
        cases = [
            (ENROLLMENT, {"items":[], "next_cursor":"more"}, None),
            (REGISTRATION, {"items":[], "next_cursor":None}, None),
            (ENROLLMENT, {"items":[], "next_cursor":None}, {"id":"foreign", "version":1}),
        ]
        for changes in ({"enabled":False}, {"current_execution":{"job_id":"active"}},
                        {"resources":{}}, {"pool_id":"foreign"}):
            cases.append((ENROLLMENT, {"items":[{"id":"owned", "name":"owned-agent"}],
                "next_cursor":None}, {**detail, **changes}))
        for token, page, resource in cases:
            with self.subTest(page=page, resource=resource), tempfile.TemporaryDirectory() as temporary:
                credential = Path(temporary) / "credential"
                credential.write_text(token + "\n"); credential.chmod(0o600)
                client = mock.Mock()
                client.get.side_effect = [page, resource]
                with self.assertRaises(ValueError):
                    bootstrap.refresh_expired_agent_registration(credential, client,
                        agent_name="owned-agent", pool_id=pool)
                client.post.assert_not_called()
                self.assertEqual(credential.read_text().strip(), token)

    @unittest.skipUnless(os.name == "posix", "private credentials require POSIX")
    def test_pending_first_enrollment_is_reissued_for_existing_owned_pool(self):
        import bootstrap_local_stand as bootstrap
        from test_bootstrap_local_stand import ENROLLMENT
        pool = "66666666-6666-4666-8666-666666666666"
        for selector in ({"pool_id": pool}, {"pool_name": "owned-pool"}):
            with self.subTest(selector=selector), tempfile.TemporaryDirectory() as temporary:
                credential = Path(temporary) / "credential"
                pending = ENROLLMENT.replace("88888888-8888-4888-8888-888888888888", "77777777-7777-4777-8777-777777777777")
                credential.write_text(pending + "\n"); credential.chmod(0o600)
                resource = {"id": pool, "name": "owned-pool", "version": 3}
                client = mock.Mock()
                client.get.side_effect = [
                    {"items": [], "next_cursor": None},
                    resource if "pool_id" in selector else {"items": [resource], "next_cursor": None}]
                client.post.return_value = {"disposition":"applied", "credential":ENROLLMENT,
                    "pool_id":pool, "pool_version":3, "expires_at_unix_ms":8000000000000}
                bootstrap.refresh_expired_agent_registration(credential, client, agent_name="owned-agent", **selector)
                self.assertEqual(credential.read_text().strip(), ENROLLMENT)
                self.assertEqual(client.post.call_args.args[2], {"pool_id":pool, "pool_version":3,
                    "expected_platform":{"operating_system":"macos", "architecture":"arm64"}})

    @unittest.skipUnless(os.name == "posix", "private credentials require POSIX")
    def test_pending_enrollment_is_replaced_after_guest_preparation_before_launch(self):
        import factory_delivery_worker as worker
        import bootstrap_local_stand as bootstrap
        import local_stand_lifecycle as lifecycle
        from test_bootstrap_local_stand import ENROLLMENT
        pool = "66666666-6666-4666-8666-666666666666"
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            directory = root / "agent-validation"
            directory.mkdir(mode=0o700)
            credential = directory / "credential"
            pending = ENROLLMENT.replace("88888888-8888-4888-8888-888888888888", "77777777-7777-4777-8777-777777777777")
            credential.write_text(pending + "\n"); credential.chmod(0o600)
            marker = directory / "worker.json"
            marker.write_text(json.dumps({"pool_id":pool, "agent_name":worker.AGENT_NAME})); marker.chmod(0o600)
            configuration = root / "primary.toml"
            configuration.write_text('agent_id = "primary"\n'); configuration.chmod(0o600)
            plan = SimpleNamespace(configuration=configuration, msb=Path("/verified/microsandbox/bin/msb"),
                agent=Path("/verified/agent"), guest_agent=None)
            prepared = []
            client = mock.Mock()
            client.get.side_effect = [
                {"items":[{"id":"worker", "name":worker.AGENT_NAME}], "next_cursor":None},
                {"name":worker.AGENT_NAME, "pool_id":pool, "pool_version":1, "enabled":True,
                 "current_execution":None, "resources":{"registration_expires_at":1}}]
            def issue(*args):
                self.assertTrue(prepared, "enrollment must not age while guest preparation runs")
                return {"disposition":"applied", "credential":ENROLLMENT, "pool_id":pool,
                    "pool_version":1, "expires_at_unix_ms":8000000000000}
            client.post.side_effect = issue
            def prepare(*args, **kwargs):
                client.post.assert_not_called()
                self.assertEqual(credential.read_text().strip(), pending)
                prepared.append(True)
            owner = mock.Mock()
            owner.reconcile_before_start.return_value = lifecycle.StartDisposition.STARTABLE
            def launch(*args, **kwargs):
                self.assertEqual(credential.read_text().strip(), ENROLLMENT)
            owner.launch.side_effect = launch
            with mock.patch("factory_triage_setup.prepare_guest_image", side_effect=prepare):
                worker.start(root, owner, plan, client, 1)
            client.post.assert_called_once()
            self.assertEqual(credential.stat().st_mode & 0o777, 0o600)

    @unittest.skipUnless(os.name == "posix", "private credentials require POSIX")
    def test_start_reports_renewal_failure_without_launching_or_replacing_credentials(self):
        import factory_delivery_worker as worker
        import bootstrap_local_stand as bootstrap
        import local_stand_lifecycle as lifecycle
        import start_local_stand_agent as starter
        from test_bootstrap_local_stand import REGISTRATION

        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            directory = root / "agent-validation"
            directory.mkdir(mode=0o700)
            credential = directory / "credential"
            credential.write_text(REGISTRATION + "\n")
            credential.chmod(0o600)
            marker = directory / "worker.json"
            marker.write_text(json.dumps({"pool_id": "pool", "agent_name": worker.AGENT_NAME}))
            marker.chmod(0o600)
            owner = mock.Mock()
            owner.reconcile_before_start.return_value = lifecycle.StartDisposition.STARTABLE
            client = mock.Mock()
            client.get.side_effect = bootstrap.HttpStatusError("management query", 503)

            configuration = root / "primary.toml"
            configuration.write_text('agent_id = "primary"\n'); configuration.chmod(0o600)
            plan = SimpleNamespace(configuration=configuration, msb=Path("/verified/microsandbox/bin/msb"))
            with mock.patch("factory_triage_setup.prepare_guest_image"), self.assertRaisesRegex(
                    starter.AgentStartupError, "registration.*HTTP 503"):
                worker.start(root, owner, plan, client, 1)

            self.assertEqual(credential.read_text(), REGISTRATION + "\n")
            owner.launch.assert_not_called()
            client.post.assert_not_called()

    @unittest.skipUnless(os.name == "posix", "private credentials require POSIX")
    def test_expired_worker_registration_is_renewed_in_the_same_pool(self):
        import factory_delivery_worker as worker
        import bootstrap_local_stand as bootstrap
        import local_stand_lifecycle as lifecycle
        from test_bootstrap_local_stand import ENROLLMENT, REGISTRATION
        calls = []
        pool = "66666666-6666-4666-8666-666666666666"

        class Client:
            def get(self, path):
                if path == "/api/v1/agents":
                    return {"items": [{"id": "worker", "name": worker.AGENT_NAME}], "next_cursor": None}
                return {"name": worker.AGENT_NAME, "pool_id": pool, "pool_version": 1,
                    "enabled": True, "current_execution": None, "resources": {"registration_expires_at": 1}}

            def post(self, path, key, body):
                calls.append((path, key, body))
                return {"disposition": "applied", "credential": ENROLLMENT, "pool_id": pool,
                    "pool_version": 1, "expires_at_unix_ms": 8000000000000}

        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            directory = root / "agent-validation"
            directory.mkdir(mode=0o700)
            credential = directory / "credential"
            credential.write_text(REGISTRATION + "\n")
            credential.chmod(0o600)
            marker = directory / "worker.json"
            marker.write_text(json.dumps({"pool_id": pool, "agent_name": worker.AGENT_NAME}))
            marker.chmod(0o600)
            configuration = root / "primary.toml"
            configuration.write_text('agent_id = "primary"\n')
            configuration.chmod(0o600)
            plan = SimpleNamespace(configuration=configuration, msb=Path("/verified/microsandbox/bin/msb"),
                agent=Path("/verified/agent"), guest_agent=None)
            owner = mock.Mock()
            owner.reconcile_before_start.return_value = lifecycle.StartDisposition.STARTABLE

            def require_enrollment(*args, **kwargs):
                self.assertEqual(credential.read_text(), ENROLLMENT + "\n")

            owner.launch.side_effect = require_enrollment
            with mock.patch("factory_triage_setup.prepare_guest_image"):
                worker.start(root, owner, plan, Client(), 1)
                owner.reconcile_before_start.return_value = lifecycle.StartDisposition.ALREADY_RUNNING
                worker.start(root, owner, plan, Client(), 1)
            self.assertEqual(credential.read_text(), ENROLLMENT + "\n")
            self.assertEqual(credential.stat().st_mode & 0o777, 0o600)
            self.assertEqual(owner.launch.call_count, 1)
            self.assertEqual(owner.wait_until_ready.call_count, 2)
        self.assertEqual(len(calls), 1)
        self.assertEqual(calls[0][0], bootstrap.ENROLLMENT_PATH)
        self.assertEqual(calls[0][2]["pool_id"], pool)

    @unittest.skipUnless(os.name == "posix", "private credentials require POSIX")
    def test_refresh_preserves_valid_and_unrecoverable_registrations(self):
        import factory_delivery_worker as worker
        import bootstrap_local_stand as bootstrap
        from test_bootstrap_local_stand import REGISTRATION

        for overrides, error in [
            ({"resources": {"registration_expires_at": 8000000000000}}, None),
            ({"resources": {}}, "unavailable or revoked"),
            ({"pool_id": "another-pool"}, "unexpected Agent or Pool"),
            ({"enabled": False}, "disabled or busy"),
            ({"current_execution": {"job_id": "active"}}, "disabled or busy"),
        ]:
            with self.subTest(overrides=overrides), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                (root / "agent-validation").mkdir(mode=0o700)
                credential = root / "agent-validation/credential"
                credential.write_text(REGISTRATION + "\n")
                credential.chmod(0o600)
                detail = {"name": worker.AGENT_NAME, "pool_id": "pool", "pool_version": 1,
                    "enabled": True, "current_execution": None, "resources": {"registration_expires_at": 1},
                    **overrides}
                client = mock.Mock()
                client.get.side_effect = [
                    {"items": [{"id": "worker", "name": worker.AGENT_NAME}], "next_cursor": None}, detail]
                if error:
                    with self.assertRaisesRegex(ValueError, error):
                        bootstrap.refresh_expired_agent_registration(credential, client, agent_name=worker.AGENT_NAME, pool_id="pool")
                else:
                    bootstrap.refresh_expired_agent_registration(credential, client, agent_name=worker.AGENT_NAME, pool_id="pool")
                self.assertEqual(credential.read_text(), REGISTRATION + "\n")
                client.post.assert_not_called()

    def test_standard_shutdown_stops_both_owned_worker_slots(self):
        import local_stand_launcher as launcher
        import local_stand_lifecycle as lifecycle
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "agent-validation").mkdir()
            (root / "agent-validation/worker.json").write_text("{}")
            calls = []
            class Owner:
                def __init__(self):
                    self.root = root
                def shutdown(self, name, **kwargs):
                    calls.append(name)
                    return lifecycle.ShutdownDisposition.ALREADY_STOPPED
            launcher._shutdown_agent(Owner())
            self.assertEqual(calls, ["validation-agent", "agent"])

    @unittest.skipUnless(os.name == "posix", "private stand state requires POSIX")
    def test_worker_configuration_preserves_pins_but_separates_all_writable_state(self):
        from factory_delivery_worker import configuration
        import tomllib
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            primary = {"agent_id": "primary", "credential_file": "/primary/credential", "work_root": "/primary/work",
                       "state_root": "/primary/state", "cache": {"root": "/primary/cache", "max_bytes": 100},
                       "octa_release_root": "/verified/release", "virtualization_providers": [{"provider": "microsandbox"}]}
            original = copy.deepcopy(primary)
            path = configuration(root, primary)
            installed = tomllib.loads(path.read_text())
            self.assertEqual(primary, original)
            self.assertEqual(installed["agent_id"], "local-stand-delivery-validation")
            self.assertEqual(installed["octa_release_root"], original["octa_release_root"])
            self.assertEqual(installed["virtualization_providers"], original["virtualization_providers"])
            for field in ("credential_file", "work_root", "state_root"):
                self.assertNotEqual(installed[field], original[field])
            self.assertNotEqual(installed["cache"]["root"], original["cache"]["root"])
            self.assertEqual(path.stat().st_mode & 0o777, 0o600)

    @unittest.skipUnless(os.name == "posix", "private stand state requires POSIX")
    def test_preparation_reserves_a_separate_pool_and_credential_without_replacing_the_primary(self):
        from factory_delivery_worker import prepare
        import bootstrap_local_stand as bootstrap
        from test_bootstrap_local_stand import ENROLLMENT
        calls = []
        original = {"allowed_pools": ["primary"], "runtime": {"class": "virtualization"}, "artifacts": {"kept": True}}
        class Client:
            def post(self, path, key, body, **kwargs):
                calls.append((path, key, copy.deepcopy(body), kwargs))
                if path == bootstrap.POOL_PATH:
                    return {"resource": {"id": "66666666-6666-4666-8666-666666666666", "version": 1, **body}}
                if path == bootstrap.ENROLLMENT_PATH:
                    return {"disposition": "applied", "credential": ENROLLMENT, "pool_id": "66666666-6666-4666-8666-666666666666", "pool_version": 1,
                            "expires_at_unix_ms": 8000000000000}
                return {"version": 2}
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "agent").mkdir(mode=0o700)
            primary = root / "agent/credential"
            primary.write_text("original registration")
            primary.chmod(0o600)
            definition = copy.deepcopy(original)
            result = prepare(root, Client(), "project", "repository", definition, uuid.uuid4())
            self.assertEqual(result, "66666666-6666-4666-8666-666666666666")
            self.assertEqual(definition, original)
            self.assertEqual(primary.read_text(), "original registration")
            self.assertEqual((root / "agent-validation/credential").read_text(), ENROLLMENT + "\n")
            self.assertEqual((root / "agent-validation/credential").stat().st_mode & 0o777, 0o600)
            policy_call, = (row for row in calls if row[0].endswith("policy-versions"))
            self.assertEqual(policy_call[3], {"expected_version": 1})
            self.assertEqual(policy_call[2]["policy"]["concurrency"]["value"], {"active_builds": 2, "active_jobs": 2})
            self.assertEqual(policy_call[2]["policy"]["pools"]["value"], ["66666666-6666-4666-8666-666666666666", "primary"])
            self.assertEqual(calls[0][2]["definition"]["concurrency_limit"], 1)
