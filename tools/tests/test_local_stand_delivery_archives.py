import contextlib
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock
import uuid

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import local_stand_launcher as launcher


@unittest.skipUnless(os.name == "posix", "requires the local stand lifecycle lock")
class DeliveryArchiveCleanupTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve() / "stand"
        self.root.mkdir(mode=0o700)
        self.profiles = profiles = self.root / "config/server/factory-profiles.json"
        profiles.parent.mkdir(parents=True)
        build = {"id": "current-build", "version": 4}
        profiles.write_text(json.dumps({"projects": [], "execution_contracts": [{"build_configuration": build}]}))
        profiles.chmod(0o600)
        self.images = {}
        self.snapshot = {
            "schema": 157,
            "documents": [{"build_configuration": build}],
            "builds": [["current-build", 4, {"image": self.reference("b")}]],
            "profiles": [],
            "configurations": [],
            "jobs": [
                {"images": self.reference("a"), "terminal": True},
                {"images": self.reference("b"), "terminal": True},
                {"images": self.reference("c"), "terminal": False},
            ],
        }
        for key in ("a", "b", "c"):
            directory = self.root / "delivery-guest" / self.identity(key)
            directory.mkdir(parents=True, mode=0o700)
            receipt = directory / "image.json"
            receipt.write_text(json.dumps({"reference": self.reference(key)}))
            receipt.chmod(0o600)
            self.images[key] = directory / "image.docker.tar"
            self.images[key].write_bytes(b"fixture image")
            self.images[key].chmod(0o600)

    @staticmethod
    def reference(key):
        return "local.octacity/factory-delivery@sha256:" + key * 64

    @staticmethod
    def identity(key):
        return key * 64

    def docker(self, command, **options):
        model = {
            "volumes": {"postgres-data": {"name": "stand-test-db"}},
            "services": {"postgres": {
                "image": "postgres@sha256:" + "d" * 64,
                "environment": {"POSTGRES_USER": "octacity", "POSTGRES_DB": "octacity"},
                "volumes": [{"type": "volume", "source": "postgres-data", "target": "/var/lib/postgresql"}],
            }},
        }
        answer = ""
        if command[:3] == ["docker", "volume", "inspect"]:
            answer = "stand-test-db\n"
        elif command[:2] == ["docker", "compose"] and "config" in command:
            answer = json.dumps(model)
        elif command[:2] == ["docker", "run"] and "--network=none" in command:
            answer = json.dumps(self.snapshot)
        elif command[:2] != ["docker", "ps"]:
            self.fail(f"Unexpected Docker operation: {command}")
        if hasattr(options.get("stdout"), "write"):
            options["stdout"].write(answer.encode())
        return subprocess.CompletedProcess(command, 0, answer, "")

    def invoke(self, *arguments):
        stdout, stderr = io.StringIO(), io.StringIO()
        with mock.patch.object(subprocess, "run", side_effect=self.docker):
            with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
                result = launcher.main(["prune-delivery-archives", "--root", str(self.root), *arguments])
        return result, stdout.getvalue(), stderr.getvalue()

    def cleanup(self, *arguments):
        result, stdout, stderr = self.invoke(*arguments)
        self.assertEqual(result, 0, stderr)
        return json.loads(stdout)

    def test_preview_and_application_keep_current_and_stopped_run_images(self):
        preview = self.cleanup()
        self.assertEqual([row["reference"] for row in preview["eligible"]], [self.reference("a")])
        self.assertTrue(all(path.is_file() for path in self.images.values()))
        applied = self.cleanup("--apply")
        self.assertEqual([row["reference"] for row in applied["removed"]], [self.reference("a")])
        self.assertFalse(self.images["a"].exists())
        self.assertTrue(self.images["a"].with_name("image.json").is_file())
        self.assertTrue(self.images["b"].is_file())
        self.assertTrue(self.images["c"].is_file())

    def test_missing_current_build_prevents_any_removal(self):
        self.snapshot["builds"] = []
        result, _, stderr = self.invoke("--apply")
        self.assertEqual(result, 1, stderr)
        self.assertIn("Build Configuration", stderr)
        self.assertTrue(all(path.is_file() for path in self.images.values()))

    def test_changed_installation_prevents_any_removal(self):
        run = self.docker

        def editing_docker(command, **options):
            if command[:2] == ["docker", "run"]:
                self.profiles.write_text(json.dumps({"projects": [], "execution_contracts": [{"image": self.reference("a")}]}))
            return run(command, **options)

        with mock.patch.object(self, "docker", side_effect=editing_docker):
            result, _, stderr = self.invoke("--apply")
        self.assertEqual(result, 1, stderr)
        self.assertIn("catalog changed", stderr)
        self.assertTrue(all(path.is_file() for path in self.images.values()))

    def test_incomplete_ownership_and_repeated_cleanup(self):
        unknown = self.reference("d")
        directory = self.root / "delivery-guest" / self.identity("d")
        directory.mkdir(mode=0o700)
        receipt = directory / "image.json"
        receipt.write_text(json.dumps({"reference": unknown}))
        receipt.chmod(0o600)
        archive = directory / "image.docker.tar"
        archive.write_bytes(b"fixture image")
        archive.chmod(0o600)
        self.assertEqual(len(self.cleanup("--apply")["removed"]), 1)
        self.assertEqual(self.cleanup("--apply")["removed"], [])
        self.assertTrue(archive.is_file())

    def test_replaced_archive_aborts_cleanup_before_any_unlink(self):
        run = self.docker
        self.snapshot["jobs"][-1]["terminal"] = True

        def editing_docker(command, **options):
            if command[:2] == ["docker", "run"]:
                self.images["c"].write_bytes(b"replaced archive")
            return run(command, **options)

        with mock.patch.object(self, "docker", side_effect=editing_docker):
            result, _, stderr = self.invoke("--apply")
        self.assertEqual(result, 1, stderr)
        self.assertIn("archive changed", stderr)
        self.assertTrue(all(path.is_file() for path in self.images.values()))

    def test_running_stand_is_rejected_before_taking_a_snapshot(self):
        run = self.docker

        def running_docker(command, **options):
            if command[:3] == ["docker", "ps", "--quiet"]:
                options["stdout"].write(b"running-stand-service\n")
                return subprocess.CompletedProcess(command, 0)
            if command[:2] == ["docker", "run"]:
                self.fail("A running stand must not be copied")
            return run(command, **options)

        with mock.patch.object(self, "docker", side_effect=running_docker):
            result, _, stderr = self.invoke("--apply")
        self.assertEqual(result, 1, stderr)
        self.assertIn("must be stopped", stderr)
        self.assertTrue(all(path.is_file() for path in self.images.values()))

    @unittest.skipUnless(os.environ.get("OCTACITY_RUN_COMPOSE_INTEGRATION") == "1",
                         "requires a disposable PostgreSQL Docker fixture")
    def test_postgres_snapshot_protects_frozen_future_work_and_exact_current_bindings(self):
        project = "octacity-archive-test-" + uuid.uuid4().hex[:12]
        volume = project + "-data"
        image = json.loads(launcher.MANIFEST.read_text(encoding="utf-8"))["images"]["postgres"]["reference"]
        real_run = subprocess.run
        real_run(["docker", "volume", "create", volume], check=True, capture_output=True, timeout=30)
        self.addCleanup(real_run, ["docker", "volume", "rm", volume], capture_output=True, timeout=30, check=True)
        self.addCleanup(real_run, ["docker", "rm", "--force", project], capture_output=True, timeout=30)
        real_run(["docker", "run", "--rm", "--detach", "--name", project, "--network=none", "--pull=never",
            "--mount", f"type=volume,source={volume},target=/var/lib/postgresql",
            "--env", "POSTGRES_HOST_AUTH_METHOD=trust", image], check=True, capture_output=True, timeout=30)
        deadline = time.monotonic() + 30
        while real_run(["docker", "exec", project, "pg_isready", "-h", "127.0.0.1", "-U", "postgres"],
                       capture_output=True, timeout=5).returncode:
            self.assertLess(time.monotonic(), deadline, "disposable PostgreSQL failed to start")
            time.sleep(0.2)
        fixture = (Path(__file__).parent / "fixtures/delivery-archive-reachability.sql").read_text(encoding="utf-8")
        real_run(["docker", "exec", "-i", project, "psql", "-Xq", "-v", "ON_ERROR_STOP=1", "-U", "postgres"],
                 input=fixture, text=True, capture_output=True, check=True, timeout=30)
        real_run(["docker", "stop", project], check=True, capture_output=True, timeout=30)

        self.profiles.write_text('{"projects":[]}', encoding="utf-8")
        for key in ("d", "e", "f", "1"):
            directory = self.root / "delivery-guest" / self.identity(key)
            directory.mkdir(mode=0o700)
            receipt = directory / "image.json"
            receipt.write_text(json.dumps({"reference": self.reference(key)}))
            receipt.chmod(0o600)
            self.images[key] = directory / "image.docker.tar"
            self.images[key].write_bytes(b"fixture image")
            self.images[key].chmod(0o600)

        def docker(command, **options):
            if command[:2] == ["docker", "compose"] and "config" in command:
                options["stdout"].write(json.dumps({
                    "volumes": {"database": {"name": volume}},
                    "services": {"postgres": {"image": image,
                        "environment": {"POSTGRES_USER": "postgres", "POSTGRES_DB": "postgres"},
                        "volumes": [{"type": "volume", "source": "database", "target": "/var/lib/postgresql"}]}},
                }).encode())
                return subprocess.CompletedProcess(command, 0)
            return real_run(command, **options)

        with mock.patch.object(self, "docker", side_effect=docker), mock.patch.object(launcher, "PROJECT_NAME", project):
            self.assertEqual([row["reference"] for row in self.cleanup("--apply")["removed"]], [self.reference("a")])
        self.assertEqual({key for key, path in self.images.items() if not path.exists()}, {"a"})
