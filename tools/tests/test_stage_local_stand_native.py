"""Tests for atomic, offline native local-stand staging."""

from __future__ import annotations

from copy import deepcopy
import hashlib
from itertools import permutations
import io
import importlib.util
import json
import os
import shutil
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest import mock
from urllib.error import HTTPError


REPOSITORY = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPOSITORY / "tools"))
SPEC = importlib.util.spec_from_file_location(
    "stage_local_stand_native", REPOSITORY / "tools/stage_local_stand_native.py"
)
assert SPEC and SPEC.loader
STAGER = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = STAGER
SPEC.loader.exec_module(STAGER)
REVISION = "a" * 40


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def write_executable(path: Path, body: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(body, encoding="utf-8")
    path.chmod(0o755)


def write_checksums(root: Path) -> None:
    files = sorted(
        path
        for path in root.rglob("*")
        if path.is_file() and path.name != "SHA256SUMS"
    )
    (root / "SHA256SUMS").write_text(
        "".join(f"{digest(path)}  {path.relative_to(root).as_posix()}\n" for path in files),
        encoding="utf-8",
    )


def archive(root: Path, output: Path) -> None:
    with tarfile.open(output, "w:gz") as bundle:
        for path in sorted(root.rglob("*")):
            bundle.add(path, arcname=path.relative_to(root), recursive=False)


class NativeStandStagingTests(unittest.TestCase):
    def setUp(self):
        self.document = json.loads(
            (REPOSITORY / "deployment/local-stand/inputs.json").read_text(encoding="utf-8")
        )
        self.entries = STAGER.context.load_staging_allowlist(
            REPOSITORY / "deployment/local-stand/staging-allowlist.json",
            REPOSITORY / "deployment/local-stand/inputs.json",
        )
        self.policy = {
            "source": {"provider": "git"},
            "octa": {"version": self.document["native"]["octa"]["version"]},
            "validity": 900,
        }

    @unittest.skipUnless(os.name == "posix", "stand credentials require private POSIX files")
    def test_factory_token_authenticates_release_lookup_without_reaching_builds(self):
        import factory_local_stand as factory
        import local_stand_test_environments
        import pinned_source_archive as archives

        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve() / "stand"
            credential = Path(temporary) / "github-token"
            credential.write_text("explicit-release-canary\n")
            credential.chmod(0o600)
            source = self.document["native"]["microsandbox"]
            payload = json.dumps({"tag_name": source["tag"], "assets": [{
                "id": source["asset_id"], "name": source["asset"],
                "browser_download_url": source["release_url"],
            }]}).encode()

            def lookup(request, **_kwargs):
                if request.get_header("Authorization") != "Bearer explicit-release-canary":
                    raise HTTPError(request.full_url, 403, "rate limit exceeded", {}, io.BytesIO())
                return io.BytesIO(payload)

            def build(*_args, **_kwargs):
                self.assertNotIn("GITHUB_TOKEN", os.environ)
                raise RuntimeError("verified release reached build")

            with (
                mock.patch.object(local_stand_test_environments, "reclaim_test_caches"),
                mock.patch.object(factory.model_session, "check_access"),
                mock.patch.object(factory.initializer, "initialize"),
                mock.patch.object(factory.initializer, "ensure_gateway_peer"),
                mock.patch.object(factory.launcher, "native_stager", STAGER),
                mock.patch.object(factory.launcher.BuildSnapshot, "capture",
                                  return_value=factory.launcher.BuildSnapshot(factory.launcher.REPOSITORY, REVISION)),
                mock.patch.object(STAGER, "require_native_host"),
                mock.patch.object(STAGER, "load_policy", return_value=(self.document, self.entries)),
                mock.patch.object(STAGER, "verify_release_ref"),
                mock.patch.object(STAGER, "_build_agent_archive", side_effect=build),
                mock.patch.object(archives, "urlopen", side_effect=lookup) as fetch,
                mock.patch.object(archives.time, "sleep"),
                mock.patch.dict(os.environ, {"GITHUB_TOKEN": "ambient-release-canary"}),
            ):
                with self.assertRaisesRegex(RuntimeError, "verified release reached build"):
                    factory.run_triage_stand(root, None, None, github_token_file=credential)
                self.assertEqual(os.environ["GITHUB_TOKEN"], "ambient-release-canary")
            fetch.assert_called_once()
            self.assertEqual(fetch.call_args.args[0].full_url,
                f"https://api.github.com/repos/superradcompany/microsandbox/releases/tags/{source['tag']}")
            self.assertFalse((root / "native-inputs" / STAGER.input_set_name(self.document, REVISION)).exists())

    def create_inputs(self, root: Path, *, microsandbox_version: str = "0.7.15"):
        document = deepcopy(self.document)
        agent_root = root / "agent-root"
        agent_root.mkdir()
        agent = agent_root / "bin/octacity-agent"
        write_executable(
            agent,
            "#!/bin/sh\n"
            "if [ \"$1\" = \"--version\" ]; then echo 'octacity-agent 0.1.0'; exit 0; fi\n"
            "if [ \"$1\" = \"validate\" ]; then echo 'configuration is valid'; exit 0; fi\n"
            "exit 1\n",
        )
        plugin = agent_root / "source-plugins/git/octacity-source-git"
        write_executable(plugin, "#!/bin/sh\nexit 0\n")
        (plugin.parent / "plugin.toml").write_text(
            "\n".join(
                (
                    "manifest_version = 1",
                    'name = "git"',
                    'version = "0.1.0"',
                    "protocol_min = 1",
                    "protocol_max = 1",
                    'executable = "octacity-source-git"',
                    f'sha256 = "{digest(plugin)}"',
                    'platforms = ["macos-aarch64"]',
                    "",
                )
            ),
            encoding="utf-8",
        )
        (agent_root / "release-contract.json").write_text("{}\n", encoding="utf-8")
        (agent_root / "release-manifest.json").write_text(
            json.dumps(
                {
                    "format_version": 1,
                    "product": "octacity-agent",
                    "version": "0.1.0",
                    "platform": "macos-arm64",
                    "build_inputs": {
                        "octacity_revision": REVISION,
                        "octa_revision": document["native"]["octa"]["source_revision"],
                    },
                    "protocols": {},
                    "components": {
                        "agent": {"path": "bin/octacity-agent", "sha256": digest(agent)},
                        "source_git": {
                            "path": "source-plugins/git/octacity-source-git",
                            "sha256": digest(plugin),
                        },
                    },
                }
            ),
            encoding="utf-8",
        )
        write_checksums(agent_root)
        agent_archive = root / self.entries["octacity_agent"]["filename"]
        archive(agent_root, agent_archive)
        agent_archive.with_name(f"{agent_archive.name}.sha256").write_text(
            f"{digest(agent_archive)}  {agent_archive.name}\n", encoding="utf-8"
        )

        octa_root = root / "octa-root"
        octa_root.mkdir()
        write_executable(octa_root / "octa-runner", "#!/bin/sh\nexit 0\n")
        write_executable(
            octa_root / "plugins/octa_plugin_codex", "#!/bin/sh\nexit 0\n"
        )
        (octa_root / "plugins/codex.plugin.yml").write_text(
            f"manifest_version: 1\nname: codex\nsha256: {digest(octa_root / 'plugins/octa_plugin_codex')}\ncapabilities:\n  - codex.native-mcp-evidence.v1\n  - codex.execution-workspace.v1\n", encoding="utf-8"
        )
        (octa_root / "Octa.lock").write_text(f"version: 1\nplugins:\n  codex:\n    sha256: {digest(octa_root / 'plugins/octa_plugin_codex')}\n    capabilities:\n    - codex.native-mcp-evidence.v1\n  - codex.execution-workspace.v1\n", encoding="utf-8")
        (octa_root / "octa-release-contract.json").write_text(
            json.dumps(STAGER.release_contract.EXPECTED_CONTRACT), encoding="utf-8"
        )
        compatibility = STAGER.release_contract.expected_codex_compatibility(
            document["native"]["octa"]["version"]
        )
        compatibility["plugin"]["capabilities"].extend(["codex.native-mcp-evidence.v1", "codex.execution-workspace.v1"])
        (octa_root / "codex-compatibility.json").write_text(
            json.dumps(compatibility),
            encoding="utf-8",
        )
        (octa_root / "octa-runner-capabilities.json").write_text(
            json.dumps(
                {
                    "type": "capabilities",
                    "octa_version": document["native"]["octa"]["version"],
                    "build_commit": document["native"]["octa"]["source_revision"],
                    "platform": "linux-aarch64",
                }
            ),
            encoding="utf-8",
        )
        write_checksums(octa_root)
        octa_archive = root / self.entries["octa"]["filename"]
        archive(octa_root, octa_archive)
        octa_archive.with_name(f"{octa_archive.name}.sha256").write_text(
            f"{digest(octa_archive)}  {octa_archive.name}\n", encoding="utf-8"
        )
        document["native"]["octa"]["sha256"] = digest(octa_archive)

        msb_root = root / "msb-root"
        msb_root.mkdir()
        write_executable(msb_root / "msb", f"#!/bin/sh\necho 'msb {microsandbox_version}'\n")
        (msb_root / "libkrunfw.5.dylib").write_bytes(b"firmware")
        msb_archive = root / self.entries["microsandbox"]["filename"]
        archive(msb_root, msb_archive)
        document["native"]["microsandbox"]["sha256"] = digest(msb_archive)

        policy_helper = root / self.entries[STAGER.POLICY_HELPER_ROLE]["filename"]
        write_executable(policy_helper, "#!/bin/sh\nexit 0\n")
        policy_helper.with_name(f"{policy_helper.name}.sha256").write_text(
            f"{digest(policy_helper)}  {policy_helper.name}\n",
            encoding="utf-8",
        )

        for directory in (agent_root, octa_root, msb_root):
            for path in sorted(directory.rglob("*"), reverse=True):
                path.unlink() if path.is_file() else path.rmdir()
            directory.rmdir()
        return document

    def native_processes(
        self, *, validation_succeeds: bool = True, policy_succeeds: bool = True,
        microsandbox_version: str = "0.7.15",
    ):
        """Replace macOS binaries with their observable process contract."""

        def run(command, **kwargs):
            executable = Path(command[0]).name
            arguments = command[1:]
            self.assertTrue(kwargs["check"])
            self.assertTrue(kwargs["capture_output"])
            self.assertTrue(kwargs["text"])
            if arguments == ["--version"] and executable == "octacity-agent":
                return subprocess.CompletedProcess(
                    command, 0, stdout="octacity-agent 0.1.0\n"
                )
            if arguments == ["--version"] and executable == "msb":
                return subprocess.CompletedProcess(command, 0, stdout=f"msb {microsandbox_version}\n")
            if arguments == ["--version"] and executable.startswith(
                "octacity-release-harness-"
            ):
                return subprocess.CompletedProcess(
                    command, 0, stdout="octacity-release-harness 0.1.0\n"
                )
            if arguments[:1] == ["validate"] and executable == "octacity-agent":
                if not validation_succeeds:
                    raise subprocess.CalledProcessError(
                        1, command, stderr="agent validation fixture rejected\n"
                    )
                environment = kwargs["env"]
                self.assertEqual(environment["HTTP_PROXY"], "http://127.0.0.1:9")
                self.assertEqual(environment["NO_PROXY"], "")
                return subprocess.CompletedProcess(
                    command, 0, stdout="configuration is valid\n"
                )
            if arguments[:1] == ["job-spec-policy"] and executable.startswith(
                "octacity-release-harness-"
            ):
                if not policy_succeeds:
                    raise subprocess.CalledProcessError(
                        1, command, stderr="JobSpec policy fixture rejected\n"
                    )
                return subprocess.CompletedProcess(command, 0, stdout=json.dumps(self.policy))
            raise AssertionError(f"unexpected native process: {command!r}")

        return mock.patch.object(STAGER.subprocess, "run", side_effect=run)

    def test_names_bind_every_native_version_and_the_agent_revision(self):
        name = STAGER.input_set_name(self.document, REVISION)
        self.assertEqual(
            name,
            "inputs-agent-0.1.0-aaaaaaaaaaaa-octa-0.11.3-msb-0.7.15",
        )
        self.assertEqual(
            STAGER.installation_name(self.document, REVISION),
            "agent-0.1.0-aaaaaaaaaaaa-octa-0.11.3-msb-0.7.15",
        )

    def test_octa_bundle_requires_native_capture_even_with_valid_checksums(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            document = self.create_inputs(root)
            unpacked = root / "unpacked"
            STAGER.extract_tar_archive(
                root / self.entries["octa"]["filename"], unpacked,
                max_expanded_bytes=1024 * 1024, max_file_bytes=1024 * 1024,
                max_members=64,
            )
            path = unpacked / "codex-compatibility.json"
            compatibility = json.loads(path.read_text())
            compatibility["plugin"]["capabilities"].remove("codex.native-mcp-evidence.v1")
            path.write_text(json.dumps(compatibility))
            write_checksums(unpacked)
            with self.assertRaisesRegex(ValueError, "native MCP capture capability"):
                STAGER.verify_octa_bundle(unpacked, document)

    def test_prepare_proves_microsandbox_release_and_asset_identity(self):
        with tempfile.TemporaryDirectory() as temporary:
            destination = Path(temporary) / "inputs"
            events = []

            def write_agent_archive(agent, policy_helper, *_args, **_kwargs):
                self.assertNotIn("GITHUB_TOKEN", os.environ)
                events.append("build")
                agent.write_bytes(b"agent archive")
                policy_helper.write_bytes(b"policy helper")
                policy_helper.with_name(f"{policy_helper.name}.sha256").write_text(
                    f"{digest(policy_helper)}  {policy_helper.name}\n",
                    encoding="utf-8",
                )

            def write_archive(source, destination):
                del source
                destination.write_bytes(b"archive")

            with (
                mock.patch.object(
                    STAGER, "_build_agent_archive", side_effect=write_agent_archive
                ),
                mock.patch.object(STAGER, "_download_archive", side_effect=write_archive),
                mock.patch.object(
                    STAGER.context, "validate_staging_directory"
                ),
                mock.patch.object(
                    STAGER,
                    "verify_release_ref",
                    side_effect=lambda *_args, **_kwargs: events.append("release-ref"),
                ) as verify_ref,
                mock.patch.object(
                    STAGER,
                    "verify_github_release_asset",
                    side_effect=lambda *_args, **_kwargs: events.append("release-asset"),
                ) as verify_asset,
                mock.patch.dict(os.environ, {"GITHUB_TOKEN": "test-token"}),
            ):
                result = STAGER.prepare_inputs(
                    destination,
                    self.document,
                    self.entries,
                    REVISION,
                    REPOSITORY,
                )
                self.assertEqual(os.environ["GITHUB_TOKEN"], "test-token")

            self.assertEqual(result, destination.resolve())
            self.assertEqual(events[:3], ["release-ref", "release-asset", "build"])
            verify_ref.assert_called_once()
            verify_asset.assert_called_once_with(
                mock.ANY, github_token="test-token"
            )
            verified = verify_asset.call_args.args[0]
            self.assertEqual(
                verified["repository"],
                "https://github.com/superradcompany/microsandbox",
            )
            self.assertEqual(
                verified["asset_id"],
                self.document["native"]["microsandbox"]["asset_id"],
            )

    def test_rejects_legacy_runtime_before_publishing_an_sdk_incompatible_installation(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            inputs = root / "inputs"
            inputs.mkdir()
            document = self.create_inputs(inputs, microsandbox_version="0.7.6")
            destination = root / "installed"
            with self.native_processes(microsandbox_version="0.7.6"):
                with self.assertRaisesRegex(STAGER.NativeStageError, "staged Microsandbox version differs"):
                    STAGER.install_native_bundle(
                        inputs, destination, document, self.entries, REVISION,
                        REPOSITORY / "deployment/local-stand/fixtures/agent.toml.in",
                    )
            self.assertFalse(destination.exists())
            self.assertEqual(sorted(path.name for path in root.iterdir()), ["inputs"])

    def test_offline_install_is_atomic_verified_and_reusable(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            inputs_root = root / "inputs"
            inputs_root.mkdir()
            document = self.create_inputs(inputs_root)
            destination = root / "install/root"
            with (
                mock.patch.object(STAGER, "download", side_effect=AssertionError("network used")),
                mock.patch.object(STAGER, "_build_agent_archive", side_effect=AssertionError("build used")),
                self.native_processes(),
            ):
                installed = STAGER.install_native_bundle(
                    inputs_root,
                    destination,
                    document,
                    self.entries,
                    REVISION,
                    REPOSITORY / "deployment/local-stand/fixtures/agent.toml.in",
                )
                self.assertEqual(installed, destination.resolve())
                self.assertTrue((installed / "installation-manifest.json").is_file())
                self.assertEqual(
                    json.loads(
                        (installed / "job-spec-policy.json").read_text(encoding="utf-8")
                    ),
                    self.policy,
                )
                if os.name == "posix":
                    self.assertEqual(
                        (installed / "job-spec-policy.json").stat().st_mode & 0o777,
                        0o600,
                    )
                self.assertTrue((installed / "microsandbox/bin/msb").is_file())
                self.assertEqual(
                    STAGER.install_native_bundle(
                        inputs_root,
                        destination,
                        document,
                        self.entries,
                        REVISION,
                        REPOSITORY / "deployment/local-stand/fixtures/agent.toml.in",
                    ),
                    installed,
                )

    @unittest.skipUnless(os.name == "posix", "native staging requires POSIX ownership")
    def test_installs_released_workspace_adapter_without_rewriting_its_inventory(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            inputs_root = root / "inputs"
            inputs_root.mkdir()
            document = self.create_inputs(inputs_root)
            with tarfile.open(inputs_root / self.entries["octa"]["filename"], "r:gz") as bundle:
                expected = {m.name.removeprefix("./"): bundle.extractfile(m).read() for m in bundle.getmembers() if m.isfile()}
            with self.native_processes():
                installed = STAGER.install_native_bundle(inputs_root, root / "installed", document, self.entries, REVISION,
                    REPOSITORY / "deployment/local-stand/fixtures/agent.toml.in")
                self.assertEqual(installed, (root / "installed").resolve())
                self.assertEqual((installed / "octa/plugins/octa_plugin_codex").read_bytes(), expected["plugins/octa_plugin_codex"])
                for name in ("SHA256SUMS", "Octa.lock", "codex-compatibility.json", "plugins/codex.plugin.yml"):
                    self.assertEqual((installed / "octa" / name).read_bytes(), expected[name])
                manifest = json.loads((installed / "installation-manifest.json").read_text())
                self.assertNotIn("codex_workspace_sha256", manifest)
                self.assertEqual(STAGER.install_native_bundle(inputs_root, root / "installed", document, self.entries, REVISION,
                    REPOSITORY / "deployment/local-stand/fixtures/agent.toml.in"), installed)

    @unittest.skipUnless(os.name == "posix", "native staging requires POSIX ownership and executable modes")
    def test_qualified_guest_is_installed_under_a_distinct_immutable_identity(self):
        import stage_microsandbox_agentd as guest_runtime
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            inputs_root = root / "inputs"; inputs_root.mkdir()
            document = self.create_inputs(inputs_root)
            guest = root / "agentd"; guest.write_bytes(b"qualified guest fixture")
            digest = hashlib.sha256(guest.read_bytes()).hexdigest()
            policy = root / "guest-policy"; policy.mkdir()
            (policy / "SHA256SUMS").write_text(f"{digest}  agentd-aarch64\n")
            with mock.patch.object(guest_runtime,"REPAIR_ROOT",policy), self.native_processes():
                installed = STAGER.install_native_bundle(inputs_root,root / "installed",document,self.entries,REVISION,
                    REPOSITORY / "deployment/local-stand/fixtures/agent.toml.in",guest_agent=guest)
                self.assertEqual(installed.name,"installed-agentd-"+digest[:12])
                self.assertEqual((installed / "microsandbox/lib/agentd").read_bytes(),guest.read_bytes())
                self.assertEqual((installed / "microsandbox/lib/agentd").stat().st_mode & 0o777,0o755)
                manifest = json.loads((installed / "installation-manifest.json").read_text())
                self.assertEqual(manifest["microsandbox_agentd_sha256"],digest)
                self.assertEqual(manifest["files"]["microsandbox/lib/agentd"],digest)

    @unittest.skipUnless(os.name == "posix", "native staging fixtures require POSIX modes")
    def test_qualified_guest_staging_is_independent_of_test_discovery_order(self):
        cases = (
            "test_local_stand_launcher.LocalStandLauncherTests.test_up_connects_the_qualified_guest_producer_to_native_installation",
            "test_stage_local_stand_native.NativeStandStagingTests.test_qualified_guest_is_installed_under_a_distinct_immutable_identity",
            "test_stage_microsandbox_agentd.MicrosandboxAgentdStagingTests.test_cli_reports_a_failed_runtime_build_without_a_traceback",
        )
        with tempfile.TemporaryDirectory() as directory:
            commands = Path(directory)
            for name in ("git", "openssl"):
                executable = shutil.which(name)
                if executable is None:
                    self.skipTest(f"{name} is required by the real stand initializer")
                (commands / name).symlink_to(executable)
            # A hosted macOS runner has no Docker. Collection must not defeat
            # the fixture adapters and invoke the real external guest producer.
            for order in permutations(cases):
                with self.subTest(order=order):
                    result = subprocess.run(
                        [sys.executable, "-m", "unittest", *order],
                        cwd=REPOSITORY,
                        env={**os.environ, "PATH": str(commands), "PYTHONPATH": os.pathsep.join(
                            (str(REPOSITORY / "tools"), str(REPOSITORY / "tools/tests")))},
                        capture_output=True, text=True, timeout=30, check=False,
                    )
                    self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def reader_cli_fixture(self, root: Path):
        cache = root / "cache"
        inputs_root = cache / STAGER.input_set_name(self.document, REVISION)
        inputs_root.mkdir(parents=True)
        document = self.create_inputs(inputs_root)
        manifest = root / "inputs.json"
        manifest.write_text(json.dumps(document), encoding="utf-8")
        reader = root / "reader"
        reader.mkdir()
        executable = reader / "octacity-protected-reader"
        # Opaque fixture bytes prove only staging/pinning, not execution.
        write_executable(executable, "independently-pinned-guest-reader")
        pin = digest(executable)
        (reader / "manifest.json").write_text(json.dumps({
            "format_version": 1, "executable": executable.name,
            "platform": "linux-aarch64", "sha256": pin,
        }), encoding="utf-8")
        arguments = [
            "stage_local_stand_native.py", "install", "--cache-root", str(cache),
            "--install-root", str(root / "install"), "--manifest", str(manifest),
            "--agent-revision", REVISION, "--protected-reader-root", str(reader),
        ]
        return document, reader, executable, pin, arguments

    @unittest.skipUnless(os.name == "posix", "protected reader staging requires POSIX ownership and modes")
    def test_public_install_cli_stages_a_separate_pinned_guest_reader(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            document, reader, executable, pin, arguments = self.reader_cli_fixture(root)
            outputs = []
            with (
                self.native_processes(),
                mock.patch.object(STAGER, "require_native_host"),
                mock.patch.object(STAGER, "download", side_effect=AssertionError("network used")),
                mock.patch.object(STAGER, "_build_agent_archive", side_effect=AssertionError("build used")),
                mock.patch.object(sys, "argv", arguments),
            ):
                for _ in range(2):
                    stdout = io.StringIO()
                    with mock.patch.object(sys, "stdout", stdout):
                        self.assertEqual(STAGER.main(), 0)
                    outputs.append(Path(stdout.getvalue().strip()))
            self.assertEqual(outputs[0], outputs[1])
            installed = outputs[0]
            self.assertEqual(installed.name, STAGER.installation_name(document, REVISION) + "-reader-" + pin[:12])
            copied = installed / "workers/protected-reader/linux-aarch64"
            self.assertEqual((copied / executable.name).read_bytes(), executable.read_bytes())
            self.assertEqual((copied / "manifest.json").read_bytes(), (reader / "manifest.json").read_bytes())
            inventory = json.loads((installed / "installation-manifest.json").read_text())
            self.assertEqual(inventory["protected_reader"], {
                "root": "workers/protected-reader/linux-aarch64",
                "platform": "linux-aarch64", "sha256": pin,
            })
            for name in ("manifest.json", executable.name):
                relative = (copied / name).relative_to(installed).as_posix()
                self.assertEqual(inventory["files"][relative], digest(copied / name))
            self.assertFalse((root / "install" / STAGER.installation_name(document, REVISION)).exists())

    def test_invalid_reader_distributions_stop_before_build_validation_or_publication(self):
        for case in ("platform", "digest", "extra", "symlink", "oversized-manifest"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                _, reader, executable, _, arguments = self.reader_cli_fixture(root)
                manifest = reader / "manifest.json"
                if case in {"platform", "digest"}:
                    document = json.loads(manifest.read_text())
                    document["platform" if case == "platform" else "sha256"] = "linux-x86_64" if case == "platform" else "0" * 64
                    manifest.write_text(json.dumps(document))
                elif case == "extra":
                    (reader / "unlisted").write_text("must-not-be-installed")
                elif case == "symlink":
                    outside = root / "outside-reader"
                    executable.rename(outside)
                    executable.symlink_to(outside)
                else:
                    manifest.write_bytes(b"x" * 16385)
                stderr = io.StringIO()
                with (
                    mock.patch.object(STAGER, "require_native_host"),
                    mock.patch.object(STAGER.subprocess, "run") as run,
                    mock.patch.object(STAGER, "prepare_inputs") as prepare,
                    mock.patch.object(sys, "argv", arguments),
                    mock.patch.object(sys, "stderr", stderr),
                    self.assertRaises(SystemExit),
                ):
                    STAGER.main()
                run.assert_not_called()
                prepare.assert_not_called()
                self.assertIn("protected reader distribution is invalid", stderr.getvalue())
                self.assertFalse((root / "install").exists())

    @unittest.skipUnless(os.name == "posix", "link and executable mode contract")
    def test_reader_replaced_by_a_link_cannot_change_an_outside_file_before_failure(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            _, _, executable, _, arguments = self.reader_cli_fixture(root)
            outside = root / "outside"
            outside.write_text("outside-permissions-canary", encoding="utf-8")
            outside.chmod(0o600)
            with (
                self.native_processes() as run,
                mock.patch.object(STAGER, "require_native_host"),
                mock.patch.object(sys, "argv", arguments),
                mock.patch.object(sys, "stderr", io.StringIO()),
            ):
                native = run.side_effect
                def replace_reader_during_native_validation(command, **kwargs):
                    result = native(command, **kwargs)
                    if Path(command[0]).name.startswith("octacity-release-harness-"):
                        executable.unlink()
                        executable.symlink_to(outside)
                    return result
                run.side_effect = replace_reader_during_native_validation
                with self.assertRaises(SystemExit):
                    STAGER.main()
            self.assertEqual(outside.stat().st_mode & 0o777, 0o600,
                             "an input replacement must not turn a private outside file into an executable")
            self.assertEqual(outside.read_text(), "outside-permissions-canary")
            self.assertEqual(list((root / "install").iterdir()), [])

    def test_failed_validation_never_publishes_a_partial_installation(self):
        for failure, diagnostic in (
            ("agent", "agent validation fixture rejected"),
            ("policy", "JobSpec policy fixture rejected"),
        ):
            with self.subTest(failure=failure), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                inputs_root = root / "inputs"
                inputs_root.mkdir()
                document = self.create_inputs(inputs_root)
                destination = root / "install/root"
                with (
                    self.native_processes(
                        validation_succeeds=failure != "agent",
                        policy_succeeds=failure != "policy",
                    ),
                    self.assertRaisesRegex(STAGER.NativeStageError, diagnostic),
                ):
                    STAGER.install_native_bundle(
                        inputs_root,
                        destination,
                        document,
                        self.entries,
                        REVISION,
                        REPOSITORY / "deployment/local-stand/fixtures/agent.toml.in",
                    )
                self.assertFalse(destination.exists())
                self.assertEqual(list(destination.parent.glob(".root.staging-*")), [])

    def test_reuse_rejects_installed_file_tampering(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            inputs_root = root / "inputs"
            inputs_root.mkdir()
            document = self.create_inputs(inputs_root)
            destination = root / "install/root"
            with self.native_processes():
                STAGER.install_native_bundle(
                    inputs_root,
                    destination,
                    document,
                    self.entries,
                    REVISION,
                    REPOSITORY / "deployment/local-stand/fixtures/agent.toml.in",
                )
                (destination / "microsandbox/lib/libkrunfw.5.dylib").write_bytes(
                    b"tampered"
                )
                with self.assertRaisesRegex(STAGER.NativeStageError, "file inventory"):
                    STAGER.install_native_bundle(
                        inputs_root,
                        destination,
                        document,
                        self.entries,
                        REVISION,
                        REPOSITORY / "deployment/local-stand/fixtures/agent.toml.in",
                    )

    def test_policy_derivation_is_offline_bounded_and_platform_explicit(self):
        installation = Path("/verified/native-installation")
        helper = Path("/verified/native-inputs/octacity-release-harness-macos-arm64")
        encoded = json.dumps(self.policy)
        result = mock.Mock(stdout=encoded)

        with mock.patch.object(STAGER.subprocess, "run", return_value=result) as run:
            policy = STAGER.derive_job_spec_policy(
                installation,
                self.document,
                helper,
            )

        self.assertEqual(policy, self.policy)
        command = run.call_args.args[0]
        self.assertEqual(Path(command[0]), helper)
        self.assertNotIn("cargo", command)
        self.assertIn("--agent-platform", command)
        self.assertIn("macos-arm64", command)
        self.assertIn("--octa-platform", command)
        self.assertIn("linux-aarch64", command)

    def test_checksum_inventory_rejects_unlisted_files(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "known").write_text("known", encoding="utf-8")
            write_checksums(root)
            (root / "unknown").write_text("unknown", encoding="utf-8")
            with self.assertRaisesRegex(STAGER.NativeStageError, "exact files"):
                STAGER.verify_checksum_inventory(root)


if __name__ == "__main__":
    unittest.main()
