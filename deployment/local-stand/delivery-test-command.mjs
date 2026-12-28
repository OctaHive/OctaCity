// Installed command for running protected checks against the exact selected source.
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { constants, cpSync, existsSync, fstatSync, openSync, readSync, closeSync, mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { basename, dirname, isAbsolute, join, relative, resolve, sep } from 'node:path';
import { cargoCheckFailure } from './delivery-cargo-failure.mjs';
import { performance } from 'node:perf_hooks';
import { isDeepStrictEqual } from 'node:util';

const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');
const portablePath = (path) => typeof path === 'string' && path.length <= 512 &&
  path.split('/').every((part) => /^[A-Za-z0-9_][A-Za-z0-9_.-]*$/.test(part) && part.toLowerCase() !== '.git');

function read(path, limit) {
  const fd = openSync(path, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
  try {
    if (!fstatSync(fd).isFile()) throw new Error();
    const bytes = Buffer.alloc(limit + 1);
    let size = 0;
    while (size < bytes.length) {
      const count = readSync(fd, bytes, size, bytes.length - size, size);
      if (!count) break;
      size += count;
    }
    if (size > limit) throw new Error();
    return bytes.subarray(0, size);
  } finally {
    closeSync(fd);
  }
}

function checkedProgram(program, digest) {
  if (!program.length || program.length > 16384 || sha256(program) !== digest) throw new Error();
  return program;
}

// The server selects this inventory from the accepted authoring attempt and
// signs its read-only file mounts. Check every entry before starting any script.
function retainedPrograms(input, files, entrypoints) {
  if (!Array.isArray(files) || files.length === 0 || files.length > 64 ||
      !Array.isArray(entrypoints) || entrypoints.length === 0 || entrypoints.length > files.length ||
      new Set(entrypoints).size !== entrypoints.length)
    throw new Error();
  const retained = new Map();
  for (const { path, class: testClass, artifact } of files) {
    if (typeof testClass !== 'string' || !testClass ||
        !portablePath(path) || retained.has(path))
      throw new Error();
    const program = checkedProgram(input(`tests/${path}`, 16384), artifact.content_digest);
    if (program.length !== artifact.encoded_size) throw new Error();
    retained.set(path, { testClass, program });
  }
  return entrypoints.map((path) => {
    if (typeof path !== 'string' || !path.endsWith('.sh') || !retained.has(path)) throw new Error();
    return retained.get(path);
  });
}

function supplementPrograms(supplement, testClass) {
  const { files, entries } = supplement;
  if (!Array.isArray(files) || !files.length || files.length > 64 ||
      !Array.isArray(entries) || !entries.length || entries.length > 64) throw new Error();
  const selected = new Map();
  let total = 0;
  for (const { path, content_base64, sha256: digest } of files) {
    if (!portablePath(path) || selected.has(path.toLowerCase()) ||
        typeof content_base64 !== 'string' || content_base64.length > 349528) throw new Error();
    const bytes = Buffer.from(content_base64, 'base64');
    total += bytes.length;
    if (total > 262144 || bytes.toString('base64') !== content_base64 || sha256(bytes) !== digest)
      throw new Error();
    selected.set(path.toLowerCase(), { path, bytes });
  }
  const used = new Set();
  const checks = entries.map(({ kind, path, task }) => {
    const file = portablePath(path) && selected.get(path.toLowerCase());
    const identity = JSON.stringify([kind, path, task]);
    if (!file || file.path !== path || !file.bytes.length || file.bytes.includes(0) || used.has(identity))
      throw new Error();
    used.add(identity);
    if (kind === 'shell' && path.endsWith('.sh') && task === undefined)
      return { testClass, script: path, files: selected };
    if (kind === 'octafile' && typeof task === 'string' && Buffer.byteLength(task) <= 128 &&
        !/[*\p{Cc}]/u.test(task) && task.split(':').every(Boolean))
      return { testClass, octafile: path, task, files: selected };
    throw new Error();
  });
  return checks;
}

function stageFiles(selected, root) {
  for (const { path, bytes } of selected.values()) {
    const destination = join(root, path);
    mkdirSync(dirname(destination), { recursive: true, mode: 0o700 });
    writeFileSync(destination, bytes, { flag: 'wx', mode: 0o400 });
  }
}

function octaStatus(result, requestId, task) {
  if (!result || result.error || result.signal || ![0, 1].includes(result.status)) return null;
  try {
    const terminal = JSON.parse(result.stdout.trimEnd().split('\n').at(-1));
    if (terminal.type !== 'finished' || terminal.request_id !== requestId ||
        terminal.results?.length !== 1 || terminal.results[0].command !== task) return null;
    const { conclusion } = terminal.results[0];
    if (result.status === 0 && terminal.status === 'succeeded' && conclusion.status === 'succeeded') return 0;
    if (result.status === 1 && terminal.status === 'failed' && conclusion.status === 'failed' &&
        conclusion.failure?.kind === 'command' && conclusion.failure.exit_code === 1) return 1;
  } catch {
    // Discard malformed/private runner output. It is not an assertion result.
  }
  return null;
}

// The namespace init owns the check and all descendants. Give it only its own
// scratch and temporary files, and hide the report directory. Mount these
// in the supervisor's user namespace, then enter a child user namespace so
// the check cannot remove them. The supervisor needs no guest-root grants.
const CHECK_NAMESPACE = `
output=$1
scratch=$2
private=$3
workdir=$4
prepared=$5
source=$6
hidden=$7
repository=$8
supervisor=$9
shift 9
if [ "$prepared" != - ]; then
  mount --bind "$prepared" "$source" || exit 2
  mount -o remount,bind,ro "$source" || exit 2
fi
if [ "$CARGO_NET_OFFLINE" = true ]; then
  # Put the checked-out source and its exact Octa sibling in the same read-only
  # view. The separately mounted private directory owns Cargo home and target.
  mount --bind "$(dirname "$prepared")" "$private/checkout" || exit 2
  mount -o remount,bind,ro "$private/checkout" || exit 2
fi
if [ -n "$OCTACITY_VERIFIED_PACKAGE_SOURCE" ]; then
  # Only the compiler-owned dependency subtree survives hiding protected files.
  mount --rbind "$OCTACITY_VERIFIED_PACKAGE_SOURCE" "$private/dependencies" || exit 2
  mount -o remount,bind,ro "$private/dependencies" || exit 2
  unset OCTACITY_VERIFIED_PACKAGE_SOURCE
fi
if [ "$CARGO_NET_OFFLINE" = true ] || [ -n "$OCTACITY_PREPARED_DEPENDENCIES" ]; then
  mount --rbind "$private" "$scratch" || exit 2
else
  mount --bind "$private" "$scratch" || exit 2
fi
mount -t tmpfs -o ro,nodev,nosuid,noexec,mode=000,size=4k tmpfs "$output" || exit 2
if [ "$hidden" != - ]; then
  mount -t tmpfs -o ro,nodev,nosuid,noexec,mode=000,size=4k tmpfs "$hidden" || exit 2
fi
for directory in /tmp /var/tmp /dev/shm; do
  mount -t tmpfs -o nodev,nosuid,mode=1777 tmpfs "$directory" || exit 2
done
cd "$workdir" || exit 2
if [ "$repository" = true ]; then
  command -v "$1" >/dev/null 2>&1 || exit 127
  exec /usr/bin/unshare --map-root-user -- "$1" -I -B -c "$supervisor" "$@"
fi
exec /usr/bin/unshare --map-root-user -- /bin/sh -c '
  command -v "$1" >/dev/null 2>&1 || exit 127
  failures="\${OCTACITY_CHECK_FAILURE_EXIT_CODES-1}"
  unset OCTACITY_CHECK_FAILURE_EXIT_CODES
  "$@"
  status=$?
  case $status in
    0) exit 0 ;;
    101) exit 11 ;;
    126|127) exit 127 ;;
  esac
  case " $failures " in
    *" $status "*) exit 10 ;;
    *) exit 2 ;;
  esac
' check "$@"
`;

const CHECK_EXIT_STATUS = new Map([[0, 0], [10, 1], [11, 101], [127, 127]]);

// Process text can contain protected tests or credentials. Inspect it only here;
// retain a closed reason, never the text, paths or stack trace.
const NODE_DEPENDENCY_CODES = ['ERR_MODULE_NOT_FOUND', 'MODULE_NOT_FOUND', 'ERR_PACKAGE_PATH_NOT_EXPORTED'];
const NODE_DEPENDENCY_ERROR = new RegExp(`\\b(?:${NODE_DEPENDENCY_CODES.join('|')})\\b`);
const NODE_LOADER_ERROR = new RegExp(
  `^(?:Error \\[(?:${NODE_DEPENDENCY_CODES.join('|')})\\]:|Error: Cannot find module )`, 'm');
const BROWSER_EXECUTABLE_MISSING = /browserType\.launch: Executable (?:doesn't|does not) exist/;
const NODE_BROWSER_ERROR = new RegExp(`^(?:Error: )?${BROWSER_EXECUTABLE_MISSING.source}`, 'm');

function unavailableCheckInput(output, node = false) {
  if ((node ? NODE_LOADER_ERROR : NODE_DEPENDENCY_ERROR).test(output))
    return 'check_dependency_unavailable';
  if ((node ? NODE_BROWSER_ERROR : BROWSER_EXECUTABLE_MISSING).test(output))
    return 'check_browser_unavailable';
}

function checkFailure(result, requireSignal = false) {
  if (!result || result.error?.code === 'ETIMEDOUT') return 'check_timed_out';
  if (result.error?.code === 'ENOBUFS') return 'check_output_limit_exceeded';
  if (result.error || result.signal || result.interrupted) return 'check_execution_failed';
  return unavailableCheckInput(result.stderr) ??
    (requireSignal && result.status === 1 ? 'assertion_result_missing' : 'check_execution_failed');
}

// Node emits a worker summary only for a file that actually ran the test
// harness. The final aggregate also includes synthetic successes for files.
const CHECK_REPORT_FD = 3;
const NODE_TEST_FAILURES = ['check_dependency_unavailable', 'check_browser_unavailable', 'check_execution_failed'];
const NODE_TEST_SUMMARY = new RegExp(
  `^\\{"passed":(\\d+),"failure":(?:null|"(${NODE_TEST_FAILURES.join('|')})")\\}$`);
const NODE_TEST_REPORTER = `import { writeSync } from 'node:fs';
import { resolve } from 'node:path';
export default async function* (events) {
  let passed = 0;
  const failures = new Set();
  const startupFailures = new Map();
  for await (const {type, data} of events) {
    if (type === 'test:stderr' && data.file) {
      if (${NODE_LOADER_ERROR}.test(data.message)) startupFailures.set(resolve(data.file), 'check_dependency_unavailable');
      else if (${NODE_BROWSER_ERROR}.test(data.message)) startupFailures.set(resolve(data.file), 'check_browser_unavailable');
    }
    if (type === 'test:fail') {
      const {cause, exitCode, signal} = data.details.error ?? {};
      if (signal) failures.add('check_execution_failed');
      if (${JSON.stringify(NODE_DEPENDENCY_CODES)}.includes(cause?.code)) failures.add('check_dependency_unavailable');
      if (cause?.code !== 'ERR_ASSERTION' && ${BROWSER_EXECUTABLE_MISSING}.test(cause?.message ?? ''))
        failures.add('check_browser_unavailable');
      // When startup aborts a worker, Node reports the exit and forwards the diagnostic separately.
      if (exitCode === 1 && data.file) {
        const startup = startupFailures.get(resolve(data.file));
        if (startup) failures.add(startup);
      }
    }
    if (type === 'test:summary') {
      if (data.file) passed += data.counts.passed;
      else {
        const failure = ${JSON.stringify(NODE_TEST_FAILURES)}.find(reason => failures.has(reason)) ?? null;
        writeSync(${CHECK_REPORT_FD}, JSON.stringify({passed, failure}) + '\\n');
      }
    }
  }
}`;

const NODE_TEST_CONTROLS = new Set([
  '--test-reporter', '--test-reporter-destination', '--experimental-test-isolation', '--test-isolation',
]);
// Only forward options that keep checkout code in isolated test workers.
// Node can add new parent-process loaders or configuration options over time.
const NODE_TEST_OPTIONS = new Set([
  '-C', '--conditions', '--enable-source-maps', '--experimental-strip-types', '--no-strip-types',
  '--experimental-transform-types', '--experimental-test-module-mocks', '--experimental-test-tag-filter',
  '--max-old-space-size', '--no-warnings', '--title',
  '--test-concurrency', '--test-force-exit', '--test-name-pattern', '--test-only', '--test-random-seed',
  '--test-randomize', '--test-shard', '--test-skip-pattern', '--test-timeout',
  '--experimental-test-coverage', '--test-coverage-branches', '--test-coverage-exclude',
  '--test-coverage-functions', '--test-coverage-include', '--test-coverage-include-all', '--test-coverage-lines',
]);
const nodeOptionName = (argument) => argument.split('=', 1)[0].replaceAll('_', '-');

function installedNodeExecutable(program) {
  // The verifier itself was started with the Node from the pinned image.
  // Always invoke that executable, even when the declaration uses an alias.
  if (program === 'node' || program === 'nodejs') return process.execPath;
  if (!isAbsolute(program)) return null;
  try {
    return realpathSync(program) === realpathSync(process.execPath) ? process.execPath : null;
  } catch {
    return null;
  }
}

function nodeTestArguments(args, help) {
  // Read the installed Node CLI's value syntax, including its aliases. An option
  // we cannot interpret must never turn a possible test into an exit-code check.
  const cli = new Map();
  for (const line of help.split('\n')) {
    const option = line.match(/^  ((?:--?[\w-]+, )*--?[\w-]+)(=[^\s]+|\[[^\s]+)?(?:\s{2,}|\s*$)/);
    if (!option) continue;
    for (const name of option[1].split(', ')) cli.set(name, option[2]?.startsWith('=') ?? false);
  }
  if (!cli.has('--test') || !cli.has('--test-reporter')) return undefined;
  const options = [];
  let testMode = false;
  let index = 0;
  while (index < args.length) {
    const argument = args[index];
    if (argument === '-' || argument === '--' || !argument.startsWith('-')) break;
    const name = nodeOptionName(argument);
    const attached = argument.includes('=');
    const hasValue = cli.get(name) ?? (name.startsWith('--no-') && cli.get(`--${name.slice(5)}`) === false ? false : undefined);
    // V8 options can be absent from --help. An attached value occupies one
    // argument, so let Node validate it without guessing the next token's role.
    if (hasValue === undefined && !attached) return undefined;
    const width = hasValue && !attached ? 2 : 1;
    if (width === 2 && (index + 1 >= args.length || nodeOptionName(args[index + 1]) === '--test'))
      return undefined;
    if (name === '--test' || name === '--no-test') testMode = name === '--test';
    else if (!NODE_TEST_CONTROLS.has(name)) options.push(args.slice(index, index + width));
    index += width;
  }
  if (!testMode) return null;
  if (options.some(([argument]) => !NODE_TEST_OPTIONS.has(nodeOptionName(argument)))) return undefined;
  // The verifier controls the report and keeps Node's default process
  // isolation. Preserve the test selection, arguments and all other options.
  const targets = args.slice(index + Number(args[index] === '--'));
  return { targets, argv: [
    '--test',
    `--test-reporter=data:text/javascript,${encodeURIComponent(NODE_TEST_REPORTER)}`,
    ...options.flat(), ...args.slice(index),
  ] };
}

function unavailableExplicitNodeTest(targets, source) {
  const outsideCheckout = (path) => isAbsolute(path) || path === '..' || path.startsWith(`..${sep}`);
  const checkout = realpathSync(source);
  return targets.some((target) => {
    const path = relative(source, resolve(source, target));
    if (!path || outsideCheckout(path) || /[*?[{]/.test(target))
      return false;
    try { return outsideCheckout(relative(checkout, realpathSync(join(checkout, path)))); }
    catch (error) { return ['ENOENT', 'ENOTDIR', 'ELOOP'].includes(error.code); }
  });
}

function projectCheckVerdict(result, cwd, executable, nodeTest, failureCodes) {
  if (result.error || result.signal)
    return result.error?.code === 'ENOENT' ? 'toolchain_unavailable' : checkFailure(result);
  if (result.status === 127) return 'toolchain_unavailable';
  if (nodeTest) {
    const summary = result.output?.[CHECK_REPORT_FD]?.trim().match(NODE_TEST_SUMMARY);
    if (!summary) return 'assertion_result_missing';
    if (result.status === 0) return Number(summary[1]) > 0 ? 'passed' : 'no_tests_executed';
    return summary[2] ?? (result.status === 1 ? 'tests_failed' : 'check_execution_failed');
  }
  if (result.status === 0) return 'passed';
  if (result.status === 101 && executable === 'cargo') {
    const reason = cargoCheckFailure(result.stderr, cwd, { compilerOutput: result.stdout });
    if (reason !== 'check_execution_failed' || !failureCodes.includes(101)) return reason;
  }
  const unavailable = executable === 'node' ? unavailableCheckInput(result.stderr, true)
    : unavailableCheckInput(`${result.stderr}\n${result.stdout}`);
  if (unavailable) return unavailable;
  return result.status === 1 || result.status === 101 && failureCodes.includes(101)
    ? 'tests_failed' : 'check_execution_failed';
}

// Public acceptance coordinates and numeric observations only. Never accept
// messages, expressions, paths or snippets supplied by a protected check.
function assertionFeedback(stdout) {
  const assertions = [];
  try {
    for (const line of stdout.split('\n')) {
      const prefix = 'octacity:assertion:';
      // Match the verdict check's trimEnd(): CRLF and trailing whitespace do
      // not turn the terminal marker into a malformed JSON observation.
      if (!line.startsWith(prefix) || line.trimEnd() === `${prefix}failed`) continue;
      const item = JSON.parse(line.slice(prefix.length));
      if (!item || Object.keys(item).length !== 4 ||
          !Object.keys(item).every((key) => ['acceptance_line', 'comparison', 'expected', 'actual'].includes(key)) ||
          !Number.isInteger(item.acceptance_line) || item.acceptance_line < 1 || item.acceptance_line > 65535 ||
          !Number.isSafeInteger(item.expected) || !Number.isSafeInteger(item.actual) ||
          typeof item.comparison !== 'string') return null;
      const comparisons = { equal: item.actual === item.expected, greater: item.actual > item.expected,
        less_or_equal: item.actual <= item.expected };
      if (!Object.hasOwn(comparisons, item.comparison) || comparisons[item.comparison]) return null;
      assertions.push(item);
      if (assertions.length > 32) return null;
    }
    return assertions;
  } catch { return null; }
}

// The verifier reads a bounded protocol separately from stdout and stderr.
// Do not give commands launched by the tests an inheritable control descriptor.
// Keep a waiter as PID 1 and preserve whether the child exited or was signalled.
// A child exit code, including 11 or 127, cannot be mistaken for a waiter status.
const REPOSITORY_SIGNALLED = 11;
const WATCH_REPOSITORY_CHECK = `
import subprocess
import sys

try:
    status = subprocess.call(sys.argv[1:], pass_fds=(${CHECK_REPORT_FD},))
except FileNotFoundError:
    sys.exit(127)
sys.exit(${REPOSITORY_SIGNALLED} if status < 0 else int(status != 0))
`;
const RUN_UNITTEST = `
import os
import sys

os.set_inheritable(${CHECK_REPORT_FD}, False)
control = os.fdopen(${CHECK_REPORT_FD}, 'w', buffering=1)
try:
    import unittest
except ImportError:
    control.write('toolchain_unavailable\\n')
    sys.exit(2)

class SuiteResult(unittest.TextTestResult):
    executed = False

    def addSuccess(self, test):
        self.executed = True
        super().addSuccess(test)

    def addExpectedFailure(self, test, err):
        self.executed = True
        super().addExpectedFailure(test, err)

    def addSubTest(self, test, subtest, err):
        if err is None:
            self.executed = True
        super().addSubTest(test, subtest, err)

sys.path.insert(0, '.')
control.write('ready\\n')
runner = unittest.TextTestRunner(resultclass=SuiteResult)
run = unittest.main(module=None, exit=False, testRunner=runner, argv=['unittest', sys.argv[1]])
result = run.result
verdict = ('test_load_failed' if run.testLoader.errors else
           'tests_failed' if not result.wasSuccessful() else
           'no_tests_executed' if not result.executed else 'passed')
control.write(verdict + '\\n')
control.close()
sys.exit(0 if verdict == 'passed' else 1)
`;

const REPOSITORY_FAILURES = new Set(['test_load_failed', 'tests_failed', 'no_tests_executed']);
const supportedRepositoryCheck = ({ argv }) => Array.isArray(argv) && argv.length > 3 &&
  argv[0] === 'python3' && argv[1] === '-m' && argv[2] === 'unittest' &&
  argv.slice(3).every((target) => /^[A-Za-z_]\w*(?:\.[A-Za-z_]\w*)*$/.test(target));
const projectCheck = ({ class: name, argv }) => typeof name === 'string' &&
  Array.isArray(argv) && argv.length > 0 && argv.length <= 32 &&
  argv.every((arg) => typeof arg === 'string' && arg.length > 0 && Buffer.byteLength(arg) <= 512 && !arg.includes('\0'));

function offlineCargo(toolchain, privateRoot, runtimeRoot) {
  const registry = join(privateRoot, 'cargo/registry');
  mkdirSync(join(registry, 'src'), { recursive: true, mode: 0o700 });
  for (const name of ['cache', 'index'])
    symlinkSync(join(toolchain, 'cargo/registry', name), join(registry, name));
  return { CARGO_NET_OFFLINE: 'true', CARGO_HOME: join(runtimeRoot, 'cargo'),
    CARGO_TARGET_DIR: join(runtimeRoot, 'target') };
}

function verifyGroups(groups, source, deadline, testsRoot, output, octaRunner, policy, protectedRoot) {
  const env = { PATH: '/usr/local/bin:/usr/bin:/bin', LANG: 'C', HOME: '/workspace/scratch',
    ...(policy.ui_environment ? { PLAYWRIGHT_BROWSERS_PATH: join(policy.ui_environment, 'browsers') } : {}) };
  const scratchRoot = policy.isolate_checks ? join(dirname(output), 'scratch') : output;
  const dependencies = join(protectedRoot, 'environment-dependencies');
  const execute = (program, args, options, scratch, prepared, { hidden, repository = false, verification = false } = {}) => {
    const offlineRust = Boolean(prepared && policy.offline_rust);
    if (offlineRust) {
      options.env = { ...options.env,
        ...offlineCargo(policy.ui_environment, scratch, policy.isolate_checks ? scratchRoot : scratch) };
      if (policy.isolate_checks) mkdirSync(join(scratch, 'checkout'), { mode: 0o700 });
    }
    if (verification && policy.project_checks && existsSync(dependencies)) {
      mkdirSync(join(scratch, 'dependencies'), { mode: 0o700 });
      options.env = { ...options.env, OCTACITY_VERIFIED_PACKAGE_SOURCE: dependencies,
        OCTACITY_PREPARED_DEPENDENCIES: join(scratchRoot, 'dependencies') };
    }
    if (!policy.isolate_checks) return spawnSync(program, args, options);
    const result = spawnSync('/usr/bin/unshare', [
      '--map-root-user', '--pid', '--mount-proc', '--kill-child',
      '--', '/bin/sh', '-c', CHECK_NAMESPACE, 'check-namespace', output,
      scratchRoot, scratch, options.cwd, prepared ?? '-', source, hidden ?? '-', String(repository),
      repository ? WATCH_REPOSITORY_CHECK : '', program, ...args,
    ], { ...options, cwd: source, killSignal: 'SIGKILL' });
    // A namespace or mount failure cannot be mistaken for an assertion.
    if (repository) {
      result.interrupted = result.status === REPOSITORY_SIGNALLED;
    } else {
      result.status = CHECK_EXIT_STATUS.get(result.status) ?? null;
    }
    return result;
  };
  const preparation = policy.ui_environment ? mkdtempSync(join(scratchRoot, '.verification-source-')) : null;
  const prepared = preparation && join(preparation, 'source');
  try {
    if (prepared) {
      const remaining = Math.floor(deadline - performance.now());
      // Prepare before staging tests, with the original protected mounts hidden.
      const result = remaining > 0 ? execute(process.execPath,
        [join(policy.ui_environment, 'prepare.mjs'), 'prepare', policy.ui_environment, source,
          policy.isolate_checks ? join(scratchRoot, 'source') : prepared,
          ...(policy.offline_rust ? ['--offline-rust'] : []),
          ...(policy.project_checks ? ['--project-checks'] : [])],
        { cwd: policy.isolate_checks ? scratchRoot : source,
          encoding: 'utf8', timeout: remaining, maxBuffer: 4096, env }, preparation, null, { hidden: protectedRoot }) : null;
      if (result?.status !== 0) {
        const reasons = { ui_dependency_mismatch: 'dependency_mismatch',
          ui_schema_mismatch: 'generated_contract_mismatch', ui_workspace_exhausted: 'workspace_exhausted',
          ui_octa_source_unavailable: 'octa_source_unavailable', ui_api_export_failed: 'api_export_failed',
          ui_dependency_unavailable: 'check_dependency_unavailable' };
        const reported = result?.stderr?.trim();
        const sourceRejected = Boolean(policy.project_checks && result?.status === 1 &&
          !result.error && !result.signal && reported === 'ui_source_check_failed');
        const reason = sourceRejected ? 'source_preparation_rejected'
          : !result || result.error?.code === 'ETIMEDOUT' ? 'preparation_timed_out'
          : Object.hasOwn(reasons, reported) ? reasons[reported] : 'toolchain_unavailable';
        process.stderr.write(sourceRejected ? 'Verification preparation rejected the checked source.\n'
          : `Verification environment preparation failed: ${reason}.\n`);
        return groups.map((checks) => ({
          preparationFailure: checks.length ? reason : null,
          classes: [...new Set(checks.map(({testClass}) => testClass))].sort().map((testClass) => ({
            class: testClass, outcome: 'indeterminate', preparation_failure: reason,
          })),
        }));
      }
    }
    const execution = { source, deadline, testsRoot, octaRunner, policy, env, scratchRoot, execute, prepared, protectedRoot };
    return groups.map((checks) => runChecks(checks, execution));
  } finally {
    if (preparation) rmSync(preparation, { recursive: true, force: true });
  }
}

function runChecks(checks, { source, deadline, testsRoot, octaRunner, policy, env, scratchRoot, execute, prepared, protectedRoot }) {
  const outcomes = new Map();
  let preparationFailure = null;
  for (const { testClass, program, script, octafile, task, files, argv, target, project } of checks) {
    const scratch = policy.isolate_checks || files || policy.ui_environment
      ? mkdtempSync(join(scratchRoot, '.verification-')) : null;
    const fixtureRoot = files ? (policy.isolate_checks ? scratchRoot : scratch) : null;
    let status = null;
    let classFailure = null;
    let repositoryFailure = null;
    let assertions = [];
    try {
      let checkedSource = source;
      if (prepared && policy.offline_rust) {
        const checkout = join(policy.isolate_checks ? scratchRoot : scratch, 'checkout');
        if (!policy.isolate_checks) cpSync(dirname(prepared), checkout, { recursive: true, verbatimSymlinks: true });
        checkedSource = join(checkout, 'source');
      } else if (prepared && !policy.isolate_checks) {
        // Standalone checks have no read-only bind mount. Keep their writable copies separate.
        checkedSource = join(scratch, 'source');
        cpSync(prepared, checkedSource, { recursive: true, verbatimSymlinks: true });
      }
      if (files) stageFiles(files, scratch);
      const remaining = Math.floor(deadline - performance.now());
      if (remaining > 0) {
        const options = { cwd: fixtureRoot ?? checkedSource, stdio: ['pipe', 'pipe', 'pipe'],
          encoding: 'utf8', maxBuffer: 64 * 1024, env, timeout: remaining };
        if (project) {
          const [program, ...args] = argv;
          const name = basename(program);
          const executable = name === 'nodejs' ? 'node' : name;
          const cargo = executable === 'cargo';
          const failureCodes = policy.check_failure_exit_codes?.[testClass] ?? [1];
          if (!Array.isArray(failureCodes) || !failureCodes.every((code) => Number.isInteger(code) && code >= 1 && code <= 125))
            throw new Error('Invalid Project check failure exit codes');
          options.env = { ...env, OCTACITY_CHECK_FAILURE_EXIT_CODES: failureCodes.join(' '),
            ...(cargo ? { CARGO_TERM_COLOR: 'never' } : {}) };
          let command = program;
          let nodeTest = null;
          if (executable === 'node' && args.some((argument) => nodeOptionName(argument) === '--test')) {
            command = installedNodeExecutable(program);
            if (!command) {
              classFailure = 'assertion_result_missing';
            } else {
              const help = execute(command, ['--help'], { ...options, cwd: source }, scratch, null, { hidden: protectedRoot });
              if (help.status === 0 && !help.error && !help.signal) {
                nodeTest = nodeTestArguments(args, help.stdout);
                if (nodeTest === undefined) classFailure = 'assertion_result_missing';
              } else {
                classFailure = help.status === 127 || help.error?.code === 'ENOENT'
                  ? 'toolchain_unavailable' : checkFailure(help);
              }
            }
          }
          const timeout = Math.floor(deadline - performance.now());
          if (!classFailure && timeout <= 0) classFailure = 'check_timed_out';
          let verdict = classFailure;
          // Node can run the remaining files even if one explicit target is absent.
          if (!verdict && nodeTest && unavailableExplicitNodeTest(nodeTest.targets, source)) verdict = 'test_load_failed';
          if (!verdict) {
            // Worker diagnostics arrive as reporter events. Drain ordinary
            // console output without buffering it alongside the verdict.
            if (nodeTest) options.stdio = ['pipe', 'ignore', 'ignore', 'pipe'];
            const result = execute(command, nodeTest?.argv ?? args, { ...options, timeout }, scratch, prepared, {
              hidden: protectedRoot, verification: true,
            });
            verdict = projectCheckVerdict(result, options.cwd, executable, nodeTest, failureCodes);
          }
          if (verdict === 'passed') status = 0;
          else if (REPOSITORY_FAILURES.has(verdict)) {
            status = 1;
            repositoryFailure = { argv, reason: verdict };
          } else {
            classFailure = verdict;
          }
        } else if (argv) {
          // Public repository code gets the captured source and its own scratch.
          // The supervisor hides the entire protected input mount.
          const result = execute(argv[0], ['-I', '-B', '-c', RUN_UNITTEST, target],
            { ...options, stdio: [...options.stdio, 'pipe'] }, scratch, prepared, {
              hidden: protectedRoot, repository: true,
            });
          const control = result.output?.[CHECK_REPORT_FD] ?? '';
          const [startup, verdict, end, extra] = control.split('\n');
          const completed = end === '' && extra === undefined;
          if (result.error || result.signal || result.interrupted) {
            classFailure = result.error?.code === 'ENOENT' ? 'toolchain_unavailable' : checkFailure(result);
          } else if (control === 'toolchain_unavailable\n' || (result.status === 127 && control === '')) {
            classFailure = 'toolchain_unavailable';
          } else if (startup === 'ready') {
            status = result.status === 0 && completed && verdict === 'passed' ? 0 : 1;
            if (status === 1) repositoryFailure = {
              argv, reason: completed && result.status === 1 && REPOSITORY_FAILURES.has(verdict)
                ? verdict : 'test_execution_incomplete',
            };
          } else {
            classFailure = checkFailure({ ...result, stderr: '' });
          }
        } else if (octafile) {
          const release = dirname(octaRunner);
          const request = { workspace: fixtureRoot, octafile, data_dir: join(fixtureRoot, '.octa'),
            plugins_dir: join(release, 'plugins'), plugin_lock: join(release, 'Octa.lock'),
            commands: [task], force: true, failfast: true, quiet: true, silence: true,
            variables: { OCTACITY_TEST_SOURCE: checkedSource, OCTACITY_TESTS_ROOT: fixtureRoot } };
          const requestId = 'protected-verification';
          const result = execute(octaRunner, [], {
            ...options, maxBuffer: 512 * 1024,
            input: JSON.stringify({ type: 'start', protocol_version: 3, request_id: requestId, request }) + '\n',
          }, scratch, prepared, { verification: true });
          status = octaStatus(result, requestId, task);
          if (status !== 0 && status !== 1) classFailure = checkFailure(result);
        } else {
          const root = fixtureRoot ?? testsRoot;
          const requireSignal = policy.explicit_assertion_failure === true && program;
          const invoke = (phase) => {
            const timeout = Math.floor(deadline - performance.now());
            if (timeout <= 0) return null;
            // Each full script invocation owns its temporary files. The prepared
            // read-only source is shared, but loading cannot contaminate verification.
            const workspace = phase ? mkdtempSync(join(scratchRoot, '.verification-phase-')) : scratch;
            try {
              return execute('/bin/sh', script ? [script, checkedSource] : ['-s', '--', checkedSource], {
                ...options, timeout, input: program, env: { ...env,
                  ...(root ? { OCTACITY_TESTS_ROOT: root } : {}),
                  ...(phase ? { OCTACITY_TEST_PHASE: phase } : {}),
                  ...(phase && !policy.isolate_checks ? { HOME: workspace, TMPDIR: workspace } : {}) },
              }, workspace, prepared, { verification: true });
            } finally {
              if (phase) rmSync(workspace, { recursive: true, force: true });
            }
          };
          // The authored script selects its project's compiler/test framework.
          // Collection is separately confirmed, never interpreted as an assertion.
          const preflight = policy.preflight_required === true && program;
          if (preflight) {
            const loaded = invoke('preflight');
            if (!loaded || loaded.error || loaded.signal || loaded.status !== 0 ||
                loaded.stdout.trimEnd().split('\n').at(-1) !== 'octacity:preflight:ready') {
              classFailure = checkFailure(loaded);
              process.stderr.write(`Verification loading preflight failed: ${classFailure}.\n`);
            }
          }
          const result = classFailure ? null : invoke(preflight ? 'verify' : null);
          if (result && !result.error && !result.signal &&
              (!requireSignal || result.status !== 1 ||
                result.stdout.trimEnd().split('\n').at(-1) === 'octacity:assertion:failed')) {
            status = result.status;
          }
          if (status !== 0 && status !== 1) classFailure ??= checkFailure(result, requireSignal);
          if (status === 1) {
            assertions = assertionFeedback(result.stdout) ?? [];
            if (policy.require_assertion_feedback && assertions.length === 0) {
              status = null;
              classFailure = 'assertion_result_missing';
            }
          }
        }
      } else {
        classFailure = 'check_timed_out';
      }
    } finally {
      if (scratch) rmSync(scratch, { recursive: true, force: true });
    }
    if (status !== 0 && status !== 1) {
      classFailure ??= 'check_execution_failed';
      preparationFailure ??= classFailure;
    }
    const previous = outcomes.get(testClass);
    const repositoryTargets = target && policy.repository_target_results ? [...(previous?.repository_targets ?? []), {
      target,
      outcome: status === 0 ? 'passed' : status === 1 ? 'failed' : 'indeterminate',
      ...(classFailure ? { preparation_failure: classFailure } : {}),
      ...(repositoryFailure ? { failure: repositoryFailure.reason } : {}),
    }] : null;
    let outcome = status !== 0 && status !== 1 || previous?.outcome === 'indeterminate' ? 'indeterminate'
      : status === 1 || previous?.outcome === 'failed' ? 'failed' : 'passed';
    let reason = classFailure ?? previous?.preparation_failure;
    assertions = [...(previous?.assertions ?? []), ...assertions];
    if (assertions.length > 32) {
      outcome = 'indeterminate';
      reason = 'check_output_limit_exceeded';
      preparationFailure ??= reason;
    }
    repositoryFailure = previous?.repository_failure ?? repositoryFailure;
    outcomes.set(testClass, { class: testClass, outcome, ...(reason ? { preparation_failure: reason } : {}),
      ...(repositoryFailure && outcome === 'failed' ? { repository_failure: repositoryFailure } : {}),
      ...(repositoryTargets ? { repository_targets: repositoryTargets } : {}),
      ...(outcome === 'failed' && assertions.length ? { assertions } : {}) });
  }
  return { classes: [...outcomes.keys()].sort().map((testClass) => outcomes.get(testClass)),
    preparationFailure };
}

try {
  const [mode, declaration, protectedRoot, source, output, octaRunner = '/opt/octacity/octa/octa-runner'] = process.argv.slice(2);
  const pack = JSON.parse(declaration);
  const input = (name, limit = 1024 * 1024) => read(join(protectedRoot, name), limit);
  const write = (name, bytes) => writeFileSync(join(output, name), bytes, { flag: 'wx' });

  const installedProgram = mode === 'author' || mode === 'reproduction';
  if (installedProgram && (sha256(input('work-task')) !== pack.task || sha256(input('work-acceptance')) !== pack.acceptance))
      throw new Error('test pack does not match the retained task and acceptance');
  const installed = installedProgram ? checkedProgram(Buffer.from(pack.program, 'base64'), pack.digest) : null;
  if (mode === 'author') {
    write('checks.sh', installed);
    write('author-transcript.txt', 'Matched the installed pack to the exact admitted task and acceptance.\n');
  } else {
    if (mode !== 'baseline' && mode !== 'candidate' && mode !== 'reproduction') throw new Error();
    const frozen = JSON.parse(input('command-input.json'));
    const validation = mode === 'candidate' ? JSON.parse(input('validation-input.json')) : null;
    const schema = frozen.input?.payload?.schema;
    const projectPlan = validation
      ? schema?.identity === 'factory.base.protected_validation_input' && schema.version === 'v4'
      : mode === 'baseline' && schema?.identity === 'factory.ticket-delivery.project-baseline' && schema.version === 'v1';
    if (!projectPlan && pack.project_checks !== undefined) throw new Error();
    const { repository_checks: repositoryChecks = projectPlan && !validation ? pack.project_checks : [],
      ...validationReport } = validation ?? {};
    const installedTargetResults = pack.repository_target_results === true;
    const targetResultsRequired = schema?.identity === 'factory.base.protected_validation_input'
      ? schema.version === 'v3' : installedTargetResults;
    const planMismatch = projectPlan
      ? pack.isolate_checks !== true || !Array.isArray(repositoryChecks) || !repositoryChecks.length ||
        repositoryChecks.length > 8 || !repositoryChecks.every(projectCheck) ||
        new Set(repositoryChecks.map((check) => check.class)).size !== repositoryChecks.length ||
        !isDeepStrictEqual(repositoryChecks, pack.project_checks)
      : !isDeepStrictEqual(repositoryChecks, pack.repository_checks ?? []) ||
      (repositoryChecks.length > 0 && (pack.isolate_checks !== true ||
        installedTargetResults !== targetResultsRequired)) ||
      !repositoryChecks.every(supportedRepositoryCheck);
    if (planMismatch && (!validation || !repositoryChecks.length))
      throw new Error('Delivery candidate repository checks do not match the installed verifier');
    // On a configuration mismatch only the frozen invocation identifies the
    // expected protected classes. The incompatible command's entrypoints are unused.
    const inventory = installed || planMismatch ? null : JSON.parse(input('test-inventory.json'));
    const checks = planMismatch ? [] : installed
      ? [{ testClass: pack.class, program: installed }]
      : retainedPrograms(input, inventory.files, pack.entrypoints);
    const classes = planMismatch ? validation.classes : [...new Set(checks.map(({ testClass }) => testClass))].sort();
    // The validation descriptor binds the candidate and all test bytes. The
    // command descriptor binds the Flow invocation recorded in the facts.
    if (validation && (!Array.isArray(validation.classes) || validation.classes.length !== classes.length ||
        !classes.every((testClass, index) => testClass === validation.classes[index]) ||
        repositoryChecks.some((check) => classes.includes(check.class)))) throw new Error();
    if (!validation && repositoryChecks.some((check) => classes.includes(check.class))) throw new Error();
    const supplements = inventory?.supplement ? supplementPrograms(inventory.supplement, classes[0]) : [];
    let remaining = pack.timeout ?? 60000;
    if (pack.use_flow_deadline) {
      const authorized = frozen.permissions.resources.elapsed_millis;
      const flowDeadline = frozen.node.deadline;
      const buildDeadline = Number(process.env.OCTACITY_BUILD_DEADLINE_UNIX_MS || flowDeadline);
      if (![authorized, flowDeadline, buildDeadline].every(Number.isSafeInteger)) throw new Error();
      // The Agent's deadline already includes time spent preparing the Build.
      // Keep part of the earliest window available for reporting and cleanup.
      const available = Math.min(authorized, Math.min(flowDeadline, buildDeadline) - Date.now());
      remaining = Math.min(remaining, Math.floor(available * 0.9));
    }
    const deadline = performance.now() + remaining;
    const indeterminate = (testClass) => ({ class: testClass, outcome: 'indeterminate' });
    const repositoryResults = planMismatch ? repositoryChecks.map(({ class: testClass, argv }) => ({
      ...indeterminate(testClass), preparation_failure: 'repository_check_plan_mismatch',
      ...(targetResultsRequired ? { repository_targets: argv.slice(3).map((target) => ({
        target, outcome: 'indeterminate', preparation_failure: 'repository_check_plan_mismatch',
      })) } : {}),
    })) : !projectPlan && repositoryChecks.length ? verifyGroups(
      [repositoryChecks.flatMap(({ class: testClass, argv }) => argv.slice(3).map((target) => ({ testClass, argv, target })))],
      source, deadline, null, output, octaRunner, { ...pack, ui_environment: null }, protectedRoot,
    )[0].classes : [];
    const projectCommands = projectPlan ? repositoryChecks.map(({ class: testClass, argv }) => ({
      testClass, argv, project: true,
    })) : [];
    const groups = mode === 'candidate'
      ? [[...checks, ...supplements, ...projectCommands]] : [checks, supplements, projectCommands];
    const [checked, supplemental, mandatory] = planMismatch ? [{ classes: classes.map(indeterminate) }]
      : verifyGroups(groups, source, deadline,
        installed ? null : join(protectedRoot, 'tests'), output, octaRunner, pack, protectedRoot);
    if (mode !== 'candidate') {
      // Only the Tester-authored assertion can demonstrate the expected failure.
      const testClasses = checked.classes;
      const supplementalClasses = supplemental.classes;
      const preparationFailure = checked.preparationFailure ?? supplemental.preparationFailure ?? mandatory.preparationFailure;
      const failed = testClasses.some(({ outcome }) => outcome === 'failed');
      const unavailable = [...testClasses, ...supplementalClasses, ...mandatory.classes]
        .some(({ outcome }) => outcome === 'indeterminate');
      const mandatoryFailure = mandatory.classes.some(({ outcome }) => outcome === 'failed');
      const status = preparationFailure === 'source_preparation_rejected' ? 'needs_input' : unavailable ? 'environment_unavailable'
        : mandatoryFailure || !failed && supplementalClasses.some(({ outcome }) => outcome === 'failed') ? 'needs_input' : 'completed';
      const conclusive = status === 'completed';
      // The completed observation is verified against the protected inventory.
      // A blocked Project baseline can reuse the same bounded rows for diagnostics.
      const reportedClasses = conclusive && mode === 'baseline' ? testClasses : mandatory.classes;
      write('baseline.json', JSON.stringify({
        input_digest: frozen.node.input_digest,
        subject: frozen.input.subject,
        command: frozen.profile.model_or_tool,
        environment: pack.environment,
        criterion: pack.criterion,
        status,
        ...(preparationFailure ? { preparation_failure: preparationFailure } : {}),
        finding: conclusive ? (failed ? 'matched' : 'not_matched') : 'indeterminate',
        ...(conclusive ? { observations: { failed } } : {}),
        ...(reportedClasses.length ? { test_classes: reportedClasses.map(({ class: testClass, outcome }) =>
          ({ class: testClass, outcome })) } : {}),
      }));
    } else {
      // Saved candidate gates validate the original report contract, including its reason enum.
      // The precise preparation code is still available in the command diagnostic.
      const compatibleReasons = new Map([
        ['octa_source_unavailable', 'toolchain_unavailable'],
        ['api_export_failed', 'generated_contract_mismatch'],
      ]);
      const combined = [...checked.classes, ...repositoryResults]
        .sort((left, right) => left.class < right.class ? -1 : Number(left.class > right.class));
      const classes = projectPlan || pack.precise_candidate_diagnostics ? combined : combined.map((result) => {
        const reason = compatibleReasons.get(result.preparation_failure);
        return reason ? { ...result, preparation_failure: reason } : result;
      });
      const report = JSON.stringify({ ...validationReport, classes });
      write('validation.json', report);
      write('validation-facts.json', JSON.stringify({
        accepted: true, input_digest: frozen.node.input_digest, report_digest: sha256(report),
        candidate_revision: validation.candidate.candidate_revision,
        candidate_digest: validation.candidate.changeset_digest, protected_inventory: validation.tests,
        covered_classes: validation.classes, fresh_until: frozen.node.deadline,
      }));
    }
  }
} catch (error) {
  const mismatch = ['test pack does not match the retained task and acceptance',
    'Delivery candidate repository checks do not match the installed verifier'].includes(error.message);
  process.stderr.write(mismatch ? `${error.message}\n` : 'Delivery check rejected its installed inputs or outputs\n');
  process.exitCode = 64;
}
