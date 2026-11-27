"""Reconcile owned ordinary output limits against current Project policy."""
from __future__ import annotations
import copy
import hashlib
import json
import os
from pathlib import Path
import tempfile

import bootstrap_local_stand as bootstrap
import local_stand_lifecycle as lifecycle
import local_stand_state as state

OUTPUT_FIELDS = ("artifact_count", "artifact_bytes", "report_count", "report_bytes", "single_output_bytes")


def _key(namespace, intent: dict) -> str:
    fingerprint = {"version": intent["version"], "policy": intent["definition"]}
    digest = hashlib.sha256(json.dumps(fingerprint, sort_keys=True, separators=(",", ":")).encode()).hexdigest()
    return f"{namespace}-delivery-outputs-{digest}"


def _publish(client, project: str, namespace, intent: dict):
    return client.post(f"/api/v1/projects/{project}/policy-versions", _key(namespace, intent),
        {"policy": intent["definition"]}, expected_version=intent["version"])


def _read(path: Path, project: str) -> dict | None:
    if not path.exists() and not path.is_symlink():
        return None
    intent = state.load_json_object(state.read_regular_file(path, "Delivery output-policy intent",
        max_bytes=bootstrap.MAX_MANAGEMENT_RESPONSE_BYTES, modes=frozenset({state.PRIVATE_FILE_MODE})), "Delivery output-policy intent")
    definition = intent.get("definition")
    directive = definition.get("artifacts") if isinstance(definition, dict) else None
    values = directive.get("value") if isinstance(directive, dict) else None
    if (set(intent) != {"project_id", "version", "previous_outputs", "changed_fields", "definition"}
            or intent["project_id"] != project or type(intent["version"]) is not int or intent["version"] <= 0
            or not isinstance(intent["definition"], dict) or not isinstance(intent["previous_outputs"], dict)
            or set(intent["previous_outputs"]) != set(OUTPUT_FIELDS)
            or any(type(value) is not int or value < 0 for value in intent["previous_outputs"].values())
            or not isinstance(intent["changed_fields"], list) or not intent["changed_fields"]
            or any(field not in OUTPUT_FIELDS for field in intent["changed_fields"])
            or len(set(intent["changed_fields"])) != len(intent["changed_fields"])
            or not isinstance(directive, dict) or directive.get("mode") != "replace"
            or not isinstance(values, dict) or set(values) != set(OUTPUT_FIELDS)
            or any(type(value) is not int or value < 0 for value in values.values())):
        raise ValueError("Delivery output-policy intent is invalid")
    return intent


def _save(path: Path, intent: dict) -> None:
    # Persist the exact request before publication; a lost reply can then be replayed.
    with tempfile.NamedTemporaryFile(dir=path.parent, prefix=".output-policy-", delete=False) as output:
        temporary = Path(output.name)
        try:
            os.fchmod(output.fileno(), state.PRIVATE_FILE_MODE)
            output.write(json.dumps(intent, sort_keys=True).encode())
            output.flush()
            os.fsync(output.fileno())
            os.replace(temporary, path)
        finally:
            temporary.unlink(missing_ok=True)


def reconcile(root: Path, client, project: str, namespace, seed: dict, permissions: dict | None) -> None:
    """Raise unchanged managed output fields; retain manual values and all other directives.

    The existing lifecycle lock serializes the one local publication intent.
    Server version fencing remains authoritative against concurrent Project edits.
    """
    with lifecycle.LifecycleState(root):
        directory = root / "agent-validation"
        state.ensure_private_directory(directory)
        path = directory / "output-policy.json"
        intent = _read(path, project)
        current = client.get(f"/api/v1/projects/{project}/policy")
        owned = copy.deepcopy(seed["artifacts"]["value"])
        if intent is not None:
            owned = intent["previous_outputs"]
            if current["version"] < intent["version"]:
                raise ValueError("Project policy is older than the retained Delivery output-policy intent")
            # Equal versions can still hide an in-flight request after a lost reply.
            # Settle its exact key before replacing the only retained intent.
            try:
                _publish(client, project, namespace, intent)
                owned = copy.deepcopy(owned)
                for field in intent["changed_fields"]:
                    owned[field] = intent["definition"]["artifacts"]["value"][field]
            except bootstrap.HttpStatusError as error:
                if error.status not in (409, 412):
                    raise
                # No accepted receipt: a concurrent edit fenced the pending request.
                # Only the previously managed values confer update authority.
            current = client.get(f"/api/v1/projects/{project}/policy")
        required = {field: max(seed["artifacts"]["value"][field], (permissions or {}).get("max_" + field, 0))
            for field in OUTPUT_FIELDS}
        actual = current["effective"]["policy"]["artifacts"]
        missing = [field for field in OUTPUT_FIELDS if actual[field] < required[field]]
        if not missing:
            return
        directive = current["definition"]["artifacts"]
        for field in missing:
            if (actual[field] != owned[field] or directive["mode"] != "replace"
                    or len(current["effective"]["sources"]) != 1):
                raise ValueError(f"Delivery Project policy conflict: {field} requires {required[field]}, "
                    f"available {actual[field]}; review the manually configured output limits")
        updated = copy.deepcopy(current["definition"])
        for field in missing:
            updated["artifacts"]["value"][field] = required[field]
        intent = {"project_id": project, "version": current["version"],
            "previous_outputs": copy.deepcopy(owned), "changed_fields": missing, "definition": updated}
        _save(path, intent)
        try:
            _publish(client, project, namespace, intent)
        except bootstrap.HttpStatusError as error:
            if error.status not in (409, 412):
                raise
            raise ValueError("Delivery Project policy version changed during output-limit reconciliation; "
                "restart preparation to inspect the current policy") from error
