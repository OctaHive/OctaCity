"""Resolve the configured stand example through ordinary read-only Factory authoring."""
from __future__ import annotations

import copy
import json
import math
import uuid

from bootstrap_local_stand import HttpStatusError
import factory_stand_policy
from local_stand_build_inputs import BuildSnapshot
from verify_local_stand_inputs import read_utf8

def completion_document() -> dict:
    """Read the example's configured process criteria from the reviewed repository assets."""
    repository = factory_stand_policy.REPOSITORY
    path = (repository / factory_stand_policy.load_triage_policy()["completion_document"]).resolve()
    if not path.is_relative_to(repository):
        raise ValueError("example completion document must belong to the repository")
    return json.loads(path.read_text(encoding="utf-8"))


def read_seed_flow(client, project: str, identity: str) -> dict | None:
    """Read the exact initial Flow publication for an interrupted installation."""
    try:
        retained = client.get(f"/api/v1/flow-definitions/{identity}/versions/1")
    except HttpStatusError as error:
        if error.status != 404:
            raise
        return None
    flow = retained["flow"]
    reference = flow["closure"]["root"]
    if (retained["project_id"], reference["id"], reference["version"]) != (project, identity, 1):
        raise ValueError("stand Flow differs from its retained identity")
    return flow


def prepare_project_fields(client, project: str, namespace) -> None:
    """Seed the configured example definitions once; published operator catalogs are authoritative."""
    path = f"/api/v1/projects/{project}/issue-property-definitions"
    catalog = client.get(path)
    if catalog["version"] != 0:
        return
    configured = factory_stand_policy.load_triage_policy()["project_fields"]
    definition = {**catalog["definition"], **configured}
    key = uuid.uuid5(namespace, "example-fields/" + json.dumps(definition, sort_keys=True))
    client.post(path, str(key), {"expected_version": 0, "definition": definition})


def flow_draft(client, project: str, selection: dict, namespace, criteria: dict) -> dict:
    """The server derives forms and bindings; installation only reviews the resulting draft."""
    if selection.get("effects"):
        raise ValueError("stand reporting requires separately reviewed ordinary action settings")
    policy = factory_stand_policy.load_triage_policy()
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


def _delivery_command(commands, step, identity, *, required_version=None):
    if required_version is None:
        choices = [item for item in commands
                   if (item["execution"].get("execution_contract") or {}).get("identity") == identity]
    else:
        expected = (step.get("result") or {}).get("reference")
        # A logical command identity can retain programs with older report schemas.
        choices = factory_stand_policy.matching_repository_verifiers(commands, identity, expected)
        if not choices:
            report = (f" с отчётом {expected['identity']} {expected['version']} ({expected['digest']})"
                      if expected else " с отчётом из пресета")
            raise ValueError(f"Delivery {required_version} требует verifier {identity}{report}. "
                             "Проверьте установку профилей Delivery")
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


def _configure_delivery_flow(flow, repository, write_paths, example, criteria, version):
    root = flow["root"]
    root["name"] = "Delivery"
    root["code_sources"] = {"code": {"repository": repository, "selection": {"kind": "default_reference"},
                                     "access": "read_write", "scope": {"kind": "repository"}}}
    instructions = example["instructions"] | example.get("versioned_instructions", {}).get(version, {})
    recipients = []
    for node in root["nodes"]:
        key = node["key"]
        if key in instructions:
            if instructions[key] is not None:
                node["task"] = instructions[key]
            recipients.append(key)
        if key == "review":
            node["task"] = [*(node.get("task") or []), factory_stand_policy.DELIVERY_REVIEW_FINAL_CHECKS]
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


def _delivery_flow_draft(client, project: str, repository_id: str, flow_id: str, namespace,
                         profiles: dict, write_paths: list[str], permissions: dict,
                         snapshot: BuildSnapshot | None) -> dict:
    read_text = snapshot.read_text if snapshot else read_utf8
    example = factory_stand_policy.load_delivery_example(snapshot)
    base = f"/api/v1/projects/{project}"
    capabilities = client.get(base + "/factory-authoring-capabilities")
    publication, = capabilities["candidate_publications"]
    repository_record = client.get(f"/api/v1/repositories/{repository_id}/versions/1")
    repository = {"project_id": project, "id": repository_id, "version": 1,
                  "definition_digest": repository_record["definition_digest"]}
    specific_versions = example.get("octacity_presets", [])
    source = (factory_stand_policy.delivery_check_source(factory_stand_policy.load_delivery_check_plan(snapshot))
              if specific_versions else example["ui_repository"])
    is_octacity = factory_stand_policy.same_github_repository(repository_record["definition"]["repository_locator"], source)
    presets = {item["reference"]["version"]: item for item in client.get(base + "/factory-presets")["items"]
               if item["reference"]["identity"] == example["preset"]}
    candidate_commands = example["candidate_commands"]
    required_version = next((version for version in specific_versions if is_octacity and version in presets), None)
    version = required_version
    if version is None:
        available = {item["execution"].get("execution_contract", {}).get("identity") for item in capabilities["commands"]}
        neutral_versions = example.get("repository_neutral_presets", candidate_commands)
        version = next((version for version in neutral_versions
                        if version not in specific_versions and version in presets
                        and factory_stand_policy.delivery_command_identity(candidate_commands[version], is_octacity) in available), None)
        if version is None:
            raise ValueError("Не найден выпущенный шаблон Delivery с совместимой командой проверки кандидата")
    preset = presets[version]
    editor = preset["editor"]
    verifier_step = "protected.validation"
    commands = {"tests_on_base": example["baseline_command"], verifier_step: candidate_commands[version]}
    selected_commands = {
        step["alias"]: _delivery_command(
            capabilities["commands"], step, factory_stand_policy.delivery_command_identity(commands[step["alias"]], is_octacity),
            required_version=required_version if step["alias"] == verifier_step else None,
        )
        for step in editor["steps"] if step["kind"] == "build_command" and step["alias"] in commands
    }
    catalog = client.get(base + "/issue-property-definitions")
    request = {
        "preset": preset["reference"], "flow_id": flow_id, "flow_only": True,
        "profiles": {step["alias"]: _delivery_profile(base, client, profiles, example["profiles"][step["alias"]],
                                                        step["outcome"], namespace, step["alias"])
                     for step in editor["steps"] if step["kind"] == "reasoning"},
        "commands": selected_commands,
        "publication": {field: publication[field] for field in ("plugin", "target", "permissions")},
        "execution": {"budget": editor["budget"], "permissions": permissions, "max_active_nodes": editor["max_active_nodes"]},
        "issue_snapshot": _delivery_snapshot(catalog, editor["issue_snapshot_fields"], example),
    }
    if version in specific_versions:
        request["repository"] = repository
    _include_step_budgets(request, profiles)
    resolved = client.post(base + "/factory-presets/resolve", f"{namespace}-delivery-template", request)
    if resolved["diagnostics"] or not resolved.get("flow") or resolved.get("dependencies"):
        raise ValueError(f"Не удалось согласовать шаблон Delivery: {resolved['diagnostics']}")
    criteria = client.post(base + "/input-documents", f"{namespace}-delivery-criteria", {
        "name": "Критерии завершения Delivery",
        "content": read_text(factory_stand_policy.DELIVERY_EXAMPLE.with_suffix(".ru.md")),
    })["artifact"]
    flow = resolved["flow"]
    scope = []
    for path in sorted(set(write_paths)):
        if not any(path.startswith(parent + "/") for parent in scope):
            scope.append(path)
    _configure_delivery_flow(flow, repository, scope, example, criteria, version)
    return flow


def publish_delivery(client, project: str, repository_id: str, namespace, profiles: dict, write_paths: list[str], *,
                     snapshot: BuildSnapshot | None = None) -> dict:
    """Publish or finish the stand's manual Delivery through ordinary authoring."""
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

    flow_id = str(uuid.uuid5(namespace, "flow/delivery/stand-v1"))
    flow = read_seed_flow(client, project, flow_id)
    policies = f"/api/v1/projects/{project}/factory-policies"
    launch = client.get(policies + "/defaults")["defaults"]["launch_policy"]
    access, = (row["reference"]["reference"] for row in triage.project_policies(client, policies)
               if row["reference"]["kind"] == "access" and row["name"] == "Delivery")
    body = None
    if flow is None:
        path = f"{policies}/access/{access['id']}/versions/{access['version']}?digest={access['digest']}"
        permissions = client.get(path)["policy"]["policy"]["definition"]["permissions"]
        draft = _delivery_flow_draft(client, project, repository_id, flow_id, namespace,
                                     profiles, write_paths, permissions, snapshot)
        body = {"id": flow_id, "project_id": project, "definition": draft}
        preview = client.post("/api/v1/flow-definitions/validate", f"{namespace}-delivery-flow-review", body)
        if preview.get("diagnostics", {}).get("errors"):
            raise ValueError("Сервер отклонил публикацию Flow Delivery")
        flow = {key: preview[key] for key in ("closure", "limits", "data_schemas", "pools", "issue_snapshot")
                if key in preview}

    limits = flow["limits"]
    definition = {"flow": flow, "enabled": True, "admission_policy": {"project_policy": launch},
                  "permission_ceiling": {"project_policy": access}, "hard_budget": limits["budget"],
                  "wip_limits": {"max_active_runs": 1, "max_active_nodes": limits["max_wip"]}}
    configuration = {"id": configuration_id, "project_id": project, "definition": definition}
    validation = client.post("/api/v1/factory-configurations/validate", f"{namespace}-delivery-configuration-review", configuration)
    if validation.get("diagnostics", {}).get("errors"):
        raise ValueError("Сервер отклонил конфигурацию Delivery")
    if body is not None:
        definition["flow"] = client.post("/api/v1/flow-definitions", f"{namespace}-delivery-flow", body)["resource"]["flow"]
    return client.post("/api/v1/factory-configurations", f"{namespace}-delivery-configuration", configuration)["resource"]["configuration"]["reference"]


def _published_flow_draft(flow: dict) -> dict:
    closure = flow["closure"]
    root, = (definition for definition in closure["definitions"] if definition["reference"] == closure["root"])
    draft = copy.deepcopy({**flow, "root": root})
    del draft["closure"], draft["root"]["reference"]
    return draft


def update_delivery_review(client, configuration_id: str) -> dict:
    """Publish the review and gate corrections against explicit current versions."""
    configuration_path = f"/api/v1/factory-configurations/{configuration_id}"
    configuration = client.get(configuration_path)["configuration"]
    reference = configuration["reference"]
    pinned_flow = configuration["flow"]
    pinned = pinned_flow["closure"]["root"]
    original = _published_flow_draft(pinned_flow)
    draft = copy.deepcopy(original)
    nodes = {node["key"]: node for node in draft["root"]["nodes"]}
    reviewer = nodes.get("review", {})
    if reviewer.get("kind") != "reasoning" or nodes.get("implementation_rework_entry", {}).get("kind") != "deterministic_gate":
        raise ValueError("Выбранная Configuration не содержит шаги ревью и возврата Delivery")
    instruction = factory_stand_policy.DELIVERY_REVIEW_FINAL_CHECKS
    tasks = reviewer.get("task") or []
    if instruction not in tasks:
        reviewer["task"] = [*tasks, instruction]
    limit = json.loads(read_utf8(factory_stand_policy.DELIVERY_GATE_BUDGET))
    for node in nodes.values():
        if (node["kind"] == "deterministic_gate"
                and node["budget"]["max_elapsed_millis"] == limit["previous_max_elapsed_millis"]):
            node["budget"]["max_elapsed_millis"] = limit["max_elapsed_millis"]
    if original == draft:
        return reference

    project = reference["project_id"]
    flow_path = f"/api/v1/flow-definitions/{pinned['id']}"
    head = client.get(flow_path)
    flow = head["flow"]
    key = f"{configuration_id}-delivery-review-v{reference['version']}"
    if head["project_id"] != project:
        raise ValueError("Flow Delivery принадлежит другому проекту")
    publish_flow = flow["closure"]["root"] == pinned
    if publish_flow:
        body = {"id": pinned["id"], "project_id": project, "definition": draft}
        preview = client.post("/api/v1/flow-definitions/validate", key + "-flow-check", body,
                              expected_version=pinned["version"])
        if preview["diagnostics"]["errors"]:
            raise ValueError("Сервер отклонил изменение Flow Delivery")
        flow = {field: value for field, value in preview.items() if field != "diagnostics"}
    elif _published_flow_draft(flow) != draft:
        raise ValueError("У Flow Delivery есть более новая версия с другими настройками")

    definition = {**configuration, "flow": flow}
    del definition["reference"]
    body = {"id": configuration_id, "project_id": project, "definition": definition}
    version = reference["version"]
    preview = client.post("/api/v1/factory-configurations/validate", key + "-configuration-check", body,
                          expected_version=version)
    if preview["diagnostics"]["errors"]:
        raise ValueError("Сервер отклонил изменение Configuration Delivery")
    if publish_flow:
        published = client.post(flow_path + "/versions", key + "-flow", {"definition": draft},
                                expected_version=pinned["version"])["resource"]["flow"]
        if published["closure"]["root"] != flow["closure"]["root"]:
            raise ValueError("Опубликованная версия Flow Delivery отличается от проверенной")
        definition["flow"] = published
    return client.post(configuration_path + "/versions", key + "-configuration", {"definition": definition},
                       expected_version=version)["resource"]["configuration"]["reference"]
