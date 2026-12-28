// Installed offline toolchain for OctaCity UI verification. API generation runs
// against a disposable source copy; installed tools and original sources stay intact.
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { constants, cpSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { dirname, isAbsolute, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { cargoCheckFailure } from './delivery-cargo-failure.mjs';

// Matching producer inputs can reuse installed generated files. Other revisions
// export their own API using the installed offline compiler and dependencies.
const dependencyInputs = ['ui/package.json', 'ui/pnpm-lock.yaml'];
const OPENAPI_PACKAGE = 'octacity-server-api-rest';
const OPENAPI_EXPORTER = 'export_openapi';
// Exact generator entry point and its local imports; build/check scripts are not
// inputs to the installed API contracts.
const generatorInputs = ['generate-api.mjs', 'issue-constraints.mjs',
  'issue-workflow-constraints.mjs', 'factory-authoring-schemas.mjs']
  .map((name) => `ui/scripts/${name}`);
const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');

function processFailure(result, fallback) {
  // Classify only the capacity condition; compiler/generator text stays private.
  return new Error(result.error?.code === 'ENOSPC' || /No space left on device|\bENOSPC\b/.test(result.stderr ?? '')
    ? 'ui_workspace_exhausted' : fallback);
}

function file(path) {
  const info = lstatSync(path);
  if (!info.isFile() || info.size > 16 * 1024 * 1024) throw new Error('ui_schema_mismatch');
  return readFileSync(path, { flag: constants.O_RDONLY | constants.O_NOFOLLOW });
}

function digest(path) {
  return sha256(file(path));
}

function producerInputs(source, dependencyFile) {
  // Cargo's exporter dep-info includes transitive modules and include_str!/bytes!
  // inputs. Do not try to reconstruct Rust's dependency graph from directory names.
  const rule = file(dependencyFile).toString().replace(/\\\r?\n/g, '').split(/\r?\n/)[0];
  if (!rule.includes(': ')) throw new Error('ui_toolchain_unavailable');
  const dependencies = rule.slice(rule.indexOf(': ') + 2).match(/(?:\\.|[^\s\\])+/g) ?? [];
  const inputs = dependencies.map((name) => relative(resolve(source), resolve(name.replace(/\\(.)/g, '$1').replace(/\$\$/g, '$'))))
    .filter((name) => name && name !== '..' && !name.startsWith('../') && !isAbsolute(name));
  if (!inputs.length) throw new Error('ui_toolchain_unavailable');
  const manifests = new Set(['Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml']);
  for (const name of inputs) {
    for (let directory = dirname(name); directory !== '.'; directory = dirname(directory)) {
      const manifest = join(directory, 'Cargo.toml');
      if (existsSync(join(source, manifest))) manifests.add(manifest);
    }
  }
  return [...new Set([...inputs, ...manifests])].sort();
}

function fingerprints(source, inputs) {
  return Object.fromEntries(inputs.map((name) => [name, digest(join(source, name))]));
}

export function freeze(toolchain, source, dependencyFile = join(toolchain, 'openapi.d')) {
  const inputs = [...dependencyInputs, ...generatorInputs,
    ...producerInputs(source, dependencyFile)];
  writeFileSync(join(toolchain, 'manifest.json'), JSON.stringify({ version: 3, inputs: fingerprints(source, inputs) }),
    { flag: 'wx', mode: 0o444 });
}

function targetOcta(toolchain, source, diagnoseSource) {
  // Use the same protocol package that identifies a verified Octa archive.
  // A registry copy or an unrelated workspace package is not the sibling source.
  let lockfile;
  try { lockfile = file(join(source, 'Cargo.lock')); }
  catch (error) {
    if (diagnoseSource && error.code === 'ENOENT') throw new Error('ui_source_check_failed');
    throw error;
  }
  const locked = spawnSync('python3', ['-I', '-c', `
import json
import sys
import tomllib

try:
    packages = tomllib.loads(sys.stdin.buffer.read().decode("utf-8")).get("package", [])
except (UnicodeDecodeError, tomllib.TOMLDecodeError):
    packages = None
valid = isinstance(packages, list) and all(
    isinstance(p, dict) and isinstance(p.get("name"), str) and isinstance(p.get("version"), str)
    for p in packages)
versions = []
if valid:
    versions = [p["version"] for p in packages if p["name"] == "octa-runner-protocol" and "source" not in p]
print(json.dumps({"valid": valid and len(versions) <= 1, "version": next(iter(versions), "")}))
`], { input: lockfile, encoding: 'utf8', maxBuffer: 4096 });
  if (locked.error) throw processFailure(locked, 'ui_toolchain_unavailable');
  if (locked.signal || locked.status !== 0)
    throw new Error(diagnoseSource ? 'ui_toolchain_unavailable' : 'ui_api_export_failed');
  let result;
  try { result = JSON.parse(locked.stdout); }
  catch { throw new Error('ui_toolchain_unavailable'); }
  if (result?.valid === false) throw new Error(diagnoseSource ? 'ui_source_check_failed' : 'ui_api_export_failed');
  if (result?.valid !== true || typeof result.version !== 'string') throw new Error('ui_toolchain_unavailable');
  if (!result.version) return null;
  const sources = resolve(toolchain, 'octa-sources');
  if (!existsSync(sources) || !readdirSync(sources).includes(result.version))
    throw new Error('ui_octa_source_unavailable');
  const installed = join(sources, result.version);
  if (!existsSync(join(installed, 'Cargo.toml'))) throw new Error('ui_octa_source_unavailable');
  return installed;
}

function attachTargetOcta(toolchain, destination, diagnoseSource) {
  const octa = targetOcta(toolchain, destination, diagnoseSource);
  if (!octa) return null;
  const companion = join(dirname(destination), 'octa');
  symlinkSync(octa, companion);
  return companion;
}

function generateTargetApi(toolchain, destination, diagnoseSource) {
  const scratch = mkdtempSync(join(dirname(destination), '.api-export-'));
  try {
    const cargoHome = join(scratch, 'cargo');
    mkdirSync(cargoHome, { mode: 0o700 });
    const registry = join(cargoHome, 'registry');
    mkdirSync(join(registry, 'src'), { recursive: true, mode: 0o700 });
    // Cargo unpacks only needed locked archives into private scratch. Installed
    // compressed packages and sparse index metadata remain read-only.
    for (const name of ['cache', 'index']) {
      const installed = join(toolchain, 'cargo/registry', name);
      if (existsSync(installed)) symlinkSync(installed, join(registry, name));
    }
    const environment = { PATH: '/usr/local/bin:/usr/bin:/bin', LANG: 'C', HOME: scratch, TMPDIR: scratch,
      CARGO_HOME: cargoHome, CARGO_TARGET_DIR: join(scratch, 'target'),
      RUSTC: join(toolchain, 'rust/bin/rustc'), CARGO_BUILD_JOBS: '1',
      CARGO_INCREMENTAL: '0', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_NET_OFFLINE: 'true', CARGO_TERM_COLOR: 'never' };
    const exported = spawnSync(join(toolchain, 'rust/bin/cargo'), [
      'run', '--quiet', '--offline', '--locked', '--package', OPENAPI_PACKAGE, '--example', OPENAPI_EXPORTER,
    ], { cwd: destination, encoding: 'utf8', maxBuffer: 16 * 1024 * 1024, env: environment });
    if (exported.status !== 0) {
      const reasons = { tests_failed: 'ui_source_check_failed', toolchain_unavailable: 'ui_toolchain_unavailable',
        check_dependency_unavailable: 'ui_dependency_unavailable' };
      const reason = diagnoseSource && exported.status === 101 && !exported.error
        ? reasons[cargoCheckFailure(exported.stderr, destination)] : undefined;
      const failure = processFailure(exported, exported.error?.code === 'ENOENT'
        ? 'ui_toolchain_unavailable' : reason ?? 'ui_api_export_failed');
      if (exported.signal) failure.cargoExit = `terminated by ${exported.signal}`;
      else if (exported.status !== null) failure.cargoExit = `exited with code ${exported.status}`;
      throw failure;
    }
    const schema = join(scratch, 'openapi.json');
    try { JSON.parse(exported.stdout); }
    catch { throw new Error('ui_api_export_failed'); }
    writeFileSync(schema, exported.stdout, { flag: 'wx', mode: 0o600 });
    const generated = spawnSync(process.execPath, ['scripts/generate-api.mjs'], {
      cwd: join(destination, 'ui'), encoding: 'utf8', maxBuffer: 4096,
      env: { ...environment, OCTACITY_OPENAPI_SCHEMA_FILE: schema },
    });
    if (generated.status !== 0) throw processFailure(generated, 'ui_schema_mismatch');
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

function copySource(source, destination) {
  cpSync(source, destination, { recursive: true, dereference: false, filter: (path) =>
    !['.git', 'ui/node_modules', 'ui/.generated'].some((name) => resolve(path) === resolve(source, name)) });
}

export function prepareCoder(toolchain, source, workspace, withUi = false) {
  if (!lstatSync(source).isDirectory()) throw new Error('ui_toolchain_unavailable');
  mkdirSync(workspace, { mode: 0o700 });
  try {
    const destination = join(workspace, 'source');
    if (withUi) prepare(toolchain, source, destination, { keepOcta: true });
    else {
      mkdirSync(destination, { mode: 0o700 });
      copySource(source, destination);
      attachTargetOcta(toolchain, destination);
    }
  } catch (error) {
    rmSync(workspace, { recursive: true, force: true });
    throw error;
  }
}

export function prepare(toolchain, source, destination, { keepOcta = false, diagnoseSource = false } = {}) {
  const manifest = JSON.parse(file(join(toolchain, 'manifest.json')));
  if (manifest.version !== 3) throw new Error('ui_toolchain_unavailable');
  const inputs = Object.keys(manifest.inputs);
  let regenerate = false;
  for (const name of inputs) {
    let current;
    try { current = digest(join(source, name)); }
    catch { current = null; }
    if (current !== manifest.inputs?.[name]) {
      if (dependencyInputs.includes(name)) throw new Error('ui_dependency_mismatch');
      regenerate = true;
    }
  }
  for (const path of [source, join(source, 'ui'), join(toolchain, 'node_modules'), join(toolchain, 'generated')]) {
    if (!lstatSync(path).isDirectory()) throw new Error('ui_toolchain_unavailable');
  }
  // mkdir is exclusive: a caller can never replace an existing checkout or follow
  // a candidate-supplied directory symlink while attaching installed tools.
  mkdirSync(destination, { mode: 0o700 });
  let companion;
  try {
    copySource(source, destination);
    if (regenerate || keepOcta) companion = attachTargetOcta(toolchain, destination, diagnoseSource);
    // Tools may create top-level caches (Vite's config bundle and transform cache).
    // Keep those per workspace while sharing the immutable dependency packages.
    const modules = join(destination, 'ui/node_modules');
    mkdirSync(modules, { mode: 0o700 });
    for (const name of readdirSync(join(toolchain, 'node_modules'))) {
      if (name === '.vite' || name === '.vite-temp') continue;
      symlinkSync(join(toolchain, 'node_modules', name), join(modules, name));
    }
    if (regenerate) generateTargetApi(toolchain, destination, diagnoseSource);
    else symlinkSync(join(toolchain, 'generated'), join(destination, 'ui/.generated'));
  } catch (error) {
    rmSync(destination, { recursive: true, force: true });
    if (companion && keepOcta) rmSync(companion);
    throw error;
  } finally {
    if (companion && !keepOcta) rmSync(companion);
  }
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    const [mode, toolchain, source, destination, ...options] = process.argv.slice(2);
    if (mode === 'freeze') freeze(toolchain, source, destination);
    else if (mode === 'prepare' && options.every((option) => option === '--offline-rust' || option === '--project-checks'))
      prepare(toolchain, source, destination, {
        keepOcta: options.includes('--offline-rust'), diagnoseSource: options.includes('--project-checks'),
      });
    else if (mode === 'prepare-coder' && (options.length === 0 || options.length === 1 && options[0] === '--ui'))
      prepareCoder(toolchain, source, destination, options.length === 1);
    else throw new Error('ui_toolchain_unavailable');
  } catch (error) {
    const allowed = ['ui_dependency_mismatch', 'ui_schema_mismatch', 'ui_workspace_exhausted',
      'ui_octa_source_unavailable', 'ui_api_export_failed', 'ui_source_check_failed', 'ui_dependency_unavailable'];
    const reason = error.code === 'ENOSPC' ? 'ui_workspace_exhausted'
      : allowed.includes(error.message) ? error.message : 'ui_toolchain_unavailable';
    // Keep stderr machine-readable for the protected verifier. Only the child
    // exit status is safe to show alongside the public preparation command.
    if (error.cargoExit) process.stdout.write(`OpenAPI export: Cargo ${error.cargoExit}.\n`);
    process.stderr.write(`${reason}\n`);
    process.exitCode = reason === 'ui_source_check_failed' ? 1 : 2;
  }
}
