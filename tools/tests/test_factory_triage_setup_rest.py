"""Opt-in qualification of the default setup against current ordinary Server owners.

Uses an isolated database in the task's disposable PostgreSQL and its S3 peer.
No Agent, inference, Source activation or provider mutation is dispatched here.
"""
from contextlib import contextmanager
import hashlib
import copy
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch
from urllib.parse import urlsplit, urlunsplit
import uuid

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import bootstrap_local_stand as bootstrap
import factory_local_runtime as runtime
import factory_local_stand as stand
import factory_stand_policy
import factory_triage_setup as triage


@contextmanager
def server(root, installation, binary, environment, database, profiles=None, readers=None):
    configured = stand.server_config.generate_server_configuration(root, installation,
        factory_profiles=profiles, factory_issue_mcp_readers=readers)
    offline = root / ("offline-" + uuid.uuid4().hex)
    private = offline / "secrets"
    shutil.copytree(Path(configured["config"]).parent, private)
    for filename in stand.initializer.CREDENTIAL_FILES.values():
        shutil.copyfile(root / "secrets" / filename, private / filename)
        (private / filename).chmod(0o600)
    url = urlsplit(environment["OCTACITY_POSTGRES_URL"])
    (private / "postgres-url").write_text(urlunsplit((url.scheme, url.netloc, "/" + database, url.query, url.fragment)))
    (private / "object-access-key").write_text(environment["OCTACITY_MINIO_ACCESS_KEY"])
    (private / "object-secret-key").write_text(environment["OCTACITY_MINIO_SECRET_KEY"])
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = listener.getsockname()[1]
    text = Path(configured["config"]).read_text()
    text = text.replace('management_bind = "0.0.0.0:8080"', f'management_bind = "127.0.0.1:{port}"')
    text = text.replace('agent_bind = "0.0.0.0:8081"\n', '').replace('cache_bind = "0.0.0.0:8082"\n', '')
    text = text.replace('/run/octacity-secrets/', str(private) + '/')
    text = text.replace('/run/octacity/job-spec-policy.json', str(Path(configured["job_spec_policy"])))
    text = text.replace(stand.initializer.gateway_origin("objects.localhost"), environment["OCTACITY_MINIO_ENDPOINT"])
    if profiles is not None:
        # Match the ordinary stand's verified local save authority without
        # installing an external provider or activating its consumers.
        text += (f'\n[integration_management]\nsocket_path = "{offline / "management.sock"}"\n'
                 f'peer_uid = {os.getuid()}\nprincipal = "{triage.MANAGEMENT_PRINCIPAL}"\n')
    config = offline / "server.toml"
    config.write_text(text)
    config.chmod(0o600)
    log = offline / "server.log"
    with log.open("wb") as output:
        log.chmod(0o600)
        process = subprocess.Popen([binary, "run", str(config)], stdout=output, stderr=subprocess.STDOUT,
            env={"PATH": os.defpath})
        client = bootstrap.BootstrapClient(stand.BootstrapTransport(port,
            max_response_bytes=bootstrap.MAX_MANAGEMENT_RESPONSE_BYTES),
            bootstrap.RetryPolicy(attempts=1, timeout_seconds=2, initial_delay_seconds=0))
        try:
            deadline = time.monotonic() + 25
            while True:
                try:
                    client.ready()
                    break
                except (OSError, bootstrap.BootstrapError):
                    if process.poll() is not None or time.monotonic() >= deadline:
                        raise AssertionError("qualification Server did not become ready: " + log.read_text()[-6000:])
                    time.sleep(0.1)
            yield client
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=5)


@unittest.skipUnless(os.environ.get("OCTACITY_TEST_TRIAGE_SERVER") and os.environ.get("OCTACITY_TEST_TRIAGE_ENV"),
                     "requires current Server and task-owned PostgreSQL/S3 peers")
class FactoryTriageSetupRestTests(unittest.TestCase):
    def test_default_resources_runtime_roles_context_and_disabled_flow_use_ordinary_owners(self):
        binary = os.environ["OCTACITY_TEST_TRIAGE_SERVER"]
        environment = json.loads(Path(os.environ["OCTACITY_TEST_TRIAGE_ENV"]).read_text())
        database = "triage84_" + uuid.uuid4().hex
        user = urlsplit(environment["OCTACITY_POSTGRES_URL"]).username
        postgres = os.environ["OCTACITY_TEST_TRIAGE_POSTGRES"]
        psql = ["docker", "exec", postgres, "psql", "-U", user, "-d", "postgres", "-v", "ON_ERROR_STOP=1", "-c"]
        subprocess.run([*psql, f'CREATE DATABASE "{database}"'], check=True, capture_output=True)
        try:
            with tempfile.TemporaryDirectory(prefix="oc-rest-", dir="/tmp") as temporary:
                base = Path(temporary).resolve()
                root = base / "stand"
                stand.initializer.initialize(root)
                installation = base / "native"
                installation.mkdir(mode=0o700)
                policy = {"source": {"provider": "git", "plugin_version": "0.1.0", "plugin_sha256": "1" * 64,
                    "repository_parameter": "url"}, "octa": {"version": "0.8.0", "runner_sha256": "2" * 64,
                    "runner_protocol": 3, "event_schema": 4, "plugin_protocol": 2, "plugin_digests": {"codex": "a" * 64}}, "validity": 900}
                encoded = json.dumps(policy).encode()
                (installation / "job-spec-policy.json").write_bytes(encoded)
                (installation / "job-spec-policy.json").chmod(0o600)
                (installation / "installation-manifest.json").write_text(json.dumps({"schema_version": 1,
                    "files": {"job-spec-policy.json": hashlib.sha256(encoded).hexdigest()}}))
                (installation / "installation-manifest.json").chmod(0o600)
                namespace = uuid.uuid4()
                program = base / "codex"
                program.write_text("#!/bin/sh\necho codex-cli 0.161.0\n")
                program.chmod(0o700)
                executable = {"executable": program, "sha256": hashlib.sha256(program.read_bytes()).hexdigest(),
                    "policy": json.loads(runtime.POLICY.read_text()), "octa": policy["octa"]}
                home = base / "login"
                home.mkdir(mode=0o700)
                (home / "auth.json").write_text('{"auth_mode":"chatgpt","tokens":{"access_token":"finite-model-only","refresh_token":"finite-refresh-only"}}')
                (home / "auth.json").chmod(0o600)
                with server(root, installation, binary, environment, database) as client:
                    pool = client.post(bootstrap.POOL_PATH, str(namespace) + "-pool", bootstrap.LOCAL_POOL_REQUEST)["resource"]["id"]
                    resources = stand.prepare_triage_resources(client, pool, "https://github.com/OctaHive/OctaCity",
                        "registry.example/worker@sha256:" + "b" * 64, namespace)
                    with patch.dict(os.environ, {"CODEX_HOME": str(home)}):
                        assets = triage.prepare_runtime(root, executable, resources, client)
                configured_root = base / "configured"
                stand.initializer.stage_server_identity(root, configured_root)
                with server(configured_root, installation, binary, environment, database,
                        Path(assets["profiles"]), Path(assets["issue_mcp_readers"])) as client:
                    project = resources["project"]
                    settings = stand._read_json(Path(assets["runtime_settings"]))
                    client.post(f"/api/v1/projects/{project}/factory-runtimes/triage-runtime", str(namespace) + "-runtime",
                        {"expected_version": None, "definition": settings})
                    # Retain an older specialized Role/Profile under the historical IDs.
                    seed = json.loads((stand.launcher.REPOSITORY / "config/factory/presets/triage/project-role-v1.json").read_text())
                    old_role = client.post(f"/api/v1/projects/{project}/factory-role-publications", f"{namespace}-old-role",
                        {"role": {"id": str(uuid.uuid5(namespace, "role/triage/eligibility")),
                            "expected_current_version": None, "definition": seed["role"]}, "profiles": []})["role"]
                    old_id = str(uuid.uuid5(namespace, "profile/triage/eligibility"))
                    old_definition = copy.deepcopy(client.get(f"/api/v1/projects/{project}/factory-profile-capabilities/triage-runtime")["definition"])
                    old_definition.update(seed["profiles"]["default"])
                    checked = client.post(f"/api/v1/projects/{project}/factory-role-profiles/validate", f"{namespace}-old-review",
                        {"id": old_id, "role": old_role["reference"], "capability": "triage-runtime", "definition": old_definition})
                    self.assertIsNone(checked["incompatibility"])
                    old_profile = client.post(f"/api/v1/projects/{project}/factory-role-publications", f"{namespace}-old-profile",
                        {"profiles": [{"id": old_id, "role": old_role["reference"], "expected_current_version": None,
                            "definition": checked["profile"]["definition"]}]})["profiles"][0]
                    profiles = stand.publish_triage_roles(client, project, namespace,
                        runtime="triage-runtime", model_credential_profile="triage-model")
                    self.assertNotEqual(profiles["eligibility"]["profile"]["id"], old_id)
                    self.assertEqual(stand.publish_triage_roles(client, project, namespace,
                        runtime="triage-runtime", model_credential_profile="triage-model"), profiles)
                    self.assertEqual(client.get(f"/api/v1/projects/{project}/factory-role-profiles/{old_id}/versions/1"), old_profile)
                    self.assertEqual(client.get(f"/api/v1/projects/{project}/factory-roles/{old_role['reference']['id']}/versions/1"), old_role)
                    context = stand.publish_triage_context(client, project, namespace)
                    repository = client.get(f"/api/v1/repositories/{resources['repository']}/versions/1")
                    policy = factory_stand_policy.load_triage_policy()
                    budget = policy["flow_budget"]
                    policies = f"/api/v1/projects/{project}/factory-policies"
                    self.assertIsNone(client.get(policies + "/defaults")["defaults"])
                    provisioned = triage.provision_project_policies(client, project, namespace, Path(assets["profiles"]))
                    self.assertTrue(provisioned["created"])
                    self.assertIsNone(provisioned["provisioning"]["access_prerequisite"])
                    defaults = provisioned["defaults"]
                    launch, access = defaults["launch_policy"], defaults["access_profile"]
                    self.assertEqual(len(client.get(policies)["items"]), 2)
                    permissions = copy.deepcopy(settings["permissions"])
                    permissions["plugins"].append(triage._reference(policy["issue_field_writer"]["identity"]))
                    selected = {"profiles": profiles, "context": {stage: context for stage in profiles},
                        "repository": {"project_id": project, "id": resources["repository"], "version": 1,
                            "definition_digest": repository["definition_digest"]},
                        "execution": {"budget": budget, "permissions": permissions, "max_active_nodes": 1},
                        "configuration": {"admission_policy": {"project_policy": launch}, "permission_ceiling": {"project_policy": access},
                            "wip_limits": {"max_active_runs": 1, "max_active_nodes": 1}, "hard_budget": budget}, "effects": {}}
                    published = stand.publish_triage(client, project, selected, namespace)
                    self.assertEqual(stand.publish_triage(client, project, selected, namespace), published)
                    self.assertEqual(published["configuration"]["version"], 1)
                    self.assertIsNone(published["input"])
                    configuration_path = f"/api/v1/factory-configurations/{published['configuration']['id']}/versions/1"
                    original_configuration = client.get(configuration_path)
                    self.assertEqual(original_configuration["configuration"]["admission_policy"], {"project_policy": launch})
                    self.assertEqual(original_configuration["configuration"]["permission_ceiling"], {"project_policy": access})
                    edited_launch = client.post(policies, f"{namespace}-operator-launch",
                        {"kind": "launch", "id": launch["id"], "expected_current": launch,
                            "definition": {"name": "Manual triage", "allow_manual": True, "allow_automatic_source": False}})
                    edited_defaults = client.post(policies + "/defaults", f"{namespace}-operator-default",
                        {"expected_version": defaults["version"], "launch_policy": edited_launch["policy"]["policy"]["reference"],
                            "access_profile": None})["defaults"]
                    self.assertEqual(client.get(f"/api/v1/projects/{project}/factory-runs?limit=10")["items"], [])
                    flow = client.get(f"/api/v1/flow-definitions/{published['flow']['id']}/versions/1")
                    nodes = {node["key"]: node for node in flow["flow"]["closure"]["definitions"][0]["nodes"]}
                    process = flow["flow"]["closure"]["definitions"][0].get("process") or {}
                    self.assertEqual(set(process.get("criteria", {}).get("recipients", [])), {"eligibility", "classification"})
                    for stage in profiles:
                        self.assertTrue(nodes[stage]["task"])
                        self.assertEqual(nodes[stage]["code"], {"kind": "none"})
                        retained = client.get(f"/api/v1/projects/{project}/factory-role-profiles/{profiles[stage]['profile']['id']}")
                        self.assertEqual(retained["definition"]["toolchain"]["model"]["identity"], "gpt-6.1-sol")
                    self.assertEqual(set(nodes), {"eligibility", "eligibility_gate", "classification"})
                    outcome = nodes["classification"]["outcomes"][0]
                    form = outcome["issue_fields"]["form"]
                    self.assertEqual(form["definition_version"], 1)
                    self.assertEqual(len(form["fields"]), 8)
                    definitions = client.get(f"/api/v1/projects/{project}/issue-property-definitions")
                    self.assertNotIn("classification", definitions["definition"], "ordinary Project fields need no classification-role configuration")
                    analyst = client.get(f"/api/v1/projects/{project}/factory-role-profiles/{profiles['classification']['profile']['id']}")
                    self.assertEqual(analyst["definition"]["execution"].get("mcp_servers", {}), {})
                    original = client.get(f"/api/v1/projects/{project}/input-documents/{context['goals']['artifact_id']}")
                    self.assertIn("Retain step states and results internally", original["content"])
                    edited = client.post(f"/api/v1/projects/{project}/input-documents", str(namespace) + "-edited-goals",
                        {"name": "OctaCity project goals", "content": "# Updated goals\nAn independently published operator revision."})
                    self.assertNotEqual(edited["artifact"]["artifact_id"], context["goals"]["artifact_id"])
                with server(configured_root, installation, binary, environment, database,
                        Path(assets["profiles"]), Path(assets["issue_mcp_readers"])) as client:
                    retained = client.get(f"/api/v1/projects/{project}/input-documents/{context['goals']['artifact_id']}")
                    self.assertEqual(retained["content"], original["content"])
                    changed = client.get(f"/api/v1/projects/{project}/input-documents/{edited['artifact']['artifact_id']}")
                    self.assertIn("An independently published operator revision", changed["content"])
                    self.assertEqual(client.get(f"/api/v1/projects/{project}/factory-role-profiles/{old_id}/versions/1"), old_profile)
                    self.assertEqual(triage.provision_project_policies(client, project, namespace,
                        Path(assets["profiles"]), original_configuration["configuration"])["disposition"], "replayed")
                    self.assertEqual(client.get(policies + "/defaults")["defaults"], edited_defaults)
                    self.assertEqual(client.get(configuration_path), original_configuration)
                    self.assertFalse(original_configuration["configuration"]["enabled"])
                    self.assertEqual(client.get(f"/api/v1/projects/{project}/factory-runs?limit=10")["items"], [])
        finally:
            subprocess.run([*psql, f'DROP DATABASE "{database}" WITH (FORCE)'], check=True, capture_output=True)


@unittest.skipUnless(os.environ.get("OCTACITY_TEST_TRIAGE_NATIVE"), "requires verified native Microsandbox installation")
class FactoryTriageGuestTests(unittest.TestCase):
    def test_native_image_contains_the_public_local_ca_and_reuses_its_verified_identity(self):
        native = Path(os.environ["OCTACITY_TEST_TRIAGE_NATIVE"])
        with tempfile.TemporaryDirectory(prefix="oc84-trusted-guest-") as temporary:
            root = Path(temporary).resolve()
            stand.initializer.initialize(root)
            tags = []

            def execute(arguments, **options):
                if "build" in arguments:
                    tags.append(arguments[arguments.index("--tag") + 1])
                return subprocess.run(arguments, **options)

            try:
                image = triage.prepare_guest_image(root, native, execute=execute)
                trusted = subprocess.run(["docker", "run", "--rm", "--network", "none", "--entrypoint", "trust",
                    tags[0], "list", "--filter=ca-anchors"], check=True, capture_output=True, text=True, timeout=30)
                self.assertIn("OctaCity Local Stand CA", trusted.stdout)
                self.assertEqual(triage.prepare_guest_image(root, native, execute=execute), image)
                self.assertEqual(len(tags), 1)
                self.assertTrue(len(list((root / "triage-guest").rglob("image.docker.tar"))) == 1, "immutable image bytes remain available for recovery")
            finally:
                for tag in tags:
                    subprocess.run(["docker", "image", "rm", tag], check=False, capture_output=True, timeout=30)
                state = stand.integration.agent_config.microsandbox_state_root(root)
                if state.exists():
                    shutil.rmtree(state)
