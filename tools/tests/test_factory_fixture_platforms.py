"""Unix pilot process contracts must not execute on unsupported hosts."""
import importlib.util
import os
from pathlib import Path
import subprocess
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import patch


class FactoryFixturePlatformTests(unittest.TestCase):
    def test_delivery_ui_suite_can_start_as_a_script_without_pythonpath(self):
        script = Path(__file__).with_name("test_factory_delivery_ui.py").resolve()
        result = subprocess.run([sys.executable, "-E", "-B", str(script), "--help"],
                                capture_output=True, text=True, timeout=15)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("--help", result.stdout)

    def test_windows_discovery_skips_unix_process_contracts_before_starting_tools(self):
        for name, selected in (
            ("test_factory_codex_author_fixture", None),
            ("test_factory_codex_fixture", None),
            ("test_factory_pilot_requirements_author", None),
            ("test_factory_pilot_cli", "FactoryPilotCliTests.test_tool_read_uses_the_injected_hook_then_the_real_mcp_contract"),
            ("test_factory_pilot_cli", "FactoryPilotCliTests.test_denied_hook_never_dispatches_the_tool_or_writes_requested_files"),
            ("test_factory_pilot_cli", "FactoryPilotCliTests.test_tool_client_allows_cold_reader_startup_within_the_hook_deadline"),
            ("test_factory_delivery_setup", "FactoryDeliverySetupTests.test_imported_pack_upgrade_and_archive_restore_keep_every_published_command"),
            ("test_local_stand_launcher", "LocalStandLauncherTests.test_all_compose_operations_reuse_only_an_installed_private_factory_bundle"),
            ("test_local_stand_launcher", "LocalStandLauncherTests.test_bootstrap_compose_uses_the_shared_gateway_port"),
            ("test_local_stand_launcher", "LocalStandLauncherTests.test_explicit_factory_profiles_reach_server_configuration"),
            ("test_local_stand_launcher", "LocalStandLauncherTests.test_compose_commands_do_not_confirm_a_partial_archive"),
            ("test_factory_stand_triage", "FactoryStandTriageTests.test_guest_image_contains_only_reviewed_inputs_and_returns_the_verified_msb_identity"),
            ("test_factory_stand_triage", "FactoryStandTriageTests.test_native_triage_installation_keeps_model_login_and_project_mcp_separate"),
            ("test_factory_stand_triage", "FactoryStandTriageTests.test_factory_overlay_publishes_only_a_loopback_mcp_listener_with_an_explicit_route"),
            ("test_stage_local_stand_native", "NativeStandStagingTests.test_public_install_cli_stages_a_separate_pinned_guest_reader"),
            ("test_stage_local_stand_native", "NativeStandStagingTests.test_qualified_guest_is_installed_under_a_distinct_immutable_identity"),
            ("test_stage_local_stand_native", "NativeStandStagingTests.test_qualified_guest_staging_is_independent_of_test_discovery_order"),
        ):
            with self.subTest(module=name, selected=selected):
                spec = importlib.util.spec_from_file_location(name, Path(__file__).with_name(name + ".py"))
                module = importlib.util.module_from_spec(spec)
                # Load host-specific dependencies before simulating Windows discovery.
                spec.loader.exec_module(module)
                windows_os = SimpleNamespace(**{**vars(os), "name": "nt"})
                # Available tools must not hide a missing platform restriction.
                with patch.dict(sys.modules, {"os": windows_os}), \
                        patch("shutil.which", return_value="available-tool"):
                    spec.loader.exec_module(module)
                suite = (unittest.defaultTestLoader.loadTestsFromName(selected, module) if selected
                         else unittest.defaultTestLoader.loadTestsFromModule(module))
                result = unittest.TestResult()
                with patch("subprocess.run", side_effect=AssertionError("unsupported Unix process was started")):
                    suite.run(result)
                self.assertGreater(result.testsRun, 0)
                self.assertEqual(result.errors, [])
                self.assertEqual(result.failures, [])
                self.assertEqual(len(result.skipped), result.testsRun)


if __name__ == "__main__":
    unittest.main()
