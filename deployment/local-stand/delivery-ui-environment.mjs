// Installed offline toolchain for OctaCity UI verification. No dependency scripts
// or network operations run against a candidate; only its disposable copy is edited.
import { createHash } from 'node:crypto';
import { constants, cpSync, lstatSync, mkdirSync, readFileSync, readdirSync, realpathSync, symlinkSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

// Generated API files belong to the installed server contract. The UI dependency
// and generator formats must match; ordinary application edits remain permitted.
const dependencyInputs = ['ui/package.json', 'ui/pnpm-lock.yaml'];
// Exact generator entry point and its local imports; build/check scripts are not
// inputs to the installed API contracts.
const generatorInputs = ['generate-api.mjs', 'issue-constraints.mjs',
  'issue-workflow-constraints.mjs', 'factory-authoring-schemas.mjs']
  .map((name) => `ui/scripts/${name}`);
const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');

function file(path) {
  const info = lstatSync(path);
  if (!info.isFile() || info.size > 16 * 1024 * 1024) throw new Error('ui_schema_mismatch');
  return readFileSync(path, { flag: constants.O_RDONLY | constants.O_NOFOLLOW });
}

function digest(path) {
  const info = lstatSync(path);
  if (info.isFile()) return sha256(file(path));
  if (!info.isDirectory()) throw new Error('ui_schema_mismatch');
  return sha256(JSON.stringify(readdirSync(path).sort().map((name) => [name, digest(join(path, name))])));
}

function fingerprints(source, inputs) {
  return Object.fromEntries(inputs.map((name) => [name, digest(join(source, name))]));
}

export function freeze(toolchain, source) {
  const inputs = [...dependencyInputs, ...generatorInputs];
  writeFileSync(join(toolchain, 'manifest.json'), JSON.stringify({ version: 1, inputs: fingerprints(source, inputs) }),
    { flag: 'wx', mode: 0o444 });
}

export function prepare(toolchain, source, destination) {
  const manifest = JSON.parse(file(join(toolchain, 'manifest.json')));
  if (manifest.version !== 1) throw new Error('ui_toolchain_unavailable');
  const inputs = Object.keys(manifest.inputs);
  const current = fingerprints(source, inputs);
  for (const name of inputs) {
    if (current[name] !== manifest.inputs?.[name]) {
      throw new Error(name === 'ui/package.json' || name === 'ui/pnpm-lock.yaml'
        ? 'ui_dependency_mismatch' : 'ui_schema_mismatch');
    }
  }
  for (const path of [source, join(source, 'ui'), join(toolchain, 'node_modules'), join(toolchain, 'generated')]) {
    if (!lstatSync(path).isDirectory()) throw new Error('ui_toolchain_unavailable');
  }
  // mkdir is exclusive: a caller can never replace an existing checkout or follow
  // a candidate-supplied directory symlink while attaching installed tools.
  mkdirSync(destination, { mode: 0o700 });
  cpSync(source, destination, { recursive: true, dereference: false, filter: (path) =>
    !['.git', 'ui/node_modules', 'ui/.generated'].some((name) => resolve(path) === resolve(source, name)) });
  // Tools may create top-level caches (Vite's config bundle and transform cache).
  // Keep those per workspace while sharing the immutable dependency packages.
  const modules = join(destination, 'ui/node_modules');
  mkdirSync(modules, { mode: 0o700 });
  for (const name of readdirSync(join(toolchain, 'node_modules'))) {
    if (name === '.vite' || name === '.vite-temp') continue;
    symlinkSync(join(toolchain, 'node_modules', name), join(modules, name));
  }
  symlinkSync(join(toolchain, 'generated'), join(destination, 'ui/.generated'));
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    const [mode, toolchain, source, destination] = process.argv.slice(2);
    if (mode === 'freeze') freeze(toolchain, source);
    else if (mode === 'prepare') prepare(toolchain, source, destination);
    else throw new Error('ui_toolchain_unavailable');
  } catch (error) {
    const allowed = ['ui_dependency_mismatch', 'ui_schema_mismatch'];
    process.stderr.write(`${allowed.includes(error.message) ? error.message : 'ui_toolchain_unavailable'}\n`);
    process.exitCode = 2;
  }
}
