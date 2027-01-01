"""Compose Delivery capabilities for the existing personal Factory stand."""
from __future__ import annotations

import base64
import copy
from dataclasses import dataclass
from functools import cache
import hashlib
import json
from pathlib import Path
import re
import shlex
import stat
from subprocess import CalledProcessError
import sys
import uuid
from urllib.parse import urlencode, urlsplit

import local_stand_state as state
from factory_profile_catalog import MAX_FACTORY_PROFILE_BYTES, encode_runtime_catalog, load_runtime_catalog
from local_stand_build_inputs import BuildSnapshot
from local_stand_output_limits import has_internal_output_counts, with_internal_output_counts

import factory_triage_setup as triage
import factory_delivery_environment
import factory_execution_contracts as execution_contracts
import factory_stand_policy

REPOSITORY = Path(__file__).resolve().parents[1]
POLICY = REPOSITORY / "deployment/local-stand/factory-delivery.json"
MODEL_CREDENTIAL = "delivery-model"
CAPTURE_OUTPUT = "candidate_facts"
VERIFIER_COMMAND_PREFIX = "/usr/local/bin/node --input-type=module - "
VERIFIER_HEREDOC = "DELIVERY_COMMAND"
VERIFIER_PATHS = ("/octacity/protected", "/workspace/source", "/workspace/output")
VERIFIER_UI_ENVIRONMENT = "/opt/octacity/ui-verification"
PROJECT_OFFLINE_VERIFIER_SUFFIX = "-project-offline"
PROJECT_CHECK_VERIFIER_SUFFIX = "-project-checks"
TEST_INVENTORY_BYTE_RESERVE = 1024  # One file and its optional transcript reference.
TEST_SCRIPT_MAX_BYTES = 16384
# The assertion protocol changes the installed instructions. Keep the original
# Tester Runtime and its Profile pins usable by already published Flows.
TEST_AUTHOR_RUNTIME = "delivery-tester-assertions"
TEST_VERIFIER_RUNTIME = "delivery-tester-verification"
TESTER_PREPARE_MODE = "delivery-tester-prepare"
TESTER_ANALYZE_MODE = "delivery-tester-analyze"
PUBLIC_CHECK_ROLES = frozenset(("delivery-coder", "delivery-reviewer", TEST_AUTHOR_RUNTIME, TESTER_PREPARE_MODE))
BUILD_OUTPUT_FIELDS = ("artifact_count", "artifact_bytes", "report_count", "report_bytes")
CODER_INSTRUCTIONS = (
    "Implement the reviewed task within the approved paths under /workspace/source. "
    "Agent captures approved source edits after your execution and creates the change-set bundle, "
    "manifest and candidate facts. Return the required structured result after changes and checks. "
    "Do not fabricate revisions or create the capture artifacts. A source tree without .git is expected. "
    "On rework, use public_feedback, validation_feedback, remediation and the original acceptance document. "
    "Each acceptance_line identifies a 1-based public acceptance line; comparison evaluates actual "
    "against expected (equal, greater or less_or_equal), with 1/0 for Boolean checks. "
    "Do not request or reconstruct private test source. "
    "Before editing, choose observable acceptance checks and identify existing contracts affected by the change. "
    "For a defect, reproduce the reported failure with a public regression when feasible. Distinguish the regression "
    "from compatibility checks expected to pass on both revisions. For a feature, cover the main and relevant error paths. "
    "On every attempt, including rework, inspect the project manifests and instructions, run existing tests "
    "for the affected behavior, relevant regression tests, and applicable builds, type checks and lint. Fix failures and "
    "rerun the affected checks before finishing; checking only the new test is insufficient. "
    "For OctaCity Rust, architecture or offline UI checks, prepare a copy with "
    "node /opt/octacity/ui-verification/prepare.mjs prepare-coder /opt/octacity/ui-verification "
    "/workspace/source /workspace/scratch/coder. Add --ui for checks that need the installed UI tools. "
    "Run Rust and architecture checks in /workspace/scratch/coder/source with the sibling Octa from Cargo.lock. "
    "Prepare a fresh workspace for each revision and if its Octa pin changes. "
    "Wait for preparation to succeed before editing or running any checks. "
    "Poll a running preparation until its final exit. Report a failed preparation as unavailable with its diagnostic. "
    "Edit and check the prepared copy using its installed node_modules/.bin executables or direct Node entry points; "
    "do not bootstrap Corepack. "
    "Copy only approved source edits back to /workspace/source, preserving the exact files that were checked; "
    "never copy dependencies, generated API files or tool caches. Never install packages or fetch browsers "
    "for that installed offline toolchain. Run the available public unit/script checks and leave browser/server assertions "
    "to independent validation. Exclude those deferred checks from public_checks and never claim they passed. "
    "Select the project's checks for the affected behavior before running them. Use explicit test modules "
    "when whole-suite discovery includes unrelated tests that require the host, Git metadata or live services. "
    "Keep exploratory and host-only runs out of public_checks; leave required host checks to their supported environment. "
    "Run public checks sequentially and inspect each exit status. "
    "Report one final result per required check of the final candidate in public_checks, "
    "with its command and actual exit_code. Rerun the same check to establish its final outcome after a fix. "
    "Keep baseline results, expected TDD Red failures and superseded attempts in the execution log. "
    "Use -1 only when a required Coder check could not run. An empty or missing array blocks review. "
    "When the requested schema supports diagnostic, "
    "include a concise diagnostic for every failed or unavailable check: the observed error, public test/file "
    "and remediation when known. Redact secrets, environment values and private paths; never copy source "
    "excerpts, raw logs, stack traces or protected test code. Do not report passed when a required check "
    "failed, was skipped or could not run. Compare suspected pre-existing failures against the original base "
    "with the same command and environment. In schemas with blocker_reason, report blocker_reason: baseline_failure "
    "with the actual exit code and public cause only if the same failure is reproduced there. "
    "Use environment_failure for confirmed environment problems."
)
REVIEWER_INSTRUCTIONS = (
    "Review the selected read-only candidate snapshot under /workspace/source against the accepted task. "
    "The frozen input pins its revision and digest. The source can omit .git metadata. "
    "Read the verified candidate change summary and its complete flag. The raw bundle and manifest are private. "
    "Review the regression at its public boundary and check that existing callers and saved data still work. "
    "Treat missing regression coverage for a material acceptance or compatibility case as a finding. "
    "If required, copy the exact input_digest from /octacity/protected/task-envelope.json. "
    "Run applicable public regression checks and inspect the behavior independently using the installed shell, Node or Python 3. "
    "Use the project's own checks. Do not assume ripgrep is installed. "
    + factory_stand_policy.DELIVERY_REVIEW_FINAL_CHECKS + " "
    "Report only observed checks. The field findings contains actionable defects only and can be empty. "
    "A final code, assertion, type or lint failure counts even if it predates the candidate. "
    "Omit preparation_failure for code defects. Missing tools, incompatible contracts, process exhaustion "
    "and timeouts are environment failures. Use the matching closed reason from the requested schema. "
    "For subprocess EPERM or EACCES use check_process_denied, or check_execution_failed with the safe OS error "
    "if the frozen schema predates that reason. "
    "Run public checks sequentially within the assigned CPU and process limits. Use supported worker controls. "
    "For each final failed or unavailable check, give its command, actual exit_code (-1 if unavailable) "
    "and a short public diagnostic even when findings is empty. Exclude credentials, environment values, "
    "private paths, source excerpts, raw logs, stack traces and protected test code. "
    "For the installed offline UI toolchain, first prepare a disposable candidate copy with "
    "node /opt/octacity/ui-verification/prepare.mjs prepare /opt/octacity/ui-verification "
    "/workspace/source /workspace/scratch/ui-review. Use that copy's installed node_modules and generated API files. "
    "Use node_modules/.bin or direct Node entry points without Corepack or package-manager bootstrap. "
    "Never install packages or fetch browsers. If Node test concurrency exceeds the assigned process "
    "ceiling, use its --test-concurrency=1 option. Use offline "
    "public checks here and leave browser/server assertions to independent validation. "
    "Do not modify the candidate or replace the independent protected validation."
)
TEST_VERIFIER_INSTRUCTIONS = (
    "Factory starts the mandatory verification Build before this step. Read its retained result "
    "using the installed verify_candidate tool with action status. Summarize the runner verdict; "
    "a missing, failed or indeterminate check is not a pass. Your response cannot replace that verdict. "
    "The server selects the retained checks and reviewed candidate; do not replace either."
)
# CodexProfile.instructions uses the bounded FactoryText wire contract.
# Keep this execution guidance concise; role-owned documents have a different limit.
TEST_AUTHOR_INSTRUCTIONS = (
    "Author a POSIX shell check; argument 1 is the candidate source directory. Inspect the project's "
    "dependency manifests, build configuration and existing test commands before choosing tools, layout "
    "or module format. Derive assertions from accepted behavior at public boundaries. "
    "Cover relevant negative cases and preserve existing behavior required by the task, including old inputs when applicable. "
    "For Node, respect CommonJS/ESM: temporary files outside the package need explicit "
    ".cjs/.cts or .mjs/.mts extensions. ESM uses imports; declare require with createRequire(import.meta.url) "
    "from node:module when needed. "
    "Support OCTACITY_TEST_PHASE=preflight: collect/load/compile tests without product assertions. "
    "Successful loading prints octacity:preflight:ready as the exact final stdout line and exits 0; "
    "setup/loading errors exit 2. Run and correct the complete preflight against prepared source before "
    "submitting bytes. Each phase has a fresh temporary workspace: recreate files and dependency links. "
    "OCTACITY_TEST_PHASE=verify runs assertions in the independent verifier. Exit 0 for a verified pass. "
    "Completed failing assertions emit octacity:assertion:failed as the exact final stdout line and exit 1. "
    "Harness/environment failures exit 2. Never compare a complete formatted error to a bare marker. "
    "Prefer structured results. For Node reporters using your own acceptance:<line> markers at assertion "
    "sites, use this adapter only for completed failed-test errors, never global runner errors. Reference JS: `"
    "function acceptanceLine(error) { "
    "if (typeof error?.message !== 'string') return null; "
    "const first = error.message.replace(/\\x1b\\[[0-9;]*m/g, '').split(/\\r?\\n/, 1)[0]; "
    "const match = /^(?:Error: )?acceptance:([1-9][0-9]{0,4})$/.exec(first); "
    "return match && Number(match[1]) <= 65535 ? Number(match[1]) : null; "
    "}`. "
    "Null means unknown error, not an assertion failure. Global errors, timeouts, missing results and "
    "mixed assertion/setup failures remain exit 2. During preflight self-check the adapter with synthetic "
    "pass/assertion/setup results using actual framework error representations, without product assertions "
    "or a server. Keep raw diagnostics private. "
    "Before the failure marker, emit at most 32 failed observations per class: stdout prefix "
    "octacity:assertion: followed by JSON containing only acceptance_line (1-based original public "
    "acceptance line), comparison (equal, greater, less_or_equal), expected and actual (signed safe integers). "
    "For fractional measurements use Boolean 1/0 from the original predicate: equal, expected 1, "
    "actual Number(originalPredicate). Alternatively apply the same positive scale to both operands "
    "only if it preserves the original comparison and both results are safe integers. Never round "
    "operands independently; use Boolean when safe scaling is impossible. Example: "
    "{\"acceptance_line\":2,\"comparison\":\"equal\",\"expected\":1,\"actual\":0}. "
    "Never include messages, expressions, source, paths, stacks or secrets in feedback. "
    "Selected UI verification commands supply locked node_modules, generated API files and Chromium "
    "in an offline UI workspace, not the original checkout. For author preflight run "
    "node /opt/octacity/ui-verification/prepare.mjs prepare /opt/octacity/ui-verification "
    "/workspace/source /workspace/scratch/ui-preflight; use "
    "PLAYWRIGHT_BROWSERS_PATH=/opt/octacity/ui-verification/browsers. Never install packages or fetch browsers. "
    "Source/dependencies are read-only; write tests/reports/caches under /workspace/scratch. "
    "For Vite use createServer with configLoader: runner and a scratch cacheDir (or configFile: false "
    "with self-contained configuration); default bundling and node_modules/.vite require writes. "
    "Choose Playwright child process cwd from project/fixture configuration, with testDir/outputs in scratch. "
    "Test discovery and fixture-loading errors are environment failures: exit 2, never product failures."
)
RUNTIME_INSTRUCTIONS = {
    "delivery-coder": CODER_INSTRUCTIONS,
    "delivery-reviewer": REVIEWER_INSTRUCTIONS,
    TEST_VERIFIER_RUNTIME: TEST_VERIFIER_INSTRUCTIONS,
    TEST_AUTHOR_RUNTIME: TEST_AUTHOR_INSTRUCTIONS,
}
# Microsandbox allocates whole vCPUs to each isolated VM.
READER_CPU_MILLIS = 1000
SCOPED_TESTER_CPU_MILLIS = 2 * READER_CPU_MILLIS
# Coder diagnostics can precede any source edit; acceptance still requires the Flow gates.
CODER_CAPTURE_ALLOW_EMPTY = True
CODER_COMMIT_STYLE = "conventional_v2"


def _runtime_instructions_current(catalog: dict, runtime: dict, alias: str) -> bool:
    """Installation and restart compare the same instructions on the exact compiler binding."""
    instructions = RUNTIME_INSTRUCTIONS.get(alias)
    ceiling = runtime["ceiling"]
    return instructions is None or any(
        row["toolchain"] == ceiling["toolchain"]
        and row["build_configuration"] == ceiling["build_configuration"]
        and row.get("instructions") == instructions for row in catalog["codex"])


def _coder_capture_current(catalog: dict, runtime: dict, policy: dict) -> bool:
    """Check bounded review artifacts and diagnostic capture without mutating retained compilers."""
    ceiling = runtime["ceiling"]
    outputs = ceiling.get("permissions", {}).get("outputs", {})
    return ("change-set.patch" in outputs.get("kinds", []) and has_internal_output_counts(outputs, prefix="max_")
        and any(row["toolchain"] == ceiling["toolchain"]
                and row["build_configuration"] == ceiling["build_configuration"]
                and row.get("capture", {}).get("instruction", {}).get("patch_max_bytes") == policy["candidate_patch_max_bytes"]
                and row.get("capture", {}).get("instruction", {}).get("commit_style") == CODER_COMMIT_STYLE
                and row.get("capture", {}).get("instruction", {}).get("policy", {}).get("allow_empty") is CODER_CAPTURE_ALLOW_EMPTY
                for row in catalog["codex"]))


def install_controller(root: Path, agent_policy: dict, *, read=None) -> None:
    """Pin the packaged guest controller independently of model-selected tools."""
    if read is None:
        import subprocess
        from local_stand_launcher import SERVER_IMAGE
        def read(name):
            return subprocess.run(["docker", "run", "--rm", "--network", "none", "--read-only",
                "--entrypoint", "/bin/cat", SERVER_IMAGE, "/usr/local/lib/octacity/factory-tools/" + name],
                check=True, capture_output=True, timeout=30).stdout
    programs = {name: read(name) for name in ("octacity-protected-reader", "octacity-codex-reader")}
    if any(not contents or len(contents) > 64 * 1024**2 for contents in programs.values()):
        raise ValueError("packaged Factory controller is outside its byte bounds")
    digests = {name: hashlib.sha256(contents).hexdigest() for name, contents in programs.items()}
    identity = hashlib.sha256(_json(digests)).hexdigest()
    directory = root / "delivery-tools" / identity
    with state.private_umask():
        state.ensure_private_directory(root / "delivery-tools")
        state.ensure_private_directory(directory)
    for name, contents in programs.items():
        path = directory / name
        if state.publish_exclusive_private_file(path, contents):
            path.chmod(0o500)
        elif state.read_regular_file(path, "retained Factory controller", max_bytes=64 * 1024**2,
                                     modes=frozenset({0o500})) != contents:
            raise ValueError("retained Factory controller differs from its original bytes")
    agent_policy["protected_reader"] = {
        "release_root": str(directory), "entrypoint": "octacity-protected-reader", "platform": "linux-aarch64",
        "tool": {"identity": "factory-scoped-validation", "version": "v1", "sha256": triage._reference("factory-scoped-validation")["digest"]},
        "executable": {"identity": "octacity-protected-reader", "version": identity[:16], "sha256": digests["octacity-protected-reader"]},
        "bridge": {"entrypoint": "octacity-codex-reader", "sha256": digests["octacity-codex-reader"],
                   "hook_tool_name": "mcp__factory__read_file"},
        "resources": {"cpu_millis": READER_CPU_MILLIS, "memory_bytes": 64 * 1024**2, "disk_bytes": 16 * 1024**2,
                      "process_count": 8, "elapsed_millis": 300000},
        "outputs": {"kinds": [], "max_artifact_count": 0, "max_artifact_bytes": 0, "max_report_count": 0, "max_report_bytes": 0},
    }


def _json(value) -> bytes:
    return json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode()


def _digest(domain: str, value) -> str:
    digest = hashlib.sha256()
    for field in (domain.encode(), _json(value)):
        digest.update(len(field).to_bytes(8, "big"))
        digest.update(field)
    return digest.hexdigest()


def resolve_delivery_schemas() -> dict:
    """Read the exact installation contracts from the Server built for this revision."""
    schemas = execution_contracts.packaged_server_json("factory-delivery-schemas", b"")
    if not isinstance(schemas, dict):
        raise ValueError("The packaged Server returned invalid Delivery schemas")
    return schemas


@dataclass(frozen=True)
class RepositoryVerification:
    checks: list[dict]
    report: dict
    target_results: bool
    identity: str


def resolve_repository_verification(plan: dict, *, flow_schemas: dict | None = None,
                                    snapshot: BuildSnapshot | None = None) -> RepositoryVerification:
    """Pair the committed checks with their canonical schema from the packaged Server."""
    flow_schemas = resolve_delivery_schemas() if flow_schemas is None else flow_schemas
    report = flow_schemas["repository_check_report"]
    revisions = plan["schema_revisions"]
    reference = report.get("reference", {}) if isinstance(report, dict) else {}
    if (reference.get("identity") != "factory.base.protected_validation_report"
            or reference.get("version") != revisions["protected_validation_report"]["version"]
            or not isinstance(report.get("shape"), dict)):
        raise ValueError("The packaged Delivery report schema does not match the committed verifier plan")
    checks = plan["node_input_constants"]["protected_validation"]["repository_checks"]
    example = factory_stand_policy.load_delivery_example(snapshot)
    version = example["octacity_presets"][0]
    identity = factory_stand_policy.delivery_command_identity(example["candidate_commands"][version], True)
    return RepositoryVerification(checks, report, revisions["protected_validation_input"]["version"] == "v3", identity)


def _add(entries: list, key, value: dict) -> None:
    matches = [entry for entry in entries if key(entry) == key(value)]
    if not matches:
        entries.append(value)
    elif matches != [value]:
        raise ValueError("Delivery conflicts with an existing installed capability")


# Evidence can contain the previous and staged catalogs plus a recovered seed.
MAX_RUNTIME_CATALOG_EVIDENCE_BYTES = 3 * MAX_FACTORY_PROFILE_BYTES
_RUNTIME_CATALOG_ARCHIVE_NAME = re.compile(r"factory-runtime-catalog-[0-9a-f]{64}\.json")
_ARCHIVE_RECORD_DIGEST = re.compile(r"[0-9a-f]{64}")
_ARCHIVED_CONTRACT_COLLECTIONS = ("execution_contracts", "retained_execution_contracts")
_ARCHIVED_RECORD_COLLECTIONS = ("codex", *_ARCHIVED_CONTRACT_COLLECTIONS)


def archive_runtime_catalog(root: Path, catalog: dict) -> None:
    """Keep the original installation input within the recovery reader's bound."""
    contents = state.json_document(catalog)
    digest = hashlib.sha256(contents).hexdigest()
    destination = root / "evidence" / f"factory-runtime-catalog-{digest}.json"
    if (len(contents) <= MAX_RUNTIME_CATALOG_EVIDENCE_BYTES
            and not (destination.exists() or destination.is_symlink())):
        for path in _runtime_catalog_evidence_paths(root):
            if not _RUNTIME_CATALOG_ARCHIVE_NAME.fullmatch(path.name):
                continue
            try:
                metadata = path.lstat()
                if (stat.S_ISREG(metadata.st_mode) and metadata.st_size == len(contents)
                        and _read_runtime_catalog_evidence(path) == contents):
                    return
            except (FileNotFoundError, state.StateError):
                # Only a verified, byte-identical archive can replace this write.
                continue
    state.publish_immutable_file(destination, contents, description="retained Factory runtime catalog",
                                max_bytes=MAX_RUNTIME_CATALOG_EVIDENCE_BYTES)


def _runtime_catalog_evidence_paths(root: Path):
    evidence = root / "evidence"
    if not (evidence.exists() or evidence.is_symlink()):
        return
    state.validate_private_directory(evidence)
    yield from sorted(evidence.glob("factory-runtime-catalog-*.json"))


def _read_runtime_catalog_evidence(path: Path) -> bytes:
    return state.read_regular_file(path, "retained Factory runtime catalog",
        max_bytes=MAX_RUNTIME_CATALOG_EVIDENCE_BYTES, modes=frozenset({0o600}))


def validate_archive_records(snapshots: list[bytes]) -> list[dict[str, list[str]] | str]:
    """Read typed record digests or invalid collection names from the packaged Server."""
    verdicts = execution_contracts.packaged_server_json("factory-archive-records", b"\n".join(snapshots))
    if not isinstance(verdicts, list) or len(verdicts) != len(snapshots):
        raise ValueError("packaged server returned an invalid archive validation response")
    return verdicts


def _validated_runtime_catalogs(batch):
    if not batch:
        return
    verdicts = validate_archive_records([records for _, _, records in batch])
    for (path, snapshot, _), verdict in zip(batch, verdicts, strict=True):
        if verdict in ("archive", *_ARCHIVED_RECORD_COLLECTIONS):
            print(f"Skipping retained Factory runtime catalog {path.name!r}: invalid {verdict} records", file=sys.stderr)
            continue
        if (not isinstance(verdict, dict) or set(verdict) != set(_ARCHIVED_RECORD_COLLECTIONS)
                or any(not isinstance(snapshot.get(field, []), list) or not isinstance(digests, list)
                       or len(digests) != len(snapshot.get(field, []))
                       or any(not isinstance(digest, str) or not _ARCHIVE_RECORD_DIGEST.fullmatch(digest)
                              for digest in digests) for field, digests in verdict.items())):
            raise ValueError("packaged server returned an invalid archive validation response")
        yield snapshot, verdict


def _runtime_catalog_evidence(root: Path):
    batch = []
    size = 0
    for path in _runtime_catalog_evidence_paths(root):
        try:
            if not _RUNTIME_CATALOG_ARCHIVE_NAME.fullmatch(path.name):
                raise ValueError("invalid archive name")
            if not stat.S_ISREG(path.lstat().st_mode):
                raise ValueError("archive must be a regular file")
            contents = _read_runtime_catalog_evidence(path)
            snapshot = state.load_json_object(contents, "retained Factory runtime catalog")
            records = _json({name: snapshot[name] for name in _ARCHIVED_RECORD_COLLECTIONS if name in snapshot})
            archive_size = max(len(contents), len(records))
            if archive_size > MAX_RUNTIME_CATALOG_EVIDENCE_BYTES:
                raise ValueError("archive records exceed the byte limit")
        except (OSError, ValueError, RecursionError, state.StateError) as error:
            print(f"Skipping retained Factory runtime catalog {path.name!r}: {error}", file=sys.stderr)
            continue
        if batch and size + archive_size + 1 > MAX_RUNTIME_CATALOG_EVIDENCE_BYTES:
            yield from _validated_runtime_catalogs(batch)
            batch.clear()
            size = 0
        size += archive_size + bool(batch)
        batch.append((path, snapshot, records))
    yield from _validated_runtime_catalogs(batch)


def recover_retained_command_contracts(catalog: dict, project: dict, root: Path) -> bool:
    """Restore unavailable logical history from exact, unambiguous archived declarations."""
    markers = catalog.get("retained_execution_implementations", [])
    if not markers:
        return False
    commands = execution_contracts.CommandSelections(
        profile
        for profile in execution_contracts.command_compilers(catalog)
        if profile["build_configuration"]["project_id"] == project["project_id"]
    )
    legacy_markers = []
    selections = []
    # Keep every representation for cleanup. Only the first occurrence anchors history.
    for marker in markers:
        if commands.installed(marker):
            legacy_markers.append(marker)
            if not any(commands.matches(marker, selected) for selected in selections):
                selections.append(marker)
    if not selections:
        return False
    history = catalog.get("retained_execution_contracts", [])
    entries = [(selected, next((row for row in history if commands.matches(row, selected)), None), {})
               for selected in selections]
    missing = {}
    for selected, installed, candidates in entries:
        if installed is None:
            key = execution_contracts.toolchain_key(selected)
            missing.setdefault(key, []).append((selected, candidates))
    if missing:
        for snapshot, digests in _runtime_catalog_evidence(root):
            try:
                archived_commands = execution_contracts.CommandSelections(execution_contracts.command_compilers(snapshot))
            except (KeyError, TypeError):
                archived_commands = None
            for field in _ARCHIVED_CONTRACT_COLLECTIONS:
                for row, digest in zip(snapshot.get(field, []), digests[field], strict=True):
                    pending = missing.get(execution_contracts.toolchain_key(row))
                    if not pending:
                        continue
                    if row.get("task_digest") is None:
                        # The omitted digest was relative to this snapshot, not today's commands.
                        try:
                            qualified = archived_commands.qualified(row) if archived_commands is not None else None
                        except CalledProcessError as error:
                            if error.returncode != 1:
                                raise
                            # A compiler rejected by the offline validator cannot establish identity.
                            qualified = None
                        if qualified is None:
                            continue
                        row = {**row, **qualified}
                    for selected, matches in pending:
                        if commands.matches(row, selected):
                            matches.setdefault(digest, row)
    resolved = []
    for _, installed, candidates in entries:
        if installed is not None:
            resolved.append(installed)
        elif len(candidates) == 1:
            resolved.append(next(iter(candidates.values())))
    complete = len(resolved) == len(selections)
    changed = any(row not in history for row in resolved)
    if changed:
        # Native-only retirements predate full declarations written by the new
        # installer. Entries already restored from markers anchor the old order.
        index = 0
        for row in resolved:
            if row in history:
                index = history.index(row)
            else:
                history.insert(index, row)
            index += 1
        catalog["retained_execution_contracts"] = history
    # Keep the original marker order as evidence across partial recoveries.
    if complete:
        markers[:] = [marker for marker in markers if marker not in legacy_markers]
    return changed or complete


def _is_bootstrap_compiler(row: dict, ceiling: dict) -> bool:
    return (row["toolchain"] == ceiling["toolchain"]
            and row["build_configuration"] == ceiling["build_configuration"]
            and row["credential_purpose"] == "evaluator")


def with_bootstrap_compiler(catalog: dict, project: dict, root: Path) -> dict:
    """Recover the exact installed template from the seed or retained upgrades.

    Source-free guest updates can replace its Build Configuration from the seed.
    Recovery supplies a template only; current_runtime_catalog still controls
    whether the compiler can execute with the installed native plugins.
    """
    ceiling = project["role_profiles"]["triage-runtime"]["ceiling"]
    if any(_is_bootstrap_compiler(row, ceiling) for row in catalog["codex"]):
        return catalog
    seed = state.load_json_object(state.read_regular_file(root / "triage/factory-profiles.json",
        "Factory bootstrap compiler", max_bytes=MAX_FACTORY_PROFILE_BYTES,
        modes=frozenset({0o600})), "Factory bootstrap compiler")
    candidates = [row for row in seed["codex"] if _is_bootstrap_compiler(row, ceiling)]
    if not candidates:
        archived = {}
        for snapshot, digests in _runtime_catalog_evidence(root):
            for row, digest in zip(snapshot.get("codex", []), digests["codex"], strict=True):
                if _is_bootstrap_compiler(row, ceiling):
                    archived.setdefault(digest, row)
        candidates = list(archived.values())
    if len(candidates) != 1:
        raise ValueError("the retained bootstrap compiler does not match the installed declaration")
    catalog = copy.deepcopy(catalog)
    catalog["codex"].extend(candidates)
    return catalog


def resolve_observation_schemas(contracts: list[dict], *, command: list[str] | None = None) -> list[dict]:
    """Ask the packaged Rust schema owner once; no running server or credentials are needed."""
    if not contracts:
        return []
    references = execution_contracts.packaged_server_json("factory-observation-schemas", _json(contracts), command)
    if not isinstance(references, list) or len(references) != len(contracts):
        raise ValueError("packaged server returned an invalid observation schema response")
    return references


def _observation_compatible_catalog(catalog: dict) -> dict:
    """Retire incompatible observation compilers; never rewrite their pinned schemas."""
    profiles = [*catalog.get("commands", []),
                *(profile for kind in ("protected_validation", "promotions")
                  for row in catalog.get(kind, []) for profile in row["profiles"])]
    observed = [profile for profile in profiles if profile.get("observation_contract") is not None]
    references = resolve_observation_schemas([profile["observation_contract"] for profile in observed])
    expected = {id(profile): reference for profile, reference in zip(observed, references, strict=True)}
    def compatible(profile):
        contract = profile.get("observation_contract")
        if contract is None:
            return True
        outputs = [item for item in profile["outputs"] if item["output_kind"] == "report"
                   and item["schema"]["identity"] == "factory.command-observation"]
        # Unrecognized/malformed declarations still reach the strict server validator.
        return not outputs or any(item["schema"] == expected[id(profile)] for item in outputs)
    active = dict(catalog)
    if "commands" in active:
        active["commands"] = [row for row in catalog["commands"] if compatible(row)]
    for kind in ("protected_validation", "promotions"):
        if kind in active:
            active[kind] = [row for row in catalog[kind] if all(compatible(profile) for profile in row["profiles"])]
    return copy.deepcopy(active)


def _profiles_use_installed_plugins(profiles: list[dict], plugins: list[dict]) -> bool:
    return all(plugin in plugins for profile in profiles for plugin in profile["project_permissions"]["plugins"])


def current_runtime_catalog(catalog: dict, plugins: list[dict]) -> dict:
    """Activate only compilers qualified for this native plugin inventory.

    Published Role/Profile and Flow definitions stay in Server storage. Their
    installed choices remain visible for inspection, but a historical compiler
    cannot acquire a current native binding by changing its pinned dependency.
    The caller retains the full installation input before this projection.
    """
    active = _observation_compatible_catalog(catalog)
    for project in active.get("projects", []):
        runtimes = project.get("role_profiles", {})
        models = {_json(model) for runtime in runtimes.values()
                  if (model := runtime.get("ceiling", {}).get("toolchain", {}).get("model"))
                  and model.get("version", "").startswith("delivery-tester-shared-")}
        seen, retained = set(), []
        for row in project["references"]:
            # Prepare/analyze share one model. Their historical executable
            # aliases bind role_profiles and must remain separate choices.
            generated = (set(row) == {"kind", "alias", "reference"}
                and row["kind"] == "node_capability" and row["alias"] not in runtimes
                and re.fullmatch(r"delivery-tester-(prepare|analyze)-[0-9a-f]{12}", row["alias"])
                and _json(row["reference"]) in models)
            if generated:
                identity = _json(row["reference"])
                if identity in seen:
                    continue
                seen.add(identity)
            retained.append(row)
        project["references"] = retained
    active["codex"] = [row for row in active.get("codex", []) if row["toolchain"]["plugin"] in plugins]
    for kind in ("protected_validation", "promotions"):
        if kind in active:
            active[kind] = [row for row in active[kind]
                if _profiles_use_installed_plugins(row["profiles"], plugins)]
    if "commands" in active:
        active["commands"] = [row for row in active["commands"] if _profiles_use_installed_plugins([row], plugins)]
    if "protected_test_authors" in active:
        active["protected_test_authors"] = [row for row in active["protected_test_authors"]
            if _profiles_use_installed_plugins([row["command"]], plugins)]
    execution_contracts.retain_available(active)
    if history := active.get("retained_execution_contracts"):
        # A rebuilt script can replace the tool behind its authoring alias.
        # Historical contracts still need the old exact tool for qualification.
        projects = {row["project_id"]: row for row in active.get("projects", [])}
        for retained in history:
            project = projects[retained["build_configuration"]["project_id"]]
            tool = retained["tool"]
            if not any(row["kind"] == "node_capability" and row["reference"] == tool for row in project["references"]):
                digest = hashlib.sha256(json.dumps(tool, sort_keys=True).encode()).hexdigest()
                _choice(project, "retained-tool-" + digest, tool)
    return active


def _delivery_budget(policy: dict, role: str) -> dict:
    """Role overrides share the stage defaults without widening other roles."""
    if role == "delivery-coder":
        overrides = policy.get("coder_budget", {})
    elif role == "delivery-reviewer":
        overrides = policy.get("reviewer_budget", {})
    else:
        overrides = policy.get("test_author_budget", {}) if role in (TEST_AUTHOR_RUNTIME, TESTER_PREPARE_MODE) else {}
    return {**policy["stage_budget"], **overrides}


def _public_check_resources(policy: dict, resources: dict) -> dict:
    """Apply shared minima without lowering the retained workspace allowance."""
    return {**resources, **{key: max(resources.get(key, 0), minimum)
        for key, minimum in policy.get("public_check_resources", {}).items()}}


def _delivery_permissions(policy: dict, role: str, permissions: dict) -> dict:
    """Derive the role requirements shared by model grants and worker capacity."""
    grants = copy.deepcopy(permissions)
    if role in PUBLIC_CHECK_ROLES:
        resources = grants["resources"] = _public_check_resources(policy, grants.get("resources", {}))
        resources["elapsed_millis"] = max(resources.get("elapsed_millis", 0),
            _delivery_budget(policy, role)["max_elapsed_millis"])
        grants["max_descendants"] = max(grants.get("max_descendants", 0), resources.get("process_count", 1) - 1)
    grants["outputs"] = with_internal_output_counts(grants["outputs"], prefix="max_")
    return grants


def _build_definition_reader(client):
    """Share immutable Build definitions within one qualification pass."""
    @cache
    def read(identity, version):
        return client.get(f"/api/v1/build-configurations/{identity}/versions/{version}")["definition"]

    return lambda build: read(build["id"], build["version"])


def _worker_supports_outputs(definition: dict, outputs: dict) -> bool:
    capacity = definition.get("artifacts", {})
    return all(capacity.get(field, 0) >= outputs.get("max_" + field, 0) for field in BUILD_OUTPUT_FIELDS)


def _worker_supports(definition: dict, permissions: dict, *, elapsed_millis: int, image: str | None = None) -> bool:
    """Check the exact Build's capacity against the proposed execution grants."""
    worker = definition["runtime"]
    resources = permissions.get("resources", {})
    return ((image is None or worker["immutable_image"] == image)
        and worker.get("memory_bytes", 0) >= resources.get("memory_bytes", 0)
        and worker.get("writable_disk_bytes", 0) >= resources.get("disk_bytes", 0)
        and worker.get("timeout_seconds", 0) * 1000 >= elapsed_millis
        and _worker_supports_outputs(definition, permissions.get("outputs", {})))


def _devops_worker_current(catalog: dict, project_id: str, plugin: dict, read_build, image: str | None) -> bool:
    """Qualify the current DevOps implementation, even when older compilers are retained."""
    for contract in catalog.get("execution_contracts", []):
        build = contract["build_configuration"]
        if contract["identity"] != "delivery-devops" or build["project_id"] != project_id or contract["plugin"] != plugin:
            continue
        selector = execution_contracts.selection(contract)
        compiler = next((row for row in catalog["codex"] if row["build_configuration"] == build
                         and execution_contracts.compiler_selection(row) == selector), None)
        if compiler is not None:
            definition = read_build(build)
            return (definition.get("source") == {"kind": "source_free_v1"}
                and (image is None or definition["runtime"]["immutable_image"] == image)
                and _worker_supports_outputs(definition, compiler["project_permissions"]["outputs"]))
    return False


def _public_checks_worker_current(read_build, runtime: dict, policy: dict, image: str, role: str) -> bool:
    """A catalog entry is current only if its actual worker admits public checks."""
    ceiling = runtime["ceiling"]
    permissions = ceiling.get("permissions", {})
    resources = permissions.get("resources", {})
    required = {**policy.get("public_check_resources", {}),
        "elapsed_millis": _delivery_budget(policy, role)["max_elapsed_millis"]}
    if any(resources.get(key, 0) < minimum for key, minimum in required.items()):
        return False
    if permissions.get("max_descendants", 0) < resources.get("process_count", 1) - 1:
        return False
    return _worker_supports(read_build(ceiling["build_configuration"]), permissions,
                            elapsed_millis=required["elapsed_millis"], image=image)


def delivery_models(catalog: dict, project_id: str, capture_tool: dict, write_directories: list[str], *,
                    code_build: dict, scoped_build: dict | None = None, author_build: dict | None = None,
                    coder_build: dict | None = None, reviewer_build: dict | None = None,
                    devops_build: dict | None = None,
                    plugin: dict | None = None, flow_schemas: dict | None = None) -> dict:
    """Install reusable runtimes and keep any previously approved Coder scope."""
    flow_schemas = resolve_delivery_schemas() if flow_schemas is None else flow_schemas
    catalog = copy.deepcopy(catalog)
    project, = (entry for entry in catalog["projects"] if entry["project_id"] == project_id)
    runtimes = project["role_profiles"]
    original = runtimes["triage-runtime"]
    ceiling = original["ceiling"]
    policy = json.loads(POLICY.read_text())
    observer, = (entry for entry in catalog["codex"] if entry["toolchain"] == ceiling["toolchain"]
                 and entry["build_configuration"] == ceiling["build_configuration"]
                 and entry["credential_purpose"] == "evaluator")
    permissions = observer["project_permissions"]
    selected_plugin = plugin or observer["toolchain"]["plugin"]
    model_credential = observer["credentials"]["evaluator"]
    mcp_hosts = {urlsplit(entry["server"]["url"]).hostname
                 for entry in original.get("settings_support", {}).get("authenticated_mcp", {}).values()}
    hosts = [host for host in permissions["network_hosts"] if host not in mcp_hosts]
    if not write_directories and "delivery-coder" in runtimes:
        retained = [row["ceiling"] for alias, row in runtimes.items()
            if alias == "delivery-coder" or re.fullmatch(r"delivery-coder-[0-9a-f]{12}", alias)]
        scopes = {tuple(row["capture"]["instruction"]["policy"]["allowed_path_prefixes"])
            for row in catalog["codex"] if row.get("capture") and any(
                row["toolchain"] == ceiling["toolchain"]
                and row["build_configuration"] == ceiling["build_configuration"] for ceiling in retained)}
        if len(scopes) != 1:
            raise ValueError("retained Delivery Coder write scope is unavailable or ambiguous")
        write_directories = list(scopes.pop())
    roles = []
    if write_directories:
        roles.append(("delivery-coder", "Coder", "model", "read_write"))
    elif "delivery-coder" not in runtimes:
        roles.append(("delivery-coder-readonly", "Coder", "evaluator", "read_only"))
    roles.extend((("delivery-reviewer", "Reviewer", "evaluator", "read_only"),
                  ("delivery-devops", "DevOps", "evaluator", None),
                  (TEST_AUTHOR_RUNTIME, "Tester", "evaluator", "read_only"),
                  (TEST_VERIFIER_RUNTIME, "Tester", "model", None)))
    handoff_schema = flow_schemas["protected_test_handoff"]["reference"]
    tester_modes = []
    for alias, role, purpose, source_mode in roles:
        budget = _delivery_budget(policy, alias)
        runtime_alias = alias
        selected_build = (scoped_build or observer["build_configuration"]) if alias == TEST_VERIFIER_RUNTIME else code_build
        if alias == TEST_AUTHOR_RUNTIME:
            selected_build = author_build or code_build
        elif alias == "delivery-coder":
            selected_build = coder_build or code_build
        elif alias == "delivery-reviewer":
            selected_build = reviewer_build or code_build
        grants = _delivery_permissions(policy, alias, permissions)
        plugin_changed = alias in runtimes and runtimes[alias]["ceiling"]["toolchain"]["plugin"] != selected_plugin
        budget_changed = alias in runtimes and runtimes[alias]["ceiling"].get("budget") != budget
        public_check_resources_changed = alias in PUBLIC_CHECK_ROLES and alias in runtimes and any(
            runtimes[alias]["ceiling"]["permissions"].get(field) != grants.get(field)
            for field in ("resources", "max_descendants"))
        cpu_changed = alias == TEST_VERIFIER_RUNTIME and alias in runtimes and (
            runtimes[alias]["ceiling"]["permissions"].get("resources", {}).get("cpu_millis", 0)
            < SCOPED_TESTER_CPU_MILLIS)
        instructions = RUNTIME_INSTRUCTIONS.get(alias)
        instructions_changed = alias in runtimes and not _runtime_instructions_current(catalog, runtimes[alias], alias)
        capture_changed = alias == "delivery-coder" and alias in runtimes and not _coder_capture_current(catalog, runtimes[alias], policy)
        output_counts_changed = alias in runtimes and not has_internal_output_counts(
            runtimes[alias]["ceiling"]["permissions"]["outputs"], prefix="max_")
        if alias in runtimes and (plugin_changed or budget_changed or cpu_changed or instructions_changed or public_check_resources_changed or capture_changed or output_counts_changed):
            # Published profiles retain their exact compiler and guest. Install
            # a separate capability rather than silently replacing that binding.
            identity = {"plugin": selected_plugin, "budget": budget, "instructions": instructions,
                        "cpu_millis": SCOPED_TESTER_CPU_MILLIS if alias == TEST_VERIFIER_RUNTIME else None,
                        "output_counts": {key: value for key, value in grants["outputs"].items() if key.endswith("_count")}}
            if alias in PUBLIC_CHECK_ROLES:
                identity.update(resources=grants.get("resources"), max_descendants=grants.get("max_descendants"))
            if alias == "delivery-coder":
                identity["candidate_patch_max_bytes"] = policy["candidate_patch_max_bytes"]
                identity["capture_allow_empty"] = CODER_CAPTURE_ALLOW_EMPTY
                identity["commit_style"] = CODER_COMMIT_STYLE
            runtime_alias += "-" + hashlib.sha256(_json(identity)).hexdigest()[:12]
        if plugin is not None:
            grants["plugins"] = [selected_plugin]
        grants["secret_profiles"] = [MODEL_CREDENTIAL if purpose == "model" else model_credential]
        grants["network_hosts"] = hosts
        if source_mode:
            grants["mounts"].append({"root": "/workspace/source", "mode": source_mode})
        # The reference version distinguishes compilers for the same provider model.
        toolchain = {**observer["toolchain"], "plugin": selected_plugin, "model": {**observer["toolchain"]["model"], "version": runtime_alias + "-v1"}}
        entry = {**copy.deepcopy(observer), "toolchain": toolchain, "credential_purpose": purpose,
            "credentials": {**observer["credentials"], "model": MODEL_CREDENTIAL},
            "project_permissions": grants, "local_permissions": {**observer["local_permissions"], "grants": grants}}
        entry.pop("mcp_configurations", None)
        if instructions is not None:
            entry["instructions"] = instructions
        if source_mode:
            entry.update(build_configuration=selected_build, candidate_capture_tool=capture_tool)
            _choice(project, "delivery-capture-" + capture_tool["digest"][:12], capture_tool)
        if alias == "delivery-devops" and devops_build is not None:
            entry["build_configuration"] = devops_build
        if alias == TEST_AUTHOR_RUNTIME:
            resources = grants.setdefault("resources", {})
            resources["elapsed_millis"] = max(resources.get("elapsed_millis", 0), budget["max_elapsed_millis"])
            entry["instructions"] = TEST_AUTHOR_INSTRUCTIONS
            entry["protected_tests"] = {
                "policy": {"classes": ["acceptance"], "max_files": 1, "reserved_inputs": 8,
                           "max_bytes": TEST_SCRIPT_MAX_BYTES + TEST_INVENTORY_BYTE_RESERVE,
                           "retention_millis": 3600000},
                "inventory": {"kind": "protected_inventory", "output_kind": "artifact",
                    "schema": triage._reference("delivery-test-inventory-assertions"),
                    "tool": toolchain["executable"], "plugin": toolchain["plugin"]},
                "files": [{"output": "tester-checks", "class": "acceptance", "path": "checks.sh"}],
                "transcript": "codex-run-trace",
            }
            grants["outputs"]["kinds"].extend(["tester-checks", "protected_inventory", "protected_handoff"])
        if alias == TEST_VERIFIER_RUNTIME:
            resources = grants.setdefault("resources", {})
            resources["cpu_millis"] = max(resources.get("cpu_millis", 0), SCOPED_TESTER_CPU_MILLIS)
            entry["build_configuration"] = selected_build
            entry["execution_mode"] = "scoped_validation"
            entry["tool_response_limits"] = {"per_call_bytes": 16384, "total_bytes": 262144}
            grants["tools"] = [triage._reference("factory-scoped-validation")]
            _choice(project, "factory-scoped-validation", grants["tools"][0])
        elif purpose == "model":
            schema = flow_schemas["candidate_capture_facts"]["reference"]
            grants["outputs"]["kinds"].extend(["change-set.bundle", "change-set-manifest.json", "change-set.patch", CAPTURE_OUTPUT])
            entry["capture"] = {"tool": capture_tool, "instruction": {
                "patch_max_bytes": policy["candidate_patch_max_bytes"],
                "author_name": "OctaCity Factory", "author_email": "factory@octacity.local",
                "commit_style": CODER_COMMIT_STYLE, "policy": {
                    "allowed_path_prefixes": sorted(set(write_directories)),
                    "forbidden_control_paths": [".github", ".octa", "Octafile.yml"],
                    "max_changed_paths": 32, "max_file_bytes": 1024 * 1024, "max_total_bytes": 4 * 1024 * 1024,
                    # A check can be unavailable before the first edit. Capture
                    # that unchanged snapshot too so its ordinary report reaches
                    # the Flow gate; this never substitutes for review/validation.
                    "allow_empty": CODER_CAPTURE_ALLOW_EMPTY, "binary_policy": "reject",
                    "forbidden_secret_patterns": ["pem_private_key", "aws_access_key_id", "git_hub_token", "open_ai_api_key"]},
                "observation": {"name": CAPTURE_OUTPUT, "schema": {
                    **{key: value for key, value in schema.items() if key != "digest"},
                    "sha256": schema["digest"]}}}}
        _add(catalog["codex"], lambda item: (item["toolchain"], item["build_configuration"]), entry)
        runtime = {key: copy.deepcopy(value) for key, value in original.items()
                   if key not in {"model_discovery", "settings_support"}}
        runtime["ceiling"].update(name=f"Delivery {role.title()}", toolchain=toolchain, credential_purpose=purpose,
            budget=copy.deepcopy(budget),
            build_configuration=entry["build_configuration"], permissions=grants, context_requirements=["task"],
            execution={**ceiling["execution"], "environment": {}, "integrations": {}, "mcp_servers": {}})
        if runtime_alias in runtimes and execution_contracts.runtime_settings(runtimes[runtime_alias]) != execution_contracts.runtime_settings(runtime):
            raise ValueError("Delivery conflicts with an existing installed Runtime")
        runtimes[runtime_alias] = runtime
        execution_contracts.declare_model(catalog, alias, entry, runtime,
            handoff_schema if entry.get("protected_tests") else triage._reference("factory.codex.result.v1"))
        _choice(project, runtime_alias, toolchain["executable"], current=True)
        _choice(project, runtime_alias + "-model", toolchain["model"])
        if alias in (TEST_AUTHOR_RUNTIME, TEST_VERIFIER_RUNTIME):
            tester_modes.append((entry, runtime))
    _add(project["references"], lambda item: (item["kind"], item["alias"]),
        {"kind": "secret_profile", "alias": MODEL_CREDENTIAL, "reference": triage._reference(MODEL_CREDENTIAL)})
    _install_tester_modes(catalog, project, tester_modes, handoff_schema)
    return catalog


def _install_tester_modes(catalog: dict, project: dict, modes: list, handoff_schema: dict) -> None:
    """Share AI settings while retaining independent, content-pinned step compilers."""
    identity = hashlib.sha256(_json([execution_contracts.model_settings(compiler, runtime)
        for compiler, runtime in modes])).hexdigest()
    permissions = _merge_permissions(*(runtime["ceiling"]["permissions"] for _, runtime in modes))
    model = {**modes[0][0]["toolchain"]["model"], "version": "delivery-tester-shared-" + identity[:16]}
    for alias, (compiler, runtime) in zip((TESTER_PREPARE_MODE, TESTER_ANALYZE_MODE), modes, strict=True):
        compiler, runtime = copy.deepcopy((compiler, runtime))
        compiler["toolchain"]["model"] = model
        runtime["ceiling"].update(toolchain=compiler["toolchain"], execution_binding="step", permissions=permissions)
        runtime["ceiling"]["name"] = ("Prepare protected tests" if alias == TESTER_PREPARE_MODE else "Analyze CI results")
        _add(catalog["codex"], lambda row: (row["toolchain"], row["build_configuration"]), compiler)
        previous = project["role_profiles"].get(alias)
        if previous is not None and execution_contracts.runtime_settings(previous) != execution_contracts.runtime_settings(runtime):
            retained = alias + "-" + hashlib.sha256(_json(previous)).hexdigest()[:12]
            project["role_profiles"].setdefault(retained, previous)
            _choice(project, retained, previous["ceiling"]["toolchain"]["executable"])
        project["role_profiles"][alias] = runtime
        execution_contracts.declare_model(catalog, alias, compiler, runtime,
            handoff_schema if compiler.get("protected_tests") else triage._reference("factory.codex.result.v1"))
        _choice(project, alias, compiler["toolchain"]["executable"], current=True)
        _choice(project, alias + "-" + identity[:12], model)


@dataclass(frozen=True)
class TestPack:
    name: str
    task_sha256: str
    acceptance_sha256: str
    program: bytes

    @property
    def digest(self) -> str:
        return hashlib.sha256(_json([self.name, self.task_sha256, self.acceptance_sha256,
                                    hashlib.sha256(self.program).hexdigest()])).hexdigest()


def read_test_pack(path: Path, *, client=None, project: str | None = None) -> TestPack:
    """Read operator-reviewed inputs once and bind the exact task, acceptance and suite."""
    try:
        data = state.load_json_object(state.read_regular_file(path, "Delivery test pack", max_bytes=4096,
            modes=frozenset({0o600})), "Delivery test pack")
        if (set(data) not in ({"name", "task_sha256", "acceptance_sha256", "script"}, {"name", "issue_id", "script"})
                or not re.fullmatch(r"[a-z][a-z0-9-]{0,31}", data["name"])
                or not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_.-]{0,95}\.sh", data["script"])):
            raise ValueError("invalid pack declaration")
        program = state.read_regular_file(path.parent / data["script"], "reviewed Delivery checks",
            max_bytes=TEST_SCRIPT_MAX_BYTES, modes=frozenset({0o600, 0o700}))
        if not program.strip() or b"\x00" in program:
            raise ValueError("invalid check program")
        if "issue_id" in data:
            import uuid
            if client is None or project is None:
                raise ValueError("Issue lookup requires the retained stand")
            issue_id = str(uuid.UUID(data["issue_id"]))
            issue = client.get(f"/api/v1/projects/{project}/issues/{issue_id}")
            content = issue["content"]
            if not issue["content_available"] or not isinstance(content["acceptance"], str) or not content["acceptance"].strip():
                raise ValueError("Issue must have available acceptance criteria")
            task = f"{content['title']}\n\n{content['description']}".encode()
            return TestPack(data["name"], hashlib.sha256(task).hexdigest(),
                            hashlib.sha256(content["acceptance"].encode()).hexdigest(), program)
        if any(not re.fullmatch(r"[a-f0-9]{64}", data[key]) for key in ("task_sha256", "acceptance_sha256")):
            raise ValueError("invalid pack digests")
        return TestPack(data["name"], data["task_sha256"], data["acceptance_sha256"], program)
    except (OSError, ValueError, KeyError, TypeError, state.StateError):
        raise ValueError("Delivery test pack is invalid") from None


def _observation(criterion: dict, schema: dict, *, protected: bool, report_version: str = "v3") -> dict:
    contract = {"report_version": report_version, "environment": triage._reference("delivery-guest"),
        "criterion": criterion,
        "observations": schema,
        "completion": {"operation": "exists", "operand": {"source": "path", "path": "/failed"}},
        "symptom": {"operation": "compare", "left": {"source": "path", "path": "/failed"},
                    "comparison": "equal", "right": {"source": "literal", "value": True}},
        "requires_protected_tests": protected}
    return contract


def _same_capability_choice(choice: dict, reference: dict, metadata: dict | None = None) -> bool:
    """Match a Project choice with the Server's optional metadata semantics."""
    return choice["reference"] == reference and choice.get("metadata") == metadata


def _choice(project: dict, alias: str, reference: dict, *, node_kind: str | None = None,
            command_output: dict | None = None, current: bool = False) -> None:
    item = {"kind": "node_capability", "alias": alias, "reference": reference}
    if node_kind is not None:
        item["metadata"] = {"node_kinds": [node_kind], "signal_purposes": [], "enforcement": [], "compatible_choices": []}
        if command_output is not None:
            item["metadata"]["command_output"] = command_output
    installed = [row for row in project["references"] if (row["kind"], row["alias"]) == ("node_capability", alias)]
    if len(installed) == 1:
        if _same_capability_choice(installed[0], reference, item.get("metadata")):
            return
        if current and installed[0]["reference"]["identity"] == reference["identity"]:
            # Runtime aliases select the current same-capability executable;
            # immutable independent choices and their metadata retain their owners.
            installed[0]["reference"] = copy.deepcopy(reference)
            if command_output is not None:
                # Restore the managed command's authoring metadata without replacing
                # other kinds or compatibility declarations.
                metadata = installed[0].get("metadata") or item["metadata"]
                node_kinds = list(dict.fromkeys([*metadata.get("node_kinds", []), node_kind]))
                installed[0]["metadata"] = {**metadata, "node_kinds": node_kinds,
                                           "command_output": copy.deepcopy(command_output)}
            return
    _add(project["references"], lambda row: (row["kind"], row["alias"]), item)


def _verification_runner_source(snapshot: BuildSnapshot | None = None) -> str:
    """Keep the installed stdin runner self-contained, including its source classifier."""
    path = REPOSITORY / "deployment/local-stand/delivery-test-command.mjs"
    read = snapshot.read_text if snapshot else lambda source: source.read_text(encoding="utf-8")
    runner = read(path)
    classifier = "delivery-cargo-failure.mjs"
    imported = f"from './{classifier}'"
    if imported not in runner:
        return runner
    content = base64.b64encode(read(path.with_name(classifier)).encode("utf-8")).decode("ascii")
    return runner.replace(imported, f"from 'data:text/javascript;base64,{content}'")


def _plain_verification_timeout(permissions: dict) -> int:
    """Use at most half the elapsed grant for checks, leaving time for their result."""
    return min(60000, permissions["resources"]["elapsed_millis"] // 2)


def _ui_verification_timeout(policy: dict) -> int:
    if "elapsed_millis" in policy.get("public_check_resources", {}):
        raise ValueError("Set UI verifier time in ui_verification_timeout_millis")
    timeout = policy.get("ui_verification_timeout_millis")
    if type(timeout) is not int or timeout <= 0:
        raise ValueError("ui_verification_timeout_millis must be a positive integer")
    return timeout


def _verifier_scope(verifier: dict) -> dict:
    """Compare protected bindings using the Server's optional-field semantics."""
    scope = {key: value for key, value in verifier.items() if key != "profiles"}
    inputs = verifier["inputs"]
    scope["inputs"] = {**inputs, "capture_tool": inputs.get("capture_tool")}
    scope["facts"] = verifier.get("facts")
    return scope


def _verifier_command(mode: str, isolated: bool) -> str:
    return f"delivery-{mode}" + ("-isolated-v2" if isolated else "")


def _verifier_entrypoints(author: dict) -> list[str]:
    return [file["path"] for file in author["protected_tests"]["files"]]


def _verification_reports(reports: dict) -> list[dict]:
    return [{"name": name, "path": f"output/{filename}", "format": schema["identity"]}
            for name, (filename, schema) in reports.items()]


def _validation_reports(report: dict, facts: dict) -> dict:
    return {"validation_report": ("validation.json", report), "validation_facts": ("validation-facts.json", facts)}


def _candidate_reports_match(references, scope, profile, task, report, *, facts=None) -> bool:
    retained_facts = scope["facts"]
    if scope["report"]["schema"] != report or retained_facts is None:
        return False
    facts_schema = retained_facts["schema"]
    if facts is not None and facts != facts_schema:
        return False
    metadata = next((row.get("metadata") or {} for row in references
        if row["kind"] == "node_capability" and row["reference"] == profile["executor"]
        and row["alias"] == profile["executor"]["identity"]), {})
    return ((metadata.get("command_output") or {}).get("reference") == report
            and "build_command" in metadata.get("node_kinds", [])
            and all(output in profile["outputs"] for output in (scope["report"], retained_facts))
            and task.get("reports") == _verification_reports(_validation_reports(report, facts_schema)))


def _repository_verifier_references(catalog: dict, project: dict, declaration: dict, preferred: dict) -> tuple[dict, dict]:
    # Aliases belong to the Project, across Builds and runner revisions.
    # Keep an exact native selector available to its original logical terms.
    terms = execution_contracts.declaration_terms(declaration)
    occupied, reusable = set(), []
    for collection in ("execution_contracts", "retained_execution_contracts"):
        for row in catalog.get(collection, []):
            if row["build_configuration"]["project_id"] != project["project_id"]:
                continue
            if execution_contracts.declaration_terms(row) == terms:
                reusable.append(row["tool"])
            else:
                occupied.add(row["tool"]["identity"])
    aliases = {row["alias"]: row for row in project["references"] if row["kind"] == "node_capability"}
    identity = declaration["identity"]
    generation = preferred["identity"].removeprefix(identity + "-")
    for attempt in range(len(occupied) + len(aliases) + 1):
        suffix = generation if attempt == 0 else hashlib.sha256(_json([generation, attempt])).hexdigest()[:12]
        alias = f"{identity}-{suffix}"
        if alias in occupied:
            continue
        executor = triage._reference(alias, digest=preferred["digest"])
        existing = aliases.get(alias, {}).get("reference")
        if existing and existing != executor and (existing["identity"] != alias or existing not in reusable):
            continue
        capability = triage._reference(alias + "-policy")
        policy_choice = aliases.get(capability["identity"])
        if policy_choice is not None and not _same_capability_choice(policy_choice, capability):
            continue
        return executor, capability
    raise ValueError(f"No native alias available for Delivery verifier {identity}")


def _installed_repository_verifier_settings(catalog: dict, project_id: str, report: dict) -> dict:
    programs = {_json(profile["program"]): profile["program"]
                for verifier in catalog.get("protected_validation", []) if verifier["report"]["schema"] == report
                for profile in verifier["profiles"] if profile["build_configuration"]["project_id"] == project_id}
    if not programs:
        return {}
    settings = execution_contracts.packaged_server_json("factory-repository-verifiers", _json(list(programs.values())))
    if not isinstance(settings, list) or len(settings) != len(programs):
        raise ValueError("The packaged Server returned invalid repository verifier settings")
    return dict(zip(programs, settings, strict=True))


def _has_project_verifier_pair(verifiers: dict[str, list[dict]], author_profile: dict) -> bool:
    baseline, candidate = verifiers["baseline"], verifiers["candidate"]
    if not baseline or not candidate:
        return False
    fields = ("build_configuration", "pipeline_node", "plugin", "program")
    selections = [{**{key: profile[key] for key in fields}, "author_profile": author_profile,
                   "observation_contract": profile.get("observation_contract")}
                  for profile in (*baseline, *candidate)]
    keys = execution_contracts.packaged_server_json("factory-project-verifiers", _json(selections))
    if not isinstance(keys, list) or len(keys) != len(selections):
        raise ValueError("The packaged Server returned invalid Project verifier pairing keys")
    return bool((set(keys[:len(baseline)]) & set(keys[len(baseline):])) - {None})


def _standard_verifiers_current(catalog: dict, project_id: str, author_profile: dict, client, *,
                                stand_policy: dict | None = None, precise_candidate: bool = False,
                                repository_verification: RepositoryVerification | None = None, read_build=None,
                                snapshot: BuildSnapshot | None = None, project_environment: str | None = None,
                                project_checks: list[dict] | None = None, flow_schemas: dict | None = None) -> bool:
    """Keep old immutable commands usable, while installing the current verifier for new Flows."""
    from bootstrap_local_stand import HttpStatusError

    @cache
    def read_binding_resource(path):
        try:
            return client.get(path)
        except HttpStatusError as error:
            if error.status == 404:
                return {}
            raise

    read_build = read_build or _build_definition_reader(client)
    runner = _verification_runner_source(snapshot)
    script = f"\n{runner}\n{VERIFIER_HEREDOC}"
    policy = stand_policy if stand_policy is not None else json.loads(POLICY.read_text())
    planned_checks = repository_verification.checks if repository_verification is not None else None
    planned_report = repository_verification.report["reference"] if repository_verification is not None else None
    if repository_verification is not None or project_checks:
        project, = (row for row in catalog["projects"] if row["project_id"] == project_id)
    if project_checks:
        flow_schemas = resolve_delivery_schemas() if flow_schemas is None else flow_schemas
        project_report = flow_schemas["project_check_report"]["reference"]
        project_facts = flow_schemas["protected_validation_facts"]["reference"]
    if repository_verification is not None:
        expected_entrypoints = [_verifier_entrypoints(row) for row in catalog["codex"]
            if row["toolchain"]["model"] == author_profile and row.get("protected_tests")
            and row["build_configuration"]["project_id"] == project_id]
        repository_settings = _installed_repository_verifier_settings(catalog, project_id, planned_report)
        runner_digest = hashlib.sha256(runner.encode()).hexdigest()
    ui_process_count = policy["ui_verification_process_count"]
    ui_timeout = _ui_verification_timeout(policy)
    current = {}
    for row in catalog.get("execution_contracts", []):
        key = execution_contracts.toolchain_key(row)
        current.setdefault(key, []).append(row)
    selectors = execution_contracts.CommandSelections(
        (*catalog.get("codex", []), *execution_contracts.command_compilers(catalog)))
    modes, project_modes = set(), set()
    project_verifiers = {"baseline": [], "candidate": []}
    repository_selections = []
    for validator in catalog.get("protected_validation", []):
        scope = _verifier_scope(validator)
        inputs = scope["inputs"]
        if inputs["author_profile"] != author_profile or not inputs.get("accepts_supplement"):
            continue
        for profile in validator["profiles"]:
            if profile["build_configuration"]["project_id"] != project_id:
                continue
            repository = planned_report is not None and scope["report"]["schema"] == planned_report
            mode = "candidate" if scope["facts"] is not None else "baseline"
            try:
                installed = profile["program"]
                program = json.loads(installed["octafile"])
                task, = installed["tasks"]
                selected_task = program["tasks"][task]
                if repository:
                    settings = repository_settings.get(_json(installed))
                    if not settings or settings["runner_digest"] != runner_digest:
                        continue
                    parameters = settings["policy"]
                else:
                    shell = selected_task["shell"]
                    invocation, _, body = shell.rpartition(f" <<'{VERIFIER_HEREDOC}'")
                    if body != script or not invocation.startswith(VERIFIER_COMMAND_PREFIX):
                        continue
                    invocation_mode, declaration, *paths = shlex.split(invocation.removeprefix(VERIFIER_COMMAND_PREFIX))
                    parameters = json.loads(declaration)
                    if (invocation_mode != mode or tuple(paths) != VERIFIER_PATHS
                            or not isinstance(parameters, dict) or parameters.get("isolate_checks") is not True
                            or "repository_checks" in parameters):
                        continue
            except (AttributeError, KeyError, ValueError, TypeError):
                continue
            ui = "ui_environment" in parameters
            if ui and parameters["ui_environment"] != VERIFIER_UI_ENVIRONMENT:
                continue
            precise = parameters.get("precise_candidate_diagnostics") is True
            if repository:
                if (not ui or not precise or scope["facts"] is None
                        or parameters.get("repository_checks") != planned_checks
                        or parameters.get("entrypoints") not in expected_entrypoints
                        or parameters.get("repository_target_results", False) is not repository_verification.target_results):
                    continue
                if not _candidate_reports_match(project["references"], scope, profile, selected_task, planned_report):
                    continue
                identity = repository_verification.identity
            else:
                command = _verifier_command("candidate-diagnostics" if mode == "candidate" and precise else mode, True)
                identity = factory_stand_policy.delivery_command_identity(command, ui)
            offline_rust = parameters.get("offline_rust") is True
            if offline_rust:
                identity += (PROJECT_CHECK_VERIFIER_SUFFIX if "project_checks" in parameters else PROJECT_OFFLINE_VERIFIER_SUFFIX)
            grants = profile["project_permissions"]
            if ui and (grants.get("resources", {}).get("process_count", 0) < ui_process_count
                       or grants.get("resources", {}).get("elapsed_millis") != ui_timeout
                       or any(grants.get("resources", {}).get(key, 0) < value
                              for key, value in policy.get("public_check_resources", {}).items())
                       or grants.get("max_descendants", 0) < ui_process_count - 1):
                continue
            build = profile["build_configuration"]
            toolchain = execution_contracts.compiler_selection(profile)
            declarations = current.get(execution_contracts.toolchain_key(toolchain), [])
            if not declarations:
                continue
            selected = selectors.for_compiler(profile, toolchain)
            if not any(factory_stand_policy.is_delivery_verifier(row, identity)
                       and selectors.matches(row, selected) for row in declarations):
                continue
            # Older catalogs can advertise more capacity than their pinned
            # Build actually provides; repair those bindings additively.
            elapsed = grants["resources"]["elapsed_millis"]
            definition = read_build(build)
            if not _worker_supports(definition, grants, elapsed_millis=elapsed):
                continue
            if offline_rust:
                if factory_delivery_environment.offline_verifier_is_current(
                        read_binding_resource, project_id, definition, profile["pipeline_node"], project_environment):
                    if "project_checks" not in parameters:
                        project_modes.add((mode, precise))
                    elif (project_checks and parameters["project_checks"] == project_checks
                          and precise == (mode == "candidate")
                          and (mode == "baseline" or _candidate_reports_match(project["references"], scope, profile,
                               selected_task, project_report, facts=project_facts))):
                        project_verifiers[mode].append(profile)
                continue
            modes.add((mode, ui, precise, repository))
            if repository:
                repository_selections.append(selected)
    expected = {(mode, ui, False, False) for mode in ("baseline", "candidate") for ui in (False, True)}
    if precise_candidate:
        expected.update(("candidate", ui, True, False) for ui in (False, True))
    if repository_verification is not None:
        expected.add(("candidate", True, True, True))
    if not expected <= modes:
        return False
    project_pair = {("baseline", False), ("candidate", True)}
    if project_environment and not project_pair <= project_modes:
        return False
    if project_checks and not _has_project_verifier_pair(project_verifiers, author_profile):
        return False
    if repository_verification is None:
        return True
    capabilities = client.get(f"/api/v1/projects/{project_id}/factory-authoring-capabilities")
    choices = factory_stand_policy.matching_repository_verifiers(
        capabilities["commands"], repository_verification.identity, planned_report)
    return len(choices) == 1 and any(
        selectors.matches(choices[0]["execution"], selected) for selected in repository_selections)


def _add_verifier(entries: list[dict], verifier: dict) -> None:
    profile, = verifier["profiles"]
    scope = _verifier_scope(verifier)
    if any(profile in row["profiles"] and _verifier_scope(row) == scope for row in entries):
        return
    toolchain = execution_contracts.compiler_selection(profile)
    candidates = [(row, candidate) for row in entries for candidate in row["profiles"]
                  if candidate["build_configuration"] == profile["build_configuration"]
                  and execution_contracts.compiler_selection(candidate) == toolchain]
    if candidates:
        selectors = execution_contracts.CommandSelections([profile, *(candidate for _, candidate in candidates)])
        selected = selectors.for_compiler(profile, toolchain)
        for row, candidate in candidates:
            if selectors.for_compiler(candidate, toolchain) == selected:
                # The same compiled task can already belong to a group of verifiers.
                if _verifier_scope(row) == scope:
                    return
                raise ValueError("Delivery conflicts with an existing installed capability")
    entries.append(verifier)


def install_test_commands(catalog: dict, project: dict, worker: dict, plugins: list[dict], capture: dict,
                          pack: TestPack | None, *, author: dict, ui_environment: bool = False,
                          stand_policy: dict | None = None, precise_candidate: bool = False,
                          repository_verification: RepositoryVerification | None = None,
                          snapshot: BuildSnapshot | None = None, flow_schemas: dict | None = None,
                          project_environment: bool = False, project_checks: list[dict] | None = None) -> None:
    """Bind the baseline and candidate verifier to one exact author."""
    if project_checks:
        protected_classes = author["protected_tests"]["policy"]["classes"]
        collisions = sorted(set(protected_classes) & {check["class"] for check in project_checks})
        if collisions:
            raise ValueError(f"Project check class conflicts with protected test classes: {', '.join(collisions)}")
    flow_schemas = resolve_delivery_schemas() if flow_schemas is None else flow_schemas
    shell, = (plugin for plugin in plugins if plugin["identity"] == "shell")
    runner = _verification_runner_source(snapshot)
    private = {"test-script": "checks.sh", "test-transcript": "author-transcript.txt"}
    if pack is None:
        author_profile = author["toolchain"]["model"]
        policy = author["protected_tests"]
        logical_policy = execution_contracts.model_settings(author)["protected_tests"]
        # The retained verifier binds an exact producer profile, even when its
        # test inventory policy and native program are otherwise unchanged.
        identity = {"tests": logical_policy, "author_profile": author_profile}
        name = factory_stand_policy.delivery_test_suite(ui_environment)
        entrypoints = _verifier_entrypoints(author)
        criterion = triage._reference("delivery-tester-acceptance", digest=hashlib.sha256(_json(logical_policy)).hexdigest())
    else:
        name, identity = pack.name, pack.digest
        entrypoints = [private["test-script"]]
        criterion = triage._reference("delivery-tests-" + name, digest=identity)
    observation_schema = flow_schemas["test_observation"]
    report_version = "v3"
    if ui_environment and pack is None:
        report_version = "v5" if project_checks else "v4"
    baseline = _observation(criterion, observation_schema, protected=True, report_version=report_version)
    observations = {"baseline": baseline}
    if pack is not None:
        observations["reproduction"] = _observation(criterion, observation_schema, protected=False)
    schemas = dict(zip(observations, resolve_observation_schemas(list(observations.values())), strict=True))
    ui_policy = {}
    if ui_environment and pack is None:
        ui_policy = stand_policy if stand_policy is not None else json.loads(POLICY.read_text())
    ui_timeout = _ui_verification_timeout(ui_policy) if ui_environment and pack is None else None
    timeout = ui_timeout if ui_timeout is not None else _plain_verification_timeout(worker["project_permissions"])
    definition = {"entrypoints": entrypoints, "timeout": timeout,
                  "isolate_checks": True, "use_flow_deadline": True}
    if pack is None:
        definition["explicit_assertion_failure"] = True
        definition["require_assertion_feedback"] = True
        definition["preflight_required"] = True
        if ui_timeout is not None:
            definition["ui_environment"] = VERIFIER_UI_ENVIRONMENT
            if project_environment:
                definition["offline_rust"] = True
    if project_checks:
        definition["project_checks"] = project_checks
    candidate_outputs = {"candidate": flow_schemas["protected_validation_report"]}
    facts_schema = flow_schemas["protected_validation_facts"]["reference"]
    config = {
        "baseline": ({**definition, **{key: baseline[key] for key in ("environment", "criterion")}},
                    {"baseline.report": ("baseline.json", schemas["baseline"])}),
        "candidate": (definition, _validation_reports(candidate_outputs["candidate"]["reference"], facts_schema)),
    }
    if precise_candidate:
        candidate_outputs["candidate-diagnostics"] = flow_schemas[
            "project_check_report" if project_checks else "protected_validation_diagnostics"]
        config["candidate-diagnostics"] = (
            {**definition, "precise_candidate_diagnostics": True},
            _validation_reports(candidate_outputs["candidate-diagnostics"]["reference"], facts_schema))
    if project_environment:
        del candidate_outputs["candidate"]
        del config["candidate"]
    if repository_verification is not None:
        mode = "candidate-repository-checks"
        candidate_outputs[mode] = repository_verification.report
        config[mode] = (
            {**definition, "precise_candidate_diagnostics": True, "repository_checks": repository_verification.checks,
             **({"repository_target_results": True} if repository_verification.target_results else {})},
            _validation_reports(candidate_outputs[mode]["reference"], facts_schema),
        )
    bundle_bytes = 0
    if pack is not None:
        bundle_bytes = len(pack.program) + TEST_INVENTORY_BYTE_RESERVE
        checked = {"class": name, "digest": hashlib.sha256(pack.program).hexdigest(), "timeout": timeout,
                   "task": pack.task_sha256, "acceptance": pack.acceptance_sha256,
                   "program": base64.b64encode(pack.program).decode()}
        reproduction = observations["reproduction"]
        config["author"] = (checked, {})
        config["reproduction"] = ({**checked, "isolate_checks": True, "use_flow_deadline": True,
                                  **{key: reproduction[key] for key in ("environment", "criterion")}},
                                  {"reproduction.report": ("baseline.json", schemas["reproduction"])})
    ui_process_count = ui_policy.get("ui_verification_process_count")
    if ui_process_count is not None:
        identity = {"suite": identity, "process_count": ui_process_count,
                    "resources": ui_policy.get("public_check_resources", {})}
    task = factory_delivery_environment.VERIFICATION_TASK
    generation = hashlib.sha256(_json([identity, definition, bundle_bytes])).hexdigest()[:12]
    commands, logical_identities = {}, {}
    for mode, (parameters, reports) in config.items():
        command_output = candidate_outputs.get(mode)
        binding = author if mode == "author" else worker
        # Mode and the selected named suite identify the logical command. Policy
        # generations identify retained native programs, never the upgrade relation.
        logical_identities[mode] = (repository_verification.identity if "repository_checks" in parameters else
                                    f"{_verifier_command(mode, parameters.get('isolate_checks'))}-{name}")
        if project_environment:
            logical_identities[mode] += PROJECT_CHECK_VERIFIER_SUFFIX if project_checks else PROJECT_OFFLINE_VERIFIER_SUFFIX
        selected_generation = (hashlib.sha256(_json([
            identity, parameters, command_output["reference"], bundle_bytes,
        ])).hexdigest()[:12]
                               if "repository_checks" in parameters else generation)
        alias = f"{logical_identities[mode]}-{selected_generation}"
        arguments = shlex.join(["candidate" if command_output else mode, _json(parameters).decode(),
                                *VERIFIER_PATHS])
        command = {"dir": "/workspace", "shell":
                   f"{VERIFIER_COMMAND_PREFIX}{arguments} <<'{VERIFIER_HEREDOC}'\n{runner}\n{VERIFIER_HEREDOC}"}
        if reports:
            command["reports"] = _verification_reports(reports)
        else:
            command["artifacts"] = [{"name": name, "path": f"output/{filename}", "content_type": "application/octet-stream"}
                                    for name, filename in private.items()]
        program = {"version": 1, "tasks": {task: command}}
        if parameters.get("use_flow_deadline"):
            # Older Agents omit this Start variable. The verifier then uses its
            # frozen limits, so the same command remains runnable during upgrade.
            deadline = "OCTACITY_BUILD_DEADLINE_UNIX_MS"
            program["vars"] = {deadline: ""}
            command["env"] = {deadline: "{{ " + deadline + " }}"}
        octafile = _json(program).decode()
        # Keep native programs independently selectable even on the same Build;
        # the logical contract excludes this executor-owned physical digest.
        executor = triage._reference(alias, digest=hashlib.sha256(octafile.encode()).hexdigest())
        def output(name, kind, schema):
            return {"kind": name, "output_kind": kind, "schema": schema, "tool": executor, "plugin": shell}
        outputs = [output(name, "report", schema) for name, (_, schema) in reports.items()]
        grants = copy.deepcopy(worker["project_permissions"])
        if ui_timeout is not None:
            grants["resources"]["elapsed_millis"] = ui_timeout
        if ui_process_count is not None:
            grants["resources"] = _public_check_resources(ui_policy, grants.get("resources", {}))
            # Linux charges browser/native worker threads to the process ceiling.
            grants["resources"]["process_count"] = max(grants["resources"].get("process_count", 0), ui_process_count)
            grants["max_descendants"] = max(grants.get("max_descendants", 0), grants["resources"]["process_count"] - 1)
        grants.update(plugins=plugins, executables=[], tools=[], commands=[], secret_profiles=[], network_hosts=[],
                      workload_identity_profiles=[])
        grants["mounts"] = [item for item in grants["mounts"] if item["root"] != "/workspace/source"]
        if mode != "author":
            grants["mounts"].append({"root": "/workspace/source", "mode": "read_only"})
        else:
            inventory = output("protected_inventory", "artifact", triage._reference("delivery-test-inventory"))
            outputs = [output("protected_handoff", "report", flow_schemas["protected_test_handoff"]["reference"]), inventory]
            policy = {"policy": {"classes": [name], "max_files": 1, "max_bytes": bundle_bytes,
                                 "reserved_inputs": 8, "retention_millis": 3600000},
                      "inventory": inventory, "files": [{"output": "test-script", "class": name, "path": private["test-script"]}],
                      "transcript": "test-transcript"}
        grants["outputs"]["kinds"] = [item["kind"] for item in outputs] + (list(private) if mode == "author" else [])
        if mode == "author":
            logical_author_policy = {**policy, "inventory": {**policy["inventory"],
                "tool": {"identity": executor["identity"]}}}
        capability = triage._reference(alias + "-policy", digest=hashlib.sha256(_json(logical_author_policy)).hexdigest()
                                       if mode == "author" else None)
        commands[mode] = entry = {"identity": capability, "plugin": shell, "executor": executor,
            "build_configuration": binding["build_configuration"], "pipeline_node": binding["pipeline_node"],
            "program": {"octafile": octafile, "tasks": [task], "workspace_root": "/workspace", "credential_profile": None},
            "input_destination": "/octacity/protected/command-input.json", "parameters": {},
            "project_permissions": grants, "local_permissions": {"grants": grants, "enforceable": worker["local_permissions"]["enforceable"]},
            "outputs": outputs}
        if mode in observations:
            entry["observation_contract"] = observations[mode]
        if command_output:
            entry["candidate_capture_tool"] = capture
    if pack is not None:
        author_profile = commands["author"]["identity"]
    shared_inputs = {"author_profile": author_profile, "policy": policy["policy"], "inventory": policy["inventory"],
                     "accepts_supplement": True}
    command_input = flow_schemas["command_parameters"]
    logical_inventory = (logical_policy if pack is None else logical_author_policy)["inventory"]
    logical_inputs = {**shared_inputs, "inventory": logical_inventory}
    for mode, entry in commands.items():
        parameters = config[mode][0]
        repository = "repository_checks" in parameters
        declaration = execution_contracts.logical_declaration(
            logical_identities[mode], factory_stand_policy.DELIVERY_COMMAND_MAJOR, command_input,
            semantics={"verification": parameters if repository else definition,
                       "observation": entry.get("observation_contract"), "inputs": logical_inputs})
        if repository:
            executor, capability = _repository_verifier_references(catalog, project, declaration, entry["executor"])
            entry.update(executor=executor, identity=capability)
            for output in entry["outputs"]:
                output["tool"] = executor
        command_output = flow_schemas["protected_test_handoff"] if mode == "author" else candidate_outputs.get(mode)
        _choice(project, entry["executor"]["identity"], entry["executor"],
                node_kind="reasoning" if mode == "author" else "build_command", command_output=command_output, current=True)
        _choice(project, entry["identity"]["identity"], entry["identity"])
        execution_contracts.declare(catalog, declaration, entry, retain_contract=True)
    for plugin in plugins:
        if not any(item["kind"] == "node_capability" and item["reference"] == plugin for item in project["references"]):
            alias = "delivery-plugin-" + plugin["identity"]
            if any(item["alias"] == alias for item in project["references"]):
                alias += "-" + plugin["digest"][:12]
            _choice(project, alias, plugin)
    if pack is not None:
        _add(catalog.setdefault("protected_test_authors", []), lambda item: (item["command"]["identity"], item["command"]["build_configuration"], item["command"]["program"]),
             {"command": commands["author"], "policy": policy})
        _add(catalog.setdefault("commands", []), lambda item: (item["identity"], item["build_configuration"], item["program"]), commands["reproduction"])
    baseline = commands["baseline"]
    validations = [{"profiles": [baseline], "inputs": shared_inputs, "report": baseline["outputs"][0]}]
    for mode in candidate_outputs:
        candidate = commands[mode]
        validations.append({"profiles": [candidate], "inputs": {**shared_inputs, "capture_tool": capture},
                            "report": candidate["outputs"][0], "facts": candidate["outputs"][1]})
    for entry in validations:
        _add_verifier(catalog.setdefault("protected_validation", []), entry)


def install_worker(client, project: dict, worker: dict, image: str, namespace, *, repository_id: str | None = None,
                   pool_id: str | None = None, cpu_millis: int | None = None, timeout_millis: int | None = None,
                   minimum_timeout_millis: int | None = None, memory_bytes: int | None = None, disk_bytes: int | None = None,
                   output_permissions: dict | None = None, project_environment: str | None = None) -> dict:
    """Create an ordinary Build bound to either no code or the selected Repository."""
    source = worker["build_configuration"]
    current = client.get(f"/api/v1/build-configurations/{source['id']}/versions/{source['version']}")
    definition = copy.deepcopy(current["definition"])
    definition["runtime"]["immutable_image"] = image
    if timeout_millis is not None:
        definition["runtime"]["timeout_seconds"] = (timeout_millis + 999) // 1000
    if minimum_timeout_millis is not None:
        runtime = definition["runtime"]
        runtime["timeout_seconds"] = max(runtime["timeout_seconds"], (minimum_timeout_millis + 999) // 1000)
    if cpu_millis is not None:
        definition["runtime"]["cpu_millis"] = cpu_millis
    if memory_bytes is not None:
        definition["runtime"]["memory_bytes"] = memory_bytes
    if disk_bytes is not None:
        definition["runtime"]["writable_disk_bytes"] = disk_bytes
    if output_permissions is not None:
        outputs = definition.setdefault("artifacts", {})
        for field in BUILD_OUTPUT_FIELDS:
            if "max_" + field in output_permissions:
                outputs[field] = max(outputs.get(field, 0), output_permissions["max_" + field])
        definition["artifacts"] = with_internal_output_counts(definition["artifacts"])
    if pool_id is not None:
        definition["allowed_pools"] = [pool_id]
    name = "Factory Delivery checks"
    if repository_id is not None:
        repository = client.get(f"/api/v1/repositories/{repository_id}/versions/1")
        definition.update(source=None, repository_id=repository_id, repository_version=repository["version"])
        name = "Factory Delivery source"
    pipeline_node = worker.get("pipeline_node")
    if project_environment:
        pipeline_node = factory_delivery_environment.bind_offline_verifier(
            client, project["project_id"], definition, namespace, project_environment)
    identity = state.canonical_json_digest(definition)
    if pool_id is not None:
        name = "Factory Delivery validation"
    name += " · " + identity[:12]
    created = client.post("/api/v1/build-configurations", f"{namespace}-delivery-worker-v2-{identity}",
        {"project_id": project["project_id"], "name": name, "definition": definition})["resource"]
    build = {name: created[name] for name in ("id", "project_id", "version")}
    build["definition_digest"] = state.canonical_json_digest(created["definition"])
    _add(project["build_configurations"], lambda item: item["alias"],
         {"alias": f"delivery-checks-{identity[:12]}", "reference": build})
    result = copy.deepcopy(worker)
    if output_permissions is not None:
        result["project_permissions"]["outputs"] = with_internal_output_counts(result["project_permissions"]["outputs"], prefix="max_")
        result["local_permissions"]["grants"]["outputs"] = copy.deepcopy(result["project_permissions"]["outputs"])
    return {**result, "build_configuration": build, "pipeline_node": pipeline_node}


def install_source_free_runtime(client, catalog: dict, project: dict, image: str, namespace) -> None:
    """Advance the current source-free worker, preserving native implementations and agent settings."""
    runtime = project["role_profiles"]["triage-runtime"]
    ceiling = runtime["ceiling"]
    compiler, = (row for row in catalog["codex"] if row["toolchain"] == ceiling["toolchain"]
                 and row["build_configuration"] == ceiling["build_configuration"])
    selected = compiler["build_configuration"]
    definition = client.get(f"/api/v1/build-configurations/{selected['id']}/versions/{selected['version']}")["definition"]
    if definition["runtime"]["immutable_image"] == image:
        return
    current = install_worker(client, project, compiler, image, namespace)
    _add(catalog["codex"], lambda row: (row["toolchain"], row["build_configuration"]), current)
    ceiling["build_configuration"] = current["build_configuration"]
    execution_contracts.declare_model(catalog, "triage-runtime", current, runtime, triage._reference("factory.codex.result.v1"))


def _capture_policy(root: Path, agent_policy: dict) -> dict:
    import shutil
    import subprocess
    if "change_set_capture" not in agent_policy:
        git = shutil.which("git")
        if git is None:
            raise ValueError("Delivery requires a local Git executable")
        program = state.read_regular_file(Path(git).resolve(strict=True), "Delivery Git executable",
            max_bytes=256 * 1024**2, modes=frozenset({0o555, 0o700, 0o755}))
        digest = hashlib.sha256(program).hexdigest()
        directory = root / "delivery-tools" / digest
        state.ensure_private_directory(root / "delivery-tools")
        state.ensure_private_directory(directory)
        path = directory / "git"
        if state.publish_exclusive_private_file(path, program):
            path.chmod(0o700)
        elif state.read_regular_file(path, "retained Delivery Git", max_bytes=256 * 1024**2,
                                    modes=frozenset({0o700})) != program:
            raise ValueError("retained Delivery Git differs from its approved bytes")
        result = subprocess.run([str(path), "--version"], capture_output=True, text=True, check=True, timeout=5)
        match = re.fullmatch(r"git version ([a-zA-Z0-9.\-_]+)\s*", result.stdout)
        if match is None:
            raise ValueError("Delivery requires Git with a stable executable version")
        agent_policy["change_set_capture"] = {"provider": "git", "executable": {
            "path": str(path), "version": match[1], "platform": "macos-aarch64", "sha256": digest}}
    executable = agent_policy["change_set_capture"]["executable"]
    return triage._reference("git", executable["version"], executable["sha256"])


def _active_delivery_roles(catalog: dict, project: dict) -> list[dict]:
    compilers = [(row["toolchain"], row["build_configuration"]) for row in catalog.get("codex", [])
                 if row["build_configuration"]["project_id"] == project["project_id"]]
    return [row["ceiling"]["permissions"] for alias, row in project["role_profiles"].items()
            if alias.startswith("delivery-")
            and (row["ceiling"]["toolchain"], row["ceiling"]["build_configuration"]) in compilers]


def _delivery_grants(catalog: dict, project: dict, roles: list[dict], *, include_ordinary: bool = False) -> list[dict]:
    commands = [*(row["command"] for row in catalog.get("protected_test_authors", [])),
                *(profile for entry in catalog.get("protected_validation", []) for profile in entry["profiles"])]
    if include_ordinary:
        commands.extend(catalog.get("commands", []))
    return [*roles, *(row["project_permissions"] for row in commands
            if row["build_configuration"]["project_id"] == project["project_id"])]


def _is_delivery_ceiling(row: dict) -> bool:
    return row["kind"] == "permission_ceiling" and row["alias"].startswith("delivery-ceiling-")


def _extend_agent(agent_policy: dict, catalog: dict, project: dict, plugins: list[dict], login: str) -> None:
    grants = agent_policy["factory_permissions"]
    roles = _active_delivery_roles(catalog, project)
    writable = any(row["root"] == "/workspace/source" and row["mode"] == "read_write"
                   for permissions in roles for row in permissions["mounts"])
    if any(MODEL_CREDENTIAL in permissions["secret_profiles"] for permissions in roles):
        agent_policy["factory_credential_profiles"].setdefault(MODEL_CREDENTIAL, agent_policy["factory_credential_profiles"][login])
        grants["secret_profiles"] = sorted(set(grants["secret_profiles"]) | {MODEL_CREDENTIAL})
    source = next((item for item in grants["mounts"] if item["root"] == "/workspace/source"), None)
    if source is None:
        grants["mounts"].append({"root": "/workspace/source", "mode": "read_write" if writable else "read_only"})
        grants["mounts"].sort(key=lambda item: item["root"])
    elif writable:
        source["mode"] = "read_write"
    for plugin in plugins:
        grants["plugins"] = [item for item in grants["plugins"] if item["identity"] != plugin["identity"]]
        grants["plugins"].append({"identity": plugin["identity"], "version": plugin["version"], "sha256": plugin["digest"]})
    grants["plugins"].sort(key=lambda item: item["identity"])
    required = _delivery_grants(catalog, project, roles)
    for permissions in required:
        for tool in permissions.get("tools", []):
            item = {"identity": tool["identity"], "version": tool["version"], "sha256": tool["digest"]}
            _add(grants.setdefault("tools", []), lambda entry: entry["identity"], item)
    grants["tools"].sort(key=lambda item: item["identity"])
    resources = grants.setdefault("resources", {})
    limit_ownership = {}
    for field, label in (("disk_bytes", "workspace"), ("elapsed_millis", "execution time")):
        marker = f"delivery_managed_{field}"
        current = resources.get(field)
        managed = current is None or current == agent_policy.get(marker)
        limit_ownership[field] = (marker, managed)
        if not managed:
            requested = max((permissions.get("resources", {}).get(field, 0) for permissions in required), default=0)
            if requested > current:
                raise ValueError(f"Delivery Agent {label} limit conflict: {field} requires {requested}, "
                                 f"available {current}; review the configured limit")
    for permissions in required:
        for field in ("max_artifact_bytes", "max_report_bytes"):
            requested = permissions["outputs"].get(field, 0)
            if field in grants["outputs"] and requested > grants["outputs"][field]:
                raise ValueError(f"Delivery Agent output limit conflict: {field} requires {requested}, "
                    f"available {grants['outputs'][field]}; review the configured byte budget")
        if "resources" in permissions:
            for key, value in permissions["resources"].items():
                resources[key] = max(resources.get(key, 0), value)
        if "max_descendants" in permissions:
            grants["max_descendants"] = max(grants.get("max_descendants", 0), permissions["max_descendants"])
        grants["outputs"] = _merge_permissions(grants["outputs"], permissions["outputs"])
    for field, (marker, managed) in limit_ownership.items():
        if managed and resources.get(field, 0) > 0:
            agent_policy[marker] = resources[field]
        else:
            agent_policy.pop(marker, None)


def _merge_permissions(left, right):
    if isinstance(left, dict):
        return {key: _merge_permissions(left[key], right[key]) if key in left and key in right
                else copy.deepcopy(left.get(key, right.get(key))) for key in sorted(left.keys() | right.keys())}
    if isinstance(left, list):
        if left + right and all(isinstance(row, dict) and "root" in row for row in left + right):
            mounts = {}
            for row in left + right:
                if row["root"] not in mounts or row["mode"] == "read_write":
                    mounts[row["root"]] = copy.deepcopy(row)
            return [mounts[key] for key in sorted(mounts)]
        return [json.loads(value) for value in sorted({json.dumps(row, sort_keys=True) for row in left + right})]
    return max(left, right)


def _stage_agent_profile(directory: Path, agent_policy: dict) -> Path:
    import configure_local_stand_agent as agent
    destination = directory / "delivery-agent.toml"
    state.publish_exclusive_private_file(destination, ("\n".join(
        f"{key} = {agent._toml_value(value)}" for key, value in agent_policy.items()) + "\n").encode())
    return destination


def _owns_access_head(client, base: str, namespace, receipts: Path, record: dict) -> bool:
    from bootstrap_local_stand import HttpStatusError

    reference = record["reference"]
    version = reference["version"]
    grants = record["definition"]["permissions"]
    for path in (receipts / str(version)).glob("*.json"):
        pending = state.load_json_object(state.read_regular_file(path, "Delivery access publication",
            max_bytes=MAX_FACTORY_PROFILE_BYTES, modes=frozenset({0o600})), "Delivery access publication")
        expected = pending["expected_current"]
        if (pending["kind"] != "access" or pending["id"] != reference["id"]
                or (version == 1 and expected is not None)
                or (version > 1 and (not isinstance(expected, dict) or expected.get("version") != version - 1
                    or expected.get("id") != reference["id"] or expected.get("project_id") != reference["project_id"]))):
            raise ValueError("Invalid retained Delivery access publication")
        if not triage.same_permissions(pending["definition"]["permissions"], grants):
            continue
        try:
            # The prior head is fenced. Only an accepted replay can prove ownership of this version.
            if triage.publish_access_profile(client, base, namespace, pending, validate=False) == reference:
                return True
        except HttpStatusError as error:
            # A request without an accepted replay may fail current permission
            # qualification before the server checks its stale predecessor.
            if error.status not in (409, 412, 422):
                raise
    return False


def _report_retained_access_profile(version: int, installed: dict, requested: dict) -> None:
    limits = []
    for section in ("resources", "outputs"):
        for field, required in sorted(requested.get(section, {}).items()):
            available = installed.get(section, {}).get(field, 0)
            if type(required) is int and required > available:
                limits.append(f"{field} requires {required}, available {available}")
    requested_descendants = requested.get("max_descendants", 0)
    available_descendants = installed.get("max_descendants", 0)
    if requested_descendants > available_descendants:
        limits.append(f"max_descendants requires {requested_descendants}, available {available_descendants}")
    differences = f" ({', '.join(limits)})" if limits else ""
    print(f"Retained Delivery v{version} has different permissions from the installed Delivery ceiling{differences}. "
          "Review Project → Factory settings → Access profiles and publish a reviewed version if needed.", file=sys.stderr)


def provision_access_profile(client, project: str, namespace, catalog_path: Path, receipts: Path) -> None:
    """Publish the installed Delivery ceiling without selecting it for triage."""
    catalog = load_runtime_catalog(catalog_path)
    ceilings = [row for owner in catalog["projects"] if owner["project_id"] == project
        for row in owner["references"]
        if _is_delivery_ceiling(row)]
    if not ceilings:
        return
    # Additive installations append their current declaration after retained ceilings.
    permissions = ceilings[-1]["metadata"]["permission_declarations"]
    base = f"/api/v1/projects/{project}/factory-policies"
    identity = str(uuid.uuid5(namespace, "stand-delivery-access"))
    candidates = [row for row in triage.project_policies(client, base)
        if row["reference"]["kind"] == "access" and
        (row["name"] == "Delivery" or row["reference"]["reference"]["id"] == identity)]
    if len(candidates) > 1:
        raise ValueError("Delivery access profile is ambiguous; select one reviewed profile")
    current = None
    if candidates:
        current = candidates[0]["reference"]["reference"]
        record = client.get(f"{base}/access/{current['id']}/versions/{current['version']}?digest={current['digest']}")["policy"]["policy"]
        installed = record["definition"]
        if installed["name"] == "Delivery" and triage.same_permissions(installed["permissions"], permissions):
            return
        if current["id"] != identity or installed["name"] != "Delivery":
            raise ValueError("Delivery access profile has operator changes; review the installed Delivery ceiling before retrying")
        if not _owns_access_head(client, base, namespace, receipts, record):
            _report_retained_access_profile(current["version"], installed["permissions"], permissions)
            return
    draft = {"kind": "access", "id": identity, "expected_current": current,
             "definition": {"name": "Delivery", "permissions": permissions}}
    version = 1 if current is None else current["version"] + 1
    filename = hashlib.sha256(json.dumps(draft, sort_keys=True).encode()).hexdigest() + ".json"
    state.publish_immutable_json(receipts / str(version) / filename, draft)
    triage.publish_access_profile(client, base, namespace, draft)




def install_access_ceiling(catalog: dict, project: dict) -> None:
    """Declare the complete installed Delivery authority without changing Project policies.

    One content-pinned declaration covers the selected runtimes, ordinary verifiers
    and trusted publisher. Project owners still choose and publish their own
    narrower access profile; an existing Standard profile is never replaced.
    """
    required = _delivery_grants(catalog, project, _active_delivery_roles(catalog, project), include_ordinary=True)
    if not required:
        return

    permissions = copy.deepcopy(required[0])
    for grants in required[1:]:
        permissions = _merge_permissions(permissions, grants)
    for entry in catalog.get("delivery", []):
        for policy in entry["policies"]:
            draft = policy["draft"]
            if draft["project_id"] != project["project_id"]:
                continue
            permissions = _merge_permissions(permissions, {"plugins": [entry["identity"], draft["plugin"]],
                "secret_profiles": [draft["credential_profile"]], "network_hosts": draft["network_hosts"]})
    digest = hashlib.sha256(_json(permissions)).hexdigest()
    alias = "delivery-ceiling-" + digest[:16]
    declaration = {
        "kind": "permission_ceiling", "alias": alias, "reference": triage._reference(alias, digest=digest),
        "metadata": {"node_kinds": [], "signal_purposes": [], "enforcement": [],
                     "compatible_choices": [], "permission_declarations": permissions}}
    references = project["references"]
    _add(references, lambda row: (row["kind"], row["alias"]), declaration)
    if next(row for row in reversed(references) if _is_delivery_ceiling(row)) != declaration:
        references.remove(declaration)
        references.append(declaration)


def _reconcile_runtime_limits(active: dict, project_id: str, plugins: list[dict], agent_policy: dict, login: str) -> None:
    owner, = (row for row in active["projects"] if row["project_id"] == project_id)
    _extend_agent(agent_policy, active, owner, plugins, login)
    install_access_ceiling(active, owner)


def _stage_runtime_catalog(root: Path, directory: Path, catalog: dict, active: dict) -> Path:
    # Keep compiler and schema declarations as evidence before qualification.
    archive_runtime_catalog(root, catalog)
    profiles = directory / "delivery-profiles.json"
    state.publish_exclusive_private_file(profiles, encode_runtime_catalog(active))
    return profiles


def stage(root: Path, directory: Path, installed: dict, project_id: str, repository_id: str, namespace, native: Path, client,
          packs: list[TestPack], write_directories: list[str], *,
          publication: tuple[str, str, str] | None = None, source_free_image: str | None = None,
          snapshot: BuildSnapshot | None = None, repository_locator: str | None = None,
          source_revision: str | None = None) -> dict[str, Path]:
    """Prepare additive immutable inputs for the ordinary installation updater."""
    import configure_local_stand_agent as agent
    if any(not re.fullmatch(r"[a-zA-Z0-9_][a-zA-Z0-9_.-]*(/[a-zA-Z0-9_][a-zA-Z0-9_.-]*)*",
                                                    path) for path in write_directories):
        raise ValueError("Delivery write directories must be explicit repository-relative paths")
    source = installed["factory_profiles"]
    catalog = load_runtime_catalog(source)
    project, = (row for row in catalog["projects"] if row["project_id"] == project_id)
    recovered = recover_retained_command_contracts(catalog, project, root)
    runtimes = project["role_profiles"]
    policy = json.loads(POLICY.read_text(encoding="utf-8"))
    check_plan = factory_stand_policy.delivery_check_plan_for_repository(repository_locator, snapshot=snapshot)
    # Pin the reviewed environment and commands with the verifier. Local limits
    # still come from the operator's policy used to provision the installation.
    verification_policy = json.loads(snapshot.read_text(POLICY)) if snapshot and check_plan is not None else policy
    project_environment = verification_policy.get("octacity_verification_environment") if check_plan is not None else None
    project_checks = verification_policy.get("octacity_verification_checks") if project_environment else None
    flow_schemas = resolve_delivery_schemas() if check_plan is not None else None
    repository_verification = (resolve_repository_verification(check_plan, flow_schemas=flow_schemas, snapshot=snapshot)
                               if check_plan is not None else None)
    ui_timeout = _ui_verification_timeout(policy)
    budget_roles = ("delivery-coder" if "delivery-coder" in runtimes else "delivery-coder-readonly",
                    "delivery-reviewer", "delivery-devops", TESTER_PREPARE_MODE, TESTER_ANALYZE_MODE)
    target_locks = ()
    if check_plan is not None:
        import factory_delivery_ui
        repository = client.get(f"/api/v1/repositories/{repository_id}/versions/1")["definition"]
        locator = repository["repository_locator"]
        if not factory_stand_policy.same_github_repository(locator, factory_stand_policy.delivery_check_source(check_plan)):
            raise ValueError("Delivery UI verification repository differs from the reviewed repository")
        references = tuple(repository["selection"]["allowed_references"])
        if source_revision is not None:
            references += (source_revision,)
        target_locks = factory_delivery_ui.read_target_locks(locator, references)
    image = triage.prepare_guest_image(root, native, delivery=True, snapshot=snapshot, target_locks=target_locks)
    read_build = _build_definition_reader(client)
    octa = json.loads((native / "job-spec-policy.json").read_text())["octa"]
    plugins = [triage._reference(name, octa["version"], digest) for name, digest in sorted(octa["plugin_digests"].items())]
    installed_plugin = triage._reference("codex", octa["version"], octa["plugin_digests"]["codex"])
    current_authors = [row for row in catalog["codex"] if row.get("protected_tests")
        and row.get("instructions") == TEST_AUTHOR_INSTRUCTIONS
        and row["toolchain"].get("plugin") == installed_plugin
        and row["build_configuration"]["project_id"] == project_id
        and (selected_runtime := read_build(row["build_configuration"])["runtime"])["immutable_image"] == image
        and selected_runtime.get("timeout_seconds", 0) * 1000 >= _delivery_budget(policy, TESTER_PREPARE_MODE)["max_elapsed_millis"]]
    source_free = runtimes["triage-runtime"]["ceiling"]["build_configuration"] if source_free_image else None
    source_free_current = source_free is None or read_build(source_free)["runtime"]["immutable_image"] == source_free_image
    # Even an unchanged catalog must reconcile the ordinary Project policy:
    # compatible worker upgrades do not replace the old four-artifact seed.
    def prepare_worker():
        import factory_delivery_worker
        seed = runtimes["triage-runtime"]["ceiling"]
        definition = read_build(seed["build_configuration"])
        role = "delivery-coder" if write_directories or "delivery-coder" in runtimes else "delivery-coder-readonly"
        coder_outputs = _delivery_permissions(policy, role, seed["permissions"])["outputs"]
        return factory_delivery_worker.prepare(root, client, project_id, repository_id,
            definition, namespace, output_permissions=coder_outputs)
    if source_free_current and not (packs or write_directories or publication) and (
            {"delivery-reviewer", "delivery-devops", TEST_AUTHOR_RUNTIME, TEST_VERIFIER_RUNTIME,
             TESTER_PREPARE_MODE, TESTER_ANALYZE_MODE} <= runtimes.keys()
            and {"delivery-coder", "delivery-coder-readonly"} & runtimes.keys()
            and any(_is_delivery_ceiling(row) for row in project["references"])
            and (root / "agent-validation/worker.json").is_file()
            and _devops_worker_current(catalog, project_id, installed_plugin, read_build, source_free_image)
            and all(any((alias == kind or re.fullmatch(re.escape(kind) + r"-[0-9a-f]{12}", alias))
                        and row.get("ceiling", {}).get("budget") == _delivery_budget(policy, kind)
                        and _runtime_instructions_current(catalog, row, kind)
                        and has_internal_output_counts(row["ceiling"]["permissions"].get("outputs", {}), prefix="max_")
                        and (kind != "delivery-coder" or _coder_capture_current(catalog, row, policy))
                        and (kind not in PUBLIC_CHECK_ROLES
                             or _public_checks_worker_current(read_build, row, policy, image, kind))
                        for alias, row in runtimes.items()) for kind in budget_roles)
            and any(row.get("execution_mode") == "scoped_validation"
                    and row.get("instructions") == TEST_VERIFIER_INSTRUCTIONS
                    and row["toolchain"].get("plugin") == installed_plugin
                    and row["build_configuration"]["project_id"] == project_id
                    and row["project_permissions"].get("resources", {}).get("cpu_millis", 0)
                        >= SCOPED_TESTER_CPU_MILLIS
                    and read_build(row["build_configuration"])["runtime"].get("cpu_millis", 0)
                        >= SCOPED_TESTER_CPU_MILLIS for row in catalog["codex"])
            and all(any(choice["kind"] == "node_capability" and choice.get("reference") == row["capture"]["tool"]
                        for choice in project["references"])
                    for row in catalog["codex"] if row.get("capture")
                    and row["build_configuration"]["project_id"] == project_id)
            and (active := current_runtime_catalog(catalog, plugins))
            and any(_standard_verifiers_current(active, project_id, row["toolchain"]["model"], client,
                                                stand_policy=policy, precise_candidate=True,
                                                repository_verification=repository_verification, read_build=read_build,
                                                snapshot=snapshot, project_environment=project_environment,
                                                project_checks=project_checks, flow_schemas=flow_schemas)
                    for row in current_authors)):
        prepare_worker()
        previous = agent.read_factory_agent_profile(installed["factory_agent_profile"])
        agent_policy = copy.deepcopy(previous)
        ceiling = runtimes["triage-runtime"]["ceiling"]
        login = next(row["credentials"]["evaluator"] for row in with_bootstrap_compiler(catalog, project, root)["codex"]
                     if _is_bootstrap_compiler(row, ceiling))
        _reconcile_runtime_limits(active, project_id, plugins, agent_policy, login)
        result = {}
        if recovered or active != catalog:
            result["factory_profiles"] = _stage_runtime_catalog(root, directory, catalog, active)
        if agent_policy != previous:
            result["factory_agent_profile"] = _stage_agent_profile(directory, agent_policy)
        return result
    if flow_schemas is None:
        flow_schemas = resolve_delivery_schemas()
    agent_policy = agent.read_factory_agent_profile(installed["factory_agent_profile"])
    install_controller(root, agent_policy)
    capture = _capture_policy(root, agent_policy)
    catalog = with_bootstrap_compiler(catalog, project, root)
    if source_free_image:
        project, = (row for row in catalog["projects"] if row["project_id"] == project_id)
        install_source_free_runtime(client, catalog, project, source_free_image, namespace)
    project, = (row for row in catalog["projects"] if row["project_id"] == project_id)
    runtimes = project["role_profiles"]
    ceiling = runtimes["triage-runtime"]["ceiling"]
    template, = (row for row in catalog["codex"] if _is_bootstrap_compiler(row, ceiling))
    verification_pool = prepare_worker()
    ordinary_outputs = with_internal_output_counts(template["project_permissions"]["outputs"], prefix="max_")
    worker = install_worker(client, project, template, image, namespace,
        repository_id=repository_id, output_permissions=ordinary_outputs)
    source_free_guest = read_build(template["build_configuration"])["runtime"]["immutable_image"]
    devops_worker = install_worker(client, project, template, source_free_guest, namespace,
        output_permissions=_delivery_permissions(policy, "delivery-devops", template["project_permissions"])["outputs"])
    coder_worker = None
    if write_directories or "delivery-coder" in runtimes:
        coder_permissions = _delivery_permissions(policy, "delivery-coder", template["project_permissions"])
        coder_worker = install_worker(client, project, template, image, namespace, repository_id=repository_id,
            timeout_millis=_delivery_budget(policy, "delivery-coder")["max_elapsed_millis"],
            memory_bytes=coder_permissions["resources"].get("memory_bytes"),
            disk_bytes=coder_permissions["resources"].get("disk_bytes"),
            output_permissions=coder_permissions["outputs"])
    author_permissions = _delivery_permissions(policy, TEST_AUTHOR_RUNTIME, template["project_permissions"])
    test_author_worker = install_worker(client, project, template, image, namespace, repository_id=repository_id,
        timeout_millis=_delivery_budget(policy, TESTER_PREPARE_MODE)["max_elapsed_millis"],
        memory_bytes=author_permissions["resources"].get("memory_bytes"),
        disk_bytes=author_permissions["resources"].get("disk_bytes"), output_permissions=ordinary_outputs)
    reviewer_permissions = _delivery_permissions(policy, "delivery-reviewer", template["project_permissions"])
    reviewer_worker = install_worker(client, project, template, image, namespace, repository_id=repository_id,
        timeout_millis=_delivery_budget(policy, "delivery-reviewer")["max_elapsed_millis"],
        memory_bytes=reviewer_permissions["resources"].get("memory_bytes"),
        disk_bytes=reviewer_permissions["resources"].get("disk_bytes"), output_permissions=reviewer_permissions["outputs"])
    verification_resources = _public_check_resources(policy, template["project_permissions"].get("resources", {}))
    def install_verifier(*, timeout_millis=None, minimum_timeout_millis=None, environment=None):
        return install_worker(client, project, template, image, namespace,
            repository_id=repository_id, pool_id=verification_pool, timeout_millis=timeout_millis,
            minimum_timeout_millis=minimum_timeout_millis,
            memory_bytes=verification_resources.get("memory_bytes"),
            disk_bytes=verification_resources.get("disk_bytes"), output_permissions=ordinary_outputs,
            project_environment=environment)
    verification_worker = install_verifier(
        minimum_timeout_millis=template["project_permissions"]["resources"]["elapsed_millis"])
    ui_verification_worker = install_verifier(timeout_millis=ui_timeout)
    if project_environment:
        project_worker = install_verifier(minimum_timeout_millis=ui_timeout, environment=project_environment)
    if packs:
        author = install_worker(client, project, template, image, namespace, output_permissions=ordinary_outputs)
    scoped_worker = install_worker(client, project, template, image, namespace,
        cpu_millis=SCOPED_TESTER_CPU_MILLIS, output_permissions=ordinary_outputs)
    catalog = delivery_models(catalog, project_id, capture, write_directories, code_build=worker["build_configuration"],
                              scoped_build=scoped_worker["build_configuration"],
                              coder_build=coder_worker["build_configuration"] if coder_worker else None,
                              reviewer_build=reviewer_worker["build_configuration"],
                              author_build=test_author_worker["build_configuration"], plugin=installed_plugin,
                              devops_build=devops_worker["build_configuration"],
                              flow_schemas=flow_schemas)
    project, = (row for row in catalog["projects"] if row["project_id"] == project_id)
    tester, = (row for row in catalog["codex"] if row.get("protected_tests")
               and row["build_configuration"] == test_author_worker["build_configuration"]
               and row["toolchain"] == project["role_profiles"][TESTER_PREPARE_MODE]["ceiling"]["toolchain"])
    install_test_commands(catalog, project, verification_worker, plugins, capture, None,
                          author=tester, precise_candidate=True, snapshot=snapshot, flow_schemas=flow_schemas)
    install_test_commands(catalog, project, ui_verification_worker, plugins, capture, None,
                          author=tester, ui_environment=True, stand_policy=policy, precise_candidate=True,
                          repository_verification=repository_verification, snapshot=snapshot, flow_schemas=flow_schemas)
    if project_environment:
        install_test_commands(catalog, project, project_worker, plugins, capture, None,
                              author=tester, ui_environment=True, stand_policy=policy, precise_candidate=True,
                              snapshot=snapshot, flow_schemas=flow_schemas, project_environment=True)
    if project_checks:
        install_test_commands(catalog, project, project_worker, plugins, capture, None,
                              author=tester, ui_environment=True, stand_policy=policy, precise_candidate=True,
                              snapshot=snapshot, flow_schemas=flow_schemas, project_environment=True, project_checks=project_checks)
    for pack in packs:
        install_test_commands(catalog, project, verification_worker, plugins, capture, pack,
                              author=author, precise_candidate=True, snapshot=snapshot, flow_schemas=flow_schemas)
    result = {}
    if publication is not None:
        repository_id, branch, token = publication
        repository = client.get(f"/api/v1/repositories/{repository_id}/versions/1")
        plugin, git = _packaged_github()
        result["factory_delivery_bundle"] = stage_publication(directory, catalog, project, repository,
            branch, token, plugin, git, installed["factory_delivery_bundle"], flow_schemas=flow_schemas)
    active = current_runtime_catalog(catalog, plugins)
    _reconcile_runtime_limits(active, project_id, plugins, agent_policy, template["credentials"]["evaluator"])
    profiles = _stage_runtime_catalog(root, directory, catalog, active)
    return {**result, "factory_profiles": profiles, "factory_agent_profile": _stage_agent_profile(directory, agent_policy)}


def _packaged_github() -> tuple[bytes, str]:
    import subprocess
    from local_stand_launcher import SERVER_IMAGE
    def read(entrypoint: str, path: str) -> bytes:
        return subprocess.run(["docker", "run", "--rm", "--network", "none", "--read-only",
            "--entrypoint", entrypoint, SERVER_IMAGE, path], check=True, capture_output=True, timeout=30).stdout
    git = read("/usr/bin/sha256sum", "/usr/bin/git").split()
    if not git or not re.fullmatch(rb"[a-f0-9]{64}", git[0]):
        raise ValueError("Delivery image Git executable identity is invalid")
    return read("/bin/cat", "/usr/local/bin/octacity-github"), git[0].decode()


def publish_roles(client, project: str, namespace, catalog_path: Path) -> dict:
    """Publish reusable roles with fixed initial keys through the Project owner."""
    import uuid
    catalog = load_runtime_catalog(catalog_path)
    entry, = (row for row in catalog["projects"] if row["project_id"] == project)
    runtimes = entry["role_profiles"]
    base = f"/api/v1/projects/{project}"
    # Retained aliases also serve old Runs. Only discoverable capabilities can
    # seed profiles for new work; reading a history-only alias is rejected.
    available, cursor = set(), None
    for _ in range(100):
        query = urlencode({"limit": 100, **({"after": cursor} if cursor is not None else {})})
        page = client.get(f"{base}/factory-profile-capabilities?{query}")
        available.update(row["alias"] for row in page["items"])
        following = page.get("next_cursor")
        if following is None:
            break
        if following == cursor:
            raise ValueError("Delivery capability catalog repeated its cursor")
        cursor = following
    else:
        raise ValueError("Delivery capability catalog exceeded its page limit")
    tester_description = "Explain selected test evidence and distinguish setup errors from confirmed failures."
    declarations = [
        ("Coder", "delivery-coder", "Implement the explicitly assigned change within the approved source directories."),
        ("Coder", "delivery-coder-readonly", "Implement the explicitly assigned change within the approved source directories."),
        ("Tester", TESTER_PREPARE_MODE, tester_description),
        ("Reviewer", "delivery-reviewer", "Review the selected candidate against the accepted requirements and record findings."),
        ("DevOps", "delivery-devops", "Prepare a short review title and summary from the selected accepted evidence."),
    ]
    # One Role can share AI settings while its step modes retain different
    # watchdogs. The longer author profile cannot fit the analyzer's smaller ceiling.
    separate_tester_budgets = (
        runtimes.get(TESTER_PREPARE_MODE, {}).get("ceiling", {}).get("budget") !=
        runtimes.get(TESTER_ANALYZE_MODE, {}).get("ceiling", {}).get("budget"))
    if separate_tester_budgets:
        declarations.append(("Tester", TESTER_ANALYZE_MODE, tester_description))
    published = {}
    for name, kind, runtime, description in (
        (name, kind, alias, description) for name, kind, description in declarations
        for alias in sorted(runtimes.keys() & available) if alias == kind or
        name != "Tester" and alias.startswith(kind + "-") and re.fullmatch(r"[0-9a-f]{12}", alias[len(kind) + 1:])
    ):
        key = f"stand-delivery-v1-{name.lower()}"
        role_id = str(uuid.uuid5(namespace, key + "-role"))
        profile_key = key + {"delivery-coder-readonly": "-readonly", TEST_AUTHOR_RUNTIME: "-author-v2", TEST_VERIFIER_RUNTIME: "-verification"}.get(kind, "")
        if runtime != kind:
            profile_key += "-" + runtime[len(kind) + 1:]
        profile_id = str(uuid.uuid5(namespace, profile_key + "-profile"))
        ceiling = client.get(f"{base}/factory-profile-capabilities/{runtime}")["definition"]
        if name == "Tester":
            # One shared AI profile, with immutable earlier versions left available to retained Flows.
            profile_key = key + "-shared-" + hashlib.sha256(_json(execution_contracts.runtime_settings({"ceiling": ceiling}))).hexdigest()[:12]
            profile_id = str(uuid.uuid5(namespace, profile_key + "-profile"))
        # Bootstrap missing seeds only. Installed worker updates never republish
        # an agent or overwrite operator-owned settings through an idempotency key.
        from bootstrap_local_stand import HttpStatusError
        try:
            retained = client.get(f"{base}/factory-role-profiles/{profile_id}")
        except HttpStatusError as error:
            if error.status != 404:
                raise
        else:
            published[runtime] = retained
            continue
        if name != "Tester":
            settings = {field: ceiling[field] for field in ("toolchain", "permissions")}
            client.post(f"{base}/factory-runtimes/{runtime}", f"{namespace}-{runtime}",
                {"expected_version": None, "definition": {**settings, "integrations": {}, "mcp_servers": {}}})
        role = client.post(f"{base}/factory-role-publications", f"{namespace}-{key}-role", {
            "role": {"id": role_id, "expected_current_version": None, "definition": {
                "name": name, "icon": "bot", "description": description,
                "instructions": ["Follow the reviewed step assignment. Use only the selected inputs and granted access."]}},
            "profiles": []})["role"]["reference"]
        suffix = {"delivery-coder-readonly": " (read-only)", TEST_AUTHOR_RUNTIME: " (test author v2)", TEST_VERIFIER_RUNTIME: " (verification)"}.get(kind, "")
        if separate_tester_budgets and name == "Tester":
            suffix = " (test author)" if kind == TESTER_PREPARE_MODE else " (verification)"
        if runtime != kind:
            suffix += " · " + runtime[len(kind) + 1:]
        definition = {**ceiling, "name": f"{name} · Delivery{suffix}"}
        reviewed = client.post(f"{base}/factory-role-profiles/validate", f"{namespace}-{profile_key}-validate",
            {"id": profile_id, "role": role, "capability": runtime, "definition": definition})
        if reviewed["incompatibility"] is not None:
            raise ValueError(f"Delivery {name} profile is incompatible with its installed Runtime")
        publication = client.post(f"{base}/factory-role-publications", f"{namespace}-{profile_key}-profile", {"profiles": [{
            "id": profile_id, "role": role, "expected_current_version": None,
            "definition": reviewed["profile"]["definition"]}]})
        published[runtime] = publication["profiles"][0]
    if not separate_tester_budgets and TESTER_PREPARE_MODE in published:
        published[TESTER_ANALYZE_MODE] = published[TESTER_PREPARE_MODE]
    return published


def stage_publication(directory: Path, catalog: dict, project: dict, repository: dict, branch: str,
                      token: str, plugin_bytes: bytes, git_digest: str, inherited: Path | None, *,
                      flow_schemas: dict | None = None) -> Path:
    """Install a separate GitHub draft-PR authority for the selected code repository."""
    flow_schemas = resolve_delivery_schemas() if flow_schemas is None else flow_schemas
    from factory_integrations import API_VERSION
    from local_stand_installation_update import _snapshot
    locator = repository["definition"]["repository_locator"]
    match = re.fullmatch(r"https://github\.com/([A-Za-z0-9_.-]+)/([A-Za-z0-9_.-]+?)(?:\.git)?", locator)
    if not match or not re.fullmatch(r"[A-Za-z0-9_][A-Za-z0-9_/-]{0,127}", branch):
        raise ValueError("Delivery needs a GitHub code repository and an explicit base branch")
    owner, name = match.groups()
    remote = f"https://github.com/{owner}/{name}.git"
    root = directory / "delivery-adapters"
    state.ensure_private_directory(root)
    if inherited is not None:
        _snapshot(inherited, copy_to=root)
    plugin = triage._reference("github", digest=hashlib.sha256(plugin_bytes).hexdigest())
    legacy = root / "github/octacity-github"
    legacy_digest = None
    if legacy.exists():
        legacy_digest = hashlib.sha256(state.read_regular_file(legacy, "installed Delivery provider",
            max_bytes=256 * 1024**2, modes=frozenset({0o700}))).hexdigest()
    if legacy_digest is not None and legacy_digest != plugin["digest"]:
        # Move only the staged copy. Historical policy identities and provider
        # bytes remain intact under their own registry, without duplicate IDs.
        retained = root / legacy_digest
        state.ensure_private_directory(retained)
        for item in list(root.iterdir()):
            if item != retained:
                item.rename(retained / item.name)
        previous = "/run/octacity-delivery"
        for entry in catalog.get("delivery", []):
            if entry["adapter_root"] == previous:
                entry["adapter_root"] = previous + "/" + retained.name
                for policy in entry["policies"]:
                    policy["input_directory"] = entry["adapter_root"] + policy["input_directory"][len(previous):]
    registry = root if (root / "github").exists() or not any(root.iterdir()) else root / plugin["digest"]
    runtime_root = "/run/octacity-delivery" + ("/" + registry.name if registry != root else "")
    suffix = "-" + plugin["digest"][:16] if registry != root else ""
    adapter = registry / "github"
    credentials, inputs = adapter / "credentials", adapter / "inputs"
    for path in (root, registry, adapter, credentials, inputs):
        state.ensure_private_directory(path)
    configuration = (f'config_version = 1\napi_base = "https://api.github.com/"\napi_version = "{API_VERSION}"\n'
        f'git_path = "/usr/bin/git"\ngit_sha256 = "{git_digest}"\n'
        f'credential_directory = "credentials"\ninput_directory = "inputs"\n'
        f'[repositories.{json.dumps(remote)}]\nrepository_id = "{repository["id"]}"\n'
        f'owner = "{owner}"\nname = "{name}"\nremote = "{remote}"\n').encode()
    digest = hashlib.sha256(configuration).hexdigest()
    def adapter_manifest(protocol_max: int) -> bytes:
        return (f'manifest_version = 1\nadapter_id = "github"\nexecutable = "octacity-github"\n'
            f'executable_sha256 = "{plugin["digest"]}"\n[protocol]\nmin = 1\nmax = {protocol_max}\n[capabilities]\n'
            f'observe = true\npublish = true\ncancel = true\nidempotency = "observe_before_retry"\n'
            f'credential_class = "delivery_write"\nconfiguration_digest = "{digest}"\n').encode("utf-8")

    manifest = adapter_manifest(4) + b"write_acknowledgment = true\n"
    legacy_manifests = (adapter_manifest(3), adapter_manifest(4))
    for filename, content, mode in (("octacity-github", plugin_bytes, 0o700), ("github-plugin.toml", configuration, 0o600),
                                    ("adapter.toml", manifest, 0o600)):
        path = adapter / filename
        if not state.publish_exclusive_private_file(path, content):
            existing = state.read_regular_file(path, "installed Delivery adapter", max_bytes=256 * 1024**2,
                                               modes=frozenset({mode}))
            # A replay with the same executable keeps its original timing contract.
            if existing != content and not (filename == "adapter.toml" and existing in legacy_manifests):
                raise ValueError("Delivery conflicts with an existing GitHub adapter")
        path.chmod(mode)
    credential = "stand-delivery-github"
    handle = "delivery-" + repository["id"]
    path = credentials / (hashlib.sha256(handle.encode()).hexdigest() + ".json")
    path.unlink(missing_ok=True)
    state.publish_exclusive_private_file(path, _json({"class": "delivery_write", "token": token, "repositories": [remote]}))
    draft = {"plugin": plugin, "configuration_digest": digest, "project_id": project["project_id"],
        "repository_id": repository["id"], "repository_locator": remote, "credential_profile": credential,
        "credential_handle": handle, "network_hosts": ["api.github.com", "github.com"],
        "target": {"base_reference": "refs/heads/" + branch, "candidate_reference_prefix": "refs/heads/octacity/delivery/"},
        "review": {"title": "OctaCity candidate", "summary": "", "draft": True}}
    target = triage._reference("github-draft-pr", digest=_digest("octacity.factory.delivery-policy.v1", draft))
    action = triage._reference("stand-delivery-publish", digest=plugin["digest"])
    receipt = flow_schemas["pull_request_receipt"]
    profile = {"identity": action, "outcome": {"key": "published", "kind": "success", "schema": receipt["reference"]},
        "receipt_schema": receipt, "adapter_root": runtime_root,
        "policies": [{"reference": target, "draft": draft, "input_directory": runtime_root + "/github/inputs",
                      "review_links": "github"}], "timeout_milliseconds": 60000, "termination_grace_milliseconds": 1000}
    _add(catalog.setdefault("delivery", []), lambda item: item["identity"], profile)
    _choice(project, action["identity"] + suffix, action, node_kind="trusted_action")
    _choice(project, "delivery-github-provider" + suffix, plugin)
    _add(project["references"], lambda item: (item["kind"], item["alias"]),
         {"kind": "secret_profile", "alias": credential, "reference": triage._reference(credential)})
    return root
