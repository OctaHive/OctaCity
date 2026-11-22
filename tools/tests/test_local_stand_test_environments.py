"""Behavioral contracts for reclaiming disposable Microsandbox test caches."""
from pathlib import Path
import os
import select
import shutil
import signal
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

REPOSITORY = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPOSITORY / "tools"))
import configure_local_stand_agent as agent


@unittest.skipUnless(os.name == "posix", "Microsandbox test ownership requires POSIX process groups")
class TestEnvironmentCleanupTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.parent = Path(self.temporary.name).resolve()
        self.patch = mock.patch.object(agent, "MICROSANDBOX_STATE_PARENT", self.parent)
        self.patch.start()
        self.addCleanup(self.patch.stop)
        self.root = self.parent / "fixture"
        self.root.mkdir(mode=0o700)

    def journey(self, tail=""):
        script = """
import sys
from pathlib import Path
sys.path.insert(0, sys.argv[1])
import configure_local_stand_agent as agent
import local_stand_test_environments as environments
agent.MICROSANDBOX_STATE_PARENT = Path(sys.argv[2])
root = Path(sys.argv[3])
environments.register_test_environment(root)
runtime = agent.microsandbox_state_root(root)
(runtime / 'microsandbox/cache/layers').mkdir(parents=True)
(runtime / 'microsandbox/cache/layers/image').write_bytes(b'rebuildable layer')
(runtime / 'assignment-refusals').mkdir()
(runtime / 'assignment-refusals/pending').write_bytes(b'recovery state')
print('ready', flush=True)
"""
        process = subprocess.Popen([sys.executable, "-c", script + tail, str(REPOSITORY / "tools"),
            str(self.parent), str(self.root)], stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            text=True, start_new_session=True)
        def stop():
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            process.communicate(timeout=5)
        self.addCleanup(stop)
        self.assertTrue(select.select([process.stdout], [], [], 5)[0], "fixture did not become ready")
        self.assertEqual(process.stdout.readline(), "ready\n")
        return process

    def abandoned_journey(self):
        process = self.journey()
        _, stderr = process.communicate(timeout=5)
        self.assertEqual(process.returncode, 0, stderr)
        return agent.microsandbox_state_root(self.root)

    def test_reclaims_abandoned_test_cache_and_preserves_recovery_state(self):
        import local_stand_test_environments as environments
        runtime = self.abandoned_journey()
        runtime = agent.microsandbox_state_root(self.root)
        self.assertEqual(environments.reclaim_test_caches(), 1)
        self.assertFalse((runtime / "microsandbox/cache").exists())
        self.assertEqual((runtime / "assignment-refusals/pending").read_bytes(), b"recovery state")
        self.assertTrue(self.root.is_dir())
        self.assertEqual(environments.reclaim_test_caches(), 0)

    @unittest.skipUnless(shutil.which("openssl"), "stand initialization requires OpenSSL")
    def test_stand_startup_reclaims_test_cache_before_preparing_installation(self):
        runtime = self.abandoned_journey()
        cache = runtime / "microsandbox/cache"
        import local_stand_launcher as launcher
        stand_root = self.parent / "ordinary-stand"
        with mock.patch.object(launcher, "_prepare_native_installation", side_effect=RuntimeError("installation boundary")):
            with self.assertRaisesRegex(RuntimeError, "installation boundary"):
                launcher.up(launcher.parse_arguments(["up", "--root", str(stand_root)]))
        self.assertFalse(cache.exists(), "startup must reclaim before building more images")

    @unittest.skipUnless(shutil.which("openssl"), "Factory initialization requires OpenSSL")
    def test_factory_startup_reclaims_before_its_initial_image_build(self):
        import factory_local_stand as factory
        runtime = self.abandoned_journey()
        root = self.parent / "factory-stand"
        (root / "evidence").mkdir(parents=True, mode=0o700)
        root.chmod(0o700)
        (root / "evidence/factory-github-connection.json").write_text("{}")
        with mock.patch.object(factory.launcher, "_prepare_native_installation", side_effect=RuntimeError("installation boundary")), \
            mock.patch.object(factory.model_session, "check_access", return_value=["fixture-model"]):
            with self.assertRaisesRegex(RuntimeError, "installation boundary"):
                factory.run_triage_stand(root, None, None)
        self.assertFalse((runtime / "microsandbox/cache").exists(),
            "Factory builds images before calling local-stand up")

    def test_live_test_group_protects_cache(self):
        import local_stand_test_environments as environments
        self.journey("import time; time.sleep(60)\n")
        self.assertEqual(environments.reclaim_test_caches(), 0)
        self.assertEqual((agent.microsandbox_state_root(self.root) / "microsandbox/cache/layers/image").read_bytes(),
            b"rebuildable layer")

    def test_surviving_child_protects_cache_after_group_leader_exits(self):
        import local_stand_test_environments as environments
        process = self.journey("import subprocess\nsubprocess.Popen([sys.executable, '-c', 'import time; time.sleep(60)'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)\n")
        process.communicate(timeout=5)
        self.assertEqual(process.returncode, 0)
        self.assertEqual(environments.reclaim_test_caches(), 0)
        self.assertTrue((agent.microsandbox_state_root(self.root) / "microsandbox/cache").is_dir())

    def test_unknown_working_stand_cache_is_never_reclaimed(self):
        import local_stand_test_environments as environments
        runtime = agent.microsandbox_state_root(self.root)
        runtime.mkdir(mode=0o700)
        cache = runtime / "microsandbox/cache"
        cache.mkdir(parents=True)
        (cache / "working-image").write_bytes(b"working stand")
        self.assertEqual(environments.reclaim_test_caches(), 0)
        self.assertEqual((cache / "working-image").read_bytes(), b"working stand")

    def test_busy_cleanup_lock_preserves_cache(self):
        import local_stand_test_environments as environments
        import fcntl
        runtime = self.abandoned_journey()
        with (runtime / environments.MARKER).open("rb") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            self.assertEqual(environments.reclaim_test_caches(), 0)
            self.assertTrue((runtime / "microsandbox/cache").is_dir())
        self.assertEqual(environments.reclaim_test_caches(), 1)

    def test_process_inspection_failure_preserves_cache(self):
        import local_stand_test_environments as environments
        runtime = self.abandoned_journey()
        # Exercise the external process-inspection boundary, not an invented PID.
        with mock.patch.object(environments.subprocess, "run", side_effect=OSError("ps unavailable")):
            with self.assertLogs(environments.__name__, level="WARNING"):
                self.assertEqual(environments.reclaim_test_caches(), 0)
        self.assertTrue((runtime / "microsandbox/cache").is_dir())

    def test_malformed_process_listing_does_not_prove_inactivity(self):
        import local_stand_test_environments as environments
        runtime = self.abandoned_journey()
        with mock.patch("subprocess.run", return_value=subprocess.CompletedProcess([], 0, "unreadable process table\n", "")):
            self.assertEqual(environments.reclaim_test_caches(), 0)
        self.assertTrue((runtime / "microsandbox/cache").is_dir())

    def test_symbolic_paths_are_skipped_without_touching_their_targets(self):
        import local_stand_test_environments as environments
        for relative in (".", environments.MARKER, "microsandbox", "microsandbox/cache"):
            with self.subTest(relative=relative):
                self.root = self.parent / ("fixture-" + str(len(list(self.parent.iterdir()))))
                self.root.mkdir(mode=0o700)
                runtime = self.abandoned_journey()
                selected = runtime / relative
                target = self.root / "retained-target"
                selected.rename(target)
                selected.symlink_to(target)
                with self.assertLogs(environments.__name__, level="WARNING"):
                    self.assertEqual(environments.reclaim_test_caches(), 0)
                image = target if relative == environments.MARKER else target / {
                    ".": "microsandbox/cache/layers/image", "microsandbox": "cache/layers/image",
                    "microsandbox/cache": "layers/image",
                }[relative]
                self.assertTrue(image.is_file(), "cleanup must not traverse a symbolic path")

    def test_invalid_owner_and_insecure_marker_are_not_cleanup_authority(self):
        import json
        import local_stand_test_environments as environments
        runtime = self.abandoned_journey()
        marker = runtime / environments.MARKER
        original = json.loads(marker.read_text())
        for mutation in ({"root": str(self.parent / "unrelated")}, {"process_group_id": True}, {"schema_version": 99}):
            with self.subTest(mutation=mutation):
                marker.write_text(json.dumps({**original, **mutation}))
                with self.assertLogs(environments.__name__, level="WARNING"):
                    self.assertEqual(environments.reclaim_test_caches(), 0)
                self.assertTrue((runtime / "microsandbox/cache").is_dir())
        marker.write_text(json.dumps(original))
        marker.chmod(0o644)
        with self.assertLogs(environments.__name__, level="WARNING"):
            self.assertEqual(environments.reclaim_test_caches(), 0)
        self.assertTrue((runtime / "microsandbox/cache").is_dir())
