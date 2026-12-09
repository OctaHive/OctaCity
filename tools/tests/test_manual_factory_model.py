"""Finite model process for the clean-state manual authoring qualification."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

MODEL = Path(__file__).resolve().parents[2] / "server/tests/octacity-release-harness/fixtures/factory/manual-model-cli.sh"


@unittest.skipUnless(os.name == "posix", "qualification peer uses the pinned Unix CLI contract")
class ManualFactoryModelTests(unittest.TestCase):
    def setUp(self):
        source = tempfile.TemporaryDirectory()
        self.addCleanup(source.cleanup)
        self.source_root = Path(source.name).resolve()
        self.model_command = ["/bin/sh", str(MODEL), f"--fixture-source-root={self.source_root}"]

    def test_source_free_model_uses_a_private_source_root_with_a_checkout_present(self):
        prompt = "Assess Project fit. ticket-request-canary process-criteria-canary project-goals-canary"
        with tempfile.TemporaryDirectory() as temporary:
            workspace = Path(temporary).resolve()
            checkout = workspace / "checkout"
            checkout.mkdir()
            (checkout / "README.md").write_text("checkout contents\n", encoding="utf-8")
            schema = workspace / "schema.json"
            schema.write_text(json.dumps({"type": "object", "properties": {"eligible": {"type": "boolean"}}}))
            command = [
                *self.model_command, "--ask-for-approval=never", "exec", "--json", "--sandbox=workspace-write",
                "--model=finite-model", f"--output-schema={schema}", "-",
            ]
            result = subprocess.run(command, cwd=checkout, input=prompt, text=True, capture_output=True, timeout=5)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertTrue(json.loads(result.stdout.splitlines()[-1])["result"]["eligible"])

            (self.source_root / ".unexpected").touch()
            rejected = subprocess.run(command, cwd=checkout, input=prompt, text=True, capture_output=True, timeout=5)
            self.assertEqual(rejected.returncode, 64)
            self.assertEqual(rejected.stdout, "")

    def test_model_accepts_the_pinned_plugins_workspace_arguments(self):
        with tempfile.TemporaryDirectory() as temporary:
            workspace = Path(temporary).resolve()
            scratch = workspace / "scratch"
            output = workspace / "output"
            scratch.mkdir()
            output.mkdir()
            schema = output / "schema.json"
            schema.write_text(json.dumps({"type":"object","properties":{"eligible":{"type":"boolean"}}}))
            command = [*self.model_command, "--ask-for-approval=never", "exec", "--json",
                       "--sandbox=workspace-write", "--model=finite-model", f"--output-schema={schema}",
                       "--ignore-user-config", "--config=mcp_servers={}",
                       f"--cd={scratch}", f"--add-dir={output}", "-"]
            result = subprocess.run(
                command, input="Assess Project fit. ticket-request-canary process-criteria-canary project-goals-canary",
                cwd=workspace, text=True, capture_output=True, check=False, timeout=5,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            events = [json.loads(line) for line in result.stdout.splitlines()]
            self.assertEqual([event["type"] for event in events], ["turn.started", "item.completed", "turn.completed"])
            self.assertEqual(events[-1]["result"], {
                "eligible":True, "summary":"eligible-public-summary", "duplicate_search":"not_requested",
            })
            self.assertEqual(result.stderr, "")
            for rejected_options in (
                [f"--cd={workspace}", f"--add-dir={output}"],
                [f"--cd={scratch}", f"--add-dir={workspace}"],
                [f"--cd={scratch}"],
                [f"--cd={scratch}", f"--add-dir={output}", "--undeclared-option"],
            ):
                with self.subTest(options=rejected_options):
                    rejected = subprocess.run(
                        [*command[:-3], *rejected_options, "-"],
                        input="Assess Project fit. ticket-request-canary process-criteria-canary project-goals-canary",
                        cwd=workspace, text=True, capture_output=True, check=False, timeout=5,
                    )
                    self.assertEqual(rejected.returncode, 64)
                    self.assertEqual(rejected.stdout, "")
                    self.assertEqual(rejected.stderr, "manual model fixture rejected its input contract\n")

    def test_bulletin_steps_receive_only_their_selected_handoff_and_document(self):
        cases = [
            ("caption", "Compose a bulletin.", "style-guide-canary", "", {"caption":"selected-caption","private_note":"compose-unselected-canary"}),
            ("translation", "Translate the accepted caption.", "glossary-canary", "selected-caption", {"translation":"selected-translation","private_note":"translate-unselected-canary"}),
            ("approved", "Audit the accepted translation.", "checklist-canary", "selected-translation", {"approved":True}),
        ]
        with tempfile.TemporaryDirectory() as temporary:
            schema = Path(temporary) / "schema.json"
            for field, assignment, document, handoff, expected in cases:
                with self.subTest(step=field):
                    schema.write_text(json.dumps({"type":"object","properties":{field:{}}}))
                    prompt = f"bulletin-request-canary bulletin-criteria-canary {assignment} {document} {handoff}"
                    command = [*self.model_command,"--ask-for-approval=never","exec","--json","--sandbox=workspace-write","--model=finite-model",f"--output-schema={schema}","--ignore-user-config","--config=mcp_servers={}","-"]
                    result = subprocess.run(command,input=prompt,text=True,capture_output=True,check=False)
                    self.assertEqual(result.returncode,0,result.stderr)
                    self.assertEqual(json.loads(result.stdout.splitlines()[-1])["result"],expected)
                    for leak in ["compose-unselected-canary","translate-unselected-canary","bulletin-private-investigation-canary","bulletin-unselected-project-canary",*[c[2] for c in cases if c[2] != document]]:
                        rejected = subprocess.run(command,input=prompt+" "+leak,text=True,capture_output=True,check=False)
                        self.assertEqual(rejected.returncode,64,leak)
                    missing = subprocess.run(command,input=prompt.replace(document,""),text=True,capture_output=True,check=False)
                    self.assertEqual(missing.returncode,64)

    def test_recovered_bulletin_rejects_later_project_document_content(self):
        with tempfile.TemporaryDirectory() as temporary:
            schema = Path(temporary) / "schema.json"
            schema.write_text(json.dumps({"type":"object","properties":{"translation":{}}}))
            prompt = "bulletin-request-canary bulletin-criteria-canary Translate the accepted caption. glossary-canary selected-caption later-document-canary"
            command = [*self.model_command,"--ask-for-approval=never","exec","--json","--sandbox=workspace-write","--model=finite-model",f"--output-schema={schema}","--ignore-user-config","--config=mcp_servers={}","-"]
            result = subprocess.run(command,input=prompt,text=True,capture_output=True,check=False)
            self.assertEqual(result.returncode,64,"recovery must retain only the admitted document content")

    def test_classifier_requires_its_guidance_and_rejects_predecessor_private_context(self):
        prompt = "Classify only the accepted eligible ticket ticket-request-canary process-criteria-canary eligible-public-summary component-guide-canary priority-guide-canary"
        with tempfile.TemporaryDirectory() as temporary:
            schema = Path(temporary) / "schema.json"
            schema.write_text(json.dumps({"type":"object","properties":{"component":{"type":"string"}}}))
            command = [*self.model_command,"exec","--json","--sandbox=workspace-write","--ask-for-approval=never","--model=finite-model",f"--output-schema={schema}","-"]
            result = subprocess.run(command,input=prompt,text=True,capture_output=True,check=False)
            self.assertEqual(result.returncode,0,result.stderr)
            self.assertEqual(json.loads(result.stdout.splitlines()[-1])["result"],{"component":"console","priority":"normal"})
            for leaked in ["project-goals-canary","first-private-investigation-canary","duplicate_search"]:
                rejected = subprocess.run(command,input=prompt+" "+leaked,text=True,capture_output=True,check=False)
                self.assertEqual(rejected.returncode,64)
            missing = subprocess.run(command,input=prompt.replace("component-guide-canary",""),text=True,capture_output=True,check=False)
            self.assertEqual(missing.returncode,64)

    def test_bulletin_source_assignments_cannot_silently_run_without_their_repository(self):
        with tempfile.TemporaryDirectory() as temporary:
            schema = Path(temporary) / "schema.json"
            for field, assignment in [
                ("translation", "Translate the accepted caption. glossary-canary selected-caption Read only repository A."),
                ("approved", "Audit the accepted translation. checklist-canary selected-translation Read only repository B."),
            ]:
                with self.subTest(step=field):
                    schema.write_text(json.dumps({"type":"object","properties":{field:{}}}))
                    prompt = f"bulletin-request-canary bulletin-criteria-canary {assignment}"
                    command = [*self.model_command,"--ask-for-approval=never","exec","--json","--sandbox=workspace-write","--model=finite-model",f"--output-schema={schema}","--ignore-user-config","--config=mcp_servers={}","-"]
                    result = subprocess.run(command,input=prompt,text=True,capture_output=True,check=False)
                    self.assertEqual(result.returncode,64,"a requested code binding must exist inside the guest")

    def test_classifier_requires_the_explicitly_assigned_code_guide(self):
        prompt = "Classify only the accepted eligible ticket ticket-request-canary process-criteria-canary eligible-public-summary component-guide-canary priority-guide-canary Read the selected code guide."
        with tempfile.TemporaryDirectory() as temporary:
            schema = Path(temporary) / "schema.json"
            schema.write_text(json.dumps({"type":"object","properties":{"component":{"type":"string"}}}))
            command = [*self.model_command,"exec","--json","--sandbox=workspace-write","--ask-for-approval=never","--model=finite-model",f"--output-schema={schema}","-"]
            result = subprocess.run(command,input=prompt,text=True,capture_output=True,check=False)
            self.assertEqual(result.returncode,64,"an assigned source cannot be silently omitted")

    def test_empty_mcp_is_explicit_and_foreign_tool_configuration_is_rejected(self):
        prompt = "Assess Project fit. ticket-request-canary project-goals-canary process-criteria-canary"
        with tempfile.TemporaryDirectory() as temporary:
            schema = Path(temporary) / "schema.json"
            schema.write_text(json.dumps({"type":"object","properties":{"eligible":{"type":"boolean"}}}))
            command = [*self.model_command,"--ask-for-approval=never","exec","--json","--sandbox=workspace-write","--model=finite-model",f"--output-schema={schema}","--ignore-user-config","--config=mcp_servers={}","-"]
            result = subprocess.run(command,input=prompt,text=True,capture_output=True,check=False)
            self.assertEqual(result.returncode,0,result.stderr)
            self.assertEqual(json.loads(result.stdout.splitlines()[-1])["result"]["eligible"],True)
            command[-2] = '--config=mcp_servers={foreign={command="foreign"}}'
            self.assertEqual(subprocess.run(command,input=prompt,text=True,capture_output=True,check=False).returncode,64)

    def test_assessment_accepts_both_pinned_cli_approval_positions(self):
        prompt = "Assess Project fit. ticket-request-canary project-goals-canary process-criteria-canary"
        with tempfile.TemporaryDirectory() as temporary:
            schema = Path(temporary) / "schema.json"
            schema.write_text(json.dumps({"type":"object","properties":{"eligible":{"type":"boolean"}}}))
            for prefix in [
                ["--ask-for-approval=never", "exec", "--json", "--sandbox=workspace-write"],
                ["exec", "--json", "--sandbox=workspace-write", "--ask-for-approval=never"],
            ]:
                with self.subTest(prefix=prefix):
                    result = subprocess.run([*self.model_command,*prefix,"--model=finite-model",f"--output-schema={schema}","-"],input=prompt,text=True,capture_output=True,check=False)
                    self.assertEqual(result.returncode,0,result.stderr)
                    events = [json.loads(line) for line in result.stdout.splitlines()]
                    self.assertEqual(events[-1]["result"],{"eligible":True,"summary":"eligible-public-summary","duplicate_search":"not_requested"})


if __name__ == "__main__":
    unittest.main()
