"""Author a Delivery example without calling a Run or Source action."""

import copy
import json
import sys
import tempfile
import unittest
import uuid
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import factory_stand_flow as stand
from bootstrap_local_stand import HttpStatusError
from local_stand_build_inputs import BuildSnapshot
from test_factory_delivery_ui import git


V7_VERIFIER = "delivery-candidate-repository-checks-isolated-v2-ui-tester-assertions"
V7_REPORT = {"identity": "factory.base.protected_validation_report", "version": "v3", "digest": "a" * 64}
CHECK_PLAN_PRESETS = ("v7", "v8", "v9")


class DeliveryPresetAliasTests(unittest.TestCase):
    def test_rejects_an_alias_with_a_direct_contract(self):
        for field, entry in (
            ("candidate_commands", "custom-candidate"),
            ("versioned_instructions", {"implementation": ["Custom review"]}),
        ):
            with self.subTest(field=field):
                document = {
                    "preset_contract_aliases": {"v8": "v7"},
                    "candidate_commands": {"v7": "shared-candidate"},
                    "versioned_instructions": {"v7": {"implementation": None}},
                }
                document[field]["v8"] = entry
                with self.assertRaisesRegex(ValueError, rf"v8.*{field}"):
                    self._load(document)

    def test_rejects_an_unknown_or_indirect_alias_target(self):
        for aliases, target in (
            ({"v8": "v77"}, "v77"),
            ({"v9": "v7", "v8": "v9"}, "v9"),
            ({"v8": "v8"}, "v8"),
        ):
            with self.subTest(aliases=aliases):
                with self.assertRaisesRegex(ValueError, rf"v8.*{target}.*candidate_commands"):
                    self._load({"preset_contract_aliases": aliases, "candidate_commands": {"v7": "shared-candidate"}})

    def test_reports_malformed_aliases_as_configuration_errors(self):
        for aliases in ([], None, {"v8": ["v7"]}, {"v8": ""}, {"": "v7"}):
            with self.subTest(aliases=aliases), self.assertRaisesRegex(ValueError, "preset_contract_aliases"):
                self._load({"preset_contract_aliases": aliases, "candidate_commands": {"v7": "shared-candidate"}})

    def test_reports_malformed_contract_sections_when_an_alias_uses_them(self):
        for field in ("candidate_commands", "versioned_instructions"):
            with self.subTest(field=field), self.assertRaisesRegex(ValueError, field):
                self._load({
                    "preset_contract_aliases": {"v8": "v7"},
                    "candidate_commands": {"v7": "shared-candidate"},
                } | {field: None})

    def test_preserves_legacy_explicit_contracts_without_aliases(self):
        document = {
            "candidate_commands": {"v7": "shared-candidate", "v8": "custom-candidate"},
            "versioned_instructions": {"v7": {"implementation": None}, "v8": {"implementation": ["Custom review"]}},
        }
        self.assertEqual(self._load(document), document)

    def test_rejects_invalid_repository_neutral_presets(self):
        document = {"candidate_commands": {"v6": "neutral", "v9": "repository-specific"},
                    "octacity_presets": ["v9"]}
        for preference, detail in (
            (None, "list"), ("v6", "list"), ([], "list"), ([6], "list"), ([" "], "list"),
            (["v6", "v6"], "duplicate"), (["v3", "v6"], "v3.*candidate_commands"),
            (["v9"], "v9.*octacity_presets"),
        ):
            with self.subTest(preference=preference):
                with self.assertRaisesRegex(ValueError, rf"repository_neutral_presets.*{detail}"):
                    self._load({**document, "repository_neutral_presets": preference})

    def test_repository_neutral_preferences_use_resolved_aliases_in_order(self):
        example = self._load({"candidate_commands": {"v6": "neutral"},
                              "preset_contract_aliases": {"v10": "v6"},
                              "repository_neutral_presets": ["v10", "v6"]})
        self.assertEqual(example["repository_neutral_presets"], ["v10", "v6"])
        self.assertEqual(example["candidate_commands"]["v10"], "neutral")

    def _load(self, document: dict) -> dict:
        policy = stand.factory_stand_policy
        with tempfile.TemporaryDirectory() as directory:
            example = Path(directory) / "factory-delivery-example.json"
            example.write_text(json.dumps(document), encoding="utf-8")
            with mock.patch.object(policy, "DELIVERY_EXAMPLE", example):
                return policy.load_delivery_example()


class DeliveryExampleTests(unittest.TestCase):
    def test_interrupted_install_finishes_configuration_with_the_published_flow(self):
        project, namespace = str(uuid.uuid4()), uuid.uuid4()
        flow_id = str(uuid.uuid5(namespace, "flow/delivery/stand-v1"))
        configuration_id = str(uuid.uuid5(namespace, "configuration/delivery/stand-v1"))
        flow_ref = {"id": flow_id, "version": 1, "digest": "a" * 64}
        budget = {"max_attempts": 17, "max_elapsed_millis": 37_000, "max_tokens": 30,
                  "max_cost_micro_units": 40, "max_output_bytes": 50}
        flow = {"closure": {"root": flow_ref}, "limits": {"budget": budget, "max_wip": 3},
                "data_schemas": [], "issue_snapshot": {"fields": {"risk": {}}}}
        reference = {"id": configuration_id, "project_id": project, "version": 1}
        access = {"id": "delivery", "version": 2, "digest": "b" * 64}
        configuration = {"id": configuration_id, "project_id": project, "definition": {
            "flow": flow, "enabled": True, "admission_policy": {"project_policy": {"id": "launch"}},
            "permission_ceiling": {"project_policy": access}, "hard_budget": budget,
            "wip_limits": {"max_active_runs": 1, "max_active_nodes": 3},
        }}
        writes = []

        class Client:
            published = False

            def get(self, path):
                if path == f"/api/v1/factory-configurations/{configuration_id}/versions/1":
                    if self.published:
                        return {"configuration": {"reference": reference}}
                    raise HttpStatusError(path, 404)
                if path == f"/api/v1/flow-definitions/{flow_id}/versions/1":
                    return {"project_id": project, "flow": copy.deepcopy(flow)}
                if path.endswith("/factory-policies/defaults"):
                    return {"defaults": {"launch_policy": {"id": "launch"}}}
                if path.endswith("/factory-policies"):
                    return {"items": [{"name": "Delivery", "reference": {"kind": "access", "reference": access}}],
                            "next_cursor": None}
                raise AssertionError(path)

            def post(self, path, key, body):
                writes.append((path, copy.deepcopy(body)))
                if path == "/api/v1/factory-configurations/validate":
                    return {}
                if path == "/api/v1/factory-configurations":
                    self.published = True
                    return {"resource": {"configuration": {"reference": reference}}}
                raise AssertionError(path)

        client = Client()
        with mock.patch.object(stand.factory_stand_policy, "load_delivery_example",
                               side_effect=AssertionError("recovery must reuse the Flow before selecting a preset")):
            self.assertEqual(stand.publish_delivery(client, project, "repo", namespace, {}, []), reference)
            self.assertEqual(stand.publish_delivery(client, project, "repo", namespace, {}, []), reference)
        self.assertEqual(writes, [("/api/v1/factory-configurations/validate", configuration),
                                  ("/api/v1/factory-configurations", configuration)])

    def test_prefers_delivery_v9_with_the_same_verifier_as_v7(self):
        self._check_seed("v9", V7_VERIFIER, earlier="v8", additional="v10",
                         repository="https://github.com/OctaHive/OctaCity")

    def test_prefers_delivery_v8_with_the_same_verifier_as_v7(self):
        self._check_seed("v8", V7_VERIFIER, earlier="v7", repository="https://github.com/OctaHive/OctaCity")

    def test_prefers_delivery_with_checks_assigned_to_their_execution_stage(self):
        for repository in ("https://github.com/OctaHive/OctaCity", "https://github.com/octahive/octacity.git"):
            with self.subTest(repository=repository):
                self._check_seed("v7", V7_VERIFIER,
                                 earlier="v6", repository=repository)

    def test_other_repositories_prefer_the_new_repository_neutral_preset(self):
        self._check_seed("v10", "delivery-candidate-diagnostics-isolated-v2-tester-assertions",
                         earlier="v6", additional="v9")

    def test_other_repositories_can_still_install_v6_on_an_older_server(self):
        self._check_seed("v6", "delivery-candidate-diagnostics-isolated-v2-tester-assertions", earlier="v7")

    def test_octacity_v7_requires_its_verifier_before_creating_a_flow(self):
        self._check_seed("v6", "delivery-candidate-diagnostics-isolated-v2-ui-tester-assertions",
                         earlier="v7", repository="https://github.com/OctaHive/OctaCity",
                         expected_error="Delivery v7.*verifier")

    def test_octacity_v7_reports_a_mismatched_verifier_digest_before_creating_a_flow(self):
        for revision in ("v2", "v3"):
            with self.subTest(revision=revision):
                self._check_seed("v7", V7_VERIFIER, earlier="v6", repository="https://github.com/OctaHive/OctaCity",
                    verifier_reports=[{**V7_REPORT, "version": revision, "digest": "b" * 64}],
                    expected_error=f"Delivery v7.*verifier.*{V7_REPORT['digest']}")

    def test_octacity_v7_selects_the_exact_report_among_verifiers_with_the_same_identity(self):
        self._check_seed("v7", V7_VERIFIER, earlier="v6", repository="https://github.com/OctaHive/OctaCity",
            verifier_reports=[{**V7_REPORT, "digest": "b" * 64}, V7_REPORT])

    def test_octacity_v7_selects_the_installed_command_major(self):
        self._check_seed("v7", V7_VERIFIER, earlier="v6", repository="https://github.com/OctaHive/OctaCity",
            verifier_reports=[V7_REPORT, V7_REPORT], verifier_majors=[2, 1])

    def test_octacity_with_an_older_server_can_still_install_v6(self):
        self._check_seed("v6", "delivery-candidate-diagnostics-isolated-v2-ui-tester-assertions",
                         repository="https://github.com/OctaHive/OctaCity")

    def test_seed_uses_the_captured_plan_and_example_even_after_checkout_edits(self):
        policy = stand.factory_stand_policy
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            example = root / "example.json"
            criteria = example.with_suffix(".ru.md")
            plan = root / "plan.json"
            document = json.loads(policy.DELIVERY_EXAMPLE.read_text(encoding="utf-8"))
            document["candidate_commands"].pop("v8", None)
            document["versioned_instructions"].pop("v8", None)
            document["preset_contract_aliases"] = {"v8": "v7"}
            document.pop("repository_neutral_presets", None)
            example.write_text(json.dumps(document), encoding="utf-8")
            criteria.write_bytes(policy.DELIVERY_EXAMPLE.with_suffix(".ru.md").read_bytes())
            plan.write_bytes(policy.DELIVERY_CHECK_PLAN.read_bytes())
            git(root, "init", "-q")
            git(root, "add", "example.json", "example.ru.md", "plan.json")
            git(root, "-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-qm", "release")
            snapshot = BuildSnapshot.capture(root)
            plan.write_text(plan.read_text(encoding="utf-8").replace("OctaHive/OctaCity", "example/other"), encoding="utf-8")
            example.write_text("{}", encoding="utf-8")
            criteria.write_text("edited after capture", encoding="utf-8")
            with mock.patch.object(policy, "DELIVERY_EXAMPLE", example), mock.patch.object(policy, "DELIVERY_CHECK_PLAN", plan):
                self._check_seed("v8", V7_VERIFIER, earlier="v7",
                    repository="https://github.com/OctaHive/OctaCity", snapshot=snapshot)

    def test_seed_uses_the_legacy_snapshot_without_a_v7_plan(self):
        policy = stand.factory_stand_policy
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            example = root / "example.json"
            older = policy.load_delivery_example()
            older.pop("repository_neutral_presets")
            del older["candidate_commands"]["v10"]
            for version in older.pop("octacity_presets"):
                del older["candidate_commands"][version]
            older["ui_repository"] = "https://github.com/OctaHive/OctaCity"
            example.write_text(json.dumps(older), encoding="utf-8")
            example.with_suffix(".ru.md").write_bytes(policy.DELIVERY_EXAMPLE.with_suffix(".ru.md").read_bytes())
            git(root, "init", "-q")
            git(root, "add", "example.json", "example.ru.md")
            git(root, "-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-qm", "legacy")
            snapshot = BuildSnapshot.capture(root)
            with mock.patch.object(policy, "DELIVERY_EXAMPLE", example), \
                    mock.patch.object(policy, "DELIVERY_CHECK_PLAN", root / "plan.json"):
                self._check_seed("v6", "delivery-candidate-diagnostics-isolated-v2-ui-tester-assertions",
                    repository="https://github.com/OctaHive/OctaCity", snapshot=snapshot)

    def test_prefers_delivery_with_coder_check_classification_on_a_clean_stand(self):
        self._check_seed("v6", "delivery-candidate-diagnostics-isolated-v2-tester-assertions", earlier="v5")

    def test_installs_the_reviewed_manual_delivery_and_reuses_it_on_resume(self):
        self._check_seed("v5", "delivery-candidate-diagnostics-isolated-v2-tester-assertions")

    def test_installs_delivery_with_the_released_v4_verifier(self):
        self._check_seed("v4", "delivery-candidate-isolated-v2-tester-assertions")

    def _check_seed(self, version, candidate_command, *, earlier=None, additional=None, repository="https://github.com/x/y",
                    expected_error=None, snapshot=None, verifier_reports=None, verifier_majors=None):
        expected_profiles = {
            "specification_author": "delivery-coder", "implementation": "delivery-coder",
            "protected_tests": "delivery-tester-prepare", "review": "delivery-reviewer",
            "validation_classification": "delivery-reviewer", "delivery_devops": "delivery-devops",
        }
        commands = {
            "tests_on_base": "delivery-baseline-isolated-v2-" + (
                "ui-tester-assertions" if "-ui-tester-" in candidate_command else "tester-assertions"),
            "protected.validation": candidate_command,
        }
        released_task = ["Верни результаты публичных проверок.", "Обязательные команды выполнит verifier."]
        if verifier_reports is None:
            verifier_reports = [V7_REPORT]
        if verifier_majors is None:
            verifier_majors = [1] * len(verifier_reports)

        class Project:
            configuration = None
            writes = []

            def get(self, path):
                if path.startswith('/api/v1/factory-configurations/'):
                    if self.configuration is None:
                        raise HttpStatusError(path, 404)
                    return {"configuration": self.configuration}
                if path.startswith('/api/v1/flow-definitions/'):
                    raise HttpStatusError(path, 404)
                if path.endswith('/factory-presets'):
                    return {"next_cursor": None, "items": [{
                        "reference": {"identity": "ticket-delivery", "version": available_version},
                        "editor": {"budget": budget, "max_active_nodes": 1,
                                   "issue_snapshot_fields": {"priority": {"kind": "priority"},
                                                             "risk": {"kind": "property", "id": "risk"}},
                                   "steps": [{"alias": alias, "kind": "reasoning", "outcome": "observed"}
                                             for alias in expected_profiles] + [
                                             {"alias": alias, "kind": "build_command", "outcome": "observed",
                                              **({"result": {"reference": V7_REPORT}} if available_version in CHECK_PLAN_PRESETS
                                                 and alias == "protected.validation" else {})}
                                             for alias in commands] + [
                                             {"alias": "reproduction", "kind": "build_command", "outcome": "observed"}]},
                    } for available_version in (earlier, version, additional) if available_version is not None]}
                if path.endswith('/issue-property-definitions'):
                    return {"version": 2, "definition": {"priorities": [{"id": "high"}, {"id": "low"}]}}
                if path.endswith('/factory-authoring-capabilities'):
                    return {"commands": [{"execution": {"execution_contract": {"identity": identity, "major": major}},
                        "output_definition": {"reference": report}, "permissions": {"mounts": []}}
                        for alias, identity in commands.items() for major, report in
                        (zip(verifier_majors, verifier_reports, strict=True) if identity == V7_VERIFIER
                         else [(1, {"identity": alias})])],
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
                    return {"definition_digest": "repo-digest", "definition": {"repository_locator": repository}}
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
                                   "build": {}, "task": released_task},
                                  {"key": "publish_pull_request", "kind": "trusted_action", "budget": budget,
                                   "outcomes": [{"key": "published"}, {"key": "rejected"}]},
                                  {"key": "requirements_needed", "kind": "deterministic_gate", "budget": budget}],
                        "execution": {"budget": budget}, "transitions": [],
                    }, "limits": {"budget": budget, "max_wip": 1}, "data_schemas": []}}
                if path.endswith('/input-documents'):
                    return {"artifact": {"id": "criteria"}}
                if path == '/api/v1/flow-definitions/validate':
                    return {"closure": {"root": {"id": body["id"]}}, "limits": body["definition"]["limits"], "data_schemas": [],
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
        options = {"snapshot": snapshot} if snapshot is not None else {}
        if expected_error is not None:
            with self.assertRaisesRegex(ValueError, expected_error):
                stand.publish_delivery(client, "project", "repo", identity, profiles, ["ui"], **options)
            self.assertEqual(client.writes, [])
            return
        published = stand.publish_delivery(client, "project", "repo", identity, profiles, ["ui"], **options)
        requests = dict(client.writes)
        resolved = requests['/api/v1/projects/project/factory-presets/resolve']
        self.assertEqual(resolved["preset"]["version"], version)
        if version in CHECK_PLAN_PRESETS:
            self.assertEqual(resolved["repository"]["id"], "repo")
            verifier = resolved["commands"]["protected.validation"]
            self.assertEqual(verifier["build"]["execution_contract"]["major"], 1)
            self.assertEqual(verifier["result"]["reference"], V7_REPORT)
        else:
            self.assertNotIn("repository", resolved)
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
        if version in CHECK_PLAN_PRESETS:
            self.assertEqual(flow["root"]["nodes"][0]["task"], released_task)
        else:
            self.assertIn("один итоговый результат каждой обязательной проверки конечного кандидата", implementation)
            self.assertIn("ожидаемый TDD Red и предыдущие попытки оставляй в журнале выполнения", implementation)
        if version in ("v6", "v10"):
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
        self.assertEqual(stand.publish_delivery(client, "project", "repo", identity, {}, ["ui"], **options), published)
        self.assertEqual(len(client.writes), count)
