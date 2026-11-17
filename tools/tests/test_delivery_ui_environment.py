"""Offline UI verification uses installed tools and an isolated source copy."""
from pathlib import Path
import json
import os
import shutil
import subprocess
import tempfile
import unittest


PREPARER = Path(__file__).resolve().parents[2] / "deployment/local-stand/delivery-ui-environment.mjs"


def stage_fixture(source, tools):
    for name, body in {
        "Cargo.toml": "[workspace]\n", "Cargo.lock": "version = 4\n",
        "server/schema.rs": "// exact API schema\n", "shared/types.rs": "// shared types\n",
        "config/factory/input.json": "{}\n", "ui/package.json": '{"name":"ui"}',
        "ui/pnpm-lock.yaml": "lockfileVersion: '9.0'\n", "ui/scripts/generate-api.mjs": "// generator\n",
        "ui/scripts/issue-constraints.mjs": "// constraints\n",
        "ui/scripts/issue-workflow-constraints.mjs": "// workflow\n",
        "ui/scripts/factory-authoring-schemas.mjs": "// factory\n",
        "ui/scripts/verify-architecture.mjs": "// unrelated checker\n",
    }.items():
        path = source / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(body)
    for name, body in {
        "node_modules/test-tool/index.cjs": "module.exports = 'installed dependency';\n",
        "generated/api/constraints.ts": "export const version = 1;\n",
    }.items():
        path = tools / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(body)


@unittest.skipUnless(os.name == "posix" and shutil.which("node"), "requires Node and POSIX symlinks")
class DeliveryUIEnvironmentTests(unittest.TestCase):
    @unittest.skipUnless(os.environ.get("OCTACITY_TEST_DELIVERY_UI_IMAGE"), "requires the built Linux UI verification image")
    def test_native_browser_checks_run_offline_with_readonly_prepared_sources(self):
        import hashlib
        import sys
        sys.path.insert(0, str(PREPARER.parents[2] / "tools"))
        from local_stand_build_inputs import git_revision, stage_octacity_source
        repository = PREPARER.parents[2]
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, protected = root / "source", root / "protected"
            stage_octacity_source(repository, source, git_revision(repository))
            (protected / "tests").mkdir(parents=True)
            program = b'''if (: >> "$1/ui/hint.html") 2>/dev/null; then exit 2; fi
node - "$1" <<'JS'
const fs = require('node:fs');
const {chromium} = require(process.argv[2] + '/ui/node_modules/@playwright/test');
(async () => {
  const {createServer} = await import(process.argv[2] + '/ui/node_modules/vite/dist/node/index.js');
  const server = await createServer({root:process.argv[2] + '/ui', configFile:false,
    cacheDir:'/workspace/scratch/vite-cache', server:{host:'127.0.0.1', port:14793, strictPort:true}});
  await server.listen();
  const browser = await chromium.launch({headless:true});
  try {
    const page = await browser.newPage();
    await page.goto('http://127.0.0.1:14793/hint.html');
    await page.waitForFunction(() => document.body.dataset.ready === 'yes');
    if (await page.locator('#hint').count() !== 1) {
      console.log('octacity:assertion:failed'); process.exitCode = 1;
    }
  } finally {await browser.close(); await server.close();}
})().catch(() => {process.exitCode = 2;});
JS
'''
            (protected / "tests/checks.sh").write_bytes(program)
            (protected / "test-inventory.json").write_text(json.dumps({"files": [{
                "path": "checks.sh", "class": "browser", "artifact": {
                    "encoded_size": len(program), "content_digest": hashlib.sha256(program).hexdigest()}}]}))
            (protected / "command-input.json").write_text(json.dumps({"node": {"input_digest": "a" * 64},
                "input": {"subject": {}}, "profile": {"model_or_tool": {"identity": "baseline"}}}))
            policy = {"ui_environment": "/opt/octacity/ui-verification", "entrypoints": ["checks.sh"],
                      "explicit_assertion_failure": True, "isolate_checks": True, "criterion": {}, "environment": {}}
            for html, expected in [("<p>No hint</p>", "matched"), ('<p id="hint">Hint</p>', "not_matched")]:
                html += '''<script type="module">
import React from 'react';
import { ISSUE_CONSTRAINTS } from './.generated/api/constraints.ts';
if (React.createElement && ISSUE_CONSTRAINTS) document.body.dataset.ready = 'yes';
</script>'''
                (source / "ui/hint.html").write_text(html)
                result = subprocess.run(["docker", "run", "--rm", "--network", "none", "--read-only",
                    "--privileged",
                    "--mount", f"type=bind,source={source},target=/workspace/source,readonly",
                    "--mount", f"type=bind,source={protected},target=/octacity/protected,readonly",
                    "--mount", f"type=bind,source={PREPARER.with_name('delivery-test-command.mjs')},target=/runner.mjs,readonly",
                    "--tmpfs", "/workspace/output:rw,size=64m", "--tmpfs", "/workspace/scratch:rw,size=256m",
                    "--entrypoint", "/bin/sh", os.environ["OCTACITY_TEST_DELIVERY_UI_IMAGE"], "-c",
                    'node /runner.mjs baseline "$1" /octacity/protected /workspace/source /workspace/output && cat /workspace/output/baseline.json',
                    "check", json.dumps(policy)], capture_output=True, text=True, timeout=90)
                self.assertEqual(result.returncode, 0, result.stderr)
                report = json.loads(result.stdout)
                self.assertEqual((report["status"], report["finding"]), ("completed", expected), result.stderr)
                self.assertEqual((source / "ui/hint.html").read_text(), html)
                self.assertFalse((source / "ui/node_modules").exists())

    def test_baseline_reaches_the_assertion_using_installed_ui_dependencies(self):
        import hashlib
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, tools, output, protected = (root / name for name in ("source", "tools", "output", "protected"))
            stage_fixture(source, tools)
            shutil.copyfile(PREPARER, tools / "prepare.mjs")
            subprocess.run(["node", str(PREPARER), "freeze", str(tools), str(source)], check=True)
            output.mkdir()
            (protected / "tests").mkdir(parents=True)
            program = b'test -f "$1/ui/node_modules/test-tool/index.cjs" || exit 2\n' \
                      b'test -f "$1/ui/.generated/api/constraints.ts" || exit 2\n' \
                      b'echo octacity:assertion:failed\nexit 1\n'
            (protected / "tests/checks.sh").write_bytes(program)
            (protected / "test-inventory.json").write_text(json.dumps({"files": [{
                "path": "checks.sh", "class": "acceptance", "artifact": {
                    "encoded_size": len(program), "content_digest": hashlib.sha256(program).hexdigest()}}]}))
            (protected / "command-input.json").write_text(json.dumps({
                "node": {"input_digest": "a" * 64}, "input": {"subject": {}},
                "profile": {"model_or_tool": {"identity": "baseline"}}}))
            policy = {"ui_environment": str(tools), "entrypoints": ["checks.sh"],
                      "explicit_assertion_failure": True, "criterion": {}, "environment": {}}
            result = subprocess.run(["node", str(PREPARER.with_name("delivery-test-command.mjs")),
                "baseline", json.dumps(policy), str(protected), str(source), str(output)],
                capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            report = json.loads((output / "baseline.json").read_text())
            self.assertEqual((report["status"], report["finding"]), ("completed", "matched"), result.stderr)
            self.assertFalse((source / "ui/node_modules").exists())
            (source / "ui/pnpm-lock.yaml").write_text("incompatible dependencies")
            failed_output = root / "failed-output"
            failed_output.mkdir()
            result = subprocess.run(["node", str(PREPARER.with_name("delivery-test-command.mjs")),
                "baseline", json.dumps(policy), str(protected), str(source), str(failed_output)],
                capture_output=True, text=True)
            report = json.loads((failed_output / "baseline.json").read_text())
            self.assertEqual(report["status"], "environment_unavailable")
            self.assertEqual(report.get("preparation_failure"), "dependency_mismatch")
            self.assertIn("dependency_mismatch", result.stderr)
            (tools / "prepare.mjs").write_text("process.stderr.write('toString');process.exitCode=2;\n")
            (failed_output / "baseline.json").unlink()
            result = subprocess.run(["node", str(PREPARER.with_name("delivery-test-command.mjs")),
                "baseline", json.dumps(policy), str(protected), str(source), str(failed_output)],
                capture_output=True, text=True)
            report = json.loads((failed_output / "baseline.json").read_text())
            self.assertEqual(report.get("preparation_failure"), "toolchain_unavailable")
            self.assertNotIn("toString", result.stderr)

    def test_candidate_retains_the_safe_preparation_cause_on_its_indeterminate_class(self):
        import hashlib
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, tools, output, protected = (root / name for name in ("source", "tools", "output", "protected"))
            stage_fixture(source, tools)
            shutil.copyfile(PREPARER, tools / "prepare.mjs")
            subprocess.run(["node", str(PREPARER), "freeze", str(tools), str(source)], check=True)
            output.mkdir(); (protected / "tests").mkdir(parents=True)
            program = b"exit 0\n"
            (protected / "tests/checks.sh").write_bytes(program)
            (protected / "test-inventory.json").write_text(json.dumps({"files": [{"path": "checks.sh",
                "class": "acceptance", "artifact": {"content_digest": hashlib.sha256(program).hexdigest(),
                "encoded_size": len(program)}}]}))
            (protected / "command-input.json").write_text(json.dumps({"node": {"input_digest": "a" * 64, "deadline": 1000}}))
            (protected / "validation-input.json").write_text(json.dumps({"classes": ["acceptance"],
                "candidate": {"candidate_revision": "revision", "changeset_digest": "b" * 64}, "tests": {}}))
            (source / "ui/pnpm-lock.yaml").write_text("changed dependencies")
            policy = {"ui_environment": str(tools), "entrypoints": ["checks.sh"], "explicit_assertion_failure": True}
            result = subprocess.run(["node", str(PREPARER.with_name("delivery-test-command.mjs")), "candidate",
                json.dumps(policy), str(protected), str(source), str(output)], capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            report = json.loads((output / "validation.json").read_text())
            self.assertEqual(report["classes"], [{"class": "acceptance", "outcome": "indeterminate",
                                              "preparation_failure": "dependency_mismatch"}])

    def test_installed_ui_tools_prepare_an_offline_copy_without_changing_the_selected_source(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, tools, checkout = (root / name for name in ("source", "tools", "checkout"))
            stage_fixture(source, tools)

            def command(*arguments):
                return subprocess.run(["node", str(PREPARER), *map(str, arguments)],
                                      capture_output=True, text=True, check=False)

            frozen = command("freeze", tools, source)
            self.assertEqual(frozen.returncode, 0, frozen.stderr)
            (source / "ui/scripts/verify-architecture.mjs").write_text("// revised architecture checker\n")
            (source / "ui/scripts/generate.test.mjs").write_text("// a source-only test, outside the installed generator\n")
            prepared = command("prepare", tools, source, checkout)
            self.assertEqual(prepared.returncode, 0, prepared.stderr)
            probe = subprocess.run(["node", "-e", "const fs=require('node:fs');"
                "if(require('./ui/node_modules/test-tool/index.cjs')!=='installed dependency')process.exit(2);"
                "if(!fs.existsSync('./ui/.generated/api/constraints.ts'))process.exit(2);"
                "process.exit(fs.existsSync('./ui/hint.txt')?0:1)"], cwd=checkout, capture_output=True)
            self.assertEqual(probe.returncode, 1, "a prepared baseline must reach the actual assertion")
            (checkout / "ui/hint.txt").write_text("implemented hint")
            self.assertFalse((source / "ui/hint.txt").exists())
            self.assertFalse((source / "ui/node_modules").exists())
            self.assertFalse((source / "ui/.generated").exists())
            for generator in ("generate-api.mjs", "issue-constraints.mjs",
                              "issue-workflow-constraints.mjs", "factory-authoring-schemas.mjs"):
                path = source / "ui/scripts" / generator
                original = path.read_text()
                path.write_text(original + "// changed generator\n")
                rejected = command("prepare", tools, source, root / "changed-generator")
                self.assertNotEqual(rejected.returncode, 0)
                self.assertIn("ui_schema_mismatch", rejected.stderr)
                self.assertFalse((root / "changed-generator").exists())
                path.write_text(original)
            (source / "ui/pnpm-lock.yaml").write_text("different dependencies\n")
            rejected = command("prepare", tools, source, root / "mismatched")
            self.assertNotEqual(rejected.returncode, 0)
            self.assertIn("ui_dependency_mismatch", rejected.stderr)
            self.assertFalse((root / "mismatched").exists(), "mismatched tools must not stage a checkout")


if __name__ == "__main__":
    unittest.main()
