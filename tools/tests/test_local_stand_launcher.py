"""Contract tests for the unified hybrid local-stand launcher."""

from __future__ import annotations

from contextlib import contextmanager, redirect_stderr, redirect_stdout
import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tempfile
import types
import unittest
from unittest import mock


REPOSITORY = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPOSITORY / "tools"))

import local_stand_launcher as launcher  # noqa: E402
import local_stand_lifecycle as lifecycle  # noqa: E402

requires_private_compose_state = unittest.skipUnless(os.name == "posix", "private Compose state requires POSIX ownership")


def compose_inventory(command, containers):
    """Render the selected Docker ps label columns for the supplied containers."""
    filters_one_off = "label=com.docker.compose.oneoff=False" in command
    includes_service = '(.Label "com.docker.compose.service")' in command[-1]
    includes_files = '(.Label "com.docker.compose.project.config_files")' in command[-1]
    rows = []
    for phase, service, directory, one_off, *files in containers:
        if one_off and filters_one_off:
            continue
        columns = [phase]
        if includes_service:
            columns.append(json.dumps(service))
        columns.append(json.dumps(str(directory)))
        if includes_files:
            columns.append(json.dumps(",".join(str(path) for path in files)))
        rows.append("\t".join(columns))
    return "\n".join(rows).encode()


def docker_without_volume_declarations(run):
    def docker(command, **kwargs):
        if command[-3:] == ["config", "--format", "json"]:
            files = [value for option, value in zip(command, command[1:]) if option == "--file"]
            kwargs["stdout"].write(json.dumps({"x-test-compose-files": files}).encode())
            return subprocess.CompletedProcess(command, 0)
        if model := kwargs.get("input"):
            files = json.loads(model)["x-test-compose-files"]
            start = command.index("--file")
            self_contained = command.index("--project-directory")
            command = [*command[:start], *(arg for file in files for arg in ("--file", file)),
                       *command[self_contained + 2:]]
        return run(command, **kwargs)

    return docker


class LocalStandTestDependencyTests(unittest.TestCase):
    @unittest.skipUnless(os.name == "posix", "private integration bundles require POSIX permissions")
    def test_compose_boundary_is_skipped_when_docker_is_not_on_path(self):
        with tempfile.TemporaryDirectory() as empty_path:
            result = subprocess.run(
                [sys.executable, "-m", "unittest", "-v",
                 "test_local_stand_launcher.LocalStandLauncherTests."
                 "test_integration_overlay_requires_private_configuration_without_docker",
                 "test_local_stand_launcher.LocalStandLauncherTests."
                 "test_integrations_use_a_private_socket_volume_shared_only_with_the_gateway"],
                cwd=REPOSITORY,
                env={**os.environ, "PATH": empty_path,
                     "PYTHONPATH": str(REPOSITORY / "tools/tests")},
                capture_output=True,
                text=True,
                timeout=30,
            )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("Ran 2 tests", result.stderr)
        self.assertIn("OK (skipped=1)", result.stderr)


class FakeOwner:
    def __init__(
        self,
        root: Path,
        disposition: lifecycle.StartDisposition = lifecycle.StartDisposition.STARTABLE,
    ):
        self.root = root.resolve()
        self.disposition = disposition

    def __enter__(self):  # type: ignore[no-untyped-def]
        return self

    def __exit__(self, *args):  # type: ignore[no-untyped-def]
        return None

    def reconcile_before_start(self, name: str):  # type: ignore[no-untyped-def]
        return self.disposition

    def log_path(self, name: str) -> Path:
        return self.root / "logs" / f"{name}.log"


class LocalStandLauncherTests(unittest.TestCase):
    def test_cli_reports_an_unqualified_guest_without_a_traceback(self):
        diagnostic = io.StringIO()
        with (
            mock.patch.object(launcher, "run", side_effect=launcher.guest_runtime.StageError(
                "repaired guest checksum mismatch"
            )),
            redirect_stderr(diagnostic),
        ):
            self.assertEqual(launcher.main(["up"]), 1)
        self.assertIn("repaired guest checksum mismatch", diagnostic.getvalue())
        self.assertNotIn("Traceback", diagnostic.getvalue())

    @unittest.skipUnless(os.name == "posix" and shutil.which("openssl"),"requires the real stand initializer")
    def test_up_connects_the_qualified_guest_producer_to_native_installation(self):
        import stage_microsandbox_agentd as guest_runtime
        installed = []
        produced = []
        def build_guest(architecture, output, **kwargs):
            self.assertEqual(architecture,"aarch64")
            output.parent.mkdir(parents=True,exist_ok=True)
            output.write_bytes(b"qualified external build fixture")
            produced.append(output)
            return output.resolve()
        def install(*args, **kwargs):
            installed.append(kwargs)
            raise RuntimeError("stop at native installation boundary")
        # Model the supported native host and stop at external installation;
        # orchestration, initialization and policy loading remain real.
        with (
            mock.patch.object(launcher.native_stager,"require_native_host"),
            mock.patch.object(guest_runtime,"stage_repaired_agentd",side_effect=build_guest),
            mock.patch.object(launcher.native_stager,"prepare_inputs"),
            mock.patch.object(launcher.native_stager,"install_native_bundle",side_effect=install),
            self.assertRaisesRegex(RuntimeError,"native installation boundary"),
        ):
            launcher.run(self.arguments("up"))
        self.assertNotIn("codex_plugin", installed[0])
        self.assertEqual(len(produced),1)
        self.assertEqual(installed[0]["guest_agent"],produced[0].resolve())

    def integration_configuration(self) -> Path:
        bundle = self.root / "config/integrations"
        bundle.mkdir(parents=True, mode=0o700)
        config = bundle / "server.toml"
        config.write_text('[integration_management]\npeer_uid=101\n')
        config.chmod(0o600)
        return config

    @unittest.skipUnless(os.name == "posix", "private integration bundles require POSIX permissions")
    def test_integration_overlay_requires_private_configuration_without_docker(self):
        config = self.integration_configuration()
        command = launcher._compose_command(self.root, "config", "--format", "json")
        self.assertIn(str(REPOSITORY / "deployment/local-stand/integrations.compose.yaml"), command)
        config.chmod(0o644)
        with self.assertRaises(launcher.LocalStandError):
            launcher._compose_command(self.root, "up")

    @unittest.skipUnless(os.name == "posix", "private integration bundles require POSIX permissions")
    @unittest.skipUnless(shutil.which("docker"), "Docker Compose is not installed")
    def test_integrations_use_a_private_socket_volume_shared_only_with_the_gateway(self):
        self.integration_configuration()
        command = launcher._compose_command(self.root, "config", "--format", "json")
        rendered = subprocess.run(command, env=launcher._compose_environment(self.root, 8443),
                                  check=True, capture_output=True, text=True)
        services = json.loads(rendered.stdout)["services"]
        readers = {name for name, service in services.items()
                   if any(v["target"] == "/run/octacity-management" for v in service.get("volumes", []))}
        self.assertEqual(readers, {"server", "gateway"})
        gateway_socket = next(v for v in services["gateway"]["volumes"] if v["target"] == "/run/octacity-management")
        self.assertTrue(gateway_socket["read_only"])
        self.assertEqual(services["gateway"]["ports"][0]["host_ip"], "127.0.0.1")
        self.assertEqual(services["server"]["command"], ["run", "/run/octacity-secrets/integration-server.toml"])

    @unittest.skipUnless(os.name == "posix", "private integration bundles require POSIX permissions")
    @unittest.skipUnless(shutil.which("docker"), "Docker Compose is not installed")
    def test_integration_restart_can_reapply_private_volume_permissions(self):
        self.integration_configuration()
        command = launcher._compose_command(self.root, "config", "--format", "json")
        rendered = subprocess.run(command, env=launcher._compose_environment(self.root, 8443),
                                  check=True, capture_output=True, text=True)
        server = json.loads(rendered.stdout)["services"]["server"]
        self.assertEqual(server["cap_drop"], ["ALL"])
        self.assertIn("FOWNER", server["cap_add"],
                      "startup must chmod retained directories already owned by the runtime UID")

    @unittest.skipUnless(os.name == "posix", "private integration bundles require POSIX permissions")
    @unittest.skipUnless(shutil.which("docker"), "Docker Compose is not installed")
    def test_integration_adapters_have_outbound_access_without_exposing_private_services(self):
        self.integration_configuration()
        command = launcher._compose_command(self.root, "config", "--format", "json")
        rendered = subprocess.run(command, env=launcher._compose_environment(self.root, 8443),
                                  check=True, capture_output=True, text=True)
        configuration = json.loads(rendered.stdout)
        networks = configuration["networks"]
        services = configuration["services"]
        self.assertTrue(
            any(not networks[name].get("internal", False)
                for name in services["server"]["networks"]),
            "installed adapters need outbound access to the approved provider service",
        )
        self.assertFalse(services["server"].get("ports"))
        for name in ("postgres", "minio", "minio-init"):
            self.assertTrue(all(networks[network].get("internal", False)
                                for network in services[name]["networks"]), name)
            self.assertFalse(services[name].get("ports"), name)

    def setUp(self) -> None:
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve() / "stand"

    def arguments(self, command: str, *extra: str):  # type: ignore[no-untyped-def]
        return launcher.parse_arguments((command, "--root", str(self.root), *extra))

    def test_invalid_issue_mcp_installation_is_rejected_before_stand_creation_without_private_output(self):
        readers = self.root.parent / "readers.json"
        readers.write_text('{"version":1,"readers":[{"private":"issue-reader-canary"}]}')
        readers.chmod(0o600)
        profiles = self.root.parent / "profiles.json"
        profiles.write_text('{"version":1,"projects":[],"codex":[]}')
        profiles.chmod(0o600)
        result = subprocess.run([sys.executable, str(REPOSITORY / "tools/local-stand"), "up",
            "--root", str(self.root), "--factory-profiles", str(profiles),
            "--factory-issue-mcp-readers", str(readers)], capture_output=True, text=True, timeout=5)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("Issue MCP installation is invalid", result.stderr)
        self.assertNotIn("issue-reader-canary", result.stdout + result.stderr)
        self.assertFalse(self.root.exists())

    def test_factory_update_preflight_validates_packaged_files_offline_without_durable_mounts(self):
        import local_stand_installation_update as updates

        (self.root / "config/server").mkdir(parents=True)
        (self.root / "secrets").mkdir()
        for name in ("object-access-key", "object-secret-key", "signing-key", "agent-enrollment-key", "cache-credential-key"):
            (self.root / "secrets" / name).write_text("private-canary")
        (self.root / "config/server/postgres-url").write_text("private-database-canary")
        (self.root / "config/server/factory-profiles.json").write_text('{"version":1,"projects":[],"codex":[]}')
        with mock.patch.object(updates.subprocess, "run", return_value=subprocess.CompletedProcess([], 0, "server configuration is valid", "")) as run:
            updates.validate_factory_installation(self.root, launcher.SERVER_IMAGE)
        command = run.call_args.args[0]
        self.assertEqual(command[:5], ["docker", "run", "--rm", "--network", "none"])
        self.assertIn("--read-only", command)
        self.assertEqual(command[-3:], [launcher.SERVER_IMAGE, "validate", "/run/octacity/server.toml"])
        self.assertNotIn("--volume", command)
        self.assertNotIn("--volumes-from", command)
        self.assertNotIn("private-canary", " ".join(command))
        self.assertLessEqual(run.call_args.kwargs["timeout"], 300)
        with mock.patch.object(updates.subprocess, "run", return_value=subprocess.CompletedProcess([], 1, "", "private-canary")):
            with self.assertRaisesRegex(RuntimeError, "rejected.*installation") as error:
                updates.validate_factory_installation(self.root, launcher.SERVER_IMAGE)
        self.assertNotIn("private-canary", str(error.exception))
        with mock.patch.object(updates.subprocess, "run", side_effect=[
            subprocess.TimeoutExpired("private-canary", 120),
            subprocess.CompletedProcess([], 0, "", ""),
        ]) as run:
            with self.assertRaisesRegex(RuntimeError, "preflight timed out") as error:
                updates.validate_factory_installation(self.root, launcher.SERVER_IMAGE)
            launch, cleanup = [call.args[0] for call in run.call_args_list]
            name = launch[launch.index("--name") + 1]
            self.assertTrue(name.startswith("octacity-factory-preflight-"))
            self.assertEqual(cleanup, ["docker", "rm", "--force", name])
            self.assertNotIn("private-canary", str(error.exception))
        self.assertFalse(list(self.root.glob(".factory-preflight-*")))

    @requires_private_compose_state
    def test_up_gives_a_slow_image_pull_and_service_start_separate_budgets(self):
        events: list[object] = []
        native = launcher.NativeInstallation(Path("/verified/native"), {"sources": {}})
        owner = FakeOwner(self.root)
        image_pull_seconds = 237
        service_start_seconds = 15

        def initialized(*args, **kwargs):  # type: ignore[no-untyped-def]
            events.append("initialize")
            return {}

        def prepare(*args, **kwargs):  # type: ignore[no-untyped-def]
            events.append("prepare-native")
            return native

        def configure(*args, **kwargs):  # type: ignore[no-untyped-def]
            events.append("configure-server")
            return {}

        def build(*args, **kwargs):  # type: ignore[no-untyped-def]
            events.append("build-images")

        def docker(command, *, timeout, **kwargs):
            nonlocal image_pull_seconds
            arguments = tuple(command[command.index(str(REPOSITORY / "compose.yaml")) + 1:])
            events.append(("compose", arguments))
            if arguments[0] == "pull":
                elapsed = image_pull_seconds
                image_pull_seconds = 0
            elif arguments[0] == "up":
                elapsed = image_pull_seconds + service_start_seconds
            else:
                elapsed = 0
            if elapsed > timeout:
                raise subprocess.TimeoutExpired(command, timeout)
            return subprocess.CompletedProcess(command, 0)

        def bootstrap(*args, **kwargs):  # type: ignore[no-untyped-def]
            events.append("bootstrap")
            return types.SimpleNamespace(state="enrolled")

        def start(*args, **kwargs):  # type: ignore[no-untyped-def]
            events.append("start-agent")
            return types.SimpleNamespace(state="registered", pid=4242)

        with (
            mock.patch.object(launcher.initializer, "initialize", side_effect=initialized),
            mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=owner),
            mock.patch.object(launcher, "_prepare_native_installation", side_effect=prepare),
            mock.patch.object(
                launcher.server_configurator,
                "generate_server_configuration",
                side_effect=configure,
            ),
            mock.patch.object(launcher, "_build_images", side_effect=build),
            mock.patch.object(launcher.subprocess, "run", side_effect=docker),
            mock.patch.object(launcher, "_save_startup_logs"),
            mock.patch.object(launcher, "_stop_halves"),
            mock.patch.object(launcher.bootstrapper, "bootstrap", side_effect=bootstrap),
            mock.patch.object(launcher.agent_starter, "start_agent", side_effect=start),
        ):
            receipt = launcher.run(self.arguments("up"))

        self.assertEqual(
            events,
            [
                "initialize",
                "prepare-native",
                "configure-server",
                "build-images",
                ("compose", ("config", "--quiet")),
                ("compose", ("pull", "--ignore-buildable")),
                (
                    "compose",
                    (
                        "up",
                        "--build",
                        "--pull",
                        "never",
                        "--detach",
                        "--wait",
                        "--wait-timeout",
                        "180",
                        "--remove-orphans",
                    ),
                ),
                "bootstrap",
                "start-agent",
            ],
        )
        self.assertEqual(receipt["state"], "running")
        self.assertEqual(receipt["agent_pid"], 4242)

    def test_connector_without_factory_profile_fails_before_creating_stand_state(self):
        connectors = self.root.parent / "connectors.json"
        with mock.patch.object(
            launcher.initializer, "initialize", side_effect=RuntimeError("stand state was mutated")
        ) as initialize:
            with self.assertRaisesRegex(launcher.LocalStandError, "connectors require.*profile"):
                launcher.run(self.arguments("up", "--factory-signal-connectors", str(connectors)))
        initialize.assert_not_called()
        self.assertFalse(self.root.exists())

    @requires_private_compose_state
    def test_source_only_up_installs_before_starting_without_factory_profiles_or_runtime(self):
        import factory_integrations
        events = []
        native = launcher.NativeInstallation(Path("/verified/native"), {"sources": {}})
        with (
            mock.patch.object(launcher.initializer, "initialize"),
            mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(self.root)),
            mock.patch.object(launcher, "_prepare_native_installation", return_value=native),
            mock.patch.object(launcher.server_configurator, "generate_server_configuration",
                              side_effect=lambda *a, **kw: events.append("configure")) as configure,
            mock.patch.object(launcher, "_build_images", side_effect=lambda *a: events.append("build")),
            mock.patch.object(factory_integrations, "install_repository",
                              side_effect=lambda *a: events.append("install-source")) as install,
            mock.patch.object(launcher, "_run_compose", side_effect=lambda root, port, args, **kw: events.append(args[0])),
            mock.patch.object(launcher.bootstrapper, "bootstrap", return_value=types.SimpleNamespace(state="enrolled")),
            mock.patch.object(launcher.agent_starter, "start_agent", return_value=types.SimpleNamespace(state="registered", pid=42)),
        ):
            receipt = launcher.run(self.arguments("up", "--github-repository", "Other/Issues"))
        self.assertEqual(receipt["state"], "running")
        self.assertEqual(events, ["configure", "build", "install-source", "config", "pull", "up"])
        install.assert_called_once_with(self.root, "Other/Issues")
        self.assertIsNone(configure.call_args.kwargs["factory_profiles"])
        self.assertIsNone(configure.call_args.kwargs["factory_runtime_bundle"])

    @unittest.skipUnless(os.name == "posix", "private Issue MCP bundles require POSIX ownership and modes")
    def test_explicit_factory_profiles_reach_server_configuration(self):
        profiles = self.root.parent / "profiles.json"
        connectors = self.root.parent / "connectors.json"
        delivery = self.root.parent / "delivery-installation"
        runtime = self.root.parent / "runtime-installation"
        readers = self.root.parent / "readers.json"
        readers.write_text('{"version":1,"readers":[]}')
        readers.chmod(0o600)
        arguments = self.arguments("up", "--factory-profiles", str(profiles),
                                   "--factory-signal-connectors", str(connectors),
                                   "--factory-delivery-bundle", str(delivery),
                                   "--factory-runtime-bundle", str(runtime),
                                   "--factory-issue-mcp-readers", str(readers))
        native = launcher.NativeInstallation(Path("/verified/native"), {"sources": {}})
        with (
            mock.patch.object(launcher.initializer, "initialize"),
            mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(self.root)),
            mock.patch.object(launcher, "_prepare_native_installation", return_value=native),
            mock.patch.object(launcher.server_configurator, "generate_server_configuration") as configure,
            mock.patch.object(launcher, "_build_images"),
            mock.patch.object(launcher.installation_update, "validate_factory_installation") as preflight,
            mock.patch.object(launcher, "_run_compose"),
            mock.patch.object(launcher.bootstrapper, "bootstrap", return_value=types.SimpleNamespace(state="enrolled")),
            mock.patch.object(launcher.agent_starter, "start_agent", return_value=types.SimpleNamespace(state="registered", pid=42)),
        ):
            launcher.run(arguments)
        self.assertEqual(configure.call_args.kwargs["factory_profiles"], profiles)
        self.assertEqual(configure.call_args.kwargs["factory_signal_connectors"], connectors)
        self.assertEqual(configure.call_args.kwargs["factory_delivery_bundle"], delivery)
        self.assertEqual(configure.call_args.kwargs["factory_runtime_bundle"], runtime)
        self.assertEqual(configure.call_args.kwargs["factory_issue_mcp_readers"], readers)
        preflight.assert_called_once_with(self.root.resolve(), launcher.SERVER_IMAGE)

    def test_running_default_stand_does_not_ignore_requested_factory_installation(self):
        profiles = self.root.parent / "profiles.json"
        native = launcher.NativeInstallation(Path("/verified/native"), {"sources": {}})
        with (
            mock.patch.object(launcher.initializer, "initialize"),
            mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(self.root, lifecycle.StartDisposition.ALREADY_RUNNING)),
            mock.patch.object(launcher, "_prepare_native_installation", return_value=native),
            mock.patch.object(
                launcher.server_configurator, "generate_server_configuration",
                side_effect=launcher.server_configurator.ServerConfigurationError("Factory mode change requires reset"),
            ) as configure,
            mock.patch.object(launcher, "_run_compose") as compose,
            mock.patch.object(launcher, "_build_images") as build,
            mock.patch.object(launcher.agent_starter, "start_agent") as start,
        ):
            with self.assertRaisesRegex(launcher.server_configurator.ServerConfigurationError, "Factory.*reset"):
                launcher.run(self.arguments("up", "--factory-profiles", str(profiles)))
        self.assertEqual(configure.call_args.kwargs["factory_profiles"], profiles)
        compose.assert_not_called()
        build.assert_not_called()
        start.assert_not_called()

    def test_invalid_factory_agent_profile_fails_before_any_lifecycle_mutation(self):
        policy = self.root.parent / "invalid-agent-policy.toml"
        policy.write_text('version = 1\nprivate_canary = "do-not-disclose"\n')
        policy.chmod(0o600)
        with (
            mock.patch.object(launcher.initializer, "initialize") as initialize,
            mock.patch.object(launcher, "_prepare_native_installation") as native,
            mock.patch.object(launcher, "_run_compose") as compose,
            mock.patch.object(launcher.agent_starter, "start_agent") as start,
        ):
            with self.assertRaisesRegex(launcher.LocalStandError, "Factory Agent profile is invalid") as error:
                launcher.run(self.arguments("up", "--factory-agent-profile", str(policy)))
        self.assertNotIn("do-not-disclose", str(error.exception))
        initialize.assert_not_called()
        native.assert_not_called()
        compose.assert_not_called()
        start.assert_not_called()

    def test_factory_agent_preflight_failure_prevents_compose_enrollment_and_agent_start(self):
        policy = self.root.parent / "policy.toml"
        native = launcher.NativeInstallation(Path("/verified/native"), {"sources": {}})
        with (
            mock.patch.object(launcher.agent_configurator, "read_factory_agent_profile", return_value={}),
            mock.patch.object(launcher.initializer, "initialize"),
            mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(self.root)),
            mock.patch.object(launcher, "_prepare_native_installation", return_value=native),
            mock.patch.object(launcher.agent_configurator, "preflight_factory_agent_profile", create=True,
                              side_effect=launcher.agent_configurator.AgentConfigurationError("Factory Agent preflight failed")) as preflight,
            mock.patch.object(launcher, "_build_images") as build,
            mock.patch.object(launcher, "_run_compose") as compose,
            mock.patch.object(launcher.bootstrapper, "bootstrap") as bootstrap,
            mock.patch.object(launcher.agent_starter, "start_agent") as start,
            mock.patch.object(launcher.server_configurator, "generate_server_configuration"),
        ):
            with self.assertRaisesRegex(launcher.LocalStandError, "Factory Agent preflight failed"):
                launcher.run(self.arguments("up", "--factory-agent-profile", str(policy)))
        preflight.assert_called_once()
        build.assert_not_called()
        compose.assert_not_called()
        bootstrap.assert_not_called()
        start.assert_not_called()

    def test_installed_factory_agent_requires_explicit_policy_on_repeated_up(self):
        installed = self.root / "config/factory-agent-profile.toml"
        installed.parent.mkdir(parents=True)
        installed.write_text("version = 1\n")
        installed.chmod(0o600)
        with (
            mock.patch.object(launcher.initializer, "initialize") as initialize,
            mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(self.root)),
            mock.patch.object(launcher, "_prepare_native_installation"),
            mock.patch.object(launcher, "_run_compose") as compose,
            mock.patch.object(launcher.bootstrapper, "bootstrap"),
            mock.patch.object(launcher.agent_starter, "start_agent"),
            mock.patch.object(launcher.server_configurator, "generate_server_configuration"),
            mock.patch.object(launcher, "_build_images"),
        ):
            with self.assertRaisesRegex(launcher.LocalStandError, "factory-agent-profile"):
                launcher.run(self.arguments("up"))
        initialize.assert_not_called()
        compose.assert_not_called()

    @unittest.skipUnless(os.name == "posix", "private Factory bundles require POSIX ownership and modes")
    def test_all_compose_operations_reuse_only_an_installed_private_factory_bundle(self):
        profile = self.root / "config/server/factory-profiles.json"
        profile.parent.mkdir(parents=True)
        with mock.patch.object(launcher.subprocess, "run", return_value=subprocess.CompletedProcess([], 0)) as run:
            launcher._run_compose(self.root, 8443, ("status",))
        self.assertEqual(run.call_args.args[0].count("--file"), 1)
        profile.write_text('{"version":1}\n')
        profile.chmod(0o600)
        for operation in ("up", "down", "ps", "logs"):
            with self.subTest(operation=operation):
                with mock.patch.object(launcher.subprocess, "run", return_value=subprocess.CompletedProcess([], 0)) as run:
                    launcher._run_compose(self.root, 8443, (operation,))
                command = run.call_args.args[0]
                self.assertEqual(command.count("--file"), 2)
                self.assertIn(str(REPOSITORY / "deployment/local-stand/factory.compose.yaml"), command)
        profile.chmod(0o644)
        with mock.patch.object(launcher.subprocess, "run", return_value=subprocess.CompletedProcess([], 0)) as run:
            with self.assertRaises(launcher.LocalStandError):
                launcher._run_compose(self.root, 8443, ("up",))
        self.assertTrue(all(call.args[0][:2] == ["docker", "ps"] for call in run.call_args_list))

    @unittest.skipUnless(os.name == "posix", "native staging uses private POSIX state")
    def test_native_installation_and_image_verification_share_the_captured_commit(self):
        from local_stand_build_inputs import git_revision
        from tools.tests.stand_git_fixture import git, ui_build_repository

        checkout = self.root.parent / "checkout"
        ui_build_repository(checkout)
        policy = checkout / "deployment/local-stand"
        allowlist = policy / "staging-allowlist.json"
        allowlist.write_bytes(launcher.ALLOWLIST.read_bytes())
        for path in (launcher.AGENT_FIXTURE, launcher.SERVER_FIXTURE):
            staged = checkout / path.relative_to(launcher.REPOSITORY)
            staged.parent.mkdir(parents=True, exist_ok=True)
            staged.write_bytes(path.read_bytes())
        # Native fetching is replaced at the artifact boundary below.
        repair = checkout / "config/runtime/microsandbox-agentd-v1"
        repair.mkdir(parents=True)
        (repair / "SHA256SUMS").write_text("fixture")
        git(checkout, "add", ".")
        git(checkout, "commit", "-qm", "native inputs")
        committed = git_revision(checkout)
        node_pin = checkout / "ui/.node-version"
        expected_node = node_pin.read_text().strip()
        node_pin.write_text("0.0.0\n")

        def finish_native(*args, **kwargs):
            git(checkout, "commit", "-qam", "checkout changed during installation")
            return self.root / "native"

        with (
            mock.patch.object(launcher, "REPOSITORY", checkout),
            mock.patch.object(launcher, "MANIFEST", policy / "inputs.json"),
            mock.patch.object(launcher, "ALLOWLIST", allowlist),
            mock.patch.object(launcher, "AGENT_FIXTURE", policy / "fixtures/agent.toml.in"),
            mock.patch.object(launcher, "SERVER_FIXTURE", policy / "fixtures/server.toml"),
            mock.patch.object(launcher.native_stager, "require_native_host"),
            mock.patch.object(launcher.native_stager, "prepare_inputs"),
            mock.patch.object(launcher.native_stager, "install_native_bundle", side_effect=finish_native),
            mock.patch.object(launcher.guest_runtime, "stage_repaired_agentd"),
            mock.patch.object(launcher.server_builder, "verify_image") as server,
            mock.patch.object(launcher.gateway_builder, "verify_image") as gateway,
            mock.patch.object(launcher.minio_builder, "image_is_current", return_value=True),
        ):
            native = launcher._prepare_native_installation(self.root)
            launcher._build_images(native)
        self.assertNotEqual(git_revision(checkout), committed)
        self.assertEqual(server.call_args.args[-1], committed)
        self.assertEqual(gateway.call_args.args[2:4], (committed, expected_node))

    @requires_private_compose_state
    def test_compose_lifecycle_uses_the_started_snapshot_after_checkout_changes(self):
        import factory_local_stand as factory
        from tools.tests.stand_git_fixture import git, init_git_repository

        checkout = self.root.parent / "checkout"
        checkout.mkdir()
        init_git_repository(checkout)
        compose = checkout / "compose.yaml"
        deployment = checkout / "deployment/local-stand"
        deployment.mkdir(parents=True)
        overlay = deployment / "factory.compose.yaml"
        integration = deployment / "integrations.compose.yaml"
        mcp = deployment / "factory-mcp.conf"
        pinned = {
            compose: b"services: {minio: {image: committed}}",
            overlay: b"services: {gateway: {}}",
            integration: b"services: {server: {}}",
            mcp: b"# committed gateway configuration",
        }
        for path, contents in pinned.items():
            path.write_bytes(contents)
        git(checkout, "add", ".")
        git(checkout, "commit", "-qm", "compose inputs")
        native = launcher.NativeInstallation(self.root / "native", {}, launcher.BuildSnapshot.capture(checkout))
        for path in pinned:
            path.write_text("# checkout changed")

        self.root.mkdir(mode=0o700)
        original_run = subprocess.run
        invocations = []

        def capture(command, **kwargs):
            if command[:2] == ["docker", "ps"]:
                return subprocess.CompletedProcess(command, 0)
            if command[:3] == ["docker", "volume", "ls"]:
                return subprocess.CompletedProcess(command, 0)
            if command[:2] != ["docker", "compose"]:
                self.assertNotEqual(command[0], "docker", f"Unexpected Docker command: {command}")
                return original_run(command, **kwargs)
            files = [Path(command[index + 1]) for index, value in enumerate(command) if value == "--file"]
            if command[-2:] == ["config", "--quiet"] and files[0].read_bytes() != pinned[compose]:
                raise subprocess.CalledProcessError(1, command)
            prepared_mcp = files[0].parent / mcp.relative_to(checkout)
            invocations.append((command, [path.read_bytes() for path in files], prepared_mcp.read_bytes()))
            return subprocess.CompletedProcess(command, 0)

        def configure(*args, **kwargs):
            for name in ("config/server/factory-profiles.json", "config/integrations/server.toml"):
                path = self.root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(b"fixture")
                path.chmod(0o600)

        with (
            mock.patch.object(launcher, "REPOSITORY", checkout),
            mock.patch.object(launcher.initializer, "initialize"),
            mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(self.root)),
            mock.patch.object(launcher.server_configurator, "generate_server_configuration", side_effect=configure),
            mock.patch.object(launcher, "_build_images"),
            mock.patch.object(launcher.bootstrapper, "bootstrap", return_value=types.SimpleNamespace(state="enrolled")),
            mock.patch.object(launcher.agent_starter, "start_agent", return_value=types.SimpleNamespace(state="registered", pid=123)),
            mock.patch.object(launcher, "_shutdown_agent", return_value=lifecycle.ShutdownDisposition.GRACEFUL),
            mock.patch.object(launcher, "_remove_microsandbox_state"),
            mock.patch.object(launcher.subprocess, "run", side_effect=docker_without_volume_declarations(capture)),
            redirect_stdout(io.StringIO()),
        ):
            launcher.up(self.arguments("up"), native=native)
            factory._prepare_bootstrap_services(self.root, native)
            git(checkout, "commit", "-qam", "new checkout")
            candidate = launcher.NativeInstallation(self.root / "candidate", {}, launcher.BuildSnapshot.capture(checkout))
            with mock.patch.object(launcher, "_build_images", side_effect=launcher.LocalStandError("candidate failed")):
                with self.assertRaisesRegex(launcher.LocalStandError, "candidate failed"):
                    launcher.up(self.arguments("up"), native=candidate)
            with self.assertRaises(subprocess.CalledProcessError):
                factory._prepare_bootstrap_services(self.root, candidate)

            (self.root / "config/integrations/server.toml").unlink()
            launcher.run(self.arguments("status"))
            launcher.run(self.arguments("logs"))
            launcher.run(self.arguments("down"))
            self.assertTrue(self.root.is_dir())
            launcher.run(self.arguments("reset", "--confirm", launcher.RESET_CONFIRMATION))
            self.assertFalse(self.root.exists())

        self.assertEqual(len(invocations), 12)
        for _, compose_files, mcp_contents in invocations:
            self.assertEqual(compose_files, [pinned[compose], pinned[overlay], pinned[integration]])
            self.assertEqual(mcp_contents, pinned[mcp])
        self.assertIn("ps", invocations[-4][0])
        self.assertIn("logs", invocations[-3][0])
        self.assertNotIn("--volumes", invocations[-2][0])
        self.assertIn("--volumes", invocations[-1][0])

    @requires_private_compose_state
    def test_existing_stand_uses_the_compose_snapshot_of_its_installed_agent(self):
        self.root.mkdir(mode=0o700)
        installed_revision = "a" * 40
        prepared_revision = "b" * 40
        installations = self.root / "native-installations"
        installations.mkdir(mode=0o700)
        native = installations / "agent"
        native.mkdir(mode=0o700)
        manifest = native / "installation-manifest.json"
        manifest.write_text(json.dumps({"agent_revision": installed_revision}))
        manifest.chmod(0o600)
        config = self.root / "config/agent.toml"
        config.parent.mkdir(mode=0o700)
        config.write_text(f'octa_release_root = {json.dumps(str(native / "octa"))}\n')
        config.chmod(0o600)
        for revision in (installed_revision, prepared_revision):
            saved = self.root / "compose-inputs" / revision
            saved.mkdir(parents=True, mode=0o700)
            (saved / "compose.yaml").write_text(f"# {revision}")
        (self.root / "compose-inputs").chmod(0o700)

        with (
            mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(self.root)),
            mock.patch.object(launcher.subprocess, "run", return_value=subprocess.CompletedProcess([], 0, "")) as run,
        ):
            self.assertEqual(launcher.run(self.arguments("status"))["state"], "stopped")

        command = run.call_args.args[0]
        self.assertEqual(Path(command[command.index("--file") + 1]).read_text(), f"# {installed_revision}")

    @requires_private_compose_state
    def test_failed_start_preserves_the_previous_active_compose_revision(self):
        import factory_local_stand as factory

        for failure in ("up", "agent", "bootstrap-probe", "first-start", "first-build", "legacy-checkout", "revision-only"):
            with self.subTest(failure=failure):
                root = self.root.parent / failure
                parent = root / "compose-inputs"
                old, candidate = parent / ("a" * 40), parent / ("b" * 40)
                current = self.root.parent / f"checkout-{failure}"
                original = self.root.parent / "original-checkout"
                for directory in (root, parent, current):
                    launcher.state.ensure_private_directory(directory)
                first_start = failure in ("first-start", "first-build")
                has_receipt = not first_start and failure != "legacy-checkout"
                previous_source = current if first_start else old
                if failure == "legacy-checkout":
                    previous_source = original
                launcher.state.ensure_private_directory(previous_source)
                for directory in (previous_source, current):
                    (directory / "compose.yaml").write_text("services: {}\n")
                receipt = parent / "active-revision"
                previous = (old.name + "\n").encode()
                if has_receipt:
                    launcher.state.publish_exclusive_private_file(receipt, previous)
                selection = []
                containers = []
                previous_files = [previous_source / "compose.yaml"]
                if failure in ("legacy-checkout", "revision-only"):
                    overlay = previous_source / "deployment/local-stand/factory.compose.yaml"
                    overlay.parent.mkdir(parents=True)
                    overlay.write_text("services: {}\n")
                    previous_files.append(overlay)
                    containers.append(("running", "gateway", previous_source, False, *previous_files))

                def docker(command, **kwargs):
                    if command[:2] == ["docker", "ps"]:
                        kwargs["stdout"].write(compose_inventory(command, containers))
                    if "up" in command and failure in ("up", "first-start", "legacy-checkout", "revision-only"):
                        raise subprocess.CalledProcessError(1, command)
                    if "down" in command:
                        containers.clear()
                    if "--entrypoint" in command and failure == "bootstrap-probe":
                        raise subprocess.CalledProcessError(1, command)
                    if "ps" in command and command[:2] == ["docker", "compose"]:
                        selection.append([Path(path) for option, path in zip(command, command[1:]) if option == "--file"])
                    return subprocess.CompletedProcess(command, 0)

                for relative in (*launcher.COMPOSE_YAML_PATHS[1:], launcher.FACTORY_MCP_PATH):
                    source = current / relative
                    source.parent.mkdir(parents=True, exist_ok=True)
                    source.write_text("fixture\n")
                snapshot = types.SimpleNamespace(repository=current, revision=candidate.name,
                                                 read_bytes=lambda path: path.read_bytes())
                native = launcher.NativeInstallation(root / "native", {}, snapshot)
                build_failure = launcher.LocalStandError("build failed") if failure == "first-build" else None
                with (
                    mock.patch("local_stand_rust_caches.reclaim_rust_caches"),
                    mock.patch("local_stand_test_environments.reclaim_test_caches"),
                    mock.patch.object(launcher, "REPOSITORY", current),
                    mock.patch.object(launcher.initializer, "initialize"),
                    mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(root)),
                    mock.patch.object(launcher.server_configurator, "generate_server_configuration"),
                    mock.patch.object(launcher, "_build_images", side_effect=build_failure),
                    mock.patch.object(launcher.bootstrapper, "bootstrap", return_value=types.SimpleNamespace(state="ready")),
                    mock.patch.object(launcher.agent_starter, "start_agent", side_effect=launcher.LocalStandError("agent failed")),
                    mock.patch.object(launcher, "_shutdown_agent", return_value=lifecycle.ShutdownDisposition.ALREADY_STOPPED),
                    mock.patch.object(launcher.subprocess, "run", side_effect=docker),
                    redirect_stderr(io.StringIO()),
                ):
                    if failure == "bootstrap-probe":
                        with self.assertRaises(subprocess.CalledProcessError):
                            factory._prepare_bootstrap_services(root, native)
                    else:
                        with self.assertRaisesRegex((launcher.LocalStandError, subprocess.CalledProcessError),
                                                    "agent failed|build failed|non-zero exit status"):
                            launcher.up(launcher.parse_arguments(("up", "--root", str(root))), native=native)
                    if has_receipt and failure != "revision-only":
                        self.assertEqual(receipt.read_bytes(), previous)
                    launcher.run(launcher.parse_arguments(("status", "--root", str(root))))
                    self.assertEqual(selection, [previous_files])
                    if first_start:
                        self.assertFalse(receipt.exists())

    @requires_private_compose_state
    def test_legacy_compose_recovers_from_running_services_without_agent_configuration(self):
        for agent_config in (None, "invalid = ["):
            with self.subTest(agent_config=agent_config):
                root = self.root.parent / ("missing-agent" if agent_config is None else "broken-agent")
                launcher.state.ensure_private_directory(root)
                saved = root / "compose-inputs" / ("a" * 40)
                other = saved.with_name("b" * 40)
                for directory in (saved, other):
                    launcher.state.ensure_private_directory(directory.parent)
                    launcher.state.ensure_private_directory(directory)
                    (directory / "compose.yaml").write_text(f"# {directory.name}\n")
                if agent_config is not None:
                    launcher.state.ensure_private_directory(root / "config")
                    launcher.state.publish_exclusive_private_file(root / "config/agent.toml", agent_config.encode())
                invocations = []
                containers = [
                    ("exited", "gateway", other, False),
                    ("running", "gateway", saved, False),
                    ("running", "server", self.root / "compose-inputs" / other.name, False),
                ]

                def capture(command, **kwargs):
                    if command[:2] == ["docker", "ps"]:
                        self.assertIn(f"label=com.docker.compose.project={launcher.PROJECT_NAME}", command)
                        kwargs["stdout"].write(compose_inventory(command, containers))
                    elif command[:2] == ["docker", "compose"]:
                        invocations.append(command)
                        if "down" in command:
                            containers.clear()
                    return subprocess.CompletedProcess(command, 0)

                with (
                    mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(root)),
                    mock.patch.object(launcher, "_shutdown_agent", return_value=lifecycle.ShutdownDisposition.ALREADY_STOPPED),
                    mock.patch.object(launcher, "_remove_microsandbox_state"),
                    mock.patch.object(launcher.subprocess, "run", side_effect=docker_without_volume_declarations(capture)),
                    redirect_stdout(io.StringIO()),
                ):
                    for command, options in (("status", ()), ("logs", ()), ("down", ()),
                                             ("reset", ("--confirm", launcher.RESET_CONFIRMATION))):
                        launcher.run(launcher.parse_arguments((command, "--root", str(root), *options)))

                self.assertEqual(len(invocations), 7)
                self.assertEqual(invocations[0][-2:], ["config", "--quiet"])
                files = [Path(command[command.index("--file") + 1]) for command in invocations]
                self.assertEqual(files[:3], [saved / "compose.yaml"] * 3)
                for cleanup in (files[3:5], files[5:]):
                    self.assertCountEqual(cleanup, [saved / "compose.yaml", other / "compose.yaml"])

    @requires_private_compose_state
    def test_up_replaces_unusable_previous_compose_metadata(self):
        for problem in ("missing-checkout", "invalid-receipt", "factory-update", "factory-bad-yaml", "factory-missing-overlay"):
            with self.subTest(problem=problem):
                root = self.root.parent / problem
                parent = root / "compose-inputs"
                for directory in (root, parent):
                    launcher.state.ensure_private_directory(directory)
                previous = root.parent / "removed-checkout"
                receipt = parent / "active-revision"
                broken_files = problem in ("factory-bad-yaml", "factory-missing-overlay")
                if broken_files:
                    old = parent / ("a" * 40)
                    launcher.state.ensure_private_directory(old)
                    (old / "compose.yaml").write_text("services: [\n" if problem == "factory-bad-yaml" else "services: {}\n")
                    files = ["compose.yaml"]
                    if problem == "factory-missing-overlay":
                        files.append("deployment/local-stand/integrations.compose.yaml")
                    contents = {"schema_version": 1, "source": old.name, "files": files}
                    launcher.state.publish_exclusive_private_file(receipt, json.dumps(contents).encode())
                elif problem != "missing-checkout":
                    launcher.state.publish_exclusive_private_file(receipt, b"\xff")
                snapshot = types.SimpleNamespace(repository=REPOSITORY, revision="b" * 40,
                                                 read_bytes=lambda path: b"services: {}\n")
                native = launcher.NativeInstallation(root / "native", {}, snapshot)
                started = []
                stopped = []

                def docker(command, **kwargs):
                    if command[:2] == ["docker", "ps"]:
                        containers = [("running", "gateway", previous, False, previous / "compose.yaml")]
                        kwargs["stdout"].write(compose_inventory(command, containers))
                    if broken_files and str(old / "compose.yaml") in command:
                        raise subprocess.CalledProcessError(1, command)
                    if "up" in command:
                        started.append(Path(command[command.index("--file") + 1]))
                    if "down" in command:
                        stopped.append(Path(command[command.index("--file") + 1]))
                    return subprocess.CompletedProcess(command, 0)

                @contextmanager
                def update(*args, stop, **kwargs):
                    stop()
                    yield

                arguments = ["up", "--root", str(root)]
                if problem.startswith("factory-"):
                    arguments.extend(("--update-factory-installation", "--factory-profiles", "profiles.json",
                                      "--factory-agent-profile", "agent.toml"))
                with (
                    mock.patch("local_stand_rust_caches.reclaim_rust_caches"),
                    mock.patch("local_stand_test_environments.reclaim_test_caches"),
                    mock.patch.object(launcher.initializer, "initialize"),
                    mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(root)),
                    mock.patch.object(launcher.server_configurator, "generate_server_configuration"),
                    mock.patch.object(launcher.agent_configurator, "read_factory_agent_profile"),
                    mock.patch.object(launcher.installation_update, "factory_installation_update", side_effect=update),
                    mock.patch.object(launcher, "_shutdown_agent", return_value=lifecycle.ShutdownDisposition.ALREADY_STOPPED),
                    mock.patch.object(launcher, "_build_images"),
                    mock.patch.object(launcher.bootstrapper, "bootstrap", return_value=types.SimpleNamespace(state="ready")),
                    mock.patch.object(launcher.agent_starter, "start_agent", return_value=types.SimpleNamespace(state="ready", pid=1)),
                    mock.patch.object(launcher.subprocess, "run", side_effect=docker),
                    redirect_stderr(io.StringIO()),
                ):
                    result = launcher.up(launcher.parse_arguments(arguments), native=native)

                self.assertEqual(result["state"], "running")
                self.assertEqual(started, [parent / snapshot.revision / "compose.yaml"])
                if problem.startswith("factory-"):
                    self.assertEqual(stopped, started)
                self.assertEqual(json.loads(receipt.read_text())["source"], snapshot.revision)

    @requires_private_compose_state
    def test_down_and_reset_clean_unconfirmed_compose_resources_without_activating_them(self):
        for previous_source in ("absent", "unrecorded-snapshot", "previous-revision", "same-revision"):
            with self.subTest(previous_source=previous_source):
                root = self.root.parent / f"failed-start-{previous_source}"
                parent = root / "compose-inputs"
                failed, active = parent / ("b" * 40), parent / ("a" * 40)
                if previous_source == "same-revision":
                    active = failed
                already_active = previous_source in ("previous-revision", "same-revision")
                directories = (root, parent, failed, active) if previous_source in (
                    "unrecorded-snapshot", "previous-revision"
                ) else (root, parent, failed)
                for directory in directories:
                    launcher.state.ensure_private_directory(directory)
                for directory in directories[2:]:
                    (directory / "compose.yaml").write_text("services: {}\n")
                overlay = failed / "deployment/local-stand/integrations.compose.yaml"
                overlay.parent.mkdir(parents=True)
                overlay.write_text("services: {}\n")
                files = [failed / "compose.yaml", overlay]
                launcher.state.publish_exclusive_private_file(parent / f"{failed.name}.start-record-required", b"1\n")
                receipt = parent / "active-revision"
                previous = {"schema_version": 1, "source": active.name, "files": ["compose.yaml"]}
                if already_active:
                    launcher.state.publish_exclusive_private_file(receipt, json.dumps(previous).encode())
                containers = [("created", "gateway", failed, False, *files)]
                resource_removals = []

                def docker(command, **kwargs):
                    if command[:2] == ["docker", "ps"]:
                        kwargs["stdout"].write(compose_inventory(command, containers))
                    if "down" in command:
                        selected = [Path(path) for option, path in zip(command, command[1:]) if option == "--file"]
                        resource_removals.append((selected, "--volumes" in command))
                        containers.clear()
                    return subprocess.CompletedProcess(command, 0)

                with (
                    mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(root)),
                    mock.patch.object(launcher, "_shutdown_agent", return_value=lifecycle.ShutdownDisposition.ALREADY_STOPPED),
                    mock.patch.object(launcher, "_remove_microsandbox_state"),
                    mock.patch.object(launcher.subprocess, "run", side_effect=docker_without_volume_declarations(docker)),
                    redirect_stdout(io.StringIO()),
                ):
                    launcher.run(launcher.parse_arguments(("down", "--root", str(root))))
                    self.assertIn((files, False), resource_removals)
                    self.assertEqual(receipt.exists(), already_active)
                    if already_active:
                        self.assertEqual(json.loads(receipt.read_text()), previous)
                    launcher.run(launcher.parse_arguments(("reset", "--root", str(root), "--confirm", launcher.RESET_CONFIRMATION)))
                    self.assertIn((files, True), resource_removals)
                    if already_active:
                        self.assertIn(([active / "compose.yaml"], True), resource_removals)
                    self.assertFalse(root.exists())

    @requires_private_compose_state
    def test_compose_cleanup_attempts_usable_inputs_even_when_another_selection_is_broken(self):
        for problem in ("active-record", "attempt-record", "attempt-yaml"):
            with self.subTest(problem=problem):
                root = self.root.parent / f"broken-{problem}"
                parent = root / "compose-inputs"
                active, attempted = parent / ("a" * 40), parent / ("b" * 40)
                receipts = {}
                for directory in (root, parent, active, attempted):
                    launcher.state.ensure_private_directory(directory)
                for directory, name, corrupted in (
                    (active, "active-revision", problem == "active-record"),
                    (attempted, "last-start-attempt", problem == "attempt-record"),
                ):
                    (directory / "compose.yaml").write_text("services: {}\n")
                    document = {"schema_version": 1, "source": directory.name, "files": ["compose.yaml"]}
                    contents = b"\xff" if corrupted else json.dumps(document).encode()
                    receipt = parent / name
                    launcher.state.publish_exclusive_private_file(receipt, contents)
                    receipts[receipt] = contents
                stopped = []

                def docker(command, **kwargs):
                    if command[-3:] == ["config", "--format", "json"]:
                        directory = Path(command[command.index("--file") + 1]).parent
                        if problem == "attempt-yaml" and directory == attempted:
                            raise subprocess.CalledProcessError(1, command)
                        kwargs["stdout"].write(b"{}")
                    elif "down" in command:
                        directory = Path(command[command.index("--file") + 1]).parent
                        self.assertNotIn("--volumes", command)
                        stopped.append(directory)
                        if problem == "attempt-yaml" and directory == attempted:
                            raise subprocess.CalledProcessError(1, command)
                    return subprocess.CompletedProcess(command, 0)

                with (
                    mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(root)),
                    mock.patch.object(launcher, "_shutdown_agent", return_value=lifecycle.ShutdownDisposition.ALREADY_STOPPED),
                    mock.patch.object(launcher.subprocess, "run", side_effect=docker),
                    redirect_stdout(io.StringIO()),
                ):
                    with self.assertRaises(launcher.LocalStandError):
                        launcher.run(launcher.parse_arguments(("reset", "--root", str(root), "--confirm", launcher.RESET_CONFIRMATION)))

                expected = {
                    "active-record": [attempted],
                    "attempt-record": [active],
                    "attempt-yaml": [attempted, active],
                }
                self.assertEqual(stopped, expected[problem])
                self.assertEqual({receipt: receipt.read_bytes() for receipt in receipts}, receipts)

    @requires_private_compose_state
    def test_reset_retains_every_start_attempt_including_the_old_record_and_overlay_changes(self):
        parent = self.root / "compose-inputs"
        legacy, active = parent / ("a" * 40), parent / ("d" * 40)
        successful_revision = "e" * 40
        for directory in (self.root, parent, legacy, active):
            launcher.state.ensure_private_directory(directory)
        (legacy / "compose.yaml").write_text("services: {}\n")
        previous = {"schema_version": 1, "source": legacy.name, "files": ["compose.yaml"]}
        launcher.state.publish_exclusive_private_file(parent / "last-start-attempt", json.dumps(previous).encode())
        active_files = (active / "compose.yaml", active / "deployment/local-stand/factory.compose.yaml")
        for path in active_files:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("services: {}\n")
        previous_active = {"schema_version": 1, "source": active.name,
                           "files": [str(path.relative_to(active)) for path in active_files]}
        receipt = parent / "active-revision"
        launcher.state.publish_exclusive_private_file(receipt, json.dumps(previous_active).encode())
        history = parent / "start-attempts"
        launcher.state.ensure_private_directory(history)
        digest = hashlib.sha256((json.dumps(previous_active) + "\n").encode()).hexdigest()
        launcher.state.publish_exclusive_private_file(history / f"{digest}.json", b"\xff")
        attempted = []
        removed = []
        containers = []
        labelled = []

        def add_old_container(revision, service):
            old = parent / revision
            launcher.state.ensure_private_directory(old)
            (old / "compose.yaml").write_text("services: {}\n")
            launcher.state.publish_exclusive_private_file(parent / f"{revision}.start-record-required", b"1\n")
            paths = (old / "compose.yaml",)
            labelled.append(paths)
            containers.append(("exited", service, old, False, *paths))

        def docker(command, **kwargs):
            if command[:2] == ["docker", "ps"]:
                kwargs["stdout"].write(compose_inventory(command, containers))
            if command[:2] == ["docker", "compose"]:
                files = tuple(Path(path) for option, path in zip(command, command[1:]) if option == "--file")
                if "up" in command:
                    attempted.append(files)
                    if "--remove-orphans" in command:
                        containers.clear()
                    if files[0].parent.name != successful_revision:
                        raise subprocess.CalledProcessError(1, command)
                if "down" in command and "--volumes" in command:
                    removed.append(files)
                    containers.clear()
            return subprocess.CompletedProcess(command, 0)

        with (
            mock.patch("local_stand_rust_caches.reclaim_rust_caches"),
            mock.patch("local_stand_test_environments.reclaim_test_caches"),
            mock.patch.object(launcher.initializer, "initialize"),
            mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(self.root)),
            mock.patch.object(launcher.server_configurator, "generate_server_configuration"),
            mock.patch.object(launcher, "_build_images"),
            mock.patch.object(launcher.bootstrapper, "bootstrap", return_value=types.SimpleNamespace(state="ready")),
            mock.patch.object(launcher.agent_starter, "start_agent", return_value=types.SimpleNamespace(state="ready", pid=42)),
            mock.patch.object(launcher, "_shutdown_agent", return_value=lifecycle.ShutdownDisposition.ALREADY_STOPPED),
            mock.patch.object(launcher, "_remove_microsandbox_state"),
            mock.patch.object(launcher.subprocess, "run", side_effect=docker_without_volume_declarations(docker)),
            redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()),
        ):
            add_old_container("2" * 40, "gateway")
            for revision, use_overlay in (("b" * 40, False), ("c" * 40, False), ("c" * 40, True)):
                if use_overlay:
                    self.integration_configuration()
                snapshot = types.SimpleNamespace(repository=REPOSITORY, revision=revision,
                                                 read_bytes=lambda path: b"services: {}\n")
                with self.assertRaises(subprocess.CalledProcessError):
                    launcher.up(self.arguments("up"), native=launcher.NativeInstallation(self.root / "native", {}, snapshot))

            self.assertEqual(json.loads(receipt.read_text()), previous_active)
            snapshot = types.SimpleNamespace(repository=REPOSITORY, revision=successful_revision,
                                             read_bytes=lambda path: b"services: {}\n")
            launcher.up(self.arguments("up"), native=launcher.NativeInstallation(self.root / "native", {}, snapshot))
            self.assertEqual(json.loads(receipt.read_text())["source"], successful_revision)
            for revision, service in (("f" * 40, "gateway"), ("1" * 40, "postgres")):
                add_old_container(revision, service)
            launcher.run(self.arguments("reset", "--confirm", launcher.RESET_CONFIRMATION))

        self.assertEqual(len(set(attempted)), 4)
        self.assertCountEqual(removed, [(legacy / "compose.yaml",), active_files, *attempted, *labelled])
        self.assertFalse(self.root.exists())

    @requires_private_compose_state
    def test_legacy_compose_uses_a_lone_saved_snapshot_without_containers(self):
        saved = self.root / "compose-inputs" / ("a" * 40)
        for directory in (self.root, saved.parent, saved):
            launcher.state.ensure_private_directory(directory)
        compose = saved / "compose.yaml"
        compose.write_text("services: {}\n")
        # A failed attempt can leave a staging directory beside the complete snapshot.
        launcher.state.ensure_private_directory(saved.parent / ("b" * 40))
        launcher.state.ensure_private_directory(self.root / "config")
        launcher.state.publish_exclusive_private_file(self.root / "config/agent.toml", b"invalid = [")

        with (
            mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(self.root)),
            mock.patch.object(launcher.subprocess, "run", return_value=subprocess.CompletedProcess([], 0)) as run,
        ):
            launcher.run(self.arguments("status"))

        command = run.call_args.args[0]
        self.assertEqual(Path(command[command.index("--file") + 1]), compose)

    @requires_private_compose_state
    def test_up_preserves_the_stopped_legacy_snapshot_for_reset(self):
        cases = ((None, False), ("invalid-json", False), ("empty-json", False), ("missing-overlay", False),
                 ("missing-overlay", True), ("legacy-only-missing-overlay", False),
                 ("labels-only-missing-overlay", True))
        for damage, labelled in cases:
            with self.subTest(damage=damage, labelled=labelled):
                self._up_from_stopped_snapshot_and_reset(damage, labelled)

    @requires_private_compose_state
    def test_up_preserves_missing_overlay_for_reset_with_mixed_compose_labels(self):
        self._up_from_stopped_snapshot_and_reset("labels-only-missing-overlay", True, mixed_labels=True)

    def _up_from_stopped_snapshot_and_reset(self, damage, labelled, *, mixed_labels=False):
        root = self.root.with_name(f"previous-{damage}-{labelled}")
        legacy = root / "compose-inputs" / ("a" * 40)
        overlay = "deployment/local-stand/integrations.compose.yaml"
        retained = legacy / "deployment/local-stand/factory.compose.yaml"
        launcher.state.ensure_private_directory(root)
        launcher.state.ensure_private_directory(legacy.parent)
        launcher.state.ensure_private_directory(legacy)
        (legacy / "compose.yaml").write_text("services: {}\n")
        broken_attempt = None
        if damage:
            if damage in ("invalid-json", "empty-json"):
                active = b"\xff" if damage == "invalid-json" else b""
            else:
                active = (json.dumps({
                    "schema_version": 1, "source": legacy.name,
                    "files": ["compose.yaml", overlay],
                }) + "\n").encode()
            if damage != "labels-only-missing-overlay":
                receipt = "legacy-selection" if damage == "legacy-only-missing-overlay" else "active-revision"
                launcher.state.publish_exclusive_private_file(legacy.parent / receipt, active)
            if damage == "missing-overlay":
                # The earlier successful start retained the same file list in its history.
                history = legacy.parent / "start-attempts"
                launcher.state.ensure_private_directory(history)
                broken_attempt = history / f"{hashlib.sha256(active).hexdigest()}.json"
                launcher.state.publish_exclusive_private_file(broken_attempt, active)
                launcher.state.publish_exclusive_private_file(legacy.parent / "last-start-attempt", active)
                retained.parent.mkdir(parents=True)
                retained.write_text("services: {}\n")
                existing_attempt = (json.dumps({
                    "schema_version": 1, "source": legacy.name,
                    "files": ["compose.yaml", retained.relative_to(legacy).as_posix()],
                }) + "\n").encode()
                launcher.state.publish_exclusive_private_file(
                    history / f"{hashlib.sha256(existing_attempt).hexdigest()}.json", existing_attempt,
                )
            if not mixed_labels:
                launcher.state.publish_exclusive_private_file(legacy.with_suffix(".start-record-required"), b"1\n")
            installation = root / "native-installations" / "installed-agent"
            for directory in (installation.parent, installation, root / "config"):
                launcher.state.ensure_private_directory(directory)
            launcher.state.publish_exclusive_private_file(installation / "installation-manifest.json",
                json.dumps({"agent_revision": legacy.name}).encode())
            launcher.state.publish_exclusive_private_file(root / "config/agent.toml",
                f"octa_release_root = {json.dumps(str(installation / 'octa'))}\n".encode())
        revision = "b" * 40
        removed = []
        volumes = {"external-archive"}
        containers = [("exited", "server", legacy, False, legacy / "compose.yaml", legacy / overlay)] if labelled else []
        if mixed_labels:
            # A reused service can still carry the list from before the overlay was added.
            containers.append(("exited", "gateway", legacy, False, legacy / "compose.yaml"))

        def docker(command, **kwargs):
            if command[:2] == ["docker", "ps"]:
                kwargs["stdout"].write(compose_inventory(command, containers))
            elif command[:3] == ["docker", "volume", "ls"]:
                kwargs["stdout"].write("\n".join(sorted(volumes)).encode())
            elif command[:3] == ["docker", "volume", "rm"]:
                volumes.difference_update(command[3:])
            elif command[:2] == ["docker", "compose"]:
                if "up" in command:
                    containers.clear()
                if "down" in command and "--volumes" in command:
                    paths = [Path(path) for option, path in zip(command, command[1:]) if option == "--file"]
                    if any(not path.is_file() for path in paths):
                        raise subprocess.CalledProcessError(1, command)
                    removed.append(paths)
            return subprocess.CompletedProcess(command, 0)

        with (
            mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(root)),
            mock.patch.object(launcher, "_shutdown_agent", return_value=lifecycle.ShutdownDisposition.ALREADY_STOPPED),
            mock.patch.object(launcher, "_remove_microsandbox_state"),
            mock.patch.object(launcher.subprocess, "run", side_effect=docker_without_volume_declarations(docker)),
            redirect_stdout(io.StringIO()),
        ):
            self._start_with_compose_snapshot(launcher.parse_arguments(["up", "--root", str(root)]), root, revision)
            reset = launcher.parse_arguments(["reset", "--root", str(root), "--confirm", launcher.RESET_CONFIRMATION])
            if damage:
                with self.assertRaisesRegex(launcher.LocalStandError, "Compose selection|Compose overlay"):
                    launcher.run(reset)
            else:
                launcher.run(reset)

        if damage:
            self.assertEqual(volumes, {"external-archive"})
            self.assertTrue(root.exists())
            history = legacy.parent / "start-attempts"
            records = [record.read_bytes() for record in history.glob("*.json")]
            self.assertIn(active, records)
            recorded_base = any(json.loads(record) == {
                "schema_version": 1, "source": legacy.name, "files": ["compose.yaml"],
            } for record in records if record != active)
            self.assertEqual(recorded_base, mixed_labels)
            self.assertFalse(any(history.glob("*.superseded")))
            self.assertFalse(removed)
        else:
            self.assertCountEqual(removed, [[legacy / "compose.yaml"], [legacy.parent / revision / "compose.yaml"]])
            self.assertFalse(root.exists())

    @requires_private_compose_state
    def test_legacy_compose_uses_the_original_checkout_for_lifecycle_commands(self):
        original = self.root.parent / "compose-inputs" / "original-checkout"
        current = self.root.parent / "current-checkout"
        for checkout, compose in ((original, "services: {}\n"), (current, "services: [\n")):
            checkout.mkdir(parents=True)
            (checkout / "compose.yaml").write_text(compose)
        overlays = ("deployment/local-stand/integrations.compose.yaml",
                    "deployment/local-stand/factory.compose.yaml")
        for overlay in overlays:
            path = original / overlay
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("services: {}\n")

        for staged_snapshot in (False, True):
            with self.subTest(staged_snapshot=staged_snapshot):
                root = self.root.parent / f"legacy-checkout-{staged_snapshot}"
                launcher.state.ensure_private_directory(root)
                for config in ("config/server/factory-profiles.json", "config/integrations/server.toml"):
                    path = root / config
                    launcher.state.ensure_private_directory(path.parent)
                    launcher.state.publish_exclusive_private_file(path, b"fixture")
                parent = root / "compose-inputs"
                if staged_snapshot:
                    launcher.state.ensure_private_directory(parent)
                    staged = parent / ("a" * 40)
                    launcher.state.ensure_private_directory(staged)
                    (staged / "compose.yaml").write_text("services: {}\n")
                used = []
                expected = [original / "compose.yaml", *(original / overlay for overlay in overlays)]
                previous = [expected[0], expected[-1]]
                stopped = []
                removed = []
                containers = [
                    ("running", "postgres", original, False, *previous),
                    ("running", "gateway", original, False, *expected),
                ]

                def capture(command, **kwargs):
                    if command[:2] == ["docker", "ps"]:
                        kwargs["stdout"].write(compose_inventory(command, containers))
                    elif command[:2] == ["docker", "compose"]:
                        files = [Path(path) for option, path in zip(command, command[1:]) if option == "--file"]
                        if command[-2:] == ["config", "--quiet"]:
                            self.assertFalse((parent / "active-revision").exists())
                        if "down" in command:
                            (removed if "--volumes" in command else stopped).append(files)
                            containers.clear()
                            (root / "config/integrations/server.toml").unlink(missing_ok=True)
                        else:
                            used.append(files)
                    return subprocess.CompletedProcess(command, 0)

                with (
                    mock.patch.object(launcher, "REPOSITORY", current),
                    mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(root)),
                    mock.patch.object(launcher, "_shutdown_agent", return_value=lifecycle.ShutdownDisposition.ALREADY_STOPPED),
                    mock.patch.object(launcher, "_remove_microsandbox_state"),
                    mock.patch.object(launcher.subprocess, "run", side_effect=docker_without_volume_declarations(capture)),
                    redirect_stdout(io.StringIO()),
                ):
                    commands = ("down", "status", "logs") if staged_snapshot else ("status", "logs", "down")
                    for command in commands:
                        launcher.run(launcher.parse_arguments((command, "--root", str(root))))
                        if staged_snapshot:
                            self.assertFalse((parent / "active-revision").exists())
                    launcher.run(launcher.parse_arguments(("reset", "--root", str(root), "--confirm", launcher.RESET_CONFIRMATION)))

                self.assertEqual(used, [expected] * (2 if staged_snapshot else 3))
                self.assertCountEqual(stopped, [expected, previous])
                self.assertCountEqual(removed, [expected, previous])

    @requires_private_compose_state
    def test_legacy_compose_uses_the_labelled_files_instead_of_current_overlays(self):
        for revision_only in (False, True):
            with self.subTest(revision_only=revision_only):
                root = self.root.parent / f"historical-{revision_only}"
                launcher.state.ensure_private_directory(root)
                directory = self.root.parent / "checkout,original"
                if revision_only:
                    parent = root / "compose-inputs"
                    directory = parent / ("a" * 40)
                    launcher.state.ensure_private_directory(parent)
                    launcher.state.publish_exclusive_private_file(parent / "active-revision", (directory.name + "\n").encode())
                launcher.state.ensure_private_directory(directory)
                compose = directory / "compose.yaml"
                compose.write_text("services: {}\n")
                config = root / "config/integrations/server.toml"
                launcher.state.ensure_private_directory(config.parent)
                launcher.state.publish_exclusive_private_file(config, b"[integration_management]\npeer_uid=101\n")
                used = []

                def capture(command, **kwargs):
                    if command[:2] == ["docker", "ps"]:
                        containers = [("running", "gateway", directory, False, compose)]
                        kwargs["stdout"].write(compose_inventory(command, containers))
                    else:
                        used.append([Path(path) for option, path in zip(command, command[1:]) if option == "--file"])
                    return subprocess.CompletedProcess(command, 0)

                with (
                    mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(root)),
                    mock.patch.object(launcher.subprocess, "run", side_effect=capture),
                ):
                    launcher.run(launcher.parse_arguments(("status", "--root", str(root))))

                self.assertTrue(used)
                self.assertEqual(used, [[compose]] * len(used))

    @requires_private_compose_state
    def test_legacy_compose_does_not_record_an_invalid_staged_snapshot(self):
        checkout = self.root.parent / "checkout"
        checkout.mkdir()
        (checkout / "compose.yaml").write_text("services: {}\n")
        for checkout_service in (False, True):
            with self.subTest(checkout_service=checkout_service):
                root = self.root.parent / f"legacy-{checkout_service}"
                staged = root / "compose-inputs" / ("a" * 40)
                for directory in (root, staged.parent, staged):
                    launcher.state.ensure_private_directory(directory)
                bad_yaml = staged / "compose.yaml"
                bad_yaml.write_text("services: [\n")
                receipt = staged.parent / "active-revision"
                checks = []

                def capture(command, **kwargs):
                    if command[:2] == ["docker", "ps"]:
                        if checkout_service:
                            kwargs["stdout"].write(compose_inventory(command, [("running", "gateway", checkout, False)]))
                    else:
                        config = Path(command[command.index("--file") + 1])
                        checks.append((command, config))
                        if config == bad_yaml:
                            self.assertFalse(receipt.exists())
                            raise subprocess.CalledProcessError(1, command)
                    return subprocess.CompletedProcess(command, 0)

                args = launcher.parse_arguments(("status", "--root", str(root)))
                with (
                    mock.patch.object(launcher, "REPOSITORY", checkout),
                    mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(root)),
                    mock.patch.object(launcher.subprocess, "run", side_effect=capture),
                ):
                    if checkout_service:
                        launcher.run(args)
                        self.assertEqual([config for _, config in checks], [checkout / "compose.yaml"] * 2)
                    else:
                        with self.assertRaises((launcher.LocalStandError, subprocess.CalledProcessError)):
                            launcher.run(args)
                        self.assertEqual(checks[0][0][-2:], ["config", "--quiet"])
                        self.assertEqual(checks[0][1], bad_yaml)
                self.assertEqual(receipt.exists(), checkout_service)

    @requires_private_compose_state
    def test_legacy_compose_reports_the_validation_timeout_before_recording_a_snapshot(self):
        saved = self.root / "compose-inputs" / ("a" * 40)
        for directory in (self.root, saved.parent, saved):
            launcher.state.ensure_private_directory(directory)
        (saved / "compose.yaml").write_text("services: {}\n")
        invoked = []

        def capture(command, **kwargs):
            if command[-2:] == ["config", "--quiet"]:
                invoked.append(kwargs["timeout"])
                raise subprocess.TimeoutExpired(command, kwargs["timeout"])
            return subprocess.CompletedProcess(command, 0)

        with (
            mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(self.root)),
            mock.patch.object(launcher.subprocess, "run", side_effect=capture),
            redirect_stderr(io.StringIO()) as diagnostic,
        ):
            self.assertEqual(launcher.main(["logs", "--root", str(self.root)]), 1)

        self.assertEqual(len(invoked), 1)
        self.assertIn(f"Compose command exceeded {invoked[0]} seconds", diagnostic.getvalue())
        self.assertFalse((saved.parent / "active-revision").exists())

    @requires_private_compose_state
    def test_legacy_compose_ignores_containers_outside_the_stand_snapshot(self):
        saved = self.root / "compose-inputs" / ("a" * 40)
        other = saved.with_name("b" * 40)
        nested = saved.parent / "staging" / "checkout"
        for directory in (self.root, saved.parent, saved, other, nested):
            launcher.state.ensure_private_directory(directory)
        for directory in (saved, other, nested):
            (directory / "compose.yaml").write_text("services: {}\n")
        used = []

        def capture(command, **kwargs):
            if command[:2] == ["docker", "ps"]:
                containers = [
                    ("exited", "gateway", saved, False),
                    ("running", "gateway", other, True),
                    ("running", "helper", other, False),
                    ("running", "server", nested, False),
                ]
                kwargs["stdout"].write(compose_inventory(command, containers))
            else:
                used.append(Path(command[command.index("--file") + 1]))
            return subprocess.CompletedProcess(command, 0)

        with (
            mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(self.root)),
            mock.patch.object(launcher.subprocess, "run", side_effect=capture),
        ):
            launcher.run(self.arguments("status"))

        self.assertEqual(used, [saved / "compose.yaml"] * 2)
        self.assertTrue((saved.parent / "active-revision").is_file())

    @requires_private_compose_state
    def test_bootstrap_compose_uses_the_shared_gateway_port(self):
        import factory_local_stand as factory

        with (
            mock.patch.object(launcher, "DEFAULT_HTTPS_PORT", 9443),
            mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(self.root)),
            mock.patch.object(launcher, "_run_compose") as compose,
        ):
            factory._prepare_bootstrap_services(self.root, launcher.NativeInstallation(self.root / "native", {}))
        self.assertEqual([call.args[1] for call in compose.call_args_list], [9443] * 5)
        prepare, start = compose.call_args_list[1:3]
        self.assertEqual(prepare.args[2], ("pull", "--ignore-buildable"))
        self.assertEqual(start.args[2], ("up", "--detach", "--wait", "--pull", "never", "postgres", "minio"))
        self.assertEqual(prepare.kwargs["compose_files"], start.kwargs["compose_files"])

    def test_image_build_stages_each_shared_context_once(self):
        document = json.loads(launcher.MANIFEST.read_text(encoding="utf-8"))
        native = launcher.NativeInstallation(Path("/verified/native"), document)
        with (
            mock.patch.object(launcher, "workspace_version", return_value="0.1.0"),
            mock.patch.object(
                launcher, "ui_toolchain", return_value=("24.21.0", "12.8.1")
            ),
            mock.patch.object(
                launcher.server_builder,
                "verify_image",
                side_effect=launcher.LocalStandBuildError("missing"),
            ),
            mock.patch.object(
                launcher.gateway_builder,
                "verify_image",
                side_effect=launcher.LocalStandBuildError("missing"),
            ),
            mock.patch.object(launcher, "stage_octa_source") as stage_octa,
            mock.patch.object(launcher, "stage_octacity_source") as stage_octacity,
            mock.patch.object(launcher.server_builder, "build_staged") as build_server,
            mock.patch.object(launcher.gateway_builder, "build_staged") as build_gateway,
            mock.patch.object(
                launcher.minio_builder, "image_is_current", return_value=False
            ),
            mock.patch.object(launcher.minio_builder, "build_targets") as build_minio,
        ):
            launcher._build_images(native)

        stage_octa.assert_called_once()
        stage_octacity.assert_called_once()
        build_server.assert_called_once()
        build_gateway.assert_called_once()
        self.assertEqual(build_minio.call_count, 1)
        self.assertEqual(set(build_minio.call_args.args[1]), {"minio", "mc"})

    def test_image_build_reuses_every_verified_local_image(self):
        document = json.loads(launcher.MANIFEST.read_text(encoding="utf-8"))
        native = launcher.NativeInstallation(Path("/verified/native"), document)
        with (
            mock.patch.object(launcher, "workspace_version", return_value="0.1.0"),
            mock.patch.object(
                launcher, "ui_toolchain", return_value=("24.21.0", "12.8.1")
            ),
            mock.patch.object(launcher.server_builder, "verify_image"),
            mock.patch.object(launcher.gateway_builder, "verify_image"),
            mock.patch.object(
                launcher.minio_builder, "image_is_current", return_value=True
            ),
            mock.patch.object(launcher, "stage_octa_source") as stage_octa,
            mock.patch.object(launcher.minio_builder, "build_targets") as build_minio,
        ):
            launcher._build_images(native)

        stage_octa.assert_not_called()
        build_minio.assert_not_called()

    @requires_private_compose_state
    def test_failed_up_stops_both_lifecycle_halves_without_removing_volumes(self):
        self.root.mkdir(mode=0o700)
        owner = FakeOwner(self.root)
        events: list[object] = []
        native = launcher.NativeInstallation(Path("/verified/native"), {"sources": {}})

        def compose(root, port, arguments, **kwargs):  # type: ignore[no-untyped-def]
            events.append(("compose", tuple(arguments)))
            return subprocess.CompletedProcess([], 0, "", "")

        with (
            mock.patch.object(launcher.initializer, "initialize", return_value={}),
            mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=owner),
            mock.patch.object(launcher, "_prepare_native_installation", return_value=native),
            mock.patch.object(
                launcher.server_configurator, "generate_server_configuration", return_value={}
            ),
            mock.patch.object(launcher, "_build_images"),
            mock.patch.object(launcher, "_run_compose", side_effect=compose),
            mock.patch.object(
                launcher.bootstrapper,
                "bootstrap",
                side_effect=launcher.bootstrapper.BootstrapError("not ready"),
            ),
            mock.patch.object(
                launcher,
                "_shutdown_agent",
                side_effect=lambda owner: events.append("stop-agent"),
            ),
            mock.patch.object(
                launcher,
                "_compose_down",
                side_effect=lambda root, port, remove_volumes, **_: events.append(
                    ("down", remove_volumes)
                ),
            ),
            self.assertRaisesRegex(launcher.bootstrapper.BootstrapError, "not ready"),
        ):
            launcher.run(self.arguments("up"))

        self.assertEqual(events[-2:], ["stop-agent", ("down", False)])

    @unittest.skipUnless(os.name == "posix", "private diagnostic logs require POSIX ownership")
    def test_failed_up_retains_private_compose_diagnostics_before_cleanup(self):
        self.root.mkdir(mode=0o700)
        owner = FakeOwner(self.root)
        native = launcher.NativeInstallation(Path("/verified/native"), {})
        diagnostic = 'server | ERROR server command failed: Factory runtime installation failed\n'
        saved = self.root / "logs/compose-startup.log"
        removed = False

        def compose(root, port, arguments, **kwargs):
            if arguments[0] == "up":
                raise subprocess.CalledProcessError(1, ["docker", "compose", "up"])
            output = diagnostic if arguments[0] == "logs" and not removed else ""
            return subprocess.CompletedProcess([], 0, output, "")

        def cleanup(*args, **kwargs):
            nonlocal removed
            self.assertEqual(saved.read_text(), diagnostic)
            self.assertEqual(stat.S_IMODE(saved.stat().st_mode), 0o600)
            removed = True

        errors, output = io.StringIO(), io.StringIO()
        with (
            mock.patch.object(launcher.initializer, "initialize", return_value={}),
            mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=owner),
            mock.patch.object(launcher, "_prepare_native_installation", return_value=native),
            mock.patch.object(launcher.server_configurator, "generate_server_configuration", return_value={}),
            mock.patch.object(launcher, "_build_images"),
            mock.patch.object(launcher, "_run_compose", side_effect=compose),
            mock.patch.object(launcher, "_shutdown_agent"),
            mock.patch.object(launcher, "_compose_down", side_effect=cleanup),
            redirect_stderr(errors), redirect_stdout(output),
        ):
            with self.assertRaises(subprocess.CalledProcessError):
                launcher.run(self.arguments("up"))
            self.assertTrue(removed)
            self.assertIn(str(saved), errors.getvalue())
            launcher.run(self.arguments("logs"))

        self.assertIn(diagnostic.strip(), output.getvalue())

    @requires_private_compose_state
    def test_failed_up_attempts_compose_cleanup_when_agent_shutdown_fails(self):
        self.root.mkdir(mode=0o700)
        owner = FakeOwner(self.root)
        native = launcher.NativeInstallation(Path("/verified/native"), {"sources": {}})
        compose_down = mock.Mock()
        with (
            mock.patch.object(launcher.initializer, "initialize", return_value={}),
            mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=owner),
            mock.patch.object(launcher, "_prepare_native_installation", return_value=native),
            mock.patch.object(
                launcher.server_configurator, "generate_server_configuration", return_value={}
            ),
            mock.patch.object(launcher, "_build_images"),
            mock.patch.object(
                launcher,
                "_run_compose",
                return_value=subprocess.CompletedProcess([], 0, "", ""),
            ),
            mock.patch.object(
                launcher.bootstrapper,
                "bootstrap",
                side_effect=launcher.bootstrapper.BootstrapError("not ready"),
            ),
            mock.patch.object(
                launcher, "_shutdown_agent", side_effect=RuntimeError("cannot stop")
            ),
            mock.patch.object(launcher, "_compose_down", compose_down),
            self.assertRaisesRegex(launcher.LocalStandError, "cleanup also failed"),
        ):
            launcher.run(self.arguments("up"))

        compose_down.assert_called_once_with(self.root, 8443, remove_volumes=False,
                                            compose_files=(REPOSITORY / "compose.yaml",))

    def test_down_stops_agent_before_compose_and_preserves_state(self):
        self.root.mkdir(mode=0o700)
        owner = FakeOwner(self.root)
        events: list[object] = []
        with (
            mock.patch.object(launcher, "_with_optional_lifecycle", return_value=owner),
            mock.patch.object(
                launcher,
                "_shutdown_agent",
                side_effect=lambda owner: (
                    events.append("agent"),
                    lifecycle.ShutdownDisposition.GRACEFUL,
                )[1],
            ),
            mock.patch.object(
                launcher,
                "_compose_down",
                side_effect=lambda root, port, remove_volumes, **_: events.append(
                    ("compose", remove_volumes)
                ),
            ),
        ):
            receipt = launcher.run(self.arguments("down"))

        self.assertEqual(events, ["agent", ("compose", False)])
        self.assertTrue(receipt["durable_state_preserved"])

    def test_status_reports_container_and_native_halves(self):
        self.root.mkdir(mode=0o700)
        owner = FakeOwner(self.root, lifecycle.StartDisposition.ALREADY_RUNNING)
        with (
            mock.patch.object(
                launcher,
                "_compose_state",
                return_value=(
                    set(launcher.EXPECTED_SERVICES),
                    set(launcher.LONG_RUNNING_SERVICES),
                    set(launcher.LONG_RUNNING_SERVICES),
                ),
            ),
            mock.patch.object(launcher, "_with_optional_lifecycle", return_value=owner),
            mock.patch.object(launcher, "_agent_is_registered", return_value=True),
        ):
            receipt = launcher.run(self.arguments("status"))

        self.assertEqual(receipt["state"], "running")
        self.assertEqual(receipt["agent"], "running")
        self.assertTrue(receipt["agent_registered"])
        self.assertEqual(set(receipt["compose"]["present"]), launcher.EXPECTED_SERVICES)

    def test_status_never_reports_unhealthy_services_as_running(self):
        owner = FakeOwner(self.root, lifecycle.StartDisposition.ALREADY_RUNNING)
        with (
            mock.patch.object(
                launcher,
                "_compose_state",
                return_value=(
                    set(launcher.EXPECTED_SERVICES),
                    set(launcher.LONG_RUNNING_SERVICES),
                    set(),
                ),
            ),
            mock.patch.object(launcher, "_with_optional_lifecycle", return_value=owner),
            mock.patch.object(launcher, "_agent_is_registered", return_value=True),
        ):
            receipt = launcher.run(self.arguments("status"))

        self.assertEqual(receipt["state"], "partial")

    def test_compose_state_uses_structured_health_output(self):
        rows = [
            {"Service": "server", "State": "running", "Health": "healthy"},
            {"Service": "gateway", "State": "running", "Health": "unhealthy"},
            {"Service": "minio-init", "State": "exited", "Health": ""},
        ]
        with mock.patch.object(
            launcher,
            "_run_compose",
            return_value=subprocess.CompletedProcess([], 0, json.dumps(rows), ""),
        ):
            present, running, healthy = launcher._compose_state(self.root, 8443)

        self.assertEqual(present, {"server", "gateway", "minio-init"})
        self.assertEqual(running, {"server", "gateway"})
        self.assertEqual(healthy, {"server"})

    def test_compose_state_accepts_compose_v5_json_lines(self):
        rows = [
            {"Service": "server", "State": "running", "Health": "healthy"},
            {"Service": "minio-init", "State": "exited", "Health": ""},
        ]
        output = "\n".join(json.dumps(row) for row in rows)
        with mock.patch.object(
            launcher,
            "_run_compose",
            return_value=subprocess.CompletedProcess([], 0, output, ""),
        ):
            present, running, healthy = launcher._compose_state(self.root, 8443)

        self.assertEqual(present, {"server", "minio-init"})
        self.assertEqual(running, {"server"})
        self.assertEqual(healthy, {"server"})

    def test_gateway_origin_uses_the_shared_host_and_container_port(self):
        arguments = self.arguments("up")
        self.assertEqual(
            launcher._resolved_origin(arguments), "https://octacity.localhost:8443"
        )

        with self.assertRaises(SystemExit):
            self.arguments("up", "--https-port", "9443")

        mismatch = self.arguments("up", "--origin", "https://octacity.localhost:9443")
        with self.assertRaisesRegex(launcher.LocalStandError, "must match"):
            launcher._resolved_origin(mismatch)

    @unittest.skipUnless(
        os.name == "posix", "local stand log ownership requires POSIX permissions"
    )
    def test_logs_include_bounded_compose_and_native_output(self):
        self.root.mkdir(mode=0o700)
        logs = self.root / "logs"
        logs.mkdir(mode=0o700)
        for name, contents in (("agent", "agent line\n"), ("microsandbox-preflight", "doctor line\n")):
            path = logs / f"{name}.log"
            path.write_text(contents, encoding="utf-8")
            path.chmod(0o600)
        owner = FakeOwner(self.root)
        output = io.StringIO()
        with (
            mock.patch.object(
                launcher,
                "_run_compose",
                return_value=subprocess.CompletedProcess([], 0, "compose line\n", ""),
            ) as compose,
            mock.patch.object(launcher, "_with_optional_lifecycle", return_value=owner),
            redirect_stdout(output),
        ):
            receipt = launcher.run(self.arguments("logs", "--tail", "25"))

        self.assertIn("Compose services", output.getvalue())
        self.assertIn("compose line", output.getvalue())
        self.assertIn("agent line", output.getvalue())
        self.assertIn("doctor line", output.getvalue())
        self.assertEqual(receipt["native"], ["agent", "microsandbox-preflight"])
        self.assertEqual(compose.call_args.args[2], ("logs", "--no-color", "--tail", "25"))

    @unittest.skipUnless(
        os.name == "posix", "local stand log ownership requires POSIX permissions"
    )
    def test_log_reader_returns_only_the_bounded_tail(self):
        path = self.root.parent / "agent.log"
        path.write_bytes(b"x" * (launcher.MAX_LOG_TAIL_BYTES + 17) + b"tail")
        path.chmod(0o600)

        contents = launcher._read_log_tail(path)

        self.assertEqual(len(contents.encode("utf-8")), launcher.MAX_LOG_TAIL_BYTES)
        self.assertTrue(contents.endswith("tail"))

    def test_compose_capture_rejects_oversized_output_without_buffering_it(self):
        def oversized(*args, stdout, stderr, **kwargs):  # type: ignore[no-untyped-def]
            del args, stderr, kwargs
            stdout.write(b"x" * (launcher.MAX_COMPOSE_OUTPUT_BYTES + 1))
            return subprocess.CompletedProcess([], 0)

        with (
            mock.patch.object(subprocess, "run", side_effect=oversized),
            self.assertRaisesRegex(launcher.LocalStandError, "output exceeded"),
        ):
            launcher._run_compose(
                self.root,
                8443,
                ("logs", "--tail", "1"),
                capture_output=True,
            )

    def test_reset_without_exact_confirmation_only_lists_targets(self):
        output = io.StringIO()
        microsandbox_state = self.root.parent / "microsandbox-state"

        def docker(command, **kwargs):
            self.assertEqual(command[:3], ["docker", "volume", "ls"])
            kwargs["stdout"].write(b"legacy-volume\n")
            return subprocess.CompletedProcess(command, 0)

        with (
            mock.patch.object(launcher, "_compose_down") as down,
            mock.patch.object(launcher.subprocess, "run", side_effect=docker_without_volume_declarations(docker)),
            mock.patch.object(
                launcher.agent_configurator,
                "microsandbox_state_root",
                return_value=microsandbox_state,
            ),
            redirect_stdout(output),
            self.assertRaisesRegex(launcher.LocalStandError, "nothing was deleted"),
        ):
            launcher.run(self.arguments("reset"))

        down.assert_not_called()
        targets = json.loads(output.getvalue())["destructive_reset_targets"]
        self.assertEqual(targets["host_state"], str(self.root))
        self.assertEqual(targets["microsandbox_state"], str(microsandbox_state))
        self.assertEqual(targets["named_volumes"], ["legacy-volume"])

    @requires_private_compose_state
    def test_reset_removes_old_project_volumes_after_the_legacy_yaml_changes(self):
        checkout = self.root.parent / "legacy-checkout"
        checkout.mkdir()
        compose = checkout / "compose.yaml"
        compose.write_text("services: {}\nvolumes:\n  original: {}\n")
        launcher.state.ensure_private_directory(self.root)
        containers = [("exited", "server", checkout, False, compose)]
        volumes = {
            "legacy-custom-name": {"com.docker.compose.project": "octacity-local", "com.docker.compose.volume": "original"},
            "other-project-volume": {"com.docker.compose.project": "other", "com.docker.compose.volume": "original"},
            "unmanaged-volume": {"com.docker.compose.project": "octacity-local"},
        }

        def docker(command, **kwargs):
            if command[:2] == ["docker", "ps"]:
                kwargs["stdout"].write(compose_inventory(command, containers))
            elif command[:3] == ["docker", "volume", "ls"]:
                filters = [value.removeprefix("label=") for option, value in zip(command, command[1:])
                           if option == "--filter"]
                for name, labels in volumes.items():
                    if all(key in labels and (not sep or labels[key] == expected)
                           for key, sep, expected in (item.partition("=") for item in filters)):
                        kwargs["stdout"].write(f"{name}\n".encode())
            elif command[:3] == ["docker", "volume", "rm"]:
                for volume in command[3:]:
                    if volume != "--":
                        del volumes[volume]
            elif command[:2] == ["docker", "compose"] and "down" in command:
                if "--volumes" in command:
                    self.assertIn("renamed", compose.read_text())
                containers.clear()
            return subprocess.CompletedProcess(command, 0)

        with (
            mock.patch.object(launcher.subprocess, "run", side_effect=docker_without_volume_declarations(docker)),
            mock.patch.object(launcher, "_remove_microsandbox_state"),
            redirect_stdout(io.StringIO()) as output,
        ):
            launcher.run(self.arguments("down"))
            self.assertIn("legacy-custom-name", volumes)
            compose.write_text("services: {}\nvolumes:\n  renamed: {}\n")
            launcher.run(self.arguments("reset", "--confirm", launcher.RESET_CONFIRMATION))

        self.assertCountEqual(volumes, ["other-project-volume", "unmanaged-volume"])
        self.assertFalse(self.root.exists())
        targets = json.loads(output.getvalue())["destructive_reset_targets"]
        self.assertEqual(targets["named_volumes"], ["legacy-custom-name"])

    @unittest.skipUnless(shutil.which("docker"), "Docker Compose is not installed")
    @requires_private_compose_state
    def test_reset_keeps_external_volumes_even_if_an_old_snapshot_managed_them(self):
        legacy = self.root / "compose-inputs" / ("a" * 40)
        current = legacy.with_name("b" * 40)
        for directory in (self.root, legacy.parent, legacy, current):
            launcher.state.ensure_private_directory(directory)
        versions = {
            legacy: "services: {}\nvolumes:\n  archive: {name: shared-archive}\n  unused: {name: unused-archive}\n",
            current: ("services:\n  maintenance:\n    image: fixture\n    profiles: [maintenance]\n"
                      "    volumes: [archive:/data]\nvolumes:\n"
                      "  archive: {name: shared-archive, external: true}\n"
                      "  unused: {name: unused-archive, external: true}\n"),
        }
        for directory, contents in versions.items():
            (directory / "compose.yaml").write_text(contents)
        for record, directory in (("last-start-attempt", legacy), ("active-revision", current)):
            launcher.state.publish_exclusive_private_file(legacy.parent / record, json.dumps({
                "schema_version": 1, "source": directory.name, "files": ["compose.yaml"],
            }).encode())
        volumes = {"shared-archive", "unused-archive", "orphaned-stand-volume"}
        run = subprocess.run

        def docker(command, **kwargs):
            if command[:3] == ["docker", "volume", "ls"]:
                kwargs["stdout"].write("\n".join(sorted(volumes)).encode())
            elif command[:3] == ["docker", "volume", "rm"]:
                volumes.difference_update(command[3:])
            elif command[:2] == ["docker", "compose"]:
                if "config" in command:
                    return run(command, **kwargs)
                if "down" in command and "--volumes" in command:
                    if model := kwargs.get("input"):
                        volumes.difference_update(volume["name"] for volume in json.loads(model)["volumes"].values()
                                                  if not volume.get("external"))
                    elif Path(command[command.index("--file") + 1]).parent == legacy:
                        volumes.difference_update(("shared-archive", "unused-archive"))
            return subprocess.CompletedProcess(command, 0)

        with (
            mock.patch.object(launcher.subprocess, "run", side_effect=docker),
            mock.patch.object(launcher, "_remove_microsandbox_state"),
            redirect_stdout(io.StringIO()) as output,
        ):
            launcher.run(self.arguments("reset", "--confirm", launcher.RESET_CONFIRMATION))

        self.assertEqual(volumes, {"shared-archive", "unused-archive"})
        self.assertFalse(self.root.exists())
        targets = json.loads(output.getvalue())["destructive_reset_targets"]
        self.assertEqual(targets["named_volumes"], ["orphaned-stand-volume"])

    @requires_private_compose_state
    def test_reset_uses_one_volume_model_when_legacy_yaml_changes(self):
        checkout = self.root.parent / "mutable-checkout"
        checkout.mkdir()
        source = checkout / "compose.yaml"
        managed = "services: {}\nvolumes:\n  archive: {name: shared-archive}\n"
        external = "services: {}\nvolumes:\n  archive: {name: shared-archive, external: true}\n"
        source.write_text(managed)
        launcher.state.ensure_private_directory(self.root)
        volumes = {"shared-archive", "orphaned-stand-volume"}

        def finish_agent_shutdown(owner):
            source.write_text(external)
            return lifecycle.ShutdownDisposition.ALREADY_STOPPED

        def docker(command, **kwargs):
            if command[:2] == ["docker", "ps"]:
                kwargs["stdout"].write(compose_inventory(command, [("exited", "server", checkout, False, source)]))
            elif command[:3] == ["docker", "volume", "ls"]:
                kwargs["stdout"].write("\n".join(sorted(volumes)).encode())
            elif command[:3] == ["docker", "volume", "rm"]:
                volumes.difference_update(command[3:])
            elif "config" in command:
                name = {"name": "shared-archive", "external": source.read_text() == external}
                kwargs["stdout"].write(json.dumps({"volumes": {"archive": name}}).encode())
            elif "down" in command:
                source.write_text(managed)
                model = kwargs.get("input")
                protected = (json.loads(model)["volumes"]["archive"]["external"] if model
                             else source.read_text() == external)
                if "--volumes" in command and not protected:
                    volumes.discard("shared-archive")
            return subprocess.CompletedProcess(command, 0)

        with (
            mock.patch.object(launcher.subprocess, "run", side_effect=docker),
            mock.patch.object(launcher, "_shutdown_agent", side_effect=finish_agent_shutdown),
            mock.patch.object(launcher, "_remove_microsandbox_state"),
            redirect_stdout(io.StringIO()),
        ):
            launcher.run(self.arguments("reset", "--confirm", launcher.RESET_CONFIRMATION))

        self.assertEqual(volumes, {"shared-archive"})
        self.assertFalse(self.root.exists())

    @unittest.skipUnless(shutil.which("docker"), "Docker Compose is not installed")
    @requires_private_compose_state
    def test_reset_protects_external_volumes_when_a_superseded_overlay_returns(self):
        self._reset_with_archived_overlays()

    @unittest.skipUnless(shutil.which("docker"), "Docker Compose is not installed")
    @requires_private_compose_state
    def test_reset_preserves_state_when_a_superseded_overlay_is_missing(self):
        self._reset_with_archived_overlays(missing_overlay=launcher.INTEGRATIONS_COMPOSE_PATH)

    @unittest.skipUnless(shutil.which("docker"), "Docker Compose is not installed")
    @requires_private_compose_state
    def test_reset_preserves_volumes_when_a_superseded_selection_is_only_partly_restored(self):
        self._reset_with_archived_overlays(missing_overlay=launcher.FACTORY_COMPOSE_PATH)

    @unittest.skipUnless(shutil.which("docker"), "Docker Compose is not installed")
    @requires_private_compose_state
    def test_shorter_archived_selection_does_not_confirm_a_missing_overlay_in_either_order(self):
        for shorter_first in (True, False):
            with self.subTest(shorter_first=shorter_first):
                self._reset_with_archived_overlays(missing_overlay=launcher.FACTORY_COMPOSE_PATH,
                                                   shorter_first=shorter_first)

    @requires_private_compose_state
    def test_reset_requires_a_confirmed_file_list_for_a_partial_archive(self):
        for evidence in ("none", "revision-only", "directory-only"):
            with self.subTest(evidence=evidence):
                self._reset_with_unconfirmed_partial_archive(evidence)

    @requires_private_compose_state
    def test_compose_commands_do_not_confirm_a_partial_archive(self):
        for command in ("status", "logs", "up"):
            for evidence in ("none", "revision-only", "directory-only"):
                with self.subTest(command=command, evidence=evidence):
                    self._reset_with_unconfirmed_partial_archive(evidence, before_reset=command)

    @requires_private_compose_state
    def test_down_does_not_confirm_a_superseded_archive_when_its_overlay_temporarily_returns(self):
        self._reset_with_unconfirmed_partial_archive("revision-only", before_reset="down")

    def _reset_with_unconfirmed_partial_archive(self, evidence, *, before_reset=None):
        root = self.root.with_name(f"partial-{before_reset}-{evidence}")
        parent = root / "compose-inputs"
        saved = parent / ("a" * 40)
        history = parent / "start-attempts"
        for directory in (root, parent, saved, history):
            launcher.state.ensure_private_directory(directory)
        (saved / "compose.yaml").write_text("services: {}\n")
        archive = history / "previous.superseded"
        contents = json.dumps({
            "schema_version": 1, "source": saved.name,
            "files": ["compose.yaml", "deployment/local-stand/integrations.compose.yaml"],
        }).encode()
        launcher.state.publish_exclusive_private_file(archive, contents)
        overlay = saved / "deployment/local-stand/integrations.compose.yaml"
        if before_reset == "down":
            overlay.parent.mkdir(parents=True)
            overlay.write_text("volumes:\n  protected: {name: external-archive, external: true}\n")
        active = parent / "active-revision"
        previous = saved.name.encode() if evidence == "revision-only" else None
        if previous is not None:
            launcher.state.publish_exclusive_private_file(active, previous)
        labels = [("exited", "server", saved, False)] if evidence == "directory-only" else []
        volumes = {"external-archive"}
        revision = "b" * 40

        def docker(command, **kwargs):
            if command[:2] == ["docker", "ps"]:
                kwargs["stdout"].write(compose_inventory(command, labels))
            elif command[:2] == ["docker", "compose"] and "up" in command:
                labels.clear()
            elif command[:3] == ["docker", "volume", "ls"]:
                kwargs["stdout"].write("\n".join(sorted(volumes)).encode())
            elif command[:3] == ["docker", "volume", "rm"]:
                volumes.difference_update(command[3:])
            return subprocess.CompletedProcess(command, 0)

        with (
            mock.patch.object(launcher.subprocess, "run", side_effect=docker_without_volume_declarations(docker)),
            mock.patch.object(launcher.lifecycle, "LifecycleState", return_value=FakeOwner(root)),
            mock.patch.object(launcher, "_shutdown_agent", return_value=lifecycle.ShutdownDisposition.ALREADY_STOPPED),
            mock.patch.object(launcher, "_remove_microsandbox_state") as remove_runtime,
        ):
            if before_reset is not None:
                arguments = launcher.parse_arguments([before_reset, "--root", str(root)])
                with redirect_stdout(io.StringIO()):
                    if before_reset == "up":
                        self._start_with_compose_snapshot(arguments, root, revision)
                    else:
                        launcher.run(arguments)
                if before_reset == "down":
                    overlay.unlink()
            with redirect_stdout(io.StringIO()) as output, self.assertRaises(launcher.LocalStandError) as error:
                launcher.run(launcher.parse_arguments([
                    "reset", "--root", str(root), "--confirm", launcher.RESET_CONFIRMATION,
                ]))
            self.assertIn(str(overlay), str(error.exception))

        self.assertEqual(volumes, {"external-archive"})
        self.assertEqual(json.loads(output.getvalue())["destructive_reset_targets"]["named_volumes"], [])
        self.assertEqual(archive.read_bytes(), contents)
        sources = [json.loads(record.read_text())["source"] for record in history.glob("*.json")]
        self.assertEqual(sources, [revision] if before_reset == "up" else [])
        if before_reset == "up":
            self.assertEqual(json.loads(active.read_text())["source"], revision)
        elif previous is not None:
            self.assertEqual(active.read_bytes(), previous)
        else:
            self.assertFalse(active.exists())
        self.assertFalse((parent / "legacy-selection").exists())
        remove_runtime.assert_not_called()

    def _start_with_compose_snapshot(self, arguments, root, revision):
        snapshot = types.SimpleNamespace(repository=REPOSITORY, revision=revision,
                                         read_bytes=lambda path: b"services: {}\n")
        with (
            mock.patch("local_stand_rust_caches.reclaim_rust_caches"),
            mock.patch("local_stand_test_environments.reclaim_test_caches"),
            mock.patch.object(launcher.initializer, "initialize"),
            mock.patch.object(launcher.server_configurator, "generate_server_configuration"),
            mock.patch.object(launcher, "_build_images"),
            mock.patch.object(launcher.bootstrapper, "bootstrap", return_value=types.SimpleNamespace(state="ready")),
            mock.patch.object(launcher.agent_starter, "start_agent", return_value=types.SimpleNamespace(state="ready", pid=42)),
        ):
            launcher.up(arguments, native=launcher.NativeInstallation(root / "native", {}, snapshot))

    def _reset_with_archived_overlays(self, *, missing_overlay=None, shorter_first=None):
        root = self.root if shorter_first is None else self.root.with_name(f"archive-order-{shorter_first}")
        parent = root / "compose-inputs"
        legacy = parent / ("a" * 40)
        history = parent / "start-attempts"
        for directory in (root, parent, legacy, history):
            launcher.state.ensure_private_directory(directory)
        (legacy / "compose.yaml").write_text("services: {}\n")
        integration = launcher.INTEGRATIONS_COMPOSE_PATH
        if missing_overlay != integration:
            returned = legacy / integration
            returned.parent.mkdir(parents=True)
            returned.write_text("volumes:\n  archive: {name: external-archive, external: true}\n")
        base = ["compose.yaml"]
        shorter = [*base, integration.as_posix()]
        archived = [*shorter, launcher.FACTORY_COMPOSE_PATH.as_posix()] if (
            missing_overlay == launcher.FACTORY_COMPOSE_PATH
        ) else shorter
        records = [("active-revision", base), ("recovered.json", base),
                   ("m-previous.superseded", archived)]
        if shorter_first is not None:
            order = "a" if shorter_first else "z"
            records.append((f"{order}-restored.superseded", shorter))
        for name, files in records:
            path = parent / name if name == "active-revision" else history / name
            launcher.state.publish_exclusive_private_file(path, json.dumps({
                "schema_version": 1, "source": legacy.name, "files": files,
            }).encode())
        volumes = {"external-archive", "orphaned-stand-volume"}
        run = subprocess.run

        def docker(command, **kwargs):
            if command[-3:] == ["config", "--format", "json"]:
                return run(command, **kwargs)
            if command[:3] == ["docker", "volume", "ls"]:
                kwargs["stdout"].write("\n".join(sorted(volumes)).encode())
            elif command[:3] == ["docker", "volume", "rm"]:
                volumes.difference_update(command[3:])
            return subprocess.CompletedProcess(command, 0)

        can_reset = missing_overlay is None
        with (
            mock.patch.object(launcher.subprocess, "run", side_effect=docker),
            mock.patch.object(launcher, "_remove_microsandbox_state") as remove_runtime,
            redirect_stdout(io.StringIO()) as output,
        ):
            arguments = launcher.parse_arguments(["reset", "--root", str(root), "--confirm", launcher.RESET_CONFIRMATION])
            if can_reset:
                launcher.run(arguments)
            else:
                with self.assertRaises(launcher.LocalStandError) as error:
                    launcher.run(arguments)
                self.assertIn(str(legacy / missing_overlay), str(error.exception))
                remove_runtime.assert_not_called()

        self.assertEqual(volumes, {"external-archive"} if can_reset else {"external-archive", "orphaned-stand-volume"})
        self.assertEqual(json.loads(output.getvalue())["destructive_reset_targets"]["named_volumes"],
                         ["orphaned-stand-volume"] if can_reset else [])
        self.assertEqual(root.exists(), not can_reset)

    @unittest.skipUnless(shutil.which("docker"), "Docker Compose is not installed")
    @requires_private_compose_state
    def test_reset_replays_the_model_without_reopening_checkout_inputs(self):
        run = subprocess.run
        for changed in (".env", "labels.env"):
            with self.subTest(changed=changed):
                root = self.root.parent / f"reset-{changed}"
                checkout = self.root.parent / f"checkout-{changed}"
                parent = root / "compose-inputs"
                for directory in (root, parent, checkout):
                    launcher.state.ensure_private_directory(directory)
                (checkout / "compose.yaml").write_text(
                    "services:\n  server:\n    image: ${FIXTURE_IMAGE}\n    label_file: labels.env\n"
                    "    depends_on:\n      maintenance: {condition: service_started, required: false}\n"
                    "      inactive: {condition: service_started, required: false}\n"
                    "  maintenance:\n    image: fixture\n    profiles: [maintenance]\n    depends_on: [helper]\n"
                    "  helper:\n    image: fixture\n"
                    "  inactive:\n    image: fixture\n    profiles: [inactive]\n")
                (checkout / ".env").write_text("FIXTURE_IMAGE=fixture:captured\nCOMPOSE_PROFILES=maintenance\n")
                (checkout / "labels.env").write_text("test.checkout=captured\n")
                launcher.state.publish_exclusive_private_file(parent / "active-revision", json.dumps({
                    "schema_version": 1, "source": str(checkout), "files": ["compose.yaml"],
                }).encode())
                replayed = []

                def docker(command, **kwargs):
                    if command[:2] == ["docker", "compose"] and "config" in command:
                        return run(command, **kwargs)
                    if command[:2] == ["docker", "compose"] and "down" in command:
                        if changed == ".env":
                            (checkout / changed).write_text("FIXTURE_IMAGE='unterminated\n")
                        else:
                            (checkout / changed).unlink()
                        # Reparse the exact down input without touching Docker resources.
                        config = [*command[:command.index("down")], "config", "--format", "json"]
                        parsed = run(config, capture_output=True, **kwargs)
                        replayed.append(json.loads(parsed.stdout)["services"])
                    return subprocess.CompletedProcess(command, 0)

                with (
                    mock.patch.object(launcher.subprocess, "run", side_effect=docker),
                    mock.patch.object(launcher, "_remove_microsandbox_state"),
                    redirect_stdout(io.StringIO()),
                ):
                    launcher.run(launcher.parse_arguments([
                        "reset", "--root", str(root), "--confirm", launcher.RESET_CONFIRMATION,
                    ]))

                self.assertEqual(len(replayed), 1)
                self.assertEqual(set(replayed[0]), {"server", "maintenance", "helper"})
                self.assertEqual(replayed[0]["server"]["image"], "fixture:captured")
                self.assertEqual(replayed[0]["server"]["labels"]["test.checkout"], "captured")
                self.assertEqual(replayed[0]["server"]["depends_on"], {
                    "maintenance": {"condition": "service_started", "required": False},
                })
                self.assertTrue(replayed[0]["maintenance"]["depends_on"]["helper"]["required"])
                self.assertFalse(root.exists())

    def test_confirmed_reset_stops_then_removes_volumes_and_host_state(self):
        self.root.mkdir(mode=0o700)
        (self.root / "durable").write_text("state", encoding="utf-8")
        microsandbox_state = self.root.parent / "microsandbox-state"
        microsandbox_state.mkdir(mode=0o700)
        self.addCleanup(shutil.rmtree, microsandbox_state, True)
        owner = FakeOwner(self.root)
        events: list[object] = []

        def docker(command, **kwargs):
            if command[:2] == ["docker", "compose"] and "down" in command:
                events.append(("compose", "--volumes" in command))
            return subprocess.CompletedProcess(command, 0)

        with (
            mock.patch.object(
                launcher.agent_configurator,
                "microsandbox_state_root",
                return_value=microsandbox_state,
            ),
            mock.patch.object(launcher.state, "validate_private_directory"),
            mock.patch.object(launcher, "_with_optional_lifecycle", return_value=owner),
            mock.patch.object(
                launcher,
                "_shutdown_agent",
                side_effect=lambda owner: events.append("agent"),
            ),
            mock.patch.object(launcher.subprocess, "run", side_effect=docker_without_volume_declarations(docker)),
            redirect_stdout(io.StringIO()),
        ):
            receipt = launcher.run(
                self.arguments("reset", "--confirm", launcher.RESET_CONFIRMATION)
            )

        self.assertEqual(events, ["agent", ("compose", True)])
        self.assertFalse(self.root.exists())
        self.assertFalse(microsandbox_state.exists())
        self.assertEqual(receipt["state"], "reset")

    @requires_private_compose_state
    def test_reset_preserves_volumes_if_agent_shutdown_fails(self):
        launcher.state.ensure_private_directory(self.root)
        volumes = {"managed-volume", "orphaned-volume"}
        compose_shutdowns = []

        def docker(command, **kwargs):
            if command[:3] == ["docker", "volume", "ls"]:
                kwargs["stdout"].write("\n".join(sorted(volumes)).encode())
            elif command[:3] == ["docker", "volume", "rm"]:
                volumes.difference_update(command[3:])
            elif command[:2] == ["docker", "compose"] and "down" in command:
                compose_shutdowns.append(command)
                if "--volumes" in command:
                    volumes.discard("managed-volume")
            return subprocess.CompletedProcess(command, 0)

        with (
            mock.patch.object(launcher.subprocess, "run", side_effect=docker_without_volume_declarations(docker)),
            mock.patch.object(launcher, "_shutdown_agent", side_effect=launcher.LocalStandError("Agent identity changed")),
            redirect_stdout(io.StringIO()),
            self.assertRaisesRegex(launcher.LocalStandError, "Agent shutdown failed: Agent identity changed"),
        ):
            launcher.run(self.arguments("reset", "--confirm", launcher.RESET_CONFIRMATION))

        self.assertEqual(volumes, {"managed-volume", "orphaned-volume"})
        self.assertEqual(len(compose_shutdowns), 1)
        self.assertNotIn("--volumes", compose_shutdowns[0])
        self.assertTrue(self.root.exists())

    def test_launcher_entrypoint_is_executable(self):
        entrypoint = REPOSITORY / "tools/local-stand"
        if os.name == "posix":
            mode = stat.S_IMODE(entrypoint.stat().st_mode)
            self.assertEqual(mode & 0o111, 0o111)
            return

        tracked = subprocess.run(
            ["git", "ls-files", "--stage", "--", "tools/local-stand"],
            cwd=REPOSITORY,
            check=True,
            capture_output=True,
            text=True,
        )
        self.assertTrue(tracked.stdout.startswith("100755 "), tracked.stdout)


if __name__ == "__main__":
    unittest.main()
