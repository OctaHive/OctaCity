"""Reclaim only explicitly owned, inactive Microsandbox test caches.

The test journey records its process group before importing images. Any surviving
member protects the cache, including children whose original leader has exited.
Working stand homes and unmarked directories are never cleanup candidates.
"""
from __future__ import annotations

import json
import logging
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys

import configure_local_stand_agent as agent
import local_stand_state as state

try:
    import fcntl
except ImportError:  # Windows never creates native Microsandbox test homes.
    fcntl = None

MARKER = "test-environment.json"
MAX_MARKER_BYTES = 8192


def _group_is_active(group: int) -> bool:
    result = subprocess.run(["/bin/ps", "-axo", "pgid="], check=True, capture_output=True,
        text=True, timeout=5, start_new_session=True, env={"LC_ALL": "C", "PATH": "/usr/bin:/bin"})
    groups = {int(line.strip()) for line in result.stdout.splitlines()}
    if not groups or any(value < 0 for value in groups):
        raise ValueError("cannot verify test process groups")
    return group in groups


def register_test_environment(root: Path) -> None:
    """Claim disposable SDK state for the calling test's isolated process group."""
    root = root.resolve()
    state.validate_private_directory(root)
    group = os.getpgrp()
    if group <= 1:
        raise ValueError("test environment requires an isolated process group")
    runtime = agent.microsandbox_state_root(root)
    with state.private_umask():
        state.ensure_private_directory(runtime)
    contents = json.dumps({"schema_version": 1, "root": str(root), "process_group_id": group}).encode()
    marker = runtime / MARKER
    if not state.publish_exclusive_private_file(marker, contents) and state.read_regular_file(
        marker, "test environment owner", max_bytes=MAX_MARKER_BYTES, modes=frozenset({0o600})
    ) != contents:
        raise ValueError("test environment is already owned by another journey")


def reclaim_test_caches() -> int:
    """Remove abandoned test image caches; retain all jobs, receipts and journals.

    Unknown or unsafe paths and process-inspection failures are skipped. Locking
    the immutable ownership record serializes concurrent startup cleanup passes.
    """
    if fcntl is None:
        return 0
    removed = 0
    for runtime in agent.MICROSANDBOX_STATE_PARENT.glob(f"ocm-{state.current_uid()}-*"):
        if not re.fullmatch(rf"ocm-{state.current_uid()}-[0-9a-f]{{12}}", runtime.name):
            continue
        marker = runtime / MARKER
        if not marker.exists() and not marker.is_symlink():
            continue
        descriptor = None
        try:
            state.validate_private_directory(runtime)
            descriptor, _ = state.open_regular_file(marker, "test environment owner",
                max_bytes=MAX_MARKER_BYTES, modes=frozenset({0o600}))
            fcntl.flock(descriptor, fcntl.LOCK_EX | fcntl.LOCK_NB)
            document = json.loads(os.read(descriptor, MAX_MARKER_BYTES + 1))
            if (not isinstance(document, dict) or set(document) != {"schema_version", "root", "process_group_id"}
                or type(document["schema_version"]) is not int or document["schema_version"] != 1
                or not isinstance(document["root"], str) or not Path(document["root"]).is_absolute()
                or type(document["process_group_id"]) is not int or document["process_group_id"] <= 1
                or agent.microsandbox_state_root(Path(document["root"])) != runtime):
                raise ValueError("invalid test environment ownership")
            if _group_is_active(document["process_group_id"]):
                continue
            cache = runtime / "microsandbox/cache"
            if not cache.exists() and not cache.is_symlink():
                continue
            for path in (cache.parent, cache):
                metadata = path.lstat()
                if not stat.S_ISDIR(metadata.st_mode) or metadata.st_uid != state.current_uid():
                    raise ValueError("test cache must be an owned, non-symbolic directory")
            shutil.rmtree(cache)
            removed += 1
        except BlockingIOError:
            continue
        except (OSError, ValueError, state.StateError, subprocess.SubprocessError) as error:
            logging.getLogger(__name__).warning("Skipped test cache %s: %s", runtime.name, error)
        finally:
            if descriptor is not None:
                os.close(descriptor)
    if removed:
        print(f"Reclaimed {removed} abandoned Microsandbox test cache(s)", file=sys.stderr, flush=True)
    return removed
