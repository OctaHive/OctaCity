"""Startup only reclaims disposable, inactive repository Cargo build output."""
from pathlib import Path
import os
import shutil
import signal
import sys
import subprocess
import tempfile
import time
import unittest
from unittest import mock

REPOSITORY = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPOSITORY / "tools"))


@unittest.skipUnless(os.name == "posix", "Cargo cache locking requires POSIX")
class RustCacheCleanupTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.repository = Path(self.temporary.name).resolve()
        self.now = int(time.time())

    def cache(self, relative, *, age=172800, contents=b"compiled dependency"):
        profile = self.repository / "target" / relative
        (profile / "deps").mkdir(parents=True)
        (profile / ".fingerprint").mkdir()
        (profile / ".cargo-lock").write_bytes(b"")
        (profile / "deps/artifact").write_bytes(contents)
        for path in (*profile.rglob("*"), profile):
            os.utime(path, (self.now - age, self.now - age))
        return profile

    def test_reclaims_old_debug_output_but_preserves_busy_recent_and_release_caches(self):
        import fcntl
        import local_stand_rust_caches as caches
        old = self.cache("debug")
        busy = self.cache("busy/debug")
        recent = self.cache("recent/debug", age=60)
        release = self.cache("release")
        durable = self.repository / "saved-run.json"
        durable.write_text("retained execution")
        lock_inode = (old / ".cargo-lock").stat().st_ino
        with (busy / ".cargo-lock").open("rb") as held:
            fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
            self.assertEqual(caches.reclaim_rust_caches(self.repository, now=self.now), 1)
        self.assertFalse((old / "deps").exists())
        self.assertEqual((old / ".cargo-lock").stat().st_ino, lock_inode)
        for retained in (busy, recent, release):
            self.assertEqual((retained / "deps/artifact").read_bytes(), b"compiled dependency")
        self.assertEqual(durable.read_text(), "retained execution")
        self.assertEqual(caches.reclaim_rust_caches(self.repository, now=self.now), 1)
        self.assertFalse((busy / "deps").exists())
        self.assertEqual(caches.reclaim_rust_caches(self.repository, now=self.now), 0)

    def test_active_builds_and_unverifiable_processes_preserve_debug_output(self):
        import local_stand_rust_caches as caches
        tables = [f"12 /usr/bin/{name}\n" for name in ("cargo", "rustc", "rustdoc", "clippy-driver")]
        tables.extend((f"12 {self.repository}/target/debug/deps/active-test\n", "", "unreadable\n"))
        for index, table in enumerate(tables):
            with self.subTest(table=table):
                profile = self.cache(f"case-{index}/debug")
                result = subprocess.CompletedProcess([], 0, table, "")
                with mock.patch("subprocess.run", return_value=result):
                    self.assertEqual(caches.reclaim_rust_caches(self.repository, now=self.now), 0)
                self.assertTrue((profile / "deps/artifact").exists())
        with mock.patch("subprocess.run", side_effect=OSError("process inspection failed")):
            self.assertEqual(caches.reclaim_rust_caches(self.repository, now=self.now), 0)
        self.assertTrue((profile / "deps/artifact").exists())

    def test_build_starting_before_lock_acquisition_is_detected_before_deletion(self):
        import local_stand_rust_caches as caches
        profile = self.cache("debug")
        snapshots = [subprocess.CompletedProcess([], 0, value, "") for value in (
            "12 /usr/bin/python3\n", "12 /usr/bin/cargo\n")]
        with mock.patch("subprocess.run", side_effect=snapshots):
            self.assertEqual(caches.reclaim_rust_caches(self.repository, now=self.now), 0)
        self.assertTrue((profile / "deps/artifact").exists())

    def test_size_budget_reclaims_oldest_inactive_profile_even_if_built_today(self):
        import local_stand_rust_caches as caches
        older = self.cache("debug", age=600, contents=b"x" * 2**21)
        newer = self.cache("analysis/debug", age=60, contents=b"y" * 2**21)
        with mock.patch.object(caches, "MAX_CACHE_BYTES", 3 * 2**20, create=True):
            self.assertEqual(caches.reclaim_rust_caches(self.repository, now=self.now), 1)
            self.assertFalse((older / "deps").exists())
            self.assertEqual((newer / "deps/artifact").stat().st_size, 2**21)
            self.assertEqual(caches.reclaim_rust_caches(self.repository, now=self.now), 0)

    def test_symbolic_cache_paths_and_unmarked_directories_are_preserved(self):
        import local_stand_rust_caches as caches
        base = self.repository
        for index, part in enumerate(("target", "target/debug", "target/debug/deps",
                                     "target/debug/.fingerprint", "target/debug/.cargo-lock")):
            with self.subTest(part=part):
                self.repository = base / str(index)
                profile = self.cache("debug")
                selected = self.repository / part
                retained = self.repository / "retained"
                selected.rename(retained)
                selected.symlink_to(retained)
                self.assertEqual(caches.reclaim_rust_caches(self.repository, now=self.now), 0)
                self.assertEqual((profile / "deps/artifact").read_bytes(), b"compiled dependency")
        self.repository = base / "unmarked"
        profile = self.cache("debug")
        (profile / ".cargo-lock").unlink()
        self.assertEqual(caches.reclaim_rust_caches(self.repository, now=self.now), 0)
        self.assertTrue((profile / "deps/artifact").exists())

    @unittest.skipUnless(shutil.which("cargo"), "real Cargo build lock requires Cargo")
    def test_real_cargo_build_lock_protects_cache_even_when_process_scan_misses_the_builder(self):
        import local_stand_rust_caches as caches
        profile = self.cache("debug")
        fixture = self.repository / "fixture"
        (fixture / "src").mkdir(parents=True)
        (fixture / "Cargo.toml").write_text(
            '[package]\nname = "cache-lock-fixture"\nversion = "0.1.0"\nedition = "2021"\n')
        (fixture / "src/main.rs").write_text("fn main() {}")
        ready = self.repository / "ready"
        (fixture / "build.rs").write_text('''fn main() {
    let ready = std::env::var("CACHE_CLEANUP_READY").unwrap();
    std::fs::write(&ready, b"ready").unwrap();
    while std::path::Path::new(&ready).exists() {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}''')
        process = subprocess.Popen([shutil.which("cargo"), "build", "--offline",
            "--manifest-path", str(fixture / "Cargo.toml"), "--target-dir", str(profile.parent)],
            env={**os.environ, "CACHE_CLEANUP_READY": str(ready)},
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, start_new_session=True)
        def stop():
            if process.poll() is None:
                os.killpg(process.pid, signal.SIGKILL)
            process.communicate(timeout=5)
        self.addCleanup(stop)
        deadline = time.monotonic() + 30
        while not ready.exists() and process.poll() is None and time.monotonic() < deadline:
            time.sleep(0.02)
        if not ready.exists():
            stop()
            self.fail("Cargo fixture never acquired its build lock: " + process.stderr.read())
        with mock.patch("subprocess.run", return_value=subprocess.CompletedProcess([], 0, "12 python3\n", "")), \
                mock.patch.object(caches, "MAX_CACHE_BYTES", 0):
            self.assertEqual(caches.reclaim_rust_caches(self.repository, now=self.now), 0)
        self.assertTrue((profile / "deps/artifact").exists())
        ready.unlink()
        _, stderr = process.communicate(timeout=30)
        self.assertEqual(process.returncode, 0, stderr)

    def test_startup_reclaims_caches_before_initialization_for_both_launchers(self):
        import factory_local_stand as factory
        import local_stand_launcher as launcher
        import local_stand_test_environments as environments
        base = self.repository
        for command in ("local", "factory"):
            with self.subTest(command=command):
                self.repository = base / command / "source"
                profile = self.cache("debug")
                root = base / command / "stand"
                (root / "evidence").mkdir(parents=True)
                (root / "evidence/factory-github-connection.json").write_text("{}")
                with mock.patch.object(launcher, "REPOSITORY", self.repository), \
                        mock.patch.object(environments, "reclaim_test_caches", return_value=0), \
                        mock.patch.object(factory.model_session, "check_access", return_value=["fixture"]), \
                        mock.patch.object(launcher.initializer, "initialize", side_effect=RuntimeError("initialization boundary")), \
                        mock.patch("subprocess.run", return_value=subprocess.CompletedProcess([], 0, "12 python3\n", "")):
                    with self.assertRaisesRegex(RuntimeError, "initialization boundary"):
                        if command == "local":
                            launcher.up(launcher.parse_arguments(["up", "--root", str(root)]))
                        else:
                            factory.run_triage_stand(root, None, None)
                self.assertFalse((profile / "deps").exists(), "cleanup must precede native/image builds")

    def test_unreadable_target_does_not_prevent_startup_cleanup_from_returning(self):
        import local_stand_rust_caches as caches
        profile = self.cache("debug")
        original = Path.lstat
        def inspect(path, *args, **kwargs):
            if path == self.repository / "target":
                raise PermissionError("target access denied")
            return original(path, *args, **kwargs)
        with mock.patch.object(Path, "lstat", inspect):
            self.assertEqual(caches.reclaim_rust_caches(self.repository, now=self.now), 0)
        self.assertTrue((profile / "deps/artifact").exists())

    def test_unmarked_output_does_not_evict_a_recent_valid_cache_from_the_budget(self):
        import local_stand_rust_caches as caches
        unknown = self.cache("unknown/debug", age=60, contents=b"x" * 2**22)
        (unknown / ".cargo-lock").unlink()
        recent = self.cache("debug", age=30, contents=b"y" * 2**20)
        with mock.patch.object(caches, "MAX_CACHE_BYTES", 2 * 2**20):
            self.assertEqual(caches.reclaim_rust_caches(self.repository, now=self.now), 0)
        self.assertTrue((recent / "deps/artifact").exists())
        self.assertTrue((unknown / "deps/artifact").exists())
