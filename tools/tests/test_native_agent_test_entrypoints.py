"""The native Agent contracts must execute through both documented unittest entrypoints."""

from __future__ import annotations

import os
from pathlib import Path
import subprocess
import sys
import unittest


REPOSITORY = Path(__file__).resolve().parents[2]


@unittest.skipUnless(os.name == "posix", "native Agent contracts require POSIX ownership")
class NativeAgentTestEntrypointsTests(unittest.TestCase):
    def test_native_agent_contracts_run_without_test_directory_on_pythonpath(self):
        environment = os.environ.copy()
        environment.pop("PYTHONPATH", None)
        for arguments in (
            ("tools.tests.test_start_local_stand_agent",),
            ("discover", "-s", "tools/tests", "-p", "test_start_local_stand_agent.py"),
        ):
            with self.subTest(arguments=arguments):
                result = subprocess.run(
                    [sys.executable, "-m", "unittest", *arguments],
                    cwd=REPOSITORY,
                    env=environment,
                    capture_output=True,
                    text=True,
                    timeout=30,
                )
                output = result.stdout + result.stderr
                self.assertEqual(result.returncode, 0, output)
                self.assertRegex(output, r"Ran [1-9]\d* tests?")


if __name__ == "__main__":
    unittest.main()
