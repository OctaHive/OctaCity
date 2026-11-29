"""Snapshot locked crate archives and sparse metadata without build-cache history."""
from pathlib import Path
import re
import shutil
import sys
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


def pack(registry: Path, lock: Path, destination: Path) -> None:
    registry = registry.resolve()
    with lock.open("rb") as stream:
        locked = tomllib.load(stream)
    packages = [row for row in locked.get("package", []) if row.get("source", "").startswith("registry+")]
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


if __name__ == "__main__":
    pack(*(Path(value) for value in sys.argv[1:]))
