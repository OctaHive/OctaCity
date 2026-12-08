"""Declare current native implementations without publishing Project definitions.

Rust derives output, permission and canonical contract identities from the native
compiler. This owner supplies the input protocol and explicit compatibility major;
its policy fingerprint excludes physical worker coordinates.
"""
from __future__ import annotations

import copy
import hashlib
import json
from collections.abc import Iterable, Iterator


SELECTION_FIELDS = ("build_configuration", "tool", "plugin", "model_or_tool")
DECLARATION_COLLECTIONS = ("execution_contracts", "retained_execution_implementations", "retained_execution_contracts")


def _toolchain_selection(row: dict) -> dict:
    return {key: copy.deepcopy(row[key]) for key in SELECTION_FIELDS}


def toolchain_key(row: dict) -> str:
    return json.dumps(_toolchain_selection(row), sort_keys=True)


def selection(row: dict) -> dict:
    """Normalize an installed selector, preserving an explicit static task digest."""
    selected = _toolchain_selection(row)
    if (task_digest := row.get("task_digest")) is not None:
        selected["task_digest"] = task_digest
    return selected


def compiler_selection(compiler: dict) -> dict:
    toolchain = compiler.get("toolchain")
    return {
        "build_configuration": compiler["build_configuration"],
        "tool": toolchain["executable"] if toolchain else compiler["executor"],
        "plugin": toolchain["plugin"] if toolchain else compiler["plugin"],
        "model_or_tool": toolchain["model"] if toolchain else compiler["identity"],
    }


def packaged_server_json(subcommand: str, payload: bytes, command: list[str] | None = None):
    import subprocess
    from local_stand_launcher import SERVER_IMAGE

    if command is None:
        command = ["docker", "run", "--rm", "--interactive", "--network", "none", "--read-only",
                   SERVER_IMAGE, subcommand]
    result = subprocess.run(command, input=payload, check=True, capture_output=True, timeout=30)
    return json.loads(result.stdout)


class CommandSelections:
    """Resolve declarations against installed profiles using Server's task digests."""

    def __init__(self, compilers: Iterable[dict]):
        self._compilers = [(compiler_selection(compiler), compiler) for compiler in compilers]
        self._exact = {}

    def _profiles(self, toolchain: dict) -> list[dict]:
        return [profile for native, profile in self._compilers if native == toolchain]

    def _qualified(self, toolchain: dict) -> list[tuple[dict, dict]]:
        key = toolchain_key(toolchain)
        if key not in self._exact:
            profiles = self._profiles(toolchain)
            commands = [profile for profile in profiles if "toolchain" not in profile]
            payload = json.dumps(commands, ensure_ascii=False, separators=(",", ":")).encode()
            bindings = packaged_server_json("factory-command-selections", payload) if commands else []
            if (not isinstance(bindings, list) or len(bindings) != len(commands)
                    or any(not isinstance(binding, dict) or not isinstance(binding.get("task_digest"), str)
                           or any(binding.get(field) != value for field, value in toolchain.items())
                           for binding in bindings)):
                raise ValueError("packaged server returned invalid command selectors")
            self._exact[key] = [*zip(commands, bindings, strict=True),
                                *((profile, toolchain) for profile in profiles if "toolchain" in profile)]
        return self._exact[key]

    def for_compiler(self, compiler: dict, toolchain: dict) -> dict:
        """Pin the selected command if its toolchain alone can match several profiles."""
        if len(self._profiles(toolchain)) == 1:
            return toolchain
        return next(binding for profile, binding in self._qualified(toolchain) if profile == compiler)

    def _resolve(self, row: dict, *, qualify: bool = False) -> dict | None:
        selector = selection(row)
        toolchain = _toolchain_selection(row)
        digest = selector.get("task_digest")
        if digest is None and not qualify and len(self._profiles(toolchain)) == 1:
            return toolchain
        bindings = [binding for _, binding in self._qualified(toolchain)
                    if digest is None or binding == selector]
        if bindings and all(binding == bindings[0] for binding in bindings):
            return bindings[0]
        return None

    def installed(self, row: dict) -> bool:
        return self._resolve(row) is not None

    def qualified(self, row: dict) -> dict | None:
        """Resolve a selector to the exact identity it has in this catalog."""
        return self._resolve(row, qualify=True)

    def matches(self, left: dict, right: dict) -> bool:
        left, right = selection(left), selection(right)
        if left == right:
            return True
        toolchain = _toolchain_selection(left)
        if toolchain != _toolchain_selection(right) or ("task_digest" in left) == ("task_digest" in right):
            return False
        pinned, implicit = (left, right) if "task_digest" in left else (right, left)
        return self.qualified(implicit) == pinned


def command_compilers(catalog: dict) -> Iterator[dict]:
    yield from catalog.get("commands", [])
    for row in catalog.get("protected_test_authors", []):
        yield row["command"]
    for kind in ("protected_validation", "promotions"):
        for row in catalog.get(kind, []):
            yield from row["profiles"]


def _pin_legacy_selections(catalog: dict, toolchain: dict, installed: CommandSelections) -> None:
    """Keep implicit bindings resolved against the inventory that originally owned them."""
    for collection in DECLARATION_COLLECTIONS:
        rows = catalog.get(collection, [])
        for index, row in enumerate(rows):
            if row.get("task_digest") is None and _toolchain_selection(row) == toolchain:
                if (pinned := installed.qualified(row)) is not None:
                    rows[index] = {**row, **pinned}


def logical_declaration(identity: str, major: int, input_schema: dict, *,
                        primary_schema: dict | None = None, semantics=None) -> dict:
    """Build the logical fields written alongside an exact installed selector."""
    encoded = json.dumps(semantics, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode()
    entry = {"identity": identity, "major": major, "input": copy.deepcopy(input_schema),
             "capabilities": [{"identity": identity + ".policy", "version": "v1",
                               "digest": hashlib.sha256(encoded).hexdigest()}]}
    if primary_schema is not None:
        entry["primary_schema"] = copy.deepcopy(primary_schema)
    return entry


def declaration_terms(row: dict) -> tuple:
    """Compare declared terms independently of native outputs and grants."""
    capabilities = frozenset((ref["identity"], ref["version"], ref["digest"])
                             for ref in row.get("capabilities", []))
    return row["identity"], row["major"], row["input"]["reference"], row.get("primary_schema"), capabilities


def declare(catalog: dict, declaration: dict, compiler: dict, *, retain_contract: bool = False) -> None:
    identity, major = declaration["identity"], declaration["major"]
    entry = {**declaration, **copy.deepcopy(compiler_selection(compiler))}
    entries = catalog.setdefault("execution_contracts", [])
    current = selection(entry)
    compilers = []
    if "program" in compiler:
        compilers = [installed for installed in command_compilers(catalog)
                     if installed["build_configuration"] == current["build_configuration"]
                     and compiler_selection(installed) == current]
        if compiler not in compilers:
            if compilers:
                _pin_legacy_selections(catalog, current, CommandSelections(compilers))
            compilers.append(compiler)
    selectors = CommandSelections(compilers)
    if compilers:
        current = selectors.for_compiler(compiler, current)
        entry.update(current)
    matches = selectors.matches
    retained = [marker for marker in catalog.get("retained_execution_implementations", [])
                if not matches(marker, current)]
    history = [row for row in catalog.get("retained_execution_contracts", []) if not matches(row, current)]
    for previous in entries:
        if (previous["identity"], previous["major"], previous["build_configuration"]["project_id"]) != (
                identity, major, compiler["build_configuration"]["project_id"]):
            continue
        native = selection(previous)
        if matches(native, current):
            continue
        if retain_contract:
            if previous not in history:
                history.append(previous)
        elif not any(matches(marker, native) for marker in retained):
            retained.append(native)
    catalog["retained_execution_implementations"] = retained
    if history or "retained_execution_contracts" in catalog:
        catalog["retained_execution_contracts"] = history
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
    declare(catalog, logical_declaration(identity, 1, runtime["parameters"], primary_schema=primary_schema,
            semantics=model_settings(compiler)), compiler)


def retain_available(catalog: dict) -> None:
    """Keep declarations consistent with the same native qualification projection."""
    if not any(catalog.get(name) for name in DECLARATION_COLLECTIONS):
        return
    selectors = CommandSelections((*catalog.get("codex", []), *command_compilers(catalog)))

    for name in DECLARATION_COLLECTIONS:
        if name in catalog:
            catalog[name] = [row for row in catalog[name] if selectors.installed(row)]
