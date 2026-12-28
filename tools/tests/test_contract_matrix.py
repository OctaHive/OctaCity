import io
from contextlib import redirect_stdout
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from tools.contract_matrix import execute


class ContractMatrixTests(unittest.TestCase):
    def test_publishes_output_while_the_contract_is_still_running(self):
        class Output(io.StringIO):
            published = ""

            def flush(self):
                self.published = self.getvalue()

        with TemporaryDirectory() as directory:
            repository = Path(directory)
            evidence = repository / "contract.log"
            console = Output()

            def child_output():
                yield "running coordinator tests\n"
                self.assertEqual(evidence.read_text(encoding="utf-8"), "running coordinator tests\n")
                self.assertEqual(console.published, "running coordinator tests\n")

            with patch("tools.contract_matrix.subprocess.Popen") as spawn, redirect_stdout(console):
                spawn.return_value.stdout = child_output()
                spawn.return_value.wait.return_value = 1
                self.assertEqual(execute(("cargo", "test"), repository, evidence), 1)
