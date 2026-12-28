"""Bounded file representation for the stand's Factory profile catalog."""

from __future__ import annotations

from collections import Counter
import copy
import json
from pathlib import Path

import local_stand_state as state


MAX_FACTORY_PROFILE_BYTES = 4 * 1024 * 1024
MAX_SHARED_PROGRAM_BYTES = 3 * MAX_FACTORY_PROFILE_BYTES
PROGRAMS = "protected_validation_programs"


def _json(value) -> bytes:
    return json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode()


def _verifiers(catalog: dict):
    for group in catalog.get("protected_validation", ()):
        yield from group["profiles"]


def _shared_program(value, programs: list[dict], sizes: list[int]) -> tuple[dict, int]:
    if type(value) is not int or not 0 <= value < len(programs):
        raise ValueError("Factory profile catalog has an invalid shared verifier program")
    return programs[value], sizes[value]


def load_runtime_catalog(path: Path) -> dict:
    description = "Factory profile catalog"
    payload = state.read_regular_file(path, description, max_bytes=MAX_FACTORY_PROFILE_BYTES,
                                      modes=frozenset({state.PRIVATE_FILE_MODE}))
    catalog = state.load_json_object(payload, description)
    if PROGRAMS not in catalog:
        return catalog
    programs = catalog.pop(PROGRAMS)
    if not isinstance(programs, list) or not all(isinstance(program, dict) for program in programs):
        raise ValueError("Factory profile catalog has an invalid verifier program table")
    sizes = [len(_json(program)) for program in programs]
    remaining = MAX_SHARED_PROGRAM_BYTES
    for profile in _verifiers(catalog):
        value = profile["program"]
        if isinstance(value, dict):
            continue
        program, size = _shared_program(value, programs, sizes)
        remaining -= size
        if remaining < 0:
            raise ValueError("Factory profile catalog exceeds its expanded verifier program budget")
        # Consumers stage independently mutable profiles. Do not alias their programs.
        profile["program"] = copy.deepcopy(program)
    return catalog


def encode_runtime_catalog(catalog: dict) -> bytes:
    """Keep legacy catalogs as-is when they fit; otherwise share exact verifier programs."""
    payload = _json(catalog)
    if len(payload) <= MAX_FACTORY_PROFILE_BYTES:
        return payload
    result = copy.deepcopy(catalog)
    profiles = list(_verifiers(result))
    keys = [_json(profile["program"]) for profile in profiles]
    counts = Counter(keys)
    programs, indices = [], {}
    expanded_bytes = 0
    for profile, key in zip(profiles, keys, strict=True):
        if counts[key] < 2:
            continue
        if key not in indices:
            indices[key] = len(programs)
            programs.append(profile["program"])
        profile["program"] = indices[key]
        expanded_bytes += len(key)
    if programs:
        result[PROGRAMS] = programs
    payload = _json(result)
    if len(payload) > MAX_FACTORY_PROFILE_BYTES:
        raise ValueError(f"Factory profile catalog exceeds its {MAX_FACTORY_PROFILE_BYTES}-byte limit after "
                         f"sharing repeated verifier programs ({len(payload)} bytes)")
    if expanded_bytes > MAX_SHARED_PROGRAM_BYTES:
        raise ValueError("Factory profile catalog exceeds its expanded verifier program budget")
    return payload
