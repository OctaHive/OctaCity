"""Contract of the test verdict consumed by Delivery's GitHub check."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


REPOSITORY = Path(__file__).resolve().parents[2]


class DeliveryPrTestCheckTest(unittest.TestCase):
    def test_only_completed_assertions_produce_an_actionable_verdict(self):
        cases = {
            "passing": ("self.assertEqual(4, 4)", 0, "verdict=passed\n"),
            "regression": ("self.assertEqual(3, 4)", 0, "verdict=failed\n"),
            "environment": ("raise OSError('fixture unavailable')", 2, ""),
            "skipped": ("self.skipTest('fixture unavailable')", 2, ""),
            "mixed": ("self.assertEqual(3, 4)", 2, ""),
        }
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name, (body, exit_code, verdict) in cases.items():
                with self.subTest(name=name):
                    fixture = "import unittest\nclass Contract(unittest.TestCase):\n"
                    fixture += f"    def test_result(self):\n        {body}\n"
                    if name == "mixed":
                        fixture += "    def test_other(self):\n        raise OSError('fixture unavailable')\n"
                    (root / f"{name}.py").write_text(fixture, encoding="utf-8")
                    output = root / f"{name}.output"
                    result = subprocess.run(
                        [sys.executable, "-m", "tools.run_delivery_pr_tests", "--github-output", str(output), name],
                        cwd=REPOSITORY,
                        env={**os.environ, "PYTHONPATH": str(root)},
                        capture_output=True,
                        text=True,
                        timeout=15,
                    )
                    self.assertEqual(result.returncode, exit_code, result.stderr)
                    self.assertEqual(output.read_text(encoding="utf-8") if output.exists() else "", verdict)
