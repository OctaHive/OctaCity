"""Resolve the configured stand example through ordinary read-only Factory authoring."""
from __future__ import annotations

import copy
import json
import math
from pathlib import Path
import uuid

from bootstrap_local_stand import HttpStatusError

POLICY = Path(__file__).resolve().parents[1] / "deployment/local-stand/factory-triage.json"
DELIVERY_EXAMPLE = POLICY.with_name("factory-delivery-example.json")


def completion_document() -> dict:
    """Read the example's configured process criteria from the reviewed repository assets."""
    repository = Path(__file__).resolve().parents[1]
    path = (repository / json.loads(POLICY.read_text())["completion_document"]).resolve()
    if not path.is_relative_to(repository):
        raise ValueError("example completion document must belong to the repository")
    return json.loads(path.read_text())


def prepare_project_fields(client, project: str, namespace) -> None:
    """Seed the configured example definitions once; published operator catalogs are authoritative."""
    path = f"/api/v1/projects/{project}/issue-property-definitions"
    catalog = client.get(path)
    if catalog["version"] != 0:
        return
    configured = json.loads(POLICY.read_text())["project_fields"]
    definition = {**catalog["definition"], **configured}
    key = uuid.uuid5(namespace, "example-fields/" + json.dumps(definition, sort_keys=True))
    client.post(path, str(key), {"expected_version": 0, "definition": definition})


def flow_draft(client, project: str, selection: dict, namespace, criteria: dict) -> dict:
    """The server derives forms and bindings; installation only reviews the resulting draft."""
    if selection.get("effects"):
        raise ValueError("stand reporting requires separately reviewed ordinary action settings")
    policy = json.loads(POLICY.read_text())
    configured = policy["example_preset"]
    base = f"/api/v1/projects/{project}/factory-presets"
    page = client.get(base)
    preset, = [item["reference"] for item in page["items"]
        if all(item["reference"][key] == value for key, value in configured.items())]
    request = {"preset": preset, "flow_id": str(uuid.uuid5(namespace,
            f"flow/{configured['identity']}/manual-v1")), "flow_only": True,
        "profiles": {alias: {key: entry[key] for key in ("role", "profile")}
            for alias, entry in selection["profiles"].items()},
        "context": copy.deepcopy(selection["context"]), "execution": copy.deepcopy(selection["execution"])}
    resolved = client.post(base + "/resolve", f"{namespace}-manual-v1-template", request)
    if resolved["diagnostics"] or resolved.get("flow") is None or resolved.get("dependencies"):
        raise ValueError("stand template requires review of its explicit dependencies before publication")
    flow = copy.deepcopy(resolved["flow"])
    for node in flow["root"]["nodes"]:
        if node["key"] in policy["step_instructions"]:
            node["task"] = policy["step_instructions"][node["key"]]
    # The template supplies the graph; installation retains its reviewed ceilings.
    flow["limits"] = {**policy["flow_limits"],
        "budget": copy.deepcopy(selection["execution"]["budget"]),
        "permissions": copy.deepcopy(selection["execution"]["permissions"])}
    flow["root"]["process"] = {"criteria": {"artifact": criteria, "recipients": list(selection["profiles"])}}
    return flow


def _delivery_profile(base, client, profiles, runtime, outcome, namespace, alias):
    if runtime not in profiles:
        candidates = [key for key in profiles if key.startswith(runtime + "-") and len(key) == len(runtime) + 13]
        if len(candidates) != 1:
            raise ValueError(f"Не найден однозначный профиль Delivery для шага {alias}")
        runtime = candidates[0]
    profile = profiles[runtime]
    reviewed = client.post(base + "/factory-execution-bindings/resolve", f"{namespace}-delivery-{alias}-binding", {
        "profile": profile["reference"], "capability": runtime, "result_outcome": outcome,
    })
    if reviewed.get("incompatibility") or not reviewed.get("build"):
        raise ValueError(f"Сервер отклонил профиль Delivery для шага {alias}")
    return {"role": profile["role"], "profile": profile["reference"], "build": reviewed["build"]}


def _delivery_command(commands, step, identity):
    choices = [item for item in commands if item["execution"].get("execution_contract", {}).get("identity") == identity]
    if len(choices) != 1:
        raise ValueError(f"Не найдена однозначная команда Delivery для шага {step['alias']}")
    command = choices[0]
    build = {**command["execution"], "result_outcome": step["outcome"]}
    for field in ("result_tool", "evidence"):
        if command.get(field):
            build[field] = command[field]
    if not command.get("output_definition") or not command.get("permissions"):
        raise ValueError(f"Для команды Delivery {step['alias']} отсутствует контракт результата или доступов")
    return {"build": build, "result": command["output_definition"], "permissions": command["permissions"]}


def _delivery_snapshot(catalog, fields, example):
    priorities = [row["id"] for row in catalog["definition"]["priorities"] if not row.get("retired", False)]
    return {"definition_version": catalog["version"],
            "fields": {alias: {"source": source, "required": alias in example["required_fields"]}
                       for alias, source in fields.items()},
            "choice_thresholds": example["choice_thresholds"],
            "admission": {"priority": {"field": "priority", "values": {
                value: round(100 * (len(priorities) - 1 - index) / max(1, len(priorities) - 1))
                for index, value in enumerate(priorities)}}, **example["admission"]}}


def _include_step_budgets(request, profiles):
    # Preset resolution validates node budgets before returning the editable graph.
    budget = request["execution"]["budget"].copy()
    selected = [step["profile"] for step in request["profiles"].values()]
    for profile in profiles.values():
        if profile["reference"] in selected:
            for field in budget:
                budget[field] = max(budget[field], profile["definition"]["budget"][field])
    for command in request["commands"].values():
        permissions = command["permissions"]
        outputs = permissions.get("outputs", {})
        budget["max_elapsed_millis"] = max(budget["max_elapsed_millis"], permissions.get("resources", {}).get("elapsed_millis", 0))
        budget["max_output_bytes"] = max(budget["max_output_bytes"], outputs.get("max_artifact_bytes", 0) + outputs.get("max_report_bytes", 0))
    request["execution"]["budget"] = budget


def _configure_delivery_flow(flow, repository, write_paths, example, criteria):
    root = flow["root"]
    root["name"] = "Delivery"
    root["code_sources"] = {"code": {"repository": repository, "selection": {"kind": "default_reference"},
                                     "access": "read_write", "scope": {"kind": "repository"}}}
    recipients = []
    for node in root["nodes"]:
        key = node["key"]
        if key in example["instructions"]:
            node["task"] = example["instructions"][key]
            recipients.append(key)
        if key == "publish_pull_request":
            published, = (outcome for outcome in node["outcomes"] if outcome["key"] == "published")
            published["issue_presentation"] = {"kind": "publication_v1"}
        if key not in example["code"]:
            node["code"] = {"kind": "none"}
            continue
        mode = example["code"][key]
        revision = ({"kind": "accepted_candidate", "node": "implementation", "outcome": "observed"}
                    if mode == "candidate" else {"kind": "admitted_base"})
        writable = mode == "write"
        node["code"] = {"kind": "source", "source": "code", "access": "read_write" if writable else "read_only",
                        "scope": {"kind": "repository"}, "revision": revision}
        builds = [node["build"]] if node.get("build") is not None else [
            candidate["build"] for candidate in node.get("profile_selection", {}).get("candidates", {}).values()]
        for build in builds:
            if writable:
                build["capture_write_paths"] = write_paths
            if build.get("capture_deliverables"):
                policy = build["capture_deliverables"]["policy"]
                policy["permitted_paths"] = write_paths
                for requirement in policy["required"]:
                    requirement["paths"] = write_paths
    root["process"] = {"criteria": {"artifact": criteria, "recipients": recipients}}
    repeats = math.prod(1 + edge["max_repeats"] for edge in root["transitions"])
    budget = {field: max(value, repeats * sum(node["budget"][field] * (1 + node.get("max_execution_retries", 0))
                                             for node in root["nodes"]))
              for field, value in root["execution"]["budget"].items()}
    root["execution"]["budget"] = flow["limits"]["budget"] = budget


def publish_delivery(client, project: str, repository_id: str, namespace, profiles: dict, write_paths: list[str]) -> dict:
    """Publish the stand's manual Delivery through the ordinary authoring owner."""
    import factory_triage_setup as triage

    configuration_id = str(uuid.uuid5(namespace, "configuration/delivery/stand-v1"))
    try:
        existing = client.get(f"/api/v1/factory-configurations/{configuration_id}/versions/1")["configuration"]
    except HttpStatusError as error:
        if error.status != 404:
            raise
    else:
        if existing["reference"]["project_id"] != project or existing["reference"]["id"] != configuration_id:
            raise ValueError("Сохранённая конфигурация Delivery принадлежит другой установке")
        return existing["reference"]

    example = json.loads(DELIVERY_EXAMPLE.read_text(encoding="utf-8"))
    base = f"/api/v1/projects/{project}"
    flow_id = str(uuid.uuid5(namespace, "flow/delivery/stand-v1"))
    capabilities = client.get(base + "/factory-authoring-capabilities")
    publication, = capabilities["candidate_publications"]
    repository_record = client.get(f"/api/v1/repositories/{repository_id}/versions/1")
    repository = {"project_id": project, "id": repository_id, "version": 1,
                  "definition_digest": repository_record["definition_digest"]}
    selected_suite = ("ui-tester-assertions" if repository_record["definition"]["repository_locator"] == example["ui_repository"]
                      else "tester-assertions")
    presets = {item["reference"]["version"]: item for item in client.get(base + "/factory-presets")["items"]
               if item["reference"]["identity"] == example["preset"]}
    available = {item["execution"].get("execution_contract", {}).get("identity") for item in capabilities["commands"]}
    version = next((version for version, identity in example["candidate_commands"].items()
                    if version in presets and identity + "-" + selected_suite in available), None)
    if version is None:
        raise ValueError("Не найден выпущенный шаблон Delivery с совместимой командой проверки кандидата")
    preset = presets[version]
    editor = preset["editor"]
    commands = {"tests_on_base": example["baseline_command"], "protected.validation": example["candidate_commands"][version]}
    policies = base + "/factory-policies"
    launch = client.get(policies + "/defaults")["defaults"]["launch_policy"]
    access, = (row["reference"]["reference"] for row in triage.project_policies(client, policies)
               if row["reference"]["kind"] == "access" and row["name"] == "Delivery")
    permission_record = client.get(f"{policies}/access/{access['id']}/versions/{access['version']}?digest={access['digest']}")
    permissions = permission_record["policy"]["policy"]["definition"]["permissions"]
    catalog = client.get(base + "/issue-property-definitions")
    request = {
        "preset": preset["reference"], "flow_id": flow_id, "flow_only": True,
        "profiles": {step["alias"]: _delivery_profile(base, client, profiles, example["profiles"][step["alias"]],
                                                        step["outcome"], namespace, step["alias"])
                     for step in editor["steps"] if step["kind"] == "reasoning"},
        "commands": {step["alias"]: _delivery_command(capabilities["commands"], step,
                                                        commands[step["alias"]] + "-" + selected_suite)
                     for step in editor["steps"] if step["kind"] == "build_command" and step["alias"] in commands},
        "publication": {field: publication[field] for field in ("plugin", "target", "permissions")},
        "execution": {"budget": editor["budget"], "permissions": permissions, "max_active_nodes": editor["max_active_nodes"]},
        "issue_snapshot": _delivery_snapshot(catalog, editor["issue_snapshot_fields"], example),
    }
    _include_step_budgets(request, profiles)
    resolved = client.post(base + "/factory-presets/resolve", f"{namespace}-delivery-template", request)
    if resolved["diagnostics"] or not resolved.get("flow") or resolved.get("dependencies"):
        raise ValueError(f"Не удалось согласовать шаблон Delivery: {resolved['diagnostics']}")
    criteria = client.post(base + "/input-documents", f"{namespace}-delivery-criteria", {
        "name": "Критерии завершения Delivery", "content": DELIVERY_EXAMPLE.with_suffix(".ru.md").read_text(encoding="utf-8"),
    })["artifact"]
    flow = resolved["flow"]
    scope = []
    for path in sorted(set(write_paths)):
        if not any(path.startswith(parent + "/") for parent in scope):
            scope.append(path)
    _configure_delivery_flow(flow, repository, scope, example, criteria)
    body = {"id": flow_id, "project_id": project, "definition": flow}
    preview = client.post("/api/v1/flow-definitions/validate", f"{namespace}-delivery-flow-review", body)
    if preview.get("diagnostics", {}).get("errors"):
        raise ValueError("Сервер отклонил публикацию Flow Delivery")
    reviewed = {key: preview[key] for key in ("closure", "limits", "data_schemas", "pools", "issue_snapshot") if key in preview}
    definition = {"flow": reviewed, "enabled": True, "admission_policy": {"project_policy": launch},
                  "permission_ceiling": {"project_policy": access}, "hard_budget": flow["limits"]["budget"],
                  "wip_limits": {"max_active_runs": 1, "max_active_nodes": editor["max_active_nodes"]}}
    configuration = {"id": configuration_id, "project_id": project, "definition": definition}
    validation = client.post("/api/v1/factory-configurations/validate", f"{namespace}-delivery-configuration-review", configuration)
    if validation.get("diagnostics", {}).get("errors"):
        raise ValueError("Сервер отклонил конфигурацию Delivery")
    definition["flow"] = client.post("/api/v1/flow-definitions", f"{namespace}-delivery-flow", body)["resource"]["flow"]
    return client.post("/api/v1/factory-configurations", f"{namespace}-delivery-configuration", configuration)["resource"]["configuration"]["reference"]
