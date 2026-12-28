"""UI verification images reuse the pinned, credential-free stand build context."""
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import unittest
from unittest.mock import patch

tools_directory = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(tools_directory.parent), str(tools_directory)]
from factory_stand_policy import STAND_INPUTS
from local_stand_build_inputs import BuildSnapshot
from tools.tests.stand_git_fixture import git, guest_build_repository, ui_build_repository


class FactoryDeliveryUIBuildTests(unittest.TestCase):
    def test_ui_fixture_commits_do_not_inherit_host_signing(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            config = root / "gitconfig"
            config.write_text(
                "[commit]\n\tgpgsign = true\n[gpg]\n\tprogram = missing-fixture-signing-program\n",
                encoding="utf-8",
            )
            source = root / "repository"
            with patch.dict(os.environ, {"GIT_CONFIG_GLOBAL": str(config)}):
                ui_build_repository(source)
                (source / "docs/guide.md").write_text("second guide", encoding="utf-8")
                git(source, "commit", "-qam", "second revision")
            log = subprocess.check_output(
                ["git", "-C", str(source), "log", "--format=%ae %s"], text=True,
            )
            self.assertEqual(log.splitlines(), [
                "fixture@example.invalid second revision", "fixture@example.invalid fixture",
            ])

    @unittest.skipUnless(os.name == "posix", "guest state requires POSIX ownership")
    def test_environment_update_qualifies_only_the_selected_guest_and_preserves_history(self):
        import factory_triage_setup as triage
        import factory_delivery_ui as ui
        sandbox = json.loads((STAND_INPUTS / "factory-runtime-sandbox.json").read_text(encoding="utf-8"))
        builds, qualified = [], []
        current = {"digest": "a" * 64}
        def extract(_archive, destination, **_options):
            binary = destination / sandbox["executable"]
            binary.parent.mkdir(parents=True)
            binary.write_bytes(b"sandbox")
        def execute(arguments, **options):
            if arguments[:2] == ["docker", "build"]:
                builds.append(arguments)
            elif arguments[:3] == ["docker", "image", "save"]:
                Path(arguments[arguments.index("--output") + 1]).write_text(current["digest"])
            elif "prepare-retained-guest" in arguments:
                directory = Path(arguments[arguments.index("--directory") + 1])
                tag = arguments[arguments.index("--tag") + 1]
                digest = (directory / "image.docker.tar").read_text()
                reference = tag.rsplit(":", 1)[0] + "@sha256:" + digest
                qualified.append(reference)
                return subprocess.CompletedProcess(arguments, 0, json.dumps({"reference": reference}))
            return subprocess.CompletedProcess(arguments, 0, "")
        with tempfile.TemporaryDirectory() as directory, patch.object(triage.runtime, "download"), \
                patch.object(triage.runtime, "extract_tar_archive", side_effect=extract):
            root = Path(directory)
            (root / "pki").mkdir()
            certificate = root / "pki/local-ca.pem"
            certificate.write_bytes(b"public stand CA"); certificate.chmod(0o644)
            repository = root / "guest-checkout"
            guest_build_repository(repository)
            snapshot = BuildSnapshot.capture(repository)
            def prepare(base):
                with patch.object(ui, "prepare", return_value=base):
                    return triage.prepare_guest_image(root, root / "native", delivery=True, microsandbox_home=root / "msb", execute=execute, snapshot=snapshot)
            first = prepare("base-a")
            current["digest"] = "b" * 64
            second = prepare("base-b")
            self.assertNotEqual(first, second)
            archives = {path: path.read_bytes() for path in (root / "delivery-guest").rglob("image.docker.tar")}
            qualified.clear()
            self.assertEqual(prepare("base-b"), second)
            self.assertEqual(qualified, [second])
            self.assertEqual({path: path.read_bytes() for path in archives}, archives)
            self.assertEqual(len(builds), 2, "recovery must import the retained bytes without rebuilding")

    @unittest.skipUnless(os.environ.get("OCTACITY_TEST_DELIVERY_UI_IMAGE"), "requires the built Linux UI verification image")
    def test_ui_guest_can_run_project_checks_that_spawn_python(self):
        result = subprocess.run(["docker", "run", "--rm", "--network", "none", "--read-only",
            "--entrypoint", "node", os.environ["OCTACITY_TEST_DELIVERY_UI_IMAGE"], "-e",
            "const {spawnSync}=require('node:child_process');"
            "const result=spawnSync('python3',['-c','import json; print(json.dumps({\"checked\": True}))'],{encoding:'utf8'});"
            "if(result.error){console.error(result.error.code);process.exit(1)}"
            "if(result.status!==0||JSON.parse(result.stdout).checked!==true)process.exit(2)"],
            capture_output=True, text=True, timeout=30)
        self.assertEqual(result.returncode, 0, result.stderr)

    @unittest.skipUnless(os.environ.get("OCTACITY_TEST_DELIVERY_UI_IMAGE"), "requires the built Linux UI verification image")
    def test_ui_guest_exposes_the_pinned_cargo_to_coder_on_a_clean_path(self):
        version_file = Path(__file__).resolve().parents[2] / "rust-toolchain.toml"
        expected = tomllib.loads(version_file.read_text(encoding="utf-8"))["toolchain"]["channel"]
        result = subprocess.run(["docker", "run", "--rm", "--network", "none", "--read-only", "--user", "1000:1000",
            "--entrypoint", "/usr/bin/env", os.environ["OCTACITY_TEST_DELIVERY_UI_IMAGE"],
            "-i", "PATH=/usr/local/bin:/usr/bin:/bin", "HOME=/tmp", "/bin/sh", "-ec",
            "cargo --version; rustc --version; rustdoc --version"], capture_output=True, text=True, timeout=30)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual([line.split()[:2] for line in result.stdout.splitlines()],
                         [["cargo", expected], ["rustc", expected], ["rustdoc", expected]])

    @unittest.skipUnless(os.environ.get("OCTACITY_TEST_DELIVERY_UI_IMAGE"), "requires the built Linux UI verification image")
    def test_ui_guest_keeps_the_locked_package_manager_available_offline(self):
        package = json.loads((Path(__file__).resolve().parents[2] / "ui/package.json").read_text())
        result = subprocess.run(["docker", "run", "--rm", "--network", "none", "--read-only", "--user", "1000:1000",
            "--entrypoint", "/bin/sh", os.environ["OCTACITY_TEST_DELIVERY_UI_IMAGE"], "-c",
            'env -i PATH=/usr/local/bin:/usr/bin:/bin HOME=/tmp pnpm --version'],
            capture_output=True, text=True, timeout=15)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.strip(), package["packageManager"].removeprefix("pnpm@"))

    @unittest.skipUnless(os.environ.get("OCTACITY_TEST_DELIVERY_UI_IMAGE")
                         and os.environ.get("OCTACITY_CONTRACT_OCTA_RELEASE_ROOT"),
                         "requires the built UI guest and packaged Linux Octa release")
    def test_ui_guest_runs_the_packaged_octa_runner(self):
        """Exercise the actual dynamic loader, not a guessed minimum libc version."""
        release = Path(os.environ["OCTACITY_CONTRACT_OCTA_RELEASE_ROOT"]).resolve()
        self.assertTrue((release / "octa-runner").is_file())
        result = subprocess.run(["docker", "run", "--rm", "--network", "none", "--read-only",
            "--platform", "linux/arm64", "--mount", f"type=bind,source={release},target=/opt/octacity/octa,readonly",
            "--entrypoint", "/opt/octacity/octa/octa-runner", os.environ["OCTACITY_TEST_DELIVERY_UI_IMAGE"],
            "capabilities"], capture_output=True, text=True, timeout=30)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout), json.loads((release / "octa-runner-capabilities.json").read_text()))

    @unittest.skipUnless(sys.platform != "win32", "guest state requires POSIX ownership")
    def test_delivery_guest_extends_the_verified_ui_image_and_installs_only_public_inputs(self):
        import factory_triage_setup as triage
        recipes = []
        sandbox = json.loads((STAND_INPUTS / "factory-runtime-sandbox.json").read_text(encoding="utf-8"))

        def extract(archive, destination, **options):
            binary = destination / sandbox["executable"]
            binary.parent.mkdir(parents=True)
            binary.write_bytes(b"sandbox")

        def execute(arguments, **options):
            if arguments[:3] == ["docker", "image", "inspect"] and "ui-verification" in arguments[-1]:
                return subprocess.CompletedProcess(arguments, 0, json.dumps({
                    "Id": "sha256:" + "a" * 64, "Os": "linux", "Architecture": "arm64"}))
            if arguments[:2] == ["docker", "build"]:
                recipes.append((Path(arguments[-1]) / "Dockerfile").read_text())
                self.assertEqual((Path(arguments[-1]) / "codex-requirements.toml").read_bytes(), committed_requirements)
            if arguments[:3] == ["docker", "image", "save"]:
                archive = Path(arguments[arguments.index("--output") + 1])
                self.assertEqual(archive.name, "committed-guest.tar")
                archive.write_bytes(b"verified fixture image archive")
                archive.chmod(0o600)
            if "prepare-retained-guest" in arguments:
                return subprocess.CompletedProcess(arguments, 0, json.dumps({
                    "reference": "local.octacity/factory-delivery@sha256:" + "b" * 64}))
            return subprocess.CompletedProcess(arguments, 0, "")

        with tempfile.TemporaryDirectory() as directory, \
                patch.object(triage.runtime, "download"), \
                patch.object(triage.runtime, "extract_tar_archive", side_effect=extract):
            root = Path(directory)
            source = root / "checkout"
            ui_build_repository(source)
            policy_dir = source / "deployment/local-stand"
            for name in ("factory-runtime-sandbox.json", "factory-runtime.json", "factory-codex-requirements.toml"):
                (policy_dir / name).write_bytes((STAND_INPUTS / name).read_bytes())
            layout = json.loads((STAND_INPUTS / "retained-image-layout.json").read_text(encoding="utf-8"))
            layout.update(archive="committed-guest.tar", receipt="committed-guest.json")
            layout_path = policy_dir / "retained-image-layout.json"
            layout_path.write_text(json.dumps(layout), encoding="utf-8")
            git(source, "add", ".")
            git(source, "commit", "-qm", "guest pins")
            layout.update(archive="uncommitted.tar", receipt="uncommitted.json")
            layout_path.write_text(json.dumps(layout), encoding="utf-8")
            requirements = policy_dir / "factory-codex-requirements.toml"
            committed_requirements = requirements.read_bytes()
            requirements.write_bytes(b"uncommitted guest change")
            (policy_dir / "factory-runtime-sandbox.json").write_text("uncommitted sandbox change")
            (source / "ui/.node-version").write_text("0.0.0\n")
            (root / "pki").mkdir()
            (root / "pki/local-ca.pem").write_bytes(b"public stand CA")
            (root / "pki/local-ca.pem").chmod(0o644)
            triage.prepare_guest_image(root, root / "native", delivery=True,
                                       microsandbox_home=root / "msb", execute=execute,
                                       snapshot=BuildSnapshot.capture(source))
            self.assertEqual(len(list((root / "delivery-guest").rglob("committed-guest.json"))), 1)
        self.assertEqual(len(recipes), 1)
        self.assertTrue(recipes[0].startswith("FROM local.octacity/ui-verification:content-" + "a" * 64 + "\n"))
        self.assertIn("update-ca-certificates", recipes[0])
        self.assertNotIn("github.token", recipes[0])

    @unittest.skipUnless(os.environ.get("OCTACITY_TEST_DELIVERY_UI_IMAGE"), "requires the built Linux UI verification image")
    def test_content_pinned_image_is_a_valid_offline_guest_base(self):
        import factory_delivery_ui as ui
        existing = set(subprocess.check_output([
            "docker", "image", "ls", "--format", "{{.Repository}}:{{.Tag}}"], text=True).splitlines())
        def execute(arguments, **options):
            if arguments[:3] == ["docker", "image", "inspect"]:
                arguments = [*arguments[:-1], os.environ["OCTACITY_TEST_DELIVERY_UI_IMAGE"]]
            self.assertNotEqual(arguments[:2], ["docker", "build"])
            return subprocess.run(arguments, **options)
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            base = ui.prepare(root, execute=execute)
            if base not in existing:
                self.addCleanup(subprocess.run, ["docker", "image", "rm", base], capture_output=True, timeout=30)
            tag = "octacity/ui-base-contract:" + root.name
            self.addCleanup(subprocess.run, ["docker", "image", "rm", tag], capture_output=True, timeout=30)
            (root / "Dockerfile").write_text(f"FROM {base}\nLABEL dev.octacity.contract=ui-base\n")
            result = subprocess.run(["docker", "build", "--network", "none", "--pull=false",
                "--tag", tag, str(root)], capture_output=True, text=True, timeout=45)
            self.assertEqual(result.returncode, 0, result.stderr)

    @unittest.skipUnless(os.environ.get("OCTACITY_TEST_DELIVERY_UI_IMAGE") and os.name == "posix",
                         "requires the built Linux UI verification image and POSIX private state")
    def test_delivery_guest_builds_offline_and_trusts_the_public_stand_ca(self):
        import factory_triage_setup as triage
        import init_local_stand
        built = []
        sandbox = json.loads((STAND_INPUTS / "factory-runtime-sandbox.json").read_text(encoding="utf-8"))

        def extract(_archive, destination, **_options):
            binary = destination / sandbox["executable"]
            binary.parent.mkdir(parents=True)
            binary.write_bytes(b"#!/bin/sh\necho sandbox-fixture\n")

        def execute(arguments, **options):
            if arguments[:2] == ["docker", "build"]:
                self.assertEqual(arguments[arguments.index("--network") + 1], "none")
                built.append(arguments[arguments.index("--tag") + 1])
                result = subprocess.run(arguments, **{**options, "check": False})
                self.assertEqual(result.returncode, 0, result.stderr)
                image_bytes = int(subprocess.check_output([
                    "docker", "image", "inspect", "--format", "{{.Size}}", built[-1]], text=True))
                self.assertLess(image_bytes, 2 * 1024**3,
                    "the guest must fit the existing retained archive import bound")
                return result
            if arguments[:3] == ["docker", "image", "save"]:
                # This test ends at the OCI boundary, before the native importer.
                process = subprocess.Popen(["docker", "image", "save", arguments[-1]],
                    stdout=subprocess.PIPE, stderr=subprocess.PIPE)
                try:
                    size = 0
                    while chunk := process.stdout.read(4 * 1024**2):
                        size += len(chunk)
                        self.assertLessEqual(size, 2 * 1024**3,
                            "the actual OCI archive must fit the retained import bound")
                    self.assertEqual(process.wait(timeout=30), 0, process.stderr.read().decode())
                finally:
                    if process.poll() is None:
                        process.kill()
                        process.wait(timeout=10)
                    process.stdout.close()
                    process.stderr.close()
                Path(arguments[arguments.index("--output") + 1]).write_bytes(b"native-importer-fixture")
                return subprocess.CompletedProcess(arguments, 0, "")
            return subprocess.CompletedProcess(arguments, 0, json.dumps({
                "reference": "local.octacity/factory-delivery@sha256:" + "b" * 64}))

        try:
            with tempfile.TemporaryDirectory() as directory, \
                    patch("factory_delivery_ui.prepare", return_value=os.environ["OCTACITY_TEST_DELIVERY_UI_IMAGE"]), \
                    patch.object(triage.runtime, "download"), \
                    patch.object(triage.runtime, "extract_tar_archive", side_effect=extract):
                root = Path(directory)
                init_local_stand.initialize(root)
                repository = root / "guest-checkout"
                guest_build_repository(repository)
                triage.prepare_guest_image(root, root / "native", delivery=True,
                                           microsandbox_home=root / "msb", execute=execute, snapshot=BuildSnapshot.capture(repository))
                self.assertEqual(len(built), 1)
                trusted = subprocess.run(["docker", "run", "--rm", "--network", "none", "--read-only",
                    "--entrypoint", "/usr/bin/openssl", built[0], "verify", "-CAfile",
                    "/etc/ssl/certs/ca-certificates.crt",
                    "/usr/local/share/ca-certificates/octacity-local-ca.crt"],
                    capture_output=True, text=True, timeout=30)
                self.assertEqual(trusted.returncode, 0, trusted.stderr)
                self.assertIn(": OK", trusted.stdout)
        finally:
            for image in built:
                subprocess.run(["docker", "image", "rm", image], capture_output=True, timeout=30)

    def test_documentation_commits_reuse_the_image_but_changed_build_inputs_do_not(self):
        import factory_delivery_ui as ui
        build_images, built = [], set()

        def execute(arguments, **options):
            if arguments[:3] == ["docker", "image", "inspect"]:
                if arguments[-1] not in built:
                    raise subprocess.CalledProcessError(1, arguments)
                return subprocess.CompletedProcess(arguments, 0, json.dumps({
                    "Id": "sha256:" + "a" * 64, "Os": "linux", "Architecture": "arm64"}))
            if arguments[:2] == ["docker", "tag"]:
                return subprocess.CompletedProcess(arguments, 0, "")
            build_images.append(next(value for value in arguments if value.startswith("NODE_IMAGE=")))
            built.add(arguments[arguments.index("--tag") + 1])
            return subprocess.CompletedProcess(arguments, 0, "")

        with tempfile.TemporaryDirectory() as directory, patch.object(ui, "stage_octa_source"):
            root, source = Path(directory) / "state", Path(directory) / "repository"
            root.mkdir()
            ui_build_repository(source)
            first = ui.prepare(root, execute=execute, repository=source)
            (source / "docs/guide.md").write_text("updated documentation only")
            git(source, "commit", "-qam", "documentation")
            self.assertEqual(ui.prepare(root, execute=execute, repository=source), first)
            manifest = source / "deployment/local-stand/inputs.json"
            document = json.loads(manifest.read_text())
            original = document["images"]["node"]["reference"]
            changed = original[:-1] + ("0" if original[-1] != "0" else "1")
            document["images"]["node"]["reference"] = changed
            manifest.write_text(json.dumps(document))
            with self.subTest(working_tree="manifest"):
                self.assertEqual(ui.prepare(root, execute=execute, repository=source), first)
                self.assertEqual(build_images, [f"NODE_IMAGE={original}"])
            version = source / "ui/.node-version"
            original_version = version.read_text()
            version.write_text("0.0.0\n")
            with self.subTest(working_tree="version check"):
                self.assertEqual(ui.prepare(root, execute=execute, repository=source), first)
                self.assertEqual(build_images, [f"NODE_IMAGE={original}"])
            version.write_text(original_version)
            git(source, "commit", "-qm", "updated Node image", "--", str(manifest))
            ui.prepare(root, execute=execute, repository=source)
            self.assertEqual(build_images, [f"NODE_IMAGE={original}", f"NODE_IMAGE={changed}"])
            self.assertEqual(first, "local.octacity/ui-verification:content-" + "a" * 64,
                             "guest references depend on inspected content, never a commit-specific cache tag")

    def test_target_locks_are_read_from_the_repository_reference_and_exact_revision(self):
        import factory_delivery_ui as ui

        with tempfile.TemporaryDirectory() as directory:
            source = Path(directory) / "repository"
            ui_build_repository(source)
            lockfile = source / "Cargo.lock"
            history = b'version = 4\n# historical\n'
            lockfile.write_bytes(history)
            git(source, "commit", "-qam", "historical lock")
            historical = BuildSnapshot.capture(source).revision
            current = b'version = 4\n# selected branch\n'
            lockfile.write_bytes(current)
            git(source, "commit", "-qam", "updated lock")
            git(source, "branch", "delivery")
            lockfile.write_bytes(b'changes outside the checked revision\n')

            def execute(arguments, **options):
                if "fetch" in arguments:
                    self.assertIn("https://github.com/OctaHive/OctaCity.git", arguments)
                    self.assertEqual(options["env"]["GIT_TERMINAL_PROMPT"], "0")
                    arguments = [str(source) if arg == "https://github.com/OctaHive/OctaCity.git" else arg
                                 for arg in arguments]
                    options["env"] = {**options["env"], "GIT_ALLOW_PROTOCOL": "file"}
                return subprocess.run(arguments, **options)

            self.assertEqual(ui.read_target_locks("https://github.com/OctaHive/OctaCity",
                ("refs/heads/delivery", historical), execute=execute), (current, history))

    def test_ui_image_stages_the_target_lock_and_keeps_distinct_cache_identities(self):
        import factory_delivery_ui as ui

        built = {}

        def execute(arguments, **options):
            if arguments[:3] == ["docker", "image", "inspect"]:
                if arguments[-1] not in built:
                    raise subprocess.CalledProcessError(1, arguments)
                return subprocess.CompletedProcess(arguments, 0, json.dumps({
                    "Id": "sha256:" + str(len(built)) * 64, "Os": "linux", "Architecture": "arm64"}))
            if arguments[:2] == ["docker", "tag"]:
                return subprocess.CompletedProcess(arguments, 0, "")
            context = next(Path(argument.split("=", 1)[1]) for argument in arguments
                           if argument.startswith("ui-cargo-locks="))
            built[arguments[arguments.index("--tag") + 1]] = {
                path.read_bytes() for path in context.iterdir()}
            return subprocess.CompletedProcess(arguments, 0, "")

        with tempfile.TemporaryDirectory() as directory, patch.object(ui, "stage_octa_source"):
            root, source = Path(directory) / "state", Path(directory) / "repository"
            root.mkdir()
            ui_build_repository(source)
            lockfile = source / "Cargo.lock"
            lockfile.write_bytes(b'version = 4\n# committed stand fixture\n')
            git(source, "commit", "-qam", "stand lock")
            lockfile.write_bytes(b'dirty lockfile, ignored\n')
            target = b'version = 4\n# pinned verification base\n'
            ui.prepare(root, execute=execute, repository=source)
            reference = ui.prepare(root, execute=execute, repository=source, target_locks=(target,))
            self.assertEqual(ui.prepare(root, execute=execute, repository=source, target_locks=(target,)), reference)

        self.assertEqual(list(built.values()), [set(), {target}])

    def test_prepare_builds_the_ui_verifier_once_from_the_pinned_snapshot(self):
        import factory_delivery_ui as ui
        calls = []
        built = set()
        downloaded_versions = []

        def download(policy, archive):
            version = versions[policy["tag"]]
            downloaded_versions.append(version)
            with tarfile.open(archive, "w:gz") as bundle:
                for name, contents in {"Cargo.toml": b"", "Cargo.lock": b"", "LICENSE": b"fixture",
                        "crates/octa-runner-protocol/Cargo.toml": f'[package]\nversion = "{version}"\n'.encode()}.items():
                    member = tarfile.TarInfo(f"octa/{name}")
                    member.size = len(contents)
                    bundle.addfile(member, io.BytesIO(contents))

        def execute(arguments, **options):
            calls.append(arguments)
            if arguments[:3] == ["docker", "image", "inspect"]:
                if arguments[-1] not in built:
                    raise subprocess.CalledProcessError(1, arguments)
                return subprocess.CompletedProcess(arguments, 0, json.dumps({
                    "Id": "sha256:" + "a" * 64, "Os": "linux", "Architecture": "arm64"}))
            if arguments[:2] == ["docker", "tag"]:
                return subprocess.CompletedProcess(arguments, 0, "")
            self.assertEqual(arguments[:2], ["docker", "build"])
            self.assertEqual(arguments[arguments.index("--target") + 1], "ui-verification")
            contexts = dict(argument.split("=", 1) for index, argument in enumerate(arguments)
                            if arguments[index - 1] == "--build-context")
            sources = Path(contexts["ui-octa-sources"])
            self.assertEqual({path.name for path in sources.iterdir()}, {"0.11.1", "0.11.2", current})
            self.assertEqual(Path(contexts["octa-source"]), sources / current)
            built.add(arguments[arguments.index("--tag") + 1])
            return subprocess.CompletedProcess(arguments, 0, "")

        repository = Path(ui.__file__).resolve().parents[1]
        document = ui.load_build_inputs(repository / "deployment/local-stand/inputs.json", repository)
        octa = document["native"]["octa"]
        current = octa["version"]
        pins = (repository / "deployment/local-stand/delivery-octa-sources.json").read_text()
        versions = {pin["revision"]: version for version, pin in json.loads(pins).items()}
        versions[octa["source_revision"]] = current
        with tempfile.TemporaryDirectory() as directory, \
                patch("local_stand_build_inputs.download", side_effect=download):
            root = Path(directory)
            source = root / "repository"
            ui_build_repository(source, pins=pins)
            # The Docker context and the download pins come from the same commit.
            working_pins = source / "deployment/local-stand/delivery-octa-sources.json"
            working_pins.write_text("{}")
            first = ui.prepare(root, execute=execute, repository=source)
            working_pins.write_text("{incomplete edit")
            second = ui.prepare(root, execute=execute, repository=source)
        self.assertEqual(first, second)
        self.assertCountEqual(downloaded_versions, [current, "0.11.1", "0.11.2"])
        self.assertEqual(len([call for call in calls if call[:2] == ["docker", "build"]]), 1)


if __name__ == "__main__":
    unittest.main()
