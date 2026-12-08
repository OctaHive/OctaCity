// Installed command for running protected checks against the exact selected source.
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { constants, cpSync, fstatSync, openSync, readSync, closeSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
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
mount --bind "$private" "$scratch" || exit 2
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
  "$@"
  case $? in
    0) exit 0 ;;
    1) exit 10 ;;
    *) exit 2 ;;
  esac
' check "$@"
`;

// Process text can contain protected tests or credentials. Inspect it only here;
// retain a closed reason, never the text, paths or stack trace.
function checkFailure(result, requireSignal = false) {
  if (!result || result.error?.code === 'ETIMEDOUT') return 'check_timed_out';
  if (result.error?.code === 'ENOBUFS') return 'check_output_limit_exceeded';
  if (result.error || result.signal || result.interrupted) return 'check_execution_failed';
  if (/\b(?:ERR_MODULE_NOT_FOUND|MODULE_NOT_FOUND|ERR_PACKAGE_PATH_NOT_EXPORTED)\b/.test(result.stderr))
    return 'check_dependency_unavailable';
  if (/browserType\.launch: Executable (?:doesn't|does not) exist/.test(result.stderr))
    return 'check_browser_unavailable';
  return requireSignal && result.status === 1 ? 'assertion_result_missing' : 'check_execution_failed';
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
const REPOSITORY_CONTROL_FD = 3;
// Keep a waiter as PID 1 and preserve whether the child exited or was signalled.
// A child exit code, including 11 or 127, cannot be mistaken for a waiter status.
const REPOSITORY_SIGNALLED = 11;
const WATCH_REPOSITORY_CHECK = `
import subprocess
import sys

try:
    status = subprocess.call(sys.argv[1:], pass_fds=(${REPOSITORY_CONTROL_FD},))
except FileNotFoundError:
    sys.exit(127)
sys.exit(${REPOSITORY_SIGNALLED} if status < 0 else int(status != 0))
`;
const RUN_UNITTEST = `
import os
import sys

os.set_inheritable(${REPOSITORY_CONTROL_FD}, False)
control = os.fdopen(${REPOSITORY_CONTROL_FD}, 'w', buffering=1)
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

function verifyGroups(groups, source, deadline, testsRoot, output, octaRunner, policy, protectedRoot) {
  const env = { PATH: '/usr/local/bin:/usr/bin:/bin', LANG: 'C', HOME: '/workspace/scratch',
    ...(policy.ui_environment ? { PLAYWRIGHT_BROWSERS_PATH: join(policy.ui_environment, 'browsers') } : {}) };
  const scratchRoot = policy.isolate_checks ? join(dirname(output), 'scratch') : output;
  const execute = (program, args, options, scratch, prepared, hidden, repository = false) => {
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
      result.status = result.status === 10 ? 1 : result.status === 0 ? 0 : null;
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
          policy.isolate_checks ? join(scratchRoot, 'source') : prepared],
        { cwd: policy.isolate_checks ? scratchRoot : source,
          encoding: 'utf8', timeout: remaining, maxBuffer: 4096, env }, preparation, null, protectedRoot) : null;
      if (result?.status !== 0) {
        const reasons = { ui_dependency_mismatch: 'dependency_mismatch',
          ui_schema_mismatch: 'generated_contract_mismatch', ui_workspace_exhausted: 'workspace_exhausted',
          ui_octa_source_unavailable: 'octa_source_unavailable', ui_api_export_failed: 'api_export_failed' };
        const reason = !result || result.error?.code === 'ETIMEDOUT' ? 'preparation_timed_out'
          : Object.hasOwn(reasons, result.stderr?.trim()) ? reasons[result.stderr.trim()] : 'toolchain_unavailable';
        process.stderr.write(`Verification environment preparation failed: ${reason}.\n`);
        return groups.map((checks) => ({
          preparationFailure: checks.length ? reason : null,
          classes: [...new Set(checks.map(({ testClass }) => testClass))].sort().map((testClass) =>
            ({ class: testClass, outcome: 'indeterminate', preparation_failure: reason })),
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
  for (const { testClass, program, script, octafile, task, files, argv, target } of checks) {
    const scratch = policy.isolate_checks || files || policy.ui_environment
      ? mkdtempSync(join(scratchRoot, '.verification-')) : null;
    const fixtureRoot = files ? (policy.isolate_checks ? scratchRoot : scratch) : null;
    let status = null;
    let classFailure = null;
    let repositoryFailure = null;
    let assertions = [];
    try {
      let checkedSource = source;
      if (prepared && !policy.isolate_checks) {
        // Standalone checks have no read-only bind mount. Keep their writable copies separate.
        checkedSource = join(scratch, 'source');
        cpSync(prepared, checkedSource, { recursive: true, verbatimSymlinks: true });
      }
      if (files) stageFiles(files, scratch);
      const remaining = Math.floor(deadline - performance.now());
      if (remaining > 0) {
        const options = { cwd: fixtureRoot ?? checkedSource, stdio: ['pipe', 'pipe', 'pipe'],
          encoding: 'utf8', maxBuffer: 64 * 1024, env, timeout: remaining };
        if (argv) {
          // Public repository code gets the captured source and its own scratch.
          // The supervisor hides the entire protected input mount.
          const result = execute(argv[0], ['-I', '-B', '-c', RUN_UNITTEST, target],
            { ...options, stdio: [...options.stdio, 'pipe'] }, scratch, prepared, protectedRoot, true);
          const control = result.output?.[REPOSITORY_CONTROL_FD] ?? '';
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
          }, scratch, prepared);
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
              }, workspace, prepared);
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
    const { repository_checks: repositoryChecks = [], ...validationReport } = validation ?? {};
    const schema = frozen.input?.payload?.schema;
    const installedTargetResults = pack.repository_target_results === true;
    const targetResultsRequired = schema?.identity === 'factory.base.protected_validation_input'
      ? schema.version === 'v3' : installedTargetResults;
    const planMismatch = !isDeepStrictEqual(repositoryChecks, pack.repository_checks ?? []) ||
      (repositoryChecks.length > 0 && (pack.isolate_checks !== true ||
        installedTargetResults !== targetResultsRequired)) ||
      !repositoryChecks.every(supportedRepositoryCheck);
    if (planMismatch && repositoryChecks.length === 0)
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
    })) : repositoryChecks.length ? verifyGroups(
      [repositoryChecks.flatMap(({ class: testClass, argv }) => argv.slice(3).map((target) => ({ testClass, argv, target })))],
      source, deadline, null, output, octaRunner, { ...pack, ui_environment: null }, protectedRoot,
    )[0].classes : [];
    const groups = mode === 'candidate' ? [[...checks, ...supplements]] : [checks, supplements];
    const [checked, supplemental] = planMismatch ? [{ classes: classes.map(indeterminate) }]
      : verifyGroups(groups, source, deadline,
        installed ? null : join(protectedRoot, 'tests'), output, octaRunner, pack, protectedRoot);
    if (mode !== 'candidate') {
      // Only the Tester-authored assertion can demonstrate the expected failure.
      const testClasses = checked.classes;
      const supplementalClasses = supplemental.classes;
      const preparationFailure = checked.preparationFailure ?? supplemental.preparationFailure;
      const failed = testClasses.some(({ outcome }) => outcome === 'failed');
      const unavailable = [...testClasses, ...supplementalClasses].some(({ outcome }) => outcome === 'indeterminate');
      const status = unavailable ? 'environment_unavailable'
        : !failed && supplementalClasses.some(({ outcome }) => outcome === 'failed') ? 'needs_input' : 'completed';
      const conclusive = status === 'completed';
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
        ...(conclusive && mode === 'baseline' ? { test_classes: testClasses.map(({ class: testClass, outcome }) =>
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
      const classes = pack.precise_candidate_diagnostics ? combined : combined.map((result) => {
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
