"""Personal stand Delivery installation uses the ordinary Factory contracts."""
import copy
import json
import os
from pathlib import Path
import shutil
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import local_stand_state as state
import factory_stand_policy
from configure_local_stand_server import MAX_FACTORY_PROFILE_BYTES


def archive_record_digests(snapshot):
    import hashlib

    return {field: [hashlib.sha256(json.dumps(row, sort_keys=True).encode()).hexdigest()
                    for row in snapshot.get(field, [])]
            for field in ("codex", "execution_contracts", "retained_execution_contracts")}


def mock_archive_records(test_case):
    from unittest.mock import patch

    validation = patch("factory_delivery_setup.validate_archive_records",
        side_effect=lambda snapshots: [archive_record_digests(json.loads(snapshot)) for snapshot in snapshots])
    validator = validation.start()
    test_case.addCleanup(validation.stop)
    return validator


def fixture_command_selections(subcommand, payload):
    import hashlib
    from factory_execution_contracts import compiler_selection

    assert subcommand == "factory-command-selections"
    return [{**compiler_selection(profile),
             "task_digest": hashlib.sha256(json.dumps(profile, sort_keys=True).encode()).hexdigest()}
            for profile in json.loads(payload)]


def fixture_delivery_schemas():
    from factory_triage_setup import _reference

    report = "factory.base.protected_validation_report"
    schemas = {name: {"reference": _reference(identity, version, digest), "shape": {"type": "object", "fields": {}}}
            for name, identity, version, digest in (
                ("candidate_capture_facts", "factory.base.candidate_capture_facts", "v1",
                 "6195ec1ac14725e493ba936e79de04d476ecb0713b009116e936b220b40ab552"),
                ("protected_test_handoff", "factory.base.protected_test_handoff", "v1",
                 "9bfbf661ab315809ad236beffbb82961e70bc4868ce2046b52cbf585c5cded52"),
                ("protected_validation_facts", "factory.base.protected_validation_facts", "v1",
                 "674afd0cd1bbefb7d6cb628b62aa61b4358096164b735b7678c9a49e5043a684"),
                ("protected_validation_report", report, "v1",
                 "b0d3472fa27abac58913091b854bc6fa7723b09f27b51a338980267996fa013a"),
                ("protected_validation_diagnostics", report, "v1",
                 "5020c3222d16244e37a239a804faaa3fea4a7ad5d9e07cdd2ae792cb43fe972e"),
                ("repository_check_report", report, "v3",
                 "3ccc4595c80796accaf490a8439b08141be86ea4c20b1956f0a2b8eb76a38629"),
                ("project_check_report", report, "v5", "5" * 64),
                ("pull_request_receipt", "factory.ticket-delivery.pull-request-receipt", "v1",
                 "a885b63cd4cd64186c464073e95ced23477cfa15d2e614edccdc7cafa8d11976"),
                ("test_observation", "delivery-test-observation", "v1",
                 "e23bd61261c59632158cc6f6f7feb1da56a21b7d4e9ed5ae6b5be0e0fa232e05"),
                ("command_parameters", "factory.command.parameters", "v1",
                 "f71783404ff637ef791647e030a85298e1173ab85109ffb33a9f7d65fb52b8ab"),
            )}
    schemas["test_observation"]["shape"]["fields"]["failed"] = {"required": True, "value": {"type": "boolean"}}
    return schemas


def fixture_packaged_server(subcommand, payload):
    if subcommand == "factory-delivery-schemas":
        return fixture_delivery_schemas()
    if subcommand == "factory-project-verifiers":
        # This fixture varies only the exact Build version. The Rust probe owns
        # normalization of the installed programs for all other comparisons.
        return [f"{profile['build_configuration']['id']}:{profile['build_configuration']['version']}"
                for profile in json.loads(payload)]
    if subcommand == "factory-repository-verifiers":
        import hashlib
        import shlex

        def qualify(program):
            task, = program["tasks"]
            shell = json.loads(program["octafile"])["tasks"][task]["shell"]
            invocation, _, body = shell.partition(" <<'DELIVERY_COMMAND'\n")
            executable, mode, source, role, declaration, *paths = shlex.split(invocation)
            policy = json.loads(declaration)
            if (role != "candidate" or paths != ["/octacity/protected", "/workspace/source", "/workspace/output"]
                    or policy.get("isolate_checks") is not True):
                return None
            return {"runner_digest": hashlib.sha256(body.removesuffix("\nDELIVERY_COMMAND").encode()).hexdigest(),
                    "policy": policy}

        return [qualify(program) for program in json.loads(payload)]
    return fixture_command_selections(subcommand, payload)


def contracts_without_task_pins(rows):
    return [{key: value for key, value in row.items() if key != "task_digest"} for row in rows]


def model_installation_fixture():
    project = "ab94c8a7-be1d-4bd4-9ea7-420319c562f6"
    model = {"identity": "selected-model", "version": "v1", "digest": "a" * 64}
    capture = {"identity": "git", "version": "2.50.0", "digest": "c" * 64}
    build = {"id": "c52aa123-b92c-4134-855a-728bf7696c25", "project_id": project,
             "version": 1, "definition_digest": "b" * 64}
    toolchain = {"model": model, "plugin": {"identity": "codex", "version": "v1", "digest": "d" * 64},
                 "executable": {"identity": "codex-cli", "version": "v1", "digest": "e" * 64}}
    grants = {"mounts": [{"root": "/octacity/protected", "mode": "read_only"}],
              "resources": {"cpu_millis": 1000},
              "secret_profiles": ["triage-model", "triage-mcp"], "network_hosts": ["chatgpt.com", "issues.localhost"],
              "outputs": {"kinds": ["codex-run-result"], "max_artifact_count": 4, "max_report_count": 4,
                          "max_artifact_bytes": 33554432, "max_report_bytes": 33554432}}
    triage = {"toolchain": toolchain, "build_configuration": build, "credentials": {
        "model": "triage-author", "evaluator": "triage-model", "source": "triage-source", "delivery": "triage-delivery"},
        "authentication": "native_login_file", "credential_purpose": "evaluator", "project_permissions": grants,
        "local_permissions": {"grants": grants, "enforceable": []}, "pipeline_node": "worker"}
    runtime = {"ceiling": {"toolchain": toolchain, "build_configuration": build,
                           "budget": {"max_attempts": 1, "max_elapsed_millis": 300000,
                                      "max_tokens": 150000, "max_cost_micro_units": 1000000,
                                      "max_output_bytes": 67108864},
                           "permissions": grants, "execution": {"environment": {"ISSUE_MCP_TOKEN": {}}}},
               "parameters": {"reference": model, "shape": {"type": "object", "fields": {}}},
               "settings_support": {"authenticated_mcp": {"issues": {"server": {"url": "https://issues.localhost/mcp"}}}}}
    catalog = {"version": 1, "projects": [{"project_id": project, "role_profiles": {"triage-runtime": runtime},
                                          "references": [], "build_configurations": []}], "codex": [triage]}
    return catalog, project, capture, build, toolchain


def repository_verifier_installation():
    import factory_delivery_setup as setup

    catalog, project_id, capture, build, toolchain = model_installation_fixture()
    worker = copy.deepcopy(catalog["codex"][0])
    catalog = setup.delivery_models(catalog, project_id, capture, ["tools"],
        code_build={**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"})
    project = catalog["projects"][0]
    author = next(row for row in catalog["codex"] if row.get("protected_tests"))
    plugins = [toolchain["plugin"], setup.triage._reference("shell")]

    def install(plan=None, *, verification=None, **options):
        if plan is not None:
            verification = setup.resolve_repository_verification(plan)
        setup.install_test_commands(catalog, project, worker, plugins, capture, None, author=author,
                                    ui_environment=True, precise_candidate=True, repository_verification=verification,
                                    **options)

    return catalog, project, install


def verifier_build_fixture():
    return {"definition": {"runtime": {"memory_bytes": 4294967296,
        "writable_disk_bytes": 4294967296, "timeout_seconds": 300},
        "artifacts": {"artifact_count": 4096, "artifact_bytes": 33554432,
                      "report_count": 4096, "report_bytes": 33554432}}}


def verifier_authoring_fixture(catalog, verification):
    return {"commands": [
        {"execution": {**row, "execution_contract": {"identity": row["identity"], "major": row["major"]}},
         "output_definition": verification.report, "permissions": {"mounts": []}}
        for row in catalog["execution_contracts"] if row["identity"] == verification.identity
    ]}


def repository_verifier_with_prior_owner(plan, *, historical, same_major=False):
    catalog, project, install = repository_verifier_installation()
    install(plan)
    original, = catalog["protected_validation"][-1]["profiles"]
    prior, = (row for row in catalog["execution_contracts"] if row["tool"] == original["executor"])
    if same_major:
        prior["capabilities"][0]["digest"] = "d" * 64
    else:
        prior["major"] = 2
    if historical:
        catalog["execution_contracts"].remove(prior)
        catalog["retained_execution_contracts"] = [prior]
    return catalog, project, install, prior


def add_second_repository_verifier(catalog):
    additional = copy.deepcopy(catalog["protected_validation"][-1])
    profile, = additional["profiles"]
    original_tool = profile["executor"]
    other_tool = {**original_tool, "identity": "operator-verifier"}
    contract = next(row for row in catalog["execution_contracts"] if row["tool"] == original_tool)
    references = catalog["projects"][0]["references"]
    metadata = next(row for row in references if row["reference"] == original_tool)
    profile["executor"] = other_tool
    for output in [*profile["outputs"], additional["report"], additional["facts"]]:
        output["tool"] = other_tool
    catalog["protected_validation"].append(additional)
    other = {**contract, "tool": other_tool}
    catalog["execution_contracts"].append(other)
    references.append({**metadata, "reference": other_tool, "alias": other_tool["identity"]})
    return original_tool, other


def occupy_repository_verifier_alias(catalog, project, field):
    profile, = catalog["protected_validation"][-1]["profiles"]
    prior, = (row for row in catalog["execution_contracts"] if row["tool"] == profile["executor"])
    choice, = (row for row in project["references"] if row["reference"] == prior[field])
    reserved = {"kind": "node_capability", "alias": choice["alias"], "reference": profile["plugin"]}
    choice["alias"] = "operator-verifier-label"
    project["references"].append(reserved)
    return prior, reserved


class FactoryDeliverySetupTests(unittest.TestCase):
    def test_project_verifiers_refuse_a_class_owned_by_protected_tests_before_installation(self):
        catalog, _, install = repository_verifier_installation()
        retained = copy.deepcopy(catalog)
        with self.assertRaisesRegex(ValueError, "Project check class conflicts with protected test classes: acceptance"):
            install(project_environment=True, project_checks=[{"class": "acceptance", "argv": ["make", "verify"]}])
        self.assertEqual(catalog, retained)

    def test_public_check_workspace_capacity_upgrades_additively_for_writable_and_readonly_delivery(self):
        import tempfile
        from unittest import mock
        import factory_delivery_setup as setup
        for write_paths in ([], ["ui"]):
            with self.subTest(write_paths=write_paths):
                catalog, project, capture, build, _ = model_installation_fixture()
                build = {**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"}
                catalog["codex"][0]["project_permissions"]["resources"]["disk_bytes"] = 1073741824
                previous_policy = json.loads(setup.POLICY.read_text())
                previous_policy["public_check_resources"].pop("disk_bytes", None)
                with tempfile.TemporaryDirectory() as temporary:
                    path = Path(temporary) / "previous.json"
                    path.write_text(json.dumps(previous_policy))
                    with mock.patch.object(setup, "POLICY", path):
                        previous = setup.delivery_models(catalog, project, capture, write_paths, code_build=build)
                before = copy.deepcopy(previous)
                upgraded = setup.delivery_models(previous, project, capture, write_paths, code_build=build)
                profiles = upgraded["projects"][0]["role_profiles"]
                prepare = profiles[setup.TESTER_PREPARE_MODE]["ceiling"]
                self.assertEqual(prepare["permissions"]["resources"]["disk_bytes"], 4294967296)
                self.assertEqual(profiles["delivery-devops"], before["projects"][0]["role_profiles"]["delivery-devops"])
                for old in before["projects"][0]["role_profiles"].values():
                    self.assertIn(old, profiles.values())
                self.assertEqual(previous, before)
                self.assertEqual(setup.delivery_models(upgraded, project, capture, write_paths, code_build=build), upgraded)

    def test_runtime_catalog_preserves_a_project_without_optional_role_profiles(self):
        import factory_delivery_setup as setup

        catalog, _, _, _, toolchain = model_installation_fixture()
        project = catalog["projects"][0]
        del project["role_profiles"]
        model = {**toolchain["model"], "version": "delivery-tester-shared-0000000000000001"}
        project["references"] = [
            {"kind": "node_capability", "alias": f"delivery-tester-{mode}-000000000001", "reference": model}
            for mode in ("prepare", "analyze")
        ]
        original = copy.deepcopy(catalog)
        actual = setup.current_runtime_catalog(catalog, [toolchain["plugin"]])
        self.assertEqual(actual, original)
        self.assertEqual(catalog, original, "projection must not rewrite its input")
        self.assertEqual(setup.current_runtime_catalog(actual, [toolchain["plugin"]]), actual)

    def test_runtime_catalog_compacts_shared_tester_model_choices_and_retains_profile_aliases(self):
        import factory_delivery_setup as setup
        catalog, _, _, _, toolchain = model_installation_fixture()
        project = catalog["projects"][0]
        expected = []
        for index in range(220):
            choice = {"kind": "node_capability", "alias": f"operator-choice-{index}",
                      "reference": {**toolchain["model"], "identity": f"operator-tool-{index}"}}
            project["references"].append(choice)
            expected.append(choice)
        for index in range(12):
            model = {**toolchain["model"], "version": f"delivery-tester-shared-{index:016x}"}
            runtime_alias = f"delivery-history-{index}"
            runtime = copy.deepcopy(project["role_profiles"]["triage-runtime"])
            runtime["ceiling"]["toolchain"]["model"] = model
            project["role_profiles"][runtime_alias] = runtime
            executable = {"kind": "node_capability", "alias": runtime_alias, "reference": toolchain["executable"]}
            prepare = {"kind": "node_capability", "alias": f"delivery-tester-prepare-{index:012x}", "reference": model}
            analyze = {**prepare, "alias": f"delivery-tester-analyze-{index:012x}"}
            project["references"].extend([executable, prepare, analyze])
            expected.extend([executable, prepare])
        manual = {**prepare, "alias": "operator-selected-model"}
        annotated = {**prepare, "alias": "delivery-tester-prepare-ffffffffffff", "metadata": {"node_kinds": ["reasoning"]}}
        project["references"].extend([manual, annotated])
        # An independent operator alias does not remove the existing shared model choice.
        expected.extend([manual, annotated])
        before = copy.deepcopy(catalog)
        active = setup.current_runtime_catalog(catalog, [toolchain["plugin"]])
        self.assertEqual(active["projects"][0]["references"], expected)
        self.assertLessEqual(len(expected), 256)
        self.assertEqual(active["projects"][0]["role_profiles"], project["role_profiles"])
        self.assertEqual(catalog, before)
        self.assertEqual(setup.current_runtime_catalog(active, [toolchain["plugin"]]), active)

    def test_coder_can_retain_check_diagnostics_before_any_source_edit(self):
        import factory_delivery_setup as setup
        catalog, project, capture, build, _ = model_installation_fixture()
        installed = setup.delivery_models(catalog, project, capture, ["ui"],
            code_build={**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"})
        profile = installed["projects"][0]["role_profiles"]["delivery-coder"]["ceiling"]
        compiler = next(row for row in installed["codex"] if row["toolchain"] == profile["toolchain"])
        policy = compiler["capture"]["instruction"]["policy"]
        self.assertTrue(policy["allow_empty"], "an unavailable public check must remain reportable without source edits")
        self.assertEqual(policy["allowed_path_prefixes"], ["ui"])
        self.assertEqual(policy["binary_policy"], "reject")
        self.assertIn("open_ai_api_key", policy["forbidden_secret_patterns"])
        self.assertEqual(setup.delivery_models(installed, project, capture, ["ui"],
            code_build=compiler["build_configuration"]), installed)

    def test_coder_retains_a_bounded_review_patch_and_upgrades_the_old_capture_additively(self):
        import factory_delivery_setup as setup
        catalog, project, capture, build, _ = model_installation_fixture()
        installed = setup.delivery_models(catalog, project, capture, ["ui"],
            code_build={**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"})
        profile = installed["projects"][0]["role_profiles"]["delivery-coder"]["ceiling"]
        compiler = next(row for row in installed["codex"] if row["toolchain"] == profile["toolchain"])
        self.assertEqual(compiler["capture"]["instruction"].get("patch_max_bytes"), 4194304)
        self.assertIn("change-set.patch", profile["permissions"]["outputs"]["kinds"])
        self.assertGreaterEqual(profile["permissions"]["outputs"]["max_artifact_count"], 5)
        compiler["capture"]["instruction"].pop("patch_max_bytes")
        profile["permissions"]["outputs"]["kinds"].remove("change-set.patch")
        profile["permissions"]["outputs"]["max_artifact_count"] = 4
        before = copy.deepcopy(installed)
        upgraded = setup.delivery_models(installed, project, capture, ["ui"], code_build=compiler["build_configuration"])
        self.assertEqual(installed, before)
        self.assertEqual(upgraded["projects"][0]["role_profiles"]["delivery-coder"],
                         before["projects"][0]["role_profiles"]["delivery-coder"])
        current = [row for row in upgraded["codex"] if row.get("capture", {}).get("instruction", {}).get("patch_max_bytes") == 4194304]
        self.assertEqual(len(current), 1)
        self.assertEqual(setup.delivery_models(upgraded, project, capture, ["ui"], code_build=compiler["build_configuration"]), upgraded)

    def test_delivery_installs_attempt_commit_metadata_and_retains_the_legacy_coder(self):
        import factory_delivery_setup as setup
        from factory_execution_contracts import declare_model, selection

        catalog, project_id, capture, build, _ = model_installation_fixture()
        source_build = {**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"}
        legacy = setup.delivery_models(catalog, project_id, capture, ["ui"], code_build=source_build)
        project = legacy["projects"][0]
        runtime = project["role_profiles"]["delivery-coder"]
        compiler, = (row for row in legacy["codex"] if row["toolchain"] == runtime["ceiling"]["toolchain"])
        instruction = compiler["capture"]["instruction"]
        instruction["commit_style"] = "conventional_v1"
        declare_model(legacy, "delivery-coder", compiler, runtime, setup.triage._reference("factory.codex.result.v1"))
        original = copy.deepcopy(legacy)
        previous, = (row for row in legacy["execution_contracts"] if row["identity"] == "delivery-coder")

        upgraded = setup.delivery_models(legacy, project_id, capture, [], code_build=source_build)
        current, = (row for row in upgraded["execution_contracts"] if row["identity"] == "delivery-coder")
        installed, = (row for row in upgraded["codex"] if row["toolchain"]["model"] == current["model_or_tool"])
        self.assertEqual(installed["capture"]["instruction"].get("commit_style"), "conventional_v2")
        self.assertNotIn("committed_at", installed["capture"]["instruction"])
        self.assertEqual(installed["capture"]["instruction"]["policy"]["allowed_path_prefixes"], ["ui"])
        self.assertIn(compiler, upgraded["codex"])
        self.assertIn(selection(previous), upgraded["retained_execution_implementations"])
        self.assertEqual(legacy, original)
        self.assertEqual(setup.delivery_models(upgraded, project_id, capture, [], code_build=source_build), upgraded)

    def test_reviewer_public_checks_get_offline_tools_and_resources_without_source_write_access(self):
        import factory_delivery_setup as setup
        catalog, project, capture, build, _ = model_installation_fixture()
        catalog["codex"][0]["project_permissions"]["resources"].update(
            memory_bytes=1073741824, process_count=64, elapsed_millis=300000)
        catalog["codex"][0]["project_permissions"]["max_descendants"] = 63
        installed = setup.delivery_models(catalog, project, capture, ["ui"],
            code_build={**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"})
        profiles = installed["projects"][0]["role_profiles"]
        reviewer = profiles["delivery-reviewer"]["ceiling"]
        self.assertEqual(reviewer["permissions"]["resources"]["memory_bytes"], 4294967296)
        self.assertEqual(reviewer["permissions"]["resources"]["process_count"], 256)
        self.assertEqual(reviewer["permissions"]["max_descendants"], 255)
        self.assertIn({"root": "/workspace/source", "mode": "read_only"}, reviewer["permissions"]["mounts"])
        self.assertNotIn("delivery-model", reviewer["permissions"]["secret_profiles"])
        compiler = next(row for row in installed["codex"] if row["toolchain"] == reviewer["toolchain"])
        self.assertIn("/opt/octacity/ui-verification/prepare.mjs", compiler["instructions"])
        self.assertIn("Never install packages or fetch browsers", compiler["instructions"])
        self.assertIn("node_modules/.bin", compiler["instructions"])
        self.assertIn("Corepack", compiler["instructions"])
        self.assertIn("preparation_failure", compiler["instructions"])
        self.assertIn("EPERM", compiler["instructions"])
        self.assertIn("check_process_denied", compiler["instructions"])
        self.assertIn("sequentially", compiler["instructions"])
        self.assertIn("violated", compiler["instructions"])
        self.assertIn("Если исправленная проверка прошла", compiler["instructions"])
        self.assertIn("оставь прежний сбой только в журнале", compiler["instructions"])
        self.assertIn("Если итоговая проверка по-прежнему выявляет дефект", compiler["instructions"])
        self.assertNotIn("Python and ripgrep are not installed", compiler["instructions"])
        self.assertEqual(profiles["delivery-devops"]["ceiling"]["permissions"]["resources"]["process_count"], 64)

    def test_coder_is_installed_with_project_checks_and_offline_preparation_on_every_attempt(self):
        import factory_delivery_setup as setup
        catalog, project, capture, build, _ = model_installation_fixture()
        installed = setup.delivery_models(catalog, project, capture, ["ui"],
            code_build={**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"})
        profile = installed["projects"][0]["role_profiles"]["delivery-coder"]["ceiling"]
        compiler = next(row for row in installed["codex"] if row["toolchain"] == profile["toolchain"])
        instruction = compiler["instructions"]
        self.assertIn("On every attempt", instruction)
        self.assertIn("node /opt/octacity/ui-verification/prepare.mjs prepare-coder "
                      "/opt/octacity/ui-verification /workspace/source /workspace/scratch/coder", instruction)
        self.assertIn("Add --ui for checks that need the installed UI tools", instruction)
        self.assertIn("Run Rust and architecture checks in /workspace/scratch/coder/source", instruction)
        self.assertIn("Prepare a fresh workspace for each revision and if its Octa pin changes", instruction)
        self.assertIn("Wait for preparation to succeed before editing or running any checks", instruction)
        self.assertIn("Run public checks sequentially", instruction)
        self.assertIn("public_checks", instruction)
        self.assertIn("diagnostic", instruction)
        self.assertIn("existing tests", instruction)
        self.assertIn("type checks", instruction)
        self.assertIn("Do not report passed", instruction)
        self.assertIn("Copy only approved source edits back", instruction)
        self.assertIn("Never install packages or fetch browsers", instruction)
        self.assertIn("leave browser/server assertions to independent validation", instruction)
        self.assertIn("Exclude those deferred checks from public_checks", instruction)
        self.assertIn("Report one final result per required check of the final candidate", instruction)
        self.assertIn("Keep baseline results, expected TDD Red failures and superseded attempts in the execution log", instruction)
        self.assertIn("Use -1 only when a required Coder check could not run", instruction)

        self.assertIn("Use explicit test modules", instruction)
        self.assertIn("Keep exploratory and host-only runs out of public_checks", instruction)
        self.assertIn("Compare suspected pre-existing failures against the original base with the same command and environment", instruction)
        self.assertIn("report blocker_reason: baseline_failure with the actual exit code and public cause only if the same failure is reproduced there", instruction)

    def test_coder_public_checks_have_reviewed_resources_without_widening_other_roles(self):
        import factory_delivery_setup as setup
        catalog, project_id, capture, build, _ = model_installation_fixture()
        original = catalog["codex"][0]["project_permissions"]
        original["resources"].update(memory_bytes=1073741824, process_count=64, elapsed_millis=300000)
        original["max_descendants"] = 63
        before = copy.deepcopy(catalog)
        installed = setup.delivery_models(catalog, project_id, capture, ["ui"],
            code_build={**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"})
        profiles = installed["projects"][0]["role_profiles"]
        coder = profiles["delivery-coder"]["ceiling"]
        self.assertEqual(coder["budget"]["max_elapsed_millis"], 3600000)
        self.assertEqual(coder["budget"]["max_tokens"], 12000000)
        self.assertEqual(coder["permissions"]["resources"]["elapsed_millis"], 3600000)
        self.assertEqual(coder["permissions"]["resources"]["memory_bytes"], 4294967296)
        self.assertEqual(coder["permissions"]["resources"]["process_count"], 256)
        self.assertEqual(coder["permissions"]["max_descendants"], 255)
        compiler = next(row for row in installed["codex"] if row["toolchain"] == coder["toolchain"])
        self.assertEqual(compiler["project_permissions"], coder["permissions"])
        self.assertEqual(compiler["local_permissions"]["grants"], coder["permissions"])
        self.assertEqual(profiles["triage-runtime"], before["projects"][0]["role_profiles"]["triage-runtime"])
        for alias in ("delivery-reviewer", "delivery-devops", setup.TESTER_ANALYZE_MODE):
            self.assertEqual(profiles[alias]["ceiling"]["budget"]["max_elapsed_millis"], 300000, alias)
            self.assertEqual(profiles[alias]["ceiling"]["budget"]["max_tokens"],
                             3000000 if alias == "delivery-reviewer" else 1000000, alias)
        self.assertEqual(profiles[setup.TESTER_PREPARE_MODE]["ceiling"]["budget"]["max_tokens"], 3000000)
        self.assertEqual(profiles["delivery-reviewer"]["ceiling"]["permissions"]["resources"]["memory_bytes"], 4294967296)
        self.assertEqual(catalog, before, "installation must not mutate retained input")

    def test_reviewer_token_budget_upgrade_is_additive_and_idempotent(self):
        import tempfile
        from unittest import mock
        import factory_delivery_setup as setup
        catalog, project, capture, build, _ = model_installation_fixture()
        build = {**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"}
        policy = json.loads(setup.POLICY.read_text())
        policy.pop("reviewer_budget", None)
        with tempfile.TemporaryDirectory() as directory:
            previous_policy = Path(directory) / "delivery.json"
            previous_policy.write_text(json.dumps(policy))
            with mock.patch.object(setup, "POLICY", previous_policy):
                previous = setup.delivery_models(catalog, project, capture, ["ui"], code_build=build)
        retained = copy.deepcopy(previous)
        upgraded = setup.delivery_models(previous, project, capture, ["ui"], code_build=build)
        old_profiles = retained["projects"][0]["role_profiles"]
        profiles = upgraded["projects"][0]["role_profiles"]
        for alias, profile in old_profiles.items():
            self.assertEqual(profiles[alias], profile, alias)
        additions = [profile["ceiling"] for alias, profile in profiles.items() if alias not in old_profiles]
        self.assertEqual(len(additions), 1, "only Reviewer needs a new token budget")
        reviewer = additions[0]
        self.assertEqual(reviewer["budget"]["max_tokens"], 3000000)
        self.assertEqual(reviewer["budget"]["max_elapsed_millis"], 300000)
        self.assertEqual(reviewer["permissions"], old_profiles["delivery-reviewer"]["ceiling"]["permissions"])
        self.assertEqual(previous, retained)
        self.assertEqual(setup.delivery_models(upgraded, project, capture, ["ui"], code_build=build), upgraded)

    def test_test_author_token_budget_upgrade_preserves_history_and_other_stage_limits(self):
        import tempfile
        from unittest import mock
        import factory_delivery_setup as setup

        for write_directories in ([], ["ui"]):
            with self.subTest(write_directories=write_directories):
                catalog, project, capture, build, _ = model_installation_fixture()
                build = {**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"}
                policy = json.loads(setup.POLICY.read_text())
                policy["test_author_budget"]["max_tokens"] = 1000000
                with tempfile.TemporaryDirectory() as directory:
                    path = Path(directory) / "previous-delivery.json"
                    path.write_text(json.dumps(policy))
                    with mock.patch.object(setup, "POLICY", path):
                        previous = setup.delivery_models(catalog, project, capture, write_directories, code_build=build)
                retained = copy.deepcopy(previous)
                upgraded = setup.delivery_models(previous, project, capture, write_directories, code_build=build)
                profiles = upgraded["projects"][0]["role_profiles"]
                old_profiles = retained["projects"][0]["role_profiles"]
                prepare = profiles[setup.TESTER_PREPARE_MODE]["ceiling"]
                self.assertEqual(prepare["budget"]["max_tokens"], 3000000)
                self.assertEqual(prepare["budget"]["max_elapsed_millis"], 900000)
                self.assertEqual(prepare["permissions"], old_profiles[setup.TESTER_PREPARE_MODE]["ceiling"]["permissions"])
                self.assertEqual(profiles[setup.TESTER_ANALYZE_MODE]["ceiling"]["budget"]["max_tokens"], 1000000)
                for profile in old_profiles.values():
                    self.assertIn(profile, profiles.values(), "historical profiles must remain exact")
                for alias in ("triage-runtime", "delivery-reviewer", "delivery-devops",
                              "delivery-coder" if write_directories else "delivery-coder-readonly"):
                    self.assertEqual(profiles[alias], old_profiles[alias], alias)
                self.assertEqual(upgraded["codex"][:len(retained["codex"])], retained["codex"])
                self.assertEqual(previous, retained, "upgrade must not mutate its retained input")
                self.assertEqual(setup.delivery_models(upgraded, project, capture, write_directories,
                                                     code_build=build), upgraded)

    def test_coder_budget_upgrade_retains_published_profiles_and_is_idempotent(self):
        import tempfile
        from unittest import mock
        import factory_delivery_setup as setup
        for previous_elapsed in (900000, 3600000):
            with self.subTest(previous_elapsed=previous_elapsed):
                catalog, project, capture, build, _ = model_installation_fixture()
                code_build = {**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"}
                previous_policy = json.loads(setup.POLICY.read_text())
                previous_policy["coder_budget"]["max_elapsed_millis"] = previous_elapsed
                previous_policy["coder_budget"]["max_tokens"] = 3000000
                with tempfile.TemporaryDirectory() as directory:
                    policy = Path(directory) / "delivery.json"
                    policy.write_text(json.dumps(previous_policy))
                    with mock.patch.object(setup, "POLICY", policy):
                        previous = setup.delivery_models(catalog, project, capture, ["ui"], code_build=code_build)
                retained = copy.deepcopy(previous)
                upgraded = setup.delivery_models(previous, project, capture, ["ui"], code_build=code_build)
                old_profiles = retained["projects"][0]["role_profiles"]
                profiles = upgraded["projects"][0]["role_profiles"]
                for alias, profile in old_profiles.items():
                    self.assertEqual(profiles[alias], profile, alias)
                newer = [row["ceiling"] for alias, row in profiles.items() if alias not in old_profiles]
                self.assertEqual(len(newer), 1, "only writable Coder needs a new budget profile")
                self.assertEqual(newer[0]["budget"]["max_elapsed_millis"], 3600000)
                self.assertEqual(newer[0]["budget"]["max_tokens"], 12000000)
                self.assertEqual(newer[0]["permissions"]["resources"]["elapsed_millis"], 3600000)
                self.assertEqual(previous, retained)
                self.assertEqual(setup.delivery_models(upgraded, project, capture, ["ui"], code_build=code_build), upgraded)

    def test_author_resource_upgrade_retains_exact_profiles_and_is_idempotent(self):
        import tempfile
        from unittest import mock
        import factory_delivery_setup as setup
        catalog, project, capture, build, _ = model_installation_fixture()
        build = {**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"}
        grants = catalog["codex"][0]["project_permissions"]
        grants["resources"].update(memory_bytes=1073741824, process_count=64)
        grants["max_descendants"] = 63
        policy = json.loads(setup.POLICY.read_text())
        policy["public_check_resources"] = {"memory_bytes": 1073741824, "process_count": 64}
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "previous.json"
            path.write_text(json.dumps(policy))
            with mock.patch.object(setup, "POLICY", path):
                previous = setup.delivery_models(catalog, project, capture, ["ui"], code_build=build)
        retained = copy.deepcopy(previous)
        upgraded = setup.delivery_models(previous, project, capture, ["ui"], code_build=build)
        profiles = upgraded["projects"][0]["role_profiles"]
        old = retained["projects"][0]["role_profiles"]
        self.assertEqual(profiles[setup.TEST_AUTHOR_RUNTIME], old[setup.TEST_AUTHOR_RUNTIME])
        self.assertIn(old[setup.TESTER_PREPARE_MODE], profiles.values())
        self.assertEqual(profiles[setup.TESTER_PREPARE_MODE]["ceiling"]["permissions"]["resources"]["process_count"], 256)
        self.assertEqual(upgraded["codex"][:len(retained["codex"])], retained["codex"])
        self.assertEqual(previous, retained)
        self.assertEqual(setup.delivery_models(upgraded, project, capture, ["ui"], code_build=build), upgraded)

    def test_coder_resource_upgrade_keeps_published_bindings_and_is_idempotent(self):
        import tempfile
        from unittest import mock
        import factory_delivery_setup as setup
        catalog, project_id, capture, build, _ = model_installation_fixture()
        grants = catalog["codex"][0]["project_permissions"]
        grants["resources"].update(memory_bytes=1073741824, process_count=64, elapsed_millis=300000)
        grants["max_descendants"] = 63
        code_build = {**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"}
        policy = json.loads(setup.POLICY.read_text())
        policy["public_check_resources"] = {"memory_bytes": 1073741824, "process_count": 64}
        policy["coder_budget"]["max_tokens"] = 1000000
        with tempfile.TemporaryDirectory() as directory:
            previous = Path(directory) / "delivery.json"
            previous.write_text(json.dumps(policy))
            with mock.patch.object(setup, "POLICY", previous):
                old = setup.delivery_models(catalog, project_id, capture, ["ui"], code_build=code_build)
        retained = copy.deepcopy(old)
        upgraded = setup.delivery_models(old, project_id, capture, ["ui"], code_build=code_build)
        runtimes = upgraded["projects"][0]["role_profiles"]
        self.assertEqual(runtimes["delivery-coder"], retained["projects"][0]["role_profiles"]["delivery-coder"])
        self.assertEqual(runtimes["delivery-coder"]["ceiling"]["budget"]["max_tokens"], 1000000)
        newer = [row["ceiling"] for alias, row in runtimes.items() if alias.startswith("delivery-coder-")]
        self.assertEqual(len(newer), 1)
        self.assertEqual(newer[0]["permissions"]["resources"]["memory_bytes"], 4294967296)
        self.assertEqual(newer[0]["permissions"]["resources"]["process_count"], 256)
        self.assertEqual(newer[0]["budget"]["max_tokens"], 12000000)
        self.assertEqual(upgraded["codex"][:len(retained["codex"])], retained["codex"])
        self.assertEqual(setup.delivery_models(upgraded, project_id, capture, ["ui"], code_build=code_build), upgraded)

    @unittest.skipUnless(os.name == "posix", "private stand installation requires POSIX ownership")
    def test_staged_coder_resources_reach_build_agent_and_project_ceiling(self):
        self.assert_staged_delivery_resources()

    @unittest.skipUnless(os.name == "posix", "private stand installation requires POSIX ownership")
    def test_project_verifiers_install_the_snapshot_plan_and_keep_the_manual_timeout(self):
        self.assert_staged_delivery_resources(project_snapshot=True)

    @unittest.skipUnless(os.name == "posix", "private stand installation requires POSIX ownership")
    def test_installer_rejects_reuse_of_incompatible_project_verifiers(self):
        self.assert_staged_delivery_resources(project_snapshot=True, check_pair_reuse=True)

    def assert_staged_delivery_resources(self, observe_verifier=None, *, project_snapshot=False, check_pair_reuse=False):
        import bootstrap_local_stand as bootstrap
        from test_bootstrap_local_stand import ENROLLMENT
        import tempfile
        import tomllib
        import uuid
        from unittest import mock
        import factory_delivery_setup as setup
        catalog, project_id, capture, build, _ = model_installation_fixture()
        grants = catalog["codex"][0]["project_permissions"]
        grants.update(plugins=[], tools=[], max_descendants=63)
        grants["resources"].update(memory_bytes=1073741824, process_count=64, elapsed_millis=300000,
            disk_bytes=1073741824)
        agent_policy = {"factory_permissions": copy.deepcopy(grants),
            "factory_credential_profiles": {"triage-model": {"path": "/private/login"}},
            "delivery_managed_disk_bytes": 1073741824}
        agent_policy["factory_permissions"]["resources"]["elapsed_millis"] = 3600000
        retired_coder = copy.deepcopy(catalog["projects"][0]["role_profiles"]["triage-runtime"])
        retired_coder["ceiling"]["toolchain"]["plugin"] = setup.triage._reference("codex", "obsolete")
        retired_coder["ceiling"]["permissions"]["resources"]["elapsed_millis"] = 7200000
        catalog["projects"][0]["role_profiles"]["delivery-coder-aaaaaaaaaaaa"] = retired_coder
        retired_compiler = copy.deepcopy(catalog["codex"][0])
        retired_compiler["toolchain"] = retired_coder["ceiling"]["toolchain"]
        retired_compiler["project_permissions"] = retired_coder["ceiling"]["permissions"]
        catalog["codex"].append(retired_compiler)
        retired = copy.deepcopy(grants)
        retired["resources"]["elapsed_millis"] = 7200000
        catalog["protected_validation"] = [{"profiles": [{
            "identity": setup.triage._reference("obsolete-verifier"), "program": {},
            "build_configuration": build, "project_permissions": retired,
            "observation_contract": {"requires_protected_tests": True},
            "outputs": [{"output_kind": "report", "schema": setup.triage._reference(
                "factory.command-observation", digest="0" * 64)}],
        }]}]
        original = {"runtime": {"immutable_image": "previous", "cpu_millis": 1000,
            "memory_bytes": 1073741824, "timeout_seconds": 1, "class": "virtualization"},
            "allowed_pools": ["primary"], "source": {"kind": "source_free_v1"},
            "repository_id": None, "repository_version": None,
            "artifacts": {"artifact_count": 4, "artifact_bytes": 33554432,
                "report_count": 4, "report_bytes": 33554432, "single_output_bytes": 33554432}}
        namespace = uuid.UUID(project_id)
        definitions = {}
        pipelines = {}
        policies = []
        locator = factory_stand_policy.delivery_check_source(factory_stand_policy.load_delivery_check_plan())
        class Client:
            def get(self, path):
                if path == f"/api/v1/projects/{project_id}/policy":
                    return {"project_id": project_id, "version": len(policies) + 1,
                        "definition": copy.deepcopy(policies[-1]),
                        "effective": {"sources": [{"project_id": project_id, "version": len(policies) + 1}],
                            "policy": {"artifacts": copy.deepcopy(policies[-1]["artifacts"]["value"])}}}
                if path.startswith("/api/v1/repositories/"):
                    return {"version": 1, "definition": {"repository_locator": locator,
                        "selection": {"allowed_references": ["refs/heads/main"]}}}
                if path.startswith("/api/v1/build-configurations/"):
                    identity = path.split("/")[4]
                    if identity in definitions:
                        return {"definition": copy.deepcopy(definitions[identity])}
                if path.startswith("/api/v1/pipelines/"):
                    result = copy.deepcopy(pipelines[path])
                    for node in result["dag"]["nodes"]:
                        execution = node["execution"]
                        if not execution.get("arguments"):
                            execution.pop("arguments", None)
                        if execution.get("concurrency") is None:
                            execution.pop("concurrency", None)
                    return result
                if path.startswith(f"/api/v1/projects/{project_id}/policy-versions/"):
                    version = int(path.split("/")[-2])
                    return copy.deepcopy(policies[version - 2].get("environment_bindings", {}))
                return {"definition": copy.deepcopy(original)}
            def post(self, path, key, body, **kwargs):
                if path == "/api/v1/pipelines":
                    resource = {"id": str(uuid.uuid5(namespace, key)), "version": 1, **copy.deepcopy(body)}
                    pipelines[f"/api/v1/pipelines/{resource['id']}/versions/{resource['version']}"] = resource
                    return {"resource": resource}
                if path == bootstrap.POOL_PATH:
                    return {"resource": {"id": "66666666-6666-4666-8666-666666666666", "version": 1, **body}}
                if path == bootstrap.ENROLLMENT_PATH:
                    return {"disposition": "applied", "credential": ENROLLMENT,
                        "pool_id": "66666666-6666-4666-8666-666666666666", "pool_version": 1,
                        "expires_at_unix_ms": 8000000000000}
                if path.endswith("/policy-versions"):
                    self_outer.assertEqual(kwargs["expected_version"], len(policies) + 1)
                    policies.append(copy.deepcopy(body["policy"]))
                    return {"resource": {"project_id": project_id, "version": len(policies) + 1}}
                self_outer.assertEqual(path, "/api/v1/build-configurations")
                identity = str(uuid.uuid5(namespace, key))
                definitions[identity] = copy.deepcopy(body["definition"])
                return {"resource": {"id": identity, "project_id": project_id,
                    "version": 1, "definition": body["definition"]}}
        self_outer = self
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            native = root / "native"; native.mkdir()
            output = root / "output"; output.mkdir()
            (native / "job-spec-policy.json").write_text(json.dumps({"octa": {
                "version": "v1", "plugin_digests": {"codex": "d" * 64, "shell": "f" * 64}}}))
            path = root / "catalog.json"
            path.write_text(json.dumps(catalog)); path.chmod(0o600)
            local_policy = json.loads(setup.POLICY.read_text())
            local_policy["ui_verification_timeout_millis"] = 420000
            policy_path = root / "delivery-policy.json"
            if project_snapshot:
                from local_stand_build_inputs import BuildSnapshot
                from stand_git_fixture import git, init_git_repository
                import shlex

                original["runtime"].update(operating_system="linux", architecture="arm64")
                committed_checks = [{"class": "repository.snapshot", "argv": ["make", "verify"]}]
                committed_policy = {**local_policy, "ui_verification_timeout_millis": 300000,
                    "octacity_verification_checks": committed_checks, "octacity_verification_environment": "reviewed"}
                policy_path.write_text(json.dumps(committed_policy), encoding="utf-8")
                example, plan = root / "example.json", root / "check-plan.json"
                example.write_bytes(factory_stand_policy.DELIVERY_EXAMPLE.read_bytes())
                plan.write_bytes(factory_stand_policy.DELIVERY_CHECK_PLAN.read_bytes())
                runner = root / "deployment/local-stand/delivery-test-command.mjs"
                runner.parent.mkdir(parents=True)
                shutil.copyfile(setup.REPOSITORY / "deployment/local-stand/delivery-test-command.mjs", runner)
                classifier = runner.with_name("delivery-cargo-failure.mjs")
                shutil.copyfile(setup.REPOSITORY / classifier.relative_to(root), classifier)
                init_git_repository(root)
                git(root, "add", policy_path.name, example.name, plan.name,
                    str(runner.relative_to(root)), str(classifier.relative_to(root)))
                git(root, "commit", "-qm", "reviewed verifier settings")
                snapshot = BuildSnapshot.capture(root)
                policy_path.write_text(json.dumps({**local_policy, "octacity_verification_environment": "dirty",
                    "octacity_verification_checks": [{"class": "repository.dirty", "argv": ["false"]}]}), encoding="utf-8")
                with mock.patch.object(setup, "POLICY", policy_path), mock.patch.object(setup, "REPOSITORY", root), \
                        mock.patch.object(factory_stand_policy, "DELIVERY_EXAMPLE", example), \
                        mock.patch.object(factory_stand_policy, "DELIVERY_CHECK_PLAN", plan), \
                        mock.patch("factory_delivery_ui.read_target_locks", return_value=()), \
                        mock.patch.object(setup.triage, "prepare_guest_image", return_value="qualified-guest"), \
                        mock.patch.object(setup, "install_controller"), \
                        mock.patch.object(setup, "_capture_policy", return_value=capture), \
                        mock.patch("configure_local_stand_agent.read_factory_agent_profile", return_value=agent_policy):
                    result = setup.stage(root, output, {"factory_profiles": path,
                        "factory_agent_profile": root / "agent.toml"}, project_id, "repository", namespace,
                        native, Client(), [], ["ui"], repository_locator=locator, snapshot=snapshot)
                installed = json.loads(result["factory_profiles"].read_text(encoding="utf-8"))
                verifiers, verifier_profiles = {}, {}
                for record in installed["protected_validation"]:
                    profile, = record["profiles"]
                    task = json.loads(profile["program"]["octafile"])["tasks"]["test"]
                    args = shlex.split(task["shell"].partition(" <<")[0])
                    parameters = json.loads(args[4])
                    if "project_checks" in parameters:
                        verifiers[args[3]] = parameters
                        verifier_profiles[args[3]] = profile
                self.assertEqual(set(verifiers), {"baseline", "candidate"})
                for parameters in verifiers.values():
                    self.assertEqual(parameters["project_checks"], committed_checks)
                    self.assertEqual(parameters["timeout"], 420000)
                bindings = [name for policy in policies for name in policy.get("environment_bindings", {})]
                self.assertTrue(bindings and all(name.startswith("reviewed-") for name in bindings))
                if check_pair_reuse:
                    candidate = verifier_profiles["candidate"]
                    record = next(row for row in installed["protected_validation"] if candidate in row["profiles"])
                    model = setup._verifier_scope(record)["inputs"]["author_profile"]

                    def current():
                        with mock.patch.object(setup, "REPOSITORY", root):
                            return setup._standard_verifiers_current(installed, project_id, model, Client(),
                                stand_policy=local_policy, snapshot=snapshot, precise_candidate=True,
                                project_environment="reviewed", project_checks=committed_checks)

                    self.assertTrue(current())
                    configured = definitions[candidate["build_configuration"]["id"]]
                    for enabled_network in ({"mode": "unrestricted"},
                                            {"mode": "restricted", "allowed_hosts": ["packages.example"]}):
                        with self.subTest(network=enabled_network["mode"]), \
                                mock.patch.dict(configured["runtime"], network=enabled_network):
                            self.assertFalse(current(), "an offline verifier Build must have networking disabled")
                    pipeline = pipelines[f"/api/v1/pipelines/{configured['pipeline_id']}/versions/{configured['pipeline_version']}"]
                    pipeline["dag"]["nodes"].append({**pipeline["dag"]["nodes"][0], "id": "package"})
                    self.assertFalse(current(), "the installed verifier Pipeline must contain only its selected node")
                    pipeline["dag"]["nodes"].pop()
                    node = pipeline["dag"]["nodes"][0]
                    binding = configured["environment"]["nodes"][candidate["pipeline_node"]]
                    pinned_policy = policies[configured["environment"]["project_policy_version"] - 2]
                    environment = pinned_policy["environment_bindings"][binding]
                    wrong_execution = {**node["execution"], "commands": ["package"]}
                    with mock.patch.dict(node, execution=wrong_execution), \
                            mock.patch.dict(environment, execution=wrong_execution):
                        self.assertFalse(current(), "the selected task must match the pinned environment and Pipeline")
                    with mock.patch.dict(environment, managed_task_digest="a" * 64):
                        self.assertFalse(current(), "an unrelated managed task must not be used by the verifier")
                    policies.append({**policies[-1], "environment_bindings": {}})
                    self.assertTrue(current(), "a compatible original Build and policy must remain reusable")
                    schema = record["report"]["schema"]
                    with mock.patch.dict(record["report"], {"schema": {**schema, "digest": "0" * 64}}):
                        self.assertFalse(current(), "the installed candidate report must match the v17 schema digest")
                    candidate["build_configuration"]["version"] += 1
                    for row in installed["execution_contracts"]:
                        if row["tool"] == candidate["executor"]:
                            row["build_configuration"] = copy.deepcopy(candidate["build_configuration"])
                    self.assertFalse(current(), "the installed baseline and candidate must select the same Build")
                return
            policy_path.write_text(json.dumps(local_policy))
            with mock.patch.object(setup, "POLICY", policy_path), \
                    mock.patch.object(setup.triage, "prepare_guest_image", return_value="qualified-guest"), \
                    mock.patch.object(setup, "install_controller"), \
                    mock.patch.object(setup, "_capture_policy", return_value=capture), \
                    mock.patch("configure_local_stand_agent.read_factory_agent_profile", return_value=agent_policy):
                result = setup.stage(root, output, {"factory_profiles": path,
                    "factory_agent_profile": root / "agent.toml"}, project_id, "repository", namespace,
                    native, Client(), [], ["ui"], repository_locator="https://github.com/example/other.git")
            installed = json.loads(result["factory_profiles"].read_text())
            self.assertEqual(original["runtime"]["timeout_seconds"], 1)
            import shlex
            self.assertFalse(any("delivery-candidate-repository-checks" in row["identity"]
                                for row in installed["execution_contracts"]),
                "a stand for another repository must not register the OctaCity verifier")
            candidate_reports = {}
            for record in installed["protected_validation"]:
                profile, = record["profiles"]
                octafile = json.loads(profile["program"]["octafile"])
                arguments = shlex.split(octafile["tasks"]["test"]["shell"].partition(" <<")[0])
                parameters = json.loads(arguments[4])
                if "facts" in record:
                    candidate_reports.setdefault("ui_environment" in parameters, {})[
                        parameters.get("precise_candidate_diagnostics", False)] = record["report"]["schema"]
                elapsed = profile["project_permissions"]["resources"]["elapsed_millis"]
                build_timeout = definitions[profile["build_configuration"]["id"]]["runtime"]["timeout_seconds"]
                if "ui_environment" in parameters:
                    self.assertEqual(parameters["timeout"], 420000)
                    self.assertTrue(parameters["use_flow_deadline"])
                    self.assertEqual(elapsed, 420000)
                    self.assertEqual(build_timeout, 420)
                else:
                    if observe_verifier is not None:
                        observe_verifier(build_timeout, elapsed)
                    self.assertEqual(parameters["timeout"], 60000)
                    self.assertEqual(elapsed, 300000)
                    with self.subTest(ordinary_verifier=profile["executor"]["identity"]):
                        self.assertEqual(build_timeout, 300,
                            "the signed JobSpec must fit the full elapsed grant, including report time")
                        self.assertTrue(parameters.get("use_flow_deadline"),
                            "a narrower authored deadline must leave time for reporting")
            for ui_environment in (False, True):
                schemas = candidate_reports[ui_environment]
                self.assertEqual(set(schemas), {False, True})
                self.assertNotEqual(schemas[False], schemas[True])
            project = installed["projects"][0]
            coder = project["role_profiles"]["delivery-coder"]["ceiling"]
            runtime = definitions[coder["build_configuration"]["id"]]["runtime"]
            self.assertEqual(runtime["timeout_seconds"], 3600)
            self.assertEqual(runtime["memory_bytes"], 4294967296)
            self.assertEqual(runtime["writable_disk_bytes"], 4294967296)
            capacity = definitions[coder["build_configuration"]["id"]]["artifacts"]
            self.assertEqual(coder["permissions"]["outputs"]["max_artifact_count"], 4096)
            self.assertGreaterEqual(capacity["artifact_count"], 4096,
                "the real Coder profile must fit the registered Build output capacity")
            self.assertGreaterEqual(policies[-1]["artifacts"]["value"]["artifact_count"], 4096,
                "the ordinary Project policy must also admit that same Coder capacity")
            self.assertEqual(capacity["single_output_bytes"], 33554432)
            self.assertEqual(original["artifacts"]["artifact_count"], 4,
                "the retained ordinary configuration must stay immutable")
            policy = tomllib.loads(result["factory_agent_profile"].read_text())
            self.assertNotIn("delivery_managed_elapsed_millis", policy)
            ceiling = next(row["metadata"]["permission_declarations"] for row in reversed(project["references"])
                if row["kind"] == "permission_ceiling")
            for permissions in (coder["permissions"], policy["factory_permissions"], ceiling):
                self.assertEqual(permissions["resources"]["disk_bytes"], 4294967296)
                self.assertEqual(permissions["outputs"]["max_artifact_count"], 4096,
                    "Coder, the installed Agent and the access ceiling must admit the same output contract")
                self.assertEqual(permissions["outputs"]["max_report_count"], 4096)
                self.assertEqual(permissions["outputs"]["max_artifact_bytes"], 33554432)
                self.assertEqual(permissions["outputs"]["max_report_bytes"], 33554432)
                self.assertEqual(permissions["resources"]["memory_bytes"], 4294967296)
                self.assertEqual(permissions["resources"]["process_count"], 256)
                self.assertEqual(permissions["resources"]["elapsed_millis"], 3600000)
                self.assertEqual(permissions["max_descendants"], 255)
            reviewer = project["role_profiles"]["delivery-reviewer"]["ceiling"]
            self.assertEqual(definitions[reviewer["build_configuration"]["id"]]["runtime"]["timeout_seconds"], 300)
            self.assertEqual(definitions[reviewer["build_configuration"]["id"]]["runtime"]["memory_bytes"], 4294967296)
            devops = project["role_profiles"]["delivery-devops"]["ceiling"]
            devops_build = definitions.get(devops["build_configuration"]["id"], original)
            self.assertEqual(devops_build["source"], {"kind": "source_free_v1"})
            self.assertIsNone(devops_build["repository_id"])
            self.assertEqual(devops_build["artifacts"]["artifact_count"], 4096,
                "DevOps must not inherit the four-artifact Triage Build")
            self.assertEqual(devops_build["artifacts"]["report_count"], 4096)
            self.assertEqual(devops_build["artifacts"]["artifact_bytes"], 33554432)
            self.assertEqual(devops_build["artifacts"]["report_bytes"], 33554432)
            self.assertNotIn("/workspace/source", [row["root"] for row in devops["permissions"]["mounts"]])
            author = project["role_profiles"][setup.TESTER_PREPARE_MODE]["ceiling"]
            client = Client()
            with mock.patch.object(client, "get", wraps=client.get) as read:
                self.assertTrue(setup._standard_verifiers_current(installed, project_id, author["toolchain"]["model"],
                    client, stand_policy=local_policy, precise_candidate=True))
            expected_builds = {f"/api/v1/build-configurations/{build['id']}/versions/{build['version']}"
                for row in installed["protected_validation"] for profile in row["profiles"]
                for build in [profile["build_configuration"]]}
            self.assertEqual(len(expected_builds), 2)
            self.assertCountEqual([call.args[0] for call in read.call_args_list], expected_builds)
            candidate = next(row for row in installed["protected_validation"] if "facts" in row)
            candidate_profile, = candidate["profiles"]
            self.assertEqual(len([output for output in candidate_profile["outputs"]
                                  if output["output_kind"] == "report"]), 2)
            candidate_build = definitions[candidate_profile["build_configuration"]["id"]]
            with mock.patch.dict(candidate_build["runtime"], timeout_seconds=299):
                self.assertFalse(setup._standard_verifiers_current(installed, project_id,
                    author["toolchain"]["model"], client, stand_policy=local_policy, precise_candidate=True))
            for limit, ceiling in (("report_count", 1), ("report_bytes", 1),
                                   ("artifact_count", 1), ("artifact_bytes", 1)):
                with self.subTest(stale_verifier_limit=limit), \
                        mock.patch.dict(candidate_build["artifacts"], {limit: ceiling}):
                    self.assertFalse(setup._standard_verifiers_current(installed, project_id,
                        author["toolchain"]["model"], Client(), stand_policy=local_policy, precise_candidate=True))
            self.assertEqual(author["permissions"]["resources"]["process_count"], 256,
                "Codex and the author's check worker must fit the same public-check allowance")
            self.assertEqual(author["permissions"]["max_descendants"], 255)
            self.assertEqual(definitions[author["build_configuration"]["id"]]["runtime"]["memory_bytes"], 4294967296)
            self.assertEqual(definitions[author["build_configuration"]["id"]]["runtime"]["timeout_seconds"], 900)
            for role in (reviewer, author):
                self.assertEqual(role["permissions"]["resources"]["disk_bytes"], 4294967296)
                self.assertEqual(definitions[role["build_configuration"]["id"]]["runtime"]["writable_disk_bytes"], 4294967296)
            ui_checks = [row for validation in installed["protected_validation"] for row in validation["profiles"]
                         if any('ui_environment' in task.get('shell', '').partition(' <<')[0]
                                for task in json.loads(row["program"]["octafile"])["tasks"].values())]
            self.assertTrue(ui_checks)
            for check in ui_checks:
                self.assertEqual(check["project_permissions"]["resources"]["disk_bytes"], 4294967296)
                self.assertEqual(definitions[check["build_configuration"]["id"]]["runtime"]["writable_disk_bytes"], 4294967296)
            self.assertEqual(original["runtime"]["memory_bytes"], 1073741824)
            readonly = root / "readonly"
            readonly.mkdir(mode=0o700)
            profiles = readonly / "catalog.json"
            profiles.write_text(json.dumps(catalog)); profiles.chmod(0o600)
            definitions.clear()
            policies.clear()
            with mock.patch.object(setup.triage, "prepare_guest_image", return_value="qualified-guest"), \
                    mock.patch.object(setup, "install_controller"), \
                    mock.patch.object(setup, "_capture_policy", return_value=capture), \
                    mock.patch.dict(original["runtime"], timeout_seconds=360), \
                    mock.patch("configure_local_stand_agent.read_factory_agent_profile", return_value=copy.deepcopy(agent_policy)):
                result = setup.stage(readonly, readonly, {"factory_profiles": profiles,
                    "factory_agent_profile": readonly / "agent.toml"}, project_id, "repository", namespace,
                    native, Client(), [], [])
            readonly_catalog = json.loads(result["factory_profiles"].read_text())
            ordinary = next(row["profiles"][0] for row in readonly_catalog["protected_validation"] if "facts" in row)
            self.assertEqual(definitions[ordinary["build_configuration"]["id"]]["runtime"]["timeout_seconds"], 360,
                "the verifier needs a minimum timeout and can retain a longer configured one")
            selected = readonly_catalog["projects"][0]["role_profiles"]["delivery-coder-readonly"]["ceiling"]
            self.assertEqual(selected["permissions"]["outputs"]["max_artifact_count"], 4096)
            self.assertEqual(definitions[selected["build_configuration"]["id"]]["artifacts"]["artifact_count"], 4096)
            self.assertEqual(policies[-1]["artifacts"]["value"]["artifact_count"], 4096,
                "read-only Delivery must reconcile Project capacity too")
            for mode, write_paths in (("writable", ["ui"]), ("readonly", [])):
                for disk_bytes, refused in ((0, True), (134217728, True), (1073741824, True),
                                            (2147483648, True), (8589934592, False)):
                    with self.subTest(delivery_mode=mode, manual_disk_bytes=disk_bytes):
                        selected_root = root / f"{mode}-{disk_bytes}"
                        selected_root.mkdir(mode=0o700)
                        selected_profiles = selected_root / "catalog.json"
                        selected_profiles.write_text(json.dumps(catalog)); selected_profiles.chmod(0o600)
                        source_profile = selected_root / "agent.toml"
                        source_profile.write_bytes(b"operator-owned Agent profile")
                        before = source_profile.read_bytes()
                        manual = copy.deepcopy(agent_policy)
                        manual.pop("delivery_managed_disk_bytes", None)
                        manual["factory_permissions"]["resources"]["disk_bytes"] = disk_bytes
                        definitions.clear()
                        policies.clear()
                        with mock.patch.object(setup.triage, "prepare_guest_image", return_value="qualified-guest"), \
                                mock.patch.object(setup, "install_controller"), \
                                mock.patch.object(setup, "_capture_policy", return_value=capture), \
                                mock.patch("configure_local_stand_agent.read_factory_agent_profile", side_effect=lambda _: copy.deepcopy(manual)):
                            def prepare():
                                return setup.stage(selected_root, selected_root, {"factory_profiles": selected_profiles,
                                    "factory_agent_profile": source_profile}, project_id, "repository", namespace,
                                    native, Client(), [], write_paths)
                            if refused:
                                with self.assertRaisesRegex(ValueError, rf"disk_bytes.*4294967296.*{disk_bytes}"):
                                    prepare()
                                self.assertFalse((selected_root / "delivery-agent.toml").exists())
                            else:
                                selected_policy = tomllib.loads(prepare()["factory_agent_profile"].read_text())
                                self.assertEqual(selected_policy["factory_permissions"]["resources"]["disk_bytes"], 8589934592)
                        self.assertEqual(source_profile.read_bytes(), before)
                        self.assertEqual(manual["factory_permissions"]["resources"]["disk_bytes"], disk_bytes)

            # A larger retained template must stay coherent all the way to the
            # ordinary verifier Build, not only its advertised permissions.
            larger = copy.deepcopy(catalog)
            larger["codex"][0]["project_permissions"]["resources"].update(
                memory_bytes=8589934592, disk_bytes=8589934592)
            larger_agent = copy.deepcopy(agent_policy)
            larger_agent["factory_permissions"]["resources"].update(
                memory_bytes=8589934592, disk_bytes=8589934592)
            original["runtime"].update(memory_bytes=8589934592, writable_disk_bytes=8589934592)
            for mode, write_paths in (("writable", ["ui"]), ("readonly", [])):
                with self.subTest(larger_verifier_template=mode):
                    selected_root = root / f"larger-{mode}"
                    selected_root.mkdir(mode=0o700)
                    selected_profiles = selected_root / "catalog.json"
                    selected_profiles.write_text(json.dumps(larger)); selected_profiles.chmod(0o600)
                    definitions.clear(); policies.clear()
                    with mock.patch.object(setup.triage, "prepare_guest_image", return_value="qualified-guest"), \
                            mock.patch.object(setup, "install_controller"), \
                            mock.patch.object(setup, "_capture_policy", return_value=capture), \
                            mock.patch("configure_local_stand_agent.read_factory_agent_profile", return_value=copy.deepcopy(larger_agent)):
                        result = setup.stage(selected_root, selected_root, {"factory_profiles": selected_profiles,
                            "factory_agent_profile": selected_root / "agent.toml"}, project_id, "repository", namespace,
                            native, Client(), [], write_paths)
                    retained = json.loads(result["factory_profiles"].read_text())
                    for validation in retained["protected_validation"]:
                        for profile in validation["profiles"]:
                            runtime = definitions[profile["build_configuration"]["id"]]["runtime"]
                            self.assertEqual(profile["project_permissions"]["resources"]["disk_bytes"], 8589934592)
                            self.assertEqual(profile["project_permissions"]["resources"]["memory_bytes"], 8589934592)
                            self.assertEqual(runtime["writable_disk_bytes"], 8589934592)
                            self.assertEqual(runtime["memory_bytes"], 8589934592)

                    for field in ("memory_bytes", "writable_disk_bytes"):
                        with self.subTest(retained_verifier_conflict=field):
                            import hashlib
                            stale = copy.deepcopy(retained)
                            profiles = [profile for validation in stale["protected_validation"]
                                for profile in validation["profiles"]]
                            definition = copy.deepcopy(definitions[profiles[0]["build_configuration"]["id"]])
                            definition["runtime"][field] = 4294967296
                            historical = Client().post("/api/v1/build-configurations", f"old-verifier-{field}",
                                {"project_id": project_id, "definition": definition})["resource"]
                            reference = {key: historical[key] for key in ("id", "project_id", "version")}
                            reference["definition_digest"] = hashlib.sha256(json.dumps(definition,
                                sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode()).hexdigest()
                            for profile in profiles:
                                profile["build_configuration"] = copy.deepcopy(reference)
                            saved = selected_root / f"stale-{field}.json"
                            saved.write_text(json.dumps(stale)); saved.chmod(0o600)
                            repaired_directory = selected_root / f"repair-{field}"
                            repaired_directory.mkdir(mode=0o700)
                            previous_agent = tomllib.loads(result["factory_agent_profile"].read_text())
                            with mock.patch.object(setup.triage, "prepare_guest_image", return_value="qualified-guest"), \
                                    mock.patch.object(setup, "install_controller"), \
                                    mock.patch.object(setup, "_capture_policy", return_value=capture), \
                                    mock.patch("factory_delivery_worker.prepare", return_value="66666666-6666-4666-8666-666666666666"), \
                                    mock.patch("configure_local_stand_agent.read_factory_agent_profile", return_value=copy.deepcopy(previous_agent)):
                                repaired = setup.stage(selected_root, repaired_directory, {"factory_profiles": saved,
                                    "factory_agent_profile": result["factory_agent_profile"]}, project_id, "repository",
                                    namespace, native, Client(), [], [])
                                self.assertIn("factory_profiles", repaired,
                                    "startup must replace verifier bindings whose actual Build cannot admit their permissions")
                                restored = json.loads(repaired["factory_profiles"].read_text())
                                self.assertEqual(restored["protected_validation"][:len(stale["protected_validation"])],
                                    stale["protected_validation"], "old Run bindings must remain immutable")
                                for validation in restored["protected_validation"][len(stale["protected_validation"]):]:
                                    for profile in validation["profiles"]:
                                        capacity = definitions[profile["build_configuration"]["id"]]["runtime"]
                                        self.assertEqual(capacity["memory_bytes"], 8589934592)
                                        self.assertEqual(capacity["writable_disk_bytes"], 8589934592)
                                self.assertGreater(len(restored["protected_validation"]), len(stale["protected_validation"]))
                                before = copy.deepcopy(definitions)
                                with mock.patch.object(setup, "resolve_delivery_schemas",
                                        wraps=setup.resolve_delivery_schemas) as schema_export:
                                    self.assertEqual(setup.stage(selected_root, repaired_directory, repaired, project_id,
                                        "repository", namespace, native, Client(), [], []), {})
                                schema_export.assert_not_called()
                                self.assertEqual(definitions, before, "a repeat startup must not publish more Builds")
                            self.assertEqual(definitions[reference["id"]], definition)
                            self.assertEqual(json.loads(saved.read_text()), stale)

            managed = copy.deepcopy(agent_policy)
            managed["delivery_managed_disk_bytes"] = 1073741824
            managed["factory_permissions"]["resources"]["disk_bytes"] = 1073741824
            original["runtime"].update(memory_bytes=1073741824, writable_disk_bytes=1073741824)
            current_catalog = copy.deepcopy(catalog)
            counter = 0
            def update_workspace(required_bytes, current_agent, current_catalog):
                nonlocal counter
                counter += 1
                selected_root = root / f"managed-{counter}"
                selected_root.mkdir(mode=0o700)
                profiles = selected_root / "catalog.json"
                profiles.write_text(json.dumps(current_catalog)); profiles.chmod(0o600)
                selected_policy = json.loads(setup.POLICY.read_text())
                selected_policy["public_check_resources"]["disk_bytes"] = required_bytes
                policy_path = selected_root / "policy.json"
                policy_path.write_text(json.dumps(selected_policy))
                # A newer packaged Triage default cannot change the origin of
                # the seed retained in this installation's catalog.
                newer_triage = factory_stand_policy.load_triage_policy()
                newer_triage["resources"]["disk_bytes"] = 2147483648
                triage_path = selected_root / "triage-policy.json"
                triage_path.write_text(json.dumps(newer_triage))
                definitions.clear(); policies.clear()
                with mock.patch.object(setup, "POLICY", policy_path), \
                        mock.patch.object(factory_stand_policy, "TRIAGE_POLICY", triage_path), \
                        mock.patch.object(setup.triage, "prepare_guest_image", return_value="qualified-guest"), \
                        mock.patch.object(setup, "install_controller"), \
                        mock.patch.object(setup, "_capture_policy", return_value=capture), \
                        mock.patch("configure_local_stand_agent.read_factory_agent_profile", return_value=copy.deepcopy(current_agent)):
                    result = setup.stage(selected_root, selected_root, {"factory_profiles": profiles,
                        "factory_agent_profile": selected_root / "agent.toml"}, project_id, "repository", namespace,
                        native, Client(), [], ["ui"])
                return (tomllib.loads(result["factory_agent_profile"].read_text()),
                        json.loads(result["factory_profiles"].read_text()))
            for required in (4294967296, 8589934592, 8589934592, 17179869184):
                before = copy.deepcopy((managed, current_catalog))
                updated, updated_catalog = update_workspace(required, managed, current_catalog)
                self.assertEqual(updated["factory_permissions"]["resources"]["disk_bytes"], required)
                self.assertEqual(updated["delivery_managed_disk_bytes"], required)
                self.assertEqual((managed, current_catalog), before, "staging must preserve the installed inputs")
                if managed["factory_permissions"]["resources"]["disk_bytes"] == required:
                    self.assertEqual((updated, updated_catalog), before, "an unchanged policy is idempotent")
                managed, current_catalog = updated, updated_catalog
            larger_manual = copy.deepcopy(managed)
            larger_manual["factory_permissions"]["resources"]["disk_bytes"] = 34359738368
            preserved, _ = update_workspace(17179869184, larger_manual, current_catalog)
            self.assertEqual(preserved["factory_permissions"]["resources"]["disk_bytes"], 34359738368)
            self.assertNotIn("delivery_managed_disk_bytes", preserved)
            preserved["factory_permissions"]["resources"]["disk_bytes"] = 17179869184
            with self.assertRaisesRegex(ValueError, "disk_bytes.*34359738368.*17179869184"):
                update_workspace(34359738368, preserved, current_catalog)
            for manual, required in ((1073741824, 34359738368), (34359738368, 68719476736)):
                altered = copy.deepcopy(managed)
                altered["factory_permissions"]["resources"]["disk_bytes"] = manual
                with self.subTest(manual_after_managed_upgrade=manual):
                    with self.assertRaisesRegex(ValueError, rf"disk_bytes.*{required}.*{manual}"):
                        update_workspace(required, altered, current_catalog)
                    self.assertEqual(altered["factory_permissions"]["resources"]["disk_bytes"], manual)
                    self.assertEqual(altered["delivery_managed_disk_bytes"], 17179869184)

    def test_startup_detects_and_additively_upgrades_the_old_ui_process_ceiling(self):
        import tempfile
        from unittest import mock
        import factory_delivery_setup as setup
        from factory_triage_setup import _reference
        catalog, project_id, capture, build, toolchain = model_installation_fixture()
        worker = copy.deepcopy(catalog["codex"][0])
        worker["project_permissions"]["resources"].update(elapsed_millis=300000, process_count=64)
        client = mock.Mock()
        client.get.return_value = verifier_build_fixture()
        catalog = setup.delivery_models(catalog, project_id, capture, ["tools"],
            code_build={**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"})
        project = catalog["projects"][0]
        selected = project["role_profiles"][setup.TESTER_PREPARE_MODE]["ceiling"]
        author = next(row for row in catalog["codex"] if row["toolchain"] == selected["toolchain"]
            and row["build_configuration"] == selected["build_configuration"])
        def install(stand_policy=None):
            for ui in (False, True):
                setup.install_test_commands(catalog, project, worker, [toolchain["plugin"], _reference("shell")],
                    capture, None, author=author, ui_environment=ui, stand_policy=stand_policy)
        policy = json.loads(setup.POLICY.read_text())
        policy["ui_verification_process_count"] = 64
        policy["public_check_resources"]["process_count"] = 64
        with tempfile.TemporaryDirectory() as directory:
            previous = Path(directory) / "policy.json"
            previous.write_text(json.dumps(policy))
            with mock.patch.object(setup, "POLICY", previous):
                install()
                self.assertTrue(setup._standard_verifiers_current(catalog, project_id, author["toolchain"]["model"], client))
        retained = copy.deepcopy(catalog["protected_validation"])
        logical = {row["identity"] for row in catalog["execution_contracts"]}
        self.assertFalse(setup._standard_verifiers_current(catalog, project_id, author["toolchain"]["model"], client),
            "unchanged scripts must not hide an obsolete browser process ceiling")
        install()
        self.assertEqual(catalog["protected_validation"][:4], retained)
        self.assertEqual(len(catalog["protected_validation"]), 6)
        self.assertEqual({row["identity"] for row in catalog["execution_contracts"]}, logical)
        self.assertTrue(setup._standard_verifiers_current(catalog, project_id, author["toolchain"]["model"], client))
        revised = {**json.loads(setup.POLICY.read_text()), "ui_verification_timeout_millis": 420000}
        self.assertFalse(setup._standard_verifiers_current(catalog, project_id, author["toolchain"]["model"],
                                                           client, stand_policy=revised))
        runtime = client.get.return_value["definition"]["runtime"]
        runtime["timeout_seconds"] = 299
        self.assertFalse(setup._standard_verifiers_current(catalog, project_id, author["toolchain"]["model"], client))
        runtime["timeout_seconds"] = 300
        before = copy.deepcopy(catalog)
        install()
        self.assertEqual(catalog, before)
        runtime["timeout_seconds"] = 420
        install(revised)
        self.assertTrue(setup._standard_verifiers_current(catalog, project_id, author["toolchain"]["model"],
                                                          client, stand_policy=revised))
        self.assertFalse(setup._standard_verifiers_current(catalog, project_id, author["toolchain"]["model"], client),
                         "the old five-minute command is retained but no longer the current choice")
        runtime["timeout_seconds"] = 300
        install()
        self.assertTrue(setup._standard_verifiers_current(catalog, project_id, author["toolchain"]["model"], client))

    def test_verifier_readiness_uses_only_the_current_tasks_resources(self):
        from unittest import mock
        import factory_delivery_setup as setup

        catalog, project_id, capture, build, toolchain = model_installation_fixture()
        worker = copy.deepcopy(catalog["codex"][0])
        worker["project_permissions"]["resources"]["elapsed_millis"] = 300000
        catalog = setup.delivery_models(catalog, project_id, capture, [],
            code_build={**build, "id": "delivery-worker"})
        project = catalog["projects"][0]
        author = next(row for row in catalog["codex"] if row.get("protected_tests"))
        plugins = [toolchain["plugin"], setup.triage._reference("shell")]
        for ui in (False, True):
            setup.install_test_commands(catalog, project, worker, plugins,
                capture, None, author=author, ui_environment=ui, precise_candidate=True)

        current, = (row for row in catalog["protected_validation"] if "facts" not in row
            and row["profiles"][0]["observation_contract"]["report_version"] == "v4")
        history = copy.deepcopy(current)
        current["profiles"][0]["project_permissions"]["resources"]["process_count"] = 1
        catalog["protected_validation"].append(history)
        current_pin, history_pin = fixture_command_selections("factory-command-selections",
            json.dumps([current["profiles"][0], history["profiles"][0]]))
        declaration = next(row for row in catalog["execution_contracts"] if row["tool"] == current_pin["tool"])
        declaration.update(current_pin)
        catalog["retained_execution_implementations"].append(history_pin)

        client = mock.Mock()
        client.get.return_value = verifier_build_fixture()
        author_model = author["toolchain"]["model"]
        self.assertFalse(setup._standard_verifiers_current(catalog, project_id, author_model, client,
            precise_candidate=True), "historical grants cannot satisfy the current command's resource check")
        for already_installed in (True, False):
            with self.subTest(already_installed=already_installed):
                installed = copy.deepcopy(catalog)
                if not already_installed:
                    installed["protected_validation"].remove(history)
                    installed["retained_execution_implementations"].remove(history_pin)
                setup.install_test_commands(installed, installed["projects"][0], worker, plugins, capture, None,
                    author=author, ui_environment=True, precise_candidate=True)
                self.assertEqual(installed["protected_validation"], catalog["protected_validation"])
                self.assertIn(declaration, installed["retained_execution_contracts"])
                self.assertNotIn(history_pin, installed["retained_execution_implementations"])
                self.assertTrue(setup._standard_verifiers_current(installed, project_id, author_model, client,
                    precise_candidate=True))
                before = copy.deepcopy(installed)
                setup.install_test_commands(installed, installed["projects"][0], worker, plugins, capture, None,
                    author=author, ui_environment=True, precise_candidate=True)
                self.assertEqual(installed, before)

    def test_repository_verifier_is_current_only_with_its_required_target_results_policy(self):
        from dataclasses import replace
        from unittest import mock
        import factory_delivery_setup as setup

        catalog, project_id, capture, build, toolchain = model_installation_fixture()
        worker = copy.deepcopy(catalog["codex"][0])
        worker["project_permissions"]["resources"]["elapsed_millis"] = 300000
        catalog = setup.delivery_models(catalog, project_id, capture, [], code_build={**build, "id": "delivery-worker"})
        author = next(row for row in catalog["codex"] if row.get("protected_tests"))
        plugins = [toolchain["plugin"], setup.triage._reference("shell")]
        expected = setup.resolve_repository_verification(factory_stand_policy.load_delivery_check_plan())
        setup.install_test_commands(catalog, catalog["projects"][0], worker, plugins, capture, None,
                                    author=author, precise_candidate=True)
        client = mock.Mock()
        client.get.return_value = verifier_build_fixture()
        for target_results in (False, True):
            with self.subTest(target_results=target_results):
                installed = copy.deepcopy(catalog)
                setup.install_test_commands(installed, installed["projects"][0], worker, plugins, capture, None,
                    author=author, ui_environment=True, precise_candidate=True,
                    repository_verification=replace(expected, target_results=target_results))
                client.get.side_effect = lambda path: (verifier_authoring_fixture(installed, expected)
                    if path.endswith("/factory-authoring-capabilities") else verifier_build_fixture())
                self.assertEqual(setup._standard_verifiers_current(installed, project_id,
                    author["toolchain"]["model"], client, precise_candidate=True, repository_verification=expected),
                    target_results)
                previous = copy.deepcopy(installed["protected_validation"])
                setup.install_test_commands(installed, installed["projects"][0], worker, plugins, capture, None,
                    author=author, ui_environment=True, precise_candidate=True, repository_verification=expected)
                self.assertEqual(installed["protected_validation"][:len(previous)], previous)
                self.assertEqual(len(installed["protected_validation"]), len(previous) + (not target_results))
                self.assertTrue(setup._standard_verifiers_current(installed, project_id,
                    author["toolchain"]["model"], client, precise_candidate=True, repository_verification=expected))

    def test_repository_verifier_reuse_checks_the_invocation_and_published_identity(self):
        import shlex
        from unittest import mock
        import factory_delivery_setup as setup

        seed, project_id, capture, build, toolchain = model_installation_fixture()
        worker = copy.deepcopy(seed["codex"][0])
        worker["project_permissions"]["resources"]["elapsed_millis"] = 300000
        catalog = setup.delivery_models(seed, project_id, capture, [], code_build={**build, "id": "delivery-worker"})
        author = next(row for row in catalog["codex"] if row.get("protected_tests"))
        plugins = [toolchain["plugin"], setup.triage._reference("shell")]
        verification = setup.resolve_repository_verification(factory_stand_policy.load_delivery_check_plan())
        setup.install_test_commands(catalog, catalog["projects"][0], worker, plugins, capture, None,
                                    author=author, precise_candidate=True)

        def install(installation):
            setup.install_test_commands(installation, installation["projects"][0], worker, plugins, capture, None,
                author=author, ui_environment=True, precise_candidate=True, repository_verification=verification)

        client = mock.Mock()
        client.get.return_value = verifier_build_fixture()

        def current(installation, *, advertised=None):
            capabilities = verifier_authoring_fixture(installation, verification) if advertised is None else advertised
            client.get.side_effect = lambda path: (capabilities
                if path.endswith("/factory-authoring-capabilities") else verifier_build_fixture())
            return setup._standard_verifiers_current(installation, project_id, author["toolchain"]["model"], client,
                precise_candidate=True, repository_verification=verification)

        install(catalog)
        self.assertTrue(current(catalog))
        with_additional_alias = copy.deepcopy(catalog)
        profile, = with_additional_alias["protected_validation"][-1]["profiles"]
        references = with_additional_alias["projects"][0]["references"]
        alias = copy.deepcopy(next(row for row in references if row["reference"] == profile["executor"]))
        alias["alias"] = "a-operator-label"
        del alias["metadata"]["command_output"]
        references.insert(0, alias)
        self.assertTrue(current(with_additional_alias))
        for defect in ("mode", "path", "isolation", "identity", "major", "metadata", "node_kind", "report_path", "entrypoints"):
            with self.subTest(defect=defect):
                installed = copy.deepcopy(catalog)
                profile, = installed["protected_validation"][-1]["profiles"]
                contract, = (row for row in installed["execution_contracts"] if row["tool"] == profile["executor"])
                if defect == "identity":
                    contract["identity"] = "other-project-verifier"
                elif defect == "major":
                    contract["major"] = 2
                elif defect in ("metadata", "node_kind"):
                    choice, = (row for row in installed["projects"][0]["references"]
                               if row["reference"] == profile["executor"])
                    if defect == "metadata":
                        del choice["metadata"]["command_output"]
                    else:
                        choice["metadata"]["node_kinds"] = ["reasoning"]
                else:
                    program = json.loads(profile["program"]["octafile"])
                    task = program["tasks"]["test"]
                    line, delimiter, script = task["shell"].partition(" <<")
                    argv = shlex.split(line)
                    if defect == "mode":
                        argv[3] = "baseline"
                    elif defect == "path":
                        argv[7] = "/workspace/scratch"
                    elif defect == "report_path":
                        task["reports"][0]["path"] = "output/obsolete.json"
                    else:
                        parameters = json.loads(argv[4])
                        if defect == "entrypoints":
                            parameters["entrypoints"] = ["obsolete.sh"]
                        else:
                            parameters["isolate_checks"] = False
                        argv[4] = json.dumps(parameters)
                    task["shell"] = shlex.join(argv) + delimiter + script
                    profile["program"]["octafile"] = json.dumps(program)

                self.assertFalse(current(installed))
                previous = copy.deepcopy(contract)
                retained = copy.deepcopy(installed["protected_validation"])
                install(installed)
                self.assertTrue(current(installed))
                self.assertEqual(installed["protected_validation"][:len(retained)], retained)
                if defect in ("identity", "major"):
                    self.assertIn(previous, installed["execution_contracts"])
                    replacement, = (row for row in installed["execution_contracts"]
                                    if row["identity"] == verification.identity and row["major"] == 1)
                    self.assertNotEqual(replacement["tool"], previous["tool"])
                    published = copy.deepcopy(installed)
                    install(installed)
                    self.assertEqual(installed, published)

        import factory_stand_flow
        duplicate = copy.deepcopy(catalog)
        original_tool, other = add_second_repository_verifier(duplicate)

        def publish_selection(installation):
            return factory_stand_flow._delivery_command(
                verifier_authoring_fixture(installation, verification)["commands"],
                {"alias": "protected.validation", "outcome": "validated", "result": verification.report},
                verification.identity, required_version="v7")

        with self.assertRaisesRegex(ValueError, "однозначная команда"):
            publish_selection(duplicate)
        self.assertFalse(current(duplicate))
        # A compatible profile in the file cannot qualify a different command advertised by Server.
        incompatible = copy.deepcopy(duplicate)
        profile, = incompatible["protected_validation"][-1]["profiles"]
        program = json.loads(profile["program"]["octafile"])
        task = program["tasks"]["test"]
        line, delimiter, script = task["shell"].partition(" <<")
        argv = shlex.split(line)
        parameters = json.loads(argv[4])
        del parameters["ui_environment"]
        argv[4] = json.dumps(parameters)
        task["shell"] = shlex.join(argv) + delimiter + script
        profile["program"]["octafile"] = json.dumps(program)
        advertised = verifier_authoring_fixture(incompatible, verification)
        advertised["commands"] = [row for row in advertised["commands"] if row["execution"]["tool"] == other["tool"]]
        self.assertFalse(current(incompatible, advertised=advertised))

        install(duplicate)
        self.assertTrue(current(duplicate))
        self.assertEqual(publish_selection(duplicate)["build"]["tool"], original_tool)
        self.assertIn(other, duplicate["retained_execution_contracts"])

    def test_repository_verifier_upgrade_preserves_active_and_historical_owners(self):
        from unittest.mock import patch
        import factory_delivery_setup as setup

        plan = factory_stand_policy.load_delivery_check_plan()
        for historical in (False, True):
            with self.subTest(historical=historical):
                catalog, project, install, prior = repository_verifier_with_prior_owner(plan, historical=historical)
                if historical:
                    install(plan)
                    self.assertIn(prior, catalog["retained_execution_contracts"])
                else:
                    install(plan)
                    runner = setup._verification_runner_source() + "\n// Revised runner fixture"
                    with patch.object(setup, "_verification_runner_source", return_value=runner):
                        install(plan)
                        self.assertIn(prior, catalog["execution_contracts"])
                        self.assertTrue(any(row["reference"] == prior["tool"] for row in project["references"]))
                        published = copy.deepcopy(catalog)
                        install(plan)
                        self.assertEqual(catalog, published)

    def test_repository_verifier_reinstallation_preserves_a_different_contract_in_the_same_major(self):
        plan = factory_stand_policy.load_delivery_check_plan()
        for historical in (False, True):
            with self.subTest(historical=historical):
                catalog, _, install, prior = repository_verifier_with_prior_owner(
                    plan, historical=historical, same_major=True)
                install(plan)
                self.assertIn(prior, catalog["retained_execution_contracts"])
                current, = (row for row in catalog["execution_contracts"] if row["identity"] == prior["identity"])
                self.assertEqual(current["major"], prior["major"])
                self.assertNotEqual(current["tool"], prior["tool"])
                installed = copy.deepcopy(catalog)
                install(plan)
                self.assertEqual(catalog, installed)

    def test_repository_verifier_keeps_manual_project_aliases(self):
        plan = factory_stand_policy.load_delivery_check_plan()
        for field in ("tool", "model_or_tool"):
            with self.subTest(field=field):
                catalog, project, install = repository_verifier_installation()
                install(plan)
                prior, reserved = occupy_repository_verifier_alias(catalog, project, field)
                install(plan)
                self.assertIn(reserved, project["references"])
                self.assertIn(prior, catalog["retained_execution_contracts"])
                installed = copy.deepcopy(catalog)
                install(plan)
                self.assertEqual(catalog, installed)

    def test_repository_verifier_reuses_policy_alias_with_null_metadata(self):
        catalog, project, install = repository_verifier_installation()
        plan = factory_stand_policy.load_delivery_check_plan()
        install(plan)
        profile, = catalog["protected_validation"][-1]["profiles"]
        binding, = (row for row in catalog["execution_contracts"] if row["tool"] == profile["executor"])
        policy, = (row for row in project["references"] if row["reference"] == binding["model_or_tool"])
        policy["metadata"] = None
        installed = copy.deepcopy(catalog)

        install(plan)

        current, = (row for row in catalog["execution_contracts"] if row["identity"] == binding["identity"])
        self.assertEqual(current["tool"], binding["tool"])
        self.assertEqual(catalog, installed)

    def test_baseline_verifier_omitted_and_null_binding_fields_are_equivalent(self):
        from unittest import mock
        import factory_delivery_setup as setup

        catalog, project_id, capture, build, toolchain = model_installation_fixture()
        worker = copy.deepcopy(catalog["codex"][0])
        worker["project_permissions"]["resources"]["elapsed_millis"] = 300000
        catalog = setup.delivery_models(catalog, project_id, capture, [],
            code_build={**build, "id": "delivery-worker"})
        author = next(row for row in catalog["codex"] if row.get("protected_tests"))
        plugins = [toolchain["plugin"], setup.triage._reference("shell")]
        flow_schemas = setup.resolve_delivery_schemas()

        def install(installation, *, ui):
            setup.install_test_commands(installation, installation["projects"][0], worker, plugins, capture,
                None, author=author, ui_environment=ui, precise_candidate=True, flow_schemas=flow_schemas)

        for ui in (False, True):
            install(catalog, ui=ui)
        client = mock.Mock()
        client.get.return_value = verifier_build_fixture()
        author_model = author["toolchain"]["model"]
        self.assertTrue(setup._standard_verifiers_current(catalog, project_id, author_model, client,
            precise_candidate=True))

        for null_facts, null_capture in ((True, False), (False, True), (True, True)):
            stored = copy.deepcopy(catalog)
            baseline, = (row for row in stored["protected_validation"] if "facts" not in row
                and row["profiles"][0]["observation_contract"]["report_version"] == "v4")
            if null_facts:
                baseline["facts"] = None
            if null_capture:
                baseline["inputs"]["capture_tool"] = None
            with self.subTest(operation="readiness", null_facts=null_facts, null_capture=null_capture):
                self.assertTrue(setup._standard_verifiers_current(stored, project_id, author_model, client,
                    precise_candidate=True))
            with self.subTest(operation="reinstall", null_facts=null_facts, null_capture=null_capture):
                before = copy.deepcopy(stored)
                with mock.patch.object(setup.execution_contracts, "packaged_server_json",
                        side_effect=fixture_command_selections) as server:
                    install(stored, ui=True)
                self.assertEqual(stored, before)
                server.assert_not_called()

    def test_agent_elapsed_upgrade_preserves_manual_ceiling(self):
        import factory_delivery_setup as setup
        catalog, project_id, capture, build, _ = model_installation_fixture()
        original = catalog["codex"][0]
        original["project_permissions"]["resources"]["elapsed_millis"] = 300000
        catalog = setup.delivery_models(catalog, project_id, capture, [],
            code_build={**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"})
        project = catalog["projects"][0]
        agent = {"factory_permissions": {"plugins": [], "tools": [], **copy.deepcopy(original["project_permissions"])},
                 "factory_credential_profiles": {"triage-model": {"path": "/private/login"}}}
        setup.install_access_ceiling(catalog, project)
        # A retained installation predates elapsed provenance.
        agent["factory_permissions"]["resources"]["elapsed_millis"] = 900000
        setup._extend_agent(agent, catalog, project, [], "triage-model")
        self.assertEqual(agent["factory_permissions"]["resources"]["elapsed_millis"], 900000)
        self.assertNotIn("delivery_managed_elapsed_millis", agent)
        manual = copy.deepcopy(agent)
        manual["factory_permissions"]["resources"]["elapsed_millis"] = 750000
        with self.assertRaisesRegex(ValueError, "elapsed_millis.*900000.*750000"):
            setup._extend_agent(manual, catalog, project, [], "triage-model")
        self.assertEqual(manual["factory_permissions"]["resources"]["elapsed_millis"], 750000)
        project["role_profiles"][setup.TESTER_PREPARE_MODE]["ceiling"]["permissions"]["resources"]["elapsed_millis"] = 1200000
        with self.assertRaisesRegex(ValueError, "elapsed_millis.*1200000.*900000"):
            setup._extend_agent(agent, catalog, project, [], "triage-model")
        self.assertEqual(agent["factory_permissions"]["resources"]["elapsed_millis"], 900000)
        self.assertNotIn("delivery_managed_elapsed_millis", agent)
        agent["delivery_managed_elapsed_millis"] = 900000
        setup._extend_agent(agent, catalog, project, [], "triage-model")
        self.assertEqual(agent["factory_permissions"]["resources"]["elapsed_millis"], 1200000)
        self.assertEqual(agent["delivery_managed_elapsed_millis"], 1200000)
        retired = copy.deepcopy(original["project_permissions"])
        retired["resources"]["elapsed_millis"] = 7200000
        retired["plugins"] = [setup.triage._reference("shell", "retired")]
        catalog["protected_validation"] = [{"profiles": [{"build_configuration": build,
            "project_permissions": retired}]}]
        agent["factory_permissions"]["resources"]["elapsed_millis"] = 1600000
        qualified = setup.current_runtime_catalog(catalog, [original["toolchain"]["plugin"]])
        setup._extend_agent(agent, qualified, qualified["projects"][0], [], "triage-model")
        self.assertEqual(agent["factory_permissions"]["resources"]["elapsed_millis"], 1600000)
        self.assertNotIn("delivery_managed_elapsed_millis", agent)
        agent["factory_permissions"]["resources"]["elapsed_millis"] = 1200000
        qualified["projects"][0]["role_profiles"][setup.TESTER_PREPARE_MODE]["ceiling"][
            "permissions"]["resources"]["elapsed_millis"] = 1400000
        with self.assertRaisesRegex(ValueError, "elapsed_millis.*1400000.*1200000"):
            setup._extend_agent(agent, qualified, qualified["projects"][0], [], "triage-model")
        self.assertEqual(agent["factory_permissions"]["resources"]["elapsed_millis"], 1200000)

    def test_ui_verifier_process_limit_reaches_agent_and_project_access_without_widening_plain_checks(self):
        import factory_delivery_setup as setup
        from factory_triage_setup import _reference
        catalog, project_id, capture, build, toolchain = model_installation_fixture()
        original = catalog["codex"][0]
        original["project_permissions"]["resources"].update(elapsed_millis=300000, process_count=64)
        original["project_permissions"]["max_descendants"] = 63
        worker = copy.deepcopy(original)
        catalog = setup.delivery_models(catalog, project_id, capture, ["tools"],
            code_build={**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"})
        project = catalog["projects"][0]
        selected = project["role_profiles"][setup.TESTER_PREPARE_MODE]["ceiling"]
        author = next(row for row in catalog["codex"] if row["toolchain"] == selected["toolchain"]
            and row["build_configuration"] == selected["build_configuration"])
        for ui in (False, True):
            setup.install_test_commands(catalog, project, worker, [toolchain["plugin"], _reference("shell")],
                capture, None, author=author, ui_environment=ui)
        for row in catalog["protected_validation"][:2]:
            self.assertEqual(row["profiles"][0]["project_permissions"]["resources"]["process_count"], 64)
        for row in catalog["protected_validation"][2:]:
            grants = row["profiles"][0]["project_permissions"]
            self.assertEqual(grants["resources"]["process_count"], 256)
            self.assertEqual(grants["max_descendants"], 255)
            self.assertEqual(grants["secret_profiles"], [])
            self.assertEqual(grants["network_hosts"], [])
        policy = {"factory_permissions": {"plugins": [], "tools": [], **copy.deepcopy(original["project_permissions"])},
            "factory_credential_profiles": {"triage-model": {"path": "/private/login"}},
            "delivery_managed_elapsed_millis": 300000}
        setup._extend_agent(policy, catalog, project, [], "triage-model")
        setup.install_access_ceiling(catalog, project)
        ceiling = next(row["metadata"]["permission_declarations"] for row in reversed(project["references"])
            if row["kind"] == "permission_ceiling")
        for grants in (policy["factory_permissions"], ceiling):
            self.assertEqual(grants["resources"]["process_count"], 256)
            self.assertEqual(grants["max_descendants"], 255)
        conflicting = json.loads(setup.POLICY.read_text())
        conflicting["public_check_resources"]["elapsed_millis"] = 420000
        with self.assertRaisesRegex(ValueError, "ui_verification_timeout_millis"):
            setup.install_test_commands(catalog, project, worker, [toolchain["plugin"], _reference("shell")],
                capture, None, author=author, ui_environment=True, stand_policy=conflicting)

    def test_unrelated_project_command_does_not_change_the_delivery_agent_limit(self):
        import factory_delivery_setup as setup
        catalog, project_id, capture, build, toolchain = model_installation_fixture()
        grants = catalog["codex"][0]["project_permissions"]
        catalog = setup.delivery_models(catalog, project_id, capture, [],
            code_build={**build, "id": "delivery-worker"})
        other = copy.deepcopy(grants)
        other["plugins"] = [toolchain["plugin"]]
        other["outputs"]["max_report_bytes"] = 67108864
        catalog["commands"] = [{"build_configuration": build, "project_permissions": other,
            "identity": setup.triage._reference("other-policy"), "executor": setup.triage._reference("other-tool"),
            "plugin": toolchain["plugin"]}]
        active = setup.current_runtime_catalog(catalog, [toolchain["plugin"]])
        project = active["projects"][0]
        agent = {"factory_permissions": {**copy.deepcopy(grants), "plugins": [], "tools": []},
                 "factory_credential_profiles": {"triage-model": {"path": "/private/login"}}}

        setup._extend_agent(agent, active, project, [toolchain["plugin"]], "triage-model")
        self.assertEqual(agent["factory_permissions"]["outputs"]["max_report_bytes"], 33554432)
        setup.install_access_ceiling(active, project)
        ceiling = project["references"][-1]["metadata"]["permission_declarations"]
        self.assertEqual(ceiling["outputs"]["max_report_bytes"], 67108864)

    def test_author_timeout_upgrade_retains_verifiers_and_installs_the_new_author_binding(self):
        import tempfile
        from unittest import mock
        import factory_delivery_setup as setup
        from factory_triage_setup import _reference
        catalog, project_id, capture, build, toolchain = model_installation_fixture()
        worker = copy.deepcopy(catalog["codex"][0])
        worker["project_permissions"]["resources"]["elapsed_millis"] = 300000
        worker["build_configuration"] = {**build, "id": "verification-worker"}
        code_build = {**build, "id": "code-worker"}
        policy = json.loads(setup.POLICY.read_text())
        policy["test_author_budget"]["max_elapsed_millis"] = 300000
        with tempfile.TemporaryDirectory() as directory:
            previous_policy = Path(directory) / "policy.json"
            previous_policy.write_text(json.dumps(policy))
            with mock.patch.object(setup, "POLICY", previous_policy):
                catalog = setup.delivery_models(catalog, project_id, capture, ["tools"],
                    code_build=code_build, scoped_build=worker["build_configuration"],
                    author_build={**build, "id": "five-minute-author"})
        def author():
            selected = catalog["projects"][0]["role_profiles"][setup.TESTER_PREPARE_MODE]["ceiling"]
            return next(row for row in catalog["codex"] if row["toolchain"] == selected["toolchain"]
                and row["build_configuration"] == selected["build_configuration"])
        plugins = [toolchain["plugin"], _reference("shell")]
        for ui in (False, True):
            setup.install_test_commands(catalog, catalog["projects"][0], worker, plugins, capture, None,
                author=author(), ui_environment=ui)
        retained = copy.deepcopy(catalog["protected_validation"])
        logical = {row["identity"] for row in catalog["execution_contracts"]}
        catalog = setup.delivery_models(catalog, project_id, capture, ["tools"], code_build=code_build,
            scoped_build=worker["build_configuration"], author_build={**build, "id": "fifteen-minute-author"})
        selected_author = author()
        self.assertNotEqual(selected_author["toolchain"]["model"], retained[0]["inputs"]["author_profile"])
        for ui in (False, True):
            setup.install_test_commands(catalog, catalog["projects"][0], worker, plugins, capture, None,
                author=selected_author, ui_environment=ui)
        self.assertEqual(catalog["protected_validation"][:4], retained)
        current = catalog["protected_validation"][4:]
        self.assertEqual(len(current), 4)
        self.assertTrue(all(row["inputs"]["author_profile"] == selected_author["toolchain"]["model"] for row in current))
        self.assertEqual({row["identity"] for row in catalog["execution_contracts"]}, logical)
        before = copy.deepcopy(catalog)
        for ui in (False, True):
            setup.install_test_commands(catalog, catalog["projects"][0], worker, plugins, capture, None,
                author=selected_author, ui_environment=ui)
        self.assertEqual(catalog, before, "retrying an interrupted installation must be idempotent")

    def test_test_author_has_fifteen_minutes_without_widening_other_stage_budgets(self):
        import factory_delivery_setup as setup
        catalog, project_id, capture, build, _ = model_installation_fixture()
        author_build = {**build, "id": "c0d4c92f-57dc-4be4-aa5d-22b2d3866278"}
        installed = setup.delivery_models(catalog, project_id, capture, ["tools"],
            code_build={**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"}, author_build=author_build)
        profiles = installed["projects"][0]["role_profiles"]
        author = profiles[setup.TESTER_PREPARE_MODE]["ceiling"]
        self.assertEqual(author["budget"]["max_elapsed_millis"], 900000)
        self.assertGreaterEqual(author["permissions"]["resources"]["elapsed_millis"], 900000)
        self.assertEqual(author["build_configuration"], author_build)
        for alias in ("delivery-reviewer", "delivery-devops", setup.TESTER_ANALYZE_MODE):
            self.assertEqual(profiles[alias]["ceiling"]["budget"]["max_elapsed_millis"], 300000, alias)
        grants = {**copy.deepcopy(catalog["codex"][0]["project_permissions"]), "plugins": [], "tools": []}
        agent_policy = {"factory_permissions": grants,
            "factory_credential_profiles": {"triage-model": {"path": "/private/login"}}}
        setup._extend_agent(agent_policy, installed, installed["projects"][0], [], "triage-model")
        self.assertGreaterEqual(agent_policy["factory_permissions"]["resources"]["elapsed_millis"], 900000)

    def setUp(self):
        from unittest import mock
        from factory_triage_setup import _reference
        # The packaged process is covered end-to-end by factory_observation_schemas.rs.
        resolver = mock.patch("factory_delivery_setup.resolve_observation_schemas",
            side_effect=lambda contracts: [_reference("factory.command-observation", digest=("b" if
                contract.get("requires_protected_tests") else "c") * 64) for contract in contracts])
        resolver.start()
        self.addCleanup(resolver.stop)
        self.archive_validator = mock_archive_records(self)
        selections = mock.patch("factory_execution_contracts.packaged_server_json", side_effect=fixture_packaged_server)
        selections.start()
        self.addCleanup(selections.stop)

    def test_installed_compiler_instructions_fit_the_native_factory_text_contract(self):
        import unicodedata
        import factory_delivery_setup as setup
        catalog, project, capture, build, _ = model_installation_fixture()
        installed = setup.delivery_models(catalog, project, capture, ["ui"],
            code_build={**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"})
        # CodexProfile.instructions is FactoryText, whose public wire contract
        # admits at most 4096 UTF-8 bytes (not the larger role-artifact limit).
        for compiler in installed["codex"]:
            with self.subTest(model=compiler["toolchain"]["model"]["identity"],
                              version=compiler["toolchain"]["model"]["version"]):
                self.assertLessEqual(len(compiler.get("instructions", "").encode("utf-8")), 4096)
                instructions = compiler.get("instructions", "")
                self.assertEqual(instructions, instructions.strip())
                self.assertFalse(any(unicodedata.category(character) == "Cc" for character in instructions),
                                 "FactoryText rejects control characters, including multiline code fences")

    def test_installed_profiles_check_task_behavior_and_preserved_contracts(self):
        import factory_delivery_setup as setup
        catalog, project_id, capture, build, _ = model_installation_fixture()
        installed = setup.delivery_models(catalog, project_id, capture, ["ui", "tools"],
            code_build={**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"})
        profiles = installed["projects"][0]["role_profiles"]
        for alias, requirements in (
            ("delivery-coder", ("before editing", "reproduce the reported failure", "expected to pass on both revisions")),
            ("delivery-reviewer", ("public boundary", "existing callers", "missing regression coverage")),
            (setup.TESTER_PREPARE_MODE, ("accepted behavior", "public boundaries", "preserve existing behavior")),
        ):
            with self.subTest(role=alias):
                ceiling = profiles[alias]["ceiling"]
                compiler, = (row for row in installed["codex"] if row["toolchain"] == ceiling["toolchain"]
                    and row["build_configuration"] == ceiling["build_configuration"])
                instructions = compiler["instructions"].lower()
                for requirement in requirements:
                    self.assertIn(requirement, instructions)
                self.assertNotIn("tools.tests.test_factory_model_session", instructions)

    def test_installed_tester_instructions_preserve_fractional_comparisons(self):
        import factory_delivery_setup as setup
        catalog, project_id, capture, build, _ = model_installation_fixture()
        installed = setup.delivery_models(catalog, project_id, capture, ["tools"],
            code_build={**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"})
        selected = installed["projects"][0]["role_profiles"][setup.TESTER_PREPARE_MODE]["ceiling"]
        author = next(row for row in installed["codex"] if row.get("protected_tests")
                      and row["toolchain"] == selected["toolchain"]
                      and row["build_configuration"] == selected["build_configuration"])
        instructions = author["instructions"]
        self.assertNotIn("round measurements", instructions)
        self.assertIn("fractional", instructions)
        self.assertIn("Boolean 1/0", instructions)
        self.assertIn("preserves the original comparison", instructions)
        self.assertIn("Playwright child process", instructions)
        self.assertIn("project's dependency manifests", instructions)
        self.assertIn("OCTACITY_TEST_PHASE=preflight", instructions)
        self.assertIn("octacity:preflight:ready", instructions)
        self.assertIn("fresh temporary workspace", instructions)
        self.assertIn("createRequire", instructions)
        self.assertNotIn("cwd to the supplied source directory + '/ui'", instructions)
        self.assertIn("Test discovery and fixture-loading errors are environment failures", instructions)

    @unittest.skipUnless(shutil.which("node"), "requires Node")
    def test_real_framework_contract_does_not_execute_without_a_posix_shell(self):
        import types
        from unittest import mock

        module = sys.modules[__name__]
        case = type(self)("test_installed_assertion_adapter_preserves_real_framework_failures")
        result = unittest.TestResult()
        with mock.patch.object(module, "os", types.SimpleNamespace(name="nt")), \
                mock.patch.object(module, "model_installation_fixture",
                    side_effect=AssertionError("a non-POSIX host must not prepare the shell fixture")):
            case.run(result)
        self.assertEqual(len(result.skipped), 1)
        self.assertEqual(result.errors, [])
        self.assertEqual(result.failures, [])

    @unittest.skipUnless(shutil.which("node"), "requires the installed project test framework")
    def test_installed_assertion_adapter_preserves_real_framework_failures(self):
        if os.name != "posix":
            self.skipTest("the real verification contract executes /bin/sh scripts")
        import hashlib
        import shlex
        import subprocess
        import tempfile
        import factory_delivery_setup as setup

        catalog, project, capture, build, _ = model_installation_fixture()
        installed = setup.delivery_models(catalog, project, capture, ["ui"],
            code_build={**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"})
        selected = installed["projects"][0]["role_profiles"][setup.TESTER_PREPARE_MODE]["ceiling"]
        author = next(row for row in installed["codex"] if row.get("protected_tests")
                      and row["toolchain"] == selected["toolchain"]
                      and row["build_configuration"] == selected["build_configuration"])
        adapter = author["instructions"].partition("Reference JS: `")[2].partition("`")[0]
        self.assertTrue(adapter, "the installed author needs an executable result-adapter reference")
        repository = Path(__file__).resolve().parents[2]
        framework = repository / "ui/node_modules/@playwright/test"
        self.assertTrue(framework.exists(), "install the project's locked UI test dependencies")
        feedback = {"acceptance_line": 2, "comparison": "equal", "expected": 1, "actual": 0}
        node = shlex.quote(shutil.which("node"))
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, protected = root / "source", root / "protected"
            source.mkdir()
            (protected / "tests").mkdir(parents=True)
            (root / "node_modules").symlink_to(repository / "ui/node_modules", target_is_directory=True)
            (root / "reporter.cjs").write_text("const fs = require('node:fs');\n" + adapter + r'''
module.exports = class {
  failed = []; infrastructure = false; count = 0;
  onError() { this.infrastructure = true; }
  onTestEnd(test, result) {
    this.count++;
    if (result.status === 'passed') return;
    if (!result.errors.length) this.infrastructure = true;
    for (const error of result.errors) {
      const line = acceptanceLine(error);
      if (line === null) this.infrastructure = true;
      else this.failed.push(line);
    }
  }
  onEnd() {
    fs.writeFileSync(__dirname + '/result.json', JSON.stringify(this));
  }
};
''')
            (root / "config.cjs").write_text("module.exports=" + json.dumps({
                "testDir": str(root), "testMatch": "check.spec.cjs", "workers": 1,
                "reporter": [[str(root / "reporter.cjs")]], "outputDir": str(root / "results")}) + ";")
            # Use the installed framework's real error serialization. A loading
            # preflight alone never exercises this path.
            script = f'''{node} '{framework / "cli.js"}' test --config '{root / "config.cjs"}' \
  $([ "$OCTACITY_TEST_PHASE" = preflight ] && printf %s --list) >/dev/null 2>&1
status=$?
if [ "$OCTACITY_TEST_PHASE" = preflight ]; then
  [ "$status" = 0 ] || exit 2
  echo octacity:preflight:ready
  exit 0
fi
{node} - '{root / "result.json"}' "$status" <<'JS'
const r = require(process.argv[2]);
if (r.infrastructure || r.count === 0) process.exit(2);
if (r.failed.length) {{
  for (const line of r.failed) console.log('octacity:assertion:'+JSON.stringify({{
    acceptance_line:line, comparison:'equal', expected:1, actual:0}}));
  console.log('octacity:assertion:failed'); process.exit(1);
}}
process.exit(Number(process.argv[3]) === 0 ? 0 : 2);
JS
'''.encode()
            (protected / "tests/checks.sh").write_bytes(script)
            (protected / "test-inventory.json").write_text(json.dumps({"files": [{"path": "checks.sh",
                "class": "acceptance", "artifact": {"encoded_size": len(script),
                "content_digest": hashlib.sha256(script).hexdigest()}}]}))
            (protected / "command-input.json").write_text(json.dumps({"node": {"input_digest": "a" * 64},
                "input": {"subject": {}}, "profile": {"model_or_tool": {"identity": "baseline"}}}))
            (protected / "validation-input.json").write_text(json.dumps({"classes": ["acceptance"],
                "candidate": {"candidate_revision": "revision", "changeset_digest": "b" * 64}, "tests": {}}))
            cases = {
                "assertion": "throw new Error('acceptance:2')",
                "passed": "",
                "infrastructure": "throw new Error('private-fixture-source secret-canary')",
                "mixed": "throw new AggregateError([], 'private-fixture-source secret-canary')",
            }
            for case, body in cases.items():
                test_source = "const {test} = require('@playwright/test');\n" + f"test('check', () => {{{body}}});\n"
                if case == "mixed":
                    test_source += "test('assertion', () => {throw new Error('acceptance:2')});\n"
                (root / "check.spec.cjs").write_text(test_source)
                for mode in ("baseline", "candidate"):
                    with self.subTest(case=case, mode=mode):
                        output = root / f"{case}-{mode}"
                        output.mkdir()
                        policy = {"entrypoints": ["checks.sh"], "preflight_required": True,
                            "explicit_assertion_failure": True, "require_assertion_feedback": True,
                            "criterion": {}, "environment": {}}
                        result = subprocess.run(["node", str(repository / "deployment/local-stand/delivery-test-command.mjs"),
                            mode, json.dumps(policy), str(protected), str(source), str(output)],
                            capture_output=True, text=True, timeout=30)
                        self.assertEqual(result.returncode, 0, result.stderr)
                        report = json.loads((output / ("baseline.json" if mode == "baseline" else "validation.json")).read_text())
                        failed, passed = case == "assertion", case == "passed"
                        if mode == "baseline":
                            self.assertEqual((report["status"], report["finding"]),
                                ("completed", "matched") if failed else ("completed", "not_matched") if passed
                                else ("environment_unavailable", "indeterminate"))
                        else:
                            expected = {"class": "acceptance", "outcome": "failed" if failed else "passed" if passed else "indeterminate"}
                            if failed: expected["assertions"] = [feedback]
                            if not failed and not passed: expected["preparation_failure"] = "check_execution_failed"
                            self.assertEqual(report["classes"], [expected])
                        retained = result.stdout + result.stderr + "".join(p.read_text() for p in output.iterdir())
                        self.assertNotIn("private-fixture-source", retained)
                        self.assertNotIn("secret-canary", retained)

    @unittest.skipUnless(os.name == "posix", "private profile catalogs require POSIX")
    def test_standard_startup_upgrades_stale_role_instructions_with_current_budgets(self):
        import tempfile
        from unittest import mock
        import factory_delivery_setup as setup
        from factory_triage_setup import _reference
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "agent-validation").mkdir()
            (root / "agent-validation/worker.json").write_text("{}")
            native = root / "native"; native.mkdir()
            plugin = _reference("codex", "v1", "a" * 64)
            (native / "job-spec-policy.json").write_text(json.dumps({"octa": {
                "version": "v1", "plugin_digests": {"codex": "a" * 64}}}))
            budget = json.loads(setup.POLICY.read_text())["stage_budget"]
            instructions = {"delivery-coder": setup.CODER_INSTRUCTIONS,
                            "delivery-reviewer": setup.REVIEWER_INSTRUCTIONS,
                            setup.TEST_AUTHOR_RUNTIME: setup.TEST_AUTHOR_INSTRUCTIONS,
                            setup.TEST_VERIFIER_RUNTIME: setup.TEST_VERIFIER_INSTRUCTIONS}
            runtimes, compilers = {}, []
            for alias in ("delivery-coder", "delivery-reviewer", "delivery-devops", setup.TEST_AUTHOR_RUNTIME,
                          setup.TEST_VERIFIER_RUNTIME, setup.TESTER_PREPARE_MODE, setup.TESTER_ANALYZE_MODE):
                toolchain = {"plugin": plugin, "model": _reference(alias), "executable": _reference("codex-cli")}
                build = {"project_id": "project", "id": alias, "version": 1}
                runtimes[alias] = {"ceiling": {"budget": budget, "toolchain": toolchain,
                                               "build_configuration": build}}
                if alias in ("delivery-coder", setup.TEST_AUTHOR_RUNTIME, setup.TESTER_PREPARE_MODE):
                    runtimes[alias]["ceiling"]["budget"] = {**budget, "max_elapsed_millis": 900000}
                if alias == "delivery-coder":
                    runtimes[alias]["ceiling"]["budget"].update(max_elapsed_millis=3600000, max_tokens=12000000)
                if alias == "delivery-reviewer":
                    runtimes[alias]["ceiling"]["budget"] = {**budget, "max_tokens": 3000000}
                if alias in (setup.TEST_AUTHOR_RUNTIME, setup.TESTER_PREPARE_MODE):
                    runtimes[alias]["ceiling"]["budget"]["max_tokens"] = 3000000
                if alias in ("delivery-coder", "delivery-reviewer", setup.TEST_AUTHOR_RUNTIME, setup.TESTER_PREPARE_MODE):
                    runtimes[alias]["ceiling"]["permissions"] = {"resources": {
                        "memory_bytes": 4294967296, "disk_bytes": 4294967296, "process_count": 256,
                        "elapsed_millis": runtimes[alias]["ceiling"]["budget"]["max_elapsed_millis"]},
                        "max_descendants": 255}
                compilers.append({"toolchain": toolchain, "build_configuration": build,
                                  "instructions": instructions.get(alias),
                                  "project_permissions": {"resources": {"cpu_millis": 2000}}})
            compilers[3]["protected_tests"] = {"files": []}
            compilers[4]["execution_mode"] = "scoped_validation"
            capture = _reference("git")
            compilers[0]["capture"] = {"tool": capture, "instruction": {
                "patch_max_bytes": 4194304, "commit_style": setup.CODER_COMMIT_STYLE, "policy": {"allow_empty": True}}}
            runtimes["delivery-coder"]["ceiling"]["permissions"]["outputs"] = {
                "kinds": ["change-set.patch"], "max_artifact_count": 4096,
                "max_artifact_bytes": 33554432, "max_report_count": 4096, "max_report_bytes": 33554432}
            for runtime in runtimes.values():
                permissions = runtime["ceiling"].setdefault("permissions", {})
                permissions.setdefault("outputs", {"kinds": []})
                permissions.setdefault("secret_profiles", [])
                permissions.setdefault("mounts", [])
            runtimes["delivery-coder"]["ceiling"]["permissions"].update(
                secret_profiles=["delivery-model"], mounts=[{"root": "/workspace/source", "mode": "read_write"}])
            devops = runtimes["delivery-devops"]
            devops["parameters"] = {"reference": _reference("devops-model-parameters"), "shape": {"type": "object"}}
            devops_outputs = {"kinds": [], "max_artifact_count": 4096, "max_report_count": 4096,
                              "max_artifact_bytes": 33554432, "max_report_bytes": 33554432}
            devops["ceiling"]["permissions"]["outputs"] = devops_outputs
            devops_compiler = next(row for row in compilers if row["build_configuration"]["id"] == "delivery-devops")
            devops_compiler["project_permissions"]["outputs"] = devops_outputs
            runtimes["triage-runtime"] = {"ceiling": {
                "build_configuration": {"project_id": "project", "id": "seed", "version": 1},
                "toolchain": compilers[0]["toolchain"],
                "permissions": {"outputs": {"kinds": [], "max_artifact_count": 4, "max_artifact_bytes": 33554432,
                    "max_report_count": 4, "max_report_bytes": 33554432}}}}
            seed = runtimes["triage-runtime"]["ceiling"]
            compilers.append({"toolchain": seed["toolchain"], "build_configuration": seed["build_configuration"],
                "credential_purpose": "evaluator", "credentials": {"evaluator": "triage-model"}})
            agent_policy = {"factory_permissions": {
                "secret_profiles": ["delivery-model"], "tools": [],
                "mounts": [{"root": "/workspace/source", "mode": "read_write"}],
                "plugins": [{"identity": "codex", "version": "v1", "sha256": "a" * 64}],
                "max_descendants": 255,
                "resources": {"memory_bytes": 4294967296, "disk_bytes": 4294967296, "process_count": 256, "elapsed_millis": 3600000},
                "outputs": copy.deepcopy(runtimes["delivery-coder"]["ceiling"]["permissions"]["outputs"])},
                "factory_credential_profiles": {
                    "triage-model": {"path": "/private/login"}, "delivery-model": {"path": "/private/login"}}}
            catalog = {"projects": [{"project_id": "project", "role_profiles": runtimes, "references": [
                {"kind": "node_capability", "alias": "git", "reference": capture}]}], "codex": compilers}
            setup.execution_contracts.declare_model(catalog, "delivery-devops", devops_compiler, devops,
                                                   _reference("factory.codex.result.v1"))
            setup.install_access_ceiling(catalog, catalog["projects"][0])
            agent_policy.update(delivery_managed_disk_bytes=4294967296, delivery_managed_elapsed_millis=3600000)
            path = root / "catalog.json"
            path.write_text(json.dumps(catalog)); path.chmod(0o600)
            author_timeout_seconds = 900
            author_memory_bytes = 4294967296
            author_disk_bytes = 4294967296
            coder_disk_bytes = 4294967296
            coder_memory_bytes = 4294967296
            coder_timeout_seconds = 3600
            coder_artifact_count = 4096
            devops_capacity = {"artifact_count": 4096, "artifact_bytes": 33554432,
                               "report_count": 4096, "report_bytes": 33554432}
            class Client:
                def get(self, path):
                    if "/delivery-coder/" in path:
                        return {"definition": {"runtime": {"immutable_image": "qualified-guest",
                            "memory_bytes": coder_memory_bytes, "writable_disk_bytes": coder_disk_bytes,
                            "timeout_seconds": coder_timeout_seconds},
                            "artifacts": {"artifact_count": coder_artifact_count, "artifact_bytes": 33554432,
                                "report_count": 4096, "report_bytes": 33554432}}}
                    if "/delivery-reviewer/" in path:
                        return {"definition": {"runtime": {"immutable_image": "qualified-guest",
                            "memory_bytes": 4294967296, "writable_disk_bytes": 4294967296, "timeout_seconds": 300}}}
                    if "/delivery-devops/" in path:
                        return {"definition": {"runtime": {"immutable_image": "qualified-guest"},
                            "source": {"kind": "source_free_v1"}, "artifacts": devops_capacity}}
                    return {"definition": {"runtime": {"immutable_image": "qualified-guest", "cpu_millis": 2000,
                        "timeout_seconds": author_timeout_seconds, "memory_bytes": author_memory_bytes,
                        "writable_disk_bytes": author_disk_bytes}}}
            def stage():
                return setup.stage(root, root, {"factory_profiles": path, "factory_agent_profile": root / "agent.toml"},
                                   "project", "repository", None, native, Client(), [], [])
            def qualified_verifiers(catalog, *_args, **_kwargs):
                return not catalog.get("protected_validation")
            with mock.patch.object(setup.triage, "prepare_guest_image", return_value="qualified-guest"), \
                    mock.patch.object(setup, "_standard_verifiers_current", side_effect=qualified_verifiers), \
                    mock.patch("factory_delivery_worker.prepare", return_value="verification-pool") as prepare, \
                    mock.patch("configure_local_stand_agent.read_factory_agent_profile", return_value=agent_policy), \
                    mock.patch.object(setup, "install_controller", side_effect=RuntimeError("instruction upgrade selected")):
                self.assertEqual(stage(), {}, "an unchanged installation must remain a no-op")
                for field, stale in (("artifact_count", 4), ("report_count", 4),
                                     ("artifact_bytes", 1024), ("report_bytes", 1024)):
                    with self.subTest(stale_devops_output=field), mock.patch.dict(devops_capacity, {field: stale}):
                        with self.assertRaisesRegex(RuntimeError, "instruction upgrade selected"):
                            stage()
                obsolete = copy.deepcopy(catalog)
                obsolete["protected_validation"] = [{"profiles": [{
                    "project_permissions": {"plugins": [plugin], "resources": {"elapsed_millis": 7200000}},
                    "observation_contract": {"requires_protected_tests": True},
                    "outputs": [{"output_kind": "report", "schema": _reference(
                        "factory.command-observation", digest="0" * 64)}],
                }]}]
                path.write_text(json.dumps(obsolete))
                repaired = stage()
                self.assertEqual(set(repaired), {"factory_profiles"})
                self.assertEqual(json.loads(repaired["factory_profiles"].read_text())["protected_validation"], [])
                repaired["factory_profiles"].unlink()
                stale_capture = copy.deepcopy(catalog)
                stale_capture["codex"][0]["capture"]["instruction"]["policy"]["allow_empty"] = False
                path.write_text(json.dumps(stale_capture))
                with self.assertRaisesRegex(RuntimeError, "instruction upgrade selected"):
                    stage()
                path.write_text(json.dumps(catalog))
                self.assertEqual(prepare.call_args.kwargs["output_permissions"]["max_artifact_count"], 4096,
                    "unchanged workers must still reconcile the ordinary Project ceiling")
                import tomllib
                for field, expected in (("max_artifact_count", 4096), ("max_report_count", 4096)):
                    with self.subTest(stale_local_output=field):
                        agent_policy["factory_permissions"]["outputs"][field] = 1
                        repaired = stage()
                        self.assertEqual(set(repaired), {"factory_agent_profile"},
                            "an unchanged catalog must still repair the installed Agent's output limits")
                        updated = tomllib.loads(repaired["factory_agent_profile"].read_text())
                        self.assertEqual(updated["factory_permissions"]["outputs"][field], expected)
                        agent_policy.clear()
                        agent_policy.update(updated)
                        self.assertEqual(stage(), {}, "the repaired Agent must not cause another installation update")
                        repaired["factory_agent_profile"].unlink()
                agent_policy["factory_permissions"]["outputs"]["max_artifact_count"] = 8192
                self.assertEqual(stage(), {}, "a larger local output ceiling must remain unchanged")
                for field in ("max_artifact_bytes", "max_report_bytes"):
                    with self.subTest(manual_byte_limit=field):
                        agent_policy["factory_permissions"]["outputs"][field] = 1
                        before = copy.deepcopy(agent_policy)
                        with self.assertRaisesRegex(ValueError, field + r".*33554432.*1"):
                            stage()
                        self.assertEqual(agent_policy, before, "startup must not overwrite a manual byte ceiling")
                        agent_policy["factory_permissions"]["outputs"][field] = 33554432
                retained = copy.deepcopy(catalog)
                retained["projects"][0]["role_profiles"]["delivery-devops"]["ceiling"]["permissions"]["outputs"] = {
                    "kinds": ["result"], "max_artifact_count": 4, "max_artifact_bytes": 1024,
                    "max_report_count": 0, "max_report_bytes": 0}
                path.write_text(json.dumps(retained))
                with self.assertRaisesRegex(RuntimeError, "instruction upgrade selected"):
                    stage()
                path.write_text(json.dumps(catalog))
                for stale_tokens in (1000000, 3000000):
                    with self.subTest(stale_tokens=stale_tokens):
                        retained = copy.deepcopy(catalog)
                        retained["projects"][0]["role_profiles"]["delivery-coder"]["ceiling"]["budget"]["max_tokens"] = stale_tokens
                        path.write_text(json.dumps(retained))
                        with self.assertRaisesRegex(RuntimeError, "instruction upgrade selected"):
                            stage()
                retained = copy.deepcopy(catalog)
                retained["projects"][0]["role_profiles"][setup.TESTER_PREPARE_MODE]["ceiling"]["budget"]["max_tokens"] = 1000000
                path.write_text(json.dumps(retained))
                with self.assertRaisesRegex(RuntimeError, "instruction upgrade selected"):
                    stage()
                path.write_text(json.dumps(catalog))
                author_timeout_seconds = 300
                with self.assertRaisesRegex(RuntimeError, "instruction upgrade selected"):
                    stage()
                author_timeout_seconds = 900
                author_memory_bytes = 1073741824
                with self.assertRaisesRegex(RuntimeError, "instruction upgrade selected"):
                    stage()
                author_memory_bytes = 4294967296
                author_disk_bytes = 1073741824
                with self.assertRaisesRegex(RuntimeError, "instruction upgrade selected"):
                    stage()
                author_disk_bytes = 4294967296
                coder_disk_bytes = 1073741824
                with self.assertRaisesRegex(RuntimeError, "instruction upgrade selected"):
                    stage()
                coder_disk_bytes = 4294967296
                for resource, value in (("memory_bytes", 1073741824), ("disk_bytes", 1073741824), ("process_count", 64), ("elapsed_millis", 300000)):
                    with self.subTest(stale_coder_resource=resource):
                        retained = copy.deepcopy(catalog)
                        retained["projects"][0]["role_profiles"]["delivery-coder"]["ceiling"]["permissions"]["resources"][resource] = value
                        path.write_text(json.dumps(retained))
                        with self.assertRaisesRegex(RuntimeError, "instruction upgrade selected"):
                            stage()
                path.write_text(json.dumps(catalog))
                coder_memory_bytes = 1073741824
                with self.assertRaisesRegex(RuntimeError, "instruction upgrade selected"):
                    stage()
                coder_memory_bytes = 4294967296
                for coder_timeout_seconds in (300, 900):
                    with self.subTest(stale_coder_timeout=coder_timeout_seconds):
                        with self.assertRaisesRegex(RuntimeError, "instruction upgrade selected"):
                            stage()
                coder_timeout_seconds = 3600
                coder_artifact_count = 4
                with self.assertRaisesRegex(RuntimeError, "instruction upgrade selected"):
                    stage()
                coder_artifact_count = 4096
                self.assertEqual(stage(), {}, "a matching output capacity must not force another upgrade")
                for index in (0, 1, 3):
                    for stale in (None, "earlier retained instructions"):
                        with self.subTest(role=compilers[index]["build_configuration"]["id"], stale=stale):
                            retained = copy.deepcopy(catalog)
                            retained["codex"][index]["instructions"] = stale
                            path.write_text(json.dumps(retained))
                            with self.assertRaisesRegex(RuntimeError, "instruction upgrade selected"):
                                stage()

    @unittest.skipUnless(os.name == "posix", "private profile catalogs require POSIX")
    def test_standard_startup_does_not_reuse_an_author_without_the_required_guest_sandbox(self):
        import tempfile
        import uuid
        from unittest import mock
        import factory_delivery_setup as setup
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "agent-validation").mkdir()
            (root / "agent-validation/worker.json").write_text("{}")
            catalog = root / "catalog.json"
            model = {"identity": "model", "version": "v1"}
            catalog.write_text(json.dumps({"projects": [{"project_id": "project", "role_profiles": {
                alias: {"ceiling": {"toolchain": {"model": model}}} for alias in (
                    "delivery-coder", "delivery-reviewer", "delivery-devops",
                    setup.TEST_AUTHOR_RUNTIME, setup.TEST_VERIFIER_RUNTIME)}, "references": [
                {"kind": "permission_ceiling", "alias": "delivery-ceiling-existing"}]}],
                "codex": [{"protected_tests": {"files": []}, "toolchain": {"model": model},
                           "build_configuration": {"project_id": "project", "id": "old", "version": 1}}]}))
            catalog.chmod(0o600)
            native = root / "native"; native.mkdir()
            (native / "job-spec-policy.json").write_text(json.dumps({"octa":{
                "version":"v1", "plugin_digests":{"codex":"a"*64}}}))
            class Client:
                def get(self, path):
                    return {"definition": {"runtime": {"immutable_image": "old-guest"}}}
            with mock.patch.object(setup.triage, "prepare_guest_image", return_value="qualified-guest"), \
                 mock.patch.object(setup, "_standard_verifiers_current", return_value=True), \
                 mock.patch("configure_local_stand_agent.read_factory_agent_profile", return_value={}), \
                 mock.patch.object(setup, "install_controller", side_effect=RuntimeError("upgrade selected")):
                with self.assertRaisesRegex(RuntimeError, "upgrade selected"):
                    setup.stage(root, root, {"factory_profiles": catalog, "factory_agent_profile": root / "agent.toml"},
                                "project", "repository", uuid.uuid4(), root / "native", Client(), [], [])

    @unittest.skipUnless(os.name == "posix", "private profile catalogs require POSIX")
    def test_standard_startup_repairs_a_missing_trusted_capture_choice(self):
        import tempfile
        import uuid
        from unittest import mock
        import factory_delivery_setup as setup
        from factory_triage_setup import _reference
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "agent-validation").mkdir()
            (root / "agent-validation/worker.json").write_text("{}")
            native = root / "native"; native.mkdir()
            plugin = _reference("codex", "v1", "a" * 64)
            (native / "job-spec-policy.json").write_text(json.dumps({"octa": {
                "version": "v1", "plugin_digests": {"codex": "a" * 64}}}))
            capture = _reference("git")
            catalog = root / "catalog.json"
            catalog.write_text(json.dumps({"projects": [{"project_id": "project", "role_profiles": {
                alias: {} for alias in ("delivery-coder", "delivery-reviewer", "delivery-devops",
                    setup.TEST_AUTHOR_RUNTIME, setup.TEST_VERIFIER_RUNTIME)}, "references": [
                {"kind": "permission_ceiling", "alias": "delivery-ceiling-existing"}]}], "codex": [{
                "protected_tests": {"files": []}, "capture": {"tool": capture}, "toolchain": {"plugin": plugin, "model": _reference("model")},
                "build_configuration": {"project_id": "project", "id": "build", "version": 1}}]}))
            catalog.chmod(0o600)
            class Client:
                def get(self, path):
                    return {"definition": {"runtime": {"immutable_image": "qualified-guest", "cpu_millis": 2000}}}
            with mock.patch.object(setup.triage, "prepare_guest_image", return_value="qualified-guest"), \
                 mock.patch.object(setup, "_standard_verifiers_current", return_value=True), \
                 mock.patch("configure_local_stand_agent.read_factory_agent_profile", return_value={}), \
                 mock.patch.object(setup, "install_controller", side_effect=RuntimeError("repair selected")):
                with self.assertRaisesRegex(RuntimeError, "repair selected"):
                    setup.stage(root, root, {"factory_profiles": catalog, "factory_agent_profile": root / "agent.toml"},
                                "project", "repository", uuid.uuid4(), native, Client(), [], [])
                retained = json.loads(catalog.read_text())
                retained["projects"][0]["references"].append({
                    "kind": "node_capability", "reference": capture})
                retained["codex"].append({"execution_mode": "scoped_validation",
                    "toolchain": {"plugin": plugin}, "build_configuration": {"project_id": "project"},
                    "project_permissions": {
                        "resources": {"cpu_millis": 1000}}})
                retained["codex"].append({"execution_mode": "scoped_validation",
                    "toolchain": {"plugin": plugin}, "build_configuration": {"project_id": "another-project"},
                    "project_permissions": {"resources": {"cpu_millis": 2000}}})
                catalog.write_text(json.dumps(retained))
                with self.assertRaisesRegex(RuntimeError, "repair selected"):
                    setup.stage(root, root, {"factory_profiles": catalog, "factory_agent_profile": root / "agent.toml"},
                                "project", "repository", uuid.uuid4(), native, Client(), [], [])
                retained["codex"][-2]["build_configuration"].update(id="scoped", version=1)
                retained["codex"][-2]["project_permissions"]["resources"]["cpu_millis"] = 2000
                catalog.write_text(json.dumps(retained))
                with self.assertRaisesRegex(RuntimeError, "repair selected"):
                    setup.stage(root, root, {"factory_profiles": catalog, "factory_agent_profile": root / "agent.toml"},
                                "project", "repository", uuid.uuid4(), native, Client(), [], [])

    @unittest.skipUnless(os.name == "posix", "private profile catalogs require POSIX")
    def test_role_installation_ignores_history_only_capabilities_after_upgrade(self):
        import tempfile
        import uuid
        from urllib.parse import parse_qs, urlsplit
        from bootstrap_local_stand import HttpStatusError
        from factory_delivery_setup import publish_roles

        current = "delivery-coder-aaaaaaaaaaaa"
        historical = {"delivery-coder", "delivery-coder-bbbbbbbbbbbb"}
        reads, profiles, writes = [], {}, []
        ceiling = {"execution_binding": "step", "execution": {}, "model": {}, "toolchain": {}, "permissions": {}}
        class Client:
            def get(self, path):
                reads.append(path)
                url = urlsplit(path)
                if url.path.endswith("/factory-profile-capabilities"):
                    if parse_qs(url.query).get("after") == ["page-two"]:
                        return {"items": [{"alias": current}], "next_cursor": None}
                    return {"items": [{"alias": "unrelated-runtime"}], "next_cursor": "page-two"}
                if "/factory-role-profiles/" in path:
                    identity = path.rsplit("/", 1)[1]
                    if identity in profiles:
                        return profiles[identity]
                    raise HttpStatusError("profile", 404)
                alias = path.rsplit("/", 1)[1]
                if alias in historical:
                    raise HttpStatusError("management query", 422)
                if alias == current:
                    return {"definition": ceiling}
                raise AssertionError(path)
            def post(self, path, key, body):
                writes.append((path, copy.deepcopy(body)))
                if path.endswith("/validate"):
                    return {"incompatibility": None, "profile": {"definition": body["definition"]}}
                if body.get("role"):
                    return {"role": {"reference": {"id": body["role"]["id"], "version": 1}}}
                for row in body.get("profiles", []):
                    profiles[row["id"]] = copy.deepcopy(row)
                return {"profiles": body.get("profiles", [])}

        with tempfile.TemporaryDirectory() as directory:
            catalog = Path(directory) / "catalog.json"
            document = {"projects": [{"project_id": "project", "role_profiles": {
                alias: {} for alias in [*sorted(historical), current]}}]}
            catalog.write_text(json.dumps(document)); catalog.chmod(0o600)
            namespace = uuid.uuid4()
            old_id = str(uuid.uuid5(namespace, "stand-delivery-v1-coder-profile"))
            profiles[old_id] = {"id": old_id, "definition": {"name": "Operator's retained Coder"}}
            retained = copy.deepcopy(profiles[old_id])
            client = Client()
            publish_roles(client, "project", namespace, catalog)
            self.assertEqual(len(profiles), 2)
            self.assertEqual(profiles[old_id], retained)
            self.assertTrue(any(path.endswith("/factory-runtimes/" + current) for path, _ in writes))
            self.assertFalse(any(path.rsplit("/", 1)[1] in historical for path in reads))
            self.assertEqual(json.loads(catalog.read_text()), document)
            published = copy.deepcopy(writes)
            publish_roles(client, "project", namespace, catalog)
            self.assertEqual(writes, published, "restart must preserve already seeded profiles")

    @unittest.skipUnless(os.name == "posix", "private profile catalogs require POSIX")
    def test_distinct_tester_timeouts_publish_clear_compatible_profiles_without_replacing_existing_ones(self):
        import tempfile
        import uuid
        import factory_delivery_setup as setup
        from bootstrap_local_stand import HttpStatusError
        catalog, project_id, capture, build, _ = model_installation_fixture()
        catalog = setup.delivery_models(catalog, project_id, capture, ["tools"],
            code_build={**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"})
        caps = {alias: catalog["projects"][0]["role_profiles"][alias]["ceiling"]
                for alias in (setup.TESTER_PREPARE_MODE, setup.TESTER_ANALYZE_MODE)}
        published, requests = {}, {}
        class Client:
            def get(self, path):
                if "/factory-profile-capabilities?" in path:
                    return {"items": [{"alias": alias} for alias in caps], "next_cursor": None}
                if "/factory-profile-capabilities/" in path:
                    return {"definition": caps[path.rsplit("/", 1)[1]]}
                identity = path.rsplit("/", 1)[1]
                if identity not in published:
                    raise HttpStatusError("profile", 404)
                return published[identity]
            def post(self, path, key, body):
                self_body = requests.setdefault((path, key), copy.deepcopy(body))
                if self_body != body:
                    raise AssertionError("existing publications must remain immutable")
                if path.endswith("/validate"):
                    return {"incompatibility": None, "profile": {"definition": body["definition"]}}
                if body.get("role"):
                    return {"role": {"reference": {"id": body["role"]["id"], "version": 1}}}
                for profile in body.get("profiles", []):
                    published[profile["id"]] = profile
                return {"profiles": body.get("profiles", [])}
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "catalog.json"
            path.write_text(json.dumps(catalog)); path.chmod(0o600)
            namespace = uuid.uuid4()
            setup.publish_roles(Client(), project_id, namespace, path)
            self.assertEqual({row["definition"]["name"]: row["definition"]["budget"]["max_elapsed_millis"]
                for row in published.values()}, {
                    "Tester · Delivery (test author)": 900000,
                    "Tester · Delivery (verification)": 300000})
            before = copy.deepcopy((published, requests))
            setup.publish_roles(Client(), project_id, namespace, path)
            self.assertEqual((published, requests), before)

    @unittest.skipUnless(os.name == "posix", "private profile catalogs require POSIX")
    def test_test_author_and_verification_modes_publish_one_replayable_tester_profile(self):
        import tempfile
        import uuid
        from factory_delivery_setup import publish_roles, TEST_AUTHOR_RUNTIME, TEST_VERIFIER_RUNTIME, TESTER_PREPARE_MODE, TESTER_ANALYZE_MODE
        requests, profiles = {}, []
        ceiling = {"execution_binding": "step", "execution": {}, "model": {}, "toolchain": {}, "permissions": {}}
        class Client:
            def get(self, path):
                if "/factory-profile-capabilities?" in path:
                    return {"items": [{"alias": TESTER_PREPARE_MODE}], "next_cursor": None}
                if "/factory-role-profiles/" in path:
                    for profile in profiles:
                        if path.endswith("/" + profile["id"]):
                            return profile
                    from bootstrap_local_stand import HttpStatusError
                    raise HttpStatusError("profile", 404)
                return {"definition": ceiling}
            def post(self, path, key, body):
                previous = requests.setdefault((path, key), copy.deepcopy(body))
                if previous != body:
                    raise AssertionError("idempotent publication changed its request")
                if path.endswith("/validate"):
                    return {"incompatibility": None, "profile": {"definition": body["definition"]}}
                if body.get("role"):
                    return {"role": {"reference": {"id": body["role"]["id"], "version": 1}}}
                profiles.extend(body.get("profiles", []))
                return {"profiles": body.get("profiles", [])}
        with tempfile.TemporaryDirectory() as directory:
            catalog = Path(directory) / "catalog.json"
            catalog.write_text(json.dumps({"projects": [{"project_id": "project", "role_profiles": {
                TEST_AUTHOR_RUNTIME: {}, TEST_VERIFIER_RUNTIME: {}, TEST_AUTHOR_RUNTIME + "-aaaaaaaaaaaa": {},
                TESTER_PREPARE_MODE: {}, TESTER_ANALYZE_MODE: {},
            }}]}))
            catalog.chmod(0o600)
            namespace = uuid.uuid4()
            publish_roles(Client(), "project", namespace, catalog)
            self.assertEqual(len(profiles), 1)
            self.assertEqual(profiles[0]["definition"]["name"], "Tester · Delivery")
            self.assertEqual(profiles[0]["definition"]["execution_binding"], "step")
            first = copy.deepcopy(profiles[0])
            ceiling["build_configuration"] = {"id": "compatible-environment-b"}
            publish_roles(Client(), "project", namespace, catalog)
            self.assertEqual(profiles, [first], "a compatible worker update must not republish a seeded agent")

    @unittest.skipUnless(os.name == "posix", "guest tool installation requires POSIX")
    def test_controller_installation_pins_both_guest_programs_outside_model_tools(self):
        import hashlib
        import tempfile
        from factory_delivery_setup import install_controller
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            binaries = {"octacity-protected-reader": b"independent bounded reader", "octacity-codex-reader": b"private MCP bridge"}
            policy = {"tool_executables": {"codex-cli": {"kept": True}}}
            install_controller(root, policy, read=lambda name: binaries[name])
            reader = policy["protected_reader"]
            self.assertEqual(reader["platform"], "linux-aarch64")
            self.assertEqual(reader["resources"]["cpu_millis"], 1000,
                             "Microsandbox reader must reserve one whole vCPU")
            self.assertEqual(policy["tool_executables"], {"codex-cli": {"kept": True}})
            installed = Path(reader["release_root"])
            self.assertEqual((installed / reader["entrypoint"]).read_bytes(), binaries["octacity-protected-reader"])
            self.assertEqual((installed / reader["bridge"]["entrypoint"]).read_bytes(), binaries["octacity-codex-reader"])
            self.assertEqual(reader["bridge"]["sha256"], hashlib.sha256(binaries["octacity-codex-reader"]).hexdigest())
            self.assertEqual((installed / reader["bridge"]["entrypoint"]).stat().st_mode & 0o777, 0o500)
            before = copy.deepcopy(policy)
            install_controller(root, policy, read=lambda name: binaries[name])
            self.assertEqual(policy, before)

    def test_scoped_tester_installs_model_and_tool_authority_without_a_writable_coder(self):
        from factory_delivery_setup import _extend_agent, TEST_VERIFIER_RUNTIME
        grants = {"secret_profiles": ["triage-model"], "mounts": [], "plugins": [], "tools": [],
                  "outputs": {"kinds": []}, "resources": {"cpu_millis": 1000}}
        tool = {"identity": "factory-scoped-validation", "version": "v1", "digest": "a" * 64}
        selected = {**copy.deepcopy(grants), "tools": [tool]}
        selected["secret_profiles"] = ["delivery-model"]
        selected["resources"]["cpu_millis"] = 2000
        build = {"project_id": "project"}
        compiler = {"toolchain": "scoped", "build_configuration": build}
        project = {"project_id": "project", "role_profiles": {
            "triage-runtime": {"ceiling": {"toolchain": "original"}},
            TEST_VERIFIER_RUNTIME: {"ceiling": {**compiler, "permissions": copy.deepcopy(grants)}},
            TEST_VERIFIER_RUNTIME + "-aaaaaaaaaaaa": {"ceiling": {**compiler, "permissions": selected}},
        }}
        catalog = {"codex": [compiler]}
        policy = {"factory_permissions": grants, "factory_credential_profiles": {"triage-model": {"path": "/private/login"}}}
        _extend_agent(policy, catalog, project, [], "triage-model")
        self.assertEqual(policy["factory_credential_profiles"].get("delivery-model"), {"path": "/private/login"})
        self.assertIn("delivery-model", policy["factory_permissions"]["secret_profiles"])
        self.assertEqual(policy["factory_permissions"]["resources"]["cpu_millis"], 2000)
        self.assertEqual(policy["factory_permissions"]["tools"], [
            {"identity": "factory-scoped-validation", "version": "v1", "sha256": "a" * 64}])

    def test_delivery_access_ceiling_covers_installed_roles_commands_and_publication_without_replacing_triage(self):
        from factory_delivery_setup import install_access_ceiling
        from factory_triage_setup import _reference
        base = {"plugins": [], "executables": [], "commands": [], "tools": [], "mounts": [],
                "secret_profiles": [], "workload_identity_profiles": [], "network_hosts": [],
                "max_descendants": 1, "resources": {"cpu_millis": 100},
                "outputs": {"kinds": [], "max_artifact_count": 1}}
        coder = {**copy.deepcopy(base), "mounts": [{"root": "/workspace/source", "mode": "read_write"}],
                 "secret_profiles": ["delivery-model"]}
        verifier = {**copy.deepcopy(base), "mounts": [{"root": "/workspace/source", "mode": "read_only"}],
                    "outputs": {"kinds": ["validation_facts"], "max_artifact_count": 4}}
        tool = _reference("factory-scoped-validation")
        scoped = {**copy.deepcopy(base), "tools": [tool]}
        original = {"kind": "permission_ceiling", "alias": "triage-ceiling", "reference": _reference("triage-ceiling"),
                    "metadata": {"permission_declarations": copy.deepcopy(base)}}
        build = {"project_id": "project", "id": "build", "version": 1}
        coder_compiler = {"toolchain": "coder", "build_configuration": build}
        scoped_compiler = {"toolchain": "scoped", "build_configuration": build}
        project = {"project_id": "project", "references": [original], "role_profiles": {
            "delivery-coder": {"ceiling": {**coder_compiler, "permissions": coder,
                "build_configuration": dict(reversed(list(build.items())))}},
            "delivery-tester-verification": {"ceiling": {**scoped_compiler, "permissions": scoped}}}}
        action, provider = _reference("publish"), _reference("github")
        catalog = {"codex": [coder_compiler, scoped_compiler],
                   "protected_validation": [{"profiles": [{"build_configuration": build,
                    "project_permissions": verifier}]}], "delivery": [{"identity": action, "policies": [{
                    "draft": {"project_id": "project", "plugin": provider,
                              "network_hosts": ["api.github.com"], "credential_profile": "delivery-github"}}]}]}
        install_access_ceiling(catalog, project)
        ceilings = [row for row in project["references"] if row["kind"] == "permission_ceiling"]
        self.assertEqual(ceilings[0], original)
        self.assertEqual(len(ceilings), 2)
        grants = ceilings[1]["metadata"]["permission_declarations"]
        self.assertEqual(grants["mounts"], [{"root": "/workspace/source", "mode": "read_write"}])
        self.assertEqual(grants["tools"], [tool])
        self.assertEqual(set(row["identity"] for row in grants["plugins"]), {"publish", "github"})
        self.assertEqual(set(grants["secret_profiles"]), {"delivery-model", "delivery-github"})
        self.assertEqual(grants["network_hosts"], ["api.github.com"])
        self.assertEqual(grants["outputs"], {"kinds": ["validation_facts"], "max_artifact_count": 4})
        before = copy.deepcopy(project)
        install_access_ceiling(catalog, project)
        self.assertEqual(project, before)
        higher = copy.deepcopy(ceilings[-1])
        higher["alias"] = "delivery-ceiling-retired"
        higher["reference"] = _reference(higher["alias"])
        higher["metadata"]["permission_declarations"]["resources"]["elapsed_millis"] = 7200000
        project["references"].append(higher)
        install_access_ceiling(catalog, project)
        self.assertEqual(project["references"][-1], ceilings[-1],
            "returning to an earlier qualified ceiling must select that existing declaration")
        self.assertIn(higher, project["references"])

    def test_source_free_environment_update_retains_the_previous_native_compiler(self):
        import factory_delivery_setup as setup
        catalog, project_id, _, build, _ = model_installation_fixture()
        project = catalog["projects"][0]
        retained = copy.deepcopy(catalog["codex"][0])
        original = {"runtime": {"immutable_image": "guest-a"}, "source": {"kind": "source_free_v1"},
            "artifacts": {"artifact_count": 4, "artifact_bytes": 33554432, "report_count": 4,
                "report_bytes": 33554432, "single_output_bytes": 33554432}}
        definitions = {build["id"]: original}
        class Client:
            def get(self, path):
                return {"definition": definitions[path.split("/")[4]]}
            def post(self, path, key, body):
                self_path = "compatible-source-free-worker"
                definitions[self_path] = body["definition"]
                return {"resource": {"id": self_path, "project_id": project_id, "version": 1, **body}}
        client = Client()
        setup.install_source_free_runtime(client, catalog, project, "guest-b", "namespace")
        self.assertEqual(catalog["codex"][0], retained)
        self.assertEqual(len(catalog["codex"]), 2)
        current = catalog["codex"][1]
        self.assertEqual(current["toolchain"], retained["toolchain"])
        self.assertEqual(project["role_profiles"]["triage-runtime"]["ceiling"]["build_configuration"], current["build_configuration"])
        self.assertEqual(definitions[current["build_configuration"]["id"]]["source"], {"kind": "source_free_v1"})
        self.assertEqual(definitions[current["build_configuration"]["id"]]["artifacts"], original["artifacts"],
            "an image-only bootstrap replacement must preserve the retained seed policy fingerprint")
        logical, = catalog["execution_contracts"]
        self.assertEqual(logical["identity"], "triage-runtime")
        self.assertEqual(logical["build_configuration"], current["build_configuration"])
        before = copy.deepcopy(catalog)
        setup.install_source_free_runtime(client, catalog, project, "guest-b", "namespace")
        self.assertEqual(catalog, before)

    def test_compatible_guest_rebuild_preserves_logical_runtimes_and_model_settings(self):
        from factory_delivery_setup import delivery_models
        catalog, project, capture, build, _ = model_installation_fixture()
        worker_a = {**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"}
        first = delivery_models(catalog, project, capture, ["tools"], code_build=worker_a)
        original = copy.deepcopy(first)
        worker_b = {**worker_a, "id": "154f6d80-d610-4235-a54a-a565755a4118", "definition_digest": "f" * 64}
        second = delivery_models(first, project, capture, ["tools"], code_build=worker_b)
        before = first["projects"][0]["role_profiles"]
        after = second["projects"][0]["role_profiles"]
        self.assertEqual(set(after), set(before), "an image rebuild must not manufacture new runtime choices")
        for alias in ("delivery-coder", "delivery-reviewer", "delivery-tester-prepare"):
            self.assertEqual(after[alias]["ceiling"]["build_configuration"], worker_b)
            self.assertEqual(after[alias]["ceiling"]["toolchain"], before[alias]["ceiling"]["toolchain"])
        self.assertEqual(first, original, "an installation update must preserve the admitted generation")
        self.assertEqual(second["codex"][:len(first["codex"])], first["codex"], "retain exact old compilers")
        self.assertEqual(delivery_models(second, project, capture, [], code_build=worker_b), second)
        current = {entry["identity"]: entry for entry in second["execution_contracts"]}
        previous = {entry["identity"]: entry for entry in first["execution_contracts"]}
        self.assertEqual(set(current), set(previous))
        for alias in ("delivery-coder", "delivery-reviewer", "delivery-tester-prepare"):
            self.assertEqual(current[alias]["build_configuration"], worker_b)
            for field in ("major", "input", "capabilities", "model_or_tool"):
                self.assertEqual(current[alias][field], previous[alias][field])

    def test_devops_worker_upgrade_keeps_the_flow_contract_and_retained_run_compiler(self):
        import factory_delivery_setup as setup
        from unittest.mock import patch
        from factory_execution_contracts import declaration_terms, selection

        catalog, project, capture, triage_build, _ = model_installation_fixture()
        source_build = {**triage_build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"}
        with patch.object(setup, "with_internal_output_counts", side_effect=lambda outputs, **_: copy.deepcopy(outputs)):
            historical = setup.delivery_models(catalog, project, capture, ["tools"], code_build=source_build)
        legacy = setup.delivery_models(historical, project, capture, ["tools"], code_build=source_build)
        original = copy.deepcopy(legacy)
        devops_build = {**triage_build, "id": "154f6d80-d610-4235-a54a-a565755a4118", "definition_digest": "f" * 64}

        repaired = setup.delivery_models(legacy, project, capture, ["tools"],
                                         code_build=source_build, devops_build=devops_build)
        old_contract, = (row for row in legacy["execution_contracts"] if row["identity"] == "delivery-devops")
        new_contract, = (row for row in repaired["execution_contracts"] if row["identity"] == "delivery-devops")
        self.assertEqual(declaration_terms(new_contract), declaration_terms(old_contract))
        self.assertEqual(new_contract["model_or_tool"], old_contract["model_or_tool"])
        self.assertEqual(old_contract["build_configuration"], triage_build)
        self.assertEqual(new_contract["build_configuration"], devops_build)
        self.assertIn(selection(old_contract), repaired["retained_execution_implementations"])
        old_compiler, = (row for row in legacy["codex"]
                         if row["toolchain"]["model"] == old_contract["model_or_tool"])
        self.assertIn(old_compiler, repaired["codex"])
        self.assertEqual(legacy, original)
        roles = repaired["projects"][0]["role_profiles"]
        self.assertEqual(set(roles), set(legacy["projects"][0]["role_profiles"]))
        for alias in ("triage-runtime", "delivery-devops"):
            self.assertEqual(roles[alias], historical["projects"][0]["role_profiles"][alias])
        self.assertEqual(setup.delivery_models(repaired, project, capture, [],
                            code_build=source_build, devops_build=devops_build), repaired)

    def test_native_executable_hash_is_not_part_of_the_logical_model_contract(self):
        import factory_delivery_setup as setup
        catalog, project, capture, build, toolchain = model_installation_fixture()
        worker = {**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"}
        first = setup.delivery_models(catalog, project, capture, ["tools"], code_build=worker)
        repaired = copy.deepcopy(catalog)
        replacement = {**toolchain["executable"], "digest": "f" * 64}
        repaired["codex"][0]["toolchain"]["executable"] = replacement
        repaired["projects"][0]["role_profiles"]["triage-runtime"]["ceiling"]["toolchain"]["executable"] = replacement
        second = setup.delivery_models(repaired, project, capture, ["tools"], code_build=worker)
        before = {entry["identity"]: entry for entry in first["execution_contracts"]}
        after = {entry["identity"]: entry for entry in second["execution_contracts"]}
        self.assertEqual(set(before), set(after))
        for alias in before:
            for field in ("major", "input", "capabilities", "model_or_tool"):
                self.assertEqual(after[alias][field], before[alias][field], f"{alias}: {field}")

    def test_current_executable_update_keeps_old_compilers_and_does_not_add_model_variants(self):
        import factory_delivery_setup as setup
        catalog, project, capture, build, toolchain = model_installation_fixture()
        worker = {**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"}
        first = setup.delivery_models(catalog, project, capture, ["tools"], code_build=worker)
        current = copy.deepcopy(first)
        observer = copy.deepcopy(current["codex"][0])
        observer["toolchain"]["executable"] = {**toolchain["executable"], "digest": "f" * 64}
        current["codex"].append(observer)
        current["projects"][0]["role_profiles"]["triage-runtime"]["ceiling"]["toolchain"] = observer["toolchain"]
        repaired = setup.delivery_models(current, project, capture, ["tools"], code_build=worker)
        self.assertEqual(repaired["codex"][:len(first["codex"])], first["codex"])
        self.assertEqual(set(repaired["projects"][0]["role_profiles"]), set(first["projects"][0]["role_profiles"]))
        self.assertEqual(repaired["projects"][0]["role_profiles"]["delivery-coder"]["ceiling"]["toolchain"]["executable"],
                         observer["toolchain"]["executable"])

    def test_verification_commands_keep_their_contract_when_the_model_executable_is_rebuilt(self):
        import factory_delivery_setup as setup
        from factory_triage_setup import _reference
        catalog, project_id, capture, build, toolchain = model_installation_fixture()
        rows = []
        for digest in (toolchain["executable"]["digest"], "f" * 64):
            base = copy.deepcopy(catalog)
            base["codex"][0]["project_permissions"]["resources"]["elapsed_millis"] = 300000
            base["codex"][0]["toolchain"]["executable"]["digest"] = digest
            base["projects"][0]["role_profiles"]["triage-runtime"]["ceiling"]["toolchain"]["executable"]["digest"] = digest
            worker = {**base["codex"][0], "build_configuration": {**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"}}
            model_catalog = setup.delivery_models(base, project_id, capture, ["tools"], code_build=worker["build_configuration"])
            project = model_catalog["projects"][0]
            selected = project["role_profiles"][setup.TESTER_PREPARE_MODE]["ceiling"]["toolchain"]
            author = next(row for row in model_catalog["codex"] if row.get("protected_tests") and row["toolchain"] == selected)
            setup.install_test_commands(model_catalog, project, worker, [toolchain["plugin"], _reference("shell")], capture, None, author=author)
            self.assertTrue(all(row["inputs"]["inventory"] == author["protected_tests"]["inventory"]
                                for row in model_catalog["protected_validation"]))
            rows.append(([row["profiles"][0]["identity"] for row in model_catalog["protected_validation"]],
                         [(row["identity"], row["capabilities"]) for row in model_catalog["execution_contracts"]
                          if row["identity"].startswith("delivery-baseline-") or row["identity"].startswith("delivery-candidate-")]))
        self.assertEqual(rows[0], rows[1], "inventory verification must not depend on the producer executable's physical hash")

    def test_native_journey_tooling_updates_preserve_contracts_until_explicit_policy_change(self):
        from tools.tests.test_factory_stand_native import rebuild_verification_tools
        import factory_delivery_setup as setup
        from factory_triage_setup import _reference
        catalog, project_id, capture, build, toolchain = model_installation_fixture()
        worker = copy.deepcopy(catalog["codex"][0])
        worker["project_permissions"]["resources"]["elapsed_millis"] = 300000
        catalog = setup.delivery_models(catalog, project_id, capture, ["tools"],
            code_build={**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"})
        project = catalog["projects"][0]
        selected = project["role_profiles"][setup.TESTER_PREPARE_MODE]["ceiling"]
        author = next(row for row in catalog["codex"] if row.get("protected_tests")
                      and row["toolchain"] == selected["toolchain"])
        for ui in (False, True):
            setup.install_test_commands(catalog, project, worker, [toolchain["plugin"], _reference("shell")],
                                        capture, None, author=author, ui_environment=ui)
        original = copy.deepcopy(catalog)
        repaired = rebuild_verification_tools(catalog, project_id, "compatible")
        changed = rebuild_verification_tools(repaired, project_id, "incompatible")
        self.assertEqual(catalog, original, "the test installer must retain the original generation")
        for alias in ("delivery-baseline-isolated-v2-tester-assertions",
                      "delivery-candidate-isolated-v2-tester-assertions",
                      "delivery-baseline-isolated-v2-ui-tester-assertions",
                      "delivery-candidate-isolated-v2-ui-tester-assertions"):
            a, b, c = [next(row for row in value["execution_contracts"] if row["identity"] == alias)
                       for value in (original, repaired, changed)]
            self.assertEqual(a["capabilities"], b["capabilities"], alias)
            self.assertNotEqual(a["tool"]["digest"], b["tool"]["digest"], alias)
            self.assertEqual(a["build_configuration"], b["build_configuration"], alias)
            self.assertEqual(a["tool"]["identity"], b["tool"]["identity"], alias)
            self.assertNotEqual(b["capabilities"], c["capabilities"], alias)
        self.assertEqual(repaired["codex"], original["codex"], "do not republish AI settings")
        self.assertEqual(changed["protected_validation"][:len(repaired["protected_validation"])],
                         repaired["protected_validation"], "Run A and B must keep their native programs")
        with self.assertRaises(ValueError):
            rebuild_verification_tools(catalog, project_id, "typo")

    def test_command_program_rebuild_retains_distinct_native_workers_under_one_logical_contract(self):
        from unittest.mock import patch
        import factory_delivery_setup as setup
        from factory_triage_setup import _reference
        catalog, project_id, capture, build, toolchain = model_installation_fixture()
        worker = copy.deepcopy(catalog["codex"][0])
        worker["project_permissions"]["resources"]["elapsed_millis"] = 300000
        current = setup.delivery_models(catalog, project_id, capture, ["tools"],
            code_build={**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"})
        project = current["projects"][0]
        selected = project["role_profiles"][setup.TESTER_PREPARE_MODE]["ceiling"]["toolchain"]
        author = next(row for row in current["codex"] if row.get("protected_tests") and row["toolchain"] == selected)
        setup.install_test_commands(current, project, worker, [toolchain["plugin"], _reference("shell")], capture, None, author=author)
        self.assertEqual(current["protected_validation"][0]["profiles"][0]["observation_contract"].get("report_version"), "v3")
        for row in current["protected_validation"]:
            command = json.loads(row["profiles"][0]["program"]["octafile"])["tasks"]["test"]["shell"]
            self.assertIn('"require_assertion_feedback":true', command.partition(" <<")[0])
            self.assertIn('"preflight_required":true', command.partition(" <<")[0])
        self.assertIn("acceptance_line", setup.TEST_AUTHOR_INSTRUCTIONS)
        coder = project["role_profiles"]["delivery-coder"]["ceiling"]
        selected_coder = next(row for row in current["codex"] if row["toolchain"] == coder["toolchain"]
                              and row["build_configuration"] == coder["build_configuration"])
        self.assertIn("validation_feedback", selected_coder["instructions"])
        self.assertIn("acceptance_line", selected_coder["instructions"])
        previous = copy.deepcopy(current["protected_validation"])
        declarations = copy.deepcopy(current["execution_contracts"])
        runner = setup._verification_runner_source()
        with patch.object(setup, "_verification_runner_source", return_value=runner + "\n// compatible internal fix\n"):
            setup.install_test_commands(current, project, worker, [toolchain["plugin"], _reference("shell")], capture, None, author=author)
        self.assertEqual(current["protected_validation"][:2], previous)
        for before, after in zip(previous, current["protected_validation"][2:], strict=True):
            self.assertEqual(before["profiles"][0]["identity"], after["profiles"][0]["identity"])
            self.assertNotEqual(before["profiles"][0]["executor"], after["profiles"][0]["executor"],
                                "native implementations on the same Build must be independently selectable")
        self.assertEqual([(row["identity"], row["capabilities"]) for row in current["execution_contracts"]],
                         [(row["identity"], row["capabilities"]) for row in declarations])

    def test_installing_delivery_v7_keeps_old_verifiers_and_pins_the_manifest_checks(self):
        import shlex
        import factory_delivery_setup as setup
        from factory_stand_policy import load_delivery_check_plan

        catalog, project, install = repository_verifier_installation()
        install()
        retained = copy.deepcopy(catalog["protected_validation"])
        plan = load_delivery_check_plan()
        prior = setup.RepositoryVerification(
            plan["node_input_constants"]["protected_validation"]["repository_checks"],
            {"reference": setup.triage._reference("factory.base.protected_validation_report", "v2",
                "b2b5984b576af4ff3fb9ce640a44c62a38d16d929e831ad820f23eb24ea1f6af"),
             "shape": {"type": "object", "fields": {}}}, False,
            "delivery-candidate-repository-checks-isolated-v2-ui-tester-assertions")
        install(verification=prior)

        *previous, verifier = catalog["protected_validation"]
        self.assertEqual(previous, retained)
        self.assertEqual(verifier["report"]["schema"]["digest"],
                         "b2b5984b576af4ff3fb9ce640a44c62a38d16d929e831ad820f23eb24ea1f6af")
        command = json.loads(verifier["profiles"][0]["program"]["octafile"])["tasks"]["test"]["shell"]
        policy = json.loads(shlex.split(command.partition(" <<")[0])[4])
        self.assertEqual(policy["repository_checks"], [{
            "class": "repository.octacity",
            "argv": ["python3", "-m", "unittest", "tools.tests.test_factory_model_session",
                     "tools.tests.test_factory_stand_flow"],
        }])
        expected = copy.deepcopy(catalog)
        install(verification=prior)
        self.assertEqual(catalog, expected)

        install(plan)
        current, = (row for row in catalog["execution_contracts"]
                    if row["identity"] == "delivery-candidate-repository-checks-isolated-v2-ui-tester-assertions")
        choices = {row["reference"]["identity"]: row["metadata"]["command_output"]["reference"]
                   for row in project["references"] if "candidate-repository-checks" in row["alias"]
                   and row.get("metadata")}
        self.assertEqual(choices[verifier["profiles"][0]["executor"]["identity"]]["version"], "v2")
        self.assertEqual(choices[current["tool"]["identity"]]["version"], "v3")
        self.assertEqual(choices[current["tool"]["identity"]]["digest"],
                         "3ccc4595c80796accaf490a8439b08141be86ea4c20b1956f0a2b8eb76a38629")
        self.assertIn(expected["protected_validation"][-1], catalog["protected_validation"])
        upgraded = copy.deepcopy(catalog)
        install(plan)
        self.assertEqual(catalog, upgraded)

    def test_delivery_uses_the_packaged_report_schema_and_digest_without_reencoding_numbers(self):
        from unittest import mock
        import factory_delivery_setup as setup

        catalog, project, install = repository_verifier_installation()
        plan = factory_stand_policy.load_delivery_check_plan()
        report = {"reference": setup.triage._reference("factory.base.protected_validation_report", "v3", "7" * 64),
                  "shape": {"type": "enum", "values": [1e-7]}}

        def packaged(subcommand, payload):
            if subcommand == "factory-delivery-schemas":
                self.assertEqual(payload, b"")
                return {**fixture_delivery_schemas(), "repository_check_report": report}
            return fixture_command_selections(subcommand, payload)

        with mock.patch.object(setup.execution_contracts, "packaged_server_json", side_effect=packaged) as process:
            install(plan)
        process.assert_any_call("factory-delivery-schemas", b"")
        verifier = catalog["protected_validation"][-1]
        self.assertEqual(verifier["report"]["schema"], report["reference"])
        choice, = (row for row in project["references"] if row["reference"] == verifier["profiles"][0]["executor"])
        self.assertEqual(choice["metadata"]["command_output"], report)

    def test_command_policy_revision_keeps_one_current_logical_identity_and_retains_native_programs(self):
        import factory_delivery_setup as setup
        from factory_triage_setup import _reference
        for ui_environment, pack in ((False, None), (True, None),
                (False, setup.TestPack("reviewed-checks", "a" * 64, "b" * 64, b"exit 0\n"))):
            with self.subTest(ui_environment=ui_environment, pack=pack and pack.name):
                catalog, project_id, capture, build, toolchain = model_installation_fixture()
                worker = copy.deepcopy(catalog["codex"][0])
                worker["build_configuration"] = {**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"}
                worker["project_permissions"]["resources"]["elapsed_millis"] = 100000
                catalog = setup.delivery_models(catalog, project_id, capture, ["tools"], code_build=worker["build_configuration"])
                project = catalog["projects"][0]
                author = worker if pack else next(row for row in catalog["codex"] if row.get("protected_tests"))
                plugins = [toolchain["plugin"], _reference("shell")]
                setup.install_test_commands(catalog, project, worker, plugins, capture, pack,
                    author=author, ui_environment=ui_environment)
                initial = copy.deepcopy(catalog)
                previous = [row for row in initial["execution_contracts"] if row["identity"].startswith(("delivery-baseline-", "delivery-candidate-", "delivery-author-", "delivery-reproduction-"))]
                replacement = copy.deepcopy(worker)
                replacement["project_permissions"]["resources"]["elapsed_millis"] = 80000
                revised = {**json.loads(setup.POLICY.read_text()), "ui_verification_timeout_millis": 240000}
                setup.install_test_commands(catalog, project, replacement, plugins, capture, pack,
                    author=author, ui_environment=ui_environment, stand_policy=revised)
                current = [row for row in catalog["execution_contracts"] if row["identity"].startswith(("delivery-baseline-", "delivery-candidate-", "delivery-author-", "delivery-reproduction-"))]
                self.assertEqual([row["identity"] for row in current], [row["identity"] for row in previous],
                    "policy changes must be reviewable transitions of the same logical commands")
                for before, after in zip(previous, current, strict=True):
                    self.assertNotEqual(after["capabilities"], before["capabilities"], "the policy revision must be explicit")
                    self.assertNotEqual(after["tool"], before["tool"], "native programs remain independently pinned")
                self.assertEqual(catalog["protected_validation"][:2], initial["protected_validation"])
                if ui_environment:
                    active = setup.current_runtime_catalog(catalog, plugins)
                    self.assertEqual(active.get("retained_execution_contracts"), previous,
                        "published UI Flows need their full previous verifier requirements to admit new Runs")
                    setup.install_test_commands(catalog, project, replacement, plugins, capture, pack,
                        author=author, ui_environment=True, stand_policy=revised)
                    self.assertEqual(catalog["retained_execution_contracts"], previous)
                if pack:
                    self.assertEqual(catalog["protected_test_authors"][0], initial["protected_test_authors"][0])

    def test_ui_verifier_keeps_old_tool_when_script_and_inherited_permissions_change(self):
        import factory_delivery_setup as setup
        from unittest.mock import patch
        catalog, project_id, capture, build, toolchain = model_installation_fixture()
        worker = copy.deepcopy(catalog["codex"][0])
        code = {**build, "id": "5d585e36-1671-4ed0-92c7-5526aeb03e51"}
        catalog = setup.delivery_models(catalog, project_id, capture, ["tools"], code_build=code)
        project = catalog["projects"][0]
        author = next(row for row in catalog["codex"] if row.get("protected_tests"))
        plugins = [toolchain["plugin"], setup.triage._reference("shell")]
        setup.install_test_commands(catalog, project, worker, plugins, capture, None, author=author, ui_environment=True)
        old = copy.deepcopy(catalog["protected_validation"])
        worker["build_configuration"] = {**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"}
        worker["project_permissions"]["outputs"]["max_report_bytes"] *= 2
        with patch.object(setup, "_verification_runner_source", return_value=setup._verification_runner_source() + "\n// updated verifier\n"):
            setup.install_test_commands(catalog, project, worker, plugins, capture, None, author=author, ui_environment=True)
        active = setup.current_runtime_catalog(catalog, plugins)
        self.assertEqual(active["protected_validation"][:2], old)
        for previous, current in zip(old, active["protected_validation"][2:], strict=True):
            old_tool = previous["profiles"][0]["executor"]
            current_tool = current["profiles"][0]["executor"]
            self.assertEqual(old_tool["identity"], current_tool["identity"])
            self.assertNotEqual(old_tool["digest"], current_tool["digest"])
            choices = [row["reference"] for row in active["projects"][0]["references"] if row["kind"] == "node_capability"]
            self.assertIn(old_tool, choices)
            self.assertIn(current_tool, choices)

    @unittest.skipUnless(os.name == "posix", "private runtime evidence requires POSIX ownership")
    def test_legacy_native_only_ui_contract_is_recovered_from_the_exact_archived_compiler(self):
        import tempfile
        import factory_delivery_setup as setup
        catalog, project_id, capture, build, toolchain = model_installation_fixture()
        worker = copy.deepcopy(catalog["codex"][0])
        code = {**build, "id": "5d585e36-1671-4ed0-92c7-5526aeb03e51"}
        catalog = setup.delivery_models(catalog, project_id, capture, ["tools"], code_build=code)
        project = catalog["projects"][0]
        author = next(row for row in catalog["codex"] if row.get("protected_tests"))
        plugins = [toolchain["plugin"], setup.triage._reference("shell")]
        setup.install_test_commands(catalog, project, worker, plugins, capture, None, author=author, ui_environment=True)
        old = copy.deepcopy(catalog)
        worker["build_configuration"] = code
        setup.install_test_commands(catalog, project, worker, plugins, capture, None, author=author, ui_environment=True)
        newer = copy.deepcopy(catalog)
        revised = {**json.loads(setup.POLICY.read_text()), "ui_verification_timeout_millis": 240000}
        setup.install_test_commands(catalog, project, worker, plugins, capture, None,
            author=author, ui_environment=True, stand_policy=revised)
        declarations = copy.deepcopy(catalog["retained_execution_contracts"])
        legacy = [row for row in declarations if row["build_configuration"] == build]
        catalog["retained_execution_contracts"] = [row for row in declarations if row not in legacy]
        selections = [{key: row[key] for key in ("build_configuration", "tool", "plugin", "model_or_tool")}
                      for row in legacy]
        self.assertEqual(len(selections), 2)
        catalog["retained_execution_implementations"].extend(selections)
        project["references"] = [row for row in project["references"] if all(row["reference"] != selection["tool"]
            for selection in selections)]
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            state.publish_immutable_json(root / "evidence" / ("factory-runtime-catalog-" + "a" * 64 + ".json"), old)
            self.assertTrue(setup.recover_retained_command_contracts(catalog, project, root))
            self.assertFalse(setup.recover_retained_command_contracts(catalog, project, root))
        qualified = setup.current_runtime_catalog(catalog, plugins)
        self.assertEqual(contracts_without_task_pins(qualified["retained_execution_contracts"]), declarations,
            "the Server reads this list backwards and must prefer the newer compatible Build")
        self.assertTrue(all(any(row["reference"] == selection["tool"] for row in qualified["projects"][0]["references"])
            for selection in selections))

        # A partial restore kept both legacy selections as its order record.
        catalog["retained_execution_contracts"] = legacy
        catalog["retained_execution_implementations"].extend(
            setup.execution_contracts.selection(row) for row in declarations)
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            state.publish_immutable_json(root / "evidence" / ("factory-runtime-catalog-" + "b" * 64 + ".json"), newer)
            self.assertTrue(setup.recover_retained_command_contracts(catalog, project, root))
        self.assertEqual(contracts_without_task_pins(catalog["retained_execution_contracts"]), declarations)

    @unittest.skipUnless(os.name == "posix", "private runtime evidence requires POSIX ownership")
    def test_plain_verifiers_keep_their_published_contracts_after_permission_upgrade(self):
        import tempfile
        import factory_delivery_setup as setup
        catalog, project_id, capture, build, toolchain = model_installation_fixture()
        worker = copy.deepcopy(catalog["codex"][0])
        worker["project_permissions"]["resources"]["elapsed_millis"] = 300000
        code = {**build, "id": "5d585e36-1671-4ed0-92c7-5526aeb03e51"}
        catalog = setup.delivery_models(catalog, project_id, capture, ["tools"], code_build=code)
        project = catalog["projects"][0]
        author = next(row for row in catalog["codex"] if row.get("protected_tests"))
        plugins = [toolchain["plugin"], setup.triage._reference("shell")]

        def install():
            setup.install_test_commands(catalog, project, worker, plugins, capture, None, author=author,
                precise_candidate=True)

        install()
        archived = copy.deepcopy(catalog)
        originals = {row["identity"]: row for row in catalog["execution_contracts"]}
        identities = ("delivery-baseline-isolated-v2-tester-assertions",
                      "delivery-candidate-isolated-v2-tester-assertions",
                      "delivery-candidate-diagnostics-isolated-v2-tester-assertions")
        previous = [originals[identity] for identity in identities]
        worker["build_configuration"] = code
        worker["project_permissions"]["outputs"]["max_report_bytes"] *= 2
        install()
        active = setup.current_runtime_catalog(catalog, plugins)
        current = {row["identity"]: row for row in active["execution_contracts"]}
        for original in previous:
            identity = original["identity"]
            with self.subTest(identity=identity, operation="upgrade"):
                self.assertIn(original, active.get("retained_execution_contracts", []))
                self.assertEqual(current[identity]["build_configuration"], code)
                self.assertEqual(current[identity]["tool"], original["tool"])

        # An earlier installer saved only the obsolete native selectors.
        markers = [setup.execution_contracts.selection(row) for row in previous]
        catalog["retained_execution_contracts"] = [
            row for row in catalog.get("retained_execution_contracts", []) if row not in previous]
        catalog["retained_execution_implementations"] = markers.copy()
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            state.publish_immutable_json(root / "evidence" / ("factory-runtime-catalog-" + "a" * 64 + ".json"), archived)
            self.assertTrue(setup.recover_retained_command_contracts(catalog, project, root))
            self.assertFalse(setup.recover_retained_command_contracts(catalog, project, root))
        repaired = setup.current_runtime_catalog(catalog, plugins)
        for original, marker in zip(previous, markers, strict=True):
            with self.subTest(identity=original["identity"], operation="recovery"):
                self.assertIn(original, contracts_without_task_pins(repaired["retained_execution_contracts"]))
                self.assertNotIn(marker, repaired["retained_execution_implementations"])

    @unittest.skipUnless(os.name == "posix", "private runtime evidence requires POSIX ownership")
    def test_restoring_a_verifier_preserves_the_priority_of_already_retained_builds(self):
        import tempfile
        import factory_delivery_setup as setup
        catalog, project_id, capture, build, toolchain = model_installation_fixture()
        worker = copy.deepcopy(catalog["codex"][0])
        first = {**build, "id": "5d585e36-1671-4ed0-92c7-5526aeb03e51"}
        second = {**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"}
        catalog = setup.delivery_models(catalog, project_id, capture, ["tools"], code_build=first)
        project = catalog["projects"][0]
        author = next(row for row in catalog["codex"] if row.get("protected_tests"))
        plugins = [toolchain["plugin"], setup.triage._reference("shell")]
        policy = json.loads(setup.POLICY.read_text())

        def install(selected_build, elapsed):
            worker["build_configuration"] = selected_build
            setup.install_test_commands(catalog, project, worker, plugins, capture, None, author=author,
                ui_environment=True, stand_policy={**policy, "ui_verification_timeout_millis": elapsed})

        install(build, 240000)
        archive = copy.deepcopy(catalog)
        install(first, 300000)
        install(second, 300000)
        install(first, 300000)
        install({**build, "version": 2}, 420000)
        history = catalog["retained_execution_contracts"]
        legacy = [row for row in history if row["build_configuration"] == build]
        retained = [row for row in history if row not in legacy]
        self.assertEqual([row["build_configuration"] for row in retained[::2]], [second, first])
        catalog["retained_execution_contracts"] = retained.copy()
        catalog["retained_execution_implementations"].extend(
            setup.execution_contracts.selection(row) for row in legacy)
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            state.publish_immutable_json(root / "evidence" / ("factory-runtime-catalog-" + "a" * 64 + ".json"), archive)
            self.assertTrue(setup.recover_retained_command_contracts(catalog, project, root))
        self.assertEqual(contracts_without_task_pins(catalog["retained_execution_contracts"]), [*legacy, *retained])

    @unittest.skipUnless(os.name == "posix", "private runtime evidence requires POSIX ownership")
    def test_restores_verifier_retirement_order_after_reactivating_a_legacy_build(self):
        import tempfile
        from unittest.mock import patch
        import factory_delivery_setup as setup

        catalog, project_id, capture, first, toolchain = model_installation_fixture()
        second = {**first, "id": "5d585e36-1671-4ed0-92c7-5526aeb03e51"}
        catalog = setup.delivery_models(catalog, project_id, capture, ["tools"], code_build=second)
        project = catalog["projects"][0]
        worker = copy.deepcopy(catalog["codex"][0])
        worker["project_permissions"]["resources"]["elapsed_millis"] = 300000
        author = next(row for row in catalog["codex"] if row.get("protected_tests"))
        plugins = [toolchain["plugin"], setup.triage._reference("shell")]
        identity = "delivery-candidate-diagnostics-isolated-v2-tester-assertions"
        declare = setup.execution_contracts.declare

        def legacy_declare(*args, **kwargs):
            declare(*args, **{**kwargs, "retain_contract": False})

        def install(build):
            worker["build_configuration"] = build
            setup.install_test_commands(catalog, project, worker, plugins, capture, None, author=author,
                precise_candidate=True)
            return copy.deepcopy(catalog)

        with patch.object(setup.execution_contracts, "declare", side_effect=legacy_declare):
            first_archive = install(first)
            second_archive = install(second)
            install(first)
            worker["project_permissions"]["resources"]["elapsed_millis"] = 100000
            install({**first, "version": 2})

        def contract(snapshot):
            return next(row for row in snapshot["execution_contracts"] if row["identity"] == identity)

        self.assertEqual(contract(first_archive)["capabilities"], contract(second_archive)["capabilities"])
        self.assertNotEqual(contract(first_archive)["capabilities"], contract(catalog)["capabilities"])
        expected = [contract(second_archive), contract(first_archive)]
        for archives in ((first_archive, second_archive), (second_archive, first_archive)):
            for staggered in (False, True):
                with self.subTest(first_archive=contract(archives[0])["build_configuration"], staggered=staggered), \
                        tempfile.TemporaryDirectory() as directory:
                    root = Path(directory)
                    installed = copy.deepcopy(catalog)
                    selected_project = installed["projects"][0]
                    setup.archive_runtime_catalog(root, archives[0])
                    if staggered:
                        self.assertTrue(setup.recover_retained_command_contracts(installed, selected_project, root))
                    setup.archive_runtime_catalog(root, archives[1])
                    self.assertTrue(setup.recover_retained_command_contracts(installed, selected_project, root))
                    active = setup.current_runtime_catalog(installed, plugins)
                    self.assertEqual(contracts_without_task_pins(
                        row for row in active["retained_execution_contracts"] if row["identity"] == identity), expected)
                    self.assertFalse(setup.recover_retained_command_contracts(installed, selected_project, root))

    @unittest.skipUnless(os.name == "posix", "private runtime evidence requires POSIX ownership")
    def test_late_legacy_archive_keeps_priority_of_a_verifier_reactivated_after_migration(self):
        import tempfile
        from unittest.mock import patch
        import factory_delivery_setup as setup

        catalog, project_id, capture, first, toolchain = model_installation_fixture()
        second = {**first, "id": "5d585e36-1671-4ed0-92c7-5526aeb03e51"}
        incompatible = {**first, "version": 2}
        catalog = setup.delivery_models(catalog, project_id, capture, ["tools"], code_build=second)
        project = catalog["projects"][0]
        worker = copy.deepcopy(catalog["codex"][0])
        author = next(row for row in catalog["codex"] if row.get("protected_tests"))
        plugins = [toolchain["plugin"], setup.triage._reference("shell")]
        identity = "delivery-candidate-diagnostics-isolated-v2-tester-assertions"
        declare = setup.execution_contracts.declare

        def install(build, elapsed):
            worker["build_configuration"] = build
            worker["project_permissions"]["resources"]["elapsed_millis"] = elapsed
            setup.install_test_commands(catalog, project, worker, plugins, capture, None, author=author,
                precise_candidate=True)

        with patch.object(setup.execution_contracts, "declare",
                          side_effect=lambda *args, **kwargs: declare(*args, **{**kwargs, "retain_contract": False})):
            install(first, 300000)
            first_archive = copy.deepcopy(catalog)
            install(second, 300000)
            second_archive = copy.deepcopy(catalog)
            install(incompatible, 100000)

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            setup.archive_runtime_catalog(root, first_archive)
            self.assertTrue(setup.recover_retained_command_contracts(catalog, project, root))
            install(first, 300000)
            install(incompatible, 100000)
            setup.archive_runtime_catalog(root, second_archive)
            self.assertTrue(setup.recover_retained_command_contracts(catalog, project, root))
            self.assertFalse(setup.recover_retained_command_contracts(catalog, project, root))

        active = setup.current_runtime_catalog(catalog, plugins)
        retained = [row for row in active["retained_execution_contracts"] if row["identity"] == identity]
        self.assertEqual([row["build_configuration"] for row in retained], [second, first])
        self.assertEqual(retained[0]["capabilities"], retained[1]["capabilities"])

    def test_contract_revision_keeps_the_logical_identity_and_advertises_only_its_current_implementation(self):
        import factory_delivery_setup as setup
        catalog, project, capture, build, _ = model_installation_fixture()
        worker = {**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"}
        first = setup.delivery_models(catalog, project, capture, ["tools"], code_build=worker)
        previous = copy.deepcopy(first)
        next(row for row in previous["codex"] if row.get("capture"))["instructions"] = "previous native contract"
        current = setup.delivery_models(previous, project, capture, ["tools"], code_build=worker)
        before = {entry["identity"] for entry in first["execution_contracts"]}
        self.assertEqual({entry["identity"] for entry in current["execution_contracts"]}, before,
                         "a contract revision changes meaning and current implementation, not the logical mode name")
        selected, = [entry for entry in current["execution_contracts"] if entry["identity"] == "delivery-coder"]
        self.assertNotEqual(selected["model_or_tool"], next(entry for entry in first["execution_contracts"]
            if entry["identity"] == "delivery-coder")["model_or_tool"])

    def test_compatible_rebuild_does_not_add_variants_after_an_earlier_contract_change(self):
        import factory_delivery_setup as setup
        catalog, project, capture, build, _ = model_installation_fixture()
        worker = {**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"}
        first = setup.delivery_models(catalog, project, capture, ["tools"], code_build=worker)
        next(row for row in first["codex"] if row.get("capture"))["instructions"] = "previous native contract"
        upgraded = setup.delivery_models(first, project, capture, ["tools"], code_build=worker)
        replacement = {**build, "id": "154f6d80-d610-4235-a54a-a565755a4118", "definition_digest": "f" * 64}
        rebuilt = setup.delivery_models(upgraded, project, capture, ["tools"], code_build=replacement)
        self.assertEqual(set(rebuilt["projects"][0]["role_profiles"]), set(upgraded["projects"][0]["role_profiles"]),
                         "physical worker coordinates must not enter an incompatible contract's stable alias")

    def test_compatible_command_worker_rebuild_keeps_command_contracts_and_retained_programs(self):
        import factory_delivery_setup as setup
        from factory_triage_setup import _reference
        catalog, project_id, capture, build, toolchain = model_installation_fixture()
        worker = {**catalog["codex"][0], "build_configuration": {**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"}}
        worker["project_permissions"]["resources"]["elapsed_millis"] = 300000
        catalog = setup.delivery_models(catalog, project_id, capture, ["tools"], code_build=worker["build_configuration"])
        project = catalog["projects"][0]
        author = next(row for row in catalog["codex"] if row.get("protected_tests"))
        plugins = [toolchain["plugin"], _reference("shell")]
        setup.install_test_commands(catalog, project, worker, plugins, capture, None, author=author)
        first = copy.deepcopy(catalog)
        second_worker = {**worker, "build_configuration": {**worker["build_configuration"], "definition_digest": "f" * 64}}
        setup.install_test_commands(catalog, project, second_worker, plugins, capture, None, author=author)
        initial = [row["profiles"][0] for row in first["protected_validation"]]
        current = [row["profiles"][0] for row in catalog["protected_validation"]][-2:]
        self.assertEqual([row["identity"] for row in current], [row["identity"] for row in initial],
                         "an environment rebuild must not change a published command contract")
        self.assertEqual([row["executor"]["identity"] for row in current], [row["executor"]["identity"] for row in initial])
        self.assertEqual(current[0]["build_configuration"], second_worker["build_configuration"])
        self.assertEqual(catalog["protected_validation"][:2], first["protected_validation"])
        selected = [row for row in catalog["execution_contracts"] if row["tool"]["identity"] == current[0]["executor"]["identity"]]
        self.assertEqual(len(selected), 1, "only the current worker is advertised for the logical command")

    def test_delivery_model_installation_keeps_triage_and_separates_stage_authority(self):
        from factory_delivery_setup import TEST_AUTHOR_RUNTIME, delivery_models
        from factory_triage_setup import _reference

        catalog, project, capture, build, toolchain = model_installation_fixture()
        triage = catalog["codex"][0]
        runtime = catalog["projects"][0]["role_profiles"]["triage-runtime"]
        original = copy.deepcopy(catalog)

        code_build = {**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"}
        defaults = delivery_models(catalog, project, capture, [], code_build=code_build)
        self.assertEqual(defaults["projects"][0]["role_profiles"]["delivery-coder-readonly"]["ceiling"]["budget"],
                         {"max_attempts": 1, "max_elapsed_millis": 300000, "max_tokens": 1000000,
                          "max_cost_micro_units": 1000000, "max_output_bytes": 67108864},
                         "Delivery needs its own multi-call budget instead of the triage allowance")
        modes = [row["ceiling"] for row in defaults["projects"][0]["role_profiles"].values()
                 if row["ceiling"].get("execution_binding") == "step"]
        self.assertEqual(len(modes), 2, "both step execution modes must accept one reusable profile")
        self.assertEqual(modes[0]["toolchain"], modes[1]["toolchain"])
        self.assertNotEqual(modes[0]["build_configuration"], modes[1]["build_configuration"])
        self.assertEqual(modes[0]["permissions"], modes[1]["permissions"], "profile permissions are a common ceiling")
        compilers = [row for row in defaults["codex"] if row["toolchain"] == modes[0]["toolchain"]]
        self.assertEqual(len(compilers), 2)
        author, = (row for row in compilers if row.get("protected_tests"))
        analyzer, = (row for row in compilers if row.get("execution_mode") == "scoped_validation")
        self.assertNotIn("tools", author["project_permissions"])
        self.assertTrue(analyzer["project_permissions"]["tools"])
        self.assertNotIn({"root": "/workspace/source", "mode": "read_only"}, analyzer["project_permissions"]["mounts"])
        default_coder = defaults["codex"][1]
        self.assertNotIn("capture", default_coder)
        self.assertIn({"root": "/workspace/source", "mode": "read_only"}, default_coder["project_permissions"]["mounts"])
        self.assertIn("delivery-coder-readonly", defaults["projects"][0]["role_profiles"])
        extended = delivery_models(defaults, project, capture, ["tools"], code_build=code_build)
        self.assertEqual(extended["codex"][1], default_coder)
        self.assertEqual(delivery_models(extended, project, capture, [], code_build=code_build), extended)
        additions = delivery_models(catalog, project, capture, ["tools", "tests"], code_build=code_build)
        import tempfile
        from unittest import mock
        import factory_delivery_setup as setup
        with tempfile.TemporaryDirectory() as directory:
            policy = Path(directory) / "delivery.json"
            budget = {"max_attempts": 1, "max_elapsed_millis": 300000, "max_tokens": 2000000,
                      "max_cost_micro_units": 1000000, "max_output_bytes": 67108864}
            policy.write_text(json.dumps({**json.loads(setup.POLICY.read_text()), "stage_budget": budget}))
            with mock.patch.object(setup, "POLICY", policy):
                root = Path(directory) / "stand"
                (root / "agent-validation").mkdir(parents=True)
                (root / "agent-validation/worker.json").write_text("{}")
                installed_catalog = root / "catalog.json"
                retained_catalog = copy.deepcopy(additions)
                retained_catalog["projects"][0]["references"].append({
                    "kind": "permission_ceiling", "alias": "delivery-ceiling-existing"})
                installed_catalog.write_text(json.dumps(retained_catalog))
                installed_catalog.chmod(0o600)
                native = root / "native"
                native.mkdir()
                (native / "job-spec-policy.json").write_text(json.dumps({"octa": {
                    "version": "v1", "plugin_digests": {"codex": "d" * 64}}}))
                class Client:
                    def get(self, path):
                        return {"definition": {"runtime": {"immutable_image": "qualified-guest", "cpu_millis": 2000}}}
                # This unit case checks upgrade selection after reading the catalog;
                # private filesystem ownership is covered by separate POSIX tests.
                with mock.patch.object(setup.state, "read_regular_file", return_value=installed_catalog.read_bytes()), \
                        mock.patch.object(setup.triage, "prepare_guest_image", return_value="qualified-guest"), \
                        mock.patch.object(setup, "_standard_verifiers_current", return_value=True), \
                        mock.patch("configure_local_stand_agent.read_factory_agent_profile", return_value={}), \
                        mock.patch.object(setup, "install_controller", side_effect=RuntimeError("budget upgrade selected")):
                    with self.assertRaisesRegex(RuntimeError, "budget upgrade selected"):
                        setup.stage(root, root, {"factory_profiles": installed_catalog,
                            "factory_agent_profile": root / "agent.toml"}, project, "repository", None, native, Client(), [], [])
                revised = delivery_models(additions, project, capture, ["tools", "tests"], code_build=code_build)
                self.assertEqual(revised["codex"][:len(additions["codex"])], additions["codex"],
                                 "budget changes must retain already published compiler bindings")
                profiles = revised["projects"][0]["role_profiles"]
                self.assertEqual(profiles["delivery-coder"], additions["projects"][0]["role_profiles"]["delivery-coder"])
                self.assertTrue(any(row["ceiling"].get("budget") == budget for row in profiles.values()))
                self.assertEqual(delivery_models(revised, project, capture, ["tools", "tests"], code_build=code_build), revised)
        legacy = copy.deepcopy(additions)
        legacy["codex"][5]["project_permissions"]["resources"]["cpu_millis"] = 1000
        legacy["codex"][5]["local_permissions"]["grants"]["resources"]["cpu_millis"] = 1000
        legacy["projects"][0]["role_profiles"]["delivery-tester-verification"]["ceiling"]["permissions"]["resources"]["cpu_millis"] = 1000
        repaired = delivery_models(legacy, project, capture, ["tools", "tests"], code_build=code_build)
        self.assertEqual(repaired["codex"][:len(legacy["codex"])], legacy["codex"],
                         "whole-vCPU installation must retain earlier compiler identities")
        self.assertEqual(repaired["codex"][-1]["project_permissions"]["resources"]["cpu_millis"], 2000)
        scoped_build = {**build, "id": "ad1a0396-6da8-448e-8fa3-f19241f45eaf"}
        bound = delivery_models(additions, project, capture, ["tools", "tests"],
                                code_build=code_build, scoped_build=scoped_build)
        self.assertEqual(bound["codex"][:len(additions["codex"])], additions["codex"])
        self.assertEqual(bound["codex"][-1]["build_configuration"], scoped_build)
        self.assertEqual(bound["codex"][1]["build_configuration"], code_build)
        self.assertEqual(catalog, original)
        self.assertEqual(additions["codex"][0], triage)
        self.assertEqual(additions["projects"][0]["role_profiles"]["triage-runtime"], runtime)
        coder, reviewer, devops, tester, verification = additions["codex"][1:6]
        self.assertIn("Agent captures approved source edits after your execution", coder.get("instructions", ""))
        self.assertIn("Do not fabricate revisions or create the capture artifacts", coder["instructions"])
        self.assertIn("Review the selected read-only candidate snapshot", reviewer.get("instructions", ""))
        self.assertIn("Read the verified candidate change summary", reviewer["instructions"])
        self.assertIn("Run applicable public regression checks", reviewer["instructions"])
        self.assertIn("input_digest from /octacity/protected/task-envelope.json", reviewer["instructions"])
        self.assertIn("findings contains actionable defects only", reviewer["instructions"])
        scoped = additions["projects"][0]["role_profiles"].get("delivery-tester-verification")
        self.assertIsNotNone(scoped, "Delivery installs a separate Tester profile for invoking the retained checks")
        self.assertEqual(verification["execution_mode"], "scoped_validation")
        self.assertIn("Factory starts the mandatory verification Build before this step", verification["instructions"])
        self.assertNotIn("action start, then poll", verification["instructions"])
        previous = copy.deepcopy(additions)
        previous["codex"][5]["instructions"] = "Invoke the runner before reading its result."
        upgraded = delivery_models(previous, project, capture, ["tools", "tests"], code_build=code_build)
        self.assertEqual(upgraded["codex"][:len(previous["codex"])], previous["codex"],
                         "published callers retain their original compiler instructions")
        self.assertIn("Factory starts the mandatory verification Build before this step", upgraded["codex"][-1]["instructions"])
        self.assertEqual(verification["project_permissions"]["resources"]["cpu_millis"], 2000,
                         "caller and private reader each need one whole vCPU")
        self.assertEqual(coder["project_permissions"]["resources"]["cpu_millis"], 1000)
        self.assertEqual(verification["credential_purpose"], "model")
        self.assertNotIn("protected_tests", verification)
        self.assertNotIn("capture", verification)
        self.assertNotIn("candidate_capture_tool", verification)
        self.assertEqual(verification["tool_response_limits"], {"per_call_bytes": 16384, "total_bytes": 262144})
        self.assertIn(verification["project_permissions"]["tools"][0],
                      [entry["reference"] for entry in additions["projects"][0]["references"]])
        self.assertEqual(coder["capture"]["tool"], capture)
        self.assertIn(capture, [entry["reference"] for entry in additions["projects"][0]["references"]],
                      "resolved Coding bindings must select the exact trusted capture implementation")
        self.assertEqual(coder["capture"]["instruction"]["policy"]["allowed_path_prefixes"], ["tests", "tools"])
        self.assertIn({"root": "/workspace/source", "mode": "read_write"}, coder["project_permissions"]["mounts"])
        self.assertIn({"root": "/workspace/source", "mode": "read_only"}, reviewer["project_permissions"]["mounts"])
        self.assertFalse(any(item["root"] == "/workspace/source" for item in devops["project_permissions"]["mounts"]))
        self.assertEqual(reviewer["candidate_capture_tool"], capture)
        self.assertNotIn("capture", reviewer)
        for profile in (coder, reviewer):
            self.assertEqual(profile["build_configuration"], code_build)
        replacement_build = {**code_build, "id": "154f6d80-d610-4235-a54a-a565755a4118",
                             "definition_digest": "f" * 64}
        upgraded = delivery_models(additions, project, capture, ["tools", "tests"], code_build=replacement_build)
        self.assertEqual(upgraded["codex"][:len(additions["codex"])], additions["codex"],
                         "new guest dependencies must preserve every published compiler binding")
        upgraded_runtimes = upgraded["projects"][0]["role_profiles"]
        self.assertEqual(set(upgraded_runtimes), set(additions["projects"][0]["role_profiles"]))
        self.assertEqual(upgraded_runtimes["delivery-coder"]["ceiling"]["build_configuration"], replacement_build)
        self.assertEqual(upgraded_runtimes["delivery-coder"]["ceiling"]["toolchain"],
                         additions["projects"][0]["role_profiles"]["delivery-coder"]["ceiling"]["toolchain"])
        self.assertEqual(delivery_models(upgraded, project, capture, ["tools", "tests"],
                                        code_build=replacement_build), upgraded)
        resumed = delivery_models(additions, project, capture, [], code_build=replacement_build)
        self.assertEqual(resumed, upgraded,
                         "ordinary startup must retain and upgrade the already approved Coder scope")
        replacement_plugin = {**toolchain["plugin"], "digest": "e" * 64}
        migrated = delivery_models(additions, project, capture, [], code_build=code_build,
                                   plugin=replacement_plugin)
        self.assertEqual(migrated["codex"][:len(additions["codex"])], additions["codex"])
        new_models = migrated["codex"][len(additions["codex"]):]
        self.assertEqual(len(new_models), 7)
        for row in new_models:
            self.assertEqual(row["toolchain"]["plugin"], replacement_plugin)
            self.assertEqual(row["project_permissions"]["plugins"], [replacement_plugin])
        self.assertEqual(delivery_models(migrated, project, capture, [], code_build=code_build,
                                        plugin=replacement_plugin), migrated)
        from factory_delivery_setup import current_runtime_catalog
        active = current_runtime_catalog(migrated, [replacement_plugin])
        # The exact bootstrap compiler is restored as a template by stage().
        active["codex"].insert(0, copy.deepcopy(triage))
        refreshed = delivery_models(active, project, capture, [], code_build=replacement_build,
                                    plugin=replacement_plugin)
        current_coder, = (row for row in refreshed["codex"] if row.get("capture")
            and row["build_configuration"] == replacement_build)
        self.assertEqual(current_coder["capture"]["instruction"]["policy"]["allowed_path_prefixes"],
                         ["tests", "tools"])
        self.assertEqual(devops["build_configuration"], build)
        self.assertEqual(tester["build_configuration"], code_build)
        self.assertIn({"root": "/workspace/source", "mode": "read_only"}, tester["project_permissions"]["mounts"])
        self.assertNotIn("capture", tester)
        self.assertEqual(tester["protected_tests"]["files"], [
            {"output": "tester-checks", "class": "acceptance", "path": "checks.sh"},
        ])
        self.assertEqual(tester["protected_tests"]["transcript"], "codex-run-trace")
        self.assertIn("offline UI workspace", tester["instructions"])
        self.assertIn("/opt/octacity/ui-verification/prepare.mjs", tester["instructions"])
        self.assertIn("cacheDir", tester["instructions"])
        self.assertIn("configLoader", tester["instructions"])
        self.assertIn(TEST_AUTHOR_RUNTIME, defaults["projects"][0]["role_profiles"])
        for profile in (coder, reviewer, devops):
            self.assertEqual(profile["toolchain"]["model"]["identity"], "selected-model")
            self.assertNotIn("triage-mcp", profile["project_permissions"]["secret_profiles"])
            self.assertNotIn("issues.localhost", profile["project_permissions"]["network_hosts"])
        for alias in ("delivery-coder", "delivery-reviewer", "delivery-devops"):
            definition = additions["projects"][0]["role_profiles"][alias]
            self.assertNotIn("settings_support", definition)
            self.assertEqual(definition["ceiling"]["execution"]["environment"], {})
        self.assertEqual(delivery_models(additions, project, capture, ["tests", "tools"], code_build=code_build), additions)
        with self.assertRaisesRegex(ValueError, "conflict"):
            delivery_models(additions, project, capture, ["tools"], code_build=code_build)

        legacy = copy.deepcopy(defaults)
        old = legacy["codex"][4]
        old["instructions"] = "Return exit 1 for a completed failing assertion."
        old["toolchain"]["model"]["version"] = "delivery-tester-v1"
        old["protected_tests"]["inventory"]["schema"] = _reference("delivery-test-inventory")
        legacy_runtimes = legacy["projects"][0]["role_profiles"]
        legacy_runtimes["delivery-tester"] = legacy_runtimes.pop(TEST_AUTHOR_RUNTIME)
        legacy_runtimes["delivery-tester"]["ceiling"]["toolchain"] = old["toolchain"]
        for reference in legacy["projects"][0]["references"]:
            if reference["alias"] == TEST_AUTHOR_RUNTIME:
                reference["alias"] = "delivery-tester"
            if reference["alias"] == TEST_AUTHOR_RUNTIME + "-model":
                reference.update(alias="delivery-tester-model", reference=old["toolchain"]["model"])
        upgraded = delivery_models(legacy, project, capture, [], code_build=code_build)
        self.assertIn(old, upgraded["codex"])
        new = next(entry for entry in upgraded["codex"]
                   if "octacity:assertion:failed" in entry.get("instructions", ""))
        self.assertNotEqual(new["toolchain"], old["toolchain"])
        self.assertNotEqual(new["protected_tests"]["inventory"]["schema"],
                            old["protected_tests"]["inventory"]["schema"])

    def test_build_registration_keeps_no_code_and_repository_modes_separate(self):
        from factory_delivery_setup import install_worker

        project_id, repository_id = "project", "repository"
        worker = {"build_configuration": {"id": "old", "version": 1}}
        original = {"runtime": {"immutable_image": "original", "cpu_millis": 1000}, "source": {"kind": "source_free_v1"},
                    "repository_id": None, "repository_version": None}
        project = {"project_id": project_id, "build_configurations": []}
        definitions = []
        names = set()
        class Client:
            def get(self, path):
                return {"version": 1} if path.startswith("/api/v1/repositories/") else {"definition": original}

            def post(self, path, key, body):
                if body["name"] in names:
                    raise ValueError("Build configuration names are unique within the Project")
                names.add(body["name"])
                definitions.append(body["definition"])
                return {"resource": {"id": key, "project_id": project_id, "version": 1, **body}}

        source_free = install_worker(Client(), project, worker, "new-image", "namespace")
        code = install_worker(Client(), project, worker, "new-image", "namespace", repository_id=repository_id)
        self.assertNotEqual(code["build_configuration"], source_free["build_configuration"])
        self.assertEqual(len(project["build_configurations"]), 2)
        self.assertEqual(definitions[0], {**original, "runtime": {"immutable_image": "new-image", "cpu_millis": 1000}})
        self.assertEqual(definitions[1], {**definitions[0], "source": None, "repository_id": repository_id, "repository_version": 1})
        self.assertEqual(original["source"], {"kind": "source_free_v1"})
        verification = install_worker(Client(), project, worker, "new-image", "namespace",
                                      repository_id=repository_id, pool_id="verification-pool")
        self.assertNotEqual(verification["build_configuration"], code["build_configuration"])
        self.assertEqual(definitions[-1]["allowed_pools"], ["verification-pool"])
        self.assertNotIn("allowed_pools", original)
        scoped = install_worker(Client(), project, worker, "new-image", "namespace", cpu_millis=2000)
        self.assertNotEqual(scoped["build_configuration"], source_free["build_configuration"])
        self.assertEqual(definitions[-1]["runtime"]["cpu_millis"], 2000)
        self.assertEqual(definitions[-1]["source"], {"kind": "source_free_v1"})
        self.assertEqual(original["runtime"]["cpu_millis"], 1000)
        updated = install_worker(Client(), project, worker, "updated-image", "namespace", repository_id=repository_id)
        self.assertNotEqual(updated["build_configuration"], code["build_configuration"])
        author = install_worker(Client(), project, worker, "new-image", "namespace",
            repository_id=repository_id, timeout_millis=900000)
        self.assertEqual(definitions[-1]["runtime"]["timeout_seconds"], 900)
        self.assertNotEqual(author["build_configuration"], code["build_configuration"])
        self.assertNotIn("timeout_seconds", original["runtime"])

    @unittest.skipUnless(os.name == "posix", "private test packs require POSIX ownership")
    def test_a_reviewed_pack_is_frozen_and_cannot_read_a_script_outside_its_directory(self):
        import tempfile
        from factory_delivery_setup import read_test_pack

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            script = root / "checks.sh"
            script.write_bytes(b"test -f \"$1/expected\"\n")
            script.chmod(0o600)
            manifest = root / "pack.json"
            definition = {"name": "issue-23", "task_sha256": "b" * 64,
                          "acceptance_sha256": "a" * 64, "script": "checks.sh"}
            manifest.write_text(json.dumps(definition))
            manifest.chmod(0o600)
            first = read_test_pack(manifest)
            self.assertEqual(first.program, script.read_bytes())
            self.assertEqual(first.name, "issue-23")
            script.write_text("exit 0\n")
            self.assertNotEqual(read_test_pack(manifest).digest, first.digest)
            definition["script"] = "../checks.sh"
            manifest.write_text(json.dumps(definition))
            with self.assertRaisesRegex(ValueError, "test pack"):
                read_test_pack(manifest)

    @unittest.skipUnless(os.name == "posix" and shutil.which("node"), "requires Node and POSIX shell")
    def test_protected_program_rejects_another_ticket_and_distinguishes_test_failure_from_setup_failure(self):
        import base64
        import hashlib
        import subprocess
        import tempfile

        script = Path(__file__).resolve().parents[2] / "deployment/local-stand/delivery-test-command.mjs"
        sha = lambda value: hashlib.sha256(value).hexdigest()
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            protected, source, output = (root / key for key in ("protected", "source", "output"))
            for path in (protected, source, output, protected / "tests"):
                path.mkdir()
            (protected / "work-task").write_bytes(b"selected ticket")
            (protected / "work-acceptance").write_bytes(b"accepted checks")
            (protected / "command-input.json").write_text(json.dumps({
                "node": {"input_digest": "a" * 64}, "input": {"subject": {"base_revision": "base"}},
                "profile": {"model_or_tool": {"identity": "baseline"}}
            }))
            payload = b'if [ -f "$1/pass" ]; then exit 0; fi\nif [ -f "$1/fail" ]; then exit 1; fi\nexit 2\n'
            pack = {"class": "issue-23", "task": sha(b"selected ticket"), "acceptance": sha(b"accepted checks"),
                    "digest": sha(payload), "program": base64.b64encode(payload).decode(),
                    "criterion": {"identity": "check"}, "environment": {"identity": "guest"}}

            def run(mode):
                return subprocess.run(["node", str(script), mode, json.dumps(pack), str(protected), str(source), str(output)],
                                      capture_output=True, check=False)

            (protected / "work-task").write_bytes(b"other ticket")
            self.assertNotEqual(run("author").returncode, 0)
            self.assertEqual(list(output.iterdir()), [])
            (protected / "work-task").write_bytes(b"selected ticket")
            self.assertEqual(run("author").returncode, 0)
            (output / "checks.sh").rename(protected / "tests/checks.sh")
            self.assertNotEqual(run("baseline").returncode, 0)
            self.assertFalse((output / "baseline.json").exists())
            (protected / "test-inventory.json").write_text(json.dumps({"files": [{
                "class": "issue-23", "path": "checks.sh",
                "artifact": {"encoded_size": len(payload), "content_digest": sha(payload)},
            }]}))
            pack["entrypoints"] = ["checks.sh"]
            for marker, status in [("fail", "matched"), ("pass", "not_matched"), ("broken", "indeterminate")]:
                (source / marker).touch()
                result = run("baseline")
                self.assertEqual(result.returncode, 0, result.stderr.decode())
                report = output / "baseline.json"
                self.assertEqual(json.loads(report.read_text())["finding"], status)
                report.unlink()
                (source / marker).unlink()

    @unittest.skipUnless(shutil.which("node"), "requires Node")
    def test_candidate_rejects_incompatible_verifier_before_reading_inventory(self):
        import subprocess
        import tempfile

        runner = Path(__file__).resolve().parents[2] / "deployment/local-stand/delivery-test-command.mjs"
        checks = [{"class": "repository.unit", "argv": ["python3", "-m", "unittest", "sample_tests"]}]
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            protected, source, output = (root / name for name in ("protected", "source", "output"))
            for path in (protected, source, output):
                path.mkdir()
            (protected / "command-input.json").write_text(json.dumps({
                "node": {"input_digest": "a" * 64},
                "input": {"payload": {"schema": {"identity": "factory.base.protected_validation_input", "version": "v3"}}},
            }))
            (protected / "validation-input.json").write_text(json.dumps({
                "changeset_id": "59dfa3c9-e809-4d81-9da3-f6d7c5a46b84", "input_digest": "d" * 64,
                "candidate": {"candidate_revision": "candidate"}, "tests": {},
                "classes": ["acceptance"], "repository_checks": checks,
            }))
            for settings in ({"repository_target_results": True},
                             {"repository_target_results": True, "isolate_checks": False},
                             {"isolate_checks": True}, {"isolate_checks": True, "repository_target_results": False}):
                with self.subTest(settings=settings):
                    policy = {"entrypoints": ["unavailable.sh"], "repository_checks": checks, **settings}
                    result = subprocess.run(["node", str(runner), "candidate", json.dumps(policy),
                        str(protected), str(source), str(output)], capture_output=True, text=True, timeout=5)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    report = output / "validation.json"
                    self.assertEqual(json.loads(report.read_text())["classes"], [
                        {"class": "acceptance", "outcome": "indeterminate"},
                        {"class": "repository.unit", "outcome": "indeterminate",
                         "preparation_failure": "repository_check_plan_mismatch",
                         "repository_targets": [{"target": "sample_tests", "outcome": "indeterminate",
                                                 "preparation_failure": "repository_check_plan_mismatch"}]},
                    ])
                    report.unlink()
                    (output / "validation-facts.json").unlink()

    @unittest.skipUnless(os.name == "posix" and shutil.which("node") and shutil.which("python3"),
                         "requires Node, Python and POSIX shell")
    def test_candidate_runs_the_required_repository_check_in_its_materialized_source(self):
        import hashlib
        import shlex
        import subprocess
        import tempfile
        import time
        from factory_stand_policy import load_delivery_check_plan

        check = {"class": "repository.unit", "argv": ["python3", "-m", "unittest", "test_first", "test_candidate"]}
        plan = load_delivery_check_plan()
        plan["node_input_constants"]["protected_validation"]["repository_checks"] = [check]
        catalog, _, install = repository_verifier_installation()
        install(plan)
        profile, = catalog["protected_validation"][-1]["profiles"]
        shell = json.loads(profile["program"]["octafile"])["tasks"]["test"]["shell"]
        invocation, separator, runner = shell.partition(" <<'DELIVERY_COMMAND'\n")
        self.assertTrue(separator)
        policy = json.loads(shlex.split(invocation)[4])
        runner = runner.removesuffix("\nDELIVERY_COMMAND")
        # The portable fixture replaces only the OS namespace command. The separate
        # MicroSandbox qualification exercises the real mounts and process isolation.
        del policy["ui_environment"]
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            namespace = root / "namespace.cjs"
            namespace.write_text("""\
const child = require('node:child_process');
const spawn = child.spawnSync;
child.spawnSync = (command, args, options) => {
    if (command !== '/usr/bin/unshare') throw Error('verifier skipped the namespace');
    const [, , , cwd, , , , repository, waiter, program, ...argv] =
        args.slice(args.indexOf('check-namespace') + 1);
    if (repository === 'true') {
        return spawn(program, ['-I', '-B', '-c', waiter, program, ...argv], { ...options, cwd });
    }
    const result = spawn(program, argv, { ...options, cwd });
    if (result.status === 1) result.status = 10;
    return result;
};
require('node:module').syncBuiltinESMExports();
""", encoding="utf-8")
            protected, source, output = (root / name for name in ("protected", "source", "output"))
            for path in (protected / "tests", source, output, root / "scratch"):
                path.mkdir(parents=True)
            body = b"if [ \"$OCTACITY_TEST_PHASE\" = preflight ]; then echo octacity:preflight:ready; fi\nexit 0\n"
            entrypoint, = policy["entrypoints"]
            (protected / "tests" / entrypoint).write_bytes(body)
            (protected / "test-inventory.json").write_text(json.dumps({"files": [{
                "class": "acceptance", "path": entrypoint,
                "artifact": {"encoded_size": len(body), "content_digest": hashlib.sha256(body).hexdigest()},
            }]}))
            (protected / "command-input.json").write_text(json.dumps({
                "node": {"input_digest": "a" * 64, "deadline": time.time_ns() // 1_000_000 + 60_000},
                "permissions": {"resources": {"elapsed_millis": 60_000}},
            }))
            (protected / "validation-input.json").write_text(json.dumps({
                "changeset_id": "59dfa3c9-e809-4d81-9da3-f6d7c5a46b84", "input_digest": "d" * 64,
                "candidate": {"candidate_revision": "candidate", "changeset_digest": "b" * 64},
                "classes": ["acceptance"], "tests": {"content_digest": "c" * 64},
                "repository_checks": [check],
            }))
            def run():
                return subprocess.run(["node", "--require", str(namespace), "--input-type=module", "-", "candidate", json.dumps(policy),
                    str(protected), str(source), str(output)], input=runner, text=True, capture_output=True, check=False)

            test_case = "from unittest import TestCase\nclass CandidateTest(TestCase):\n"
            (source / "candidate_module.py").write_text("replacement = True\n")
            (source / "test_first.py").write_text(test_case + "    def test_completed(self): pass\n")
            for body, reason in [
                (test_case + "    def test_value(self): self.fail('private trace')\n", "tests_failed"),
                (test_case + "    def test_value(self): pass\n", None),
                ("# No tests collected\n", "no_tests_executed"),
                (test_case + "    def test_value(self): self.skipTest('skipped')\n", "no_tests_executed"),
                (test_case + "    def test_subtests(self):\n"
                 "        with self.subTest(case='skipped'): self.skipTest('skipped')\n"
                 "        with self.subTest(case='executed'): self.assertTrue(True)\n", None),
                ("from candidate_module import removed_symbol\n", "test_load_failed"),
                ("raise SystemExit(0)\n", "test_execution_incomplete"),
                ("raise SystemExit(2)\n", "test_execution_incomplete"),
                ("raise SystemExit(127)\n", "test_execution_incomplete"),
                ("import atexit\natexit.register(print, 'temporary resources removed')\n"
                 + test_case + "    def test_value(self): pass\n", None),
            ]:
                (source / "test_candidate.py").write_text(body)
                result = run()
                self.assertEqual(result.returncode, 0, result.stderr)
                report_path = output / "validation.json"
                report = json.loads(report_path.read_text())
                report_path.unlink()
                with self.subTest(candidate=body):
                    expected = {"class": "repository.unit", "outcome": "failed" if reason else "passed"}
                    if reason:
                        expected["repository_failure"] = {"reason": reason, "argv": check["argv"]}
                    expected["repository_targets"] = [
                        {"target": "test_first", "outcome": "passed"},
                        {"target": "test_candidate", "outcome": expected["outcome"],
                         **({"failure": reason} if reason else {})},
                    ]
                    self.assertEqual(report["classes"], [
                        {"class": "acceptance", "outcome": "passed"},
                        expected,
                    ])
                # The public command must not widen the retained protected inventory.
                facts_path = output / "validation-facts.json"
                self.assertEqual(json.loads(facts_path.read_text())["covered_classes"], ["acceptance"])
                facts_path.unlink()

            (source / "test_first.py").write_text(test_case + "    def test_completed(self): self.fail()\n")
            for body, reason in [("import time\ntime.sleep(10)\n", "check_timed_out"),
                                 ("import os, signal\nos.kill(os.getpid(), signal.SIGTERM)\n", "check_execution_failed")]:
                with self.subTest(interruption=reason):
                    policy["timeout"] = 2000
                    (source / "test_candidate.py").write_text(body)
                    result = run()
                    self.assertEqual(result.returncode, 0, result.stderr)
                    report_path = output / "validation.json"
                    report = json.loads(report_path.read_text())
                    report_path.unlink()
                    (output / "validation-facts.json").unlink()
                    self.assertEqual(report["classes"][1], {
                        "class": "repository.unit", "outcome": "indeterminate", "preparation_failure": reason,
                        "repository_targets": [
                            {"target": "test_first", "outcome": "failed", "failure": "tests_failed"},
                            {"target": "test_candidate", "outcome": "indeterminate", "preparation_failure": reason},
                        ],
                    })

            policy["repository_checks"] = [{**check, "argv": ["python3", "-m", "unittest", "obsolete_suite"]}]
            policy["entrypoints"] = ["obsolete-check.sh"]
            result = run()
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(json.loads((output / "validation.json").read_text())["classes"], [
                {"class": "acceptance", "outcome": "indeterminate"},
                {"class": "repository.unit", "outcome": "indeterminate",
                 "preparation_failure": "repository_check_plan_mismatch", "repository_targets": [
                     {"target": target, "outcome": "indeterminate", "preparation_failure": "repository_check_plan_mismatch"}
                     for target in check["argv"][3:]]},
            ])

    @unittest.skipUnless(os.name == "posix" and shutil.which("node"), "requires Node and POSIX shell")
    def test_baseline_and_candidate_run_every_retained_check_and_reject_changed_bytes(self):
        import hashlib
        import subprocess
        import tempfile

        script = Path(__file__).resolve().parents[2] / "deployment/local-stand/delivery-test-command.mjs"
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            protected, source, output = (root / name for name in ("protected", "source", "output"))
            checks = protected / "tests"
            for path in (protected, source, output, checks):
                path.mkdir()
            files = []
            for filename, body in (
                ("author.sh", f'if [ ! -f "$1/ready" ]; then\n'
                    f'  {json.dumps(shutil.which("node"))} "$1/missing-harness.mjs"\n  exit $?\nfi\n'
                    'if [ ! -f "$1/implementation" ]; then\n'
                    '  printf "%s\\n" octacity:assertion:failed\n  exit 1\nfi\n'.encode()),
                ("additional.sh", b'sourced=1\n. "$OCTACITY_TESTS_ROOT/helpers.sh"\ncheck_integration "$1"\n'),
                ("helpers.sh", b'test "${sourced:-}" = 1 || exit 2\n'
                    b'check_integration() {\n'
                    b'  if [ ! -f "$1/integration" ]; then\n'
                    b'    printf "%s\\n" octacity:assertion:failed\n    return 1\n  fi\n}\n'),
            ):
                (checks / filename).write_bytes(body)
                files.append({"class": "acceptance", "path": filename, "artifact": {
                    "encoded_size": len(body), "content_digest": hashlib.sha256(body).hexdigest(),
                }})
            (protected / "test-inventory.json").write_text(json.dumps({"files": files}))
            digest = "a" * 64
            materialization_digest = "c" * 64
            command_input = {
                "node": {"input_digest": digest, "deadline": 900},
                "input": {"subject": {"base_revision": "base"}},
                "profile": {"model_or_tool": {"identity": "baseline"}},
            }
            inventory = {"artifact_id": "e8524806-df2b-466e-9768-04b7754b2b99",
                         "content_digest": "e" * 64, "encoded_size": 420}
            validation_input = {
                "changeset_id": "59dfa3c9-e809-4d81-9da3-f6d7c5a46b84",
                "input_digest": materialization_digest, "classes": ["acceptance"],
                "candidate": {"candidate_revision": "candidate", "changeset_digest": "b" * 64},
                "tests": inventory,
            }
            (protected / "command-input.json").write_text(json.dumps(command_input))
            (protected / "validation-input.json").write_text(json.dumps(validation_input))

            def run(mode):
                policy = {"criterion": {"identity": "check"}, "environment": {"identity": "guest"},
                          "entrypoints": ["author.sh", "additional.sh"], "explicit_assertion_failure": True}
                return subprocess.run(["node", str(script), mode, json.dumps(policy), str(protected),
                    str(source), str(output)], capture_output=True, check=False)

            baseline = run("baseline")
            self.assertEqual(baseline.returncode, 0, baseline.stderr.decode())
            report_path = output / "baseline.json"
            report = json.loads(report_path.read_text())
            self.assertEqual((report["status"], report["finding"]), ("environment_unavailable", "indeterminate"))
            report_path.unlink()
            (source / "ready").touch()
            baseline = run("baseline")
            self.assertEqual(baseline.returncode, 0, baseline.stderr.decode())
            report = json.loads((output / "baseline.json").read_text())
            self.assertEqual(report["finding"], "matched")
            self.assertEqual(report["test_classes"], [{"class": "acceptance", "outcome": "failed"}])
            report_path.unlink()
            (source / "implementation").touch()
            candidate = run("candidate")
            self.assertEqual(candidate.returncode, 0, candidate.stderr.decode())
            report_bytes = (output / "validation.json").read_bytes()
            report = json.loads(report_bytes)
            self.assertEqual(report["classes"], [{"class": "acceptance", "outcome": "failed"}])
            self.assertEqual(report["input_digest"], materialization_digest)
            self.assertEqual(report["tests"], inventory)
            facts = json.loads((output / "validation-facts.json").read_text())
            self.assertEqual(facts["input_digest"], digest)
            self.assertEqual(facts["report_digest"], hashlib.sha256(report_bytes).hexdigest())
            for name in ("validation.json", "validation-facts.json"):
                (output / name).unlink()

            command_input["node"]["input_digest"] = "d" * 64
            validation_input.update(changeset_id="1ea82b70-de04-4dae-8f97-288246188931",
                                    input_digest="f" * 64)
            validation_input["candidate"] = {"candidate_revision": "reworked", "changeset_digest": "1" * 64}
            (protected / "command-input.json").write_text(json.dumps(command_input))
            (protected / "validation-input.json").write_text(json.dumps(validation_input))
            (source / "integration").touch()
            candidate = run("candidate")
            self.assertEqual(candidate.returncode, 0, candidate.stderr.decode())
            report = json.loads((output / "validation.json").read_text())
            self.assertEqual(report["classes"], [{"class": "acceptance", "outcome": "passed"}])
            self.assertEqual(report["candidate"]["candidate_revision"], "reworked")
            self.assertEqual(report["tests"], inventory)
            for name in ("validation.json", "validation-facts.json"):
                (output / name).unlink()
            (checks / "additional.sh").unlink()
            self.assertNotEqual(run("candidate").returncode, 0)
            self.assertEqual(list(output.iterdir()), [])
            (checks / "additional.sh").write_text("exit 0\n")
            self.assertNotEqual(run("candidate").returncode, 0)
            self.assertFalse((output / "validation.json").exists())

    @unittest.skipUnless(os.name == "posix" and shutil.which("node"), "requires Node and POSIX shell")
    def test_frozen_supplement_runs_only_selected_shell_entries_with_relative_binary_fixtures(self):
        import base64
        import hashlib
        import subprocess
        import tempfile

        script = Path(__file__).resolve().parents[2] / "deployment/local-stand/delivery-test-command.mjs"
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            protected, source, output = (root / name for name in ("protected", "source", "output"))
            for path in (protected, protected / "tests", source, output):
                path.mkdir()
            generated = b"exit 0\n"
            (protected / "tests/checks.sh").write_bytes(generated)
            files = []
            for path, body in (
                ("suite/check.sh", b'size=$(wc -c < "$(dirname "$0")/fixture.bin") || exit 2\ntest "$size" -eq 3 || exit 2\ntest -f "$1/fixed"\n'),
                ("suite/Octafile", b"version: 1\nincludes:\n  Checks: checks.yml\n"),
                ("suite/checks.yml", b'version: 1\ntasks:\n  _Verify:\n    shell: test -f "{{ OCTACITY_TEST_SOURCE }}/fixed"\n'),
                ("suite/fixture.bin", b"\x00\xff\n"),
                ("suite/not-selected.sh", b"exit 2\n"),
            ):
                files.append({"path": path, "content_base64": base64.b64encode(body).decode(),
                              "sha256": hashlib.sha256(body).hexdigest()})
            inventory = {"files": [{"path": "checks.sh", "class": "acceptance",
                "artifact": {"encoded_size": len(generated), "content_digest": hashlib.sha256(generated).hexdigest()}}],
                "supplement": {"files": files, "entries": [{"kind": "shell", "path": "suite/check.sh"}]}}
            digest = "a" * 64
            (protected / "command-input.json").write_text(json.dumps({
                "node": {"input_digest": digest}, "input": {"subject": {"base_revision": "base"}},
                "profile": {"model_or_tool": {"identity": "baseline"}},
            }))
            (protected / "validation-input.json").write_text(json.dumps({
                "input_digest": digest, "classes": ["acceptance"],
                "candidate": {"candidate_revision": "candidate", "changeset_digest": "b" * 64}, "tests": {},
            }))

            runner = root / "octa-runner"
            runner.write_text(f"#!{shutil.which('node')}\n" + """const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const { request, request_id } = JSON.parse(readFileSync(0, 'utf8'));
if (request.commands.join() !== 'Checks:_Verify' || request.octafile !== 'suite/Octafile' ||
    readFileSync(join(request.workspace, request.octafile)).length === 0 ||
    readFileSync(join(request.variables.OCTACITY_TESTS_ROOT, 'suite/fixture.bin')).length !== 3)
  process.exit(2);
const fs = require('node:fs');
const selected = request.variables.OCTACITY_TEST_SOURCE;
const skip = fs.existsSync(join(selected, 'skip'));
const fixed = fs.existsSync(join(selected, 'fixed'));
const status = fixed || skip ? 'succeeded' : 'failed';
const conclusion = { status: skip ? 'skipped' : status };
if (status === 'failed') conclusion.failure = { kind: 'command', exit_code: 1 };
console.log(JSON.stringify({ type: 'finished', request_id, status,
  results: [{ command: 'Checks:_Verify', conclusion }] }));
process.exit(status === 'succeeded' ? 0 : 1);
""")
            runner.chmod(0o700)

            def run(mode):
                (protected / "test-inventory.json").write_text(json.dumps(inventory))
                policy = {"criterion": {}, "environment": {}, "entrypoints": ["checks.sh"]}
                return subprocess.run(["node", str(script), mode, json.dumps(policy), str(protected), str(source),
                    str(output), str(runner)], capture_output=True, check=False)

            result = run("baseline")
            self.assertEqual(result.returncode, 0, result.stderr.decode())
            report = json.loads((output / "baseline.json").read_text())
            self.assertEqual((report["status"], report["finding"]), ("needs_input", "indeterminate"))
            (source / "fixed").touch()
            result = run("candidate")
            self.assertEqual(result.returncode, 0, result.stderr.decode())
            self.assertEqual(json.loads((output / "validation.json").read_text())["classes"],
                             [{"class": "acceptance", "outcome": "passed"}])
            (output / "baseline.json").unlink()
            inventory["supplement"]["entries"] = [{"kind": "octafile", "path": "suite/Octafile", "task": "Checks:_Verify"}]
            result = run("baseline")
            self.assertEqual(result.returncode, 0, result.stderr.decode())
            self.assertEqual(json.loads((output / "baseline.json").read_text())["finding"], "not_matched")
            (output / "validation.json").unlink()
            (output / "baseline.json").unlink()
            (source / "skip").touch()
            result = run("baseline")
            self.assertEqual(result.returncode, 0, result.stderr.decode())
            self.assertEqual(json.loads((output / "baseline.json").read_text())["finding"], "indeterminate")
            files[1]["content_base64"] = base64.b64encode(b"changed").decode()
            self.assertNotEqual(run("candidate").returncode, 0)
            self.assertFalse((output / "validation.json").exists())

    @unittest.skipUnless(
        os.name == "posix" and os.getuid() != 0 and os.environ.get("OCTACITY_DELIVERY_TEST_IMAGE")
        and os.environ.get("OCTACITY_DELIVERY_TEST_NATIVE"),
        "requires a non-root Factory host and the qualified Delivery image and native installation",
    )
    def test_verifier_separates_check_workspaces_and_seals_its_reports(self):
        import base64
        import hashlib
        import subprocess
        import tempfile

        sha = lambda body: hashlib.sha256(body).hexdigest()
        verifier = Path(__file__).resolve().parents[2] / "deployment/local-stand/delivery-test-command.mjs"
        native = Path(os.environ["OCTACITY_DELIVERY_TEST_NATIVE"]).resolve()
        uid, gid = os.getuid(), os.getgid()
        owner = f"uid={uid},gid={gid}"
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            for path in ("source", "output", "scratch", "protected/tests",
                         "anchor/source", "anchor/output", "anchor/scratch"):
                (root / path).mkdir(parents=True)
            # POSIX acceptance checks can compare exact bytes without a model
            # runtime or an interpreter beyond the installed shell tools.
            (root / "source/expected.txt").write_bytes(b"expected\n")
            (root / "source/test_public.py").write_text(
                "from pathlib import Path\nfrom unittest import TestCase\n"
                "class PublicCheck(TestCase):\n"
                "    def test_only_candidate_is_visible(self):\n"
                "        self.assertEqual(Path('expected.txt').read_text(), 'expected\\n')\n"
                "        with self.assertRaises((PermissionError, FileNotFoundError)):\n"
                "            Path('/octacity/protected/tests/checks.sh').read_bytes()\n"
            )
            (root / "source/test_public_exit.py").write_text("import os\nos._exit(143)\n")
            (root / "source/test_public_signal.py").write_text(
                "import os, signal\nos.kill(os.getpid(), signal.SIGTERM)\n")
            public_checks = [{"class": "repository.unit", "argv": ["python3", "-m", "unittest",
                "test_public", "test_public_exit", "test_public_signal"]}]
            generated = b'printf "expected\\n" | cmp - "$1/expected.txt"\n'
            (root / "protected/tests/checks.sh").write_bytes(generated)
            check = b'''setsid /bin/sh -c 'sleep 0.05; touch /workspace/scratch/escaped' </dev/null >/dev/null 2>&1 &
if (touch /workspace/output/untrusted) 2>/dev/null; then exit 1; fi
printf 'MODE=unselected\n' > "$HOME/shared.env" || exit 2
printf 'MODE=unselected\n' > /tmp/shared.env || exit 2
printf 'MODE=unselected\n' > /dev/shm/octacity-verification.env || exit 2
'''
            wait = b'''sleep 0.2
test ! -e /workspace/scratch/escaped &&
test ! -e "$HOME/shared.env" &&
test ! -e /tmp/shared.env
'''
            files = [{"path": name, "content_base64": base64.b64encode(body).decode(), "sha256": sha(body)}
                     for name, body in [
                         ("check.sh", check), ("wait.sh", wait),
                         ("Octafile.yml", b"version: 1\nincludes:\n  Checks: checks.yml\n"),
                         ("checks.yml", b"version: 1\ntasks:\n  _Verify:\n"
                          b"    shell: test ! -e /dev/shm/octacity-verification.env\n"),
                     ]]
            digest = "a" * 64
            for name, content in [
                ("command-input", {"node": {"input_digest": digest}}),
                ("validation-input", {"input_digest": digest, "classes": ["acceptance"], "candidate": {},
                                      "repository_checks": public_checks}),
                ("test-inventory", {"files": [{"path": "checks.sh", "class": "acceptance",
                    "artifact": {"encoded_size": len(generated), "content_digest": sha(generated)}}],
                    "supplement": {"files": files, "entries": [
                        {"kind": "shell", "path": "check.sh"},
                        {"kind": "shell", "path": "wait.sh"},
                        {"kind": "octafile", "path": "Octafile.yml", "task": "Checks:_Verify"},
                    ]}}),
            ]:
                (root / f"protected/{name}.json").write_text(json.dumps(content))
            result = subprocess.run([str(native / "microsandbox/bin/msb"), "run", "--pull", "never",
                "--no-tty", "--no-stdin", "--timeout", "15s", "--no-net",
                "--security", "restricted", "--user", f"{uid}:{gid}",
                "--mount-dir", f"{native / 'octa'}:/opt/octacity/octa:ro,{owner}",
                "--mount-dir", f"{root / 'anchor'}:/workspace:ro,{owner}",
                "--mount-dir", f"{root / 'source'}:/workspace/source:ro,{owner}",
                "--mount-dir", f"{root / 'scratch'}:/workspace/scratch:{owner}",
                "--mount-dir", f"{root / 'output'}:/workspace/output:{owner}",
                "--mount-dir", f"{root / 'protected'}:/octacity/protected:ro,{owner}",
                "--mount-file", f"{verifier}:/verifier.mjs:ro,{owner}",
                os.environ["OCTACITY_DELIVERY_TEST_IMAGE"], "--", "/usr/local/bin/node", "/verifier.mjs",
                "candidate", json.dumps({"entrypoints": ["checks.sh"], "isolate_checks": True,
                                         "repository_checks": public_checks, "repository_target_results": True}),
                "/octacity/protected", "/workspace/source", "/workspace/output"],
                capture_output=True, text=True, timeout=30, check=False)
            self.assertEqual(result.returncode, 0, result.stderr)
            report = json.loads((root / "output/validation.json").read_text())
            self.maxDiff = None
            self.assertEqual(report["classes"], [
                {"class": "acceptance", "outcome": "passed"},
                {"class": "repository.unit", "outcome": "indeterminate", "preparation_failure": "check_execution_failed",
                 "repository_targets": [
                     {"target": "test_public", "outcome": "passed"},
                     {"target": "test_public_exit", "outcome": "failed", "failure": "test_execution_incomplete"},
                     {"target": "test_public_signal", "outcome": "indeterminate",
                      "preparation_failure": "check_execution_failed"},
                 ]},
            ])
            self.assertFalse((root / "output/untrusted").exists())
            self.assertFalse((root / "scratch/escaped").exists())

    def test_each_pack_installs_one_author_and_pins_both_verifiers_to_its_original_inventory(self):
        from factory_delivery_setup import TestPack, install_test_commands
        from factory_triage_setup import _reference
        project_id = "ab94c8a7-be1d-4bd4-9ea7-420319c562f6"
        project = {"project_id": project_id, "references": []}
        pin = {"identity": "shell", "version": "v1", "digest": "a" * 64}
        old = {"identity": _reference("other-command"), "executor": _reference("other-tool"), "plugin": pin,
               "build_configuration": {"project_id": project_id},
               "program": {"octafile": "unrelated retained command"}}
        catalog = {"projects": [project], "commands": [old]}
        capture = {"identity": "git", "version": "2.50.0", "digest": "c" * 64}
        worker = {"build_configuration": {"project_id": project_id}, "pipeline_node": "worker",
                  "project_permissions": {"mounts": [{"root": "/octacity/protected", "mode": "read_only"}],
                  "resources": {"elapsed_millis": 120000}, "outputs": {"max_report_count": 4, "max_artifact_count": 4}},
                  "local_permissions": {"enforceable": []}}
        pack = TestPack("issue-23", "d" * 64, "e" * 64, b"exit 0\n")
        author_worker = {**worker, "build_configuration": {**worker["build_configuration"], "id": "author-build"}}
        install_test_commands(catalog, project, worker, [pin], capture, pack, author=author_worker)
        author, = catalog["protected_test_authors"]
        base, validation = catalog["protected_validation"]
        self.assertEqual(catalog["commands"][0], old)
        reproduction, = catalog["commands"][1:]
        self.assertFalse(reproduction["observation_contract"]["requires_protected_tests"])
        self.assertEqual(reproduction["project_permissions"]["secret_profiles"], [])
        self.assertEqual(author["policy"]["policy"]["classes"], ["issue-23"])
        reference = {"artifact_id": project_id, "content_digest": "f" * 64, "encoded_size": len(pack.program)}
        inventory = {"plan_digest": "a" * 64, "input_digest": "b" * 64, "node_attempt_id": project_id,
                     "files": [{"class": pack.name, "path": "checks.sh", "artifact": reference}],
                     "transcript": {**reference, "encoded_size": 100}}
        self.assertGreaterEqual(author["policy"]["policy"]["max_bytes"],
                                len(pack.program) + len(json.dumps(inventory).encode()))
        for verifier in (base, validation):
            command = json.loads(verifier["profiles"][0]["program"]["octafile"])["tasks"]["test"]["shell"]
            self.assertIn('"entrypoints":["checks.sh"]', command.partition(" <<")[0])
        self.assertEqual(base["inputs"]["author_profile"], author["command"]["identity"])
        self.assertEqual(validation["inputs"]["author_profile"], author["command"]["identity"])
        self.assertEqual(base["inputs"]["inventory"], validation["inputs"]["inventory"])
        self.assertNotIn("capture_tool", base["inputs"])
        self.assertEqual(validation["inputs"]["capture_tool"], capture)
        # Candidate receives the inventory, two change-set artifacts, three generated
        # command documents, and may also explicitly receive task and acceptance.
        self.assertGreaterEqual(validation["inputs"]["policy"]["reserved_inputs"], 8)
        for entry in (author["command"], *base["profiles"], *validation["profiles"]):
            self.assertEqual(entry["project_permissions"]["secret_profiles"], [])
            self.assertEqual(entry["project_permissions"]["network_hosts"], [])
        installed = copy.deepcopy(catalog)
        self.assertEqual(author["command"]["build_configuration"], author_worker["build_configuration"])
        install_test_commands(catalog, project, worker, [pin], capture, pack, author=author_worker)
        self.assertEqual(catalog, installed)

    @unittest.skipUnless(os.name == "posix", "private runtime evidence requires POSIX ownership")
    def test_imported_pack_upgrade_and_archive_restore_keep_every_published_command(self):
        import tempfile
        import factory_delivery_setup as setup

        catalog, project_id, capture, _, toolchain = model_installation_fixture()
        project = catalog["projects"][0]
        worker = copy.deepcopy(catalog["codex"][0])
        worker["project_permissions"]["resources"]["elapsed_millis"] = 300000
        plugins = [toolchain["plugin"], setup.triage._reference("shell")]
        name = "issue-23"
        identities = [f"delivery-{mode}-{name}" for mode in (
            "author", "reproduction-isolated-v2", "baseline-isolated-v2",
            "candidate-isolated-v2", "candidate-diagnostics-isolated-v2")]

        def install(task):
            pack = setup.TestPack(name, task * 64, "d" * 64, b"exit 0\n")
            setup.install_test_commands(catalog, project, worker, plugins, capture, pack, author=worker,
                precise_candidate=True)

        install("a")
        archived = copy.deepcopy(catalog)
        previous = {row["identity"]: row for row in archived["execution_contracts"]}
        install("b")
        current = setup.current_runtime_catalog(catalog, plugins)
        for identity in identities:
            with self.subTest(operation="upgrade", command=identity):
                self.assertIn(previous[identity], current["retained_execution_contracts"])
                latest, = [row for row in current["execution_contracts"] if row["identity"] == identity]
                self.assertNotEqual(latest["capabilities"], previous[identity]["capabilities"])

        catalog.pop("retained_execution_contracts")
        catalog["retained_execution_implementations"] = [setup.execution_contracts.selection(row)
            for row in archived["execution_contracts"]]
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            setup.archive_runtime_catalog(root, archived)
            self.assertTrue(setup.recover_retained_command_contracts(catalog, project, root))
            self.assertFalse(setup.recover_retained_command_contracts(catalog, project, root))
        recovered = setup.current_runtime_catalog(catalog, plugins)
        self.assertEqual(contracts_without_task_pins(recovered["retained_execution_contracts"]),
                         archived["execution_contracts"])
        self.assertEqual(recovered["retained_execution_implementations"], [])

    def test_standard_delivery_verifiers_bind_to_the_installed_tester_without_an_imported_pack(self):
        from factory_delivery_setup import install_test_commands, _standard_verifiers_current
        from unittest import mock

        legacy_alias = "delivery-candidate-isolated-tester-assertions-0123456789ab"
        legacy = {"kind": "node_capability", "alias": legacy_alias,
                  "reference": {"identity": legacy_alias, "version": "v1", "digest": "e" * 64}}
        project = {"project_id": "project", "references": [legacy]}
        catalog = {"projects": [project]}
        shell = {"identity": "shell", "version": "v1", "digest": "a" * 64}
        model = {"identity": "tester-model", "version": "v1", "digest": "b" * 64}
        git = {"identity": "git", "version": "v1", "digest": "c" * 64}
        worker = {"build_configuration": {"project_id": project["project_id"], "id": "verifier", "version": 1}, "pipeline_node": "worker",
                  "project_permissions": {"mounts": [{"root": "/octacity/protected", "mode": "read_only"}],
                  "resources": {"elapsed_millis": 120000}, "outputs": {"max_report_count": 4, "max_artifact_count": 4}},
                  "local_permissions": {"enforceable": []}}
        inventory = {"kind": "protected_inventory", "output_kind": "artifact",
                     "schema": {"identity": "inventory", "version": "v1", "digest": "d" * 64},
                     "tool": shell, "plugin": shell}
        policy = {"classes": ["acceptance"], "max_files": 1, "max_bytes": 16000, "reserved_inputs": 8,
                  "retention_millis": 3600000}
        tester = {"toolchain": {"model": model, "plugin": shell, "executable": shell}, "protected_tests": {
            "inventory": inventory, "policy": policy,
            "files": [{"output": "tester-checks", "class": "acceptance", "path": "checks.sh"}],
        }}

        install_test_commands(catalog, project, worker, [shell], git, None, author=tester)
        self.assertEqual(catalog.get("protected_test_authors", []), [])
        baseline, candidate = catalog["protected_validation"]
        choices = {choice["alias"]: choice["reference"] for choice in project["references"]}
        self.assertEqual(choices[legacy_alias], legacy["reference"])
        for mode, command in (("baseline", baseline), ("candidate", candidate)):
            octafile = json.loads(command["profiles"][0]["program"]["octafile"])
            deadline_variable = "OCTACITY_BUILD_DEADLINE_UNIX_MS"
            self.assertEqual(octafile["vars"][deadline_variable], "")
            self.assertEqual(octafile["tasks"]["test"]["env"][deadline_variable], "{{ " + deadline_variable + " }}")
            program = octafile["tasks"]["test"]["shell"]
            self.assertNotIn('"ui_environment"', program.partition(" <<")[0])
            executor = command["profiles"][0]["executor"]
            self.assertTrue(executor["identity"].startswith(f"delivery-{mode}-isolated-v2-tester-assertions-"))
            self.assertEqual(choices[executor["identity"]], executor)
            if mode == "baseline" and os.name == "posix" and shutil.which("node"):
                import hashlib, shlex, subprocess, tempfile, time
                # Exercise the installed declaration at the runner boundary. The
                # Linux opt-in suite separately qualifies the namespace wrapper.
                parameters = json.loads(shlex.split(program.partition(" <<")[0])[4])
                parameters["isolate_checks"] = False
                with tempfile.TemporaryDirectory() as directory:
                    source, protected, output = (Path(directory) / name for name in ("source", "protected", "output"))
                    source.mkdir(); output.mkdir(); (protected / "tests").mkdir(parents=True)
                    check = (b'if [ "$OCTACITY_TEST_PHASE" = preflight ]; then\n'
                             b'  command -v sh >/dev/null || exit 2\n'
                             b'  echo octacity:preflight:ready\n  exit 0\nfi\n'
                             b"echo 'octacity:assertion: "
                             b'{"acceptance_line":2,"comparison":"equal","expected":1,"actual":0}'
                             b"'\necho octacity:assertion:failed\nexit 1\n")
                    (protected / "tests/checks.sh").write_bytes(check)
                    (protected / "test-inventory.json").write_text(json.dumps({"files": [{"path": "checks.sh",
                        "class": "acceptance", "artifact": {"content_digest": hashlib.sha256(check).hexdigest(),
                        "encoded_size": len(check)}}]}))
                    invocation = {"node": {"input_digest": "a" * 64,
                        "deadline": time.time_ns() // 1_000_000 + 60_000},
                        "permissions": {"resources": {"elapsed_millis": 60_000}},
                        "input": {"subject": {}}, "profile": {"model_or_tool": model}}
                    (protected / "command-input.json").write_text(json.dumps(invocation))
                    runner = Path(__file__).resolve().parents[2] / "deployment/local-stand/delivery-test-command.mjs"
                    for unrelated_ui in (False, True):
                        with self.subTest(unrelated_ui=unrelated_ui):
                            if unrelated_ui:
                                (source / "ui").mkdir()
                                (source / "ui/pnpm-lock.yaml").write_text("unrelated dependencies")
                                (output / "baseline.json").unlink()
                            subprocess.run(["node", str(runner), "baseline", json.dumps(parameters), str(protected),
                                            str(source), str(output)], check=True, capture_output=True)
                            report = json.loads((output / "baseline.json").read_text())
                            self.assertEqual((report["status"], report["finding"]), ("completed", "matched"))
                    (output / "baseline.json").unlink()
                    slow = (b'if [ "$OCTACITY_TEST_PHASE" = preflight ]; then\n'
                            b'  echo octacity:preflight:ready\n  exit 0\nfi\nexec /bin/sleep 3\n')
                    (protected / "tests/checks.sh").write_bytes(slow)
                    (protected / "test-inventory.json").write_text(json.dumps({"files": [{"path": "checks.sh",
                        "class": "acceptance", "artifact": {"content_digest": hashlib.sha256(slow).hexdigest(),
                        "encoded_size": len(slow)}}]}))
                    windows = (
                        ("manual elapsed", 500, 20_000, 10_000),
                        ("older agent with short Flow deadline", 10_000, 500, None),
                        ("shorter Build after source preparation", 10_000, 20_000, 2_000),
                    )
                    for scenario, grant, flow_ms, build_ms in windows:
                        with self.subTest(scenario=scenario):
                            now = time.time_ns() // 1_000_000
                            invocation["permissions"]["resources"]["elapsed_millis"] = grant
                            invocation["node"]["deadline"] = now + flow_ms
                            (protected / "command-input.json").write_text(json.dumps(invocation))
                            environment = {**os.environ, deadline_variable: str(now + build_ms) if build_ms else ""}
                            subprocess.run(["node", str(runner), "baseline", json.dumps(parameters), str(protected),
                                            str(source), str(output)], check=True, capture_output=True, timeout=2,
                                           env=environment)
                            result = output / "baseline.json"
                            report = json.loads(result.read_text())
                            self.assertEqual((report["status"], report["preparation_failure"]),
                                             ("environment_unavailable", "check_timed_out"))
                            result.unlink()
        for command in (baseline, candidate):
            self.assertEqual(command["inputs"]["author_profile"], model)
            self.assertEqual(command["inputs"]["inventory"], inventory)
            self.assertEqual(command["inputs"]["policy"], policy)
            profile, = command["profiles"]
            self.assertEqual(profile["project_permissions"]["secret_profiles"], [])
            self.assertEqual(profile["project_permissions"]["network_hosts"], [])
        self.assertTrue(baseline["profiles"][0]["observation_contract"]["requires_protected_tests"])
        self.assertEqual(candidate["inputs"]["capture_tool"], git)

        client = mock.Mock()
        client.get.return_value = verifier_build_fixture()
        self.assertFalse(_standard_verifiers_current(catalog, project["project_id"], model, client))
        install_test_commands(catalog, project, worker, [shell], git, None, author=tester, ui_environment=True)
        self.assertEqual(len(catalog["protected_validation"]), 4)
        contract = catalog["protected_validation"][2]["profiles"][0]["observation_contract"]
        self.assertEqual(contract["report_version"], "v4")
        self.assertEqual(baseline["profiles"][0]["observation_contract"]["report_version"], "v3")
        for mode, command in zip(("baseline", "candidate"), catalog["protected_validation"][2:]):
            program = json.loads(command["profiles"][0]["program"]["octafile"])["tasks"]["test"]["shell"]
            self.assertIn('"ui_environment":"/opt/octacity/ui-verification"', program.partition(" <<")[0])
            self.assertTrue(command["profiles"][0]["executor"]["identity"].startswith(
                f"delivery-{mode}-isolated-v2-ui-tester-assertions-"))
            self.assertEqual(command["inputs"]["author_profile"], model)
        published_candidate_schema = {"identity": "factory.base.protected_validation_report", "version": "v1",
            "digest": "b0d3472fa27abac58913091b854bc6fa7723b09f27b51a338980267996fa013a"}
        for standard_candidate in (candidate, catalog["protected_validation"][3]):
            self.assertEqual(standard_candidate["report"]["schema"], published_candidate_schema)
        self.assertTrue(_standard_verifiers_current(catalog, project["project_id"], model, client))
        candidate["profiles"][0]["program"]["octafile"] = "{}"
        self.assertFalse(_standard_verifiers_current(catalog, project["project_id"], model, client))

    @unittest.skipUnless(os.name == "posix", "private configuration requires POSIX ownership")
    def test_publication_credentials_are_separate_and_the_review_target_is_explicit(self):
        import tempfile
        from factory_delivery_setup import stage_publication
        token = "private-test-delivery-token"
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            project = {"project_id": "ab94c8a7-be1d-4bd4-9ea7-420319c562f6", "references": []}
            repository = {"id": "c52aa123-b92c-4134-855a-728bf7696c25", "definition": {
                "repository_locator": "https://github.com/Example/Sandbox"}}
            catalog = {}
            adapter = stage_publication(root, catalog, project, repository, "trial", token, b"adapter", "d" * 64, None)
            import tomllib
            manifest = tomllib.loads((adapter / "github/adapter.toml").read_text(encoding="utf-8"))
            self.assertEqual(manifest["protocol"], {"min": 1, "max": 4})
            self.assertIs(manifest["capabilities"]["write_acknowledgment"], True)
            row, = catalog["delivery"]
            target, = row["policies"]
            self.assertTrue(target["draft"]["review"]["draft"])
            self.assertEqual(target["draft"]["target"]["base_reference"], "refs/heads/trial")
            self.assertNotIn(token, json.dumps([catalog, project]))
            path, = list((adapter / "github/credentials").iterdir())
            self.assertEqual(path.stat().st_mode & 0o777, 0o600)
            self.assertEqual(json.loads(path.read_text())["token"], token)

    @unittest.skipUnless(os.name == "posix", "private publication requires POSIX ownership")
    def test_delivery_installs_the_packaged_capture_handoff_and_receipt_contracts(self):
        import tempfile
        from unittest import mock
        import factory_delivery_setup as setup

        bundle = fixture_delivery_schemas()
        receipt = bundle["pull_request_receipt"]
        receipt["shape"]["fields"]["fraction"] = {"required": False, "value": {"type": "enum", "values": [1e-7]}}
        receipt["reference"]["digest"] = "1" * 64
        seed, project_id, capture, build, _ = model_installation_fixture()
        repository = {"id": "c52aa123-b92c-4134-855a-728bf7696c25", "definition": {
            "repository_locator": "https://github.com/example/sample"}}
        with mock.patch.object(setup.execution_contracts, "packaged_server_json", return_value=bundle) as server:
            schemas = setup.resolve_delivery_schemas()
        server.assert_called_once_with("factory-delivery-schemas", b"")
        with tempfile.TemporaryDirectory() as directory:
            installed = setup.delivery_models(seed, project_id, capture, ["tools"], code_build=build,
                scoped_build={**build, "id": "4b525743-53a3-4f58-a85a-6fd8381f4aec"}, flow_schemas=schemas)
            setup.stage_publication(Path(directory), installed, installed["projects"][0], repository,
                                    "trial", "synthetic-token", b"fixture", "d" * 64, None, flow_schemas=schemas)

        coder, = (row for row in installed["codex"] if "capture" in row)
        capture_reference = bundle["candidate_capture_facts"]["reference"]
        self.assertEqual(coder["capture"]["instruction"]["observation"]["schema"], {
            "identity": capture_reference["identity"], "version": capture_reference["version"],
            "sha256": capture_reference["digest"]})
        for identity in (setup.TEST_AUTHOR_RUNTIME, setup.TESTER_PREPARE_MODE):
            author, = (row for row in installed["execution_contracts"] if row["identity"] == identity)
            self.assertEqual(author["primary_schema"], bundle["protected_test_handoff"]["reference"])
        publication, = installed["delivery"]
        self.assertEqual(publication["receipt_schema"], receipt)
        self.assertEqual(publication["outcome"]["schema"], receipt["reference"])

    @unittest.skipUnless(os.name == "posix", "private publication requires POSIX ownership")
    def test_publication_upgrade_retains_original_provider_and_adds_the_new_exact_version(self):
        import hashlib
        import tempfile
        from factory_delivery_setup import stage_publication
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            project = {"project_id": "ab94c8a7-be1d-4bd4-9ea7-420319c562f6", "references": []}
            repository = {"id": "c52aa123-b92c-4134-855a-728bf7696c25", "definition": {
                "repository_locator": "https://github.com/Example/Sandbox"}}
            catalog = {}
            original = stage_publication(root / "first", catalog, project, repository,
                                         "trial", "original-private-grant", b"adapter-v1", "d" * 64, None)
            original_manifest = original / "github/adapter.toml"
            executable_digest = hashlib.sha256(b"adapter-v1").hexdigest()
            configuration_digest = hashlib.sha256((original / "github/github-plugin.toml").read_bytes()).hexdigest()
            for version in (4, 3):
                with self.subTest(protocol_max=version):
                    historical = (
                        'manifest_version = 1\nadapter_id = "github"\nexecutable = "octacity-github"\n'
                        f'executable_sha256 = "{executable_digest}"\n[protocol]\nmin = 1\nmax = {version}\n'
                        '[capabilities]\nobserve = true\npublish = true\ncancel = true\n'
                        'idempotency = "observe_before_retry"\ncredential_class = "delivery_write"\n'
                        f'configuration_digest = "{configuration_digest}"\n'
                    ).encode("utf-8")
                    original_manifest.write_bytes(historical)
                    replayed = stage_publication(root / f"first-replayed-{version}", catalog,
                                                 project, repository, "trial", "original-private-grant",
                                                 b"adapter-v1", "d" * 64, original)
                    self.assertEqual((replayed / "github/adapter.toml").read_bytes(), historical)
            original_profile = copy.deepcopy(catalog["delivery"][0])
            before = {p.relative_to(original): p.read_bytes() for p in original.rglob("*") if p.is_file()}
            upgraded = stage_publication(root / "upgrade", catalog, project, repository,
                                         "trial", "new-private-grant", b"adapter-v2", "d" * 64, original)
            self.assertEqual(len(catalog["delivery"]), 2)
            self.assertEqual(catalog["delivery"][0]["identity"], original_profile["identity"])
            self.assertEqual(catalog["delivery"][0]["policies"][0]["draft"], original_profile["policies"][0]["draft"])
            for profile, expected in zip(catalog["delivery"], (b"adapter-v1", b"adapter-v2")):
                installed = upgraded / Path(profile["adapter_root"]).relative_to("/run/octacity-delivery")
                self.assertEqual((installed / "github/octacity-github").read_bytes(), expected)
                self.assertEqual(profile["policies"][0]["input_directory"], profile["adapter_root"] + "/github/inputs")
            retained_root = upgraded / Path(catalog["delivery"][0]["adapter_root"]).relative_to("/run/octacity-delivery")
            self.assertEqual((retained_root / "github/adapter.toml").read_bytes(), original_manifest.read_bytes())
            self.assertEqual({p.relative_to(original): p.read_bytes() for p in original.rglob("*") if p.is_file()}, before)
            retained = copy.deepcopy((catalog, project))
            stage_publication(root / "repeat", catalog, project, repository,
                              "trial", "new-private-grant", b"adapter-v2", "d" * 64, upgraded)
            self.assertEqual((catalog, project), retained)
            self.assertNotIn("private-grant", json.dumps((catalog, project)))

    @unittest.skipUnless(os.name == "posix", "private test packs require POSIX ownership")
    def test_pack_reads_the_selected_issue_and_freezes_its_exact_manual_intake_bytes(self):
        import hashlib
        import tempfile
        from unittest.mock import Mock
        from factory_delivery_setup import read_test_pack

        project, issue = "ab94c8a7-be1d-4bd4-9ea7-420319c562f6", "c52aa123-b92c-4134-855a-728bf7696c25"
        client = Mock()
        client.get.return_value = {"content_available": True, "content": {"title": "Тема", "description": "Body\n", "acceptance": "- check\n"}}
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "checks.sh").write_text("exit 0\n")
            (root / "pack.json").write_text(json.dumps({"name": "issue-23", "issue_id": issue, "script": "checks.sh"}))
            for path in root.iterdir():
                path.chmod(0o600)
            selected = read_test_pack(root / "pack.json", client=client, project=project)
            self.assertEqual(selected.task_sha256, hashlib.sha256("Тема\n\nBody\n".encode()).hexdigest())
            self.assertEqual(selected.acceptance_sha256, hashlib.sha256(b"- check\n").hexdigest())
            client.get.assert_called_once_with(f"/api/v1/projects/{project}/issues/{issue}")

    @unittest.skipUnless(os.name == "posix", "private runtime evidence requires POSIX modes")
    def test_verifier_recovers_from_a_valid_archive_beside_unreadable_snapshots(self):
        from contextlib import redirect_stderr
        import io
        import tempfile
        import factory_delivery_setup as setup

        catalog, project_id, capture, build, toolchain = model_installation_fixture()
        worker = copy.deepcopy(catalog["codex"][0])
        worker["project_permissions"]["resources"]["elapsed_millis"] = 300000
        code = {**build, "id": "5d585e36-1671-4ed0-92c7-5526aeb03e51"}
        catalog = setup.delivery_models(catalog, project_id, capture, ["tools"], code_build=code)
        project = catalog["projects"][0]
        author = next(row for row in catalog["codex"] if row.get("protected_tests"))
        plugins = [toolchain["plugin"], setup.triage._reference("shell")]
        setup.install_test_commands(catalog, project, worker, plugins, capture, None, author=author)
        archived = copy.deepcopy(catalog)
        retired = [row for row in catalog["execution_contracts"]
                   if row["identity"].startswith(("delivery-baseline-", "delivery-candidate-"))]
        catalog["execution_contracts"] = [row for row in catalog["execution_contracts"] if row not in retired]
        catalog["retained_execution_implementations"] = [setup.execution_contracts.selection(row) for row in retired]

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            setup.archive_runtime_catalog(root, archived)
            evidence = root / "evidence"
            malformed = evidence / ("factory-runtime-catalog-" + "0" * 64 + ".json")
            invalid_records = evidence / ("factory-runtime-catalog-" + "1" * 64 + ".json")
            invalid_input = evidence / ("factory-runtime-catalog-" + "2" * 64 + ".json")
            invalid_digest = evidence / ("factory-runtime-catalog-" + "3" * 64 + ".json")
            oversized = evidence / ("factory-runtime-catalog-" + "f" * 64 + ".json")
            invalid_structures = [
                {"execution_contracts": [{"identity": "private-value"}]},
                {"execution_contracts": [{**retired[0], "input": {}}]},
                {"execution_contracts": [copy.deepcopy(retired[0])]},
            ]
            invalid_structures[2]["execution_contracts"][0]["input"]["reference"]["digest"] = "0" * 64
            setup.state.publish_exclusive_private_file(malformed, b'{"private-value":')
            for path, snapshot in zip((invalid_records, invalid_input, invalid_digest), invalid_structures, strict=True):
                state.publish_immutable_json(path, snapshot)
            self.archive_validator.side_effect = lambda snapshots: [
                "execution_contracts" if snapshot in invalid_structures else archive_record_digests(snapshot)
                for snapshot in map(json.loads, snapshots)
            ]
            state.publish_immutable_json(oversized, {"padding": "x" * setup.MAX_RUNTIME_CATALOG_EVIDENCE_BYTES})
            diagnostics = io.StringIO()
            with redirect_stderr(diagnostics):
                self.assertTrue(setup.recover_retained_command_contracts(catalog, project, root))
            self.assertEqual(contracts_without_task_pins(catalog["retained_execution_contracts"]), retired)
            self.assertEqual(catalog["retained_execution_implementations"], [])
            for path, reason in ((malformed, "invalid JSON"), (invalid_records, "invalid execution_contracts"),
                                 (invalid_input, "invalid execution_contracts"), (invalid_digest, "invalid execution_contracts"),
                                 (oversized, "invalid size")):
                self.assertIn(path.name, diagnostics.getvalue())
                self.assertIn(reason, diagnostics.getvalue())
                self.assertTrue(path.is_file())
            self.assertNotIn("private-value", diagnostics.getvalue())


class RuntimeCatalogUpgradeTests(unittest.TestCase):
    def setUp(self):
        self.archive_validator = mock_archive_records(self)

    @unittest.skipUnless(os.name == "posix", "private runtime evidence requires POSIX modes")
    def test_archiving_reuses_identical_legacy_snapshot_without_renaming_it(self):
        import hashlib
        import tempfile
        import factory_delivery_setup as setup

        old_input = b'{"version":1,"projects":[{"name":"old"}]}'
        other_input = old_input.replace(b'"old"', b'"new"')
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            evidence = root / "evidence"

            def write_legacy(payload):
                path = evidence / f"factory-runtime-catalog-{hashlib.sha256(payload).hexdigest()}.json"
                state.publish_immutable_json(path, json.loads(payload))
                return path, path.read_bytes()

            legacy, before = write_legacy(old_input)
            distinct, other = write_legacy(other_input)
            # A different object key order cannot reconstruct the old filename.
            setup.archive_runtime_catalog(root, {"projects": [{"name": "old"}], "version": 1})
            self.assertCountEqual(evidence.iterdir(), [legacy, distinct])
            self.assertEqual(legacy.read_bytes(), before)
            self.assertEqual(distinct.read_bytes(), other)

    @unittest.skipUnless(os.name == "posix", "private runtime evidence requires POSIX modes")
    def test_archiving_the_same_catalog_with_reordered_keys_reuses_the_snapshot(self):
        import hashlib
        import tempfile
        import factory_delivery_setup as setup

        catalog = {"version": 1, "projects": [{"name": "Проверка", "choices": ["first", "second"]}]}
        reordered = {"projects": [{"choices": ["first", "second"], "name": "Проверка"}], "version": 1}
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            setup.archive_runtime_catalog(root, catalog)
            setup.archive_runtime_catalog(root, reordered)
            archives = sorted((root / "evidence").glob("factory-runtime-catalog-*.json"))
            self.assertEqual(len(archives), 1)
            archive, = archives
            contents = archive.read_bytes()
            self.assertEqual(contents, ('{"projects":[{"choices":["first","second"],'
                '"name":"Проверка"}],"version":1}\n').encode())
            self.assertEqual(archive.stat().st_mode & 0o777, 0o600)
            self.assertEqual(archive.stem, f"factory-runtime-catalog-{hashlib.sha256(contents).hexdigest()}")

            reordered["projects"][0]["choices"].reverse()
            setup.archive_runtime_catalog(root, reordered)
            self.assertCountEqual([snapshot for snapshot, _ in setup._runtime_catalog_evidence(root)], [catalog, reordered])

    @unittest.skipUnless(os.name == "posix", "private runtime evidence requires POSIX modes")
    def test_archives_can_recover_catalogs_larger_than_the_active_profile_limit(self):
        import tempfile
        import factory_delivery_setup as setup
        catalog, _, _, _, _ = model_installation_fixture()
        # A qualification pass can retire multiple generations of native programs.
        program = {"program": {"octafile": "a" * (128 * 1024)}}
        catalog["protected_validation"] = [{"profiles": [program]} for _ in range(32)]
        active = {**catalog, "protected_validation": []}
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            profiles = setup._stage_runtime_catalog(root, root, catalog, active)
            archive, = (root / "evidence").glob("factory-runtime-catalog-*.json")
            self.assertGreater(archive.stat().st_size, MAX_FACTORY_PROFILE_BYTES)
            self.assertLess(profiles.stat().st_size, MAX_FACTORY_PROFILE_BYTES)
            self.assertEqual([snapshot for snapshot, _ in setup._runtime_catalog_evidence(root)], [catalog])
            self.assertEqual(json.loads(profiles.read_bytes()), active)

    @unittest.skipUnless(os.name == "posix", "private runtime evidence requires POSIX modes")
    def test_staged_catalog_fits_when_old_verifiers_share_exact_programs(self):
        import tempfile
        import factory_delivery_setup as setup
        import local_stand_state as state

        catalog, _, _, _, _ = model_installation_fixture()
        program = {"octafile": "version: 1\n# " + "x" * (56 * 1024), "tasks": ["check"]}
        catalog["protected_validation"] = [
            {"profiles": [{"program": {**program, "tasks": ["check", str(index % 2)]},
                           "build_configuration": {"version": index + 1}}]}
            for index in range(80)
        ]
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            profiles = setup._stage_runtime_catalog(root, root, catalog, catalog)
            state.read_regular_file(profiles, "Factory profile catalog", max_bytes=MAX_FACTORY_PROFILE_BYTES,
                                    modes=frozenset({0o600}))
            self.assertEqual(setup.load_runtime_catalog(profiles), catalog)
            archive, = (root / "evidence").glob("factory-runtime-catalog-*.json")
            self.assertEqual(json.loads(archive.read_bytes()), catalog)
            compact = json.loads(profiles.read_bytes())
            compact["protected_validation"][0]["profiles"][0]["program"] = 2
            profiles.write_bytes(setup._json(compact))
            with self.assertRaisesRegex(ValueError, "invalid shared verifier program"):
                setup.load_runtime_catalog(profiles)

    @unittest.skipUnless(os.name == "posix", "private runtime evidence requires POSIX modes")
    def test_staging_refuses_evidence_it_cannot_read_and_does_not_publish_it(self):
        import tempfile
        import factory_delivery_setup as setup
        # Exceeds the budget for previous and next catalogs plus a recovery seed.
        programs = "a" * (3 * MAX_FACTORY_PROFILE_BYTES)
        raw = {"commands": [{"program": programs}]}
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with self.assertRaisesRegex(ValueError, "factory-runtime-catalog.*exceeds"):
                setup._stage_runtime_catalog(root, root, raw, {"commands": []})
            self.assertEqual(list((root / "evidence").glob("*.json")), [])
            self.assertFalse((root / "delivery-profiles.json").exists())

    def test_catalog_resolves_all_observation_references_in_one_offline_packaged_request(self):
        from unittest import mock
        import subprocess
        import factory_delivery_setup as setup
        from local_stand_launcher import SERVER_IMAGE

        contract = {"observations": {"shape": {"type": "enum", "values": [1e-7]}}}
        reference = {"identity": "factory.command-observation", "version": "v1", "digest": "b" * 64}
        current = {"observation_contract": contract, "outputs": [{"output_kind": "report", "schema": reference}],
                   "project_permissions": {"plugins": []}}
        stale = copy.deepcopy(current)
        stale["outputs"][0]["schema"]["digest"] = "a" * 64
        catalog = {"commands": [current, stale], "protected_validation": [{"profiles": [current]}],
                   "promotions": [{"profiles": [current]}]}
        original = copy.deepcopy(catalog)
        with mock.patch.object(subprocess, "run", return_value=subprocess.CompletedProcess(
                [], 0, stdout=json.dumps([reference] * 4).encode())) as run:
            active = setup.current_runtime_catalog(catalog, [])
        self.assertEqual(active["commands"], [current])
        self.assertEqual(active["protected_validation"], catalog["protected_validation"])
        self.assertEqual(active["promotions"], catalog["promotions"])
        self.assertEqual(catalog, original)
        run.assert_called_once_with(["docker", "run", "--rm", "--interactive", "--network", "none", "--read-only",
            SERVER_IMAGE, "factory-observation-schemas"], input=setup._json([contract] * 4),
            check=True, capture_output=True, timeout=30)

    @unittest.skipUnless(os.name == "posix", "private runtime evidence requires POSIX modes")
    def test_republishing_a_large_runtime_catalog_reuses_its_original_bytes(self):
        import tempfile

        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "evidence" / "factory-runtime-catalog-test.json"
            catalog = {"projects": [], "codex": [{"instructions": "a" * (150 * 1024)}]}
            state.publish_immutable_json(path, catalog)
            before = path.stat()
            state.publish_immutable_json(path, catalog)
            after = path.stat()
            self.assertEqual((after.st_ino, after.st_mtime_ns), (before.st_ino, before.st_mtime_ns))
            with self.assertRaisesRegex(ValueError, "immutable local-stand record differs"):
                state.publish_immutable_json(path, {"projects": [], "codex": [{"instructions": "b" * (150 * 1024)}]})
            self.assertEqual(json.loads(path.read_bytes()), catalog)

    def test_current_native_inventory_removes_only_declarations_for_retired_implementations(self):
        import factory_delivery_setup as setup
        catalog, _, _, build, toolchain = model_installation_fixture()
        current = catalog["codex"][0]
        previous = copy.deepcopy(current)
        previous["toolchain"]["plugin"]["digest"] = "f" * 64
        previous["build_configuration"] = {**build, "definition_digest": "f" * 64}
        declaration = lambda identity, row: {"identity": identity, "major": 1,
            "build_configuration": row["build_configuration"], "tool": row["toolchain"]["executable"],
            "plugin": row["toolchain"]["plugin"], "model_or_tool": row["toolchain"]["model"]}
        catalog["codex"].insert(0, previous)
        catalog["execution_contracts"] = [declaration("retired", previous), declaration("current", current)]
        before = copy.deepcopy(catalog)
        active = setup.current_runtime_catalog(catalog, [toolchain["plugin"]])
        self.assertEqual(active["execution_contracts"], [catalog["execution_contracts"][1]],
                         "strict installation cannot advertise a compiler removed by current qualification")
        self.assertEqual(catalog, before)

    def test_current_native_inventory_does_not_activate_retained_older_compilers(self):
        import factory_delivery_setup as setup
        plugin = {"identity":"codex", "version":"v1", "digest":"a"*64}
        shell = {"identity":"shell", "version":"v1", "digest":"b"*64}
        old = {**plugin, "digest":"c"*64}
        grants = lambda selected: {"plugins":[shell, selected]}
        current = {"toolchain":{"plugin":plugin}, "name":"current"}
        legacy = {"toolchain":{"plugin":old}, "name":"retained"}
        candidate = lambda selected: {"profiles":[{"project_permissions":grants(selected)}]}
        catalog = {"codex":[legacy,current], "protected_validation":[candidate(old),candidate(plugin)],
                   "projects":[{"role_profiles":{"retained":{"ceiling":{"toolchain":{"plugin":old}}}},
                                "references":[{"alias":"retained"}]}], "delivery":[{"identity":"original-publication"}]}
        before = copy.deepcopy(catalog)
        actual = setup.current_runtime_catalog(catalog, [plugin,shell])
        self.assertEqual(actual["codex"], [current])
        self.assertEqual(actual["protected_validation"], [candidate(plugin)])
        self.assertEqual(actual["projects"], before["projects"])
        self.assertEqual(actual["delivery"], before["delivery"])
        self.assertEqual(catalog, before)
        self.assertEqual(setup.current_runtime_catalog(actual,[plugin,shell]), actual)

    @unittest.skipUnless(os.name == "posix", "private installation seed uses POSIX modes")
    def test_bootstrap_recovery_keeps_the_updated_source_free_build_after_native_upgrade(self):
        from contextlib import redirect_stderr
        import hashlib
        import io
        import tempfile
        import factory_delivery_setup as setup

        catalog, _, _, build, toolchain = model_installation_fixture()
        seed = copy.deepcopy(catalog)
        project = catalog["projects"][0]
        definitions = {build["id"]: {"runtime": {"immutable_image": "guest-a"},
            "source": {"kind": "source_free_v1"}}}

        class Client:
            def get(self, path):
                return {"definition": definitions[path.split("/")[4]]}

            def post(self, path, key, body):
                identity = "updated-source-free-worker"
                definitions[identity] = body["definition"]
                return {"resource": {"id": identity, "project_id": project["project_id"], "version": 1, **body}}

        setup.install_source_free_runtime(Client(), catalog, project, "guest-b", "namespace")
        expected = copy.deepcopy(catalog["codex"][1])
        replacement_plugin = {**toolchain["plugin"], "digest": "f" * 64}
        active = setup.current_runtime_catalog(catalog, [replacement_plugin])
        before = copy.deepcopy(active)
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            state.publish_immutable_json(root / "triage/factory-profiles.json", seed)
            archive = root / "evidence" / ("factory-runtime-catalog-" + hashlib.sha256(setup._json(catalog)).hexdigest() + ".json")
            state.publish_immutable_json(archive, catalog)
            # Later archives can retain the same compiler along with other declarations.
            later = {**catalog, "delivery": []}
            state.publish_immutable_json(root / "evidence" / ("factory-runtime-catalog-" + hashlib.sha256(setup._json(later)).hexdigest() + ".json"), later)

            invalid_records = root / "evidence" / ("factory-runtime-catalog-" + "0" * 64 + ".json")
            invalid_credentials = root / "evidence" / ("factory-runtime-catalog-" + "1" * 64 + ".json")
            reused_credential = root / "evidence" / ("factory-runtime-catalog-" + "2" * 64 + ".json")
            invalid_structures = [
                {"codex": [{"instructions": "private-value"}]},
                {"codex": [{**expected, "credentials": {}}]},
                {"codex": [{**expected, "credentials": {**expected["credentials"],
                                                       "evaluator": expected["credentials"]["source"]}}]},
            ]
            for path, snapshot in zip((invalid_records, invalid_credentials, reused_credential), invalid_structures, strict=True):
                state.publish_immutable_json(path, snapshot)
            self.archive_validator.side_effect = lambda snapshots: [
                "codex" if snapshot in invalid_structures else archive_record_digests(snapshot)
                for snapshot in map(json.loads, snapshots)
            ]
            diagnostics = io.StringIO()
            with redirect_stderr(diagnostics):
                recovered = setup.with_bootstrap_compiler(active, active["projects"][0], root)
            for path in (invalid_records, invalid_credentials, reused_credential):
                self.assertIn(f"{path.name!r}: invalid codex records", diagnostics.getvalue())
                self.assertTrue(path.is_file())
                path.unlink()
            self.assertNotIn("private-value", diagnostics.getvalue())

            self.assertEqual(recovered["codex"], [expected])
            self.assertEqual(recovered["projects"], before["projects"])
            self.assertEqual(active, before, "recovery must not rewrite the active installation input")
            self.assertEqual(setup.with_bootstrap_compiler(recovered, recovered["projects"][0], root), recovered)
            self.assertEqual(setup.current_runtime_catalog(recovered, [replacement_plugin]), before,
                "a recovered template must not reactivate a retired compiler")
            conflicting = copy.deepcopy(catalog)
            conflicting["codex"][1]["instructions"] = "conflicting archived template"
            state.publish_immutable_json(root / "evidence" / ("factory-runtime-catalog-" + hashlib.sha256(setup._json(conflicting)).hexdigest() + ".json"), conflicting)
            with self.assertRaisesRegex(ValueError, "bootstrap compiler"):
                setup.with_bootstrap_compiler(active, active["projects"][0], root)
            self.assertEqual(active, before, "ambiguous recovery must leave installed input untouched")

    @unittest.skipUnless(os.name == "posix", "private installation seed uses POSIX modes")
    def test_a_later_upgrade_reuses_only_the_exact_retained_bootstrap_compiler(self):
        import tempfile
        import factory_delivery_setup as setup
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary); (root / "triage").mkdir()
            toolchain = {"plugin":{"identity":"codex"}, "model":{"identity":"base"}}
            ceiling = {"toolchain":toolchain,"build_configuration":{"id":"base","project_id":"project"}}
            project = {"project_id":"project","role_profiles":{"triage-runtime":{"ceiling":ceiling}}}
            seed = {"toolchain":toolchain,"build_configuration":ceiling["build_configuration"],
                    "credential_purpose":"evaluator", "instructions":"original compiler"}
            path = root / "triage/factory-profiles.json"
            path.write_text(json.dumps({"codex":[seed]})); path.chmod(0o600)
            catalog = {"projects":[project],"codex":[]}
            recovered = setup.with_bootstrap_compiler(catalog, project, root)
            self.assertEqual(recovered["codex"], [seed])
            self.assertEqual(catalog["codex"], [])
            self.assertEqual(setup.with_bootstrap_compiler(recovered,project,root), recovered)
            seed["build_configuration"] = {"id":"foreign","project_id":"other"}
            path.write_text(json.dumps({"codex":[seed]}))
            with self.assertRaisesRegex(ValueError,"bootstrap compiler"):
                setup.with_bootstrap_compiler(catalog,project,root)
