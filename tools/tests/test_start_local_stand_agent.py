"""Contract tests for fail-closed native local-stand Agent startup."""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock


REPOSITORY = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPOSITORY / "tools"))

import bootstrap_local_stand as bootstrap  # noqa: E402
import configure_local_stand_agent as configurator  # noqa: E402
import local_stand_lifecycle as lifecycle  # noqa: E402
import start_local_stand_agent as starter  # noqa: E402
from tools.tests.test_bootstrap_local_stand import ENROLLMENT, REGISTRATION  # noqa: E402




def response(document: dict[str, object]) -> bootstrap.HttpResponse:
    return bootstrap.HttpResponse(200, {}, json.dumps(document).encode("utf-8"))


class AgentTransport:
    def __init__(self, pages: list[dict[str, object]]):
        self.pages = pages
        self.calls: list[tuple[str, str, dict[str, str], float]] = []

    def request(self, method, path, headers, body, timeout_seconds):  # type: ignore[no-untyped-def]
        self.calls.append((method, path, dict(headers), timeout_seconds))
        pool = "66666666-6666-4666-8666-666666666666"
        agent_id = "77777777-7777-4777-8777-777777777777"
        if path == "/api/v1/agents":
            return response({"items":[{"id":agent_id, "name":starter.AGENT_NAME}], "next_cursor":None})
        if path == f"/api/v1/agents/{agent_id}":
            return response({"name":starter.AGENT_NAME, "pool_id":pool, "pool_version":1,
                "enabled":True, "current_execution":None, "resources":{"registration_expires_at":8000000000000}})
        if path == f"/api/v1/agent-pools/{pool}":
            return response({"name":bootstrap.LOCAL_POOL_REQUEST["name"]})
        if body is not None or path != "/api/v1/agents?limit=100":
            raise AssertionError(f"unexpected request: {method} {path}")
        page = self.pages.pop(0) if len(self.pages) > 1 else self.pages[0]
        return response(page)


class FakeLifecycle:
    def __init__(
        self,
        root: Path,
        *,
        disposition: lifecycle.StartDisposition = lifecycle.StartDisposition.STARTABLE,
        launch_error: Exception | None = None,
        wait_error: Exception | None = None,
    ):
        self.root = root.resolve()
        self.disposition = disposition
        self.launch_error = launch_error
        self.wait_error = wait_error
        self.launched: tuple[list[str], dict[str, str], Path] | None = None
        self.shutdown_calls = 0
        self.record = root / "lifecycle/agent.json"

    def require_exclusive_lock(self) -> None:
        return None

    def open_log(self, name: str):  # type: ignore[no-untyped-def]
        log = self.root / "logs" / f"{name}.log"
        log.parent.mkdir(parents=True, exist_ok=True)
        return log.open("ab")

    def reconcile_before_start(self, name: str):  # type: ignore[no-untyped-def]
        return self.disposition

    def launch(self, name, command, *, environment, working_directory):  # type: ignore[no-untyped-def]
        if self.launch_error is not None:
            raise self.launch_error
        self.record.parent.mkdir(parents=True, exist_ok=True)
        self.record.write_text("owned\n", encoding="utf-8")
        self.record.chmod(0o600)
        self.launched = (list(command), dict(environment), working_directory)
        return mock.Mock(identity=mock.Mock(pid=4242))

    def wait_until_ready(self, name, probe, *, timeout_seconds, poll_interval_seconds):  # type: ignore[no-untyped-def]
        if self.wait_error is not None:
            raise self.wait_error
        if not probe(min(timeout_seconds, 1.0)):
            raise lifecycle.LifecycleError("agent did not become ready")
        return mock.Mock(identity=mock.Mock(pid=4242))

    def shutdown(self, name, **kwargs):  # type: ignore[no-untyped-def]
        self.shutdown_calls += 1
        self.record.unlink(missing_ok=True)
        return lifecycle.ShutdownDisposition.GRACEFUL


@unittest.skipUnless(os.name == "posix", "native Agent startup requires POSIX ownership")
class NativeAgentStartupTests(unittest.TestCase):
    def setUp(self) -> None:
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        temporary_root = Path(temporary.name).resolve()
        self.root = temporary_root / "stand"
        for relative in ("secrets", "agent/state", "config", "logs"):
            (self.root / relative).mkdir(parents=True, mode=0o700)
        self.root.chmod(0o700)
        self.state_root = configurator.microsandbox_state_root(self.root)
        self.state_root.mkdir(mode=0o700)
        self.addCleanup(shutil.rmtree, self.state_root, True)
        self.installation = temporary_root / "native"
        self.agent = self.installation / "agent/bin/octacity-agent"
        self.msb = self.installation / "microsandbox/bin/msb"
        self.libkrunfw = self.installation / "microsandbox/lib/libkrunfw.5.dylib"
        for path in (self.agent, self.msb, self.libkrunfw):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"fixture")
            path.chmod(0o755 if path != self.libkrunfw else 0o644)
        self.codex = self.installation / "agent/share/local-stand-codex-fixture"
        self.codex.parent.mkdir(parents=True, exist_ok=True)
        self.codex.write_text("#!/bin/sh\n# codex-cli 0.161.0\n", encoding="utf-8")
        self.codex.chmod(0o755)
        codex_digest = hashlib.sha256(self.codex.read_bytes()).hexdigest()
        manifest = self.installation / "installation-manifest.json"
        manifest.write_text(
            json.dumps({"microsandbox_version": "0.7.6"}) + "\n",
            encoding="utf-8",
        )
        manifest.chmod(0o600)
        self.config = self.root / "config/agent.toml"
        self.config.write_text(
            "\n".join(
                (
                    'agent_id = "local-stand-agent"',
                    'enabled_runtime_modes = []',
                    'allow_native_execution = false',
                    'allow_host_execution = false',
                    'oci_engines = []',
                    'isolation_providers = []',
                    "[[virtualization_providers]]",
                    'provider = "microsandbox"',
                    'environment_identity = "microsandbox-0.7.6-linux-arm64-v1"',
                    f'executable = "{self.msb}"',
                    f'libkrunfw = "{self.libkrunfw}"',
                    "metrics_sample_interval_seconds = 1",
                    "[tool_executables.codex-cli]",
                    f'path = "{self.codex}"',
                    'version = "0.161.0"',
                    'platform = "linux-aarch64"',
                    f'sha256 = "{codex_digest}"',
                    "[labels]",
                    'os = "macos"',
                    'arch = "arm64"',
                    'guest = "linux-arm64"',
                    'environment = "local-stand"',
                    "",
                )
            ),
            encoding="utf-8",
        )
        self.config.chmod(0o600)
        self.receipt = {
            "config": str(self.config),
            "state_root": str(self.state_root),
        }
        credential = self.root / "agent/credential"
        credential.write_text(REGISTRATION + "\n", encoding="ascii")
        credential.chmod(0o600)
        self.online_page = {
            "items": [
                {
                    "id": "77777777-7777-4777-8777-777777777777",
                    "name": "local-stand-agent",
                    "version": 1,
                    "pool_id": "66666666-6666-4666-8666-666666666666",
                    "pool_version": 1,
                    "inventory": {
                        "host_platform": {"os": "macos", "architecture": "arm64"},
                        "labels": {
                            "os": "macos",
                            "arch": "arm64",
                            "guest": "linux-arm64",
                            "environment": "local-stand",
                        },
                    },
                    "capacity": {"virtualization_available": True},
                    "status": "online",
                    "last_seen_at_unix_ms": int(time.time() * 1000) + 60_000,
                }
            ],
            "next_cursor": None,
        }

    def start(self, owner: FakeLifecycle, transport: AgentTransport, **options):
        run_git = subprocess.run

        def execute(arguments, **kwargs):
            if arguments[0] == "git":
                return run_git(arguments, **kwargs)
            if arguments[:3] == ["docker", "image", "save"]:
                archive = Path(arguments[arguments.index("--output") + 1])
                archive.write_bytes(b"retained test image archive")
                archive.chmod(0o600)
            digest = "sha256:" + "c" * 64
            if arguments[1:3] == ["image", "inspect"]:
                digest = arguments[3].partition("@")[2] or digest
            return subprocess.CompletedProcess([], 0, stdout=json.dumps({
                "digest": digest, "os": "linux", "architecture": "arm64"}))

        with (
            mock.patch.object(
                configurator,
                "generate_agent_configuration",
                return_value=self.receipt,
            ) as generate,
            mock.patch.object(
                starter.subprocess,
                "run",
                side_effect=execute,
            ) as run,
        ):
            result = starter.start_agent(
                self.root,
                self.installation,
                transport=transport,
                lifecycle_state=owner,
                repository=REPOSITORY,
                home=Path.home(),
                startup_timeout_seconds=2,
                **options,
            )
        return result, generate, run

    def test_explicit_factory_agent_policy_reaches_configuration_before_launch(self):
        policy = self.root / "operator-agent-policy.toml"
        page = json.loads(json.dumps(self.online_page))
        page["items"][0]["inventory"]["execution_contract"] = {"min": 1, "max": 3}
        page["items"][0]["inventory"]["factory_executions"] = [{"execution": {"mode": "virtualization"}, "enforcement": ["managed_octa_execution"]}]
        _, generate, _ = self.start(FakeLifecycle(self.root), AgentTransport([page]), factory_agent_profile=policy)
        self.assertEqual(generate.call_args.kwargs["factory_agent_profile"], policy)

    def test_stopped_primary_agent_renews_confirmed_expiry_before_launch(self):
        credential = self.root / "agent/credential"
        credential.write_text(REGISTRATION + "\n", encoding="ascii")
        pool = self.online_page["items"][0]["pool_id"]
        agent_id = self.online_page["items"][0]["id"]
        mutations = []

        class ExpiredTransport(AgentTransport):
            def request(inner, method, path, headers, body, timeout_seconds):
                if path == "/api/v1/agents":
                    return response(self.online_page)
                if path == f"/api/v1/agents/{agent_id}":
                    return response({"name": starter.AGENT_NAME, "pool_id": pool, "pool_version": 1,
                        "enabled": True, "current_execution": None, "resources": {"registration_expires_at": 1}})
                if path == f"/api/v1/agent-pools/{pool}":
                    return response({"name": bootstrap.LOCAL_POOL_REQUEST["name"]})
                if path == bootstrap.ENROLLMENT_PATH:
                    self.assertEqual(method, "POST")
                    mutations.append(json.loads(body))
                    return response({"disposition":"applied", "credential":ENROLLMENT, "pool_id":pool,
                        "pool_version":1, "expires_at_unix_ms":8000000000000})
                return super().request(method, path, headers, body, timeout_seconds)

        owner = FakeLifecycle(self.root)
        launch = owner.launch
        def require_fresh_enrollment(*args, **kwargs):
            self.assertEqual(credential.read_text().strip(), ENROLLMENT,
                "expired registration must be replaced before the Agent attempts registration")
            return launch(*args, **kwargs)
        with mock.patch.object(owner, "launch", side_effect=require_fresh_enrollment):
            result, _, _ = self.start(owner, ExpiredTransport([self.online_page]))
            owner.disposition = lifecycle.StartDisposition.ALREADY_RUNNING
            self.start(owner, ExpiredTransport([self.online_page]))
        self.assertEqual(result.state, "registered")
        self.assertEqual(mutations, [{"pool_id":pool, "pool_version":1,
            "expected_platform":{"operating_system":"macos", "architecture":"arm64"}}])
        self.assertEqual(credential.stat().st_mode & 0o777, 0o600)

    def test_factory_policy_cannot_treat_an_ordinary_only_registration_as_qualified(self):
        with self.assertRaisesRegex(starter.AgentStartupError, "Factory execution"):
            self.start(FakeLifecycle(self.root), AgentTransport([self.online_page]), factory_agent_profile=self.root / "operator-agent-policy.toml")

    def test_preflights_launches_exact_agent_and_waits_for_online_registration(self):
        owner = FakeLifecycle(self.root)
        transport = AgentTransport([self.online_page])

        result, generate, doctor = self.start(owner, transport)

        self.assertEqual(result.state, "registered")
        self.assertEqual(result.pid, 4242)
        generate.assert_called_once()
        doctor.assert_called_once()
        arguments = doctor.call_args.args[0]
        self.assertEqual(arguments, [str(self.msb), "doctor"])
        environment = doctor.call_args.kwargs["env"]
        self.assertEqual(environment["MSB_HOME"], str(self.state_root / "microsandbox"))
        self.assertEqual(environment["MSB_LIBKRUNFW_PATH"], str(self.libkrunfw))
        self.assertEqual(
            owner.launched[0],
            [str(self.agent), "--log-format", "json", "run", str(self.config)],
        )
        self.assertEqual(owner.shutdown_calls, 0)
        self.assertNotIn("Authorization", transport.calls[0][2])
        self.assertFalse(any(key.endswith("_PROXY") for key in owner.launched[1]))

    def test_qualified_guest_is_explicit_in_both_preflight_and_agent_runtime(self):
        import stage_microsandbox_agentd as guest_runtime
        guest = self.installation / "microsandbox/lib/agentd"
        guest.write_bytes(b"qualified guest fixture")
        digest = hashlib.sha256(guest.read_bytes()).hexdigest()
        manifest = self.installation / "installation-manifest.json"
        manifest.write_text(json.dumps({"microsandbox_version":"0.7.6","microsandbox_agentd_sha256":digest}))
        identity = "microsandbox-0.7.6-linux-arm64-v1-agentd-"+digest
        self.config.write_text(self.config.read_text().replace("microsandbox-0.7.6-linux-arm64-v1",identity))
        policy = self.root / "guest-policy"; policy.mkdir()
        (policy / "SHA256SUMS").write_text(f"{digest}  agentd-aarch64\n")
        owner = FakeLifecycle(self.root)
        with mock.patch.object(guest_runtime,"REPAIR_ROOT",policy):
            _, _, doctor = self.start(owner,AgentTransport([self.online_page]))
        self.assertEqual(owner.launched[1]["MSB_AGENTD_PATH"],str(guest))
        self.assertEqual(doctor.call_args.kwargs["env"]["MSB_AGENTD_PATH"],str(guest))

    def test_registration_accepts_agent_page_with_admission_counts(self):
        page = {**self.online_page, "active_count": 1, "total_count": 1}
        owner = FakeLifecycle(self.root)

        result, _, _ = self.start(owner, AgentTransport([page]))

        self.assertEqual(result.state, "registered")
        self.assertEqual(result.pid, 4242)
        self.assertEqual(owner.shutdown_calls, 0)

    def test_validation_worker_readiness_requires_its_own_registration_and_pool(self):
        page = json.loads(json.dumps(self.online_page))
        page["items"][0]["name"] = "local-stand-delivery-validation"
        page["items"][0]["pool_id"] = "validation-pool"
        client = bootstrap.BootstrapClient(AgentTransport([page]), bootstrap.RetryPolicy(attempts=1))
        observer = starter.RegistrationObserver(client, None, name="local-stand-delivery-validation", pool_id="validation-pool")
        self.assertTrue(observer.registered(1))
        self.assertFalse(starter.RegistrationObserver(client, None).registered(1))
        with self.assertRaisesRegex(starter.AgentStartupError, "Pool"):
            starter.RegistrationObserver(client, None, name="local-stand-delivery-validation", pool_id="primary-pool").registered(1)

    def test_both_agents_register_with_cold_caches_without_importing_historical_guests(self):
        directory = self.root / "agent-validation"
        directory.mkdir(mode=0o700)
        self.addCleanup(shutil.rmtree, configurator.microsandbox_state_root(directory), True)
        profile = {"factory_permissions": {}, "tool_executables": {}, "allowed_network_hosts": []}
        profile_path = self.root / "config/factory-agent-profile.toml"
        self.receipt["factory_agent_profile"] = str(profile_path)
        self.config.write_bytes(configurator._render_config(
            root=self.root, installation=self.installation, credential=self.root / "agent/credential",
            ca_certificate=self.root / "pki/local-ca.pem", signing_public_key="fixture",
            microsandbox_version="0.7.6", factory_profile=profile))
        credential = directory / "credential"
        credential.write_text(ENROLLMENT + "\n")
        credential.chmod(0o600)
        marker = directory / "worker.json"
        marker.write_text(json.dumps({"agent_name": "local-stand-delivery-validation", "pool_id": "validation-pool"}))
        marker.chmod(0o600)
        page = json.loads(json.dumps(self.online_page))
        page["items"][0].update(name="local-stand-delivery-validation", pool_id="validation-pool")
        page["items"][0]["inventory"]["execution_contract"] = {"min": 1, "max": 4}
        page["items"][0]["inventory"]["factory_executions"] = [{"execution": {"mode": "virtualization"}, "enforcement": ["managed_octa_execution"]}]
        owner = FakeLifecycle(self.root)
        (self.root / "pki").mkdir(mode=0o700)
        (self.root / "pki/local-ca.pem").write_text("public CA")
        (self.root / "pki/local-ca.pem").chmod(0o644)
        retained = {}
        for identity in ("a", "b"):
            guest = self.root / "delivery-guest" / (identity * 64)
            guest.mkdir(parents=True, mode=0o700)
            for name, contents in (
                ("image.docker.tar", identity.encode()),
                ("image.json", json.dumps({"reference": "local.octacity/factory-delivery@sha256:" + identity * 64}).encode()),
            ):
                path = guest / name
                path.write_bytes(contents)
                path.chmod(0o600)
                retained[path] = contents
        class WorkerTransport(AgentTransport):
            def request(inner, method, path, headers, body, timeout_seconds):
                if path == "/api/v1/agent-pools/validation-pool":
                    return response({"id":"validation-pool", "version":1})
                if path == bootstrap.ENROLLMENT_PATH:
                    return response({"disposition":"applied", "credential":ENROLLMENT,
                        "pool_id":"validation-pool", "pool_version":1, "expires_at_unix_ms":8000000000000})
                return super().request(method, path, headers, body, timeout_seconds)

        with (
            mock.patch.object(configurator, "read_factory_agent_profile", return_value=profile),
            mock.patch("factory_delivery_ui.prepare", side_effect=AssertionError("validation worker rebuilt a guest")),
            mock.patch("pinned_source_archive.urlopen", side_effect=AssertionError("Agent startup fixture attempted a network download")),
            mock.patch.object(owner, "launch", wraps=owner.launch) as launch,
        ):
            _, _, runner = self.start(owner, WorkerTransport([self.online_page, page]))
        self.assertEqual([call.args[0] for call in launch.call_args_list], [starter.AGENT_PROCESS_NAME, "validation-agent"])
        self.assertEqual([call.args[0] for call in runner.call_args_list if call.args[0][1:2] == ["image"]], [])
        self.assertEqual({path: path.read_bytes() for path in retained}, retained)
        self.assertIn("agent-validation/config-", owner.launched[0][-1])
        import tomllib
        for launch_call, name in zip(launch.call_args_list, (starter.AGENT_NAME, "local-stand-delivery-validation")):
            document = tomllib.loads(Path(launch_call.args[1][-1]).read_text(encoding="utf-8"))
            self.assertEqual(document["agent_id"], name)
            self.assertEqual(document["virtualization_providers"][0]["retained_image_archives"],
                [str(self.root / "delivery-guest"), str(self.root / "triage-guest")])

    def test_registration_still_rejects_malformed_or_paginated_agent_pages(self):
        for page, message in (
            ({"next_cursor": None}, "unexpected shape"),
            ({"items": []}, "unexpected shape"),
            ({"items": {}, "next_cursor": None}, "unexpected shape"),
            ({"items": [], "next_cursor": "more-agents"}, "local stand bound"),
        ):
            with self.subTest(page=page):
                owner = FakeLifecycle(self.root)
                with self.assertRaisesRegex(starter.AgentStartupError, message):
                    self.start(owner, AgentTransport([page]))
                self.assertEqual(owner.shutdown_calls, 1)
                self.assertFalse(owner.record.exists())

    def test_repeated_start_reuses_the_exact_running_agent(self):
        owner = FakeLifecycle(
            self.root,
            disposition=lifecycle.StartDisposition.ALREADY_RUNNING,
        )
        page = json.loads(json.dumps(self.online_page))
        page["items"][0]["last_seen_at_unix_ms"] = 1

        result, generate, doctor = self.start(owner, AgentTransport([page]))

        self.assertEqual(result.state, "already_running")
        self.assertEqual(result.pid, 4242)
        generate.assert_called_once()
        doctor.assert_called_once()
        self.assertIsNone(owner.launched)
        self.assertEqual(owner.shutdown_calls, 0)

    def test_fallback_configuration_is_rejected_before_doctor_or_launch(self):
        contents = self.config.read_text(encoding="utf-8").replace(
            "isolation_providers = []", 'isolation_providers = ["containerd"]'
        )
        self.config.write_text(contents, encoding="utf-8")
        owner = FakeLifecycle(self.root)

        with (
            mock.patch.object(
                configurator, "generate_agent_configuration", return_value=self.receipt
            ),
            mock.patch.object(starter.subprocess, "run") as doctor,
            self.assertRaisesRegex(starter.AgentStartupError, "fallback"),
        ):
            starter.start_agent(
                self.root,
                self.installation,
                transport=AgentTransport([self.online_page]),
                lifecycle_state=owner,
                repository=REPOSITORY,
                home=Path.home(),
            )

        doctor.assert_not_called()
        self.assertIsNone(owner.launched)
        self.assertFalse(owner.record.exists())

    def test_doctor_failure_never_creates_ownership(self):
        owner = FakeLifecycle(self.root)
        with (
            mock.patch.object(
                configurator, "generate_agent_configuration", return_value=self.receipt
            ),
            mock.patch.object(
                starter.subprocess,
                "run",
                return_value=subprocess.CompletedProcess([], 9),
            ),
            self.assertRaisesRegex(starter.AgentStartupError, "msb doctor"),
        ):
            starter.start_agent(
                self.root,
                self.installation,
                transport=AgentTransport([self.online_page]),
                lifecycle_state=owner,
                repository=REPOSITORY,
                home=Path.home(),
            )
        self.assertIsNone(owner.launched)
        self.assertFalse(owner.record.exists())

    def test_registration_failure_stops_agent_and_removes_ownership(self):
        owner = FakeLifecycle(
            self.root, wait_error=lifecycle.LifecycleError("registration timed out")
        )

        with self.assertRaisesRegex(starter.AgentStartupError, "registration timed out"):
            self.start(owner, AgentTransport([{"items": [], "next_cursor": None}]))

        self.assertEqual(owner.shutdown_calls, 1)
        self.assertFalse(owner.record.exists())

    def test_spawn_failure_leaves_no_ownership_record(self):
        owner = FakeLifecycle(
            self.root, launch_error=lifecycle.LifecycleError("spawn rejected")
        )

        with self.assertRaisesRegex(starter.AgentStartupError, "spawn rejected"):
            self.start(owner, AgentTransport([self.online_page]))

        self.assertEqual(owner.shutdown_calls, 0)
        self.assertFalse(owner.record.exists())

    def test_wrong_registered_capability_fails_and_is_cleaned_up(self):
        page = json.loads(json.dumps(self.online_page))
        page["items"][0]["inventory"]["host_platform"]["os"] = "linux"
        owner = FakeLifecycle(self.root)

        with self.assertRaisesRegex(starter.AgentStartupError, "platform"):
            self.start(owner, AgentTransport([page]))

        self.assertEqual(owner.shutdown_calls, 1)
        self.assertFalse(owner.record.exists())

    def test_stale_online_record_cannot_satisfy_new_process_readiness(self):
        page = json.loads(json.dumps(self.online_page))
        page["items"][0]["last_seen_at_unix_ms"] = 1
        owner = FakeLifecycle(self.root)

        with self.assertRaisesRegex(starter.AgentStartupError, "did not become ready"):
            self.start(owner, AgentTransport([page]))

        self.assertEqual(owner.shutdown_calls, 1)
        self.assertFalse(owner.record.exists())


if __name__ == "__main__":
    unittest.main()
