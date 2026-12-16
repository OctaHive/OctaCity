"""Tests for the local-stand Docker context and native staging allowlist."""

from __future__ import annotations

import importlib.util
import hashlib
import io
import json
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import unittest


REPOSITORY = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location(
    "verify_local_stand_context", REPOSITORY / "tools/verify_local_stand_context.py"
)
assert SPEC is not None and SPEC.loader is not None
VERIFY = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(VERIFY)
AGENT_REVISION = "a" * 40


class LocalStandContextTests(unittest.TestCase):
    def test_ui_verification_preparer_survives_the_filtered_docker_context(self):
        rules = VERIFY.validate_dockerignore(REPOSITORY / ".dockerignore")
        self.assertTrue(VERIFY.docker_path_included("deployment/local-stand/delivery-ui-environment.mjs", rules))
        self.assertTrue(VERIFY.docker_path_included("deployment/local-stand/pack-cargo-registry.py", rules))
        self.assertFalse(VERIFY.docker_path_included("deployment/local-stand/private-verification.mjs", rules))

    def test_runtime_qualification_pin_is_compiled_without_guest_build_inputs(self):
        rules = VERIFY.validate_dockerignore(REPOSITORY / ".dockerignore")
        prefix = "config/runtime/microsandbox-agentd-v1/"
        self.assertTrue(VERIFY.docker_path_included(prefix+"SHA256SUMS",rules))
        for name in ("Cargo.lock","inputs.json","readonly-file-mount.patch"):
            self.assertFalse(VERIFY.docker_path_included(prefix+name,rules))
    def staging_fixture(self, root: Path, entries):
        immutable = json.loads(
            (REPOSITORY / "deployment/local-stand/inputs.json").read_text(encoding="utf-8")
        )
        identities = {
            "octacity_agent": (
                "release-manifest.json",
                {
                    "format_version": 1,
                    "product": "octacity-agent",
                    "version": immutable["native"]["octacity_agent"]["version"],
                    "platform": immutable["native"]["octacity_agent"]["platform"],
                    "build_inputs": {
                        "octacity_revision": AGENT_REVISION,
                        "octa_revision": immutable["native"]["octa"]["source_revision"],
                    },
                },
            ),
            "octa": (
                "octa-runner-capabilities.json",
                {
                    "octa_version": immutable["native"]["octa"]["version"],
                    "build_commit": immutable["native"]["octa"]["source_revision"],
                    "platform": "linux-aarch64",
                },
            ),
        }
        for role, entry in entries.items():
            archive = root / entry["filename"]
            if role == "octacity_release_harness":
                archive.write_bytes(b"verified policy helper fixture")
                digest = hashlib.sha256(archive.read_bytes()).hexdigest()
                (root / f"{entry['filename']}.sha256").write_text(
                    f"{digest}  {entry['filename']}\n", encoding="utf-8"
                )
                continue
            if role == "microsandbox":
                archive.write_bytes(b"verified Microsandbox fixture")
                immutable["native"][role]["sha256"] = hashlib.sha256(
                    archive.read_bytes()
                ).hexdigest()
                continue
            identity_name, document = identities[role]
            payload = json.dumps(document).encode()
            with tarfile.open(archive, "w:gz") as bundle:
                member = tarfile.TarInfo(identity_name)
                member.size = len(payload)
                bundle.addfile(member, io.BytesIO(payload))
            digest = hashlib.sha256(archive.read_bytes()).hexdigest()
            (root / f"{entry['filename']}.sha256").write_text(
                f"{digest}  {entry['filename']}\n", encoding="utf-8"
            )
            if role == "octa":
                immutable["native"][role]["sha256"] = digest
        return immutable

    def test_configured_field_templates_and_setup_metadata_survive_filtering(self):
        rules = VERIFY.validate_dockerignore(REPOSITORY / ".dockerignore")
        for path in (
            "triage/v4.json", "triage/inputs-v3.json", "triage/selected-fields-v1.json",
            "triage/assignments-v4.json", "triage/parameters-v1.json", "triage/completion-v3.json",
            "ticket-delivery/setup-v1.json", "ticket-delivery/parameters-v1.json",
            "ticket-delivery/predecessor-route-v1.json", "ticket-delivery/issue-route-v1.json",
        ):
            with self.subTest(path=path):
                self.assertTrue(VERIFY.docker_path_included("config/factory/presets/" + path, rules))

    def test_repository_policy_is_valid(self):
        VERIFY.validate_repository(REPOSITORY)

    def test_required_sources_and_lockfiles_are_included(self):
        rules = VERIFY.validate_dockerignore(REPOSITORY / ".dockerignore")
        for path in VERIFY.required_context_paths(REPOSITORY):
            with self.subTest(path=path):
                self.assertTrue(VERIFY.docker_path_included(path, rules))

    def test_compiled_factory_presets_are_available_without_opening_operator_configuration(self):
        rules = VERIFY.validate_dockerignore(REPOSITORY / ".dockerignore")
        for name in ("completion-v1.json", "completion-v2.json", "ticket-input-v1.json"):
            with self.subTest(name=name):
                self.assertTrue(VERIFY.docker_path_included(f"config/factory/presets/triage/{name}", rules))
        for path in ("config/factory/profiles.json", "config/factory/presets/triage/private.json",
                     "config/factory/presets/other/ticket-input-v1.json"):
            with self.subTest(path=path):
                self.assertFalse(VERIFY.docker_path_included(path, rules))
        for missing in ("completion-v1.json", "completion-v2.json"):
            with self.subTest(missing=missing), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                shutil.copyfile(REPOSITORY / ".dockerignore", root / ".dockerignore")
                for relative in VERIFY.required_context_paths(REPOSITORY):
                    if relative == f"config/factory/presets/triage/{missing}":
                        continue
                    destination = root / relative
                    destination.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copyfile(REPOSITORY / relative, destination)
                with self.assertRaisesRegex(VERIFY.ContextError, missing):
                    VERIFY.validate_repository(root)

    def test_released_triage_manifest_and_parts_survive_the_build_context_filter(self):
        rules = VERIFY.validate_dockerignore(REPOSITORY / ".dockerignore")
        manifest = "config/factory/presets/triage/v1.json"
        document = json.loads((REPOSITORY / manifest).read_text(encoding="utf-8"))
        for path in (manifest, *(f"config/factory/{part}" for part in document["parts"])):
            with self.subTest(path=path):
                self.assertTrue(VERIFY.docker_path_included(path, rules))
        for path in (
            "config/factory/presets/triage/private.json",
            "config/factory/flows/base-flow/schemas/private.json",
            "config/factory/flows/other/schemas/work.json",
        ):
            with self.subTest(path=path):
                self.assertFalse(VERIFY.docker_path_included(path, rules))

    def test_released_ticket_delivery_assets_are_included_without_private_configuration(self):
        rules = VERIFY.validate_dockerignore(REPOSITORY / ".dockerignore")
        manifest = "config/factory/presets/ticket-delivery/v1.json"
        document = json.loads((REPOSITORY / manifest).read_text(encoding="utf-8"))
        assets = (
            manifest,
            "config/factory/presets/ticket-delivery/completion-v1.json",
            "config/factory/presets/ticket-delivery/assignments-v1.json",
            *(f"config/factory/{part}" for part in document["parts"]),
        )
        for asset in assets:
            with self.subTest(asset=asset):
                self.assertTrue(VERIFY.docker_path_included(asset, rules))
                self.assertIn(asset, VERIFY.required_context_paths(REPOSITORY))
        self.assertFalse(VERIFY.docker_path_included("config/factory/presets/ticket-delivery/private.json", rules))

    def test_context_preflight_rejects_each_missing_released_triage_part(self):
        assets = set()
        for version in ("v1", "v4", "v5"):
            manifest = f"config/factory/presets/triage/{version}.json"
            document = json.loads((REPOSITORY / manifest).read_text(encoding="utf-8"))
            assets.update((manifest, *(f"config/factory/{part}" for part in document["parts"])))
        assets = sorted(assets)
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            shutil.copyfile(REPOSITORY / ".dockerignore", root / ".dockerignore")
            for relative in (*VERIFY.required_context_paths(REPOSITORY), *assets):
                destination = root / relative
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(REPOSITORY / relative, destination)
            VERIFY.validate_repository(root)
            for relative in assets:
                with self.subTest(path=relative):
                    (root / relative).unlink()
                    try:
                        with self.assertRaises(VERIFY.ContextError) as failure:
                            VERIFY.validate_repository(root)
                        self.assertIn(relative, str(failure.exception).replace("\\", "/"))
                    finally:
                        shutil.copyfile(REPOSITORY / relative, root / relative)

    def test_issue_delivery_assets_survive_the_filtered_build_context(self):
        required = VERIFY.required_context_paths(REPOSITORY)
        rules = VERIFY.validate_dockerignore(REPOSITORY / ".dockerignore")
        for version in ("v2", "v6", "v7"):
            manifest = f"config/factory/presets/ticket-delivery/{version}.json"
            self.assertIn(manifest, required)
            document = json.loads((REPOSITORY / manifest).read_text(encoding="utf-8"))
            for path in (manifest, *(f"config/factory/{part}" for part in document["parts"])):
                with self.subTest(version=version, path=path):
                    self.assertIn(path, required)
                    self.assertTrue(VERIFY.docker_path_included(path, rules))
        self.assertFalse(VERIFY.docker_path_included("config/factory/presets/ticket-delivery/private.json", rules))

    def test_delivery_supplemental_assets_are_required_in_the_build_context(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            for relative in (".dockerignore", *VERIFY.required_context_paths(REPOSITORY)):
                path = root / relative
                path.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(REPOSITORY / relative, path)
            VERIFY.validate_repository(root)
            for name in (
                "baseline-result-budget-v1.json",
                "server-gate-budget-v1.json",
                "pr-rework-entry-v1.json",
            ):
                with self.subTest(asset=name):
                    asset = Path("config/factory/presets/ticket-delivery") / name
                    self.assertTrue((root / asset).is_file())
                    (root / asset).unlink()
                    with self.assertRaisesRegex(VERIFY.ContextError, name):
                        VERIFY.validate_repository(root)
                    shutil.copyfile(REPOSITORY / asset, root / asset)

            catalog = root / VERIFY.FACTORY_RELEASE_CATALOG
            previous = json.loads(catalog.read_text(encoding="utf-8"))
            previous.pop("supplemental_assets", None)
            catalog.write_text(json.dumps(previous), encoding="utf-8")
            VERIFY.validate_repository(root)

    def test_context_preflight_checks_parts_declared_by_ticket_delivery_manifest(self):
        manifest = "config/factory/presets/ticket-delivery/v1.json"
        part = "config/factory/presets/ticket-delivery/new-release-part.json"
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            for relative in (".dockerignore", *VERIFY.required_context_paths(REPOSITORY)):
                destination = root / relative
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(REPOSITORY / relative, destination)
            document = json.loads((root / manifest).read_text(encoding="utf-8"))
            document["parts"].append(part.removeprefix("config/factory/"))
            (root / manifest).write_text(json.dumps(document), encoding="utf-8")
            with self.assertRaisesRegex(VERIFY.ContextError, part):
                VERIFY.validate_repository(root)

    def test_context_preflight_follows_the_release_catalog(self):
        catalog = "config/factory/presets/releases.json"
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            for relative in (".dockerignore", *VERIFY.required_context_paths(REPOSITORY)):
                destination = root / relative
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(REPOSITORY / relative, destination)
            document = json.loads((root / catalog).read_text()) if (root / catalog).exists() else {"manifests": []}
            document["manifests"].append("presets/ticket-delivery/v999.json")
            (root / catalog).write_text(json.dumps(document))
            with self.assertRaises(VERIFY.ContextError) as failure:
                VERIFY.validate_repository(root)
            self.assertIn("ticket-delivery/v999.json", str(failure.exception).replace("\\", "/"))

    def test_openapi_wire_examples_are_available_in_the_filtered_build_context(self):
        rules = VERIFY.validate_dockerignore(REPOSITORY / ".dockerignore")
        fixture = "server/api/octacity-server-api-rest/fixtures/v1/integration-contracts.json"
        self.assertTrue(VERIFY.docker_path_included(fixture, rules))
        for excluded in (
            "server/api/octacity-server-api-rest/fixtures/v1/private-ticket.json",
            "server/api/octacity-server-api-rest/fixtures/v2/integration-contracts.json",
            "server/api/octacity-server-api-rest/tests/integration_administration.rs",
        ):
            with self.subTest(path=excluded):
                self.assertFalse(VERIFY.docker_path_included(excluded, rules))
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            shutil.copyfile(REPOSITORY / ".dockerignore", root / ".dockerignore")
            for relative in VERIFY.required_context_paths(REPOSITORY):
                if relative == fixture:
                    continue
                destination = root / relative
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(REPOSITORY / relative, destination)
            with self.assertRaisesRegex(VERIFY.ContextError, "integration-contracts.json"):
                VERIFY.validate_repository(root)

    def test_openapi_credential_fixture_is_available_in_the_filtered_build_context(self):
        rules = VERIFY.validate_dockerignore(REPOSITORY / ".dockerignore")
        fixture = "shared/protocol-fixtures/coordinator/register-request-v1.json"
        self.assertTrue(VERIFY.docker_path_included(
            fixture, rules,
        ))
        for excluded in (
            "shared/protocol-fixtures/coordinator/private-request.json",
            "shared/protocol-fixtures/coordinator/register-request-v2.json",
            "shared/protocol-fixtures/agent/register-request-v1.json",
        ):
            with self.subTest(path=excluded):
                self.assertFalse(VERIFY.docker_path_included(excluded, rules))
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            shutil.copyfile(REPOSITORY / ".dockerignore", root / ".dockerignore")
            for relative in VERIFY.required_context_paths(REPOSITORY):
                if relative == fixture:
                    continue
                destination = root / relative
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(REPOSITORY / relative, destination)
            with self.assertRaisesRegex(VERIFY.ContextError, "register-request-v1.json"):
                VERIFY.validate_repository(root)

    def test_openapi_job_spec_fixture_is_available_in_the_filtered_build_context(self):
        rules = VERIFY.validate_dockerignore(REPOSITORY / ".dockerignore")
        self.assertTrue(VERIFY.docker_path_included(
            "shared/protocol-fixtures/job-spec/job-spec-v3.json", rules,
        ))
        for excluded in (
            "shared/protocol-fixtures/job-spec/private-job.json",
            "shared/protocol-fixtures/job-spec/job-spec-v4.json",
            "shared/protocol-fixtures/other/job-spec-v3.json",
        ):
            with self.subTest(path=excluded):
                self.assertFalse(VERIFY.docker_path_included(excluded, rules))

    def test_context_preflight_rejects_a_missing_openapi_job_spec_fixture(self):
        fixture = "shared/protocol-fixtures/job-spec/job-spec-v3.json"
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            shutil.copyfile(REPOSITORY / ".dockerignore", root / ".dockerignore")
            for relative in VERIFY.required_context_paths(REPOSITORY):
                if relative == fixture:
                    continue
                destination = root / relative
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(REPOSITORY / relative, destination)
            with self.assertRaisesRegex(VERIFY.ContextError, "job-spec-v3.json"):
                VERIFY.validate_repository(root)

    def test_repository_verification_rejects_a_missing_ui_build_dependency(self):
        for dependency in (
            "factory-authoring-schemas.mjs", "issue-workflow-constraints.mjs", "issue-constraints.mjs",
            "compact-message-catalogs.mjs", "compact-message-catalogs.d.mts",
        ):
            with self.subTest(dependency=dependency), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                shutil.copyfile(REPOSITORY / ".dockerignore", root / ".dockerignore")
                for relative in VERIFY.required_context_paths(REPOSITORY):
                    if relative == f"ui/scripts/{dependency}":
                        continue
                    destination = root / relative
                    destination.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copyfile(REPOSITORY / relative, destination)
                with self.assertRaisesRegex(VERIFY.ContextError, dependency):
                    VERIFY.validate_repository(root)

    def test_ui_api_contract_is_generated_inside_the_builder(self):
        rules = VERIFY.validate_dockerignore(REPOSITORY / ".dockerignore")
        for path in (
            "ui/architecture-policy.json",
            "ui/scripts/generate-api.mjs",
            "ui/scripts/verify-architecture.mjs",
        ):
            with self.subTest(path=path):
                self.assertTrue(VERIFY.docker_path_included(path, rules))
        self.assertFalse(
            VERIFY.docker_path_included("ui/.generated/api/schema.d.ts", rules)
        )
        self.assertFalse(
            VERIFY.docker_path_included("ui/.generated/api/constraints.ts", rules)
        )

    def test_ui_build_configuration_loads_from_the_filtered_docker_context(self):
        node = shutil.which("node")
        compiler = REPOSITORY / "ui/node_modules/typescript/bin/tsc"
        if node is None or not compiler.is_file():
            self.skipTest("Installed Console dependencies are required for the build smoke test")
        rules = VERIFY.validate_dockerignore(REPOSITORY / ".dockerignore")
        # Resolve the installed dependencies from the parent ui directory without
        # copying node_modules or requiring privileged directory symlinks.
        with tempfile.TemporaryDirectory(dir=REPOSITORY / "ui") as temporary:
            root = Path(temporary)
            for source in (
                REPOSITORY / "ui/package.json",
                REPOSITORY / "ui/vite.config.ts",
                *(REPOSITORY / "ui/scripts").iterdir(),
            ):
                relative = source.relative_to(REPOSITORY)
                if source.is_file() and VERIFY.docker_path_included(relative.as_posix(), rules):
                    destination = root / relative
                    destination.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copyfile(source, destination)
            for command in (
                [node, str(compiler), "--noEmit", "--strict", "--skipLibCheck",
                 "--moduleResolution", "bundler", "--module", "esnext",
                 "--target", "es2022", "vite.config.ts"],
                [node, "--input-type=module", "--eval", """
import assert from 'node:assert/strict';
import { loadConfigFromFile } from 'vite';
const loaded = await loadConfigFromFile({command: 'build', mode: 'production'}, './vite.config.ts');
assert(loaded?.config.plugins.flat().some(plugin => plugin?.name === 'compact-message-catalogs'));
"""],
            ):
                result = subprocess.run(command, cwd=root / "ui", capture_output=True,
                                        text=True, timeout=30)
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertFalse(VERIFY.docker_path_included(
            "ui/scripts/compact-message-catalogs.test.mjs", rules,
        ))

    def test_ui_api_generators_load_from_the_filtered_docker_context(self):
        node = shutil.which("node")
        if node is None:
            self.skipTest("Node is required for the UI generator smoke test")
        rules = VERIFY.validate_dockerignore(REPOSITORY / ".dockerignore")
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            for source in (REPOSITORY / "ui/scripts").rglob("*.mjs"):
                relative = source.relative_to(REPOSITORY)
                if VERIFY.docker_path_included(relative.as_posix(), rules):
                    destination = root / relative
                    destination.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copyfile(source, destination)
            result = subprocess.run(
                [node, "--input-type=module", "--eval", """
import assert from 'node:assert/strict';
import { issueConstraints } from './ui/scripts/issue-constraints.mjs';
import { issueWorkflowConstraints } from './ui/scripts/issue-workflow-constraints.mjs';
import { factoryAuthoringSchemas } from './ui/scripts/factory-authoring-schemas.mjs';
assert.deepEqual(issueConstraints({
  paths: {'/api/v1/projects/{project_id}/issues': {get: {
    parameters: [{name: 'limit', schema: {default: 3}}],
  }}},
  components: {schemas: {
    IssueCommentBody: {type: 'string', maxLength: 31, 'x-max-utf8-bytes': 7},
    IssuePlanning: {properties: {
      labels: {maxItems: 2},
      size: {anyOf: [{type: 'string', enum: ['small', 'medium', 'large']}, {type: 'null'}]},
    }},
    IssuePropertyDefinitionSet: {
      'x-max-json-utf8-bytes': 4096,
      properties: {
        properties: {maxItems: 5},
        components: {maxItems: 6},
        priorities: {default: [{id: 'urgent', name: 'Urgent', retired: false}]},
        types: {default: [{id: 'request', name: 'Request', retired: false}]},
        sizes: {default: [{id: 'small', name: 'Small', retired: false}, {id: 'medium', name: 'Medium', retired: false}, {id: 'large', name: 'Large', retired: false}]},
      },
    },
    IssuePropertyDefinition: {properties: {
      id: {pattern: '^[a-z0-9_]+$', 'x-max-utf8-bytes': 31},
      name: {'x-max-utf8-bytes': 48},
    }},
    IssuePropertyKind: {oneOf: [
      {properties: {type: {const: 'text'}, max_bytes: {maximum: 256}}},
      {properties: {type: {const: 'choice'}, choices: {maxItems: 6}}},
      {properties: {type: {const: 'boolean'}}},
      {properties: {type: {const: 'number'}, minimum: {minimum: -12}, maximum: {maximum: 12}}},
      {properties: {type: {const: 'date'}}},
    ]},
    IssueClassificationBindings: {properties: {severity: {}, risk: {}}},
    IssueOutcomeCard: {properties: {conclusion: {'x-max-utf8-bytes': 96}}},
    IssueContent: {properties: {
      title: {'x-max-utf8-bytes': 64},
      description: {'x-max-utf8-bytes': 1024},
      acceptance: {anyOf: [{type: 'string', 'x-max-utf8-bytes': 512}, {type: 'null'}]},
      priority: {anyOf: [{type: 'integer', minimum: 0, maximum: 9}, {type: 'null'}]},
    }},
    TransitionIssueRequest: {properties: {
      reason: {anyOf: [{type: 'string', 'x-max-utf8-bytes': 80}, {type: 'null'}]},
    }},
  }},
}), {
  catalog: {
    maximumBytes: 4096, maximumFields: 5, maximumChoices: 6,
    keyMaximumBytes: 31, keyPattern: '^[a-z0-9_]+$', nameMaximumBytes: 48,
    textMaximumBytes: 256, numberMinimum: -12, numberMaximum: 12,
    kinds: ['text', 'choice', 'boolean', 'number', 'date'], classificationSlots: ['severity', 'risk'],
  },
  defaultPriorities: [{id: 'urgent', name: 'Urgent', retired: false}],
  defaultTypes: [{id: 'request', name: 'Request', retired: false}],
  defaultSizes: [{id: 'small', name: 'Small', retired: false}, {id: 'medium', name: 'Medium', retired: false}, {id: 'large', name: 'Large', retired: false}],
  commentMaximumBytes: 7, labelsMaximumCount: 2, titleMaximumBytes: 64, descriptionMaximumBytes: 1024, acceptanceMaximumBytes: 512,
  priorityMinimum: 0, priorityMaximum: 9, defaultPageSize: 3, outcomeConclusionMaximumBytes: 96, reasonMaximumBytes: 80,
});
assert.deepEqual(issueWorkflowConstraints({components: {schemas: {
  IssueWorkflowDefinition: {properties: {
    name: {'x-max-utf8-bytes': 64},
    statuses: {minItems: 1, maxItems: 8},
    transitions: {maxItems: 16},
  }},
  IssueWorkflowTransition: {properties: {
    origins: {items: {enum: ['manual', 'pipeline']}},
    evidence: {items: {enum: ['reason']}},
  }},
}}}), {
  nameMaximumBytes: 64, minimumStatuses: 1, maximumStatuses: 8,
  maximumTransitions: 16, origins: ['manual', 'pipeline'], evidence: ['reason'],
});
console.log(JSON.stringify(factoryAuthoringSchemas({components: {schemas: {
  FactoryRuntimeSettingsRequest: {type: 'object'},
  FactoryConfigurationDefinition: {type: 'object'},
  FactoryFlowDefinitionDraft: {type: 'object'},
  ValidateFactoryGateProgramRequest: {type: 'object'},
  AdmitManualFactoryWorkRequest: {type: 'object'},
  FactoryNodeOperationRequest: {type: 'object'},
  FactoryNodeResponseRequest: {type: 'object'},
  ImportProjectSkillRequest: {type: 'object'},
}}})));
"""],
                cwd=root, capture_output=True, text=True, timeout=15,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(json.loads(result.stdout), {
                "FactoryRuntimeSettingsRequest": {"type": "object"},
                "FactoryConfigurationDefinition": {"type": "object"},
                "FactoryFlowDefinitionDraft": {"type": "object"},
                "ValidateFactoryGateProgramRequest": {"type": "object"},
                "AdmitManualFactoryWorkRequest": {"type": "object"},
                "FactoryNodeOperationRequest": {"type": "object"},
                "FactoryNodeResponseRequest": {"type": "object"},
                "ImportProjectSkillRequest": {"type": "object"},
            })

    def test_console_proxy_contract_is_included_in_the_build_context(self):
        rules = VERIFY.validate_dockerignore(REPOSITORY / ".dockerignore")
        for path in (
            "deployment/console/nginx/cache-map.conf",
            "deployment/console/nginx/routes.conf",
            "deployment/console/nginx/security-headers.conf",
        ):
            with self.subTest(path=path):
                self.assertTrue(VERIFY.docker_path_included(path, rules))
        self.assertFalse(
            VERIFY.docker_path_included("deployment/console/nginx/nginx.conf", rules)
        )

    def test_gateway_management_upstream_is_available_in_the_filtered_context(self):
        rules = VERIFY.validate_dockerignore(REPOSITORY / ".dockerignore")
        self.assertTrue(VERIFY.docker_path_included(
            "deployment/local-stand/management-upstream.conf", rules,
        ))
        for excluded in ("deployment/local-stand/private-upstream.conf",
                         "deployment/local-stand/generated/management-upstream.conf"):
            with self.subTest(path=excluded):
                self.assertFalse(VERIFY.docker_path_included(excluded, rules))

    def test_repository_verification_rejects_a_missing_management_upstream(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            shutil.copyfile(REPOSITORY / ".dockerignore", root / ".dockerignore")
            for relative in VERIFY.required_context_paths(REPOSITORY):
                if relative == "deployment/local-stand/management-upstream.conf":
                    continue
                destination = root / relative
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(REPOSITORY / relative, destination)
            with self.assertRaisesRegex(VERIFY.ContextError, "management-upstream.conf"):
                VERIFY.validate_repository(root)

    def test_developer_state_build_outputs_and_secrets_are_excluded(self):
        rules = VERIFY.validate_dockerignore(REPOSITORY / ".dockerignore")
        for path in VERIFY.FORBIDDEN_CONTEXT_PATHS:
            with self.subTest(path=path):
                self.assertFalse(VERIFY.docker_path_included(path, rules))

    def test_a_broader_docker_allow_rule_is_rejected(self):
        with tempfile.TemporaryDirectory() as temporary:
            dockerignore = Path(temporary) / ".dockerignore"
            dockerignore.write_text(
                (REPOSITORY / ".dockerignore").read_text(encoding="utf-8") + "\n!README.md\n",
                encoding="utf-8",
            )
            with self.assertRaisesRegex(VERIFY.ContextError, "must follow every allow rule"):
                VERIFY.validate_dockerignore(dockerignore)

    def test_staging_allowlist_tracks_the_immutable_manifest(self):
        entries = VERIFY.load_staging_allowlist(
            REPOSITORY / "deployment/local-stand/staging-allowlist.json",
            REPOSITORY / "deployment/local-stand/inputs.json",
        )
        self.assertEqual(set(entries), set(VERIFY.STAGING_POLICY))
        self.assertEqual(entries["microsandbox"]["filename"], "microsandbox-darwin-aarch64.tar.gz")
        self.assertEqual(entries["octa"]["filename"], "octa-linux-arm64-v0.11.4.tar.gz")
        self.assertEqual(
            entries["octacity_release_harness"]["filename"],
            "octacity-release-harness-macos-arm64",
        )

    def test_complete_regular_staging_directory_is_accepted(self):
        entries = VERIFY.load_staging_allowlist(
            REPOSITORY / "deployment/local-stand/staging-allowlist.json",
            REPOSITORY / "deployment/local-stand/inputs.json",
        )
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            immutable = self.staging_fixture(root, entries)
            VERIFY.validate_staging_directory(root, entries, immutable, AGENT_REVISION)

    def test_staging_rejects_unknown_missing_symbolic_and_oversized_inputs(self):
        entries = VERIFY.load_staging_allowlist(
            REPOSITORY / "deployment/local-stand/staging-allowlist.json",
            REPOSITORY / "deployment/local-stand/inputs.json",
        )
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            immutable = self.staging_fixture(root, entries)

            unknown = root / "developer-notes.txt"
            unknown.write_text("not an input", encoding="utf-8")
            with self.assertRaisesRegex(VERIFY.ContextError, "staging files differ"):
                VERIFY.validate_staging_directory(root, entries, immutable, AGENT_REVISION)
            unknown.unlink()

            missing = root / entries["octa"]["filename"]
            missing.unlink()
            with self.assertRaisesRegex(VERIFY.ContextError, "staging files differ"):
                VERIFY.validate_staging_directory(root, entries, immutable, AGENT_REVISION)
            immutable = self.staging_fixture(root, entries)

            agent = root / entries["octacity_agent"]["filename"]
            agent.unlink()
            agent.symlink_to(missing)
            with self.assertRaisesRegex(VERIFY.ContextError, "regular file"):
                VERIFY.validate_staging_directory(root, entries, immutable, AGENT_REVISION)
            agent.unlink()
            agent.write_bytes(b"too large")

            bounded = {role: dict(entry) for role, entry in entries.items()}
            bounded["octacity_agent"]["max_bytes"] = 1
            with self.assertRaisesRegex(VERIFY.ContextError, "size limit"):
                VERIFY.validate_staging_directory(root, bounded, immutable, AGENT_REVISION)

    def test_staging_rejects_checksum_and_release_identity_drift(self):
        entries = VERIFY.load_staging_allowlist(
            REPOSITORY / "deployment/local-stand/staging-allowlist.json",
            REPOSITORY / "deployment/local-stand/inputs.json",
        )
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            immutable = self.staging_fixture(root, entries)
            microsandbox = root / entries["microsandbox"]["filename"]
            microsandbox.write_bytes(b"tampered")
            with self.assertRaisesRegex(VERIFY.ContextError, "checksum mismatch"):
                VERIFY.validate_staging_directory(root, entries, immutable, AGENT_REVISION)

        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            immutable = self.staging_fixture(root, entries)
            helper = root / entries["octacity_release_harness"]["filename"]
            helper.write_bytes(b"tampered")
            with self.assertRaisesRegex(VERIFY.ContextError, "checksum mismatch"):
                VERIFY.validate_staging_directory(root, entries, immutable, AGENT_REVISION)

        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            immutable = self.staging_fixture(root, entries)
            with self.assertRaisesRegex(VERIFY.ContextError, "Agent release identity"):
                VERIFY.validate_staging_directory(root, entries, immutable, "b" * 40)

    def test_staging_rejects_manifest_drift(self):
        with tempfile.TemporaryDirectory() as temporary:
            allowlist = Path(temporary) / "staging-allowlist.json"
            document = json.loads(
                (REPOSITORY / "deployment/local-stand/staging-allowlist.json").read_text(encoding="utf-8")
            )
            document["inputs"][1]["filename"] = "octa-latest.tar.gz"
            allowlist.write_text(json.dumps(document), encoding="utf-8")
            with self.assertRaisesRegex(VERIFY.ContextError, "filename"):
                VERIFY.load_staging_allowlist(
                    allowlist,
                    REPOSITORY / "deployment/local-stand/inputs.json",
                )

    def test_materialized_context_rejects_an_excluded_file(self):
        rules = VERIFY.validate_dockerignore(REPOSITORY / ".dockerignore")
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            for relative in VERIFY.required_context_paths(REPOSITORY):
                path = root / relative
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("fixture", encoding="utf-8")
            (root / "developer-notes.txt").write_text("private", encoding="utf-8")
            with self.assertRaisesRegex(VERIFY.ContextError, "forbidden input"):
                VERIFY.validate_materialized_context(root, rules, VERIFY.required_context_paths(REPOSITORY))


if __name__ == "__main__":
    unittest.main()
