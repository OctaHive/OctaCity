// Installed offline toolchain for OctaCity UI verification. API generation runs
// against a disposable source copy; installed tools and original sources stay intact.
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { constants, cpSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { dirname, isAbsolute, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

// Matching producer inputs can reuse installed generated files. Other revisions
// export their own API using the installed offline compiler and dependencies.
const dependencyInputs = ['ui/package.json', 'ui/pnpm-lock.yaml'];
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

function targetOcta(toolchain, source) {
  // Use the same protocol package that identifies a verified Octa archive.
  // A registry copy or an unrelated workspace package is not the sibling source.
  const locked = spawnSync('python3', ['-I', '-c', `
import sys
import tomllib

versions = [p["version"] for p in tomllib.loads(sys.stdin.read()).get("package", [])
            if p["name"] == "octa-runner-protocol" and "source" not in p]
if len(versions) > 1:
    sys.exit(1)
sys.stdout.write(versions[0] if versions else "")
`], { input: file(join(source, 'Cargo.lock')), encoding: 'utf8', maxBuffer: 4096 });
  if (locked.error) throw processFailure(locked, 'ui_toolchain_unavailable');
  if (locked.status !== 0) throw new Error('ui_api_export_failed');
  if (!locked.stdout) return null;
  const sources = resolve(toolchain, 'octa-sources');
  if (!existsSync(sources) || !readdirSync(sources).includes(locked.stdout))
    throw new Error('ui_octa_source_unavailable');
  const installed = join(sources, locked.stdout);
  if (!existsSync(join(installed, 'Cargo.toml'))) throw new Error('ui_octa_source_unavailable');
  return installed;
}

function attachTargetOcta(toolchain, destination) {
  const octa = targetOcta(toolchain, destination);
  if (!octa) return null;
  const companion = join(dirname(destination), 'octa');
  symlinkSync(octa, companion);
  return companion;
}

function generateTargetApi(toolchain, destination) {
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
      CARGO_INCREMENTAL: '0', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_NET_OFFLINE: 'true' };
    const exported = spawnSync(join(toolchain, 'rust/bin/cargo'), [
      'run', '--quiet', '--offline', '--locked', '--package', 'octacity-server-api-rest', '--example', 'export_openapi',
    ], { cwd: destination, encoding: 'utf8', maxBuffer: 16 * 1024 * 1024, env: environment });
    if (exported.status !== 0) {
      const failure = processFailure(exported, exported.error?.code === 'ENOENT'
        ? 'ui_toolchain_unavailable' : 'ui_api_export_failed');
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

export function prepare(toolchain, source, destination, { keepOcta = false } = {}) {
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
    if (regenerate || keepOcta) companion = attachTargetOcta(toolchain, destination);
    // Tools may create top-level caches (Vite's config bundle and transform cache).
    // Keep those per workspace while sharing the immutable dependency packages.
    const modules = join(destination, 'ui/node_modules');
    mkdirSync(modules, { mode: 0o700 });
    for (const name of readdirSync(join(toolchain, 'node_modules'))) {
      if (name === '.vite' || name === '.vite-temp') continue;
      symlinkSync(join(toolchain, 'node_modules', name), join(modules, name));
    }
    if (regenerate) generateTargetApi(toolchain, destination);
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
    const [mode, toolchain, source, destination, option] = process.argv.slice(2);
    if (mode === 'freeze') freeze(toolchain, source, destination);
    else if (mode === 'prepare') prepare(toolchain, source, destination);
    else if (mode === 'prepare-coder' && (option === undefined || option === '--ui'))
      prepareCoder(toolchain, source, destination, option === '--ui');
    else throw new Error('ui_toolchain_unavailable');
  } catch (error) {
    const allowed = ['ui_dependency_mismatch', 'ui_schema_mismatch', 'ui_workspace_exhausted',
      'ui_octa_source_unavailable', 'ui_api_export_failed'];
    const reason = error.code === 'ENOSPC' ? 'ui_workspace_exhausted'
      : allowed.includes(error.message) ? error.message : 'ui_toolchain_unavailable';
    // Keep stderr machine-readable for the protected verifier. Only the child
    // exit status is safe to show alongside the public preparation command.
    if (error.cargoExit) process.stdout.write(`OpenAPI export: Cargo ${error.cargoExit}.\n`);
    process.stderr.write(`${reason}\n`);
    process.exitCode = 2;
  }
}
