#!/usr/bin/env python3
"""Own the complete container and native lifecycle of the local stand."""

from __future__ import annotations

import argparse
from contextlib import nullcontext
from dataclasses import dataclass, field
import errno
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import time
import uuid
from typing import Any, Callable, Iterable, Sequence

import bootstrap_local_stand as bootstrapper
import build_local_stand_gateway as gateway_builder
import build_local_stand_server as server_builder
import build_pinned_minio as minio_builder
import configure_local_stand_agent as agent_configurator
import configure_local_stand_server as server_configurator
import init_local_stand as initializer
import factory_integrations as integration_configurator
import local_stand_lifecycle as lifecycle
import local_stand_delivery_archives as delivery_archives
import local_stand_installation_update as installation_update
import local_stand_state as state
import stage_local_stand_native as native_stager
import start_local_stand_agent as agent_starter
import stage_microsandbox_agentd as guest_runtime
from local_stand_build_inputs import (
    BuildSnapshot,
    LocalStandBuildError,
    stage_octacity_source,
    stage_octa_source,
    ui_toolchain,
    workspace_version,
)
from pinned_source_archive import SourceArchiveError
from verify_local_stand_inputs import GIT_SHA1


REPOSITORY = Path(__file__).resolve().parents[1]
COMPOSE_PATH = Path("compose.yaml")
FACTORY_COMPOSE_PATH = Path("deployment/local-stand/factory.compose.yaml")
INTEGRATIONS_COMPOSE_PATH = Path("deployment/local-stand/integrations.compose.yaml")
COMPOSE_YAML_PATHS = (COMPOSE_PATH, FACTORY_COMPOSE_PATH, INTEGRATIONS_COMPOSE_PATH)
FACTORY_MCP_PATH = Path("deployment/local-stand/factory-mcp.conf")
COMPOSE_INPUTS_DIRECTORY = "compose-inputs"
COMPOSE_ACTIVE_REVISION = "active-revision"
COMPOSE_LEGACY_SELECTION = "legacy-selection"
COMPOSE_LAST_ATTEMPT = "last-start-attempt"
COMPOSE_ATTEMPTS_DIRECTORY = "start-attempts"
COMPOSE_SUPERSEDED_SUFFIX = ".superseded"
COMPOSE_START_MARKER_SUFFIX = ".start-record-required"
MAX_COMPOSE_SELECTION_BYTES = 16 * 1024
MANIFEST = REPOSITORY / "deployment/local-stand/inputs.json"
ALLOWLIST = REPOSITORY / "deployment/local-stand/staging-allowlist.json"
AGENT_FIXTURE = REPOSITORY / "deployment/local-stand/fixtures/agent.toml.in"
SERVER_FIXTURE = REPOSITORY / "deployment/local-stand/fixtures/server.toml"
PROJECT_NAME = "octacity-local"
SERVER_IMAGE = "octacity/server:local"
GATEWAY_IMAGE = "octacity/gateway:local"
EXPECTED_SERVICES = frozenset({"postgres", "minio", "minio-init", "server", "gateway"})
LONG_RUNNING_SERVICES = EXPECTED_SERVICES - {"minio-init"}
RESET_CONFIRMATION = "DELETE-OCTACITY-LOCAL-STAND"
DEFAULT_HTTPS_PORT = initializer.GATEWAY_HTTPS_PORT
DEFAULT_COMPOSE_WAIT_SECONDS = 180
DEFAULT_COMMAND_TIMEOUT_SECONDS = 300
COMPOSE_IMAGE_PULL_TIMEOUT_SECONDS = 900
MAX_LOG_LINES = 10_000
MAX_LOG_TAIL_BYTES = 1024 * 1024
MAX_COMPOSE_OUTPUT_BYTES = 8 * 1024 * 1024
SHUTDOWN_GRACE_SECONDS = 30
SHUTDOWN_FORCE_SECONDS = 10


class LocalStandError(RuntimeError):
    """The complete stand could not be converged without weakening safety."""


class AmbiguousComposeLabels(LocalStandError):
    """Service labels cannot identify one active Compose selection."""


COMPOSE_RECOVERY_ERRORS = (LocalStandError, state.StateError, subprocess.SubprocessError, OSError, UnicodeError)


@dataclass
class ComposeLabels:
    files: set[str] = field(default_factory=set)
    running_files: set[str] = field(default_factory=set)


@dataclass(frozen=True)
class NativeInstallation:
    """The verified native input set selected for this repository revision."""

    path: Path
    manifest: dict[str, Any]
    snapshot: BuildSnapshot | None = None


def _validated_port(value: int) -> int:
    if isinstance(value, bool) or value != DEFAULT_HTTPS_PORT:
        raise LocalStandError(
            f"gateway HTTPS port must equal the shared service port {DEFAULT_HTTPS_PORT}"
        )
    return value


def _gateway_origin(https_port: int) -> str:
    _validated_port(https_port)
    return initializer.gateway_origin("octacity.localhost")


def _resolved_origin(arguments: argparse.Namespace) -> str:
    expected = _gateway_origin(arguments.https_port)
    if arguments.origin is not None and arguments.origin != expected:
        raise LocalStandError(
            f"management origin must match the published gateway origin {expected}"
        )
    return expected


def _compose_environment(root: Path, https_port: int) -> dict[str, str]:
    return {
        **os.environ,
        "OCTACITY_LOCAL_STAND_ROOT": str(root),
        "OCTACITY_LOCAL_STAND_HTTPS_PORT": str(_validated_port(https_port)),
    }


def _compose_inputs(root: Path, snapshot: BuildSnapshot | None, https_port: int) -> Path | None:
    """Keep the committed config and its bind source available after Compose exits."""
    if snapshot is None:
        return None
    files = (*COMPOSE_YAML_PATHS, FACTORY_MCP_PATH)
    parent = root / COMPOSE_INPUTS_DIRECTORY
    state.ensure_private_directory(parent)
    requires_explicit_files = _compose_history_requires_explicit_files(parent)
    # Startup can replace the active selection and remove the containers that supplied its labels.
    labels = {}
    errors = []
    try:
        labels = _compose_label_inventory(parent)
    except COMPOSE_RECOVERY_ERRORS as error:
        errors.append(str(error))
    observed, unavailable, label_errors = _observed_compose_files(root, parent, labels, requires_explicit_files)
    for selection in dict.fromkeys(unavailable):
        _remember_compose_attempt(root, selection)
    requires_explicit_files = requires_explicit_files or bool(unavailable)
    if requires_explicit_files:
        labels = _labels_with_compose_files(labels)
        _retain_unusable_compose_receipts(root)
    previous, recorded = None, False
    recovered_from_agent = False
    try:
        previous, recorded = _find_compose_files(root, labels=labels)
    except COMPOSE_RECOVERY_ERRORS as error:
        errors.append(str(error))
        try:
            revision = _installed_compose_revision(root)
            if revision is not None:
                # The installed Agent identifies files to retain for cleanup, even without an active receipt.
                directory = parent / revision
                _check_compose_source(parent, directory)
                previous = _configured_compose_files(root, directory)
                recovered_from_agent = True
        except COMPOSE_RECOVERY_ERRORS as fallback_error:
            errors.append(str(fallback_error))
    if requires_explicit_files and not recorded and previous not in observed:
        previous = None
    try:
        if previous is not None and not recorded:
            _validate_compose(root, https_port, previous)
    except COMPOSE_RECOVERY_ERRORS as error:
        previous = None
        errors.append(str(error))
    for error in dict.fromkeys((*errors, *label_errors)):
        print(f"Previous Compose input warning: {error}", file=sys.stderr)
    if previous is not None:
        observed.append(previous)
    for selection in dict.fromkeys(observed):
        _remember_compose_attempt(root, selection)
    if previous is not None and not recorded and not recovered_from_agent:
        _record_compose_files(root, previous, name=COMPOSE_LEGACY_SELECTION)
    target = parent / snapshot.revision
    state.publish_exclusive_private_file(_compose_start_marker(target), b"1\n")
    expected = {path: snapshot.read_bytes(snapshot.repository / path) for path in files}
    if not target.exists():
        with tempfile.TemporaryDirectory(prefix=".staging-", dir=parent) as temporary:
            staging = Path(temporary) / "compose"
            state.ensure_private_directory(staging)
            for path, contents in expected.items():
                destination = staging / path
                destination.parent.mkdir(parents=True, exist_ok=True)
                destination.write_bytes(contents)
                destination.chmod(state.PUBLIC_FILE_MODE)
            try:
                staging.rename(target)
            except OSError as error:
                if error.errno not in (errno.EEXIST, errno.ENOTEMPTY):
                    raise
    state.validate_private_directory(target)
    for path, contents in expected.items():
        installed = state.read_regular_file(target / path, "committed Compose input",
            max_bytes=len(contents), modes=frozenset({state.PUBLIC_FILE_MODE}))
        if installed != contents:
            raise LocalStandError(f"committed Compose input differs: {path}")
    return target


def _validate_compose(root: Path, https_port: int, compose_files: tuple[Path, ...]) -> None:
    _run_compose(root, https_port, ("config", "--quiet"), compose_files=compose_files)


def _prepare_compose_attempt(root: Path, https_port: int, files: tuple[Path, ...]) -> None:
    _validate_compose(root, https_port, files)
    # Registry latency must not consume the time reserved for container startup.
    try:
        _run_compose(root, https_port, ("pull", "--ignore-buildable"), compose_files=files,
                     timeout_seconds=COMPOSE_IMAGE_PULL_TIMEOUT_SECONDS)
    except (LocalStandError, subprocess.CalledProcessError) as error:
        raise LocalStandError(f"Compose image preparation failed: {error}") from error
    _remember_compose_attempt(root, files)


def _compose_record_contents(parent: Path, files: tuple[Path, ...]) -> bytes:
    directory = files[0].parent
    source = directory.name if directory.parent == parent else str(directory)
    contents = {
        "schema_version": 1,
        "source": source,
        "files": [path.relative_to(directory).as_posix() for path in files],
    }
    return (json.dumps(contents) + "\n").encode()


def _record_compose_files(root: Path, files: tuple[Path, ...], *, name: str = COMPOSE_ACTIVE_REVISION) -> None:
    parent = root / COMPOSE_INPUTS_DIRECTORY
    state.ensure_private_directory(parent)
    state.replace_private_file(parent / name, _compose_record_contents(parent, files))


def _remember_compose_attempt(root: Path, files: tuple[Path, ...]) -> None:
    _remember_compose_record(root, _compose_record_contents(root / COMPOSE_INPUTS_DIRECTORY, files))


def _remember_compose_record(root: Path, contents: bytes) -> None:
    parent = root / COMPOSE_INPUTS_DIRECTORY
    directory = parent / COMPOSE_ATTEMPTS_DIRECTORY
    state.ensure_private_directory(parent)
    state.ensure_private_directory(directory)
    # Retries with identical files share a record. Changed files or order keep a separate record.
    digest = hashlib.sha256(contents).hexdigest()
    state.replace_private_file(directory / f"{digest}.json", contents)


def _compose_attempt_records(parent: Path) -> list[Path]:
    directory = parent / COMPOSE_ATTEMPTS_DIRECTORY
    try:
        directory.lstat()
    except FileNotFoundError:
        return []
    state.validate_private_directory(directory)
    return sorted(path for path in directory.iterdir() if path.suffix in {".json", COMPOSE_SUPERSEDED_SUFFIX})


def _compose_history_requires_explicit_files(parent: Path) -> bool:
    active = parent / COMPOSE_ACTIVE_REVISION
    try:
        records = _compose_attempt_records(parent)
        for path in (active, parent / COMPOSE_LEGACY_SELECTION, parent / COMPOSE_LAST_ATTEMPT):
            try:
                path.lstat()
            except FileNotFoundError:
                continue
            records.append(path)
        for record in records:
            if record.suffix == COMPOSE_SUPERSEDED_SUFFIX:
                # This archive was previously incomplete. Keep inferred selections out of its history.
                return True
            contents = _read_compose_record(record)
            if record == active and GIT_SHA1.fullmatch(contents.rstrip(b"\n").decode("utf-8")):
                continue
            _read_compose_selection(parent, contents)
    except COMPOSE_RECOVERY_ERRORS:
        # A damaged history cannot establish that it is safe to publish inferred inputs.
        return True
    return False


def _retain_unusable_compose_receipts(root: Path) -> None:
    parent = root / COMPOSE_INPUTS_DIRECTORY
    for name in (COMPOSE_ACTIVE_REVISION, COMPOSE_LEGACY_SELECTION):
        receipt = parent / name
        if not (receipt.exists() or receipt.is_symlink()):
            continue
        contents = _read_compose_record(receipt, allow_empty=True)
        if name == COMPOSE_ACTIVE_REVISION and GIT_SHA1.fullmatch(contents.rstrip(b"\n").decode("utf-8", errors="replace")):
            continue
        try:
            _read_compose_selection(parent, contents)
        except COMPOSE_RECOVERY_ERRORS:
            # A new active revision can hide either receipt from later lookups.
            _remember_compose_record(root, contents)


def _read_compose_record(path: Path, *, allow_empty: bool = False) -> bytes:
    return state.read_regular_file(path, "Compose selection", max_bytes=MAX_COMPOSE_SELECTION_BYTES,
                                  modes=frozenset({state.PRIVATE_FILE_MODE}), allow_empty=allow_empty)


def _resolve_compose_files(root: Path, https_port: int) -> tuple[Path, ...] | None:
    files, recorded = _find_compose_files(root)
    if files is not None and not recorded:
        _validate_compose(root, https_port, files)
        if not _compose_history_requires_explicit_files(root / COMPOSE_INPUTS_DIRECTORY):
            _record_compose_files(root, files)
    return files


def _find_compose_files(
    root: Path, *, labels: dict[Path, ComposeLabels] | None = None,
    recover_saved_snapshot: bool = True,
) -> tuple[tuple[Path, ...] | None, bool]:
    """Recover the current Compose files without publishing an active revision."""
    if not root.is_dir():
        return None, False
    parent = root / COMPOSE_INPUTS_DIRECTORY
    if parent.exists() or parent.is_symlink():
        state.validate_private_directory(parent)
    receipt = parent / COMPOSE_ACTIVE_REVISION
    retained_revision = None
    if receipt.exists() or receipt.is_symlink():
        contents = _read_compose_record(receipt)
        revision = contents.rstrip(b"\n").decode("utf-8")
        if not GIT_SHA1.fullmatch(revision):
            return _read_compose_selection(parent, contents), True
        retained_revision = parent / revision

    if labels is None:
        labels = _compose_label_inventory(parent)
    files = _labelled_compose_files(root, parent, retained_revision, labels)
    if files is None:
        legacy = parent / COMPOSE_LEGACY_SELECTION
        if legacy.exists() or legacy.is_symlink():
            saved = _read_compose_selection(parent, _read_compose_record(legacy))
            if retained_revision is None or saved[0].parent == retained_revision:
                return saved, True
    if files is None and retained_revision is not None:
        files = _configured_compose_files(root, retained_revision)
    if files is not None:
        _check_compose_files_present(parent, files)
    elif recover_saved_snapshot:
        files = _legacy_saved_compose_files(root, parent)
    return files, False


def _read_compose_selection(parent: Path, contents: bytes) -> tuple[Path, ...]:
    files = _decode_compose_selection(parent, contents)
    _check_compose_files_present(parent, files)
    return files


def _decode_compose_selection(parent: Path, contents: bytes) -> tuple[Path, ...]:
    document = state.load_json_object(contents, "Compose selection")
    source, paths = document.get("source"), document.get("files")
    if (
        document.get("schema_version") != 1
        or not isinstance(source, str)
        or not isinstance(paths, list)
        or not all(isinstance(path, str) for path in paths)
    ):
        raise LocalStandError("Compose selection is invalid")
    if GIT_SHA1.fullmatch(source):
        directory = parent / source
    else:
        directory = Path(source)
        if not _is_compose_checkout(parent, directory):
            raise LocalStandError("Compose checkout is invalid")
    return _checked_compose_files(directory, tuple(directory / path for path in paths))


def _check_compose_files_present(parent: Path, files: tuple[Path, ...]) -> None:
    _check_compose_source(parent, files[0].parent)
    for path in files[1:]:
        if not path.is_file():
            raise LocalStandError(f"Compose overlay is absent or not a regular file: {path}")


def _check_compose_source(parent: Path, directory: Path) -> None:
    if directory.parent == parent:
        state.validate_private_directory(directory)
    if not _has_compose_file(directory):
        raise LocalStandError(f"Compose configuration is absent or not a regular file: {directory / COMPOSE_PATH}")


def _is_snapshot_directory(directory: Path) -> bool:
    return directory.parent.name == COMPOSE_INPUTS_DIRECTORY and GIT_SHA1.fullmatch(directory.name) is not None


def _compose_start_marker(directory: Path) -> Path:
    return directory.with_suffix(COMPOSE_START_MARKER_SUFFIX)


def _requires_compose_start_record(directory: Path) -> bool:
    marker = _compose_start_marker(directory)
    return marker.exists() or marker.is_symlink()


def _is_compose_checkout(parent: Path, directory: Path) -> bool:
    return (
        directory.is_absolute()
        and ".." not in directory.parts
        and not directory.is_relative_to(parent)
        and not _is_snapshot_directory(directory)
    )


def _compose_label_inventory(parent: Path) -> dict[Path, ComposeLabels]:
    inventory = _capture_docker(
        ["docker", "ps", "--all", "--filter", f"label=com.docker.compose.project={PROJECT_NAME}",
         "--filter", "label=com.docker.compose.service", "--filter", "label=com.docker.compose.oneoff=False", "--format",
         '{{.State}}\t{{json (.Label "com.docker.compose.service")}}\t'
         '{{json (.Label "com.docker.compose.project.working_dir")}}\t'
         '{{json (.Label "com.docker.compose.project.config_files")}}'],
        env=None, timeout_seconds=DEFAULT_COMMAND_TIMEOUT_SECONDS, check=True, description="Docker project inventory",
    )
    directories: dict[Path, ComposeLabels] = {}
    for row in inventory.stdout.splitlines():
        try:
            phase, service_label, directory_label, files_label = row.split("\t", 3)
            service = json.loads(service_label)
            directory = json.loads(directory_label)
            files = json.loads(files_label)
        except ValueError as error:
            raise LocalStandError("Docker returned a malformed Compose project inventory") from error
        if not isinstance(service, str) or service not in EXPECTED_SERVICES or not isinstance(directory, str):
            continue
        if not isinstance(files, str):
            raise LocalStandError("Docker returned a malformed Compose project inventory")
        candidate = Path(directory)
        own_snapshot = candidate.parent == parent and _is_snapshot_directory(candidate)
        if not own_snapshot and not _is_compose_checkout(parent, candidate):
            continue
        labels = directories.setdefault(candidate, ComposeLabels())
        labels.files.add(files)
        if phase in ("running", "restarting", "paused"):
            labels.running_files.add(files)
    return directories


def _labels_with_compose_files(inventory: dict[Path, ComposeLabels]) -> dict[Path, ComposeLabels]:
    # A working directory alone does not confirm the ordered list of Compose files.
    return {
        path: ComposeLabels(label.files - {""}, label.running_files - {""})
        for path, label in inventory.items() if any(label.files)
    }


def _labelled_compose_files(
    root: Path, parent: Path, retained_revision: Path | None, inventory: dict[Path, ComposeLabels],
) -> tuple[Path, ...] | None:
    existing, running = {}, {}
    for candidate, labels in inventory.items():
        if retained_revision is not None and candidate != retained_revision:
            continue
        if retained_revision is None and candidate.parent == parent and _requires_compose_start_record(candidate):
            continue
        existing[candidate] = labels.files
        if labels.running_files:
            running[candidate] = labels.running_files
    preferred = running or existing
    if len(preferred) > 1:
        raise AmbiguousComposeLabels("Docker services refer to multiple Compose directories")
    if preferred:
        directory, labels = next(iter(preferred.items()))
        observed = [_parse_compose_file_label(root, directory, label) for label in labels - {""} or {""}]
        # Compose keeps the old labels of services it reuses after adding an overlay.
        selected = max(observed, key=len)
        if any(tuple(path for path in selected if path in older) != older for older in observed):
            raise AmbiguousComposeLabels("Docker services refer to incompatible Compose file lists")
        return selected
    return None


def _parse_compose_file_label(root: Path, directory: Path, label: str) -> tuple[Path, ...]:
    if not label:
        return _configured_compose_files(root, directory)
    # Compose joins absolute paths with commas. A checkout path can itself contain commas.
    base, *overlays = label.split(f",{directory}{os.sep}")
    paths = (Path(base), *(directory / path for path in overlays))
    return _checked_compose_files(directory, paths)


def _observed_compose_files(
    root: Path, parent: Path, labels: dict[Path, ComposeLabels], requires_explicit_files: bool,
) -> tuple[list[tuple[Path, ...]], list[tuple[Path, ...]], list[str]]:
    selections = []
    unavailable = []
    errors = []
    exact = [
        (directory, label) for directory, observed in labels.items() for label in sorted(observed.files - {""})
    ]
    inferred = [(directory, "") for directory, observed in labels.items() if not any(observed.files)]
    for from_labels, sources in ((True, exact), (False, inferred)):
        if not from_labels and (requires_explicit_files or unavailable):
            break
        for directory, label in sources:
            try:
                files = _parse_compose_file_label(root, directory, label)
            except COMPOSE_RECOVERY_ERRORS as error:
                errors.append(str(error))
                continue
            try:
                _check_compose_files_present(parent, files)
            except COMPOSE_RECOVERY_ERRORS as error:
                errors.append(str(error))
                if from_labels:
                    unavailable.append(files)
            else:
                selections.append(files)
    return selections, unavailable, errors


def _legacy_saved_compose_files(root: Path, parent: Path) -> tuple[Path, ...] | None:
    if not parent.is_dir():
        return None
    candidates = [path for path in parent.iterdir() if GIT_SHA1.fullmatch(path.name)
                  and not path.is_symlink() and not _requires_compose_start_record(path)
                  and _has_compose_file(path)]
    try:
        revision = _installed_compose_revision(root)
    except state.StateError:
        # A pre-receipt installation may have no usable Agent configuration.
        revision = None
    if revision is not None and parent / revision in candidates:
        selected = parent / revision
    elif len(candidates) == 1:
        selected = candidates[0]
    else:
        return None
    state.validate_private_directory(selected)
    return _configured_compose_files(root, selected)


def _checked_compose_files(directory: Path, files: tuple[Path, ...]) -> tuple[Path, ...]:
    allowed = {directory / path for path in COMPOSE_YAML_PATHS}
    if (
        not files
        or files[0] != directory / COMPOSE_PATH
        or len(set(files)) != len(files)
        or not allowed.issuperset(files)
    ):
        raise LocalStandError(f"unrecognized Compose file list for {directory}")
    return files


def _has_compose_file(directory: Path) -> bool:
    source = directory / COMPOSE_PATH
    return source.is_file() and not source.is_symlink()


def _installed_compose_revision(root: Path) -> str | None:
    """Recover the snapshot of stands installed before the Compose receipt existed."""
    installation = installation_update.installed_native_installation(root)
    if installation is None or installation.parent != root / "native-installations":
        return None
    manifest = installation / "installation-manifest.json"
    if not (manifest.exists() or manifest.is_symlink()):
        return None
    state.validate_private_directory(installation.parent)
    state.validate_private_directory(installation)
    description = "native installation manifest"
    contents = state.read_regular_file(manifest, description, max_bytes=agent_configurator.MAX_MANIFEST_BYTES,
        modes=frozenset({state.PRIVATE_FILE_MODE, state.PUBLIC_FILE_MODE}))
    revision = state.load_json_object(contents, description).get("agent_revision")
    return revision if isinstance(revision, str) and GIT_SHA1.fullmatch(revision) else None


def _configured_compose_files(root: Path, directory: Path) -> tuple[Path, ...]:
    files = [directory / COMPOSE_PATH]
    profile = root / "config/server/factory-profiles.json"
    integration = root / "config/integrations/server.toml"
    try:
        if profile.exists() or profile.is_symlink():
            state.read_regular_file(
                profile, "installed Factory profile catalog",
                max_bytes=server_configurator.MAX_FACTORY_PROFILE_BYTES,
                modes=frozenset({state.PRIVATE_FILE_MODE}),
            )
            files.append(directory / FACTORY_COMPOSE_PATH)
        if integration.exists() or integration.is_symlink():
            state.read_regular_file(integration, "installed integration server configuration", max_bytes=65536,
                                    modes=frozenset({state.PRIVATE_FILE_MODE}))
            files.append(directory / INTEGRATIONS_COMPOSE_PATH)
    except state.StateError as error:
        raise LocalStandError(str(error)) from error
    return tuple(files)


def _compose_command(root: Path, *arguments: str, compose_files: tuple[Path, ...] | None = None) -> list[str]:
    command = ["docker", "compose", "--project-name", PROJECT_NAME]
    for path in compose_files or _configured_compose_files(root, REPOSITORY):
        command.extend(("--file", str(path)))
    command.extend(arguments)
    return command


def _capture_docker(command: list[str], *, env: dict[str, str] | None, timeout_seconds: float,
                    check: bool, description: str) -> subprocess.CompletedProcess[str]:
    with tempfile.TemporaryFile() as stdout, tempfile.TemporaryFile() as stderr:
        result = subprocess.run(command, check=False, stdout=stdout, stderr=stderr,
                                env=env, timeout=timeout_seconds)
        for stream in (stdout, stderr):
            if stream.tell() > MAX_COMPOSE_OUTPUT_BYTES:
                raise LocalStandError(f"{description} output exceeded {MAX_COMPOSE_OUTPUT_BYTES} bytes")
            stream.seek(0)
        completed = subprocess.CompletedProcess(result.args, result.returncode,
            stdout.read().decode("utf-8", errors="replace"), stderr.read().decode("utf-8", errors="replace"))
    if check and completed.returncode != 0:
        raise subprocess.CalledProcessError(completed.returncode, completed.args, completed.stdout, completed.stderr)
    return completed


def _run_compose(
    root: Path,
    https_port: int,
    arguments: Sequence[str],
    *,
    compose_files: tuple[Path, ...] | None = None,
    capture_output: bool = False,
    check: bool = True,
    timeout_seconds: float = DEFAULT_COMMAND_TIMEOUT_SECONDS,
    model: str | None = None,
) -> subprocess.CompletedProcess[str]:
    try:
        files = compose_files or _resolve_compose_files(root, https_port)
        if model is None:
            command = _compose_command(root, *arguments, compose_files=files)
            stdin = {}
        else:
            command = _compose_command(root, "--env-file", os.devnull, "--project-directory",
                                       str(files[0].parent), *arguments, compose_files=(Path("-"),))
            stdin = {"input": model}
        environment = _compose_environment(root, https_port)
        if not capture_output:
            return subprocess.run(
                command,
                check=check,
                text=True,
                env=environment,
                timeout=timeout_seconds,
                **stdin,
            )
        return _capture_docker(command, env=environment, timeout_seconds=timeout_seconds,
                               check=check, description="Compose")
    except FileNotFoundError as cause:
        raise LocalStandError(
            "Docker-compatible CLI is unavailable; start OrbStack and install its docker CLI"
        ) from cause
    except subprocess.TimeoutExpired as cause:
        raise LocalStandError(f"Compose command exceeded {cause.timeout:g} seconds") from cause


def _prepare_native_installation(root: Path, *, github_token: str | None = None) -> NativeInstallation:
    native_stager.require_native_host()
    snapshot = BuildSnapshot.capture(REPOSITORY)
    revision = snapshot.revision
    document, entries = native_stager.load_policy(
        MANIFEST,
        ALLOWLIST,
        REPOSITORY,
        revision,
        read_text=snapshot.read_text,
    )
    cache_root = root / "native-inputs"
    install_root = root / "native-installations"
    with state.private_umask():
        state.ensure_private_directory(cache_root)
        state.ensure_private_directory(install_root)
    inputs = cache_root / native_stager.input_set_name(document, revision)
    native_stager.prepare_inputs(inputs, document, entries, revision, REPOSITORY,
        github_token=github_token)
    installation = install_root / native_stager.installation_name(document, revision)
    repair = REPOSITORY / guest_runtime.REPAIR_POLICY
    with snapshot.materialize(AGENT_FIXTURE, repair) as staged:
        guest = guest_runtime.stage_repaired_agentd(
            "aarch64", cache_root / "microsandbox-agentd-v1/agentd-aarch64",
            policy_root=staged / guest_runtime.REPAIR_POLICY,
        )
        installation = native_stager.install_native_bundle(
            inputs, installation, document, entries, revision,
            staged / AGENT_FIXTURE.relative_to(REPOSITORY), guest_agent=guest,
        )
    return NativeInstallation(installation, document, snapshot)


def _image_contract_holds(check: Callable[[], None]) -> bool:
    try:
        check()
    except (OSError, subprocess.CalledProcessError, LocalStandBuildError):
        return False
    return True


def _build_images(native: NativeInstallation) -> None:
    """Reuse verified images or stage each shared source context exactly once."""

    snapshot = native.snapshot or BuildSnapshot.capture(REPOSITORY)
    repository, revision = snapshot.repository, snapshot.revision
    document = native.manifest
    version = workspace_version(repository, read_text=snapshot.read_text)
    node_version, pnpm_version = ui_toolchain(repository, read_text=snapshot.read_text)
    with snapshot.materialize(SERVER_FIXTURE) as staged:
        fixture = staged / SERVER_FIXTURE.relative_to(repository)
        server_current = _image_contract_holds(
            lambda: server_builder.verify_image(SERVER_IMAGE, fixture, version, revision)
        )
        gateway_current = _image_contract_holds(
            lambda: gateway_builder.verify_image(GATEWAY_IMAGE, version, revision, node_version, pnpm_version)
        )
        if not server_current or not gateway_current:
            with tempfile.TemporaryDirectory(prefix="octacity-build-sources-") as temporary:
                sources = Path(temporary)
                octa_source = sources / "octa"
                octacity_source = sources / "octacity"
                stage_octa_source(document, octa_source)
                stage_octacity_source(repository, octacity_source, revision)
                if not server_current:
                    server_builder.build_staged(SERVER_IMAGE, document, fixture, octa_source, octacity_source, revision)
                if not gateway_current:
                    gateway_builder.build_staged(GATEWAY_IMAGE, document, octa_source, octacity_source, revision)

    minio_images = {
        target: minio_builder.local_image_name(native.manifest, target)
        for target in ("minio", "mc")
    }
    missing = {
        target: image
        for target, image in minio_images.items()
        if not minio_builder.image_is_current(document, target, image, "arm64")
    }
    if missing:
        policy = MANIFEST.parent
        dockerfile = policy / minio_builder.DOCKERFILE.name
        initializer_file = policy / minio_builder.OBJECT_STORE_INITIALIZER.name
        with snapshot.materialize(MANIFEST, dockerfile, initializer_file) as staged:
            minio_builder.build_targets(staged / MANIFEST.relative_to(repository), missing, "arm64",
                dockerfile=staged / dockerfile.relative_to(repository),
                initializer=staged / initializer_file.relative_to(repository))


def _shutdown_agent(owner: lifecycle.LifecycleState) -> lifecycle.ShutdownDisposition:
    names = [agent_starter.AGENT_PROCESS_NAME]
    if (owner.root / "agent-validation/worker.json").exists():
        names.insert(0, "validation-agent")
    result = lifecycle.ShutdownDisposition.ALREADY_STOPPED
    errors = []
    for name in names:
        try:
            result = owner.shutdown(name, graceful_timeout_seconds=SHUTDOWN_GRACE_SECONDS,
                                    forced_timeout_seconds=SHUTDOWN_FORCE_SECONDS)
        except Exception as error:
            errors.append(f"{name}: {error}")
    if errors:
        raise LocalStandError("Agent shutdown failed: " + "; ".join(errors))
    return result


def _compose_down(root: Path, https_port: int, *, remove_volumes: bool,
                  compose_files: tuple[Path, ...] | None = None,
                  repair_compose_root: Path | None = None) -> None:
    errors = []
    if compose_files is not None:
        selections = (compose_files,)
    else:
        selections, errors = _compose_cleanup_selections(root)
        if repair_compose_root is not None:
            selections = _repair_compose_cleanup(root, https_port, repair_compose_root, selections, errors)
            errors = []
        if not selections and not errors:
            selections = (_configured_compose_files(root, REPOSITORY),)
    _run_compose_down(root, https_port, ((files, remove_volumes) for files in selections), errors)


def _run_compose_down(root: Path, https_port: int,
                      selections: Iterable[tuple[tuple[Path, ...], bool]], errors: list[str],
                      *, models: dict[tuple[Path, ...], str] | None = None) -> None:
    for files, remove_volumes in selections:
        arguments = ["down"]
        if remove_volumes:
            arguments.append("--volumes")
        arguments.extend(("--remove-orphans", "--timeout", str(SHUTDOWN_GRACE_SECONDS)))
        try:
            _run_compose(root, https_port, arguments, compose_files=files,
                         timeout_seconds=SHUTDOWN_GRACE_SECONDS + 30, model=models[files] if models else None)
        except COMPOSE_RECOVERY_ERRORS as error:
            errors.append(f"{files[0]}: {error}")
    if errors:
        raise LocalStandError("; ".join(errors))


def _repair_compose_cleanup(
    root: Path, https_port: int, repair_root: Path, selections: tuple[tuple[Path, ...], ...], errors: list[str],
) -> tuple[tuple[Path, ...], ...]:
    # Check YAML before stopping Compose so an actual Docker shutdown error still aborts the update.
    valid = []
    for files in selections:
        try:
            _validate_compose(root, https_port, files)
        except COMPOSE_RECOVERY_ERRORS as error:
            errors.append(f"{files[0]}: {error}")
        else:
            valid.append(files)
    if errors:
        print("Stopping Compose with the new snapshot because previous inputs are unusable: " + "; ".join(errors),
              file=sys.stderr)
    if errors or not valid:
        repair_files = _configured_compose_files(root, repair_root)
        if repair_files not in valid:
            _validate_compose(root, https_port, repair_files)
            valid.append(repair_files)
    return tuple(valid)


def _compose_cleanup_selections(root: Path, *, remember: bool = True) -> tuple[tuple[tuple[Path, ...], ...], list[str]]:
    parent = root / COMPOSE_INPUTS_DIRECTORY
    if not root.is_dir():
        return (), []
    if parent.exists() or parent.is_symlink():
        state.validate_private_directory(parent)
    receipt = parent / COMPOSE_LAST_ATTEMPT
    records = [receipt] if receipt.exists() or receipt.is_symlink() else []
    errors = []
    try:
        records.extend(_compose_attempt_records(parent))
    except COMPOSE_RECOVERY_ERRORS as error:
        errors.append(str(error))
    selections = {}
    for record in records:
        try:
            files = _read_compose_selection(parent, _read_compose_record(record))
            selections[files] = None
        except COMPOSE_RECOVERY_ERRORS as error:
            errors.append(f"{record}: {error}")
    labels = {}
    try:
        labels = _compose_label_inventory(parent)
    except COMPOSE_RECOVERY_ERRORS as error:
        errors.append(f"Reading Compose service labels: {error}")
    requires_explicit_files = _compose_history_requires_explicit_files(parent)
    observed, unavailable, label_errors = _observed_compose_files(root, parent, labels, requires_explicit_files)
    errors.extend(f"Recovering Compose files from labels: {error}" for error in label_errors)
    requires_explicit_files = requires_explicit_files or bool(unavailable)
    if requires_explicit_files:
        labels = _labels_with_compose_files(labels)
    active, recorded = None, False
    try:
        active, recorded = _find_compose_files(root, labels=labels, recover_saved_snapshot=False)
    except AmbiguousComposeLabels:
        # Cleanup uses each file list independently and does not have to identify the active one.
        pass
    except COMPOSE_RECOVERY_ERRORS as error:
        errors.append(f"Active Compose revision: {error}")
    for files in dict.fromkeys((*observed, *unavailable)):
        if files not in selections:
            try:
                if remember:
                    _remember_compose_attempt(root, files)
                if files not in unavailable:
                    selections[files] = None
            except COMPOSE_RECOVERY_ERRORS as error:
                errors.append(f"Saving Compose files for {files[0]}: {error}")
    try:
        if requires_explicit_files and not recorded and active not in selections:
            active = None
        if active is not None and not recorded and remember:
            _record_compose_files(root, active, name=COMPOSE_LEGACY_SELECTION)
        if active is None and not selections and not errors and not requires_explicit_files:
            active = _legacy_saved_compose_files(root, parent)
        if active is not None and active not in selections:
            if not recorded and remember:
                _remember_compose_attempt(root, active)
            selections[active] = None
    except COMPOSE_RECOVERY_ERRORS as error:
        errors.append(f"Recovering Compose files for cleanup: {error}")
    return tuple(selections), errors


def _stop_halves(
    owner: lifecycle.LifecycleState | None,
    stop_compose: Callable[[], None],
    *,
    stop_compose_on_agent_failure: Callable[[], None] | None = None,
) -> lifecycle.ShutdownDisposition:
    """Attempt both lifecycle shutdowns and report every failure together."""

    disposition = lifecycle.ShutdownDisposition.ALREADY_STOPPED
    errors: list[str] = []
    if owner is not None:
        try:
            disposition = _shutdown_agent(owner)
        except Exception as cause:
            errors.append(f"Agent shutdown failed: {cause}")
            if stop_compose_on_agent_failure is not None:
                stop_compose = stop_compose_on_agent_failure
    try:
        stop_compose()
    except Exception as cause:
        errors.append(f"Compose shutdown failed: {cause}")
    if errors:
        raise LocalStandError("; ".join(errors))
    return disposition


def _save_startup_logs(root: Path, https_port: int, *, compose_files: tuple[Path, ...] | None = None) -> Path:
    """Retain bounded private container diagnostics before startup cleanup."""
    result = _run_compose(root, https_port, ("logs", "--no-color", "--tail", "200"),
        compose_files=compose_files, capture_output=True, check=False, timeout_seconds=10)
    directory = root / "logs"
    state.ensure_private_directory(directory)
    destination = directory / "compose-startup.log"
    _read_log_tail(destination)  # Validate an existing owned log before replacement.
    state.replace_private_file(destination, (result.stdout + result.stderr).encode("utf-8")[-MAX_LOG_TAIL_BYTES:])
    return destination


def up(arguments: argparse.Namespace, *, before_agent: Callable[[], None] | None = None,
       expected_configuration: installation_update.ConfigurationIdentity | None = None,
       native: NativeInstallation | None = None) -> dict[str, object]:
    """Start the stack and finish optional Project preparation inside startup recovery."""
    if arguments.update_factory_installation and (arguments.factory_profiles is None or arguments.factory_agent_profile is None):
        raise LocalStandError("--update-factory-installation requires --factory-profiles and --factory-agent-profile")
    if (arguments.factory_signal_connectors is not None or arguments.factory_delivery_bundle is not None or arguments.factory_runtime_bundle is not None or arguments.factory_issue_mcp_readers is not None) and arguments.factory_profiles is None:
        raise LocalStandError("Factory connectors require an explicit Factory profile")
    if arguments.factory_issue_mcp_readers is not None:
        server_configurator.preflight_issue_mcp_readers(arguments.factory_issue_mcp_readers)
    root = state.resolve_safe_root(arguments.root, REPOSITORY, Path.home())
    import local_stand_rust_caches
    import local_stand_test_environments
    local_stand_rust_caches.reclaim_rust_caches(REPOSITORY)
    local_stand_test_environments.reclaim_test_caches()
    origin = _resolved_origin(arguments)
    installed_agent_profile = root / "config/factory-agent-profile.toml"
    if arguments.factory_agent_profile is None and (installed_agent_profile.exists() or installed_agent_profile.is_symlink()):
        raise LocalStandError("Factory Agent is already installed; supply --factory-agent-profile or reset the disposable stand")
    if arguments.factory_agent_profile is not None:
        try:
            agent_configurator.read_factory_agent_profile(arguments.factory_agent_profile)
        except agent_configurator.AgentConfigurationError as error:
            raise LocalStandError(str(error)) from error
    initializer.initialize(root, repository=REPOSITORY, openssl=arguments.openssl)
    with lifecycle.LifecycleState(root) as owner:
        native = native or _prepare_native_installation(root)
        compose_root = _compose_inputs(root, native.snapshot, arguments.https_port)
        factory_inputs = {
            name: getattr(arguments, name) for name in (
                "factory_profiles", "factory_runtime_bundle", "factory_delivery_bundle",
                "factory_signal_connectors", "factory_issue_mcp_readers", "vcs_integrations",
            )
        }
        previous_native = (
            installation_update.installed_native_installation(root)
            if arguments.factory_profiles is not None and arguments.factory_agent_profile is not None
            else None
        )
        native_changed = previous_native is not None and previous_native.resolve() != native.path.resolve()
        update_installation = arguments.update_factory_installation or native_changed
        if native_changed and not arguments.update_factory_installation:
            # Rebinding verified native paths does not authorize a new catalog
            # or policy. Ordinary rebuilds must retain the installed authority.
            agent_configurator.preflight_factory_agent_profile(root, native.path, arguments.factory_agent_profile,
                                                               snapshot=native.snapshot)
            server_configurator.generate_server_configuration(
                root, previous_native, repository=REPOSITORY, openssl=arguments.openssl, **factory_inputs,
            )
        update = nullcontext()
        if update_installation:
            def preflight(staging: Path) -> None:
                _build_images(native)
                installation_update.validate_factory_installation(staging, SERVER_IMAGE)

            update = installation_update.factory_installation_update(
                root, native.path, owner=owner,
                factory_agent_profile=arguments.factory_agent_profile,
                **factory_inputs,
                openssl=arguments.openssl, preflight=preflight, expected_configuration=expected_configuration,
                snapshot=native.snapshot,
                stop=lambda: _stop_halves(owner, lambda: _compose_down(
                    root, arguments.https_port, remove_volumes=False, repair_compose_root=compose_root,
                )),
            )
        with update:
            if not update_installation:
                if arguments.factory_agent_profile is not None:
                    try:
                        agent_configurator.preflight_factory_agent_profile(root, native.path, arguments.factory_agent_profile,
                                                                           snapshot=native.snapshot)
                    except agent_configurator.AgentConfigurationError as error:
                        raise LocalStandError(str(error)) from error
                server_configurator.generate_server_configuration(
                    root,
                    native.path,
                    repository=REPOSITORY,
                    openssl=arguments.openssl,
                    **factory_inputs,
                )
                _build_images(native)
                if arguments.factory_profiles is not None:
                    installation_update.validate_factory_installation(root, SERVER_IMAGE)
            if arguments.github_repository is not None:
                try:
                    integration_configurator.install_repository(root, arguments.github_repository)
                except ValueError as error:
                    raise LocalStandError(str(error)) from error
            compose_files = _configured_compose_files(root, compose_root or REPOSITORY)
            _prepare_compose_attempt(root, arguments.https_port, compose_files)
            try:
                _run_compose(
                    root,
                    arguments.https_port,
                    (
                        "up",
                        "--build",
                        "--pull",
                        "never",
                        "--detach",
                        "--wait",
                        "--wait-timeout",
                        str(arguments.compose_wait_seconds),
                        "--remove-orphans",
                    ),
                    compose_files=compose_files,
                    timeout_seconds=arguments.compose_wait_seconds + 60,
                )
                bootstrap_result = bootstrapper.bootstrap(
                    root,
                    origin=origin,
                    lifecycle_state=owner,
                    repository=REPOSITORY,
                )
                if before_agent is not None:
                    before_agent()
                agent_result = agent_starter.start_agent(
                    root,
                    native.path,
                    origin=origin,
                    lifecycle_state=owner,
                    repository=REPOSITORY,
                    openssl=arguments.openssl,
                    startup_timeout_seconds=arguments.agent_wait_seconds,
                    factory_agent_profile=arguments.factory_agent_profile,
                    snapshot=native.snapshot,
                )
                _record_compose_files(root, compose_files)
            except BaseException as cause:
                try:
                    saved = _save_startup_logs(root, arguments.https_port, compose_files=compose_files)
                    print(f"Startup diagnostics saved to {saved}", file=sys.stderr)
                except Exception:
                    print("Startup diagnostics could not be retained", file=sys.stderr)
                try:
                    _stop_halves(owner, lambda: _compose_down(
                        root, arguments.https_port, remove_volumes=False, compose_files=compose_files,
                    ))
                except LocalStandError as cleanup_error:
                    raise LocalStandError(
                        f"stand startup failed ({cause}); cleanup also failed: {cleanup_error}"
                    ) from cause
                raise
    return {
        "schema_version": 1,
        "state": "running",
        "root": str(root),
        "url": origin,
        "bootstrap": bootstrap_result.state,
        "agent": agent_result.state,
        "agent_pid": agent_result.pid,
    }


def _with_optional_lifecycle(root: Path) -> lifecycle.LifecycleState | None:
    if not root.exists() and not root.is_symlink():
        return None
    state.validate_private_directory(root)
    return lifecycle.LifecycleState(root)


def _down(arguments: argparse.Namespace) -> dict[str, object]:
    root = state.resolve_safe_root(arguments.root, REPOSITORY, Path.home())
    owner = _with_optional_lifecycle(root)
    with owner if owner is not None else nullcontext():
        disposition = _stop_halves(owner, lambda: _compose_down(root, arguments.https_port, remove_volumes=False))
    return {
        "schema_version": 1,
        "state": "stopped",
        "agent": disposition.value,
        "durable_state_preserved": True,
    }


def _compose_state(root: Path, https_port: int) -> tuple[set[str], set[str], set[str]]:
    result = _run_compose(
        root, https_port, ("ps", "--all", "--format", "json"), capture_output=True
    )
    output = result.stdout
    if not output.strip():
        return set(), set(), set()
    decoder = json.JSONDecoder()
    documents: list[object] = []
    cursor = 0
    try:
        while cursor < len(output):
            while cursor < len(output) and output[cursor].isspace():
                cursor += 1
            if cursor == len(output):
                break
            document, cursor = decoder.raw_decode(output, cursor)
            documents.append(document)
    except json.JSONDecodeError as cause:
        raise LocalStandError("Compose returned malformed service state") from cause
    rows = (
        documents[0]
        if len(documents) == 1 and isinstance(documents[0], list)
        else documents
    )
    if any(not isinstance(row, dict) for row in rows):
        raise LocalStandError("Compose returned malformed service state")
    present = {str(row.get("Service", "")) for row in rows if row.get("Service")}
    running = {
        str(row["Service"])
        for row in rows
        if row.get("Service") and row.get("State") == "running"
    }
    healthy = {
        str(row["Service"])
        for row in rows
        if row.get("Service") and row.get("Health") == "healthy"
    }
    return present, running, healthy


def _agent_is_registered(root: Path, https_port: int) -> bool:
    client = bootstrapper.management_client(
        root,
        origin=_gateway_origin(https_port),
        retry=bootstrapper.RetryPolicy(
            attempts=1,
            timeout_seconds=agent_starter.REGISTRATION_REQUEST_TIMEOUT_SECONDS,
            initial_delay_seconds=0,
            maximum_delay_seconds=0,
        ),
    )
    return agent_starter.RegistrationObserver(client, None).registered(
        agent_starter.REGISTRATION_REQUEST_TIMEOUT_SECONDS
    )


def _status(arguments: argparse.Namespace) -> dict[str, object]:
    root = state.resolve_safe_root(arguments.root, REPOSITORY, Path.home())
    owner = _with_optional_lifecycle(root)
    if owner is None:
        present, running, healthy = _compose_state(root, arguments.https_port)
        agent_state = "stopped"
        registered = False
    else:
        with owner:
            present, running, healthy = _compose_state(root, arguments.https_port)
            disposition = owner.reconcile_before_start(agent_starter.AGENT_PROCESS_NAME)
            agent_state = (
                "running"
                if disposition is lifecycle.StartDisposition.ALREADY_RUNNING
                else "stopped"
            )
            registered = agent_state == "running" and _agent_is_registered(
                root, arguments.https_port
            )
    complete = (
        EXPECTED_SERVICES <= present
        and LONG_RUNNING_SERVICES <= running
        and LONG_RUNNING_SERVICES <= healthy
    )
    if complete and agent_state == "running" and registered:
        overall = "running"
    elif not present and not running and agent_state == "stopped":
        overall = "stopped"
    else:
        overall = "partial"
    return {
        "schema_version": 1,
        "state": overall,
        "agent": agent_state,
        "agent_registered": registered,
        "compose": {
            "present": sorted(present),
            "running": sorted(running),
            "healthy": sorted(healthy),
        },
    }


def _read_log_tail(path: Path) -> str:
    flags = os.O_RDONLY
    if hasattr(os, "O_CLOEXEC"):
        flags |= os.O_CLOEXEC
    if hasattr(os, "O_NOFOLLOW"):
        flags |= os.O_NOFOLLOW
    try:
        descriptor = os.open(path, flags)
    except FileNotFoundError:
        return ""
    try:
        metadata = os.fstat(descriptor)
        if (
            not stat.S_ISREG(metadata.st_mode)
            or metadata.st_uid != state.current_uid()
            or metadata.st_nlink != 1
            or stat.S_IMODE(metadata.st_mode) != state.PRIVATE_FILE_MODE
        ):
            raise LocalStandError(f"unsafe local stand log: {path}")
        offset = max(0, metadata.st_size - MAX_LOG_TAIL_BYTES)
        os.lseek(descriptor, offset, os.SEEK_SET)
        contents = os.read(descriptor, MAX_LOG_TAIL_BYTES)
        current = os.fstat(descriptor)
        if (metadata.st_dev, metadata.st_ino) != (current.st_dev, current.st_ino):
            raise LocalStandError(f"local stand log identity changed while reading: {path}")
        return contents.decode("utf-8", errors="replace")
    finally:
        os.close(descriptor)


def _logs(arguments: argparse.Namespace) -> dict[str, object]:
    if not 1 <= arguments.tail <= MAX_LOG_LINES:
        raise LocalStandError(f"log tail must be between 1 and {MAX_LOG_LINES}")
    root = state.resolve_safe_root(arguments.root, REPOSITORY, Path.home())
    owner = _with_optional_lifecycle(root)
    native_logs: list[str] = []
    native_contents: list[tuple[str, str]] = []
    startup_contents = ""

    def collect() -> subprocess.CompletedProcess[str]:
        nonlocal startup_contents
        result = _run_compose(
            root,
            arguments.https_port,
            ("logs", "--no-color", "--tail", str(arguments.tail)),
            capture_output=True,
            check=False,
            timeout_seconds=60,
        )
        if owner is not None:
            for name in (agent_starter.AGENT_PROCESS_NAME, "microsandbox-preflight"):
                contents = _read_log_tail(owner.log_path(name))
                if contents:
                    contents = "".join(contents.splitlines(keepends=True)[-arguments.tail :])
                    native_logs.append(name)
                    native_contents.append((name, contents))
            startup_contents = "".join(_read_log_tail(owner.log_path("compose-startup"))
                .splitlines(keepends=True)[-arguments.tail:])
        return result

    sys.stdout.write("== Compose services ==\n")
    if owner is None:
        result = collect()
    else:
        with owner:
            result = collect()
    sys.stdout.write(result.stdout)
    if result.stderr:
        sys.stderr.write(result.stderr)
    if startup_contents:
        sys.stdout.write(f"\n== Last failed Compose startup ==\n{startup_contents}")
    for name, contents in native_contents:
        sys.stdout.write(f"\n== Native {name} ==\n{contents}")
        if not contents.endswith("\n"):
            sys.stdout.write("\n")
    if result.returncode != 0:
        raise LocalStandError(f"Compose logs failed with status {result.returncode}")
    return {
        "schema_version": 1,
        "compose": "shown",
        "native": native_logs,
        "tail": arguments.tail,
    }


def _removable_compose_volumes(external: set[str]) -> list[str]:
    result = _reset_docker_volumes("ls", "--quiet",
        "--filter", f"label=com.docker.compose.project={PROJECT_NAME}",
        "--filter", "label=com.docker.compose.volume")
    return sorted(set(result.splitlines()) - external)


def _configured_compose_volumes(root: Path, https_port: int,
                                files: tuple[Path, ...]) -> tuple[str, set[str], set[str]]:
    result = _run_compose(root, https_port, ("--all-resources", "config", "--format", "json"),
                          compose_files=files, capture_output=True)
    model = state.load_json_object(result.stdout.encode(), "effective Compose configuration")
    services = model.get("services", {})
    if not isinstance(services, dict) or any(not isinstance(service, dict) for service in services.values()):
        raise LocalStandError("invalid services in effective Compose configuration")
    for service in services.values():
        # Compose already selected the active services and merged their label files.
        service.pop("profiles", None)
        service.pop("label_file", None)
        dependencies = service.get("depends_on")
        if isinstance(dependencies, dict):
            for name in dependencies.keys() - services.keys():
                dependency = dependencies[name]
                if isinstance(dependency, dict) and dependency.get("required") is False:
                    del dependencies[name]
    volumes = model.get("volumes", {})
    if not isinstance(volumes, dict):
        raise LocalStandError("invalid volumes in effective Compose configuration")
    managed, external = set(), set()
    for volume in volumes.values():
        if not isinstance(volume, dict) or not isinstance(volume.get("name"), str) or not volume["name"]:
            raise LocalStandError("missing volume name in effective Compose configuration")
        names = external if volume.get("external") is True else managed
        names.add(volume["name"])
    return json.dumps(model), managed, external


def _reset_docker_volumes(*arguments: str) -> str:
    try:
        result = _capture_docker(["docker", "volume", *arguments], env=None,
            timeout_seconds=DEFAULT_COMMAND_TIMEOUT_SECONDS, check=True, description="Docker volumes")
    except (OSError, subprocess.SubprocessError) as error:
        details = getattr(error, "stderr", None) or str(error)
        raise LocalStandError(f"Docker volume {arguments[0]} failed: {details.strip()}") from error
    return result.stdout


def _remove_microsandbox_state(root: Path) -> None:
    runtime = agent_configurator.microsandbox_state_root(root)
    if not runtime.exists() and not runtime.is_symlink():
        return
    state.validate_private_directory(runtime)
    tombstone = runtime.with_name(
        f".{runtime.name}.reset-{os.getpid()}-{time.time_ns()}"
    )
    if tombstone.exists() or tombstone.is_symlink():
        raise LocalStandError(f"reset staging path already exists: {tombstone}")
    runtime.rename(tombstone)
    shutil.rmtree(tombstone)


def _reset_compose(root: Path, https_port: int, targets: dict[str, object], *, confirmed: bool) -> None:
    selections, errors = _compose_cleanup_selections(root, remember=confirmed)
    if not selections and not errors:
        selections = (_configured_compose_files(root, REPOSITORY),)
    models, managed, external = {}, {}, set()
    for files in selections:
        try:
            model, names, protected = _configured_compose_volumes(root, https_port, files)
            models[files] = model
            managed[files] = names
            external.update(protected)
        except COMPOSE_RECOVERY_ERRORS as error:
            errors.append(f"Checking Compose volumes for {files[0]}: {error}")
    targets["named_volumes"] = [] if errors else _removable_compose_volumes(external)
    print(json.dumps({"destructive_reset_targets": targets}, sort_keys=True))
    if not confirmed:
        if errors:
            raise LocalStandError("; ".join(errors) + "; nothing was deleted")
        raise LocalStandError(f"reset requires --confirm {RESET_CONFIRMATION}; nothing was deleted")

    # Older models may still claim volumes that another model declares external.
    cleanup = [(files, not errors and managed[files].isdisjoint(external)) for files in selections]
    cleanup.sort(key=lambda selection: not selection[1])
    # Use the same resolved models for volume checks and shutdown, even if a checkout changes.
    _run_compose_down(root, https_port, cleanup, errors, models=None if errors else models)
    volumes = _removable_compose_volumes(external)
    if volumes:
        _reset_docker_volumes("rm", "--", *volumes)


def _reset(arguments: argparse.Namespace) -> dict[str, object]:
    root = state.resolve_safe_root(arguments.root, REPOSITORY, Path.home())
    confirmed = arguments.confirm == RESET_CONFIRMATION
    targets = {
        "host_state": str(root),
        "microsandbox_state": str(agent_configurator.microsandbox_state_root(root)),
    }
    if not confirmed:
        _reset_compose(root, arguments.https_port, targets, confirmed=False)
    tombstone: Path | None = None
    owner = _with_optional_lifecycle(root)
    with owner if owner is not None else nullcontext():
        _stop_halves(
            owner, lambda: _reset_compose(root, arguments.https_port, targets, confirmed=True),
            stop_compose_on_agent_failure=lambda: _compose_down(root, arguments.https_port, remove_volumes=False),
        )
        if owner is not None:
            tombstone = root.with_name(
                f".{root.name}.reset-{os.getpid()}-{time.time_ns()}"
            )
            if tombstone.exists() or tombstone.is_symlink():
                raise LocalStandError(f"reset staging path already exists: {tombstone}")
            root.rename(tombstone)
    if tombstone is not None:
        shutil.rmtree(tombstone)
    _remove_microsandbox_state(root)
    return {"schema_version": 1, "state": "reset", "removed": targets}


def _archive_database(root: Path, https_port: int) -> tuple[str, str, str, str, str]:
    files, _ = _find_compose_files(root)
    if files is None:
        files = _configured_compose_files(root, REPOSITORY)
    model, managed, _ = _configured_compose_volumes(root, https_port, files)
    compose = json.loads(model)
    service = compose["services"]["postgres"]
    environment = service["environment"]
    # Resolve the data mount from the same Compose model used by the launcher.
    mounts = [mount for mount in service["volumes"] if mount.get("type") == "volume"]
    if len(mounts) != 1:
        raise LocalStandError("Could not identify one PostgreSQL data volume")
    mount, = mounts
    volume = compose["volumes"][mount["source"]]["name"]
    image = service["image"]
    if (volume not in managed or not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_.-]*", volume)
            or not re.fullmatch(r"[a-z0-9][a-z0-9./:_-]*@sha256:[a-f0-9]{64}", image)):
        raise LocalStandError("Archive cleanup requires a managed volume and a pinned PostgreSQL image")
    existing = _capture_docker(["docker", "volume", "inspect", "--format", "{{.Name}}", volume], env=None,
        timeout_seconds=DEFAULT_COMMAND_TIMEOUT_SECONDS, check=False, description="Archive database volume")
    if existing.returncode or existing.stdout.strip() != volume:
        raise LocalStandError("Archive database volume is unavailable")
    return volume, image, mount["target"], environment["POSTGRES_USER"], environment["POSTGRES_DB"]


def _require_archive_stand_stopped(owner: lifecycle.LifecycleState, volume: str) -> None:
    if any(owner.process_is_running(name) for name in (agent_starter.AGENT_PROCESS_NAME, "validation-agent",
                                                       "microsandbox-preflight")):
        raise LocalStandError("Stop the local stand before pruning Delivery archives")
    for selector in (f"label=com.docker.compose.project={PROJECT_NAME}", f"volume={volume}"):
        running = _capture_docker(["docker", "ps", "--quiet", "--filter", selector], env=None,
            timeout_seconds=DEFAULT_COMMAND_TIMEOUT_SECONDS, check=False, description="Archive stand status")
        if running.returncode or running.stdout.strip():
            raise LocalStandError("The stand must be stopped before pruning Delivery archives")


def _inspect_archive_database(database: tuple[str, str, str, str, str]) -> dict[str, object]:
    volume, image, mount, user, name = database
    container = f"octacity-delivery-archive-audit-{uuid.uuid4().hex}"
    command = ["docker", "run", "--rm", "--name", container, "--network=none", "--pull=never", "--read-only",
        "--tmpfs", "/audit:rw,nosuid,nodev",
        "--mount", f"type=volume,source={volume},target=/source,readonly",
        "--entrypoint", "sh", image, "-c", delivery_archives.SNAPSHOT, "archive-audit",
        mount, user, name, delivery_archives.QUERY.read_text(encoding="utf-8")]
    try:
        result = _capture_docker(command, env=None, timeout_seconds=DEFAULT_COMMAND_TIMEOUT_SECONDS,
            check=False, description="Delivery archive snapshot")
    except (OSError, subprocess.SubprocessError, LocalStandError) as error:
        subprocess.run(["docker", "rm", "--force", "--volumes", container],
            timeout=DEFAULT_COMMAND_TIMEOUT_SECONDS, capture_output=True, check=False)
        raise LocalStandError("Could not inspect a disposable copy of the archive database") from error
    if result.returncode:
        raise LocalStandError("Could not inspect a disposable copy of the archive database")
    return state.load_json_object(result.stdout.encode(), "Delivery archive snapshot")


def _prune_delivery_archives(arguments: argparse.Namespace) -> dict[str, object]:
    root = state.resolve_safe_root(arguments.root, REPOSITORY, Path.home())
    owner = _with_optional_lifecycle(root)
    eligible = []
    if owner is not None:
        with owner:
            archives = delivery_archives.inventory(root)
            if archives:
                database = _archive_database(root, arguments.https_port)
                _require_archive_stand_stopped(owner, database[0])
                profile = root / "config/server/factory-profiles.json"
                limits = {"max_bytes": server_configurator.MAX_FACTORY_PROFILE_BYTES,
                          "modes": frozenset({state.PRIVATE_FILE_MODE})}
                contents = state.read_regular_file(profile, "installed Factory profile catalog", **limits)
                installed = state.load_json_object(contents, "installed Factory profile catalog")
                eligible = delivery_archives.candidates(archives, _inspect_archive_database(database), installed)
                if arguments.apply and eligible:
                    _require_archive_stand_stopped(owner, database[0])
                    if contents != state.read_regular_file(profile, "installed Factory profile catalog", **limits):
                        raise LocalStandError("Installed Factory profile catalog changed during inspection")
                    delivery_archives.remove(eligible)
    return {"schema_version": 1, "state": "applied" if arguments.apply else "preview",
        "eligible": [archive.receipt() for archive in eligible],
        "removed": [archive.receipt() for archive in eligible] if arguments.apply else []}


def _positive_bounded_seconds(value: str) -> int:
    parsed = int(value)
    if not 1 <= parsed <= lifecycle.MAX_WAIT_SECONDS:
        raise argparse.ArgumentTypeError(
            f"timeout must be between 1 and {lifecycle.MAX_WAIT_SECONDS} seconds"
        )
    return parsed


def _port(value: str) -> int:
    parsed = int(value)
    if parsed != DEFAULT_HTTPS_PORT:
        raise argparse.ArgumentTypeError(
            f"port must equal the shared service port {DEFAULT_HTTPS_PORT}"
        )
    return parsed


def _add_common_arguments(parser: argparse.ArgumentParser) -> None:
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(os.environ.get("OCTACITY_LOCAL_STAND_ROOT", state.DEFAULT_ROOT)),
        help="private host state root",
    )
    parser.add_argument(
        "--https-port",
        type=_port,
        default=os.environ.get(
            "OCTACITY_LOCAL_STAND_HTTPS_PORT", str(DEFAULT_HTTPS_PORT)
        ),
        help="shared host and container HTTPS port; only %(default)s is supported",
    )


def parse_arguments(arguments: Sequence[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    up = commands.add_parser("up", help="build and converge the complete stand")
    _add_common_arguments(up)
    up.add_argument(
        "--origin",
        default=os.environ.get("OCTACITY_LOCAL_STAND_ORIGIN"),
        help="must match the gateway origin derived from --https-port",
    )
    up.add_argument("--openssl", default="openssl")
    up.add_argument("--github-repository", help="explicit GitHub task resource; independent of Factory and its code Repository")
    up.add_argument(
        "--factory-profiles", type=Path,
        help="explicit private native Factory profile catalog; omitted disables Factory",
    )
    up.add_argument("--factory-runtime-bundle", type=Path, help="separate private installed model runtime directory")
    up.add_argument("--factory-agent-profile", type=Path, help="separate private local Factory Agent policy")
    up.add_argument("--update-factory-installation", action="store_true", help="preflight and replace the generated installation while preserving durable state")
    up.add_argument("--factory-signal-connectors", type=Path, help="separate private installed Decision Signal connector catalog")
    up.add_argument("--factory-issue-mcp-readers", type=Path, help="explicit Project-scoped read-only Issue MCP installation")
    up.add_argument("--factory-delivery-bundle", type=Path, help="separate private installed Delivery adapter directory")
    up.add_argument("--vcs-integrations", type=Path, help="pinned integrations for the packaged ordinary VCS adapter")
    up.add_argument(
        "--compose-wait-seconds",
        type=_positive_bounded_seconds,
        default=DEFAULT_COMPOSE_WAIT_SECONDS,
    )
    up.add_argument(
        "--agent-wait-seconds",
        type=_positive_bounded_seconds,
        default=agent_starter.DEFAULT_STARTUP_TIMEOUT_SECONDS,
    )
    for name, help_text in (
        ("down", "stop the stand while preserving durable state"),
        ("status", "show container and native lifecycle state"),
        ("logs", "show bounded container and native logs"),
        ("reset", "destroy all stand-owned durable state"),
        ("prune-delivery-archives", "preview archive cleanup for terminal historical Delivery Runs"),
    ):
        command = commands.add_parser(name, help=help_text)
        _add_common_arguments(command)
        if name == "logs":
            command.add_argument("--tail", type=int, default=200)
        if name == "reset":
            command.add_argument("--confirm")
        if name == "prune-delivery-archives":
            command.add_argument("--apply", action="store_true", help="remove eligible archive image files")
    return parser.parse_args(arguments)


def run(arguments: argparse.Namespace) -> dict[str, object]:
    handlers = {
        "up": up,
        "down": _down,
        "status": _status,
        "logs": _logs,
        "reset": _reset,
        "prune-delivery-archives": _prune_delivery_archives,
    }
    return handlers[arguments.command](arguments)


def main(arguments: Sequence[str] | None = None) -> int:
    parsed = parse_arguments(arguments)
    try:
        receipt = run(parsed)
    except (
        LocalStandError,
        LocalStandBuildError,
        SourceArchiveError,
        agent_starter.AgentStartupError,
        bootstrapper.BootstrapError,
        lifecycle.LifecycleError,
        native_stager.NativeStageError,
        guest_runtime.StageError,
        agent_configurator.AgentConfigurationError,
        server_configurator.ServerConfigurationError,
        state.StateError,
        subprocess.CalledProcessError,
        OSError,
        KeyError,
        TypeError,
        ValueError,
    ) as cause:
        print(f"local stand {parsed.command} failed: {cause}", file=sys.stderr)
        return 1
    print(json.dumps(receipt, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
