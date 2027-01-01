"""Keep a CI test command's status and expose confirmed PR test verdicts."""

import argparse
from collections import Counter
import json
import os
from pathlib import Path
import re
import subprocess


RUST_RESULT = re.compile(r"test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed;")
RUST_TARGET_FAILURES = re.compile(r"error: (\d+) targets? failed:")
RUST_FAILURE_OUTPUT = re.compile(r"---- .+ stdout ----")
RUST_ASSERTION = re.compile(r"assertion (?:`.*` )?failed\b")
VITEST_UNHANDLED = re.compile(r"Vitest caught \d+ unhandled error", re.IGNORECASE)
BROWSER_ASSERTION = re.compile(r"(?:Error: )?expect\(")
ANSI_STYLE = re.compile(r"\x1b\[[0-9;]*m")


def matches_pr_head():
    head = os.environ.get("OCTACITY_CI_PR_HEAD", "")
    if not re.fullmatch(r"[a-f0-9]{40}", head):
        return False
    result = subprocess.run(
        ["git", "rev-parse", "HEAD^{tree}", f"{head}^{{tree}}"],
        capture_output=True, text=True, timeout=5,
    )
    trees = result.stdout.splitlines()
    return result.returncode == 0 and len(trees) == 2 and trees[0] == trees[1]


def run_rust(command):
    executed = failed_targets = reported_targets = assertions = 0
    in_failure_output = incomplete = False
    with subprocess.Popen(
        command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
        encoding="utf-8", errors="replace", env={**os.environ, "CARGO_TERM_COLOR": "never"},
    ) as process:
        for line in process.stdout:
            print(line, end="", flush=True)
            if RUST_FAILURE_OUTPUT.fullmatch(line.rstrip("\n")):
                in_failure_output = True
            elif in_failure_output and RUST_ASSERTION.match(line):
                assertions += 1
                in_failure_output = False
            elif result := RUST_RESULT.match(line):
                passed, failed = map(int, result.groups())
                executed += passed + failed
                failed_targets += bool(failed)
                incomplete |= failed != assertions
                in_failure_output = False
                assertions = 0
            elif result := RUST_TARGET_FAILURES.match(line):
                reported_targets = int(result[1])
        code = process.wait()
    if executed and code == 0 and failed_targets == 0:
        return code, "passed"
    if code == 101 and reported_targets == failed_targets > 0 and not incomplete:
        return code, "failed"
    return code, None


def vitest_verdict(report):
    files = report["testResults"]
    tests = [test for file in files for test in file["assertionResults"]]
    counts = Counter(test["status"] for test in tests)
    if (len(tests) != report["numTotalTests"] or counts["passed"] != report["numPassedTests"]
            or counts["failed"] != report["numFailedTests"] or not (counts["passed"] or counts["failed"])
            or counts.keys() - {"passed", "failed", "skipped", "pending", "todo", "disabled"}):
        return None
    for file in files:
        fails = [test for test in file["assertionResults"] if test["status"] == "failed"]
        if file["message"] or file["status"] != ("failed" if fails else "passed"):
            return None
        if any(not test["failureMessages"] or not all(message.startswith("AssertionError:")
            for message in test["failureMessages"]) for test in fails):
            return None
    if report["success"] is not (counts["failed"] == 0):
        return None
    return "failed" if counts["failed"] else "passed"


def browser_tests(suites):
    for suite in suites:
        for spec in suite.get("specs", []):
            yield from spec["tests"]
        yield from browser_tests(suite.get("suites", []))


def playwright_verdict(report):
    if report["errors"]:
        return None
    tests = list(browser_tests(report["suites"]))
    counts = Counter(test["status"] for test in tests)
    if (counts.keys() - {"expected", "unexpected", "skipped", "flaky"}
            or any(report["stats"][state] != counts[state] for state in ("expected", "unexpected", "skipped", "flaky"))
            or not (counts["expected"] or counts["unexpected"])):
        return None
    for test in tests:
        if test["status"] != "unexpected":
            continue
        if test["expectedStatus"] != "passed" or not test["results"]:
            return None
        for result in test["results"]:
            if result["status"] != "failed" or not result["errors"] or not all(
                BROWSER_ASSERTION.match(ANSI_STYLE.sub("", error["message"])) for error in result["errors"]
            ):
                return None
    return "failed" if counts["unexpected"] else "passed"


def run_reported(command, path, runner):
    path.unlink(missing_ok=True)
    unhandled = False
    with subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        text=True, encoding="utf-8", errors="replace") as process:
        for line in process.stdout:
            print(line, end="", flush=True)
            unhandled |= runner == "vitest" and bool(VITEST_UNHANDLED.search(line))
        code = process.wait()
    if unhandled or code not in (0, 1):
        return code, None
    classify = vitest_verdict if runner == "vitest" else playwright_verdict
    try:
        verdict = classify(json.loads(path.read_text(encoding="utf-8")))
    except (OSError, ValueError, TypeError, KeyError, AttributeError, RecursionError):
        verdict = None
    return code, verdict if verdict == ("passed" if code == 0 else "failed") else None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--github-output", type=Path, required=True)
    parser.add_argument("--report", type=Path)
    parser.add_argument("runner", choices=("rust", "vitest", "playwright"))
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("provide a test command")
    if args.runner != "rust" and args.report is None:
        parser.error("provide the JSON report path")
    try:
        comparable = matches_pr_head()
    except (OSError, subprocess.TimeoutExpired):
        comparable = False
    if args.runner == "rust":
        code, verdict = run_rust(command)
    else:
        code, verdict = run_reported(command, args.report, args.runner)
    if comparable and verdict:
        with args.github_output.open("a", encoding="utf-8") as output:
            print(f"verdict={verdict}", file=output)
    if code == 0 and not verdict:
        print("The test command did not report a complete nonempty run.")
        return 2
    return code if code >= 0 else 128 - code


if __name__ == "__main__":
    raise SystemExit(main())
