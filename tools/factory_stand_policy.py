"""Read reviewed Factory defaults for stand tooling."""
import json
from pathlib import Path

from local_stand_build_inputs import BuildSnapshot
from verify_local_stand_inputs import github_clone_url, read_utf8

REPOSITORY = Path(__file__).resolve().parents[1]
STAND_INPUTS = REPOSITORY / "deployment/local-stand"
TRIAGE_POLICY = STAND_INPUTS / "factory-triage.json"
DELIVERY_EXAMPLE = STAND_INPUTS / "factory-delivery-example.json"
DELIVERY_CHECK_PLAN = REPOSITORY / "config/factory/presets/ticket-delivery/public-check-plan-v1.json"
DELIVERY_COMMAND_MAJOR = 1


def load_triage_policy() -> dict:
    """Read the current UTF-8 policy. Image inputs use their own Git snapshot."""
    return json.loads(TRIAGE_POLICY.read_text(encoding="utf-8"))


def load_delivery_example(snapshot: BuildSnapshot | None = None) -> dict:
    read_text = snapshot.read_text if snapshot else read_utf8
    return json.loads(read_text(DELIVERY_EXAMPLE))


def load_delivery_check_plan(snapshot: BuildSnapshot | None = None) -> dict:
    """Production reads the plan from the commit used to build Server."""
    read_text = snapshot.read_text if snapshot else read_utf8
    return json.loads(read_text(DELIVERY_CHECK_PLAN))


def same_github_repository(locator: str, expected: str) -> bool:
    source = github_clone_url(expected).lower()
    try:
        return github_clone_url(locator).lower() == source
    except ValueError:
        return False


def delivery_check_source(plan: dict) -> str:
    return plan["node_input_constants"]["protected_validation"]["repository_check_source"]


def delivery_test_suite(ui_environment: bool) -> str:
    return "ui-tester-assertions" if ui_environment else "tester-assertions"


def delivery_command_identity(command: str, ui_environment: bool) -> str:
    return f"{command}-{delivery_test_suite(ui_environment)}"


def is_delivery_verifier(contract: dict, identity: str) -> bool:
    return contract.get("identity") == identity and contract.get("major") == DELIVERY_COMMAND_MAJOR


def matching_repository_verifiers(commands: list[dict], identity: str, report: dict | None) -> list[dict]:
    """Find the Server's publishable commands for the exact repository verifier contract."""
    if report is None:
        return []
    return [command for command in commands
            if is_delivery_verifier(command["execution"].get("execution_contract") or {}, identity)
            and (command.get("output_definition") or {}).get("reference") == report]


def delivery_check_plan_for_repository(locator: str | None, *, snapshot: BuildSnapshot | None = None) -> dict | None:
    if locator is None or not load_delivery_example(snapshot).get("octacity_presets"):
        return None
    plan = load_delivery_check_plan(snapshot)
    return plan if same_github_repository(locator, delivery_check_source(plan)) else None
