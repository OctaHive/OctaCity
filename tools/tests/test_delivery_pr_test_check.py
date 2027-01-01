"""Contract of the test verdict consumed by Delivery's GitHub check."""

import os
from pathlib import Path
import json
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


class ProductCiTestCheckTest(unittest.TestCase):
    def run_report(self, kind, status, log="", report=None, head=None):
        # Cargo's exit code alone is shared by compilation, test and runner failures.
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            output = root / "github-output"
            command = [sys.executable, "-m", "tools.run_product_ci_tests", "--github-output", str(output)]
            script = f"print({log!r}); raise SystemExit({status})"
            if report is not None:
                report_path = root / "test-report.json"
                script = f"from pathlib import Path; Path({str(report_path)!r}).write_text({json.dumps(report)!r}); " + script
                command.extend(("--report", str(report_path)))
            if head is None:
                head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=REPOSITORY, text=True).strip()
            result = subprocess.run(
                [*command, kind, "--", sys.executable, "-c", script],
                cwd=REPOSITORY,
                env={**os.environ, "OCTACITY_CI_PR_HEAD": head},
                capture_output=True,
                text=True,
                check=False,
                timeout=15,
            )
            return result.returncode, output.read_text(encoding="utf-8") if output.exists() else ""

    def test_only_completed_rust_assertions_can_request_rework(self):
        passed = "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out"
        failed = """\
---- changes_are_visible stdout ----

thread 'changes_are_visible' panicked at src/lib.rs:3:4:
assertion `left == right` failed

failures:
    changes_are_visible

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out
error: 1 target failed:
    `--lib`
"""
        for log, code, expected in (
            (passed, 0, (0, "verdict=passed\n")),
            (passed.replace("1 passed", "0 passed"), 0, (2, "")),
            (failed, 101, (101, "verdict=failed\n")),
            (failed.replace("1 target failed", "2 targets failed"), 101, (101, "")),
            (failed.replace("assertion `left == right` failed", "database connection was closed"), 101, (101, "")),
            ("error: could not compile product", 101, (101, "")),
            (failed, 137, (137, "")),
        ):
            with self.subTest(log=log, status=code):
                self.assertEqual(self.run_report("rust", code, log), expected)

        self.assertEqual(self.run_report("rust", 101, failed, head="0" * 40), (101, ""))

    def test_ui_unit_report_cannot_turn_startup_or_unhandled_errors_into_a_regression(self):
        def report(state, errors, message=""):
            return {
                "success": state == "passed",
                "numTotalTests": 1,
                "numPassedTests": int(state == "passed"),
                "numFailedTests": int(state == "failed"),
                "testResults": [{
                    "status": state,
                    "message": message,
                    "assertionResults": [{"status": state, "failureMessages": errors}],
                }],
            }

        passed = report("passed", [])
        failed = report("failed", ["AssertionError: expected 1 to equal 2"])
        cases = (
            (0, "", passed, (0, "verdict=passed\n")),
            (1, "", failed, (1, "verdict=failed\n")),
            (1, "Vitest caught 1 unhandled error during the test run.", failed, (1, "")),
            (1, "", report("failed", ["Error: test timed out"]), (1, "")),
            (1, "", report("failed", ["AssertionError: expected 1"], "Fixture failed to start"), (1, "")),
            (1, "", {}, (1, "")),
            (0, "", {"success": True, "testResults": []}, (2, "")),
        )
        for code, log, value, expected in cases:
            with self.subTest(code=code, log=log, report=value):
                self.assertEqual(self.run_report("vitest", code, log, value), expected)

    def test_browser_report_confirms_assertions_and_rejects_worker_failures(self):
        def report(status, result_status, errors, *run_errors):
            return {
                "errors": list(run_errors),
                "stats": {"expected": int(status == "expected"), "unexpected": int(status == "unexpected"),
                          "skipped": 0, "flaky": 0},
                "suites": [{"specs": [{"tests": [{
                    "status": status, "expectedStatus": "passed",
                    "results": [{"status": result_status, "errors": [{"message": e} for e in errors]}],
                }]}]}],
            }

        assertion = ["Error: expect(page).toHaveScreenshot(expected) failed"]
        cases = (
            (0, report("expected", "passed", []), (0, "verdict=passed\n")),
            (1, report("unexpected", "failed", assertion), (1, "verdict=failed\n")),
            (1, report("unexpected", "failed", ["Error: \x1b[2mexpect(\x1b[22mreceived).toBe(expected)"]),
             (1, "verdict=failed\n")),
            (1, report("unexpected", "failed", assertion, {"message": "worker disappeared"}), (1, "")),
            (1, report("unexpected", "timedOut", assertion), (1, "")),
            (1, report("unexpected", "failed", ["Error: browserType.launch: browser closed"]), (1, "")),
        )
        for code, value, expected in cases:
            with self.subTest(code=code, report=value):
                self.assertEqual(self.run_report("playwright", code, report=value), expected)
