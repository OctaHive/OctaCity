"""Offline UI verification uses installed tools and an isolated source copy."""
from pathlib import Path
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest


PREPARER = Path(__file__).resolve().parents[2] / "deployment/local-stand/delivery-ui-environment.mjs"
CARGO_FAILURE = PREPARER.with_name("delivery-cargo-failure.mjs")
REGISTRY_PACKER = PREPARER.with_name("pack-cargo-registry.py")


def stage_fixture(source, tools):
    for name, body in {
        "Cargo.toml": "[workspace]\n", "Cargo.lock": "version = 4\n",
        "rust-toolchain.toml": '[toolchain]\nchannel = "1.99"\n',
        "server/schema.rs": "// exact API schema\n", "shared/types.rs": "// shared types\n",
        "server/api/octacity-server-api-rest/src/v1/openapi/schema/factory.rs": "// public API resources\n",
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
        "openapi.d": "export_openapi: " + str(source / "server/api/octacity-server-api-rest/src/v1/openapi/schema/factory.rs").replace(" ", "\\ ") + "\n",
        "node_modules/test-tool/index.cjs": "module.exports = 'installed dependency';\n",
        "generated/api/constraints.ts": "export const version = 1;\n",
    }.items():
        path = tools / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(body)


@unittest.skipUnless(os.name == "posix" and shutil.which("node"), "requires Node and POSIX symlinks")
class DeliveryUIEnvironmentTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which("cargo"), "requires installed Cargo")
    def test_coder_architecture_check_uses_octa_from_the_checked_revision_lock(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, tools, workspace = (root / name for name in ("original", "installed", "coder"))
            crate = source / "server/infrastructure/octacity-server-cache"
            (crate / "src").mkdir(parents=True)
            (crate / "src/lib.rs").touch()
            (crate / "Cargo.toml").write_text(
                '[package]\nname = "octacity-server-cache"\nversion = "0.1.0"\nedition = "2021"\n'
                '[dependencies]\nocta-cache-protocol = { path = "../../../../octa/crates/octa-cache-protocol" }\n')
            (source / "Cargo.toml").write_text(
                '[workspace]\nmembers = ["server/infrastructure/octacity-server-cache"]\nresolver = "2"\n')
            lock = ('version = 4\n\n[[package]]\nname = "octa-cache-protocol"\nversion = "0.11.3"\n'
                    'dependencies = ["octa-runner-protocol"]\n\n[[package]]\nname = "octa-runner-protocol"\n'
                    'version = "0.11.3"\n\n[[package]]\nname = "octacity-server-cache"\nversion = "0.1.0"\n'
                    'dependencies = ["octa-cache-protocol"]\n')
            (source / "Cargo.lock").write_text(lock)
            (source / "tools").mkdir()
            shutil.copyfile(PREPARER.parents[2] / "tools/check_architecture.py", source / "tools/check_architecture.py")
            for version in ("0.11.3", "0.11.4"):
                installed = tools / "octa-sources" / version
                for package in ("octa-cache-protocol", "octa-runner-protocol"):
                    member = installed / "crates" / package
                    (member / "src").mkdir(parents=True)
                    (member / "src/lib.rs").touch()
                    dependencies = ('[dependencies]\nocta-runner-protocol = { path = "../octa-runner-protocol" }\n'
                                    if package == "octa-cache-protocol" else "")
                    (member / "Cargo.toml").write_text(
                        f'[package]\nname = "{package}"\nversion = "{version}"\nedition = "2021"\n{dependencies}')
                (installed / "Cargo.toml").write_text(
                    '[workspace]\nmembers = ["crates/octa-cache-protocol", "crates/octa-runner-protocol"]\nresolver = "2"\n')

            prepared = subprocess.run(["node", str(PREPARER), "prepare-coder", str(tools), str(source), str(workspace)],
                                      capture_output=True, text=True, timeout=15)
            self.assertEqual(prepared.returncode, 0, prepared.stderr)
            copy = workspace / "source"
            result = subprocess.run([sys.executable, "tools/check_architecture.py"], cwd=copy,
                                    env={**os.environ, "CARGO_NET_OFFLINE": "true"},
                                    capture_output=True, text=True, timeout=40)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("architecture check passed", result.stdout)
            self.assertEqual((workspace / "octa").resolve(), (tools / "octa-sources/0.11.3").resolve())
            self.assertEqual((copy / "Cargo.lock").read_text(), lock)
            self.assertEqual((source / "Cargo.lock").read_text(), lock)
            self.assertFalse((root / "octa").exists())

    def test_coder_ui_preparation_keeps_each_pinned_octa_after_api_generation(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, tools = root / "source", root / "tools"
            stage_fixture(source, tools)
            lock = source / "Cargo.lock"
            lock.write_text('version = 4\n[[package]]\nname = "octa-runner-protocol"\nversion = "0.11.3"\n')
            for version in ("0.11.3", "0.11.4"):
                archive = tools / "octa-sources" / version
                archive.mkdir(parents=True)
                (archive / "Cargo.toml").write_text(f'# Installed Octa {version}\n')
            cargo = tools / "rust/bin/cargo"
            cargo.parent.mkdir(parents=True)
            cargo.write_text('#!/bin/sh\ngrep -q "Installed Octa 0.11.4" ../octa/Cargo.toml || exit 1\n'
                             'printf \'{"version":2}\'\n')
            cargo.chmod(0o755)
            (source / "ui/scripts/generate-api.mjs").write_text('''
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
const schema = JSON.parse(readFileSync(process.env.OCTACITY_OPENAPI_SCHEMA_FILE));
mkdirSync('.generated/api', { recursive: true });
writeFileSync('.generated/api/constraints.ts', `export const version = ${schema.version};\\n`);
''')
            subprocess.run(["node", str(PREPARER), "freeze", str(tools), str(source)], check=True)

            for version, generation in (("0.11.3", 1), ("0.11.4", 2)):
                with self.subTest(version=version):
                    lock.write_text(lock.read_text().replace("0.11.3", version))
                    workspace = root / f"coder-{version}"
                    process = subprocess.run(["node", str(PREPARER), "prepare-coder", str(tools), str(source),
                                              str(workspace), "--ui"], capture_output=True, text=True, timeout=15)
                    self.assertEqual(process.returncode, 0, process.stderr)
                    self.assertEqual((workspace / "source/ui/.generated/api/constraints.ts").read_text(),
                                     f"export const version = {generation};\n")
                    self.assertEqual((workspace / "octa/Cargo.toml").read_text(), f"# Installed Octa {version}\n")
                    self.assertFalse(list(workspace.glob(".api-export-*")))

            lock.write_text(lock.read_text().replace("0.11.4", "0.11.9"))
            missing = root / "missing"
            process = subprocess.run(["node", str(PREPARER), "prepare-coder", str(tools), str(source),
                                      str(missing), "--ui"], capture_output=True, text=True, timeout=15)
            self.assertEqual(process.returncode, 2)
            self.assertEqual(process.stderr.strip(), "ui_octa_source_unavailable")
            self.assertFalse(missing.exists())
            self.assertEqual((root / "coder-0.11.3/octa/Cargo.toml").read_text(), "# Installed Octa 0.11.3\n")
            self.assertFalse((source / "ui/.generated").exists())

    def test_historical_registry_packages_are_verified_and_added_to_the_current_snapshot(self):
        import hashlib
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            registry = root / "registry"
            archive = registry / "cache/registry-id/probe-1.0.0.crate"
            archive.parent.mkdir(parents=True)
            archive.write_bytes(b"approved historical package")
            index = registry / "index/registry-id/.cache/pr/ob/probe"
            index.parent.mkdir(parents=True)
            index.write_bytes(b"sparse index metadata")
            lock = root / "approved.lock"
            checksum = hashlib.sha256(archive.read_bytes()).hexdigest()
            lock.write_text(f'[[package]]\nname = "probe"\nversion = "1.0.0"\n'
                f'source = "registry+https://github.com/rust-lang/crates.io-index"\nchecksum = "{checksum}"\n')
            cargo = root / "cargo"
            cargo.write_text('''#!/bin/sh
set -eu
entry="$CARGO_HOME/registry/index/registry-id/.cache/pr/ob/probe"
case "$*" in
  "info --offline --registry crates-io probe@1.0.0") test -f "$entry" ;;
  "info --registry crates-io probe@1.0.0")
    test ! -f "$entry" || exit 6
    printf 'sparse index metadata' > "$entry"
    ;;
  *) exit 2 ;;
esac
''')
            cargo.chmod(0o755)
            packed = root / "packed"
            packed.mkdir()
            (packed / "current").write_bytes(b"current lock snapshot")
            command = [sys.executable, str(REGISTRY_PACKER), "add-approved", str(registry), str(lock), str(packed)]
            env = {**os.environ, "PATH": f"{root}{os.pathsep}{os.environ['PATH']}"}
            result = subprocess.run(command, env=env, capture_output=True, text=True, timeout=10)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual((packed / "current").read_bytes(), b"current lock snapshot")
            self.assertEqual((packed / archive.relative_to(registry)).read_bytes(), archive.read_bytes())
            self.assertEqual((packed / index.relative_to(registry)).read_bytes(), index.read_bytes())
            index.unlink()
            result = subprocess.run(command, env=env, capture_output=True, text=True, timeout=10)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(index.read_bytes(), b"sparse index metadata")
            archive.write_bytes(b"incorrect package")
            result = subprocess.run(command, env=env, capture_output=True, text=True, timeout=10)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("checksum", result.stderr)
            self.assertEqual((packed / archive.relative_to(registry)).read_bytes(), b"approved historical package")

    def test_target_lock_extends_the_image_with_exact_versions_not_already_packed(self):
        import hashlib

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            registry = root / "registry"
            packed = root / "offline"
            index = registry / "index/registry-id/.cache/pr/ob/probe"
            index.parent.mkdir(parents=True)
            index.write_bytes(b"sparse metadata")
            archive = registry / "cache/registry-id/probe-2.0.0.crate"
            archive.parent.mkdir(parents=True)
            archive.write_bytes(b"current dependency")

            def package(version, content):
                return (f'[[package]]\nname = "probe"\nversion = "{version}"\n'
                        'source = "registry+https://github.com/rust-lang/crates.io-index"\n'
                        f'checksum = "{hashlib.sha256(content).hexdigest()}"\n')

            current, target = root / "Cargo.lock", root / "base.lock"
            current.write_text(package("2.0.0", b"current dependency"))
            target.write_text(package("1.0.0", b"base dependency") + package("2.0.0", b"current dependency"))
            subprocess.run([sys.executable, str(REGISTRY_PACKER), str(registry), str(current), str(packed)],
                           check=True, capture_output=True, timeout=10)
            cargo = root / "cargo"
            cargo.write_text('''#!/bin/sh
set -eu
case "$*" in
  "info --offline --registry crates-io probe@1.0.0") exit 1 ;;
  "info --registry crates-io probe@1.0.0")
    printf 'base dependency' > "$CARGO_HOME/registry/cache/registry-id/probe-1.0.0.crate"
    ;;
  *) exit 5 ;;
esac
''')
            cargo.chmod(0o755)
            result = subprocess.run([sys.executable, str(REGISTRY_PACKER), "add-approved", str(registry),
                                     str(target), str(packed), str(current)],
                env={**os.environ, "PATH": f"{root}{os.pathsep}{os.environ['PATH']}"},
                capture_output=True, text=True, timeout=10)
            self.assertEqual(result.returncode, 0, result.stderr)
            installed = packed / "cache/registry-id"
            self.assertEqual((installed / "probe-1.0.0.crate").read_bytes(), b"base dependency")
            self.assertEqual((installed / "probe-2.0.0.crate").read_bytes(), b"current dependency")
            self.assertEqual((packed / index.relative_to(registry)).read_bytes(), b"sparse metadata")

    @unittest.skipUnless(os.environ.get("OCTACITY_TEST_DELIVERY_UI_IMAGE"), "requires the built Linux UI verification image")
    def test_real_target_api_generation_fits_the_public_check_workspace(self):
        repository = PREPARER.parents[2]
        policy = json.loads((repository / "deployment/local-stand/factory-delivery.json").read_text())
        # Qualify below the scratch share with all five approved source roots.
        # Six other bounded roots plus the immutable inputs stay within 4 GiB.
        self.assertGreaterEqual(policy["public_check_resources"]["disk_bytes"], 4 * 1024**3)
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source = root / "source"
            source.mkdir(mode=0o755)
            archive = root / "source.tar"
            subprocess.run(["git", "archive", "--format=tar", "-o", str(archive), "HEAD"], cwd=repository, check=True)
            subprocess.run(["tar", "-xf", str(archive), "-C", str(source)], check=True)
            self.assertFalse((source / "github.token").exists())
            # Trigger target generation without changing the public API itself.
            producer = source / "shared/octacity-protocol/src/lib.rs"
            producer.write_text(producer.read_text() + "\n// bounded API generation qualification\n")
            source_bytes = sum(path.stat().st_size for path in source.rglob("*")
                               if not path.is_symlink() and path.is_file())
            self.assertLessEqual(source_bytes, 1024**3)
            write_paths = ["tools", "ui", "docs", "openspec/changes", "openspec/specs"]
            command = '''
for path in tools ui docs openspec/changes openspec/specs; do
  cp -R "/input/$path/." "/workspace/source/$path/" || exit $?
done
node /opt/octacity/ui-verification/prepare.mjs prepare /opt/octacity/ui-verification /workspace/source /workspace/scratch/prepared || exit $?
node --input-type=module - <<'VERIFY'
import { readFileSync, readdirSync, lstatSync } from 'node:fs';
const installed = '/opt/octacity/ui-verification/generated/api';
const actual = '/workspace/scratch/prepared/ui/.generated/api';
if (lstatSync('/workspace/scratch/prepared/ui/.generated').isSymbolicLink()) process.exit(2);
for (const name of readdirSync(installed)) {
  if (!readFileSync(`${installed}/${name}`).equals(readFileSync(`${actual}/${name}`))) process.exit(3);
}
console.log('target API generated within the workspace quota');
VERIFY
'''
            mounts = [argument for path in write_paths for argument in (
                "--tmpfs", f"/workspace/source/{path}:rw,exec,size=256m,mode=1777")]
            result = subprocess.run(["docker", "run", "--rm", "--network", "none", "--read-only",
                "--user", "1000:1000", "--cpus", "1", "--memory", "4g", "--pids-limit", "256",
                "--mount", f"type=bind,src={source},dst=/workspace/source,readonly",
                "--mount", f"type=bind,src={source},dst=/input,readonly",
                *mounts,
                "--tmpfs", "/workspace/scratch:rw,exec,size=1536m,mode=1777",
                "--tmpfs", "/workspace/output:rw,size=256m,mode=1777",
                "--tmpfs", "/tmp:rw,size=64m,mode=1777", "--entrypoint", "/bin/sh",
                os.environ["OCTACITY_TEST_DELIVERY_UI_IMAGE"], "-c", command],
                capture_output=True, text=True, timeout=600)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.stdout.strip(), "target API generated within the workspace quota")
            self.assertFalse((source / "ui/.generated").exists())
            self.assertFalse((source / "ui/node_modules").exists())

    def test_offline_registry_keeps_locked_archives_without_unrelated_build_cache(self):
        with tempfile.TemporaryDirectory(prefix="api registry inputs ") as directory:
            root = Path(directory)
            registry = root / "registry"
            selected = ("exporter-dependency-1.0.0", "resolution-only-1.0.0")
            for package in (*selected, "unrelated-build-9.0.0", "exporter-dependency-9.0.0"):
                source = registry / "src/registry-id" / package
                source.mkdir(parents=True)
                (source / "Cargo.toml").write_text("package manifest")
                (source / "unused-by-this-revision.rs").write_text("complete package sources")
                archive = registry / "cache/registry-id" / (package + ".crate")
                archive.parent.mkdir(parents=True, exist_ok=True)
                archive.write_bytes(package.encode())
            (registry / "CACHEDIR.TAG").write_text("Cargo cache directory marker")
            index = registry / "index/registry-id"
            index.mkdir(parents=True)
            (index / "config.json").write_text('{"dl":"https://example.invalid"}')
            for name in ("exporter-dependency", "resolution-only", "unrelated-build"):
                entry = index / ".cache" / name[:2] / name[2:4] / name
                entry.parent.mkdir(parents=True, exist_ok=True)
                entry.write_text("workspace resolution metadata")
            short_names = {"1/a": "a", "2/cc": "cc", "3/s/syn": "syn", "in/fl/inflector": "Inflector"}
            for shard in short_names:
                entry = index / ".cache" / shard
                entry.parent.mkdir(parents=True, exist_ok=True)
                entry.write_text("locked index record")
                archive = registry / "cache/registry-id" / (short_names[shard] + "-1.0.0.crate")
                archive.write_bytes(b"locked archive")
            lock = root / "Cargo.lock"
            lock.write_text("version = 4\n" + "".join(
                f'\n[[package]]\nname = "{name}"\nversion = "1.0.0"\nsource = "registry+https://example.invalid"\n'
                for name in ("exporter-dependency", "resolution-only", *short_names.values())))
            packed = root / "packed"
            result = subprocess.run([sys.executable, str(REGISTRY_PACKER), str(registry), str(lock), str(packed)],
                capture_output=True, text=True, timeout=10)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual((packed / "CACHEDIR.TAG").read_text(), "Cargo cache directory marker")
            for package in selected:
                self.assertEqual((packed / "cache/registry-id" / (package + ".crate")).read_bytes(), package.encode())
            self.assertFalse((packed / "src").exists(), "Cargo extracts packages into private per-run scratch")
            self.assertEqual((packed / "index/registry-id/.cache/re/so/resolution-only").read_text(), "workspace resolution metadata")
            self.assertFalse((packed / "index/registry-id/.cache/un/re/unrelated-build").exists())
            for shard in short_names:
                self.assertEqual((packed / "index/registry-id/.cache" / shard).read_text(), "locked index record")
                self.assertEqual((packed / "cache/registry-id" / (short_names[shard] + "-1.0.0.crate")).read_bytes(), b"locked archive")
            self.assertFalse((packed / "src/registry-id/unrelated-build-9.0.0").exists())
            self.assertFalse((packed / "cache/registry-id/unrelated-build-9.0.0.crate").exists())
            self.assertFalse((packed / "cache/registry-id/exporter-dependency-9.0.0.crate").exists())
            self.assertTrue((registry / "src/registry-id/unrelated-build-9.0.0").is_dir())
            (registry / "cache/registry-id/resolution-only-1.0.0.crate").unlink()
            missing = subprocess.run([sys.executable, str(REGISTRY_PACKER), str(registry), str(lock), str(root / "incomplete")],
                capture_output=True, text=True, timeout=10)
            self.assertNotEqual(missing.returncode, 0, "incomplete offline dependencies must fail during image construction")
            self.assertIn("resolution-only-1.0.0.crate", missing.stderr)

    @unittest.skipUnless(shutil.which("cargo") and shutil.which("rustup"), "requires installed Rust")
    def test_target_revision_api_generation_is_offline_and_keeps_failures_private(self):
        for change in ("implementation", "contract", "generator", "locked_octa", "missing_octa",
                       "broken_generator", "broken_exporter", "killed_cargo", "disk_exhausted"):
            with self.subTest(change=change), tempfile.TemporaryDirectory() as directory:
                if change == "killed_cargo" and os.name != "posix":
                    self.skipTest("requires a POSIX Cargo wrapper and termination signals")
                root = Path(directory)
                source, tools = root / "source", root / "tools"
                stage_fixture(source, tools)
                (source / "Cargo.toml").write_text('[workspace]\nmembers = ["api"]\nresolver = "2"\n')
                lock = source / "Cargo.lock"
                lock.write_text('version = 4\n\n[[package]]\nname = "octa-runner-protocol"\nversion = "0.11.3"\n'
                    '\n[[package]]\nname = "octacity-server-api-rest"\nversion = "0.1.0"\ndependencies = ["octa-runner-protocol"]\n')
                api = source / "api"
                (api / "examples").mkdir(parents=True)
                (api / "Cargo.toml").write_text('[package]\nname = "octacity-server-api-rest"\nversion = "0.1.0"\nedition = "2021"\n'
                    '[dependencies]\nocta-runner-protocol = { path = "../../octa" }\n')
                for location, patch in (("octa", 3), ("octa-sources/0.11.3", 3), ("octa-sources/0.11.1", 1)):
                    companion = tools / location
                    (companion / "src").mkdir(parents=True)
                    (companion / "Cargo.toml").write_text(
                        f'[package]\nname = "octa-runner-protocol"\nversion = "0.11.{patch}"\nedition = "2021"\n')
                    (companion / "src/lib.rs").write_text(f'pub fn version() -> u32 {{ {patch} }}\n')
                exporter = api / "examples/export_openapi.rs"
                exporter.write_text('fn main() { let _ = octa_runner_protocol::version(); println!("{}", include_str!("../contract.json")); }\n')
                contract = api / "contract.json"
                contract.write_text('{"version":1}')
                (tools / "openapi.d").write_text(f"export_openapi: {exporter} {contract}\n")
                (source / "ui/scripts/generate-api.mjs").write_text('''
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
const schema = JSON.parse(readFileSync(process.env.OCTACITY_OPENAPI_SCHEMA_FILE));
mkdirSync('.generated/api', { recursive: true });
writeFileSync('.generated/api/constraints.ts', `export const version = ${schema.version};\\n`);
''')
                (tools / "rust/bin").mkdir(parents=True)
                for program in ("cargo", "rustc"):
                    installed = subprocess.check_output(["rustup", "which", program], text=True).strip()
                    (tools / "rust/bin" / program).symlink_to(installed)
                subprocess.run(["node", str(PREPARER), "freeze", str(tools), str(source)], check=True)
                if change == "implementation":
                    exporter.write_text(exporter.read_text() + "// compatible implementation change\n")
                    expected = "export const version = 1;\n"
                elif change == "contract":
                    contract.write_text('{"version":2}')
                    expected = "export const version = 2;\n"
                elif change == "generator":
                    generator = source / "ui/scripts/generate-api.mjs"
                    generator.write_text(generator.read_text().replace("${schema.version}", "${schema.version * 10}"))
                    expected = "export const version = 10;\n"
                elif change in ("locked_octa", "missing_octa"):
                    patch = 1 if change == "locked_octa" else 9
                    lock.write_text(lock.read_text().replace("0.11.3", f"0.11.{patch}"))
                    if change == "locked_octa":
                        # The workspace can own an independent crate whose name starts with octa-.
                        (source / "local").mkdir()
                        (source / "local/lib.rs").touch()
                        (source / "local/Cargo.toml").write_text(
                            '[package]\nname = "octa-local-helper"\nversion = "1.0.0"\n'
                            'edition = "2021"\n[lib]\npath = "lib.rs"\n')
                        manifest = source / "Cargo.toml"
                        manifest.write_text(manifest.read_text().replace('members = ["api"]', 'members = ["api", "local"]'))
                        lock.write_text(lock.read_text() + '\n[[package]]\nname = "octa-local-helper"\nversion = "1.0.0"\n')
                    exporter.write_text('fn main() { println!("{{\\"version\\":{}}}", octa_runner_protocol::version()); }\n')
                    expected = "export const version = 1;\n"
                elif change == "broken_generator":
                    (source / "ui/scripts/generate-api.mjs").write_text("throw new Error('private-generator-canary');\n")
                elif change == "disk_exhausted":
                    exporter.write_text('fn main() { eprintln!("failed to write private-compiler-canary: No space left on device (os error 28)"); std::process::exit(101); }\n')
                elif change == "killed_cargo":
                    cargo = tools / "rust/bin/cargo"
                    cargo.unlink()
                    cargo.write_text('#!/bin/sh\necho private-cargo-canary >&2\nkill -KILL "$$"\n')
                    cargo.chmod(0o755)
                    exporter.write_text(exporter.read_text() + "// force a cold export\n")
                else:
                    exporter.write_text('compile_error!("private-compiler-canary");\n')
                locked = lock.read_bytes()
                prepared = root / "work"
                result = subprocess.run(["node", str(PREPARER), "prepare", str(tools), str(source), str(prepared)],
                    capture_output=True, text=True, timeout=60)
                if change in ("implementation", "contract", "generator", "locked_octa"):
                    self.assertEqual(result.returncode, 0, result.stderr)
                    self.assertEqual((prepared / "ui/.generated/api/constraints.ts").read_text(), expected)
                    self.assertFalse((prepared / "ui/.generated").is_symlink())
                    self.assertEqual((prepared / "Cargo.lock").read_bytes(), locked)
                else:
                    self.assertEqual(result.returncode, 2)
                    reason = {"broken_generator": "ui_schema_mismatch", "disk_exhausted": "ui_workspace_exhausted",
                              "missing_octa": "ui_octa_source_unavailable",
                              "broken_exporter": "ui_api_export_failed", "killed_cargo": "ui_api_export_failed"}[change]
                    self.assertEqual(result.stderr.strip(), reason)
                    if change == "broken_exporter":
                        self.assertEqual(result.stdout.strip(), "OpenAPI export: Cargo exited with code 101.")
                    if change == "killed_cargo":
                        self.assertEqual(result.stdout.strip(), "OpenAPI export: Cargo terminated by SIGKILL.")
                    self.assertNotIn("private-", result.stdout + result.stderr)
                    self.assertFalse(prepared.exists())
                self.assertEqual((tools / "generated/api/constraints.ts").read_text(), "export const version = 1;\n")
                self.assertFalse((source / "ui/.generated").exists())
                self.assertFalse((source / "target").exists())
                self.assertEqual(lock.read_bytes(), locked)
                self.assertFalse((root / "octa").exists())
                self.assertFalse(list(root.glob(".api-export-*")))

    def test_prepared_workspaces_keep_tool_caches_separate_from_installed_dependencies(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, tools = root / "source", root / "tools"
            stage_fixture(source, tools)
            subprocess.run(["node", str(PREPARER), "freeze", str(tools), str(source)], check=True)
            for name in ("first", "second"):
                work = root / name
                subprocess.run(["node", str(PREPARER), "prepare", str(tools), str(source), str(work)], check=True)
                for cache in (".vite", ".vite-temp"):
                    target = work / "ui/node_modules" / cache
                    target.mkdir()
                    (target / "build.log").write_text(name)
                    self.assertFalse((tools / "node_modules" / cache).exists(),
                                     "project tools must not write into installed dependencies")
                result = subprocess.run(["node", "-e", "if(require('./ui/node_modules/test-tool/index.cjs') !== 'installed dependency')process.exit(1)"],
                                        cwd=work, capture_output=True, text=True)
                self.assertEqual(result.returncode, 0, result.stderr)
            self.assertFalse((source / "ui/node_modules").exists())

    @unittest.skipUnless(os.environ.get("OCTACITY_TEST_DELIVERY_UI_IMAGE"), "requires the built Linux UI verification image")
    def test_target_api_generation_cannot_read_protected_test_material(self):
        import hashlib
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, tools, protected = (root / name for name in ("source", "tools", "protected"))
            stage_fixture(source, tools)
            shutil.copyfile(PREPARER, tools / "prepare.mjs")
            shutil.copyfile(CARGO_FAILURE, tools / CARGO_FAILURE.name)
            (tools / "rust/bin").mkdir(parents=True)
            (tools / "cargo/registry/cache").mkdir(parents=True)
            (tools / "cargo/registry/index").mkdir()
            cargo = tools / "rust/bin/cargo"
            cargo.write_text('#!/bin/sh\n[ ! -e /octacity/protected/private-canary ] || exit 2\n'
                'mkdir -p "$CARGO_HOME/registry/src/probe" || exit 2\n'
                '[ -n "$TMPDIR" ] && probe=$(mktemp) && rm "$probe" || exit 2\nprintf \'{"version":2}\'\n')
            cargo.chmod(0o755)
            (source / "ui/scripts/generate-api.mjs").write_text('''
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
if (existsSync('/octacity/protected/private-canary')) process.exit(2);
const schema = JSON.parse(readFileSync(process.env.OCTACITY_OPENAPI_SCHEMA_FILE));
mkdirSync('.generated/api', { recursive: true });
writeFileSync('.generated/api/constraints.ts', `export const version = ${schema.version};`);
''')
            subprocess.run(["node", str(PREPARER), "freeze", str(tools), str(source)], check=True)
            producer = source / "server/api/octacity-server-api-rest/src/v1/openapi/schema/factory.rs"
            producer.write_text("// changed producer\n")
            (protected / "tests").mkdir(parents=True)
            (protected / "private-canary").write_text("protected-code-canary")
            script = b'''grep -q 'version = 2' "$1/ui/.generated/api/constraints.ts" || exit 2
echo 'octacity:assertion: {"acceptance_line":2,"comparison":"equal","expected":1,"actual":0}'
echo octacity:assertion:failed
exit 1
'''
            (protected / "tests/checks.sh").write_bytes(script)
            (protected / "test-inventory.json").write_text(json.dumps({"files": [{"path": "checks.sh",
                "class": "acceptance", "artifact": {"encoded_size": len(script),
                "content_digest": hashlib.sha256(script).hexdigest()}}]}))
            (protected / "command-input.json").write_text(json.dumps({"node": {"input_digest": "a" * 64,
                "deadline": 1000}, "input": {"subject": {}}, "profile": {"model_or_tool": {"identity": "baseline"}}}))
            policy = {"entrypoints": ["checks.sh"], "isolate_checks": True, "explicit_assertion_failure": True,
                "ui_environment": "/opt/api-tools", "criterion": {}, "environment": {}}
            result = subprocess.run(["docker", "run", "--rm", "--network", "none", "--read-only", "--privileged",
                "--user", "1000:1000", "--security-opt", "no-new-privileges",
                "--mount", f"type=bind,source={source},target=/workspace/source,readonly",
                "--mount", f"type=bind,source={tools},target=/opt/api-tools,readonly",
                "--mount", f"type=bind,source={protected},target=/octacity/protected,readonly",
                "--mount", f"type=bind,source={PREPARER.with_name('delivery-test-command.mjs')},target=/runner.mjs,readonly",
                "--mount", f"type=bind,source={CARGO_FAILURE},target=/{CARGO_FAILURE.name},readonly",
                "--tmpfs", "/workspace/output:rw,size=4m,mode=1777", "--tmpfs", "/workspace/scratch:rw,exec,size=16m,mode=1777",
                "--entrypoint", "/bin/sh", os.environ["OCTACITY_TEST_DELIVERY_UI_IMAGE"], "-c",
                'node /runner.mjs baseline "$1" /octacity/protected /workspace/source /workspace/output && '
                'cat /workspace/output/baseline.json', "api-test", json.dumps(policy)],
                capture_output=True, text=True, timeout=30)
            self.assertEqual(result.returncode, 0, result.stderr)
            report = json.loads(result.stdout)
            self.assertEqual((report["status"], report["finding"]), ("completed", "matched"), report)
            self.assertNotIn("protected-code-canary", result.stdout + result.stderr)

    @unittest.skipUnless(os.environ.get("OCTACITY_TEST_DELIVERY_UI_IMAGE"), "requires the built Linux UI verification image")
    def test_loading_and_verification_have_independent_fixed_scratch_paths(self):
        import hashlib
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, protected = root / "source", root / "protected"
            source.mkdir()
            (source / "expected.txt").write_text("expected source")
            (protected / "tests").mkdir(parents=True)
            script = b'''mkdir "$HOME/generated-tests" || exit 2
ln -s "$1/expected.txt" "$HOME/generated-tests/source" || exit 2
test "$(cat "$HOME/generated-tests/source")" = 'expected source' || exit 2
if [ "$OCTACITY_TEST_PHASE" = preflight ]; then
  echo octacity:preflight:ready
  exit 0
fi
echo 'octacity:assertion: {"acceptance_line":2,"comparison":"equal","expected":1,"actual":0}'
echo octacity:assertion:failed
exit 1
'''
            (protected / "tests/checks.sh").write_bytes(script)
            (protected / "test-inventory.json").write_text(json.dumps({"files": [{"path": "checks.sh",
                "class": "acceptance", "artifact": {"encoded_size": len(script),
                "content_digest": hashlib.sha256(script).hexdigest()}}]}))
            (protected / "command-input.json").write_text(json.dumps({"node": {"input_digest": "a" * 64,
                "deadline": 1000}, "input": {"subject": {}}, "profile": {"model_or_tool": {"identity": "baseline"}}}))
            (protected / "validation-input.json").write_text(json.dumps({"classes": ["acceptance"],
                "candidate": {"candidate_revision": "revision", "changeset_digest": "b" * 64}, "tests": {}}))
            policy = {"entrypoints": ["checks.sh"], "preflight_required": True, "isolate_checks": True,
                "explicit_assertion_failure": True, "require_assertion_feedback": True, "criterion": {}, "environment": {}}
            for mode, filename, isolate in (("baseline", "baseline.json", True), ("candidate", "validation.json", True),
                                           ("baseline", "baseline.json", False), ("candidate", "validation.json", False)):
                with self.subTest(mode=mode, isolate=isolate):
                    policy["isolate_checks"] = isolate
                    command = ('node /runner.mjs "$1" "$2" /octacity/protected /workspace/source /workspace/output && '
                        '''node -e "if(require('node:fs').readdirSync('/workspace/scratch').length)process.exit(3)" && '''
                        'cat "/workspace/output/$3"')
                    result = subprocess.run(["docker", "run", "--rm", "--network", "none", "--read-only", "--privileged",
                        "--user", "1000:1000", "--security-opt", "no-new-privileges",
                        "--mount", f"type=bind,source={source},target=/workspace/source,readonly",
                        "--mount", f"type=bind,source={protected},target=/octacity/protected,readonly",
                        "--mount", f"type=bind,source={PREPARER.with_name('delivery-test-command.mjs')},target=/runner.mjs,readonly",
                        "--mount", f"type=bind,source={CARGO_FAILURE},target=/{CARGO_FAILURE.name},readonly",
                        "--tmpfs", "/workspace/output:rw,size=4m,mode=1777", "--tmpfs", "/workspace/scratch:rw,size=4m,mode=1777",
                        "--entrypoint", "/bin/sh", os.environ["OCTACITY_TEST_DELIVERY_UI_IMAGE"], "-c", command,
                        "check", mode, json.dumps(policy), filename], capture_output=True, text=True, timeout=30)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    report = json.loads(result.stdout)
                    if mode == "baseline":
                        self.assertEqual((report["status"], report["finding"]), ("completed", "matched"), report)
                    else:
                        self.assertEqual(report["classes"], [{"class": "acceptance", "outcome": "failed", "assertions": [
                            {"acceptance_line": 2, "comparison": "equal", "expected": 1, "actual": 0}]}])
            self.assertEqual((source / "expected.txt").read_text(), "expected source")

    def test_loading_preflight_gates_assertions_and_discards_private_errors(self):
        import hashlib
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, protected = root / "source", root / "protected"
            source.mkdir()
            (protected / "tests").mkdir(parents=True)
            (protected / "command-input.json").write_text(json.dumps({
                "node": {"input_digest": "a" * 64, "deadline": 1000}, "input": {"subject": {}},
                "profile": {"model_or_tool": {"identity": "baseline"}}}))
            (protected / "validation-input.json").write_text(json.dumps({"classes": ["acceptance"],
                "candidate": {"candidate_revision": "revision", "changeset_digest": "b" * 64}, "tests": {}}))
            feedback = {"acceptance_line": 2, "comparison": "equal", "expected": 1, "actual": 0}
            cases = {
                "ready": "echo octacity:preflight:ready\nexit 0",
                "failed": "echo private-test-and-stack >&2\nexit 2",
                "unconfirmed": "exit 0",
                "assertion_during_loading": "echo octacity:assertion:failed\nexit 1",
            }
            for name, preflight in cases.items():
                script = ('if [ "$OCTACITY_TEST_PHASE" = preflight ]; then\n' + preflight + '\nfi\n'
                    "echo 'octacity:assertion: " + json.dumps(feedback) + "'\necho octacity:assertion:failed\nexit 1\n").encode()
                (protected / "tests/checks.sh").write_bytes(script)
                (protected / "test-inventory.json").write_text(json.dumps({"files": [{"path": "checks.sh",
                    "class": "acceptance", "artifact": {"encoded_size": len(script),
                    "content_digest": hashlib.sha256(script).hexdigest()}}]}))
                for mode in ("baseline", "candidate"):
                    with self.subTest(case=name, mode=mode):
                        output = root / f"{name}-{mode}"
                        output.mkdir()
                        policy = {"entrypoints": ["checks.sh"], "preflight_required": True,
                            "explicit_assertion_failure": True, "require_assertion_feedback": True,
                            "criterion": {}, "environment": {}}
                        result = subprocess.run(["node", str(PREPARER.with_name("delivery-test-command.mjs")),
                            mode, json.dumps(policy), str(protected), str(source), str(output)],
                            capture_output=True, text=True, timeout=10)
                        self.assertEqual(result.returncode, 0, result.stderr)
                        report = json.loads((output / ("baseline.json" if mode == "baseline" else "validation.json")).read_text())
                        if mode == "baseline":
                            self.assertEqual((report["status"], report["finding"]),
                                ("completed", "matched") if name == "ready" else ("environment_unavailable", "indeterminate"))
                        else:
                            self.assertEqual(report["classes"], [{"class": "acceptance", "outcome": "failed",
                                "assertions": [feedback]}] if name == "ready" else [{"class": "acceptance",
                                "outcome": "indeterminate", "preparation_failure": "check_execution_failed"}])
                        retained = result.stdout + result.stderr + "".join(path.read_text() for path in output.iterdir())
                        self.assertNotIn("private-test-and-stack", retained)

    def test_generated_checks_choose_their_own_module_format(self):
        import hashlib
        import shlex
        node = shlex.quote(shutil.which("node"))
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, tools, protected = (root / name for name in ("source", "tools", "protected"))
            stage_fixture(source, tools)
            shutil.copyfile(PREPARER, tools / "prepare.mjs")
            shutil.copyfile(CARGO_FAILURE, tools / CARGO_FAILURE.name)
            subprocess.run(["node", str(PREPARER), "freeze", str(tools), str(source)], check=True)
            (protected / "tests").mkdir(parents=True)
            (protected / "command-input.json").write_text(json.dumps({"node": {"input_digest": "a" * 64},
                "input": {"subject": {}}, "profile": {"model_or_tool": {"identity": "baseline"}}}))
            programs = {
                "commonjs": ("check.js", "const fs = require('node:fs'); if (!fs.readFileSync) process.exit(2);"),
                "esm": ("check.mjs", "import {readFileSync} from 'node:fs'; if (!readFileSync) process.exit(2);"),
            }
            for name, (filename, body) in programs.items():
                with self.subTest(format=name):
                    script = (node + ''' - "$1" <<'JS'
const {writeFileSync} = require('node:fs');
const {dirname, join} = require('node:path');
const {spawnSync} = require('node:child_process');
const path = join(dirname(process.argv[2]), FILENAME);
writeFileSync(path, PROGRAM);
const checked = spawnSync(process.execPath, [path]);
process.exit(checked.status === 0 ? 0 : 2);
JS
''').replace("FILENAME", json.dumps(filename)).replace("PROGRAM", json.dumps(body)).encode()
                    (protected / "tests/checks.sh").write_bytes(script)
                    (protected / "test-inventory.json").write_text(json.dumps({"files": [{"path": "checks.sh",
                        "class": "acceptance", "artifact": {"encoded_size": len(script),
                        "content_digest": hashlib.sha256(script).hexdigest()}}]}))
                    output = root / name
                    output.mkdir()
                    policy = {"ui_environment": str(tools), "entrypoints": ["checks.sh"],
                              "explicit_assertion_failure": True, "criterion": {}, "environment": {}}
                    result = subprocess.run(["node", str(PREPARER.with_name("delivery-test-command.mjs")),
                        "baseline", json.dumps(policy), str(protected), str(source), str(output)],
                        capture_output=True, text=True, timeout=10)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    report = json.loads((output / "baseline.json").read_text())
                    self.assertEqual((report["status"], report["finding"]), ("completed", "not_matched"), report)
            self.assertFalse((source / "ui/node_modules").exists())

    def test_failure_feedback_survives_crlf_and_marker_trailing_whitespace(self):
        import hashlib
        import shlex
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, protected = root / "source", root / "protected"
            source.mkdir()
            (protected / "tests").mkdir(parents=True)
            (protected / "command-input.json").write_text(json.dumps({
                "node": {"input_digest": "a" * 64, "deadline": 1000}, "input": {"subject": {}},
                "profile": {"model_or_tool": {"identity": "baseline"}}}))
            (protected / "validation-input.json").write_text(json.dumps({"classes": ["acceptance"],
                "candidate": {"candidate_revision": "revision", "changeset_digest": "b" * 64}, "tests": {}}))
            feedback = {"acceptance_line": 2, "comparison": "equal", "expected": 1, "actual": 0}
            policy = {"entrypoints": ["checks.sh"], "explicit_assertion_failure": True,
                      "require_assertion_feedback": True, "criterion": {}, "environment": {}}
            cases = [("\n", ""), ("\r\n", ""), ("\n", "  "), ("\r\n", " \t ")]
            for index, (newline, suffix) in enumerate(cases):
                stdout = "octacity:assertion: " + json.dumps(feedback) + newline + "octacity:assertion:failed" + suffix + newline
                program = ("printf '%s' " + shlex.quote(stdout) +
                           "\nprintf '%s' 'private-test-code-and-stack' >&2\nexit 1\n").encode()
                (protected / "tests/checks.sh").write_bytes(program)
                (protected / "test-inventory.json").write_text(json.dumps({"files": [{
                    "path": "checks.sh", "class": "acceptance", "artifact": {
                        "encoded_size": len(program), "content_digest": hashlib.sha256(program).hexdigest()}}]}))
                for mode in ("baseline", "candidate"):
                    with self.subTest(mode=mode, newline=repr(newline), suffix=repr(suffix)):
                        output = root / f"{index}-{mode}"
                        output.mkdir()
                        result = subprocess.run(["node", str(PREPARER.with_name("delivery-test-command.mjs")),
                            mode, json.dumps(policy), str(protected), str(source), str(output)],
                            capture_output=True, text=True, timeout=10)
                        self.assertEqual(result.returncode, 0, result.stderr)
                        report = json.loads((output / ("baseline.json" if mode == "baseline" else "validation.json")).read_text())
                        if mode == "baseline":
                            self.assertEqual((report["status"], report["finding"]), ("completed", "matched"))
                            self.assertEqual(report["test_classes"], [{"class": "acceptance", "outcome": "failed"}])
                        else:
                            self.assertEqual(report["classes"], [{"class": "acceptance", "outcome": "failed",
                                                                  "assertions": [feedback]}])
                        retained = result.stdout + result.stderr + "".join(path.read_text() for path in output.iterdir())
                        self.assertNotIn("private-test-code-and-stack", retained)

    def test_repository_browser_fixtures_load_from_a_disposable_working_directory(self):
        fixtures = PREPARER.parents[2] / "ui/tests/fixtures"
        with tempfile.TemporaryDirectory() as directory:
            script = f'''
import {{ configurationFixture }} from {json.dumps((fixtures / 'factory.ts').as_uri())};
import {{ integrationFixture }} from {json.dumps((fixtures / 'integrations.ts').as_uri())};
console.log(JSON.stringify([
  configurationFixture().configuration.admission_policy.identity,
  integrationFixture('IntegrationConnectionPublication').intent.draft.name
]));
'''
            result = subprocess.run(["node", "--experimental-strip-types", "--input-type=module", "-e", script],
                cwd=directory, capture_output=True, text=True, timeout=10)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(json.loads(result.stdout), ["manual.medium", "Tracker"])

    def test_fractional_measurements_preserve_failed_and_passed_results_with_boolean_or_exact_scale(self):
        import hashlib
        import shlex
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, protected = root / "source", root / "protected"
            source.mkdir()
            (protected / "tests").mkdir(parents=True)
            (protected / "command-input.json").write_text(json.dumps({"node": {"input_digest": "a" * 64, "deadline": 1000}}))
            (protected / "validation-input.json").write_text(json.dumps({"classes": ["acceptance"],
                "candidate": {"candidate_revision": "revision", "changeset_digest": "b" * 64}, "tests": {}}))
            for encoding in ("boolean", "scaled"):
                for actual, expected, outcome in ((20.4, 20.2, "failed"), (20.2, 20.4, "passed")):
                    with self.subTest(encoding=encoding, outcome=outcome):
                        # Real fractional comparison precedes integer encoding. Rounding
                        # the failing measurements individually would instead make it pass.
                        script = f"const actual = {actual}, expected = {expected};\n" + '''
const passed = actual <= expected;
if (passed) process.exit(0);
if (!(Math.round(actual) <= Math.round(expected))) throw new Error('fixture must expose lossy rounding');
''' + ('''const feedback = {acceptance_line:2, comparison:'equal', expected:1, actual:Number(passed)};
''' if encoding == "boolean" else '''
const scaledActual = actual * 10, scaledExpected = expected * 10;
if (!Number.isSafeInteger(scaledActual) || !Number.isSafeInteger(scaledExpected) ||
    (scaledActual <= scaledExpected) !== passed) throw new Error('scale must preserve the predicate');
const feedback = {acceptance_line:2, comparison:'less_or_equal', expected:scaledExpected, actual:scaledActual};
''') + '''console.log('octacity:assertion: ' + JSON.stringify(feedback));
console.log('octacity:assertion:failed');
process.exitCode = 1;
'''
                        program = (shlex.quote(shutil.which("node")) + " - <<'NODE'\n" + script + "NODE\n").encode()
                        (protected / "tests/checks.sh").write_bytes(program)
                        (protected / "test-inventory.json").write_text(json.dumps({"files": [{"path": "checks.sh",
                            "class": "acceptance", "artifact": {"encoded_size": len(program),
                            "content_digest": hashlib.sha256(program).hexdigest()}}]}))
                        output = root / f"{encoding}-{outcome}"
                        output.mkdir()
                        policy = {"entrypoints": ["checks.sh"], "explicit_assertion_failure": True, "require_assertion_feedback": True}
                        result = subprocess.run(["node", str(PREPARER.with_name("delivery-test-command.mjs")), "candidate",
                            json.dumps(policy), str(protected), str(source), str(output)], capture_output=True, text=True, timeout=10)
                        self.assertEqual(result.returncode, 0, result.stderr)
                        report = json.loads((output / "validation.json").read_text())
                        expected_class = {"class": "acceptance", "outcome": outcome}
                        if outcome == "failed":
                            expected_class["assertions"] = [{"acceptance_line": 2, "comparison": "equal", "expected": 1, "actual": 0}
                                if encoding == "boolean" else {"acceptance_line": 2, "comparison": "less_or_equal", "expected": 202, "actual": 204}]
                        self.assertEqual(report["classes"], [expected_class])

    def test_candidate_passes_only_bounded_numeric_assertion_feedback_and_rejects_private_text(self):
        import hashlib
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, protected = root / "source", root / "protected"
            source.mkdir()
            (protected / "tests").mkdir(parents=True)
            (protected / "command-input.json").write_text(json.dumps({"node": {"input_digest": "a" * 64, "deadline": 1000}}))
            (protected / "validation-input.json").write_text(json.dumps({"classes": ["acceptance"],
                "candidate": {"candidate_revision": "revision", "changeset_digest": "b" * 64}, "tests": {}}))
            safe = {"acceptance_line": 2, "comparison": "greater", "expected": 20, "actual": 10}
            cases = [(safe, 1, [{"class": "acceptance", "outcome": "failed", "assertions": [safe]}]),
                     ({**safe, "source": "private-test-code"}, 1, None),
                     ({**safe, "actual": "private-test-code"}, 1, None),
                     ({**safe, "actual": 30}, 1, None),
                     ({**safe, "comparison": ["greater"]}, 1, None),
                     (safe, 0, [{"class": "acceptance", "outcome": "passed"}])]
            cases = [(*case, " ") for case in cases] + [
                (safe, 1, [{"class": "acceptance", "outcome": "failed", "assertions": [safe]}], "")]
            for index, (feedback, status, expected, separator) in enumerate(cases):
                with self.subTest(index=index):
                    program = ("echo 'private-stack-and-secret' >&2\necho 'octacity:assertion:" + separator + json.dumps(feedback) +
                               "'\necho octacity:assertion:failed\nexit " + str(status) + "\n").encode()
                    (protected / "tests/checks.sh").write_bytes(program)
                    (protected / "test-inventory.json").write_text(json.dumps({"files": [{"path": "checks.sh",
                        "class": "acceptance", "artifact": {"encoded_size": len(program),
                        "content_digest": hashlib.sha256(program).hexdigest()}}]}))
                    output = root / str(index)
                    output.mkdir()
                    policy = {"entrypoints": ["checks.sh"], "explicit_assertion_failure": True, "require_assertion_feedback": True}
                    result = subprocess.run(["node", str(PREPARER.with_name("delivery-test-command.mjs")), "candidate",
                        json.dumps(policy), str(protected), str(source), str(output)], capture_output=True, text=True, timeout=10)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    report = json.loads((output / "validation.json").read_text())
                    self.assertEqual(report["classes"], expected or [{"class": "acceptance", "outcome": "indeterminate",
                                                                    "preparation_failure": "assertion_result_missing"}])
                    retained = result.stdout + result.stderr + "".join(path.read_text() for path in output.iterdir())
                    self.assertNotIn("private-test-code", retained)
                    self.assertNotIn("private-stack-and-secret", retained)

    def test_check_failure_retains_only_a_safe_reason_in_baseline_and_candidate_reports(self):
        import hashlib
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, protected = root / "source", root / "protected"
            source.mkdir()
            (protected / "tests").mkdir(parents=True)
            (protected / "command-input.json").write_text(json.dumps({
                "node": {"input_digest": "a" * 64, "deadline": 1000}, "input": {"subject": {}},
                "profile": {"model_or_tool": {"identity": "baseline"}}}))
            (protected / "validation-input.json").write_text(json.dumps({"classes": ["acceptance"],
                "candidate": {"candidate_revision": "revision", "changeset_digest": "b" * 64}, "tests": {}}))
            policy = {"entrypoints": ["checks.sh"], "explicit_assertion_failure": True,
                      "criterion": {}, "environment": {}}
            cases = [
                (b"exit 2\n", "check_execution_failed"),
                (b"echo \"code: 'ERR_MODULE_NOT_FOUND'\" >&2\nexit 2\n", "check_dependency_unavailable"),
                (b"echo 'browserType.launch: Executable does not exist at /private/browser' >&2\nexit 2\n",
                 "check_browser_unavailable"),
                (b"exit 1\n", "assertion_result_missing"),
                (b"exec /bin/sleep 5\n", "check_timed_out"),
                (b"exec /usr/bin/yes private-output-canary\n", "check_output_limit_exceeded"),
            ]
            for body, reason in cases:
                program = b"echo 'private-test-source secret-canary /protected/tests/check.mjs' >&2\n" + body
                (protected / "tests/checks.sh").write_bytes(program)
                (protected / "test-inventory.json").write_text(json.dumps({"files": [{
                    "path": "checks.sh", "class": "acceptance", "artifact": {
                        "encoded_size": len(program), "content_digest": hashlib.sha256(program).hexdigest()}}]}))
                for mode in ("baseline", "candidate"):
                    with self.subTest(mode=mode, reason=reason):
                        output = root / f"{mode}-{reason}"
                        output.mkdir()
                        result = subprocess.run(["node", str(PREPARER.with_name("delivery-test-command.mjs")),
                            mode, json.dumps({**policy, "timeout": 1000}), str(protected), str(source), str(output)],
                            capture_output=True, text=True, timeout=10)
                        self.assertEqual(result.returncode, 0, result.stderr)
                        report = json.loads((output / ("baseline.json" if mode == "baseline" else "validation.json")).read_text())
                        if mode == "baseline":
                            self.assertEqual((report["status"], report["finding"]), ("environment_unavailable", "indeterminate"))
                            self.assertEqual(report.get("preparation_failure"), reason)
                        else:
                            self.assertEqual(report["classes"], [{"class": "acceptance", "outcome": "indeterminate",
                                                                  "preparation_failure": reason}])
                        retained = result.stdout + result.stderr + "".join(path.read_text() for path in output.iterdir())
                        for private in ("private-test-source", "secret-canary", "/protected/tests/check.mjs", "private-output-canary"):
                            self.assertNotIn(private, retained)

    @unittest.skipUnless(os.environ.get("OCTACITY_TEST_DELIVERY_UI_IMAGE"), "requires the built Linux UI verification image")
    def test_native_browser_checks_run_offline_with_readonly_prepared_sources(self):
        import hashlib
        import sys
        sys.path.insert(0, str(PREPARER.parents[2] / "tools"))
        from local_stand_build_inputs import git_revision, stage_octacity_source
        from factory_delivery_setup import POLICY
        process_count = json.loads(POLICY.read_text())["ui_verification_process_count"]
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
                    "--pids-limit", str(process_count),
                    "--privileged",
                    "--mount", f"type=bind,source={source},target=/workspace/source,readonly",
                    "--mount", f"type=bind,source={protected},target=/octacity/protected,readonly",
                    "--mount", f"type=bind,source={PREPARER.with_name('delivery-test-command.mjs')},target=/runner.mjs,readonly",
                    "--mount", f"type=bind,source={CARGO_FAILURE},target=/{CARGO_FAILURE.name},readonly",
                    "--tmpfs", "/workspace/output:rw,size=64m", "--tmpfs", "/workspace/scratch:rw,size=256m",
                    "--entrypoint", "/bin/sh", os.environ["OCTACITY_TEST_DELIVERY_UI_IMAGE"], "-c",
                    'node /runner.mjs baseline "$1" /octacity/protected /workspace/source /workspace/output && cat /workspace/output/baseline.json',
                    "check", json.dumps(policy)], capture_output=True, text=True, timeout=90)
                self.assertEqual(result.returncode, 0, result.stderr)
                report = json.loads(result.stdout)
                self.assertEqual((report["status"], report["finding"]), ("completed", expected), result.stderr)
                self.assertEqual((source / "ui/hint.html").read_text(), html)
                self.assertFalse((source / "ui/node_modules").exists())

    @unittest.skipUnless(os.environ.get("OCTACITY_TEST_DELIVERY_UI_IMAGE"), "requires the built Linux UI verification image")
    def test_isolated_playwright_loads_repository_esm_fixtures_from_temporary_tests(self):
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
            # A test outside the checkout declares ESM explicitly rather than
            # depending on the runner to change its package semantics.
            template = b'''work=$(mktemp -d /workspace/scratch/check.XXXXXX)
node - "$1" "$work" <<'JS'
const {writeFileSync, symlinkSync} = require('node:fs');
const {createRequire} = require('node:module');
const {spawnSync} = require('node:child_process');
const source = process.argv[2], work = process.argv[3];
const requireUI = createRequire(source + '/ui/package.json');
symlinkSync(source + '/ui/node_modules', work + '/node_modules');
writeFileSync(work + '/check.spec.mts', `
import {test, expect} from '@playwright/test';
import {FIXTURE_IDS} from '${source}/ui/tests/browser/operatorFixture';
__REQUIRE_DECLARATION__
require.resolve('node:fs');
test('loads the repository fixture graph', () => expect(FIXTURE_IDS.project).toBe('project-accessible'));
`);
writeFileSync(work + '/playwright.config.cjs',
  `module.exports={testDir:${JSON.stringify(work)},testMatch:'check.spec.mts',workers:1,reporter:'line'};`);
const result = spawnSync(process.execPath, [requireUI.resolve('@playwright/test/cli'),
  'test', '--config', work + '/playwright.config.cjs',
  ...(process.env.OCTACITY_TEST_PHASE === 'preflight' ? ['--list'] : [])], {cwd:work,encoding:'utf8'});
if (result.status !== 0) process.exitCode = 2;
else if (process.env.OCTACITY_TEST_PHASE === 'preflight') console.log('octacity:preflight:ready');
JS
'''
            (protected / "command-input.json").write_text(json.dumps({"node": {"input_digest": "a" * 64},
                "input": {"subject": {}}, "profile": {"model_or_tool": {"identity": "baseline"}}}))
            policy = {"ui_environment": "/opt/octacity/ui-verification", "entrypoints": ["checks.sh"],
                      "explicit_assertion_failure": True, "preflight_required": True,
                      "isolate_checks": True, "criterion": {}, "environment": {}}
            for declares_require in (False, True):
                with self.subTest(declares_require=declares_require):
                    declaration = (b"import {createRequire} from 'node:module';\n"
                                   b"const require = createRequire(import.meta.url);") if declares_require else b""
                    program = template.replace(b"__REQUIRE_DECLARATION__", declaration)
                    (protected / "tests/checks.sh").write_bytes(program)
                    (protected / "test-inventory.json").write_text(json.dumps({"files": [{
                        "path": "checks.sh", "class": "acceptance", "artifact": {
                            "encoded_size": len(program), "content_digest": hashlib.sha256(program).hexdigest()}}]}))
                    result = subprocess.run(["docker", "run", "--rm", "--network", "none", "--read-only", "--privileged",
                        "--user", "1000:1000", "--security-opt", "no-new-privileges",
                        "--mount", f"type=bind,source={source},target=/workspace/source,readonly",
                        "--mount", f"type=bind,source={protected},target=/octacity/protected,readonly",
                        "--mount", f"type=bind,source={PREPARER.with_name('delivery-test-command.mjs')},target=/runner.mjs,readonly",
                        "--mount", f"type=bind,source={CARGO_FAILURE},target=/{CARGO_FAILURE.name},readonly",
                        "--tmpfs", "/workspace/output:rw,size=64m,mode=1777", "--tmpfs", "/workspace/scratch:rw,size=256m,mode=1777",
                        "--entrypoint", "/bin/sh", os.environ["OCTACITY_TEST_DELIVERY_UI_IMAGE"], "-c",
                        'node /runner.mjs baseline "$1" /octacity/protected /workspace/source /workspace/output && cat /workspace/output/baseline.json',
                        "check", json.dumps(policy)], capture_output=True, text=True, timeout=90)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    report = json.loads(result.stdout)
                    expected = ("completed", "not_matched") if declares_require else ("environment_unavailable", "indeterminate")
                    self.assertEqual((report["status"], report["finding"]), expected, report)
                    if not declares_require:
                        self.assertEqual(report["preparation_failure"], "check_execution_failed")
                    self.assertNotIn("require is not defined", result.stdout + result.stderr)
            self.assertFalse((source / "ui/node_modules").exists())

    def test_baseline_reaches_the_assertion_using_installed_ui_dependencies(self):
        import hashlib
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, tools, output, protected = (root / name for name in ("source", "tools", "output", "protected"))
            stage_fixture(source, tools)
            shutil.copyfile(PREPARER, tools / "prepare.mjs")
            shutil.copyfile(CARGO_FAILURE, tools / CARGO_FAILURE.name)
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
            shutil.copyfile(CARGO_FAILURE, tools / CARGO_FAILURE.name)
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

    def test_preparation_diagnostics_remain_closed_in_baseline_and_candidate_reports(self):
        import hashlib
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, tools, protected = (root / name for name in ("source", "tools", "protected"))
            stage_fixture(source, tools)
            (protected / "tests").mkdir(parents=True)
            program = b"echo must-not-run >&2; exit 0\n"
            (protected / "tests/checks.sh").write_bytes(program)
            (protected / "test-inventory.json").write_text(json.dumps({"files": [{"path": "checks.sh",
                "class": "acceptance", "artifact": {"content_digest": hashlib.sha256(program).hexdigest(),
                "encoded_size": len(program)}}]}))
            (protected / "command-input.json").write_text(json.dumps({"node": {"input_digest": "a" * 64},
                "input": {"subject": {}}, "profile": {"model_or_tool": {"identity": "baseline"}}}))
            (protected / "validation-input.json").write_text(json.dumps({"classes": ["acceptance"],
                "candidate": {"candidate_revision": "revision", "changeset_digest": "b" * 64}, "tests": {}}))
            policy = {"ui_environment": str(tools), "entrypoints": ["checks.sh"], "explicit_assertion_failure": True,
                      "criterion": {}, "environment": {}}
            for stderr, reason in (
                ("ui_workspace_exhausted", "workspace_exhausted"),
                ("ui_octa_source_unavailable", "octa_source_unavailable"),
                ("ui_api_export_failed", "api_export_failed"),
                ("ui_api_export_failed\nprivate-compiler-canary", "toolchain_unavailable"),
            ):
                (tools / "prepare.mjs").write_text(
                    f"process.stderr.write({json.dumps(stderr + chr(10))});process.exitCode=2;\n")
                for phase, filename, precise in (("baseline", "baseline.json", False),
                                                ("candidate", "validation.json", False),
                                                ("candidate", "validation.json", True)):
                    with self.subTest(phase=phase, reason=reason, precise=precise):
                        with tempfile.TemporaryDirectory(dir=root) as output:
                            result = subprocess.run(["node", str(PREPARER.with_name("delivery-test-command.mjs")), phase,
                                json.dumps({**policy, "precise_candidate_diagnostics": precise}),
                                str(protected), str(source), output], capture_output=True, text=True)
                            self.assertEqual(result.returncode, 0, result.stderr)
                            report = json.loads((Path(output) / filename).read_text())
                        if phase == "baseline":
                            self.assertEqual(report["status"], "environment_unavailable")
                            self.assertEqual(report["preparation_failure"], reason)
                        else:
                            # Published candidate gates keep their original, closed vocabulary.
                            compatible = {"octa_source_unavailable": "toolchain_unavailable",
                                          "api_export_failed": "generated_contract_mismatch"}.get(reason, reason)
                            self.assertEqual(report["classes"], [{"class": "acceptance", "outcome": "indeterminate",
                                                                "preparation_failure": reason if precise else compatible}])
                            self.assertIn(f"preparation failed: {reason}.", result.stderr)
                        self.assertNotIn("must-not-run", result.stderr)
                        self.assertNotIn("private-compiler-canary", result.stderr)

    def test_ui_baseline_prepares_source_once_for_primary_and_supplement(self):
        import base64
        import hashlib
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, tools, protected, output = (root / name for name in ("source", "tools", "protected", "output"))
            stage_fixture(source, tools)
            calls = root / "preparations"
            (tools / "prepare.mjs").write_text("import { appendFileSync, mkdirSync, writeFileSync } from 'node:fs';\n"
                f"appendFileSync({json.dumps(str(calls))}, 'prepared\\n');\n"
                "mkdirSync(process.argv[5]);\n"
                "writeFileSync(process.argv[5] + '/generated', 'ready');\n")
            output.mkdir()
            (protected / "tests").mkdir(parents=True)
            primary = b'test -s "$1/generated" || exit 2\ntouch "$1/primary-only" || exit 2\nexit 1\n'
            extra = b'test -s "$1/generated" && test ! -e "$1/primary-only" || exit 2\n'
            (protected / "tests/checks.sh").write_bytes(primary)
            (protected / "test-inventory.json").write_text(json.dumps({
                "files": [{"path": "checks.sh", "class": "acceptance", "artifact": {
                    "content_digest": hashlib.sha256(primary).hexdigest(), "encoded_size": len(primary)}}],
                "supplement": {"files": [{"path": "extra.sh", "content_base64": base64.b64encode(extra).decode(),
                    "sha256": hashlib.sha256(extra).hexdigest()}], "entries": [{"kind": "shell", "path": "extra.sh"}]},
            }))
            (protected / "command-input.json").write_text(json.dumps({"node": {"input_digest": "a" * 64},
                "input": {"subject": {}}, "profile": {"model_or_tool": {"identity": "baseline"}}}))
            policy = {"ui_environment": str(tools), "entrypoints": ["checks.sh"], "criterion": {}, "environment": {}}
            result = subprocess.run(["node", str(PREPARER.with_name("delivery-test-command.mjs")), "baseline",
                json.dumps(policy), str(protected), str(source), str(output)], capture_output=True, text=True, timeout=10)
            self.assertEqual(result.returncode, 0, result.stderr)
            report = json.loads((output / "baseline.json").read_text())
            self.assertEqual((report["status"], report["finding"]), ("completed", "matched"))
            self.assertEqual(calls.read_text().splitlines(), ["prepared"])
            self.assertEqual(sorted(path.name for path in output.iterdir()), ["baseline.json"])

    def test_ui_baseline_honors_the_shortest_frozen_limit_and_reports_preparation_timeout(self):
        import hashlib
        import time
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, tools, protected = (root / name for name in ("source", "tools", "protected"))
            stage_fixture(source, tools)
            (tools / "prepare.mjs").write_text("import { mkdirSync } from 'node:fs';\n"
                "await new Promise(resolve => setTimeout(resolve, 600));\n"
                "mkdirSync(process.argv[5]);\n")
            (protected / "tests").mkdir(parents=True)
            program = b"exit 0\n"
            (protected / "tests/checks.sh").write_bytes(program)
            (protected / "test-inventory.json").write_text(json.dumps({"files": [{"path": "checks.sh",
                "class": "acceptance", "artifact": {"content_digest": hashlib.sha256(program).hexdigest(),
                "encoded_size": len(program)}}]}))
            policy = {"ui_environment": str(tools), "entrypoints": ["checks.sh"], "use_flow_deadline": True,
                      "timeout": 5000, "criterion": {}, "environment": {}}
            for resource_limit, deadline_remaining, status in (
                (4000, 4000, "completed"),
                (100, 4000, "environment_unavailable"),
                (4000, -1, "environment_unavailable"),
            ):
                with self.subTest(resource_limit=resource_limit, deadline_remaining=deadline_remaining):
                    frozen = {"node": {"input_digest": "a" * 64, "deadline": time.time_ns() // 1_000_000 + deadline_remaining},
                              "permissions": {"resources": {"elapsed_millis": resource_limit}},
                              "input": {"subject": {}}, "profile": {"model_or_tool": {"identity": "baseline"}}}
                    (protected / "command-input.json").write_text(json.dumps(frozen))
                    with tempfile.TemporaryDirectory(dir=root) as output:
                        result = subprocess.run(["node", str(PREPARER.with_name("delivery-test-command.mjs")), "baseline",
                            json.dumps(policy), str(protected), str(source), output], capture_output=True, text=True, timeout=8)
                        self.assertEqual(result.returncode, 0, result.stderr)
                        report = json.loads((Path(output) / "baseline.json").read_text())
                    self.assertEqual(report["status"], status)
                    self.assertEqual(report.get("preparation_failure"),
                                     None if status == "completed" else "preparation_timed_out")

    def test_missing_producer_evidence_and_old_manifests_cannot_attach_generated_contracts(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, tools = root / "source", root / "tools"
            stage_fixture(source, tools)
            (tools / "openapi.d").unlink()
            frozen = subprocess.run(["node", str(PREPARER), "freeze", str(tools), str(source)],
                                    capture_output=True, text=True)
            self.assertEqual(frozen.returncode, 2)
            self.assertFalse((tools / "manifest.json").exists())
            (tools / "manifest.json").write_text(json.dumps({"version": 2, "inputs": {}}))
            prepared = subprocess.run(["node", str(PREPARER), "prepare", str(tools), str(source), str(root / "work")],
                                      capture_output=True, text=True)
            self.assertEqual(prepared.returncode, 2)
            self.assertEqual(prepared.stderr.strip(), "ui_toolchain_unavailable")
            self.assertFalse((root / "work").exists())

    def test_changed_imported_api_limit_requires_a_target_exporter_before_attaching_contracts(self):
        with tempfile.TemporaryDirectory(prefix="api inputs ") as directory:
            root = Path(directory)
            source, tools = root / "source", root / "tools"
            stage_fixture(source, tools)
            imported = source / "server/application/src/issues/issue_workflow.rs"
            imported.parent.mkdir(parents=True)
            imported.write_text("pub const MAX_ISSUE_WORKFLOW_NAME_BYTES: usize = 256;\n")
            dependency_file = root / "export_openapi.d"
            # Cargo's exporter dep-info includes transitive local Rust inputs.
            dependencies = ["server/api/octacity-server-api-rest/src/v1/openapi/schema/factory.rs",
                            "server/application/src/issues/issue_workflow.rs"]
            dependency_file.write_text("export_openapi: " + " ".join(
                str(source / name).replace(" ", "\\ ") for name in dependencies) + "\n")
            frozen = subprocess.run(["node", str(PREPARER), "freeze", str(tools), str(source), str(dependency_file)],
                                    capture_output=True, text=True)
            self.assertEqual(frozen.returncode, 0, frozen.stderr)
            imported.write_text("pub const MAX_ISSUE_WORKFLOW_NAME_BYTES: usize = 1024;\n")
            rejected = subprocess.run(["node", str(PREPARER), "prepare", str(tools), str(source), str(root / "changed")],
                                      capture_output=True, text=True)
            self.assertEqual(rejected.returncode, 2)
            self.assertEqual(rejected.stderr.strip(), "ui_toolchain_unavailable")
            self.assertFalse((root / "changed").exists())
            self.assertFalse((source / "ui/.generated").exists())

    def test_api_producer_operations_includes_and_build_resolution_all_require_target_generation(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, tools = root / "source", root / "tools"
            stage_fixture(source, tools)
            producers = {
                "server/api/octacity-server-api-rest/src/v1/openapi/parameters.rs": "// path parameter types\n",
                "server/api/octacity-server-api-rest/src/v1/operations.rs": "// exported operations\n",
                "server/core/octacity-server-domain/src/resource.rs": "// imported domain bounds\n",
                "server/api/octacity-server-api-rest/fixtures/v1/integration-contracts.json": "{}\n",
                "config/factory/input.json": "{}\n",
            }
            manifests = {
                "server/api/octacity-server-api-rest/Cargo.toml": '[package]\nname = "api"\n',
                "server/core/octacity-server-domain/Cargo.toml": '[package]\nname = "domain"\n',
            }
            for name, content in {**producers, **manifests}.items():
                path = source / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content)
            (tools / "openapi.d").write_text("export_openapi: " + " \\\n ".join(
                str(source / name) for name in producers) + "\n")
            frozen = subprocess.run(["node", str(PREPARER), "freeze", str(tools), str(source)],
                                    capture_output=True, text=True)
            self.assertEqual(frozen.returncode, 0, frozen.stderr)
            for index, name in enumerate([*producers, *manifests, "Cargo.toml", "Cargo.lock", "rust-toolchain.toml"]):
                with self.subTest(input=name):
                    path = source / name
                    original = path.read_text()
                    path.write_text(original + "\n# changed producer input\n")
                    destination = root / str(index)
                    rejected = subprocess.run(["node", str(PREPARER), "prepare", str(tools), str(source), str(destination)],
                                              capture_output=True, text=True)
                    self.assertEqual(rejected.returncode, 2)
                    self.assertEqual(rejected.stderr.strip(), "ui_toolchain_unavailable")
                    self.assertFalse(destination.exists())
                    path.write_text(original)

    def test_changed_rust_api_declarations_do_not_reuse_types_without_a_target_exporter(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, tools = root / "source", root / "tools"
            stage_fixture(source, tools)
            frozen = subprocess.run(["node", str(PREPARER), "freeze", str(tools), str(source)],
                                    capture_output=True, text=True)
            self.assertEqual(frozen.returncode, 0, frozen.stderr)
            (source / "server/schema.rs").write_text("// compatible service implementation change\n")
            compatible = subprocess.run(["node", str(PREPARER), "prepare", str(tools), str(source), str(root / "compatible")],
                                        capture_output=True, text=True)
            self.assertEqual(compatible.returncode, 0, compatible.stderr)
            producer = source / "server/api/octacity-server-api-rest/src/v1/openapi/schema/factory.rs"
            producer.write_text("// the API enum now includes artifact_count\n")
            rejected = subprocess.run(["node", str(PREPARER), "prepare", str(tools), str(source), str(root / "incompatible")],
                                      capture_output=True, text=True)
            self.assertNotEqual(rejected.returncode, 0)
            self.assertIn("ui_toolchain_unavailable", rejected.stderr)
            self.assertFalse((root / "incompatible").exists())
            self.assertFalse((source / "ui/.generated").exists())
            shutil.rmtree(producer.parent)
            missing = subprocess.run(["node", str(PREPARER), "prepare", str(tools), str(source), str(root / "missing-api")],
                                     capture_output=True, text=True)
            self.assertNotEqual(missing.returncode, 0)
            self.assertIn("ui_toolchain_unavailable", missing.stderr)
            self.assertFalse((root / "missing-api").exists())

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
                self.assertIn("ui_toolchain_unavailable", rejected.stderr)
                self.assertFalse((root / "changed-generator").exists())
                path.write_text(original)
            (source / "ui/pnpm-lock.yaml").write_text("different dependencies\n")
            rejected = command("prepare", tools, source, root / "mismatched")
            self.assertNotEqual(rejected.returncode, 0)
            self.assertIn("ui_dependency_mismatch", rejected.stderr)
            self.assertFalse((root / "mismatched").exists(), "mismatched tools must not stage a checkout")


if __name__ == "__main__":
    unittest.main()
