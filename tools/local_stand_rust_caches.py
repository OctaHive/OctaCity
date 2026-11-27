"""Reclaim inactive repository debug output without removing Cargo's lock inode."""
from __future__ import annotations

import logging
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import time

try:
    import fcntl
except ImportError:
    fcntl = None

MAX_AGE_SECONDS = 24 * 60 * 60
MAX_CACHE_BYTES = 8 * 1024**3


def _directory(path: Path) -> bool:
    try:
        metadata = path.lstat()
    except FileNotFoundError:
        return False
    return stat.S_ISDIR(metadata.st_mode) and metadata.st_uid == os.getuid()


def _build_active(target: Path) -> bool:
    result = subprocess.run(["/bin/ps", "-axo", "pid=,comm="], check=True, capture_output=True,
        text=True, timeout=5, start_new_session=True, env={"LC_ALL": "C", "PATH": "/usr/bin:/bin"})
    rows = [line.strip().split(maxsplit=1) for line in result.stdout.splitlines()]
    if not rows or any(len(row) != 2 or not row[0].isdigit() or int(row[0]) <= 0 for row in rows):
        raise ValueError("cannot verify Rust build processes")
    return any(Path(command).name in {"cargo", "rustc", "rustdoc", "clippy-driver"}
        or command.startswith(str(target) + os.sep) for _, command in rows)


def _cache_size_and_time(profile: Path) -> tuple[int, float]:
    size, latest = 0, 0.0
    for path in profile.rglob("*"):
        if path == profile / ".cargo-lock":
            continue
        metadata = path.lstat()
        latest = max(latest, metadata.st_mtime)
        if stat.S_ISREG(metadata.st_mode):
            size += metadata.st_size
    return size, latest


def reclaim_rust_caches(repository: Path, *, now: float | None = None) -> int:
    """Reclaim old/oversized debug profiles; keep busy caches and release output."""
    if fcntl is None:
        return 0
    target = repository / "target"
    try:
        if not _directory(target):
            return 0
        if _build_active(target):
            return 0
        profiles = [target / "debug"]
        profiles.extend(child / "debug" for child in target.iterdir() if _directory(child))
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        logging.getLogger(__name__).warning("Skipped Rust cache cleanup: %s", error)
        return 0
    now = time.time() if now is None else now
    candidates = []
    for profile in profiles:
        try:
            if not profile.exists() or not _directory(profile):
                continue
            if not all(_directory(profile / name) for name in ("deps", ".fingerprint")):
                continue
            try:
                metadata = (profile / ".cargo-lock").lstat()
            except FileNotFoundError:
                continue
            if not stat.S_ISREG(metadata.st_mode) or metadata.st_uid != os.getuid():
                continue
            size, latest = _cache_size_and_time(profile)
            candidates.append((latest, size, profile))
        except OSError as error:
            logging.getLogger(__name__).warning("Skipped Rust cache %s: %s", profile, error)
    total = sum(size for _, size, _ in candidates)
    removed = 0
    for latest, previous_size, profile in sorted(candidates):
        if now - latest < MAX_AGE_SECONDS and total <= MAX_CACHE_BYTES:
            continue
        descriptor = None
        try:
            lock = profile / ".cargo-lock"
            descriptor = os.open(lock, os.O_RDONLY | os.O_NOFOLLOW)
            metadata = os.fstat(descriptor)
            if not stat.S_ISREG(metadata.st_mode) or metadata.st_uid != os.getuid():
                continue
            fcntl.flock(descriptor, fcntl.LOCK_EX | fcntl.LOCK_NB)
            if _build_active(target):
                break
            size, latest = _cache_size_and_time(profile)
            total += size - previous_size
            if now - latest < MAX_AGE_SECONDS and total <= MAX_CACHE_BYTES:
                continue
            for child in profile.iterdir():
                if child == lock:
                    continue
                if child.is_dir() and not child.is_symlink():
                    shutil.rmtree(child)
                else:
                    child.unlink()
            removed += 1
            total -= size
        except BlockingIOError:
            continue
        except (OSError, ValueError, subprocess.SubprocessError) as error:
            logging.getLogger(__name__).warning("Skipped Rust cache %s: %s", profile, error)
        finally:
            if descriptor is not None:
                os.close(descriptor)
    if removed:
        print(f"Reclaimed {removed} inactive Rust debug cache(s)", file=sys.stderr, flush=True)
    return removed
