"""Default CLI recovery over real private configurators and installation updates.

Native package/image producers, HTTP enrollment and process startup are finite
test adapters. File validation, atomic updates and argument selection stay real.
"""
from contextlib import redirect_stderr, redirect_stdout
import copy
import io
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
import types
import unittest
from unittest import mock
import uuid
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import test_configure_local_stand_agent as fixtures
import factory_local_stand as stand
import factory_stand_policy
import factory_integrations as integrations
import local_stand_installation_update as updates
import local_stand_lifecycle as lifecycle
from test_factory_stand_policies import PolicyManagement


@unittest.skipUnless(os.name == "posix", "private installation recovery requires POSIX ownership")
class FactoryStandRecoveryTests(unittest.TestCase):
    def setUp(self):
        auth = mock.patch.object(stand.model_session, "check_access", return_value=["fixture-model"])
        auth.start()
        self.addCleanup(auth.stop)
        self.fixture = fixtures.LocalStandAgentConfigurationTests()
        self.fixture.setUp()
        self.addCleanup(self.fixture.doCleanups)
        self.root = self.fixture.root.resolve()
        self.profiles, self.policy = self.fixture._factory_update_inputs()
        self.project = "10000000-0000-4000-8000-000000000001"
        self.repository = str(uuid.uuid4())
        self.stage_delivery = mock.Mock(return_value={})
        self.publish_delivery_roles = mock.Mock()
        self.source_records, self.source_diagnostics, self.source_publications = [], {}, []
        self.documents, self.document_publications = [], []
        self.document_now = 1000
        self.document_replays, self.document_requests = {}, []
        self.fail_document_response = False
        self.policy_requests = []
        self.policy_service = None
        self.fail_policy_request = False
        self.published_flow = None
        self.fail_configuration_response = False
        self.fail_source_response = False
        self.source_requests, self.source_replays, self.retained_sources = [], {}, {}
        self.configuration_publications = []
        self.retained_configuration = {
            "reference": {"project_id": self.project, "id": str(uuid.uuid4()), "version": 1, "digest": "03" * 32},
            "admission_policy": {"identity": "retained-admission", "version": "v2", "digest": "01" * 32},
            "permission_ceiling": {"identity": "retained-access", "version": "v3", "digest": "02" * 32},
        }
        self.policy_defaults = {"version": 4, "launch_policy": None, "access_profile": None}
        catalog = json.loads(self.profiles.read_text())
        writer = factory_stand_policy.load_triage_policy()["issue_field_writer"]
        permissions = {"plugins": [stand.triage._reference(writer["identity"])]}
        digest = hashlib.sha256(json.dumps(permissions, sort_keys=True, separators=(",", ":")).encode()).hexdigest()
        catalog["projects"][0]["references"].append({"kind": "permission_ceiling", "alias": "triage-ceiling",
            "reference": {"identity": "triage-ceiling", "version": "v1", "digest": digest},
            "metadata": {"permission_declarations": permissions}})
        self.profiles.write_text(json.dumps(catalog))
        self.provisioned_defaults = None
        self.unresolved_policy_receipts = {}
        self.resolved_policy_references = []
        self.legacy_access_available = True
        fixture = self

        class Management(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass
            def reply(self, value, status=200):
                contents = json.dumps(value).encode()
                self.send_response(status)
                self.send_header("Content-Length", str(len(contents)))
                self.end_headers()
                self.wfile.write(contents)
            def do_GET(self):
                if "/input-documents" in self.path:
                    from urllib.parse import parse_qs, urlsplit
                    after = int(parse_qs(urlsplit(self.path).query).get("after", ["0"])[0])
                    following = after + 25
                    available = [row for row in fixture.documents if row["expires_at"] > fixture.document_now]
                    return self.reply({"items": available[after:following],
                        "next_cursor": str(following) if following < len(available) else None})
                if "/factory-policies" in self.path and fixture.policy_service is not None:
                    return self.reply(fixture.policy_service.get(self.path))
                if self.path.endswith("/factory-policies/defaults"):
                    return self.reply({"defaults": fixture.policy_defaults})
                if self.path.startswith("/api/v1/factory-configurations/"):
                    if fixture.retained_configuration is None:
                        return self.reply({"error": "missing"}, 404)
                    return self.reply({"configuration": fixture.retained_configuration})
                if fixture.published_flow is not None and self.path.startswith("/api/v1/flow-definitions/"):
                    root = fixture.published_flow["flow"]["closure"]["root"]
                    if self.path == f"/api/v1/flow-definitions/{root['id']}/versions/{root['version']}":
                        return self.reply(fixture.published_flow)
                    return self.reply({"error": "missing"}, 404)
                if fixture.published_flow is not None and "/factory-source-inputs/" in self.path:
                    source = fixture.retained_sources.get(self.path)
                    return self.reply(source or {"error": "missing"}, 200 if source else 404)
                if "/diagnostics" in self.path:
                    self.reply(fixture.source_diagnostics[self.path.split("/factory-source-inputs/")[1].split("/")[0]])
                else:
                    self.reply({"items": fixture.source_records, "next_cursor": None})
            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                if self.path.endswith("/input-documents"):
                    key = self.headers.get("Idempotency-Key")
                    fixture.document_requests.append((key, body))
                    if key in fixture.document_replays:
                        previous, document = fixture.document_replays[key]
                        if body != previous:
                            return self.reply({"error": "publication intent changed"}, 409)
                        return self.reply(document)
                    fixture.document_publications.append(body)
                    artifact = {"artifact_id": str(uuid.uuid4()), "content_digest": hashlib.sha256(body["content"].encode()).hexdigest(),
                        "encoded_size": len(body["content"].encode())}
                    document = {"project_id": fixture.project, "name": body["name"], "artifact": artifact,
                        "published_at": fixture.document_now, "expires_at": fixture.document_now + 2592000000}
                    fixture.documents.append(document)
                    fixture.document_replays[key] = (body, document)
                    if fixture.fail_document_response:
                        fixture.fail_document_response = False
                        return self.reply({"error": "response unavailable after publication"}, 503)
                    return self.reply(document, 201)
                if "/factory-policies" in self.path and fixture.policy_service is not None:
                    return self.reply(fixture.policy_service.post(self.path, self.headers.get("Idempotency-Key"), body))
                if self.path.endswith("/factory-policies/legacy/resolve"):
                    return self.reply({"mapping": {"legacy": body} if body in fixture.resolved_policy_references else None})
                if self.path.endswith("/factory-policies/provision"):
                    fixture.policy_requests.append((self.path, self.headers.get("Idempotency-Key"), body))
                    if fixture.fail_policy_request:
                        fixture.fail_policy_request = False
                        return self.reply({"error": "temporarily unavailable"}, 503)
                    key = self.headers.get("Idempotency-Key")
                    replayed = key in fixture.unresolved_policy_receipts
                    unresolved = fixture.unresolved_policy_receipts.setdefault(key, [] if fixture.legacy_access_available else [
                        {"legacy": body["legacy_references"][-1], "reason": "reference_not_installed"}
                    ])
                    if not unresolved:
                        fixture.resolved_policy_references.extend(body["legacy_references"])
                    return self.reply({"disposition": "replayed" if replayed else "applied",
                        "defaults": fixture.provisioned_defaults or fixture.policy_defaults, "unresolved": unresolved})
                if self.path.endswith("/factory-runtimes/triage-runtime"):
                    return self.reply({})
                if fixture.published_flow is not None:
                    if self.path == "/api/v1/factory-configurations/validate":
                        if body["definition"]["flow"] != fixture.published_flow["flow"]:
                            return self.reply({"diagnostics": {"errors": ["changed Flow"]}})
                        return self.reply({"diagnostics": {"errors": []}})
                    if self.path == "/api/v1/factory-configurations":
                        fixture.configuration_publications.append(body)
                        reference = {"project_id": body["project_id"], "id": body["id"], "version": 1}
                        fixture.retained_configuration = {**body["definition"], "reference": reference}
                        if fixture.fail_configuration_response:
                            fixture.fail_configuration_response = False
                            return self.reply({"error": "response unavailable after Configuration publication"}, 503)
                        return self.reply({"resource": {"configuration": fixture.retained_configuration}}, 201)
                    if "/factory-source-inputs/" in self.path:
                        key = self.headers.get("Idempotency-Key")
                        request = (self.path, self.headers.get("If-Match"), body)
                        fixture.source_requests.append((key, request))
                        if key in fixture.source_replays:
                            previous, response = fixture.source_replays[key]
                            if previous != request:
                                return self.reply({"error": "publication intent changed"}, 409)
                            return self.reply(response)
                        fixture.source_publications.append(request)
                        source = body["intent"]["inputs"][0]
                        response = {"publication": {"inputs": [{"input": {
                            "project_id": body["intent"]["project_id"], "id": source["id"], "version": 1,
                        }}]}}
                        fixture.source_replays[key] = (request, response)
                        reference = response["publication"]["inputs"][0]["input"]
                        fixture.retained_sources[f"{self.path}/1"] = {
                            "kind": "input", "definition": {**reference, "definition": source["definition"]},
                        }
                        if fixture.fail_source_response:
                            fixture.fail_source_response = False
                            return self.reply({"error": "response unavailable after Source publication"}, 503)
                        return self.reply(response, 201)
                    return self.reply({"error": "unexpected publication"}, 409)
                fixture.source_publications.append((self.path, self.headers.get("If-Match"), body))
                self.reply({"publication": {"inputs": []}})

        self.management = ThreadingHTTPServer(("127.0.0.1", 0), Management)
        threading.Thread(target=self.management.serve_forever, daemon=True).start()
        self.addCleanup(self.management.server_close)
        self.addCleanup(self.management.shutdown)
        self.management_client = stand.bootstrap.BootstrapClient(stand.BootstrapTransport(self.management.server_port),
            stand.bootstrap.RetryPolicy(attempts=1, timeout_seconds=2, initial_delay_seconds=0))
        self.readers = self._readers("initial", "ab")
        self._update(self.readers)
        integrations.configure_integrations(self.root, "Example/Tickets", native_repository_id="1234", adapter_digest="ab" * 32,
            preparation_mapping=stand.triage.preparation_mapping(self.project))
        self.installation = {"namespace": str(uuid.uuid4()), "source": "https://github.com/OctaHive/OctaCity", "revision": None}
        self.receipt = {"project": self.project, "configuration": self.retained_configuration["reference"]}
        for name, value in {
            "factory-triage-installation": self.installation,
            "factory-triage-resources": {"project": self.project, "repository": self.repository},
            "factory-triage-assets": {"profiles": str(self.profiles), "agent_profile": str(self.policy), "issue_mcp_readers": str(self.readers)},
            "factory-triage": self.receipt,
            "factory-github-connection": {"project_id": self.project},
        }.items():
            stand._private_json(self.root / "evidence" / (name + ".json"), value)

    def _readers(self, name, token):
        base = Path(self.fixture.temporary.name)
        credential = base / (name + "-credential")
        credential.write_text("ocmcp.recovery." + token * 32)
        credential.chmod(0o600)
        path = base / (name + "-readers.json")
        path.write_text(json.dumps({"version": 1, "readers": [{"id": "recovery", "project_id": self.project,
            "credential_file": str(credential), "expires_at_unix_ms": time.time_ns() // 1000000 + 3600000}]}))
        path.chmod(0o600)
        return path

    def _update(self, readers):
        with lifecycle.LifecycleState(self.root) as owner, mock.patch.object(fixtures.CONFIGURATOR, "_require_apple_silicon"):
            with updates.factory_installation_update(self.root, self.fixture.installation, owner=owner,
                    factory_profiles=self.profiles, factory_agent_profile=self.policy,
                    factory_issue_mcp_readers=readers, preflight=lambda _: None, stop=lambda: None):
                pass

    def _resume(self, *arguments, expected_error=None, preflight=None, snapshot=None):
        execute = subprocess.run

        def artifact_process(command, *args, **options):
            if command[:2] == ["docker", "ps"]:
                return subprocess.CompletedProcess(command, 0)
            if command[0] == "docker":
                return types.SimpleNamespace(stdout="ab" * 32 + "  adapter\n", returncode=0)
            return execute(command, *args, **options)

        def start_agent(root, native, **options):
            fixtures.CONFIGURATOR.generate_agent_configuration(root, native,
                factory_agent_profile=options["factory_agent_profile"], host_system="Darwin", host_machine="arm64")
            return types.SimpleNamespace(state="registered", pid=42)

        output, errors = io.StringIO(), io.StringIO()
        # Recovery uses a supported native host fixture, independently of the test runner.
        with mock.patch.object(fixtures.CONFIGURATOR, "_require_apple_silicon"), \
                mock.patch.object(stand.launcher, "_prepare_native_installation",
                                  return_value=stand.launcher.NativeInstallation(self.fixture.installation, {}, snapshot)), \
                mock.patch.object(stand.launcher, "_build_images"), \
                mock.patch.object(stand, "install_runtime_executable", return_value={}), \
                mock.patch.object(stand.triage, "prepare_guest_image", return_value="registry.example/worker@sha256:" + "c" * 64), \
                mock.patch.object(stand.launcher, "_run_compose"), \
                mock.patch.object(updates, "validate_factory_installation", side_effect=preflight), \
                mock.patch.object(stand.launcher.bootstrapper, "bootstrap", return_value=types.SimpleNamespace(state="registered")), \
                mock.patch.object(stand.launcher.agent_starter, "start_agent", side_effect=start_agent), \
                mock.patch.object(stand.integration, "LocalStandClient", return_value=self.management_client), \
                mock.patch.object(stand.delivery, "stage", self.stage_delivery), \
                mock.patch.object(stand.delivery, "resolve_observation_schemas", side_effect=lambda contracts:
                    [stand.triage._reference("factory.command-observation") for _ in contracts]), \
                mock.patch.object(stand.delivery, "publish_roles", self.publish_delivery_roles), \
                mock.patch.object(subprocess, "run", side_effect=artifact_process), \
                redirect_stdout(output), redirect_stderr(errors):
            code = stand.main(["--root", str(self.root), *arguments])
        if expected_error is not None:
            self.assertEqual(code, 1)
            self.assertIn(expected_error, errors.getvalue())
            return
        self.assertEqual(code, 0, errors.getvalue())
        self.assertEqual(json.loads(output.getvalue().splitlines()[-1]), self.receipt)

    def test_resume_retires_old_observation_schemas_before_server_preflight_and_archives_the_original(self):
        from test_factory_delivery_setup import fixture_delivery_schemas

        catalog = json.loads(self.profiles.read_text())
        contract = stand.delivery._observation(stand.triage._reference("criterion"),
            fixture_delivery_schemas()["test_observation"], protected=False)
        legacy = {"identity": stand.triage._reference("old-observer"), "observation_contract": contract,
            "outputs": [{"output_kind": "report", "schema": {
                "identity": "factory.command-observation", "version": "v1", "digest": "a" * 64}}]}
        catalog["commands"] = [legacy]
        catalog["protected_validation"] = [{"profiles": [copy.deepcopy(legacy)]}]
        self.profiles.write_text(json.dumps(catalog))
        self._update(self.readers)
        receipt = (self.root / "evidence/factory-triage.json").read_bytes()
        seen = []
        def preflight(staging, _image):
            active = json.loads((staging / "config/server/factory-profiles.json").read_text())
            self.assertEqual(active.get("commands"), [])
            self.assertEqual(active.get("protected_validation"), [])
            seen.append(active)
        self._resume(preflight=preflight)
        self.assertTrue(seen, "the replacement is checked before starting the new server")
        archives = [json.loads(path.read_text()) for path in (self.root / "evidence").glob("factory-runtime-catalog-*.json")]
        self.assertTrue(any(item.get("commands") == [legacy] for item in archives))
        self.assertEqual((self.root / "evidence/factory-triage.json").read_bytes(), receipt)

    def test_resume_qualifies_native_compilers_before_starting_the_new_server(self):
        import shutil
        from test_factory_delivery_setup import model_installation_fixture

        catalog = json.loads(self.profiles.read_text())
        legacy = model_installation_fixture()[0]["codex"][0]
        legacy["build_configuration"]["project_id"] = self.project
        legacy["toolchain"]["plugin"] = stand.triage._reference("codex", "0.9.0", "19" * 32)
        catalog["codex"] = [legacy]
        self.profiles.write_text(json.dumps(catalog))
        self._update(self.readers)
        candidate = self.root.parent / "native-next"
        shutil.copytree(self.fixture.installation, candidate)
        self.fixture.installation = candidate
        policy = candidate / "job-spec-policy.json"
        native = json.loads(policy.read_text())
        native["octa"] = {"version": "0.10.0", "plugin_digests": {"codex": "20" * 32}}
        policy.write_text(json.dumps(native))
        self.fixture._write_manifest()
        receipt = (self.root / "evidence/factory-triage.json").read_bytes()
        checked = []

        def preflight(staging, _image):
            active = json.loads((staging / "config/server/factory-profiles.json").read_text())
            self.assertEqual(active["codex"], [], "a retired plugin must not abort native server startup")
            checked.append(True)

        self._resume(preflight=preflight)

        self.assertTrue(checked)
        archives = [json.loads(path.read_text()) for path in (self.root / "evidence").glob("factory-runtime-catalog-*.json")]
        self.assertTrue(any(item.get("codex") == [legacy] for item in archives))
        self.assertEqual((self.root / "evidence/factory-triage.json").read_bytes(), receipt)
        self.assertEqual(self.source_publications, [])

    def test_resume_with_a_busy_model_session_preserves_the_retained_installation(self):
        before = fixtures.CONFIGURATOR.read_factory_agent_profile(self.policy)["factory_permissions"]
        with mock.patch.object(stand.model_session, "check_access",
                side_effect=stand.model_session.ModelSessionBusy("Stand model session is in use")):
            self._resume()
        with tempfile.TemporaryDirectory(dir=self.root) as temporary:
            installed = updates.installed_factory_inputs(self.root, Path(temporary))
            after = fixtures.CONFIGURATOR.read_factory_agent_profile(installed["factory_agent_profile"])
        self.assertEqual(after["factory_permissions"], before)
        self.assertEqual(json.loads((self.root / "evidence/factory-triage.json").read_text()), self.receipt)

    def test_resume_installs_session_access_check_without_changing_retained_grants(self):
        home = stand.model_session.session_directory(self.root)
        with stand.state.private_umask():
            home.mkdir(parents=True, mode=0o700)
        for name, value in (("auth.json", {"auth_mode":"chatgpt", "tokens": {
                "access_token":"stand-session", "refresh_token":"stand-refresh"}}),
                ("session.json", {**stand.model_session.SESSION_OWNER,
                    "executable":str(Path(self.fixture.temporary.name) / "codex")})):
            stand._private_json(home / name, value)
        reference = stand.model_session.credential_reference(self.root)
        reference.pop("access_check")
        original = fixtures.CONFIGURATOR.read_factory_agent_profile(self.policy)
        original["factory_credential_profiles"] = {"selected-model": reference}
        self.policy.write_text("\n".join(f"{key} = {fixtures.CONFIGURATOR._toml_value(value)}"
            for key, value in original.items()) + "\n")
        self._update(self.readers)

        self._resume()
        with tempfile.TemporaryDirectory(dir=self.root) as temporary:
            inputs = updates.installed_factory_inputs(self.root, Path(temporary))
            updated = fixtures.CONFIGURATOR.read_factory_agent_profile(inputs["factory_agent_profile"])
        self.assertEqual(updated["factory_permissions"], original["factory_permissions"])
        self.assertEqual(updated["factory_credential_profiles"]["selected-model"],
            stand.model_session.credential_reference(self.root))
        self._resume()
        self.assertEqual(self.source_publications, [])
        before = (self.root / "config/server/factory-profiles.json").read_bytes()
        self._resume()
        self.assertEqual((self.root / "config/server/factory-profiles.json").read_bytes(), before)

    def test_rebuild_retries_exact_legacy_provisioning_without_republishing_retained_state(self):
        before = (self.root / "evidence/factory-triage.json").read_bytes()
        self.fail_policy_request = True
        self._resume(expected_error="HTTP 503")
        self._resume()
        self.assertEqual(len(self.policy_requests), 2)
        self.assertEqual(self.policy_requests[0], self.policy_requests[1])
        path, key, request = self.policy_requests[1]
        self.assertEqual(path, f"/api/v1/projects/{self.project}/factory-policies/provision")
        self.assertTrue(key)
        self.assertEqual(request["designated_access"]["identity"], "triage-ceiling")
        self.assertNotEqual(request["designated_access"]["digest"], "06" * 32)
        self.assertEqual(request["legacy_references"], [
            {"kind": "launch", "reference": self.retained_configuration["admission_policy"]},
            {"kind": "access", "reference": self.retained_configuration["permission_ceiling"]},
        ])
        self.assertEqual((self.root / "evidence/factory-triage.json").read_bytes(), before)
        self.assertEqual(self.source_publications, [])
        self.assertEqual(self.policy_defaults, {"version": 4, "launch_policy": None, "access_profile": None})

    def test_default_resume_installs_the_local_writer_without_republishing_pipeline_state(self):
        catalog = json.loads(self.profiles.read_text())
        ceiling, = [row for row in catalog['projects'][0]['references'] if row['alias'] == 'triage-ceiling']
        self.profiles.write_text(json.dumps(catalog))
        self._update(self.readers)
        receipt = (self.root / 'evidence/factory-triage.json').read_bytes()
        self._resume()
        installed = json.loads((self.root / 'config/server/factory-profiles.json').read_text())
        installed_ceilings = [row for row in installed['projects'][0]['references'] if row['kind'] == 'permission_ceiling']
        current, = [row for row in installed_ceilings if row['alias'] == 'triage-ceiling']
        self.assertEqual(current['reference'], ceiling['reference'])
        self.assertIn(ceiling['reference'], [row['reference'] for row in installed_ceilings])
        writer, = installed['issue_classification_actions']
        self.assertEqual(writer['principal'], 'local-stand-gateway')
        self.assertEqual((self.root / 'evidence/factory-triage.json').read_bytes(), receipt)
        self.assertEqual(self.source_publications, [])
        before = (self.root / 'config/server/factory-profiles.json').read_bytes()
        self._resume()
        self.assertEqual((self.root / 'config/server/factory-profiles.json').read_bytes(), before)

    def test_default_resume_accepts_a_catalog_larger_than_a_fixture_receipt_without_republishing_state(self):
        self._resume()
        catalog = self.root / "config/server/factory-profiles.json"
        # Whitespace grows a valid installed catalog without introducing unrelated capabilities.
        payload = b" " * (128 * 1024) + catalog.read_bytes()
        self.assertLess(len(payload), stand.server_config.MAX_FACTORY_PROFILE_BYTES)
        self.profiles.write_bytes(payload)
        self._update(self.readers)
        self.assertEqual(catalog.read_bytes(), payload)
        receipt = self.root / "evidence/factory-triage.json"
        original_receipt = receipt.read_bytes()
        for _ in range(2):
            self._resume()
            self.assertEqual(catalog.read_bytes(), payload)
            self.assertEqual(receipt.read_bytes(), original_receipt)
        self.assertEqual(self.source_publications, [])

    def test_default_resume_keeps_the_smaller_fixture_receipt_size_limit(self):
        receipt = self.root / "evidence/factory-triage.json"
        receipt.write_bytes(b" " * (128 * 1024) + receipt.read_bytes())
        before = receipt.read_bytes()
        self._resume(expected_error="Factory fixture receipt has an invalid size")
        self.assertEqual(receipt.read_bytes(), before)

    def test_bootstrap_uses_the_networks_owned_by_its_compose_project(self):
        execute = subprocess.run
        def spawn(arguments, **options):
            if arguments[0] != 'docker':
                return execute(arguments, **options)
            self.assertEqual(arguments[:2], ['docker', 'run'])
            self.assertIn('name=stand-contract_stand,alias=server', arguments)
            self.assertIn('stand-contract_edge', arguments)
            raise OSError('stop at the process boundary')
        with mock.patch.object(stand.launcher, 'PROJECT_NAME', 'stand-contract'), \
                mock.patch.object(subprocess, 'run', side_effect=spawn):
            with self.assertRaisesRegex(OSError, 'stop at the process boundary'):
                with stand.bootstrap_server(self.root, self.fixture.installation):
                    self.fail('no bootstrap process was started')

    def test_default_resume_uses_the_retained_custom_code_repository(self):
        path = self.root / "evidence/factory-triage-installation.json"
        self.installation["source"] = "https://github.com/Example/Code"
        path.write_text(json.dumps(self.installation))
        before = path.read_bytes()
        self._resume()
        self.assertEqual(path.read_bytes(), before)

    def test_default_resume_keeps_the_issue_connection_when_the_same_repository_monitors_prs(self):
        catalog_path = self.root / "config/integrations/catalog.json"
        catalog = json.loads(catalog_path.read_bytes())
        issues, = catalog["installations"]
        issue_resource, = issues["resources"]
        catalog["installations"].insert(0, {
            **issues,
            "installation": {"identity": "github-pr-review-installation", "version": "v1", "digest": "cd" * 32},
            "resources": [{
                **issue_resource,
                "reference": {"identity": "github-pr-review", "version": "v1", "digest": "cd" * 32},
                "capabilities": [{"purpose": "repository_read"}],
            }],
        })
        catalog_path.write_text(json.dumps(catalog), encoding="utf-8")
        connection_path = self.root / "evidence/factory-github-connection.json"
        before = catalog_path.read_bytes(), connection_path.read_bytes()

        self._resume("--github-repository", issue_resource["locator"])

        self.stage_delivery.assert_called_once()
        self.assertEqual(integrations.installed_github_resource(self.root)["resource"], issue_resource)
        self.assertEqual((catalog_path.read_bytes(), connection_path.read_bytes()), before)
        self.assertEqual(self.source_publications, [])

    def test_default_start_installs_delivery_roles_without_an_issue_or_test_pack(self):
        before = (self.root / "evidence/factory-triage.json").read_bytes()
        with mock.patch.object(stand.delivery, "read_test_pack") as read_pack:
            self._resume()
        read_pack.assert_not_called()
        self.stage_delivery.assert_called_once()
        self.publish_delivery_roles.assert_called_once()
        self.assertEqual((self.root / "evidence/factory-triage.json").read_bytes(), before)

    def test_default_stand_seeds_delivery_after_installing_explicit_publication_authority(self):
        token = self.root / "delivery-test-token"
        token.write_text("fixture-token\n")
        token.chmod(0o600)
        profiles = {"delivery-coder": {"reference": {"id": "coder"}}}
        self.publish_delivery_roles.return_value = profiles
        snapshot = stand.launcher.BuildSnapshot.capture(stand.launcher.REPOSITORY)
        calls = []
        self.publish_delivery_roles.side_effect = lambda *_: calls.append("roles") or profiles
        with mock.patch.object(stand.delivery, "provision_access_profile", side_effect=lambda *_: calls.append("access")), \
                mock.patch.object(stand.factory_stand_flow, "publish_delivery", create=True,
                                  side_effect=lambda *_, **_options: calls.append("publication")) as publish:
            self._resume("--delivery-write-directory", "ui", "--delivery-target-branch", "main",
                         "--delivery-token-file", str(token), snapshot=snapshot)
        self.assertEqual(calls, ["roles", "access", "publication"])
        self.assertEqual(publish.call_args.args[1:3], (self.project, self.repository))
        self.assertEqual(publish.call_args.args[4:], (profiles, ["ui"]))
        self.assertIs(publish.call_args.kwargs["snapshot"], snapshot)
        self.assertIs(self.stage_delivery.call_args.kwargs["snapshot"], snapshot)
        self.assertEqual(self.source_publications, [])

    def test_default_start_provisions_triage_and_delivery_access_with_one_standard_launch(self):
        triage_permissions = {"secret_profiles": ["triage-model", "triage-mcp"]}
        delivery_permissions = {"mounts": [{"root": "/workspace/source", "mode": "read_write"}],
            "plugins": [{"identity": "shell", "version": "v1", "digest": "07" * 32}],
            "secret_profiles": ["delivery-model", "stand-delivery-github"]}
        self.policy_service = PolicyManagement(self.project, triage_permissions)
        launch = self.policy_service.launch
        catalog = json.loads(self.profiles.read_text())
        catalog["projects"][0]["references"].append({"kind": "permission_ceiling", "alias": "delivery-ceiling-installed",
            "reference": {"identity": "delivery-ceiling-installed", "version": "v1", "digest": "08" * 32},
            "metadata": {"permission_declarations": delivery_permissions}})
        self.profiles.write_text(json.dumps(catalog))
        self._update(self.readers)
        retained = copy.deepcopy(self.retained_configuration)
        self._resume()
        base = f"/api/v1/projects/{self.project}/factory-policies"
        policies = self.management_client.get(base)
        self.assertEqual({(x['reference']['kind'], x['name']) for x in policies['items']},
            {('launch', 'Standard'), ('access', 'Triage'), ('access', 'Delivery')})
        delivery = next(x['reference']['reference'] for x in policies['items'] if x['name'] == 'Delivery')
        record = self.management_client.get(f"{base}/access/{delivery['id']}/versions/{delivery['version']}")['policy']
        self.assertEqual(record['policy']['definition']['permissions'], delivery_permissions)
        defaults = self.management_client.get(base + '/defaults')['defaults']
        self.assertEqual(defaults['launch_policy'], launch['policy']['reference'])
        self.assertNotEqual(defaults['access_profile'], delivery)
        self._resume()
        self.assertEqual(self.management_client.get(base), policies)
        self.assertEqual(self.management_client.get(base + '/defaults')['defaults'], defaults)
        self.assertEqual(self.retained_configuration, retained)

    def test_resume_reports_unresolved_policy_and_rechecks_after_catalog_repair(self):
        self.legacy_access_available = False
        self._resume(expected_error="retained-access")
        self.legacy_access_available = True
        self._resume()
        self.assertNotEqual(self.policy_requests[0][1], self.policy_requests[-1][1])
        self.assertEqual(self.policy_requests[0][2], self.policy_requests[-1][2])
        self._resume()
        self.assertEqual(self.policy_requests[-1][1], self.policy_requests[0][1])

    def test_resume_reports_missing_retained_triage_configuration_without_republishing(self):
        receipt = self.root / "evidence/factory-triage.json"
        saved_receipt = receipt.read_bytes()
        configuration = self.retained_configuration
        reference = configuration["reference"]
        self.retained_configuration = None

        self._resume(expected_error=(
            f"Triage Configuration {reference['id']} v{reference['version']} for Project {self.project} "
            "was not found (HTTP 404). Restore the PostgreSQL data matching this stand's installation receipt"
        ))

        self.assertEqual(receipt.read_bytes(), saved_receipt)
        self.assertEqual(self.policy_requests, [])
        self.assertEqual(self.source_publications, [])
        self.stage_delivery.assert_not_called()
        self.retained_configuration = configuration
        self._resume()

    def test_technical_installation_leaves_pipeline_authoring_to_the_console(self):
        self._first_publication(seed_example=False)

    def test_first_publication_starts_with_the_same_pinned_vcs_bundle_as_its_bootstrap(self):
        self._first_publication(seed_example=True)

    def test_interrupted_v4_flow_finishes_configuration_and_source_through_default_cli(self):
        self._first_publication(seed_example=True, recover_v4=True)
        self.assertEqual(len(self.configuration_publications), 1)
        self.assertEqual(self.configuration_publications[0]["definition"]["flow"], self.published_flow["flow"])
        self.assertEqual(len(self.source_publications), 1)
        self.assertEqual(len(self.source_requests), 1)
        self.assertTrue(self.source_requests[0][0])
        source = self.source_publications[0][2]["intent"]["inputs"][0]["definition"]
        self.assertEqual(source["target"], self.receipt["configuration"])
        self.assertFalse(source["enabled"])

    def _first_publication(self, *, seed_example, recover_v4=False):
        import tomllib
        (self.root / "evidence/factory-triage.json").unlink()
        # Resource preparation is resumable before the first pipeline publication.
        # The initial private bundle is created by the real configurator below.
        import shutil
        shutil.rmtree(self.root / "config/server")
        shutil.rmtree(self.root / "config/integrations")
        self.retained_configuration = None
        self.policy_defaults.update(
            launch_policy={"project_id": self.project, "id": str(uuid.uuid4()), "version": 1, "digest": "01" * 32},
            access_profile={"project_id": self.project, "id": str(uuid.uuid4()), "version": 1, "digest": "02" * 32},
        )
        self.provisioned_defaults = {**self.policy_defaults, "version": 3,
            "access_profile": {**self.policy_defaults["access_profile"], "version": 2, "digest": "04" * 32}}
        settings = self.root / "triage/runtime-settings.json"
        stand._private_json(settings, {"permissions": {}})
        assets = self.root / "evidence/factory-triage-assets.json"
        value = json.loads(assets.read_text())
        value["runtime_settings"] = str(settings)
        assets.write_text(json.dumps(value))
        published = {"configuration": self.receipt["configuration"]} if seed_example else {"flow": None, "configuration": None, "input": None}
        selection = {}
        if recover_v4:
            namespace = uuid.UUID(self.installation["namespace"])
            flow = {"id": str(uuid.uuid5(namespace, "flow/triage/manual-v1")), "version": 1, "digest": "a4" * 32}
            config = {"project_id": self.project, "id": stand._seed_configuration_id(namespace), "version": 1}
            source_id = str(uuid.uuid5(namespace, "input/triage"))
            self.published_flow = {"project_id": self.project,
                "flow": {"closure": {"root": flow}, "limits": {}, "data_schemas": []}}
            published = {"flow": flow, "configuration": config,
                "input": {"project_id": self.project, "id": source_id, "version": 1}}
            selection = {"configuration": {"admission_policy": {"project_policy": self.policy_defaults["launch_policy"]},
                "permission_ceiling": {"project_policy": self.policy_defaults["access_profile"]}},
                "repository": {"id": self.repository}, "input": {"id": source_id, "connection": {"access_version": 1}}}
        self.receipt = {"schema_version": 1, "origin": stand.bootstrap.DEFAULT_ORIGIN,
            "project": self.project, "profiles": {}, "context": {}, **published}
        with mock.patch.object(stand, "install_repository", side_effect=lambda root, repository, **_:
                integrations.configure_integrations(root, repository, native_repository_id="1234", adapter_digest="ab" * 32,
                    preparation_mapping=stand.triage.preparation_mapping(self.project))), \
                mock.patch.object(stand, "ensure_github_connection", return_value={}), \
                mock.patch.object(stand, "publish_triage_roles", return_value={}), \
                mock.patch.object(stand, "publish_triage_context", return_value={}), \
                mock.patch.object(stand.triage, "pipeline_selection", return_value=selection) as select, \
                mock.patch.object(stand, "publish_triage", **({"wraps": stand.publish_triage} if recover_v4 else
                    {"return_value": published})) as publish:
            if recover_v4:
                receipt = self.root / "evidence/factory-triage.json"
                self.fail_configuration_response = True
                self._resume("--github-repository", "Example/Tickets", expected_error="HTTP 503")
                self.assertIsNotNone(self.retained_configuration)
                self.assertFalse(receipt.exists())
                self.assertEqual(self.source_requests, [])
                self.fail_source_response = True
                self._resume("--github-repository", "Example/Tickets", expected_error="HTTP 503")
                self.assertFalse(receipt.exists())
                self.assertEqual(len(self.source_publications), 1)
                selection["input"]["connection"]["access_version"] = 2
                retained_source, = self.retained_sources.values()
                target = retained_source["definition"]["definition"]["target"]
                retained_source["definition"]["definition"]["target"] = {**target, "version": 2}
                self._resume("--github-repository", "Example/Tickets",
                    expected_error="differs from its retained identity or Configuration")
                self.assertFalse(receipt.exists())
                retained_source["definition"]["definition"]["target"] = target
            self._resume("--github-repository", "Example/Tickets", *([] if seed_example else ["--no-example-pipeline"]))
            if recover_v4:
                self.assertEqual(json.loads(receipt.read_text())["input"], self.receipt["input"])
            if not seed_example or recover_v4:
                self._resume()
        self.assertEqual(publish.call_count, (2 if recover_v4 else 1) if seed_example else 0)
        self.assertGreaterEqual(len(self.policy_requests), 1)
        self.assertEqual(self.policy_requests[0][2]["legacy_references"], [])
        if seed_example:
            self.assertEqual(select.call_args_list[0].kwargs["policy_defaults"], self.policy_defaults)
            if recover_v4:
                self.assertEqual([call.kwargs["policy_defaults"] for call in select.call_args_list[1:]], [None])
        else:
            select.assert_not_called()
        configured = tomllib.loads((self.root / "config/server/server.toml").read_text())
        self.assertEqual(configured["vcs_integrations"][0]["integration_id"],
            str(uuid.uuid5(uuid.UUID(self.installation["namespace"]), "source")))

    def test_resume_adds_missing_classification_guidance_once_and_preserves_operator_revisions(self):
        # Place the matching document beyond the first catalog page on later resumes.
        self.documents.extend({"project_id": self.project, "name": f"Other document {i}",
            "artifact": {"artifact_id": str(uuid.uuid4()), "content_digest": "a" * 64, "encoded_size": 1},
            "published_at": 0, "expires_at": 9999999999999} for i in range(25))
        self._resume()
        rules, = self.document_publications
        self.assertEqual(rules["name"], "Правила классификации Issue")
        self.assertIn("## risk", rules["content"])
        self._resume()
        self.assertEqual(self.document_publications, [rules], "restart must not duplicate seeded guidance")
        path = f"/api/v1/projects/{self.project}/input-documents"
        edited = self.management_client.post(path, "operator-rules", {
            "name": rules["name"], "content": "# Operator classification rules\nPreserve this independent revision."})
        before = copy.deepcopy(self.documents)
        self._resume()
        self.assertEqual(self.documents, before)
        self.assertEqual(len(self.document_publications), 2, "restart must not republish over operator guidance")
        self.assertEqual(self.documents[-1]["artifact"], edited["artifact"])
        self.assertEqual(self.source_publications, [], "installing guidance must not activate intake")

    def test_resume_restores_expired_classification_guidance_and_retries_one_publication(self):
        self._resume()
        expired = copy.deepcopy(self.documents[0])
        retained = (self.root / "evidence/factory-triage.json").read_bytes()
        self.document_now = expired["expires_at"]
        self.fail_document_response = True
        self.management_client = stand.bootstrap.BootstrapClient(stand.BootstrapTransport(self.management.server_port),
            stand.bootstrap.RetryPolicy(attempts=2, timeout_seconds=2, initial_delay_seconds=0))
        self._resume()
        path = f"/api/v1/projects/{self.project}/input-documents?limit=25"
        available = self.management_client.get(path)["items"]
        self.assertEqual(len(available), 1, "restart must restore expired guidance as an available document")
        restored, = available
        self.assertEqual(restored["name"], "Правила классификации Issue")
        self.assertNotEqual(restored["artifact"]["artifact_id"], expired["artifact"]["artifact_id"])
        self.assertGreater(restored["expires_at"], self.document_now)
        self.assertEqual(len(self.document_publications), 2, "a lost reply must not duplicate the restored document")
        self.assertEqual(self.document_requests[-2], self.document_requests[-1], "HTTP retry must preserve the intent and key")
        self._resume()
        self.assertEqual(self.management_client.get(path)["items"], [restored])
        self.assertEqual(len(self.document_publications), 2)
        self.assertEqual(self.documents[0], expired, "restoration must not renew the old publication or its Flow pins")
        self.assertEqual((self.root / "evidence/factory-triage.json").read_bytes(), retained)
        self.assertEqual(self.source_publications, [], "restoration must not activate intake")

    def test_default_resume_adds_pinned_vcs_without_replacing_existing_resources_or_credentials(self):
        import tomllib
        before = self.receipt.copy()
        credential = self.fixture.credential.read_bytes()
        self._resume()
        configured = tomllib.loads((self.root / "config/server/server.toml").read_text())
        self.assertEqual(configured["vcs_adapter_registry"], "/usr/local/lib/octacity/vcs")
        self.assertEqual(configured["vcs_integrations"], [{
            "integration_id": str(uuid.uuid5(uuid.UUID(self.installation["namespace"]), "source")),
            "adapter_id": "git", "adapter_sha256": "ab" * 32, "credential_handle": "anonymous"}])
        self.assertEqual(json.loads((self.root / "evidence/factory-triage.json").read_text()), before)
        self.assertEqual(self.fixture.credential.read_bytes(), credential)
        integrated = tomllib.loads((self.root / "config/integrations/server.toml").read_text())
        self.assertEqual(integrated["vcs_integrations"], configured["vcs_integrations"])
        self._resume()
        self.assertEqual(tomllib.loads((self.root / "config/server/server.toml").read_text()), configured)

    def test_vcs_upgrade_retries_exhausted_enabled_source_through_versioned_publication(self):
        definition = {"enabled": True, "target": {"id": self.receipt["configuration"]["id"], "version": 2},
            "predicate": {"state": "open", "all_of": ["triage-test"]}, "reporter": None}
        for number, enabled, exhausted in ((1, True, True), (2, False, True), (3, True, False), (4, True, True)):
            identity = str(uuid.uuid5(uuid.NAMESPACE_OID, str(number)))
            self.source_records.append({"kind": "input", "definition": {"id": identity, "version": 4,
                "project_id": self.project, "definition": {**definition, "enabled": enabled}}})
            self.source_diagnostics[identity] = {"scan": {"schedule": {"exhausted": exhausted, "failure": "transient"}}}
        self.source_records.append({"kind": "group", "definition": {
            "members": [self.source_records[-1]["definition"]]}})
        self.fail_policy_request = True
        self._resume(expected_error="HTTP 503")
        self.assertEqual(self.source_publications, [])
        self._resume()
        self.assertEqual(len(self.source_publications), 1)
        path, precondition, request = self.source_publications[0]
        original = self.source_records[0]["definition"]
        self.assertIn(original["id"], path)
        self.assertEqual(precondition, '"4"')
        self.assertEqual(request, {"intent": {"project_id": self.project, "group": None, "inputs": [{
            "id": original["id"], "expected_version": 4, "definition": definition}]}})
        self._resume()
        self.assertEqual(len(self.source_publications), 1, "unchanged installation must not reset attempts repeatedly")

    def test_resume_rejects_an_explicitly_different_code_repository_without_replacing_the_selection(self):
        path = self.root / "evidence/factory-triage-installation.json"
        before = path.read_bytes()
        output, errors = io.StringIO(), io.StringIO()
        with redirect_stdout(output), redirect_stderr(errors):
            code = stand.main(["--root", str(self.root), "--source-repository", "https://github.com/Example/Other"])
        self.assertEqual(code, 1)
        self.assertIn("another selected code source", errors.getvalue())
        self.assertEqual(path.read_bytes(), before)

    def test_default_resume_keeps_the_current_reviewed_installation_after_an_explicit_update(self):
        self._resume()
        self.profiles.write_bytes((self.root / "config/server/factory-profiles.json").read_bytes())
        renewed = self._readers("renewed", "cd")
        updated_policy = self.policy.with_name("renewed-agent-policy.toml")
        updated_policy.write_text(self.policy.read_text().replace("mcp.example", "reviewed.mcp.example"))
        updated_policy.chmod(0o600)
        self.policy = updated_policy
        self._update(renewed)
        installed = self.root / "config"
        before = {path.relative_to(installed): path.read_bytes() for path in installed.rglob("*") if path.is_file()}
        credential = self.fixture.credential.read_bytes()
        self._resume()
        self.assertEqual({path.relative_to(installed): path.read_bytes() for path in installed.rglob("*") if path.is_file()}, before)
        self.assertEqual(self.fixture.credential.read_bytes(), credential)
        self.assertEqual((installed / "server/factory-issue-mcp-0000-credential").read_text(), "ocmcp.recovery." + "cd" * 32)

    def test_installation_update_rejects_redefining_an_exact_access_ceiling(self):
        catalog = json.loads(self.profiles.read_text())
        ceiling, = catalog["projects"][0]["references"]
        ceiling["metadata"]["permission_declarations"]["network_hosts"] = ["new.example"]
        self.profiles.write_text(json.dumps(catalog))
        with self.assertRaisesRegex(stand.state.StateError, "access ceiling.*triage-ceiling"):
            self._update(self.readers)

    def test_additive_update_rejects_an_installation_replaced_after_its_inputs_were_selected(self):
        expected = updates._snapshot(self.root / "config")
        self._update(self._readers("newer", "cd"))
        before = updates._snapshot(self.root / "config")
        preflight, stop = mock.Mock(), mock.Mock()
        with lifecycle.LifecycleState(self.root) as owner:
            with self.assertRaisesRegex(stand.state.StateError, "installation changed before update"):
                with updates.factory_installation_update(self.root, self.fixture.installation, owner=owner,
                        factory_profiles=self.profiles, factory_agent_profile=self.policy,
                        preflight=preflight, stop=stop, expected_configuration=expected):
                    self.fail("stale inputs must not replace a newer installation")
        preflight.assert_not_called()
        stop.assert_not_called()
        self.assertEqual(updates._snapshot(self.root / "config"), before)
