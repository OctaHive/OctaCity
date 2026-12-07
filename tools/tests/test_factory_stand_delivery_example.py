"""Author a Delivery example without calling a Run or Source action."""

import copy
import sys
import unittest
import uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import factory_stand_flow as stand
from bootstrap_local_stand import HttpStatusError


class DeliveryExampleTests(unittest.TestCase):
    def test_prefers_delivery_with_coder_check_classification_on_a_clean_stand(self):
        self._check_seed("v6", "delivery-candidate-diagnostics-isolated-v2-tester-assertions", earlier="v5")

    def test_installs_the_reviewed_manual_delivery_and_reuses_it_on_resume(self):
        self._check_seed("v5", "delivery-candidate-diagnostics-isolated-v2-tester-assertions")

    def test_installs_delivery_with_the_released_v4_verifier(self):
        self._check_seed("v4", "delivery-candidate-isolated-v2-tester-assertions")

    def _check_seed(self, version, candidate_command, *, earlier=None):
        expected_profiles = {
            "specification_author": "delivery-coder", "implementation": "delivery-coder",
            "protected_tests": "delivery-tester-prepare", "review": "delivery-reviewer",
            "validation_classification": "delivery-reviewer", "delivery_devops": "delivery-devops",
        }
        commands = {
            "tests_on_base": "delivery-baseline-isolated-v2-tester-assertions",
            "protected.validation": candidate_command,
        }

        class Project:
            configuration = None
            writes = []

            def get(self, path):
                if path.startswith('/api/v1/factory-configurations/'):
                    if self.configuration is None:
                        raise HttpStatusError(path, 404)
                    return {"configuration": self.configuration}
                if path.endswith('/factory-presets'):
                    return {"next_cursor": None, "items": [{
                        "reference": {"identity": "ticket-delivery", "version": available_version},
                        "editor": {"budget": budget, "max_active_nodes": 1,
                                   "issue_snapshot_fields": {"priority": {"kind": "priority"},
                                                             "risk": {"kind": "property", "id": "risk"}},
                                   "steps": [{"alias": alias, "kind": "reasoning", "outcome": "observed"}
                                             for alias in expected_profiles] + [
                                             {"alias": alias, "kind": "build_command", "outcome": "observed"}
                                             for alias in commands] + [
                                             {"alias": "reproduction", "kind": "build_command", "outcome": "observed"}]},
                    } for available_version in ([earlier, version] if earlier else [version])]}
                if path.endswith('/issue-property-definitions'):
                    return {"version": 2, "definition": {"priorities": [{"id": "high"}, {"id": "low"}]}}
                if path.endswith('/factory-authoring-capabilities'):
                    return {"commands": [{"execution": {"execution_contract": {"identity": identity}},
                        "output_definition": {"reference": {"identity": alias}}, "permissions": {"mounts": []}}
                        for alias, identity in commands.items()],
                        "candidate_publications": [{
                        "plugin": {"identity": "publisher"}, "target": {"identity": "draft-pr"}, "permissions": {},
                    }]}
                if path.endswith('/factory-policies/defaults'):
                    return {"defaults": {"launch_policy": {"id": "launch"}, "access_profile": {"id": "triage"}}}
                if path.endswith('/factory-policies'):
                    return {"items": [{"name": "Delivery", "reference": {
                        "kind": "access", "reference": {"id": "delivery", "version": 1, "digest": "access"},
                    }}], "next_cursor": None}
                if '/factory-policies/access/' in path:
                    return {"policy": {"policy": {"definition": {"permissions": {"mounts": []}}}}}
                if path.startswith('/api/v1/repositories/'):
                    return {"definition_digest": "repo-digest", "definition": {"repository_locator": "https://github.com/x/y"}}
                raise AssertionError(path)

            def post(self, path, key, body):
                self.writes.append((path, copy.deepcopy(body)))
                if path.endswith('/factory-execution-bindings/resolve'):
                    return {"build": {"result_outcome": body["result_outcome"]}, "incompatibility": None}
                if path.endswith('/resolve'):
                    if body["execution"]["budget"]["max_tokens"] < 300:
                        raise AssertionError("the resolver requires the selected Coder budget to fit the Flow")
                    return {"diagnostics": [], "dependencies": [], "flow": {"root": {
                        "nodes": [{"key": "implementation", "kind": "reasoning", "budget": budget,
                                   "build": {}},
                                  {"key": "publish_pull_request", "kind": "trusted_action", "budget": budget,
                                   "outcomes": [{"key": "published"}, {"key": "rejected"}]},
                                  {"key": "requirements_needed", "kind": "deterministic_gate", "budget": budget}],
                        "execution": {"budget": budget}, "transitions": [],
                    }, "limits": {"budget": budget}, "data_schemas": []}}
                if path.endswith('/input-documents'):
                    return {"artifact": {"id": "criteria"}}
                if path == '/api/v1/flow-definitions/validate':
                    return {"closure": {"root": {"id": body["id"]}}, "limits": {}, "data_schemas": [],
                            "issue_snapshot": {"fields": {"risk": {}}}}
                if path == '/api/v1/flow-definitions':
                    return {"resource": {"flow": {"closure": {"root": {"id": body["id"]}},
                                                  "issue_snapshot": {"fields": {"risk": {}}}}}}
                if path == '/api/v1/factory-configurations/validate':
                    return {}
                if path == '/api/v1/factory-configurations':
                    self.configuration = {**body["definition"], "reference": {"id": body["id"], "project_id": "project"}}
                    return {"resource": {"configuration": self.configuration}}
                raise AssertionError(path)

        budget = {"max_attempts": 1, "max_elapsed_millis": 100, "max_tokens": 30,
                  "max_cost_micro_units": 40, "max_output_bytes": 50}
        client = Project()
        identity = uuid.uuid4()
        profiles = {runtime: {"role": {"id": "role-" + runtime}, "reference": {"id": "profile-" + runtime},
                              "definition": {"budget": {**budget, "max_tokens": 300}}}
                    for runtime in set(expected_profiles.values())}
        published = stand.publish_delivery(client, "project", "repo", identity, profiles, ["ui"])
        requests = dict(client.writes)
        resolved = requests['/api/v1/projects/project/factory-presets/resolve']
        self.assertEqual(resolved["preset"]["version"], version)
        self.assertEqual(resolved["issue_snapshot"]["definition_version"], 2)
        self.assertEqual(resolved["issue_snapshot"]["admission"]["allowed"]["work_kind"], ["feature_request", "defect"])
        self.assertEqual({name: row["profile"]["id"] for name, row in resolved["profiles"].items()},
                         {name: "profile-" + runtime for name, runtime in expected_profiles.items()})
        self.assertEqual({name: row["build"]["execution_contract"]["identity"] for name, row in resolved["commands"].items()},
                         commands)
        self.assertTrue(resolved["flow_only"])
        flow = requests['/api/v1/flow-definitions']["definition"]
        self.assertEqual(flow["root"]["name"], "Delivery")
        self.assertEqual(flow["root"]["nodes"][0]["build"]["capture_write_paths"], ["ui"])
        self.assertRegex(flow["root"]["nodes"][0]["task"][0], "[А-Яа-я]")
        implementation = " ".join(flow["root"]["nodes"][0]["task"])
        self.assertIn("один итоговый результат каждой обязательной проверки конечного кандидата", implementation)
        self.assertIn("ожидаемый TDD Red и предыдущие попытки оставляй в журнале выполнения", implementation)
        if version == "v6":
            self.assertIn("blocker_reason", implementation)
            self.assertIn("baseline_failure", implementation)
            self.assertIn("environment_failure", implementation)
        self.assertEqual(flow["root"]["nodes"][2].get("code"), {"kind": "none"})
        published_outcome, rejected_outcome = flow["root"]["nodes"][1]["outcomes"]
        self.assertEqual(published_outcome["issue_presentation"], {"kind": "publication_v1"})
        self.assertNotIn("issue_presentation", rejected_outcome)
        self.assertRegex(requests['/api/v1/projects/project/input-documents']["content"], "[А-Яа-я]")
        config = requests['/api/v1/factory-configurations']["definition"]
        self.assertTrue(config["enabled"])
        self.assertEqual(config["permission_ceiling"]["project_policy"]["id"], "delivery")
        self.assertIn("issue_snapshot", config["flow"])
        count = len(client.writes)
        self.assertEqual(stand.publish_delivery(client, "project", "repo", identity, {}, ["ui"]), published)
        self.assertEqual(len(client.writes), count)
