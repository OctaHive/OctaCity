"""Plan explicit pruning of local Delivery archives from a stopped stand snapshot."""

from __future__ import annotations

from dataclasses import dataclass
import json
from pathlib import Path
import re
import stat

import local_stand_state as state


DIRECTORY = "delivery-guest"
IMAGE_FILE = "image.docker.tar"
RECEIPT_FILE = "image.json"
IMAGE_ID = re.compile(r"[a-f0-9]{64}")
REFERENCE = re.compile(r"local\.octacity/factory-delivery(?::[a-zA-Z0-9._-]+)?@sha256:([a-f0-9]{64})")
# A newer schema may introduce another owner for an exact retained image.
VERIFIED_SCHEMA = range(143, 169)
QUERY = Path(__file__).with_suffix(".sql")
SNAPSHOT = """\
set -eu
source=/source
case "$PGDATA" in
    "$1"|"$1"/*) source=/source${PGDATA#"$1"} ;;
    *) exit 1 ;;
esac
test -f "$source/PG_VERSION"
test ! -e "$source/postmaster.pid"
mkdir /audit/data /audit/socket
cp -a "$source/." /audit/data/
rm -f /audit/data/postgresql.auto.conf
test ! -e /audit/data/standby.signal
test ! -e /audit/data/recovery.signal
printf '%s\\n' 'local all all trust' >/audit/pg_hba.conf
: > /audit/postgresql.conf
chown -R postgres:postgres /audit
chmod 700 /audit/data /audit/socket
gosu postgres pg_ctl -D /audit/data -l /audit/server.log -w -o \
  "-c config_file=/audit/postgresql.conf -c hba_file=/audit/pg_hba.conf -c listen_addresses='' -c unix_socket_directories=/audit/socket -c default_transaction_read_only=on -c autovacuum=off -c archive_mode=off" start >/dev/null
trap 'gosu postgres pg_ctl -D /audit/data -m fast -w stop >/dev/null' EXIT
psql -qAtX -w -h /audit/socket -U "$2" -d "$3" -v ON_ERROR_STOP=1 -c "$4"
"""


@dataclass(frozen=True)
class Archive:
    path: Path
    reference: str
    identity: str
    digest: str
    metadata: tuple[int, int, int, int, int]
    allocated_bytes: int

    def receipt(self) -> dict[str, object]:
        return {"identity": self.identity, "reference": self.reference, "allocated_bytes": self.allocated_bytes}


def _read_archive(directory: Path) -> Archive:
    state.validate_private_directory(directory)
    path = directory / IMAGE_FILE
    metadata = path.lstat()
    if (not stat.S_ISREG(metadata.st_mode) or metadata.st_uid != state.current_uid()
            or metadata.st_nlink != 1 or stat.S_IMODE(metadata.st_mode) != state.PRIVATE_FILE_MODE
            or not metadata.st_size):
        raise state.StateError("Delivery archive is not an owned private regular file")
    receipt = state.read_regular_file(directory / RECEIPT_FILE, "Delivery archive receipt",
        max_bytes=4096, modes=frozenset({state.PRIVATE_FILE_MODE}))
    reference = state.load_json_object(receipt, "Delivery archive receipt").get("reference")
    parsed = REFERENCE.fullmatch(reference) if isinstance(reference, str) else None
    if parsed is None:
        raise state.StateError("Delivery archive receipt has no exact Delivery image reference")
    return Archive(path, reference, directory.name, parsed[1], state.file_state(metadata), metadata.st_blocks * 512)


def inventory(root: Path) -> list[Archive]:
    directory = root / DIRECTORY
    if not directory.exists() and not directory.is_symlink():
        return []
    metadata = directory.lstat()
    # Older installers used mode 0755 for the parent inside the private stand root.
    if (not stat.S_ISDIR(metadata.st_mode) or metadata.st_uid != state.current_uid()
            or stat.S_IMODE(metadata.st_mode) & 0o022):
        raise state.StateError("Delivery archive root is not an owned directory")
    archives = []
    for entry in sorted(directory.iterdir()):
        if not IMAGE_ID.fullmatch(entry.name):
            continue
        state.validate_private_directory(entry)
        path = entry / IMAGE_FILE
        if path.exists() or path.is_symlink():
            archives.append(_read_archive(entry))
    return archives


def _installed_documents(catalog: dict) -> list:
    documents = [catalog.get(key, []) for key in ("execution_contracts", "delivery", "issue_classification_actions")]
    for project in catalog["projects"]:
        # Version-suffixed aliases are historical choices. Exact references to
        # those profiles are followed from the current Flows or frozen Runs.
        documents.extend(profile for alias, profile in project.get("role_profiles", {}).items()
                         if not re.search(r"-[0-9a-f]{12}$", alias))
    return documents


def _objects(document):
    stack = [document]
    while stack:
        value = stack.pop()
        if isinstance(value, dict):
            yield value
            stack.extend(value.values())
        elif isinstance(value, list):
            stack.extend(value)


def _protected_images(snapshot: dict, installed: dict, matches) -> set[str]:
    builds = {(identifier, version): document for identifier, version, document in snapshot["builds"]}
    profiles = {(identifier, version): document for identifier, version, document in snapshot["profiles"]}
    configurations = {(identifier, version): document for identifier, version, document in snapshot["configurations"]}
    pending = list(snapshot["documents"]) + _installed_documents(installed)
    visited, protected = set(), set()
    while pending:
        document = pending.pop()
        protected.update(matches(json.dumps(document)))
        for item in _objects(document):
            binding = item.get("build_configuration")
            if isinstance(binding, dict):
                build_key = (binding.get("id"), binding.get("version"))
                if build_key not in builds:
                    raise state.StateError("Protected Build Configuration version is missing from the snapshot")
            key = (item.get("id"), item.get("version"))
            if "build_configuration_id" in item and "build_configuration_version" in item:
                key = (item["build_configuration_id"], item["build_configuration_version"])
                if key not in builds:
                    raise state.StateError("Protected Build Configuration version is missing from the snapshot")
            if not isinstance(key[0], str) or type(key[1]) is not int:
                continue
            if key not in visited:
                visited.add(key)
                pending.extend(versions[key] for versions in (builds, profiles, configurations) if key in versions)
    return protected


def candidates(archives: list[Archive], snapshot: dict, installed: dict) -> list[Archive]:
    if snapshot.get("schema") not in VERIFIED_SCHEMA:
        raise state.StateError("Delivery archive cleanup does not recognize this PostgreSQL schema")
    identities: dict[str, set[str]] = {}
    for archive in archives:
        for identity in (archive.identity, archive.digest):
            identities.setdefault(identity, set()).add(archive.digest)
    pattern = re.compile(r"\b(?:" + "|".join(sorted(identities)) + r")\b")

    def matches(document: str) -> set[str]:
        return {digest for identity in pattern.findall(document) for digest in identities[identity]}

    protected = _protected_images(snapshot, installed, matches)
    historical = set()
    for job in snapshot["jobs"]:
        if not isinstance(job["images"], str):
            if job["terminal"] is not True:
                raise state.StateError("An active Delivery Job has no exact image reference")
            continue
        (historical if job["terminal"] is True else protected).update(matches(job["images"]))
    return [archive for archive in archives if archive.digest in historical - protected]


def remove(archives: list[Archive]) -> None:
    # Validate the whole plan before deleting the first file. Leave receipts
    # in place so the old image identity remains available for diagnosis.
    for archive in archives:
        if _read_archive(archive.path.parent) != archive:
            raise state.StateError("Delivery archive changed during inspection")
    for archive in archives:
        archive.path.unlink()
