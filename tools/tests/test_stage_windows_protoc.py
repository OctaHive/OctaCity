"""Exercise the Windows compiler setup with a ZIP and GitHub runner files."""

from contextlib import redirect_stderr, redirect_stdout
import hashlib
import io
import os
from pathlib import Path
import re
import sys
import tempfile
import unittest
from unittest import mock
from zipfile import ZipFile

REPOSITORY = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPOSITORY / "tools"))
import stage_windows_protoc as STAGER  # noqa: E402


class WindowsProtocStagingTests(unittest.TestCase):
    def test_windows_build_jobs_use_the_platform_aware_protoc_setup(self):
        for workflow_name, job in (
            ("ci.yml", "quality"),
            ("release.yml", "package"),
            ("backend-contracts.yml", "released-host"),
            ("backend-contracts.yml", "windows-microsandbox-preview"),
        ):
            with self.subTest(workflow=workflow_name, job=job):
                workflow = (REPOSITORY / ".github/workflows" / workflow_name).read_text(encoding="utf-8")
                job_body = re.split(r"\n  [\w-]+:\n", workflow.split(f"\n  {job}:\n", 1)[1], maxsplit=1)[0]
                self.assertIn("uses: ./octacity/.github/actions/setup-protoc", [line.strip() for line in job_body.splitlines()])
                self.assertNotRegex(job_body, r"(?m)^\s+tool: protoc$")

    def test_setup_extracts_and_exports_the_verified_protoc_without_external_tools(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            environment = root / "runner environment"
            path = root / "runner path"
            descriptor = "include/google/protobuf/descriptor.proto"
            buffer = io.BytesIO()
            with ZipFile(buffer, "w") as archive:
                archive.writestr("bin/protoc.exe", b"pinned Windows compiler")
                archive.writestr(descriptor, b"pinned descriptors")
            payload = buffer.getvalue()
            response = io.BytesIO(payload)
            response.headers = {"Content-Length": str(len(payload))}
            asset = {**STAGER.PROTOC_ARCHIVE, "sha256": hashlib.sha256(payload).hexdigest()}
            stdout = io.StringIO()
            with (
                mock.patch.dict(os.environ, {
                    "RUNNER_ARCH": "X64", "RUNNER_TEMP": str(root), "PATH": "",
                    "GITHUB_ENV": str(environment), "GITHUB_PATH": str(path),
                }),
                mock.patch.object(STAGER, "PROTOC_ARCHIVE", asset),
                mock.patch("pinned_source_archive.urlopen", return_value=response),
                redirect_stdout(stdout),
            ):
                self.assertEqual(STAGER.main(), 0)
            compiler = Path(environment.read_text(encoding="utf-8").removeprefix("PROTOC=").strip())
            self.assertEqual(compiler.name, "protoc.exe")
            self.assertEqual(stdout.getvalue().strip(), str(compiler))
            self.assertEqual(compiler.read_bytes(), b"pinned Windows compiler")
            self.assertEqual((compiler.parent.parent / descriptor).read_bytes(), b"pinned descriptors")
            self.assertEqual(path.read_text(encoding="utf-8").splitlines(), [str(compiler.parent)])

    def test_setup_rejects_an_archive_that_does_not_match_the_pin(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            response = io.BytesIO(b"unexpected archive bytes")
            response.headers = {}
            stderr = io.StringIO()
            with (
                mock.patch.dict(os.environ, {
                    "RUNNER_ARCH": "X64", "RUNNER_TEMP": str(root), "GITHUB_ENV": str(root / "env"),
                    "GITHUB_PATH": str(root / "path"),
                }),
                mock.patch("pinned_source_archive.urlopen", return_value=response),
                redirect_stderr(stderr),
            ):
                self.assertEqual(STAGER.main(), 1)
            self.assertIn("checksum mismatch", stderr.getvalue())
            self.assertEqual(list(root.iterdir()), [])
