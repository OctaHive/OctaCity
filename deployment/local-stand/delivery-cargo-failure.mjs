import { existsSync, realpathSync } from 'node:fs';
import { isAbsolute, relative, resolve, sep } from 'node:path';
import { stripVTControlCharacters } from 'node:util';

const TOOLCHAIN_CAUSE = /(?:linker `[^\r\n]+` not found|could not execute process `rustc|can't find crate for `(?:std|core)`)/;
const TEXT_TOOLCHAIN_ERROR = new RegExp(`^error(?:\\[E0463\\])?: ${TOOLCHAIN_CAUSE.source}`, 'm');
const JSON_TOOLCHAIN_ERROR = new RegExp(`^${TOOLCHAIN_CAUSE.source}`);

function compilerReportedToolchainFailure(output) {
  for (const line of output.split('\n')) {
    if (!line.startsWith('{')) continue;
    let event;
    try { event = JSON.parse(line); }
    catch { continue; }
    if (event?.reason === 'compiler-message' && event.message?.level === 'error'
        && JSON_TOOLCHAIN_ERROR.test(event.message.message)) return true;
  }
  return false;
}

// Cargo uses 101 for both compiler errors and failures before compilation.
// Normalize bounded diagnostics locally, including when Cargo enables color explicitly.
export function cargoCheckFailure(output, source, { compilerOutput = '' } = {}) {
  const stderr = stripVTControlCharacters(output);
  if (TEXT_TOOLCHAIN_ERROR.test(stderr) || compilerReportedToolchainFailure(compilerOutput))
    return 'toolchain_unavailable';
  if (/^error: no (?:bin|example|test|bench) target named `[^`\r\n]+`(?: in [^\r\n]+)?\r?$/m.test(stderr))
    return 'tests_failed';
  if (/^error: (?:package ID specification `[^`\r\n]+` did not match any packages|package\(s\) `[^`\r\n]+` not found in workspace `[^`\r\n]+`)\r?$/m.test(stderr))
    return 'tests_failed';
  if (/^error: could not compile `[^`\r\n]+`[^\r\n]* due to \d+ previous errors?(?:; \d+ warnings? emitted)?\r?$/m.test(stderr))
    return 'tests_failed';
  const missingWorkspaceManifest = /^error: failed to load manifest for workspace member /m.test(stderr) &&
    /^[ \t]+No such file or directory \(os error 2\)\r?$/m.test(stderr)
    ? stderr.match(/^[ \t]+failed to read `([^`\r\n]+\/Cargo\.toml)`\r?$/m)?.[1] : undefined;
  const projectFile = stderr.match(/^[ \t]*--> (.+Cargo\.toml|Cargo\.toml):\d+:\d+\r?$/m)?.[1] ??
    stderr.match(/^error: failed to parse manifest at `([^`\r\n]+)`/m)?.[1] ??
    stderr.match(/^error: cannot (?:update|create) the lock file (.+\/Cargo\.lock) because --locked was passed/m)?.[1] ??
    stderr.match(/^error: failed to parse lock file at: (.+\/Cargo\.lock)\r?$/m)?.[1] ??
    stderr.match(/^location searched: (\/[^\r\n]+)\r?$/m)?.[1] ??
    missingWorkspaceManifest;
  if (projectFile) {
    const checkoutContains = (checkout) => {
      const path = relative(checkout, resolve(checkout, projectFile));
      return !isAbsolute(path) && path !== '..' && !path.startsWith(`..${sep}`);
    };
    if (checkoutContains(source)) return 'tests_failed';
    // Cargo may canonicalize the working directory. Isolated bind mounts
    // only visible in the child already match the lexical checkout above.
    if (existsSync(source) && checkoutContains(realpathSync(source))) return 'tests_failed';
  }
  if (/^error: (?:no matching package named |failed to (?:get |download |load source for dependency)|attempting to make an HTTP request)/m.test(stderr))
    return 'check_dependency_unavailable';
  return 'check_execution_failed';
}
