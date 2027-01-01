"""Contracts for the portable local-stand CI gates and their diagnostics."""

import os
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import textwrap
import unittest


REPOSITORY = Path(__file__).resolve().parents[2]
CI = REPOSITORY / ".github/workflows/ci.yml"
SECURITY = REPOSITORY / ".github/workflows/security.yml"
PRODUCT_MERGE_RULES = REPOSITORY / "config/github/product-merge-ruleset.json"


class LocalStandCiContractTests(unittest.TestCase):
    def test_merge_rule_requires_the_product_jobs_directly_from_github_actions(self):
        rule = json.loads(PRODUCT_MERGE_RULES.read_text(encoding="utf-8"))
        self.assertEqual(rule["target"], "branch")
        self.assertEqual(rule["enforcement"], "active")
        self.assertEqual(rule["bypass_actors"], [])
        self.assertEqual(rule["conditions"]["ref_name"], {"include": ["refs/heads/main"], "exclude": []})
        requirement, = rule["rules"]
        self.assertEqual(requirement["type"], "required_status_checks")
        self.assertTrue(requirement["parameters"]["strict_required_status_checks_policy"])
        self.assertEqual(
            {(check["context"], check["integration_id"]) for check in requirement["parameters"]["required_status_checks"]},
            {("quality (ubuntu-24.04)", 15368), ("quality (macos-15)", 15368),
             ("quality (windows-2025)", 15368), ("operator console", 15368), ("coverage", 15368)},
        )
        workflow = CI.read_text(encoding="utf-8")
        for job in ("quality", "console", "coverage"):
            with self.subTest(job=job):
                header = workflow.split(f"\n  {job}:\n", 1)[1].split("\n    steps:", 1)[0]
                self.assertNotRegex(header, r"(?m)^    (?:if|needs|continue-on-error):")

    def test_delivery_branches_use_pull_request_ci_without_a_duplicate_push_run(self):
        events = CI.read_text(encoding="utf-8").split("\non:\n", 1)[1].split("\npermissions:", 1)[0]
        self.assertIn("  workflow_call:\n", events)
        push, pull_request = events.split("  pull_request:\n", 1)
        self.assertFalse(pull_request.strip(), "pull request CI must stay unfiltered")
        branch_rules = push.split("  push:\n    branches:\n", 1)[1]
        patterns = re.findall(r'^      - "([^"]+)"$', branch_rules, re.MULTILINE)

        for branch, starts_ci in (
            ("octacity/delivery/candidate", False),
            ("octacity/delivery/rework/candidate", False),
            ("main", True),
            ("feature/ordinary-change", True),
            ("octacity/delivery-tools/change", True),
        ):
            with self.subTest(branch=branch):
                matched = False
                for pattern in patterns:
                    # GitHub's double wildcard can also match path separators.
                    glob = pattern.removeprefix("!")
                    regex = re.escape(glob).replace(r"\*\*", ".*").replace(r"\*", "[^/]*")
                    if re.fullmatch(regex, branch):
                        matched = not pattern.startswith("!")
                self.assertEqual(matched, starts_ci)

    def test_quality_installs_the_locked_ui_framework_before_repository_tool_tests(self):
        job = CI.read_text(encoding="utf-8").split("  quality:\n", 1)[1]
        steps = job.split("      - ")[1:]
        prerequisites = (
            ("uses: actions/setup-node@", "node-version-file: octacity/ui/.node-version"),
            ("uses: pnpm/action-setup@", "package_json_file: octacity/ui/package.json"),
            ("run: pnpm install --frozen-lockfile --ignore-scripts", "working-directory: octacity/ui"),
            ("run: python3 -m unittest discover -s tools/tests -v", "working-directory: octacity"),
        )
        previous = -1
        for command, contract in prerequisites:
            with self.subTest(command=command):
                matching = [(index, step) for index, step in enumerate(steps) if command in step]
                self.assertEqual(len(matching), 1, f"quality must declare {command} exactly once")
                index, step = matching[0]
                self.assertGreater(index, previous, "the real-framework test needs installed dependencies first")
                self.assertIn(contract, step)
                self.assertNotIn("continue-on-error", step)
                self.assertNotIn("if:", step, "tool test prerequisites are required in every quality job")
                previous = index

    def test_container_gate_builds_every_arm64_target_and_runs_portable_contracts(self):
        workflow = CI.read_text(encoding="utf-8")
        job = workflow.split("  local-stand-containers:\n", 1)[1].split(
            "  local-stand-native-staging:\n", 1
        )[0]

        self.assertIn("runs-on: ubuntu-24.04-arm", job)
        self.assertIn("python3 tools/build_local_stand_images.py", job)
        self.assertIn("docker compose", job)
        self.assertIn("config --format json", job)
        self.assertIn("tools.tests.test_build_local_stand_gateway", job)
        self.assertIn("tools.tests.test_local_stand_launcher", job)
        self.assertIn("tools.tests.test_bootstrap_local_stand", job)
        self.assertIn("python3 tools/check_local_stand_logs.py", job)

    def test_native_gate_stages_and_validates_the_complete_apple_silicon_bundle(self):
        workflow = CI.read_text(encoding="utf-8")
        job = workflow.split("  local-stand-native-staging:\n", 1)[1].split(
            "  local-stand-apple-silicon:\n", 1
        )[0]

        self.assertIn("runs-on: macos-15", job)
        self.assertIn("tools/stage_local_stand_native.py all", job)
        self.assertIn("tools/configure_local_stand_server.py", job)
        self.assertIn("tools/configure_local_stand_agent.py", job)
        credential = "configuration-validation-only"
        self.assertIn(credential, job)
        self.assertLess(
            job.index(credential), job.index("tools/configure_local_stand_agent.py")
        )
        self.assertIn("report_native_staging_failure", job)
        self.assertIn("trap report_native_staging_failure EXIT", job)
        self.assertIn("python3 tools/check_local_stand_logs.py", job)
        staging_step_header = job.split(
            "      - name: Stage every native input and validate generated configurations\n",
            1,
        )[1].split("        shell: bash\n", 1)[0]
        self.assertIn("GITHUB_TOKEN: ${{ github.token }}", staging_step_header)
        self.assertNotIn("continue-on-error", job)

    def test_apple_silicon_gate_is_opt_in_and_runs_the_complete_idempotent_lifecycle(self):
        workflow = CI.read_text(encoding="utf-8")
        job = workflow.split("  local-stand-apple-silicon:\n", 1)[1].split(
            "  quality:\n", 1
        )[0]

        self.assertIn("group: octacity-release", job)
        self.assertIn(
            "labels: [self-hosted, macOS, ARM64, octacity-microsandbox]", job
        )
        self.assertIn("group: octacity-local-stand-apple-silicon", job)
        self.assertIn("cancel-in-progress: false", job)
        self.assertIn("persist-credentials: false", job)
        self.assertIn("if: github.event_name != 'pull_request'", job)
        self.assertIn("vars.OCTACITY_APPLE_SILICON_LOCAL_STAND == 'true'", job)
        self.assertIn("Require a clean dedicated stand namespace", job)
        self.assertIn('install -m 0600 /dev/null "${evidence}/lifecycle.log"', job)
        self.assertIn('install -m 0600 /dev/null "${evidence}/runtime-running.log"', job)
        self.assertGreaterEqual(job.count("tools/local-stand up"), 3)
        self.assertGreaterEqual(job.count("tools/local-stand down"), 2)
        self.assertIn("verify_local_stand_integration.py", job)
        self.assertGreaterEqual(job.count("observe --receipt"), 2)
        self.assertIn('status["state"] == "stopped"', job)
        self.assertIn("python3 tools/check_local_stand_logs.py", job)
        self.assertIn("--confirm DELETE-OCTACITY-LOCAL-STAND", job)
        self.assertNotIn("continue-on-error", job)

    def test_committed_secret_scan_runs_for_local_stand_changes(self):
        workflow = SECURITY.read_text(encoding="utf-8")

        self.assertIn("  pull_request:\n", workflow)
        for path in (
            '      - "compose.yaml"',
            '      - "deployment/local-stand/**"',
            '      - "tools/*local_stand*.py"',
        ):
            self.assertGreaterEqual(workflow.count(path), 2)
        self.assertIn("gitleaks dir --config octacity/.gitleaks.toml", workflow)


@unittest.skipUnless(os.name == "posix" and shutil.which("bash"), "requires Bash")
class DeliveryPrCiContractTests(unittest.TestCase):
    def test_delivery_tests_check_reports_only_the_collected_verdict(self):
        workflow = CI.read_text(encoding="utf-8")
        _, separator, check = workflow.partition("\n  delivery-tests:\n")
        self.assertTrue(separator, "the monitor needs a separate Delivery tests job")
        check = check.split("\n  quality:\n", 1)[0]
        self.assertIn("name: Delivery tests", check)
        self.assertIn("needs: [delivery-test-verdict, console, coverage, delivery-product-proof]", check)
        self.assertIn("!cancelled() && github.event_name == 'pull_request'", check)
        self.assertIn("needs.delivery-product-proof.outputs.regressions != ''", check)
        self.assertIn("needs.delivery-test-verdict.outputs.verdict == 'failed'", check)
        for output in (
            "needs.delivery-test-verdict.outputs.verdict",
            "needs.console.outputs.unit_verdict",
            "needs.console.outputs.browser_verdict",
            "needs.coverage.outputs.rust_verdict",
            "needs.coverage.outputs.postgres_verdict",
            "needs.coverage.outputs.minio_verdict",
        ):
            self.assertIn(f"{output} == 'passed'", check)

        command = textwrap.dedent(check.split("        run: |\n", 1)[1])
        for portable, regressions, expected in (
            ("passed", "", 0), ("", "", 0), ("failed", "", 1), ("", "Rust, UI browser", 1),
        ):
            with self.subTest(portable=portable, regressions=regressions):
                result = subprocess.run(
                    [shutil.which("bash"), "--noprofile", "--norc", "-c", command],
                    env={**os.environ, "PORTABLE_VERDICT": portable, "PRODUCT_REGRESSIONS": regressions},
                    check=False, capture_output=True, timeout=10,
                )
                self.assertEqual(result.returncode, expected, result.stderr)

    def test_only_product_failures_with_passing_checks_on_the_exact_base_are_confirmed(self):
        workflow = CI.read_text(encoding="utf-8")
        proof = workflow.split("\n  delivery-product-proof:\n", 1)[1].split("\n  delivery-tests:\n", 1)[0]
        command = textwrap.dedent(proof.split("        run: |\n", 1)[1])
        gh = r'''
gh() {
  case "$*" in
    *"/actions/workflows/ci.yml/runs"*)
      [[ "$*" == *"head_sha=$BASE_SHA"* && "$*" == *"branch=$BASE_REF"* && "$*" == *"event=push"* ]] || return 92
      case "$PROVIDER_STATE" in
        offline) return 1 ;;
        no-run) return 0 ;;
      esac
      printf '%s\t%s\n' 42 3 ;;
    *"/actions/runs/42/attempts/3/jobs"*) printf '%s\n' "$BASE_JOBS" ;;
    *) return 93 ;;
  esac
}
'''
        for state, jobs, expected in (
            ("ok", "coverage\noperator console", "regressions=Rust, UI browser\n"),
            ("ok", "operator console", "regressions=UI browser\n"),
            ("ok", "", ""),
            ("no-run", "coverage", ""),
            ("offline", "coverage", ""),
        ):
            with self.subTest(state=state, jobs=jobs), tempfile.TemporaryDirectory() as directory:
                output = Path(directory) / "output"
                output.touch()
                result = subprocess.run(
                    [shutil.which("bash"), "--noprofile", "--norc", "-c", gh + command],
                    env={**os.environ, "PROVIDER_STATE": state, "BASE_JOBS": jobs,
                         "GITHUB_REPOSITORY": "example/project", "GITHUB_OUTPUT": str(output),
                         "BASE_SHA": "a" * 40, "BASE_REF": "main", "RUST_VERDICT": "failed",
                         "UI_BROWSER_VERDICT": "failed", "MINIO_VERDICT": "", "POSTGRES_VERDICT": "passed",
                         "UI_UNIT_VERDICT": "passed"},
                    check=False, capture_output=True, text=True, timeout=10,
                )
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(output.read_text(encoding="utf-8"), expected)

    def test_verdict_collection_reuses_the_existing_product_test_commands(self):
        workflow = CI.read_text(encoding="utf-8")
        console = workflow.split("\n  console:\n", 1)[1].split("\n  delivery-test-verdict:\n", 1)[0]
        coverage = workflow.split("\n  coverage:\n", 1)[1]
        for job, verdict, step, command in (
            (console, "unit", "unit", "pnpm test:unit"),
            (console, "browser", "browser", "pnpm test:browser"),
            (coverage, "rust", "rust", "cargo llvm-cov --workspace --all-features"),
            (coverage, "postgres", "postgres", "-p octacity-server-store-postgres --tests"),
            (coverage, "minio", "minio", "-p octacity-artifact-s3 --test minio"),
        ):
            self.assertIn(f"{verdict}_verdict: ${{{{ steps.{step}.outputs.verdict }}}}", job)
            test_step = job.split(f"        id: {step}\n", 1)[1].split("\n      - ", 1)[0]
            self.assertIn("run_product_ci_tests", test_step)
            self.assertIn(command, test_step)
            self.assertNotIn("continue-on-error", test_step)


@unittest.skipUnless(os.name == "posix" and shutil.which("bash"), "requires Bash")
class LocalStandPortableDiagnosticsTests(unittest.TestCase):
    def run_portable_step(self, failed_stage, output):
        workflow = CI.read_text(encoding="utf-8")
        step = workflow.split(
            "      - name: Validate local-stand policies, Compose, and portable contracts\n", 1
        )[1].split("      - name:", 1)[0]
        script = textwrap.dedent(step.split("        run: |\n", 1)[1])
        peers = r'''python3() {
          case "$1" in
            tools/init_local_stand.py) stage=init ;;
            -m) stage=contracts ;;
            tools/check_local_stand_logs.py) "$TEST_PYTHON" "$@"; return $? ;;
            *) return 0 ;;
          esac
          if [[ "$stage" == "$FAILED_STAGE" ]]; then
            printf '%s\n' "$STAGE_OUTPUT"
            return 17
          fi
          printf '%s\n' "fixture $stage completed"
        }
        docker() { return 0; }
        '''
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            secrets = root / "octacity-local-stand-portable" / "secrets"
            secrets.mkdir(parents=True)
            (secrets / "fixture-secret").write_text("synthetic-private-value")
            return subprocess.run(
                [shutil.which("bash"), "--noprofile", "--norc", "-c", peers + script],
                cwd=REPOSITORY,
                env={**os.environ, "RUNNER_TEMP": str(root), "TEST_PYTHON": sys.executable,
                     "FAILED_STAGE": failed_stage, "STAGE_OUTPUT": output},
                capture_output=True, text=True, check=False,
            )

    def test_failures_print_safe_diagnostics_and_keep_the_original_exit_status(self):
        for stage in ("init", "contracts"):
            with self.subTest(stage=stage):
                result = self.run_portable_step(stage, "fixture portable contract failed")
                self.assertEqual(result.returncode, 17, result.stderr)
                self.assertIn("fixture portable contract failed", result.stdout)

    def test_unsafe_failure_logs_are_withheld_without_replacing_the_original_status(self):
        result = self.run_portable_step("contracts", "synthetic-private-value")
        self.assertEqual(result.returncode, 17, result.stderr)
        self.assertNotIn("synthetic-private-value", result.stdout + result.stderr)
        self.assertIn("refusing to emit", result.stderr)

    def test_success_retains_the_existing_checked_log_output(self):
        result = self.run_portable_step("", "")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("fixture contracts completed", result.stdout)


@unittest.skipUnless(os.name == "posix" and shutil.which("bash"), "requires Bash")
class LocalStandImageDiagnosticsTests(unittest.TestCase):
    def run_image_step(self, build_status, build_output):
        workflow = CI.read_text(encoding="utf-8")
        step = workflow.split(
            "      - name: Build and verify every Linux ARM64 local-stand image\n", 1
        )[1].split("\n  local-stand-native-staging:", 1)[0]
        script = textwrap.dedent(step.split("        run: |\n", 1)[1])
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            secrets = root / "octacity-local-stand-portable" / "secrets"
            secrets.mkdir(parents=True)
            (secrets / "fixture-secret").write_text("synthetic-private-value")
            executable = root / "python3"
            executable.write_text(
                f"#!{sys.executable}\n"
                "import os, sys\n"
                "if sys.argv[1] == 'tools/build_local_stand_images.py':\n"
                "    print(os.environ['BUILD_OUTPUT'])\n"
                "    sys.exit(int(os.environ['BUILD_STATUS']))\n"
                "os.execv(sys.executable, [sys.executable, *sys.argv[1:]])\n"
            )
            executable.chmod(0o700)
            return subprocess.run(
                [shutil.which("bash"), "--noprofile", "--norc", "-c", script],
                cwd=REPOSITORY,
                env={
                    **os.environ,
                    "PATH": str(root) + os.pathsep + os.defpath,
                    "RUNNER_TEMP": str(root),
                    "BUILD_STATUS": str(build_status),
                    "BUILD_OUTPUT": build_output,
                },
                capture_output=True,
                text=True,
                check=False,
            )

    def test_failed_build_prints_safe_diagnostics_and_preserves_exit_status(self):
        result = self.run_image_step(2, "fixture image verification failed")

        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn("fixture image verification failed", result.stdout)

    def test_successful_build_prints_safe_diagnostics(self):
        result = self.run_image_step(0, "fixture images verified")

        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("fixture images verified", result.stdout)

    def test_unsafe_diagnostics_are_withheld_for_success_and_failure(self):
        for build_status, expected_status in ((0, 2), (17, 17)):
            with self.subTest(build_status=build_status):
                result = self.run_image_step(build_status, "synthetic-private-value")

                self.assertEqual(result.returncode, expected_status)
                self.assertNotIn("synthetic-private-value", result.stdout + result.stderr)
                self.assertIn("refusing to emit", result.stderr)


if __name__ == "__main__":
    unittest.main()
