"""Internal file-count guard for new stand execution quotas; byte budgets stay explicit."""
from __future__ import annotations

import copy


OUTPUT_FILE_SAFETY_LIMIT = 4096


def with_internal_output_counts(outputs: dict, *, prefix: str = "") -> dict:
    """Derive technical counts from enabled byte budgets without changing those budgets.

    The two existing wire shapes use either artifact_bytes or max_artifact_bytes.
    Retained signed executions and published profiles must not be normalized here.
    """
    result = copy.deepcopy(outputs)
    for kind in ("artifact", "report"):
        result[f"{prefix}{kind}_count"] = OUTPUT_FILE_SAFETY_LIMIT if result.get(f"{prefix}{kind}_bytes", 0) > 0 else 0
    return result


def has_internal_output_counts(outputs: dict, *, prefix: str = "") -> bool:
    """Identify generated quotas that still need the byte-budget model migration."""
    expected = with_internal_output_counts(outputs, prefix=prefix)
    return all(outputs.get(f"{prefix}{kind}_count", 0) == expected[f"{prefix}{kind}_count"]
               for kind in ("artifact", "report"))
