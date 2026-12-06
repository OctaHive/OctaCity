"""Build immutable offline UI tools from the stand's committed source snapshot."""
from pathlib import Path
import hashlib
import json
import re
import subprocess
import tempfile
import tomllib

import build_local_stand_gateway as gateway
from verify_local_stand_context import active_docker_rules, docker_path_included
from local_stand_build_inputs import (
    BuildSnapshot, load_build_inputs, octa_source_policy, stage_octa_source, stage_octa_source_archive,
    stage_octacity_source,
)
from verify_local_stand_inputs import GIT_SHA1, SEMVER, SHA256, require_match


def stage_retained_octa_sources(document: dict, pins: dict, directory: Path) -> None:
    """Stage historical snapshots under their verified protocol package versions."""
    current = document["native"]["octa"]
    policy = octa_source_policy(document)
    archive_base, _, _ = policy["archive_url"].rpartition("/")
    for version, pin in pins.items():
        require_match(version, SEMVER, "retained Octa version")
        revision = require_match(pin["revision"], GIT_SHA1, "retained Octa source revision")
        checksum = require_match(pin["sha256"], SHA256, "retained Octa source SHA-256")
        if version == current["version"]:
            if (revision, checksum) != (current["source_revision"], policy["sha256"]):
                raise ValueError(f"Conflicting source pins for Octa {version}")
            continue
        destination = directory / version
        stage_octa_source_archive({**policy, "archive_url": f"{archive_base}/{revision}",
                                   "sha256": checksum, "tag": revision}, destination)
        manifest = destination / "crates/octa-runner-protocol/Cargo.toml"
        if tomllib.loads(manifest.read_text())["package"]["version"] != version:
            raise ValueError(f"Retained Octa source does not match version {version}")


def prepare(root: Path, *, execute=subprocess.run, repository: Path | None = None,
            snapshot: BuildSnapshot | None = None) -> str:
    """Return a verified local image; dependencies are installed only during this build."""
    snapshot = snapshot or BuildSnapshot.capture(repository or Path(__file__).resolve().parents[1])
    repository, revision = snapshot.repository, snapshot.revision
    document = load_build_inputs(repository / "deployment/local-stand/inputs.json", repository,
                                 read_text=snapshot.read_text)
    retained = json.loads(snapshot.read_text(repository / "deployment/local-stand/delivery-octa-sources.json"))
    # Git blob identities include bytes and modes without reading workstation files.
    # Reuse the existing Docker context policy so docs-only commits cannot create
    # another toolchain/guest archive; source additions and removals still count.
    rules = active_docker_rules(snapshot.read_text(repository / ".dockerignore"))
    tree = subprocess.run(["git", "-C", str(repository), "ls-tree", "-r", "-z", revision],
                          check=True, capture_output=True).stdout
    inputs = [entry.decode() for entry in tree.split(b"\0") if entry and
              (entry.split(b"\t", 1)[1] == b".dockerignore" or
               docker_path_included(entry.split(b"\t", 1)[1].decode(), rules))]
    identity = hashlib.sha256(json.dumps({"source": inputs, "images": {role: document["images"][role] for role in ("node", "rust")},
                                         "octa": document["native"]["octa"], "retained_octa": retained},
                                        sort_keys=True).encode()).hexdigest()
    tag = "local.octacity/ui-verification:" + identity

    def inspect():
        result = execute(["docker", "image", "inspect", "--format", "{{json .}}", tag],
                         check=True, capture_output=True, text=True, timeout=30)
        image = json.loads(result.stdout)
        if (image.get("Os") != "linux" or image.get("Architecture") != "arm64"
                or not re.fullmatch(r"sha256:[0-9a-f]{64}", image.get("Id", ""))):
            raise ValueError("Delivery UI verification image has an invalid identity")
        return image["Id"]

    def pin(image_id):
        # BuildKit interprets a bare sha256 config ID as a registry image name.
        # Give the inspected content a stable local reference usable in FROM.
        reference = "local.octacity/ui-verification:content-" + image_id.removeprefix("sha256:")
        execute(["docker", "tag", image_id, reference], check=True, capture_output=True, text=True, timeout=30)
        return reference

    try:
        image_id = inspect()
    except subprocess.CalledProcessError:
        with tempfile.TemporaryDirectory(prefix=".delivery-ui-", dir=root) as directory:
            staged = Path(directory)
            sources = staged / "octa-sources"
            sources.mkdir(mode=0o700)
            octa, octacity = sources / document["native"]["octa"]["version"], staged / "octacity"
            stage_octa_source(document, octa)
            stage_retained_octa_sources(document, retained, sources)
            stage_octacity_source(repository, octacity, revision)
            execute(gateway.docker_arguments(document, tag, octa, octacity, revision, target="ui-verification",
                                             ui_octa_sources=sources),
                    check=True, capture_output=True, text=True, timeout=900)
        image_id = inspect()
    return pin(image_id)
