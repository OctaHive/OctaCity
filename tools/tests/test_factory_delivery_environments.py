import copy
import hashlib
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tempfile
import unittest
import uuid

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import factory_delivery_setup as setup


class ProjectVerificationEnvironmentTests(unittest.TestCase):
    def _project_verifier(self, root, checks, *, toolchain=None, failure_exit_codes=None, ui_environment=None,
                          launch_stderr=None):
        verifier = setup._verification_runner_source()
        source, protected, output, scratch = (root / part for part in ("source", "protected", "output", "scratch"))
        for path in (source, protected / "tests", output, scratch):
            path.mkdir(parents=True)
        namespace = root / "namespace.cjs"
        namespace.write_text(r"""
const child = require('node:child_process');
const spawn = child.spawnSync;
child.spawnSync = (command, args, options) => {
  if (command !== '/usr/bin/unshare') throw Error('missing namespace');
  const shellIndex = args.indexOf('check-namespace') - 1;
  // Only bypass the mounts and namespace entry on the test host. Run the
  // production supervisor and its exit-status protocol with the real command.
  const script = args[shellIndex].replaceAll('/usr/bin/unshare --map-root-user -- ', '');
  const env = { ...options.env };
  if (process.env.DELIVERY_TEST_TOOLCHAIN)
    env.PATH = process.env.DELIVERY_TEST_TOOLCHAIN + ':' + env.PATH;
  const noisyLaunch = process.env.DELIVERY_TEST_LAUNCH_STDERR && args.includes('--test');
  if (noisyLaunch) env.DELIVERY_TEST_LAUNCH_STDERR = process.env.DELIVERY_TEST_LAUNCH_STDERR;
  const startup = noisyLaunch ? '/bin/cat "$DELIVERY_TEST_LAUNCH_STDERR" >&2\n' : '';
  return spawn('/bin/sh', ['-c', startup + 'mount() { return 0; }\n' + script, ...args.slice(shellIndex + 1)],
    { ...options, env });
};
require('node:module').syncBuiltinESMExports();
""", encoding="utf-8")
        check = b"exit 0\n"
        (protected / "tests/verify.sh").write_bytes(check)
        (protected / "test-inventory.json").write_text(json.dumps({"files": [{
            "path": "verify.sh", "class": "regression", "artifact": {
                "encoded_size": len(check), "content_digest": hashlib.sha256(check).hexdigest(),
            },
        }]}), encoding="utf-8")

        def run(mode):
            for path in output.iterdir():
                path.unlink()
            schema = ({"identity": "factory.ticket-delivery.project-baseline", "version": "v1"}
                      if mode == "baseline" else {"identity": "factory.base.protected_validation_input", "version": "v4"})
            frozen = {"node": {"input_digest": "a" * 64, "deadline": 900},
                      "input": {"subject": {"base_revision": "base"}, "payload": {"schema": schema}},
                      "profile": {"model_or_tool": {"identity": "verifier"}}}
            (protected / "command-input.json").write_text(json.dumps(frozen), encoding="utf-8")
            policy = {"entrypoints": ["verify.sh"], "project_checks": checks, "isolate_checks": True,
                      "environment": {"identity": "project-offline"}, "criterion": {"identity": "test"}}
            if failure_exit_codes is not None:
                policy["check_failure_exit_codes"] = failure_exit_codes
            if ui_environment is not None:
                # The frozen v17 input selects the report protocol for either role.
                policy.update(ui_environment=str(ui_environment), offline_rust=True)
            if mode == "candidate":
                (protected / "validation-input.json").write_text(json.dumps({
                    "classes": ["regression"], "repository_checks": checks,
                    "candidate": {"candidate_revision": "2" * 40, "changeset_digest": "b" * 64},
                    "tests": {"content_digest": "c" * 64},
                }), encoding="utf-8")
            env = dict(os.environ)
            if toolchain is not None:
                env["DELIVERY_TEST_TOOLCHAIN"] = str(toolchain)
            if launch_stderr is not None:
                env["DELIVERY_TEST_LAUNCH_STDERR"] = str(launch_stderr)
            result = subprocess.run(["node", "--require", str(namespace), "--input-type=module", "-", mode,
                json.dumps(policy), str(protected), str(source), str(output)],
                input=verifier, capture_output=True, text=True, env=env)
            self.assertEqual(result.returncode, 0, result.stderr)
            return json.loads((output / ("baseline.json" if mode == "baseline" else "validation.json")).read_text(
                encoding="utf-8"))

        return source, run

    @unittest.skipUnless(os.name == "posix" and shutil.which("node"), "requires Node and POSIX shell")
    def test_project_plan_checks_the_baseline_and_the_exact_candidate(self):
        checks = [{"class": "repository.required", "argv": ["/bin/test", "-f", "ready"]}]
        with tempfile.TemporaryDirectory() as temporary:
            source, run = self._project_verifier(Path(temporary), checks)
            report = run("baseline")
            self.assertEqual((report["status"], report["finding"]), ("needs_input", "indeterminate"))
            self.assertEqual(report["test_classes"], [{"class": "repository.required", "outcome": "failed"}])
            (source / "ready").touch()
            report = run("candidate")
            self.assertEqual(report["classes"], [{"class": "regression", "outcome": "passed"},
                                                 {"class": "repository.required", "outcome": "passed"}])

    @unittest.skipUnless(os.name == "posix" and shutil.which("node"), "requires Node and POSIX shell")
    def test_project_node_requires_an_executed_test(self):
        argv = [shutil.which("node"), "--test"]
        checks = [{"class": "repository.node", "argv": argv}]
        with tempfile.TemporaryDirectory() as temporary:
            source, run = self._project_verifier(Path(temporary), checks)
            row = lambda: run("candidate")["classes"][1]
            self.assertEqual(row(), {"class": "repository.node", "outcome": "failed",
                "repository_failure": {"argv": argv, "reason": "no_tests_executed"}})
            argv.insert(1, "--no-warnings")
            self.assertEqual(row()["repository_failure"]["reason"], "no_tests_executed")
            argv[1:1] = ["--title", "project verifier"]
            self.assertEqual(row()["repository_failure"]["reason"], "no_tests_executed")

            argv.append("./contract.test.mjs")
            test = source / "contract.test.mjs"
            test.write_text("export const value = 1;\n", encoding="utf-8")
            self.assertEqual(row()["repository_failure"]["reason"], "no_tests_executed")
            self.assertEqual(run("baseline")["status"], "needs_input")
            test.write_text("import { test } from 'node:test';\ntest.skip('contract', () => {});\n", encoding="utf-8")
            self.assertEqual(row()["repository_failure"]["reason"], "no_tests_executed")
            self.assertEqual(run("baseline")["status"], "needs_input")
            test.write_text("import { test } from 'node:test';\ntest('contract', () => {});\n", encoding="utf-8")
            self.assertEqual(row(), {"class": "repository.node", "outcome": "passed"})

    @unittest.skipUnless(os.name == "posix" and shutil.which("node"), "requires Node and POSIX shell")
    def test_project_node_requires_evidence_with_node_cli_aliases(self):
        argv = [shutil.which("node")]
        checks = [{"class": "repository.node", "argv": argv}]
        with tempfile.TemporaryDirectory() as temporary:
            source, run = self._project_verifier(Path(temporary), checks)
            for options in (["--test=true"], ["--test_name_pattern", "contract", "--test"],
                            ["--max-old-space-size=256", "--test"]):
                with self.subTest(options=options):
                    argv[1:] = [*options, "--test_reporter=spec", "./contract.test.mjs"]
                    test = source / "contract.test.mjs"
                    test.write_text("export const value = 1;\n", encoding="utf-8")
                    self.assertEqual(run("candidate")["classes"][1], {
                        "class": "repository.node", "outcome": "failed",
                        "repository_failure": {"argv": argv, "reason": "no_tests_executed"},
                    })
                    self.assertEqual(run("baseline")["status"], "needs_input")
                    test.write_text("import { test } from 'node:test';\ntest('contract', () => {});\n", encoding="utf-8")
                    self.assertEqual(run("candidate")["classes"][1],
                                     {"class": "repository.node", "outcome": "passed"})

    @unittest.skipUnless(os.name == "posix" and shutil.which("node"), "requires Node and POSIX shell")
    def test_project_node_options_with_separate_values_cannot_skip_evidence(self):
        node = shutil.which("node")
        if "--test-random-seed" not in subprocess.check_output([node, "--help"], text=True):
            self.skipTest("requires Node with test randomization")
        argv = [node, "--test-random-seed", "123", "--test", "./contract.test.mjs"]
        with tempfile.TemporaryDirectory() as temporary:
            source, run = self._project_verifier(Path(temporary), [{"class": "repository.node", "argv": argv}])
            test = source / "contract.test.mjs"
            test.write_text("export const empty = true;\n", encoding="utf-8")
            self.assertEqual(run("candidate")["classes"][1], {
                "class": "repository.node", "outcome": "failed",
                "repository_failure": {"argv": argv, "reason": "no_tests_executed"},
            })
            self.assertEqual(run("baseline")["status"], "needs_input")
            test.write_text("import { test } from 'node:test';\ntest('contract', () => {});\n", encoding="utf-8")
            self.assertEqual(run("candidate")["classes"][1], {"class": "repository.node", "outcome": "passed"})

    @unittest.skipUnless(os.name == "posix" and shutil.which("node"), "requires Node and POSIX shell")
    def test_project_nodejs_requires_the_same_test_evidence_as_node(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            nodejs = root / "nodejs"
            nodejs.symlink_to(shutil.which("node"))
            argv = ["nodejs", "--test", "./contract.test.mjs"]
            source, run = self._project_verifier(
                root, [{"class": "repository.node", "argv": argv}], toolchain=root)
            test = source / "contract.test.mjs"
            test.write_text("export const value = 1;\n", encoding="utf-8")
            self.assertEqual(run("candidate")["classes"][1], {
                "class": "repository.node", "outcome": "failed",
                "repository_failure": {"argv": argv, "reason": "no_tests_executed"},
            })
            self.assertEqual(run("baseline")["status"], "needs_input")
            argv[0] = str(nodejs)
            test.write_text("import { test } from 'node:test';\ntest('contract', () => {});\n", encoding="utf-8")
            self.assertEqual(run("candidate")["classes"][1],
                             {"class": "repository.node", "outcome": "passed"})

    @unittest.skipUnless(os.name == "posix" and shutil.which("node"), "requires Node and POSIX shell")
    def test_project_node_script_owns_its_arguments(self):
        argv = [shutil.which("node"), "--no-warnings", "--import", "./setup.mjs", "./check.mjs", "--test"]
        with tempfile.TemporaryDirectory() as temporary:
            source, run = self._project_verifier(Path(temporary), [{"class": "repository.node", "argv": argv}])
            (source / "setup.mjs").write_text("", encoding="utf-8")
            (source / "check.mjs").write_text(
                "if (process.argv[2] !== '--test') process.exit(1);\n", encoding="utf-8")
            self.assertEqual(run("candidate")["classes"][1], {"class": "repository.node", "outcome": "passed"})
            argv[1:1] = ["--test", "--no-test"]
            self.assertEqual(run("candidate")["classes"][1], {"class": "repository.node", "outcome": "passed"})

    @unittest.skipUnless(os.name == "posix" and shutil.which("node"), "requires Node and POSIX shell")
    def test_project_node_uses_only_the_installed_runtime_for_a_test_verdict(self):
        node = shutil.which("node")
        argv = ["./tools/node", "--test", "./contract.test.mjs"]
        with tempfile.TemporaryDirectory() as temporary:
            source, run = self._project_verifier(Path(temporary), [{"class": "repository.node", "argv": argv}])
            (source / "contract.test.mjs").write_text(
                "import { test } from 'node:test';\ntest('contract', () => {});\n", encoding="utf-8")
            launcher = source / "tools/node"
            launcher.parent.mkdir()
            launcher.write_text(f'#!/bin/sh\nexec {shlex.quote(node)} "$@"\n', encoding="utf-8")
            launcher.chmod(0o700)
            for program in ("./tools/node", str(launcher)):
                with self.subTest(program=program):
                    argv[0] = program
                    self.assertEqual(run("candidate")["classes"][1], {
                        "class": "repository.node", "outcome": "indeterminate",
                        "preparation_failure": "assertion_result_missing",
                    })
                    self.assertEqual(run("baseline")["status"], "environment_unavailable")
            argv[0] = "node"
            self.assertEqual(run("candidate")["classes"][1], {"class": "repository.node", "outcome": "passed"})

    @unittest.skipUnless(os.name == "posix" and shutil.which("node"), "requires Node and POSIX shell")
    def test_project_node_keeps_checkout_hooks_out_of_the_report_process(self):
        node = shutil.which("node")
        argv = [node, "--test", "./contract.test.mjs"]
        with tempfile.TemporaryDirectory() as temporary:
            source, run = self._project_verifier(Path(temporary), [{"class": "repository.node", "argv": argv}])
            (source / "contract.test.mjs").write_text(
                "import { test } from 'node:test';\ntest('contract', () => {});\n", encoding="utf-8")
            (source / "setup.mjs").write_text("export function globalSetup() {}\n", encoding="utf-8")
            options = [["--import", "./setup.mjs"]]
            if "--test-global-setup" in subprocess.check_output([node, "--help"], text=True):
                options.append(["--test-global-setup=./setup.mjs"])
            for preload in options:
                with self.subTest(preload=preload):
                    argv[1:] = [*preload, "--test", "./contract.test.mjs"]
                    self.assertEqual(run("candidate")["classes"][1], {
                        "class": "repository.node", "outcome": "indeterminate",
                        "preparation_failure": "assertion_result_missing",
                    })
                    self.assertEqual(run("baseline")["status"], "environment_unavailable")

    @unittest.skipUnless(os.name == "posix" and shutil.which("node"), "requires Node and POSIX shell")
    def test_project_node_verdict_is_independent_of_console_output(self):
        node = shutil.which("node")
        argv = [node, "--test", "--test-reporter=dot", "./contract.test.mjs"]
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            log = root / "startup.log"
            log.touch()
            source, run = self._project_verifier(root, [{"class": "repository.node", "argv": argv}], launch_stderr=log)
            test = source / "contract.test.mjs"
            with self.subTest("large suite"):
                test.write_text("import { test } from 'node:test';\n"
                                "for (let index = 0; index < 1000; index++) "
                                "test(`contract for the saved baseline and candidate ${index}`, () => {});\n",
                                encoding="utf-8")
                self.assertEqual(run("candidate")["classes"][1], {"class": "repository.node", "outcome": "passed"})
                self.assertEqual(run("baseline")["status"], "completed")
            with self.subTest("noisy Node launcher and worker"):
                log.write_text("x" * (90 * 1024), encoding="utf-8")
                test.write_text("import { test } from 'node:test';\n"
                                "console.error('x'.repeat(90 * 1024));\ntest('contract', () => {});\n",
                                encoding="utf-8")
                self.assertEqual(run("candidate")["classes"][1], {"class": "repository.node", "outcome": "passed"})
                self.assertEqual(run("baseline")["status"], "completed")

    @unittest.skipUnless(os.name == "posix" and shutil.which("node"), "requires Node and POSIX shell")
    def test_project_node_missing_explicit_test_file_is_a_source_failure(self):
        argv = [shutil.which("node"), "--test", "./contract test.mjs"]
        with tempfile.TemporaryDirectory() as temporary:
            source, run = self._project_verifier(Path(temporary), [{"class": "repository.node", "argv": argv}])
            test = source / "contract test.mjs"
            test.write_text("import { test } from 'node:test';\ntest('contract', () => {});\n", encoding="utf-8")
            self.assertEqual(run("candidate")["classes"][1]["outcome"], "passed")
            test.unlink()
            self.assertEqual(run("candidate")["classes"][1], {
                "class": "repository.node", "outcome": "failed",
                "repository_failure": {"argv": argv, "reason": "test_load_failed"},
            })
            self.assertEqual(run("baseline")["status"], "needs_input")
            (source / "other.test.mjs").write_text(
                "import { test } from 'node:test';\ntest('other', () => {});\n", encoding="utf-8")
            argv.append("./other.test.mjs")
            self.assertEqual(run("candidate")["classes"][1], {
                "class": "repository.node", "outcome": "failed",
                "repository_failure": {"argv": argv, "reason": "test_load_failed"},
            })
            self.assertEqual(run("baseline")["status"], "needs_input")
            argv[2] = "./old/contract.test.mjs"
            parent = source / "old"
            parent.touch()
            for missing in ("file in place of its directory", "dangling symlink"):
                with self.subTest(missing=missing):
                    self.assertEqual(run("candidate")["classes"][1], {
                        "class": "repository.node", "outcome": "failed",
                        "repository_failure": {"argv": argv, "reason": "test_load_failed"},
                    })
                    self.assertEqual(run("baseline")["status"], "needs_input")
                if parent.is_file():
                    parent.unlink()
                    parent.mkdir()
                    (parent / "contract.test.mjs").symlink_to("removed.test.mjs")
            link = parent / "contract.test.mjs"
            link.unlink()
            link.symlink_to("../other.test.mjs")
            self.assertEqual(run("candidate")["classes"][1]["outcome"], "passed")
            link.unlink()
            external_test = Path(temporary) / "external.test.mjs"
            shutil.copyfile(source / "other.test.mjs", external_test)
            link.symlink_to(external_test)
            self.assertEqual(run("candidate")["classes"][1], {
                "class": "repository.node", "outcome": "failed",
                "repository_failure": {"argv": argv, "reason": "test_load_failed"},
            })
            self.assertEqual(run("baseline")["status"], "needs_input")
            argv.pop()
            argv[-1] = "./contract-*.test.mjs"
            unmatched = run("candidate")["classes"][1]
            self.assertIn(unmatched["outcome"], ("failed", "indeterminate"))
            if unmatched["outcome"] == "failed":
                self.assertEqual(unmatched["repository_failure"]["reason"], "no_tests_executed")

    @unittest.skipUnless(os.name == "posix" and shutil.which("node") and shutil.which("rustup"),
                         "requires Node, POSIX shell and the workspace Rust toolchain")
    def test_project_cargo_check_distinguishes_compiler_errors_and_missing_dependencies(self):
        cargo = Path(subprocess.check_output(["rustup", "which", "cargo"], text=True).strip())
        checks = [{"class": "repository.rust",
                   "argv": ["cargo", "check", "--locked", "--offline", "--all-targets", "-p", "octacity-server-factory"]}]
        with tempfile.TemporaryDirectory() as temporary:
            source, run = self._project_verifier(Path(temporary), checks, toolchain=cargo.parent)
            manifest = '[package]\nname = "octacity-server-factory"\nversion = "0.1.0"\nedition = "2021"\n'
            (source / "Cargo.toml").write_text(manifest, encoding="utf-8")
            (source / "src").mkdir()
            (source / "src/lib.rs").write_text(
                '#[deprecated]\nfn old() {}\npub fn broken() -> u32 { old(); "private-text" }\n', encoding="utf-8")
            subprocess.run([cargo, "generate-lockfile", "--offline"], cwd=source, check=True, capture_output=True)
            compiled = run("candidate")
            self.assertEqual(compiled["classes"][1], {
                "class": "repository.rust", "outcome": "failed",
                "repository_failure": {"argv": checks[0]["argv"], "reason": "tests_failed"},
            })
            checks[0]["argv"][0] = str(cargo)
            self.assertEqual(run("candidate")["classes"][1]["outcome"], "failed")

            (source / "Cargo.toml").write_text(
                manifest + '[dependencies]\noctacity-delivery-absent-fixture = "0.1"\n', encoding="utf-8")
            unavailable = run("candidate")
            self.assertEqual(unavailable["classes"][1], {
                "class": "repository.rust", "outcome": "indeterminate",
                "preparation_failure": "check_dependency_unavailable",
            })
            (source / "Cargo.toml").write_text(
                manifest + '[dependencies]\noctacity-delivery-absent-fixture = {path = "crates/missing"}\n',
                encoding="utf-8")
            self.assertEqual(run("candidate")["classes"][1], {
                "class": "repository.rust", "outcome": "failed",
                "repository_failure": {"argv": checks[0]["argv"], "reason": "tests_failed"},
            })
            checks[0]["argv"][0] = "/absent-program-in-delivery-fixture"
            missing_tool = run("candidate")
            self.assertEqual(missing_tool["classes"][1], {
                "class": "repository.rust", "outcome": "indeterminate",
                "preparation_failure": "toolchain_unavailable",
            })
            self.assertNotIn("private-text", json.dumps(compiled))

    @unittest.skipUnless(os.name == "posix" and shutil.which("node") and shutil.which("rustup"),
                         "requires Node, POSIX shell and the workspace Rust toolchain")
    def test_project_cargo_classifies_global_options_and_missing_workspace_members(self):
        cargo = Path(subprocess.check_output(["rustup", "which", "cargo"], text=True).strip())
        argv = [str(cargo), "check", "--locked", "--offline"]
        with tempfile.TemporaryDirectory() as temporary:
            source, run = self._project_verifier(Path(temporary), [{"class": "repository.rust", "argv": argv}],
                                                toolchain=cargo.parent)
            (source / "Cargo.toml").write_text('[package]\nname = "fixture"\nversion = "0.1.0"\n'
                '[dependencies]\noctacity-delivery-absent-fixture = "0.1"\n', encoding="utf-8")
            (source / "src").mkdir()
            (source / "src/lib.rs").touch()
            for color in ("never", "always"):
                with self.subTest(color=color):
                    argv[1:1] = ["--color", color]
                    report = run("candidate")
                    del argv[1:3]
                    self.assertEqual(report["classes"][1], {
                        "class": "repository.rust", "outcome": "indeterminate",
                        "preparation_failure": "check_dependency_unavailable",
                    })
            (source / "Cargo.toml").write_text('[workspace]\nmembers = ["crates/missing"]\n', encoding="utf-8")
            with self.subTest("missing workspace member"):
                self.assertEqual(run("candidate")["classes"][1], {
                    "class": "repository.rust", "outcome": "failed",
                    "repository_failure": {"argv": argv, "reason": "tests_failed"},
                })
            with self.subTest("required package renamed with a valid lockfile"):
                (source / "Cargo.toml").write_text('[package]\nname = "renamed-fixture"\nversion = "0.1.0"\n'
                                                  'edition = "2021"\n', encoding="utf-8")
                subprocess.run([cargo, "generate-lockfile", "--offline"], cwd=source, check=True, capture_output=True)
                argv.extend(["-p", "original-fixture"])
                self.assertEqual(run("candidate")["classes"][1], {
                    "class": "repository.rust", "outcome": "failed",
                    "repository_failure": {"argv": argv, "reason": "tests_failed"},
                })
                self.assertEqual(run("baseline")["status"], "needs_input")

            for kind in ("bin", "example", "test", "bench"):
                with self.subTest(missing_cargo_target=kind):
                    argv[-2:] = [f"--{kind}", "removed-contract"]
                    self.assertEqual(run("candidate")["classes"][1], {
                        "class": "repository.rust", "outcome": "failed",
                        "repository_failure": {"argv": argv, "reason": "tests_failed"},
                    })
                    self.assertEqual(run("baseline")["status"], "needs_input")

            with self.subTest("target selected across two packages"):
                (source / "Cargo.toml").write_text('[workspace]\nresolver = "2"\nmembers = ["first", "second"]\n',
                                                  encoding="utf-8")
                for name in ("first", "second"):
                    member = source / name
                    (member / "src").mkdir(parents=True)
                    (member / "src/lib.rs").touch()
                    (member / "Cargo.toml").write_text(
                        f'[package]\nname = "{name}"\nversion = "0.1.0"\nedition = "2021"\n', encoding="utf-8")
                subprocess.run([cargo, "generate-lockfile", "--offline"], cwd=source, check=True, capture_output=True)
                argv[-2:] = ["-p", "first", "-p", "second", "--example", "removed-contract"]
                self.assertEqual(run("candidate")["classes"][1], {
                    "class": "repository.rust", "outcome": "failed",
                    "repository_failure": {"argv": argv, "reason": "tests_failed"},
                })
                self.assertEqual(run("baseline")["status"], "needs_input")

    @unittest.skipUnless(os.name == "posix" and shutil.which("node") and shutil.which("make"),
                         "requires Node, make and POSIX shell")
    def test_project_argv_distinguishes_reviewed_failure_status_and_node_loading_error(self):
        checks = [{"class": "repository.make", "argv": [shutil.which("make"), "check"]},
                  {"class": "repository.node", "argv": [shutil.which("node"), "--test", "check.mjs"]}]
        with tempfile.TemporaryDirectory() as temporary:
            source, run = self._project_verifier(Path(temporary), checks, failure_exit_codes={"repository.make": [2]})
            (source / "Makefile").write_text("check:\n\tfalse\n", encoding="utf-8")
            (source / "check.mjs").write_text("import './absent-dependency.mjs';\n", encoding="utf-8")
            classes = {row["class"]: row for row in run("candidate")["classes"]}
            self.assertEqual(classes["repository.make"], {"class": "repository.make", "outcome": "failed",
                "repository_failure": {"argv": checks[0]["argv"], "reason": "tests_failed"}})
            self.assertEqual(classes["repository.node"], {"class": "repository.node", "outcome": "indeterminate",
                "preparation_failure": "check_dependency_unavailable"})

    @unittest.skipUnless(os.name == "posix" and shutil.which("node"), "requires Node and POSIX shell")
    def test_project_node_uses_a_failure_code_instead_of_assertion_text(self):
        argv = [shutil.which("node"), "--test", "./check.mjs"]
        with tempfile.TemporaryDirectory() as temporary:
            source, run = self._project_verifier(Path(temporary), [{"class": "repository.node", "argv": argv}])
            test = source / "check.mjs"
            argv.remove("--test")
            test.write_text("import assert from 'node:assert/strict';\n"
                            "assert.equal('actual', 'ERR_MODULE_NOT_FOUND');\n", encoding="utf-8")
            self.assertEqual(run("candidate")["classes"][1], {
                "class": "repository.node", "outcome": "failed",
                "repository_failure": {"argv": argv, "reason": "tests_failed"},
            })
            test.write_text("import './absent-dependency.mjs';\n", encoding="utf-8")
            self.assertEqual(run("candidate")["classes"][1], {
                "class": "repository.node", "outcome": "indeterminate",
                "preparation_failure": "check_dependency_unavailable",
            })
            argv.insert(1, "--test")
            test.write_text("import assert from 'node:assert/strict';\nimport { test } from 'node:test';\n"
                            "test('contract', () => assert.equal('actual', 'ERR_MODULE_NOT_FOUND'));\n",
                            encoding="utf-8")
            self.assertEqual(run("candidate")["classes"][1], {
                "class": "repository.node", "outcome": "failed",
                "repository_failure": {"argv": argv, "reason": "tests_failed"},
            })
            test.write_text("import { test } from 'node:test';\n"
                            "test('contract', () => import('./absent-dependency.mjs'));\n", encoding="utf-8")
            self.assertEqual(run("candidate")["classes"][1], {
                "class": "repository.node", "outcome": "indeterminate",
                "preparation_failure": "check_dependency_unavailable",
            })
            test.write_text("import './absent-dependency.mjs';\n", encoding="utf-8")
            self.assertEqual(run("candidate")["classes"][1], {
                "class": "repository.node", "outcome": "indeterminate",
                "preparation_failure": "check_dependency_unavailable",
            })

    @unittest.skipUnless(os.name == "posix" and shutil.which("node"), "requires Node and POSIX shell")
    def test_project_node_distinguishes_worker_startup_and_interruption_from_failed_tests(self):
        argv = [shutil.which("node"), "--test", "./check.mjs"]
        with tempfile.TemporaryDirectory() as temporary:
            source, run = self._project_verifier(Path(temporary), [{"class": "repository.node", "argv": argv}])
            for body, reason in [
                ("throw new Error('browserType.launch: Executable does not exist at /fixture/browser');\n",
                 "check_browser_unavailable"),
                ("process.kill(process.pid, 'SIGTERM');\n", "check_execution_failed"),
            ]:
                with self.subTest(reason=reason):
                    (source / "check.mjs").write_text(body, encoding="utf-8")
                    self.assertEqual(run("candidate")["classes"][1], {
                        "class": "repository.node", "outcome": "indeterminate",
                        "preparation_failure": reason,
                    })
                    self.assertEqual(run("baseline")["status"], "environment_unavailable")

    @unittest.skipUnless(os.name == "posix" and shutil.which("node") and shutil.which("rustup"),
                         "requires Node, POSIX shell and the workspace Rust toolchain")
    def test_project_cargo_reports_missing_linker_and_invalid_manifest_separately(self):
        cargo = Path(subprocess.check_output(["rustup", "which", "cargo"], text=True).strip())
        checks = [{"class": "repository.rust", "argv": ["cargo", "check", "--locked", "--offline"]}]
        with tempfile.TemporaryDirectory() as temporary:
            source, run = self._project_verifier(Path(temporary), checks, toolchain=cargo.parent)
            manifest = '[package]\nname = "project-check"\nversion = "0.1.0"\nedition = "2021"\n'
            (source / "Cargo.toml").write_text(manifest, encoding="utf-8")
            (source / "src").mkdir()
            (source / "src/lib.rs").write_text('pub fn answer() -> u32 { 42 }\n', encoding="utf-8")
            (source / "build.rs").write_text('fn main() {}\n', encoding="utf-8")
            (source / ".cargo").mkdir()
            host = next(line.removeprefix("host: ") for line in subprocess.check_output(
                [cargo.parent / "rustc", "-vV"], text=True).splitlines() if line.startswith("host: "))
            (source / ".cargo/config.toml").write_text(
                f'[target.{host}]\nlinker = "/absent-linker-in-delivery-fixture"\n', encoding="utf-8")
            subprocess.run([cargo, "generate-lockfile", "--offline"], cwd=source, check=True, capture_output=True)
            self.assertEqual(run("candidate")["classes"][1], {"class": "repository.rust", "outcome": "indeterminate",
                "preparation_failure": "toolchain_unavailable"})

            (source / "Cargo.toml").write_text(manifest.replace("0.1.0", "invalid"), encoding="utf-8")
            self.assertEqual(run("candidate")["classes"][1], {"class": "repository.rust", "outcome": "failed",
                "repository_failure": {"argv": checks[0]["argv"], "reason": "tests_failed"}})

    @unittest.skipUnless(os.name == "posix" and shutil.which("node") and shutil.which("rustup"),
                         "requires Node, POSIX shell and the workspace Rust toolchain")
    def test_project_cargo_reports_missing_target_std_as_a_toolchain_failure(self):
        cargo = Path(subprocess.check_output(["rustup", "which", "cargo"], text=True).strip())
        argv = [str(cargo), "check", "--locked", "--offline", "--target", "riscv32i-unknown-none-elf"]
        with tempfile.TemporaryDirectory() as temporary:
            source, run = self._project_verifier(Path(temporary), [{"class": "repository.rust", "argv": argv}],
                                                toolchain=cargo.parent)
            (source / "Cargo.toml").write_text('[package]\nname = "fixture"\nversion = "0.1.0"\n'
                                               'edition = "2021"\n', encoding="utf-8")
            (source / "src").mkdir()
            (source / "src/lib.rs").write_text("pub fn value() -> String { String::new() }\n", encoding="utf-8")
            subprocess.run([cargo, "generate-lockfile", "--offline"], cwd=source, check=True, capture_output=True)
            for formatting in ([], ["--message-format=json"]):
                with self.subTest(formatting=formatting):
                    argv[6:] = formatting
                    self.assertEqual(run("candidate")["classes"][1], {
                        "class": "repository.rust", "outcome": "indeterminate",
                        "preparation_failure": "toolchain_unavailable",
                    })

    @unittest.skipUnless(os.name == "posix" and shutil.which("node") and shutil.which("rustup"),
                         "requires Node, POSIX shell and the workspace Rust toolchain")
    def test_project_cargo_reports_lockfile_errors_as_failed_checks(self):
        cargo = Path(subprocess.check_output(["rustup", "which", "cargo"], text=True).strip())
        argv = ["cargo", "check", "--locked", "--offline"]
        checks = [{"class": "repository.rust", "argv": argv}]
        with tempfile.TemporaryDirectory() as temporary:
            source, run = self._project_verifier(Path(temporary), checks, toolchain=cargo.parent)
            manifest = '[package]\nname = "project-check"\nversion = "0.1.0"\nedition = "2021"\n'
            (source / "Cargo.toml").write_text(manifest, encoding="utf-8")
            (source / "src").mkdir()
            (source / "src/lib.rs").touch()
            subprocess.run([cargo, "generate-lockfile", "--offline"], cwd=source, check=True, capture_output=True)
            (source / "Cargo.toml").write_text(manifest.replace("0.1.0", "0.2.0"), encoding="utf-8")
            expected = {"class": "repository.rust", "outcome": "failed",
                        "repository_failure": {"argv": argv, "reason": "tests_failed"}}
            self.assertEqual(run("candidate")["classes"][1], expected)
            (source / "Cargo.lock").write_text("version = [", encoding="utf-8")
            self.assertEqual(run("candidate")["classes"][1], expected)

    @unittest.skipUnless(os.name == "posix" and shutil.which("node") and shutil.which("rustup")
                         and sys.version_info >= (3, 11), "requires Node, Cargo, POSIX and tomllib")
    def test_project_ui_preparation_reports_lockfile_errors_as_source_failures(self):
        cargo = Path(subprocess.check_output(["rustup", "which", "cargo"], text=True).strip())
        scripts = Path(__file__).resolve().parents[2] / "deployment/local-stand"
        argv = ["cargo", "check", "--locked", "--offline"]
        checks = [{"class": "repository.rust", "argv": argv},
                  {"class": "repository.ui", "argv": ["/usr/bin/true"]}]
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            toolchain = root / "ui-environment"
            for path in (toolchain / "node_modules", toolchain / "generated", toolchain / "rust"):
                path.mkdir(parents=True)
            (toolchain / "rust/bin").symlink_to(cargo.parent, target_is_directory=True)
            shutil.copyfile(scripts / "delivery-cargo-failure.mjs", toolchain / "delivery-cargo-failure.mjs")
            preparer = (scripts / "delivery-ui-environment.mjs").read_text(encoding="utf-8")
            (toolchain / "prepare.mjs").write_text(
                preparer.replace("spawnSync('python3',", f"spawnSync({json.dumps(sys.executable)},"), encoding="utf-8")
            (toolchain / "manifest.json").write_text('{"version":3,"inputs":{"Cargo.lock":"previous"}}', encoding="utf-8")
            source, run = self._project_verifier(root, checks, toolchain=cargo.parent, ui_environment=toolchain)
            (source / "ui").mkdir()
            (source / "src").mkdir()
            (source / "src/lib.rs").touch()
            (source / "examples").mkdir()
            (source / "examples/export_openapi.rs").write_text('fn main() {}\n', encoding="utf-8")
            manifest = '[package]\nname = "octacity-server-api-rest"\nversion = "0.1.0"\nedition = "2021"\n'
            (source / "Cargo.toml").write_text(manifest, encoding="utf-8")
            subprocess.run([cargo, "generate-lockfile", "--offline"], cwd=source, check=True, capture_output=True)
            parser = root / "interrupted-python"
            parser.write_text('#!/bin/sh\nkill -TERM "$$"\n', encoding="utf-8")
            parser.chmod(0o700)
            (toolchain / "prepare.mjs").write_text(
                preparer.replace("spawnSync('python3',", f"spawnSync({json.dumps(str(parser))},"), encoding="utf-8")
            with self.subTest("parser interrupted with a valid lockfile"):
                self.assertEqual(run("candidate")["classes"][1], {
                    "class": "repository.rust", "outcome": "indeterminate",
                    "preparation_failure": "toolchain_unavailable",
                })
            (toolchain / "prepare.mjs").write_text(
                preparer.replace("spawnSync('python3',", f"spawnSync({json.dumps(sys.executable)},"), encoding="utf-8")
            exporter = source / "examples/export_openapi.rs"
            exporter.unlink()
            rejected_checks = [
                {"class": name, "outcome": "indeterminate", "preparation_failure": "source_preparation_rejected"}
                for name in ("regression", "repository.rust", "repository.ui")
            ]
            with self.subTest("exporter removed with a valid lockfile"):
                self.assertEqual(run("candidate")["classes"], rejected_checks)
                baseline = run("baseline")
                self.assertEqual(baseline["status"], "needs_input")
                self.assertEqual(baseline["preparation_failure"], "source_preparation_rejected")
                self.assertEqual(baseline["test_classes"], [
                    {"class": "repository.rust", "outcome": "indeterminate"},
                    {"class": "repository.ui", "outcome": "indeterminate"},
                ])
            exporter.write_text('fn main() {}\n', encoding="utf-8")
            with self.subTest("exporter package renamed with a valid lockfile"):
                (source / "Cargo.toml").write_text(manifest.replace("octacity-server-api-rest", "renamed-api"), encoding="utf-8")
                subprocess.run([cargo, "generate-lockfile", "--offline"], cwd=source, check=True, capture_output=True)
                self.assertEqual(run("candidate")["classes"], rejected_checks)
                self.assertEqual(run("baseline")["status"], "needs_input")
            (source / "Cargo.toml").write_text(manifest, encoding="utf-8")
            subprocess.run([cargo, "generate-lockfile", "--offline"], cwd=source, check=True, capture_output=True)
            (source / "Cargo.toml").write_text(manifest.replace("0.1.0", "0.2.0"), encoding="utf-8")
            for damage in ("stale", "malformed", "missing"):
                with self.subTest(damage=damage):
                    if damage == "malformed":
                        (source / "Cargo.lock").write_text("version = [", encoding="utf-8")
                    elif damage == "missing":
                        (source / "Cargo.lock").unlink()
                    self.assertEqual(run("candidate")["classes"], rejected_checks)
                    self.assertEqual(run("baseline")["status"], "needs_input")

    @unittest.skipUnless(os.name == "posix" and shutil.which("node"), "requires Node and POSIX shell")
    def test_project_verifier_shares_locked_ui_and_rust_inputs_in_private_scratch(self):
        scripts = Path(__file__).resolve().parents[2] / "deployment/local-stand"
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source, protected, output, toolchain = (root / part for part in ("source", "protected", "output", "tools"))
            for path in (source / "ui", protected / "tests", output, toolchain / "node_modules",
                         toolchain / "generated", toolchain / "cargo/registry/cache",
                         toolchain / "cargo/registry/index", toolchain / "octa-sources/0.11.4"):
                path.mkdir(parents=True)
            shutil.copyfile(scripts / "delivery-cargo-failure.mjs", toolchain / "delivery-cargo-failure.mjs")
            preparer = (scripts / "delivery-ui-environment.mjs").read_text(encoding="utf-8")
            # The guest's python3 has tomllib. The host can have an older system Python.
            (toolchain / "prepare.mjs").write_text(
                preparer.replace("spawnSync('python3',", f"spawnSync({json.dumps(sys.executable)},"), encoding="utf-8")
            (toolchain / "manifest.json").write_text('{"version":3,"inputs":{}}', encoding="utf-8")
            (source / "Cargo.lock").write_text('[[package]]\nname="octa-runner-protocol"\nversion="0.11.4"\n',
                                                encoding="utf-8")
            (toolchain / "octa-sources/0.11.4/Cargo.toml").write_text("[workspace]\n", encoding="utf-8")
            (toolchain / "cargo/registry/cache/locked.crate").touch()
            check = b'''
set -eu
test "$CARGO_NET_OFFLINE" = true
test -f "$CARGO_HOME/registry/cache/locked.crate"
test -d "$CARGO_HOME/registry/src"
test "$PLAYWRIGHT_BROWSERS_PATH" != ""
test -d "$1/ui/.generated"
test -f "$1/../octa/Cargo.toml"
mkdir -p "$CARGO_TARGET_DIR"
touch "$CARGO_TARGET_DIR/private"
'''
            (protected / "tests/verify.sh").write_bytes(check)
            (protected / "test-inventory.json").write_text(json.dumps({"files": [{
                "path": "verify.sh", "class": "regression", "artifact": {
                    "encoded_size": len(check), "content_digest": hashlib.sha256(check).hexdigest(),
                },
            }]}), encoding="utf-8")
            (protected / "command-input.json").write_text(json.dumps({
                "node": {"input_digest": "a" * 64}, "input": {"subject": {"base_revision": "base"}},
                "profile": {"model_or_tool": {"identity": "baseline"}},
            }), encoding="utf-8")
            policy = {"entrypoints": ["verify.sh"], "ui_environment": str(toolchain), "offline_rust": True,
                      "environment": {"identity": "project-offline"}, "criterion": {"identity": "test"}}
            result = subprocess.run(["node", str(scripts / "delivery-test-command.mjs"), "baseline", json.dumps(policy),
                str(protected), str(source), str(output)], capture_output=True, check=True, text=True)
            report = json.loads((output / "baseline.json").read_text(encoding="utf-8"))
            self.assertEqual(report["status"], "completed", result.stderr)
            self.assertEqual(report["test_classes"], [{"class": "regression", "outcome": "passed"}])
            self.assertFalse((source / "ui/.generated").exists())
            self.assertFalse((toolchain / "cargo/registry/src").exists())

    def test_worker_publishes_offline_selection_and_retains_operator_policy(self):
        project = {"project_id": "project", "build_configurations": []}
        worker = {"build_configuration": {"id": "previous", "version": 1}}
        original = {
            "pipeline_id": "previous", "pipeline_version": 1,
            "runtime": {"operating_system": "linux", "architecture": "arm64", "timeout_seconds": 720,
                        "cpu_millis": 2000, "memory_bytes": 2048, "writable_disk_bytes": 4096,
                        "network": {"mode": "restricted", "allowed_hosts": ["example.org"]}},
        }
        manual_binding = {"base_image": "retained-owner-image"}
        policy = {"environment_bindings": {"operator": manual_binding},
                  "concurrency": {"mode": "replace", "value": {"active_builds": 2, "active_jobs": 3}}}
        writes = []
        initial_version = 100_000
        version = initial_version
        namespace = uuid.uuid4()

        class Client:
            def get(self, path):
                if path.endswith("/policy"):
                    return {"version": version, "definition": copy.deepcopy(policy)}
                if path.startswith("/api/v1/repositories/"):
                    return {"version": 1}
                if path == "/api/v1/build-configurations/previous/versions/1":
                    return {"definition": original}
                raise AssertionError(path)

            def post(self, path, key, body, **kwargs):
                nonlocal version
                self_test.assertLessEqual(len(key.encode("ascii")), 128)
                writes.append((path, copy.deepcopy(body), kwargs))
                if path == "/api/v1/pipelines":
                    return {"resource": {"id": "verification", "version": 1}}
                if path.endswith("/policy-versions"):
                    policy.update(body["policy"])
                    version += 1
                    return {"resource": {"version": version}}
                if path == "/api/v1/build-configurations":
                    return {"resource": {"id": "checks", "version": 1, **body}}
                raise AssertionError(path)

        image = "local.octacity/verification@sha256:" + "a" * 64
        self_test = self
        installed = setup.install_worker(Client(), project, worker, image, namespace,
                                         repository_id="repo", project_environment="octacity-offline-verification")
        (_, pipeline, _), (_, published, fence), (_, build, _) = writes
        self.assertEqual(fence, {"expected_version": initial_version})
        self.assertEqual(published["policy"]["environment_bindings"]["operator"], manual_binding)
        self.assertEqual(published["policy"]["concurrency"]["value"], {"active_builds": 2, "active_jobs": 3})
        node, = pipeline["dag"]["nodes"]
        selected = build["definition"]["environment"]
        self.assertEqual(selected["project_policy_version"], initial_version + 1)
        self.assertEqual(selected["nodes"], {"test": "octacity-offline-verification-f2af239593d1"})
        self.assertEqual(installed["build_configuration"]["definition_digest"],
                         "912fe0ef62e257ae514d61b7662446a0735ced00c279d9b949034734878aa24c")
        contract = published["policy"]["environment_bindings"][selected["nodes"][node["id"]]]
        self.assertEqual(contract["execution"], node["execution"])
        self.assertEqual(contract["execution"]["commands"], ["test"])
        self.assertEqual(contract["dependency_inputs"], [])
        self.assertEqual(contract["allowed_sources"], [])
        self.assertEqual(contract["base_image"], image)
        self.assertEqual(contract["platform"], {"os": "linux", "architecture": "arm64"})
        self.assertEqual(contract["limits"]["elapsed_millis"], 720000)
        self.assertEqual(build["definition"]["runtime"]["network"], {"mode": "disabled"})
        self.assertEqual(original["runtime"]["network"]["mode"], "restricted")
        writes.clear()
        setup.install_worker(Client(), project, worker, image, namespace,
                             repository_id="repo", project_environment="octacity-offline-verification")
        self.assertEqual([path for path, _, _ in writes], ["/api/v1/pipelines", "/api/v1/build-configurations"])
        self.assertEqual(writes[-1][1]["definition"], build["definition"])
