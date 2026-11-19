"""Declare current native implementations without publishing Project definitions.

Rust derives output, permission and canonical contract identities from the native
compiler. This owner supplies the input protocol and explicit compatibility major;
its policy fingerprint excludes physical worker coordinates.
"""
from __future__ import annotations

import copy
import hashlib
import json


def declare(catalog: dict, identity: str, major: int, compiler: dict, input_schema: dict,
            *, primary_schema: dict | None = None, semantics=None) -> None:
    toolchain = compiler.get("toolchain")
    tool = toolchain["executable"] if toolchain else compiler["executor"]
    model = toolchain["model"] if toolchain else compiler["identity"]
    encoded = json.dumps(semantics, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode()
    entry = {"identity": identity, "major": major, "input": copy.deepcopy(input_schema),
             "capabilities": [{"identity": identity + ".policy", "version": "v1",
                               "digest": hashlib.sha256(encoded).hexdigest()}],
             "build_configuration": copy.deepcopy(compiler["build_configuration"]),
             "tool": copy.deepcopy(tool), "plugin": copy.deepcopy(toolchain["plugin"] if toolchain else compiler["plugin"]),
             "model_or_tool": copy.deepcopy(model)}
    if primary_schema is not None:
        entry["primary_schema"] = copy.deepcopy(primary_schema)
    entries = catalog.setdefault("execution_contracts", [])
    def selection(row):
        return {key: copy.deepcopy(row[key]) for key in ("build_configuration", "tool", "plugin", "model_or_tool")}
    current = selection(entry)
    retained = [native for native in catalog.get("retained_execution_implementations", []) if native != current]
    for previous in entries:
        if (previous["identity"], previous["major"], previous["build_configuration"]["project_id"]) != (
                identity, major, compiler["build_configuration"]["project_id"]):
            continue
        native = selection(previous)
        if native != current and native not in retained:
            retained.append(native)
    catalog["retained_execution_implementations"] = retained
    entries[:] = [row for row in entries if (row["identity"], row["major"], row["build_configuration"]["project_id"])
                  != (identity, major, compiler["build_configuration"]["project_id"])]
    entries.append(entry)


def runtime_settings(runtime: dict) -> dict:
    """Semantic settings retain identity and authority, excluding worker coordinates."""
    value = copy.deepcopy(runtime)
    ceiling = value["ceiling"]
    ceiling.pop("build_configuration", None)
    executable = ceiling.get("toolchain", {}).get("executable")
    if executable is not None:
        logical = {"identity": executable["identity"]}
        ceiling["toolchain"]["executable"] = logical
        permissions = ceiling.get("permissions", {})
        if "executables" in permissions:
            permissions["executables"] = [logical if item == executable else item for item in permissions["executables"]]
        for command in permissions.get("commands", []):
            if command["executable"] == executable:
                command["executable"] = logical
    return value


def model_settings(compiler: dict, runtime: dict | None = None):
    """Normalize only known executor coordinates; model parameters stay opaque and exact."""
    value = copy.deepcopy({key: item for key, item in compiler.items() if key not in {
        "build_configuration", "pipeline_node", "toolchain", "project_permissions", "local_permissions"}})
    value["plugin"] = compiler["toolchain"]["plugin"]
    value["model"] = compiler["toolchain"]["model"]
    value["enforcement"] = sorted(compiler.get("local_permissions", {}).get("enforceable", []))
    inventory = value.get("protected_tests", {}).get("inventory")
    if inventory is not None and inventory["tool"] == compiler["toolchain"]["executable"]:
        inventory["tool"] = {"identity": compiler["toolchain"]["executable"]["identity"]}
    return value if runtime is None else (value, runtime_settings(runtime))


def declare_model(catalog: dict, identity: str, compiler: dict, runtime: dict, primary_schema: dict) -> None:
    declare(catalog, identity, 1, compiler, runtime["parameters"], primary_schema=primary_schema,
            semantics=model_settings(compiler))


def retain_available(catalog: dict) -> None:
    """Keep declarations consistent with the same native qualification projection."""
    if not ("execution_contracts" in catalog or "retained_execution_implementations" in catalog):
        return
    compilers = [*catalog.get("codex", []), *catalog.get("commands", []),
                 *(row["command"] for row in catalog.get("protected_test_authors", [])),
                 *(profile for kind in ("protected_validation", "promotions")
                   for row in catalog.get(kind, []) for profile in row["profiles"])]
    def matches(declaration, compiler):
        toolchain = compiler.get("toolchain")
        tool = toolchain["executable"] if toolchain else compiler["executor"]
        model = toolchain["model"] if toolchain else compiler["identity"]
        return (declaration["build_configuration"], declaration["tool"], declaration["plugin"], declaration["model_or_tool"]) == (
            compiler["build_configuration"], tool, toolchain["plugin"] if toolchain else compiler["plugin"], model)
    for name in ("execution_contracts", "retained_execution_implementations"):
        if name in catalog:
            catalog[name] = [row for row in catalog[name] if any(matches(row, compiler) for compiler in compilers)]
