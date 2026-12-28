"""Ordinary Project, Pipeline and Build bindings for installed offline checks."""

import copy

from local_stand_state import canonical_json_digest


VERIFICATION_TASK = "test"
OFFLINE_NETWORK_MODE = "disabled"


def _offline_contract(runtime: dict) -> dict:
    return {
        "version": "v1",
        "execution": {"octafile": "Octafile.yml", "commands": [VERIFICATION_TASK], "arguments": [],
                      "concurrency": None, "parallel": False, "failfast": True},
        "base_image": runtime["immutable_image"],
        "platform": {"os": runtime["operating_system"], "architecture": runtime["architecture"]},
        "dependency_inputs": [], "allowed_sources": [],
        "limits": {"cpu_millis": runtime["cpu_millis"], "memory_bytes": runtime["memory_bytes"],
                   "disk_bytes": runtime["writable_disk_bytes"], "elapsed_millis": runtime["timeout_seconds"] * 1000},
    }


def _binding_name(name: str, contract: dict) -> str:
    return f"{name}-{canonical_json_digest(contract)[:12]}"


def offline_verifier_is_current(read, project: str, definition: dict, node: str, name: str | None) -> bool:
    """Reuse only the reviewed offline invocation on the exact pinned policy and Pipeline."""
    selection = definition.get("environment")
    if not name or node != VERIFICATION_TASK or not selection:
        return False
    runtime = definition["runtime"]
    if runtime.get("network") != {"mode": OFFLINE_NETWORK_MODE}:
        return False
    binding = selection["nodes"].get(node, "")
    contract = _offline_contract(runtime)
    if binding != _binding_name(name, contract):
        return False
    identity, version = definition.get("pipeline_id"), definition.get("pipeline_version")
    if not identity or not version:
        return False
    pipeline = read(f"/api/v1/pipelines/{identity}/versions/{version}")
    if pipeline.get("project_id") != project:
        return False
    nodes = pipeline["dag"]["nodes"]
    if len(nodes) != 1 or nodes[0]["id"] != node:
        return False
    # REST omits defaults that the Project policy serializes explicitly.
    execution = {"arguments": [], "concurrency": None, **nodes[0]["execution"]}
    if execution != contract["execution"]:
        return False
    policy_version = selection["project_policy_version"]
    bindings = read(f"/api/v1/projects/{project}/policy-versions/{policy_version}/environment-bindings")
    return bindings.get(binding) == contract


def bind_offline_verifier(client, project: str, definition: dict, namespace, name: str) -> str:
    """Bind the verifier without editing any previously published definition."""
    runtime = definition["runtime"]
    contract = _offline_contract(runtime)
    dag = {"nodes": [{"id": VERIFICATION_TASK, "name": "Factory Delivery verification",
                      "dependency_policy": "all_succeeded", "required_capabilities": ["shell"],
                      "execution": contract["execution"]}], "edges": []}
    pipeline = client.post("/api/v1/pipelines", f"{namespace}-delivery-verification-{canonical_json_digest(dag)}",
        {"project_id": project, "name": "Factory Delivery verification", "dag": dag})["resource"]
    binding = _binding_name(name, contract)
    path = f"/api/v1/projects/{project}/policy"
    current = client.get(path)
    policy = copy.deepcopy(current["definition"])
    bindings = policy.setdefault("environment_bindings", {})
    version = current["version"]
    if binding not in bindings:
        # An older generated name can be removed from this policy version.
        # Retained Builds address its original policy and keep the exact image.
        for key, value in list(bindings.items()):
            if key == _binding_name(name, value):
                del bindings[key]
        bindings[binding] = contract
        intent = canonical_json_digest({"version": version, "policy": policy})
        receipt = client.post(f"{path}-versions", f"{namespace}-delivery-environment-{intent}",
            {"policy": policy}, expected_version=version)
        version = receipt["resource"]["version"]
    elif bindings[binding] != contract:
        raise ValueError(f"Delivery Project environment {binding} conflicts with the reviewed offline configuration")
    definition.update(pipeline_id=pipeline["id"], pipeline_version=pipeline["version"],
        environment={"project_policy_version": version, "nodes": {VERIFICATION_TASK: binding}})
    runtime["network"] = {"mode": OFFLINE_NETWORK_MODE}
    return VERIFICATION_TASK
