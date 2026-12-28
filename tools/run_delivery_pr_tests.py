"""Publish a CI verdict only for a complete unittest run."""

import argparse
from pathlib import Path
import unittest


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--github-output", type=Path, required=True)
    parser.add_argument("tests", nargs="+", help="unittest modules or test names")
    args = parser.parse_args()

    suite = unittest.defaultTestLoader.loadTestsFromNames(args.tests)
    result = unittest.TextTestRunner(verbosity=2).run(suite)
    if not result.testsRun or result.errors or result.skipped or result.expectedFailures or result.unexpectedSuccesses:
        return 2
    with args.github_output.open("a", encoding="utf-8") as output:
        print("verdict=failed" if result.failures else "verdict=passed", file=output)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
