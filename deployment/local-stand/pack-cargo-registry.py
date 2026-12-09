"""Snapshot locked crate archives and sparse metadata without build-cache history."""
from pathlib import Path
import hashlib
import os
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib


def copy_file(source: Path, destination: Path) -> None:
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(source, destination)


def index_entry(name: str) -> Path:
    if not re.fullmatch(r"[A-Za-z0-9_-]+", name):
        raise ValueError("invalid registry package name")
    name = name.lower()
    if len(name) < 3:
        return Path(str(len(name)), name)
    if len(name) == 3:
        return Path("3", name[0], name)
    return Path(name[:2], name[2:4], name)


def locked_packages(lock: Path) -> list:
    with lock.open("rb") as stream:
        locked = tomllib.load(stream)
    return [row for row in locked.get("package", []) if row.get("source", "").startswith("registry+")]


def pack(registry: Path, packages: list[dict], destination: Path) -> None:
    registry = registry.resolve()
    entries = {index_entry(row["name"]) for row in packages}
    archives = {f'{row["name"]}-{row["version"]}.crate' for row in packages}
    if any(Path(name).name != name for name in archives):
        raise ValueError("invalid locked archive name")
    destination.mkdir()
    if (registry / "CACHEDIR.TAG").is_file():
        copy_file(registry / "CACHEDIR.TAG", destination / "CACHEDIR.TAG")
    # Cargo resolves the whole workspace even for one selected package. Retain
    # sparse index records for every locked registry package, including packages
    # whose sources the exporter does not compile.
    for index in (registry / "index").glob("*"):
        if not index.is_dir():
            continue
        for entry in (Path("config.json"), *(Path(".cache") / name for name in entries)):
            if (index / entry).is_file():
                copy_file(index / entry, destination / "index" / index.name / entry)
    copied = set()
    for cache in (registry / "cache").glob("*"):
        if not cache.is_dir():
            continue
        for name in archives:
            if (cache / name).is_file():
                copy_file(cache / name, destination / "cache" / cache.name / name)
                copied.add(name)
    if missing := archives - copied:
        raise ValueError("missing locked registry archives: " + ", ".join(sorted(missing)))


def add_approved(registry: Path, lock: Path, destination: Path, *packed_locks: Path) -> None:
    """Extend the image with exact crates from a selected lockfile."""
    def key(row):
        return row["source"], row["name"], row["version"], row.get("checksum")

    installed = {key(row) for packed_lock in packed_locks for row in locked_packages(packed_lock)}
    packages = [row for row in locked_packages(lock) if key(row) not in installed]
    if not packages:
        return
    with tempfile.TemporaryDirectory(prefix="approved-cargo-registry-") as directory:
        scratch = Path(directory)
        home, packed = scratch / "cargo", scratch / "packed"
        (home / "registry").mkdir(parents=True)
        for name in ("cache", "index"):
            shared = registry.resolve() / name
            shared.mkdir(parents=True, exist_ok=True)
            (home / "registry" / name).symlink_to(shared)
        for row in packages:
            name, version = row["name"], row["version"]
            if (row["source"] != "registry+https://github.com/rust-lang/crates.io-index"
                    or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_-]*", name)
                    or not re.fullmatch(r"[0-9][A-Za-z0-9.+-]*", version)
                    or not re.fullmatch(r"[a-f0-9]{64}", row.get("checksum", ""))):
                raise ValueError("invalid approved registry package")
            crate = ["--registry", "crates-io", f"{name}@{version}"]
            options = {"cwd": scratch, "env": {**os.environ, "CARGO_HOME": str(home)},
                       "stdout": subprocess.DEVNULL, "timeout": 60}
            cached = subprocess.run(["cargo", "info", "--offline", *crate],
                                    stderr=subprocess.DEVNULL, **options)
            if cached.returncode != 0:
                subprocess.run(["cargo", "info", *crate], check=True, **options)
        pack(registry, packages, packed)
        for row in packages:
            archive = f'{row["name"]}-{row["version"]}.crate'
            for path in (packed / "cache").glob(f"*/{archive}"):
                with path.open("rb") as stream:
                    if hashlib.file_digest(stream, "sha256").hexdigest() != row["checksum"]:
                        raise ValueError(f"checksum differs for approved registry package {archive}")
        shutil.copytree(packed, destination, dirs_exist_ok=True)


if __name__ == "__main__":
    if sys.argv[1] == "add-approved":
        add_approved(*(Path(value) for value in sys.argv[2:]))
    else:
        registry, lock, destination = map(Path, sys.argv[1:])
        pack(registry, locked_packages(lock), destination)
