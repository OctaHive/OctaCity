"""Read reviewed Triage defaults from the stand tooling checkout."""
import json
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parents[1]
STAND_INPUTS = REPOSITORY / "deployment/local-stand"
TRIAGE_POLICY = STAND_INPUTS / "factory-triage.json"


def load_triage_policy() -> dict:
    """Read the current UTF-8 policy. Image inputs use their own Git snapshot."""
    return json.loads(TRIAGE_POLICY.read_text(encoding="utf-8"))
