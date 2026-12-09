"""Exercise the explicit update through the versioned Factory management contract."""

import copy
from contextlib import redirect_stdout
import io
import json
from pathlib import Path
import sys
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import factory_stand_flow as delivery  # noqa: E402
import factory_local_stand as stand  # noqa: E402


class Management:
    configuration_path = "/api/v1/factory-configurations/delivery-configuration"
    flow_path = "/api/v1/flow-definitions/delivery-flow"

    def __init__(self):
        reference = {"id": "delivery-flow", "version": 2, "digest": "old"}
        nodes = [
            {"key": key, "kind": kind, "budget": {"max_elapsed_millis": elapsed, "max_output_bytes": 73}}
            for key, kind, elapsed in (
                ("implementation_rework_entry", "deterministic_gate", 1000),
                ("implementation_result_gate", "deterministic_gate", 1000),
                ("short_gate", "deterministic_gate", 750),
                ("long_gate", "deterministic_gate", 90000),
                ("already_updated", "deterministic_gate", 60000),
                ("review", "reasoning", 1000),
            )
        ]
        nodes[-1].update(task=["Retain the operator's review criterion"], profile_selection={"pinned": 4})
        self.flow = {"closure": {"root": reference, "definitions": [{"reference": reference, "nodes": nodes}]},
                     "limits": {"budget": {"max_elapsed_millis": 150000, "max_attempts": 31}}, "data_schemas": []}
        self.configuration = {"reference": {"id": "delivery-configuration", "project_id": "project", "version": 5},
                              "flow": self.flow, "hard_budget": {"max_elapsed_millis": 140000},
                              "enabled": False, "wip_limits": {"max_active_runs": 2}}
        self.writes = []
        self.fail_configuration = False
        self.reject_configuration = False

    def get(self, path):
        return copy.deepcopy({
            self.configuration_path: {"configuration": self.configuration},
            self.flow_path: {"project_id": "project", "flow": self.flow},
        }[path])

    def post(self, path, key, body, *, expected_version):
        self.writes.append((path, expected_version, copy.deepcopy(body)))
        if path in ("/api/v1/flow-definitions/validate", self.flow_path + "/versions"):
            definition = copy.deepcopy(body["definition"])
            root = definition.pop("root")
            reference = {"id": "delivery-flow", "version": expected_version + 1, "digest": "updated"}
            root["reference"] = reference
            flow = {**definition, "closure": {"root": reference, "definitions": [root]}}
            if path.endswith("/validate"):
                return {**flow, "diagnostics": {"errors": []}}
            self.flow = flow
            return {"resource": {"project_id": "project", "flow": copy.deepcopy(self.flow)}}
        if path == "/api/v1/factory-configurations/validate":
            return {"diagnostics": {"errors": ["budget"] if self.reject_configuration else []}}
        if path != self.configuration_path + "/versions":
            raise AssertionError(path)
        if self.fail_configuration:
            raise RuntimeError("configuration publication interrupted")
        self.configuration = {**body["definition"], "reference": {**self.configuration["reference"],
                              "version": expected_version + 1}}
        return {"resource": {"configuration": copy.deepcopy(self.configuration)}}


class DeliveryReviewUpdateTests(unittest.TestCase):
    def test_command_updates_the_selected_configuration_without_starting_the_stand(self):
        identity = "00000000-0000-4000-8000-000000000001"
        client = object()
        updated = {"id": identity, "version": 2}
        stdout = io.StringIO()
        with (
            mock.patch.object(stand.integration, "LocalStandClient", return_value=client),
            mock.patch.object(delivery, "update_delivery_review", return_value=updated) as update,
            mock.patch.object(stand, "run_triage_stand", side_effect=AssertionError("stand startup")),
            redirect_stdout(stdout),
        ):
            self.assertEqual(stand.main(["--update-delivery-review", identity]), 0)
        update.assert_called_once_with(client, identity)
        self.assertEqual(json.loads(stdout.getvalue()), {"delivery": updated})

    def test_existing_flow_gets_new_reviewer_policy_and_only_default_gate_limits_change(self):
        client = Management()
        original = copy.deepcopy(client.configuration)
        updated = delivery.update_delivery_review(client, "delivery-configuration")
        self.assertEqual(updated["version"], 6)
        self.assertEqual(client.configuration["hard_budget"], original["hard_budget"])
        self.assertEqual(client.configuration["wip_limits"], original["wip_limits"])
        self.assertFalse(client.configuration["enabled"])
        self.assertEqual(client.flow["limits"], original["flow"]["limits"])
        self.assertEqual([(node["key"], node["budget"]["max_elapsed_millis"]) for node in
                          client.flow["closure"]["definitions"][0]["nodes"]], [
            ("implementation_rework_entry", 60000), ("implementation_result_gate", 60000), ("short_gate", 750),
            ("long_gate", 90000), ("already_updated", 60000), ("review", 1000),
        ])
        reviewer = client.flow["closure"]["definitions"][0]["nodes"][-1]
        self.assertEqual(reviewer["profile_selection"], {"pinned": 4})
        self.assertEqual(reviewer["task"][0], "Retain the operator's review criterion")
        self.assertIn("Если исправленная проверка прошла", reviewer["task"][1])
        self.assertIn("оставь прежний сбой только в журнале", reviewer["task"][1])
        self.assertEqual(client.configuration["flow"], client.flow)
        self.assertEqual([version for _, version, _ in client.writes], [2, 5, 2, 5])
        client.writes.clear()
        self.assertEqual(delivery.update_delivery_review(client, "delivery-configuration"), updated)
        self.assertEqual(client.writes, [])

    def test_rejected_configuration_keeps_the_existing_flow_head(self):
        client = Management()
        original = copy.deepcopy(client.flow)
        client.reject_configuration = True
        with self.assertRaisesRegex(ValueError, "Configuration"):
            delivery.update_delivery_review(client, "delivery-configuration")
        self.assertEqual(client.flow, original)
        self.assertEqual(client.configuration["flow"], original)

    def test_retries_an_interrupted_configuration_publication_without_republishing_flow(self):
        client = Management()
        client.fail_configuration = True
        with self.assertRaisesRegex(RuntimeError, "publication interrupted"):
            delivery.update_delivery_review(client, "delivery-configuration")
        client.fail_configuration = False
        client.writes.clear()
        updated = delivery.update_delivery_review(client, "delivery-configuration")
        self.assertEqual(updated["version"], 6)
        self.assertEqual(client.configuration["flow"]["closure"]["root"]["version"], 3)
        self.assertEqual([path for path, _, _ in client.writes], [
            "/api/v1/factory-configurations/validate", client.configuration_path + "/versions",
        ])
