"""Build immutable offline UI tools from the stand's committed source snapshot."""
from pathlib import Path
import hashlib
import json
import re
import subprocess
import tempfile

import build_local_stand_gateway as gateway
from verify_local_stand_context import active_docker_rules, docker_path_included
from local_stand_build_inputs import git_revision, load_build_inputs, stage_octa_source, stage_octacity_source


def prepare(root: Path, *, execute=subprocess.run, repository: Path | None = None) -> str:
    """Return a verified local image; dependencies are installed only during this build."""
    repository = repository or Path(__file__).resolve().parents[1]
    document = load_build_inputs(repository / "deployment/local-stand/inputs.json", repository)
    revision = git_revision(repository)
    # Git blob identities include bytes and modes without reading workstation files.
    # Reuse the existing Docker context policy so docs-only commits cannot create
    # another toolchain/guest archive; source additions and removals still count.
    rules = active_docker_rules(subprocess.run(
        ["git", "-C", str(repository), "show", revision + ":.dockerignore"],
        check=True, capture_output=True, text=True).stdout)
    tree = subprocess.run(["git", "-C", str(repository), "ls-tree", "-r", "-z", revision],
                          check=True, capture_output=True).stdout
    inputs = [entry.decode() for entry in tree.split(b"\0") if entry and
              (entry.split(b"\t", 1)[1] == b".dockerignore" or
               docker_path_included(entry.split(b"\t", 1)[1].decode(), rules))]
    identity = hashlib.sha256(json.dumps({"source": inputs, "images": {role: document["images"][role] for role in ("node", "rust")},
                                         "octa": document["native"]["octa"]}, sort_keys=True).encode()).hexdigest()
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
            octa, octacity = staged / "octa", staged / "octacity"
            stage_octa_source(document, octa)
            stage_octacity_source(repository, octacity, revision)
            execute(gateway.docker_arguments(document, tag, octa, octacity, revision, target="ui-verification"),
                    check=True, capture_output=True, text=True, timeout=900)
        image_id = inspect()
    return pin(image_id)
