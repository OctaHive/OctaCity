"""Native login and refresh keep a separate, private stand-owned session."""
import json
import os
from pathlib import Path
import sys
import subprocess
import signal
import tempfile
import unittest
import io
from contextlib import redirect_stderr, redirect_stdout
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import factory_model_session as session
import local_stand_state as state


@unittest.skipUnless(os.name == "posix", "stand sessions require private POSIX files")
class FactoryModelSessionTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.base = Path(temporary.name).resolve()
        self.root = self.base / "stand"
        self.personal = self.base / "personal"
        self.personal.mkdir(mode=0o700)
        self.personal_auth = self.personal / "auth.json"
        self.personal_auth.write_text('{"private":"personal-session-canary"}')
        self.personal_auth.chmod(0o600)

    def native(self, body):
        program = self.base / "codex"
        program.write_text(f"#!{sys.executable}\n" + body)
        program.chmod(0o700)
        return program

    def run_login_cli(self, *arguments, path=None):
        environment = dict(os.environ)
        # Native session setup needs a home even when PATH is isolated.
        environment["HOME"] = str(self.personal)
        if path is not None:
            environment["PATH"] = str(path)
        return subprocess.run([sys.executable,
            str(Path(session.__file__).with_name("factory-stand-login")),
            "--root", str(self.root), *arguments], env=environment,
            capture_output=True, text=True, timeout=10)

    def test_login_cli_missing_from_path_explains_search_and_override(self):
        result = self.run_login_cli(path=self.base / "empty-path")
        self.assertEqual(result.returncode, 2)
        self.assertIn("not found in PATH", result.stderr)
        self.assertIn("tools/factory-stand-login --codex /path/to/codex", result.stderr)
        self.assertNotIn("not installed", result.stderr)
        self.assertFalse(self.root.exists())

    def test_login_cli_invalid_override_explains_reason_and_recovery(self):
        missing = self.base / "missing-codex"
        nonexecutable = self.native("raise AssertionError('must not run')")
        nonexecutable.chmod(0o600)
        directory = self.base / "directory"
        directory.mkdir()
        for program, reason in ((missing, "does not exist"),
                (nonexecutable, "not executable"), (directory, "not a regular file")):
            with self.subTest(reason=reason):
                result = self.run_login_cli("--codex", str(program))
                self.assertEqual(result.returncode, 2)
                self.assertIn("--codex", result.stderr)
                self.assertIn(reason, result.stderr)
                self.assertIn("tools/factory-stand-login --codex /path/to/codex", result.stderr)
                self.assertNotIn("Traceback", result.stderr)
                self.assertFalse(self.root.exists())

    def test_login_cli_accepts_native_client_from_path_or_override(self):
        native = self.native("""
import json,os,sys
from pathlib import Path
if sys.argv[-1] == 'login':
    path = Path(os.environ['CODEX_HOME']) / 'auth.json'
    path.write_text(json.dumps({'auth_mode':'chatgpt','tokens':{'access_token':'fixture','refresh_token':'fixture'}}))
    path.chmod(0o600)
    sys.exit(0)
for line in sys.stdin:
    request = json.loads(line)
    method = request['method']
    if method == 'initialized': continue
    results = {'initialize':{},'account/read':{'account':{'type':'chatgpt'}},
        'account/rateLimits/read':{'rateLimits':{}},'model/list':{'data':[{'model':'fixture-model'}]}}
    print(json.dumps({'id':request['id'],'result':results[method]}), flush=True)
""")
        for arguments in ((), ("--codex", str(native))):
            with self.subTest(arguments=arguments):
                result = self.run_login_cli(*arguments, path=self.base)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn("Stand model session is ready", result.stdout)

    def owned_session(self):
        home = session.session_directory(self.root)
        with state.private_umask():
            home.mkdir(parents=True, mode=0o700)
        for name, value in (("auth.json", {"auth_mode": "chatgpt", "tokens": {
            "access_token": "expired-stand-canary", "refresh_token": "stand-refresh-canary"}}),
            ("session.json", {**session.SESSION_OWNER, "executable": str(self.base / "codex")})):
            path = home / name
            path.write_text(json.dumps(value))
            path.chmod(0o600)
        return home

    def test_access_check_refreshes_native_session_without_starting_a_model_turn(self):
        home = self.owned_session()
        requests = self.base / "requests.jsonl"
        native = self.native("""
import json,os,sys
from pathlib import Path
assert sys.argv[3:] == ['app-server', '--listen', 'stdio://']
for line in sys.stdin:
    request = json.loads(line)
    with open(REQUESTS, 'a') as output: output.write(json.dumps(request) + '\\n')
    method = request['method']
    if method == 'initialized': continue
    if method == 'initialize': result = {}
    elif method == 'account/read':
        assert request['params']['refreshToken'] is True
        auth = Path(os.environ['CODEX_HOME']) / 'auth.json'
        document = json.loads(auth.read_text())
        document['tokens']['access_token'] = 'refreshed-stand-canary'
        auth.write_text(json.dumps(document)); auth.chmod(0o600)
        result = {'account':{'type':'chatgpt'},'requiresOpenaiAuth':True}
    elif method == 'account/rateLimits/read': result = {'rateLimits':{}}
    elif method == 'model/list': result = {'data':[{'model':'fixture-model'}], 'nextCursor':None}
    else: raise AssertionError('preflight must not start a thread or turn')
    print(json.dumps({'id':request['id'],'result':result}), flush=True)
""".replace("REQUESTS", repr(str(requests))))
        with patch.dict(os.environ, {"CODEX_HOME": str(self.personal)}):
            self.assertEqual(session.check_access(self.root, executable=native), ["fixture-model"])
        self.assertEqual(json.loads((home / "auth.json").read_text())["tokens"]["access_token"], "refreshed-stand-canary")
        observed = [json.loads(line)["method"] for line in requests.read_text().splitlines()]
        self.assertEqual(observed, ["initialize", "initialized", "account/read", "account/rateLimits/read", "model/list"])
        self.assertEqual(self.personal_auth.read_text(), '{"private":"personal-session-canary"}')

    def test_native_login_creates_independent_session_and_preserves_personal_home(self):
        native = self.native("""
import json,os,sys
from pathlib import Path
assert sys.argv[1:3] == ['-c', 'cli_auth_credentials_store="file"']
assert sys.argv[3:] == ['login']
home = Path(os.environ['CODEX_HOME'])
assert not (home / 'auth.json').exists(), 'native login must start a new session'
assert 'OPENAI_API_KEY' not in os.environ
path = home / 'auth.json'
path.write_text(json.dumps({'auth_mode':'chatgpt','tokens':{'access_token':'stand-access-canary','refresh_token':'stand-refresh-canary'}}))
path.chmod(0o600)
""")
        original = self.personal_auth.read_bytes()
        with patch.dict(os.environ, {"CODEX_HOME": str(self.personal), "OPENAI_API_KEY": "ambient-key-canary"}):
            session.login(self.root, executable=native)
        reference = session.credential_reference(self.root)
        auth = Path(reference["path"])
        self.assertEqual(json.loads(auth.read_text())["tokens"]["access_token"], "stand-access-canary")
        self.assertEqual(self.personal_auth.read_bytes(), original)
        self.assertEqual(auth.stat().st_mode & 0o777, 0o600)
        self.assertEqual(auth.parent.stat().st_mode & 0o777, 0o700)
        self.assertNotIn("canary", json.dumps(reference))

    def test_login_failure_preserves_the_existing_stand_session(self):
        home = self.owned_session()
        original = (home / "auth.json").read_bytes()
        native = self.native("raise SystemExit(1)\n")
        with self.assertRaisesRegex(session.ModelSessionError, "previous session was preserved"):
            session.login(self.root, executable=native)
        self.assertEqual((home / "auth.json").read_bytes(), original)

    def test_login_rejects_unsafe_owner_receipt_before_replacing_auth(self):
        home = self.owned_session()
        original = (home / "auth.json").read_bytes()
        (home / "session.json").chmod(0o644)
        native = self.native("""
import json,os
from pathlib import Path
path = Path(os.environ['CODEX_HOME']) / 'auth.json'
path.write_text(json.dumps({'auth_mode':'chatgpt','tokens':{'access_token':'new-login','refresh_token':'new-refresh'}}))
path.chmod(0o600)
""")
        with self.assertRaises(state.StateError):
            session.login(self.root, executable=native)
        self.assertEqual((home / "auth.json").read_bytes(), original)

    def test_active_session_lock_prevents_login_and_token_replacement(self):
        home = self.owned_session()
        original = (home / "auth.json").read_bytes()
        native = self.native("raise AssertionError('busy session must not start a new login')\n")
        with session._session_lock(self.root):
            with self.assertRaisesRegex(session.ModelSessionError, "session is in use"):
                session.login(self.root, executable=native)
        self.assertEqual((home / "auth.json").read_bytes(), original)

    def test_check_cli_reports_busy_without_an_authorization_failure(self):
        self.owned_session()
        native = self.native("raise AssertionError('an active session must not be probed')\n")
        with session._session_lock(self.root):
            result = subprocess.run([sys.executable, str(Path(session.__file__)), "--check",
                "--root", str(self.root), "--codex", str(native)], capture_output=True, text=True, timeout=3)
        self.assertEqual(result.returncode, 75, "session contention is retryable, not failed authorization")
        self.assertIn("session is in use", result.stderr)
        self.assertNotIn("sign in", result.stderr.lower())

    def test_busy_check_does_not_read_credentials_while_the_owner_updates_them(self):
        home = self.owned_session()
        native = self.native("raise AssertionError('the current session owner must finish first')\n")
        with session._session_lock(self.root):
            (home / "auth.json").write_bytes(b"")
            result = subprocess.run([sys.executable, str(Path(session.__file__)), "--check",
                "--root", str(self.root), "--codex", str(native)], capture_output=True, text=True, timeout=3)
        self.assertEqual(result.returncode, 75, "in-progress credential updates are not invalid authentication")
        self.assertIn("session is in use", result.stderr)

    def test_check_cli_rejects_provider_failure_without_exposing_its_diagnostics(self):
        self.owned_session()
        native = self.native("""
import json,sys
for line in sys.stdin:
    request = json.loads(line)
    print(json.dumps({'id':request['id'],'error':{'code':-32000,'message':'refresh-secret-canary'}}), flush=True)
""")
        result = subprocess.run([sys.executable, str(Path(session.__file__)), "--check", "--root", str(self.root),
            "--codex", str(native)], capture_output=True, text=True, timeout=10)
        self.assertEqual(result.returncode, 84)
        self.assertIn("access check failed", result.stderr)
        self.assertNotIn("refresh-secret-canary", result.stdout + result.stderr)
        self.assertNotIn("Traceback", result.stderr)

    def test_access_check_retains_the_failed_rpc_stage_without_provider_secrets(self):
        self.owned_session()
        for method, code, diagnosis in (("account/read", 80, "refresh"),
                ("account/rateLimits/read", 81, "rate limits"),
                ("model/list", 82, "model discovery")):
            with self.subTest(method=method):
                native = self.native("""
import json,sys
for line in sys.stdin:
    request = json.loads(line)
    method = request['method']
    if method == 'initialized': continue
    result = {'initialize':{},'account/read':{'account':{'type':'chatgpt'}},
        'account/rateLimits/read':{'rateLimits':{}},'model/list':{'data':[]}}[method]
    response = {'id':request['id'], 'result':result}
    if method == FAILED_METHOD:
        response = {'id':request['id'], 'error':{'code':-32000,'message':'private-provider-canary'}}
    print(json.dumps(response), flush=True)
""".replace("FAILED_METHOD", repr(method)))
                result = subprocess.run([sys.executable, str(Path(session.__file__)), "--check",
                    "--root", str(self.root), "--codex", str(native)],
                    capture_output=True, text=True, timeout=10)
                self.assertEqual(result.returncode, code)
                self.assertIn(diagnosis, result.stderr)
                self.assertNotIn("canary", result.stdout + result.stderr)
                self.assertNotIn("Traceback", result.stderr)

    def test_login_retains_its_native_client_for_noninteractive_checks(self):
        native = self.native("""
import json,os,sys
from pathlib import Path
if sys.argv[-1] == 'login':
    path = Path(os.environ['CODEX_HOME']) / 'auth.json'
    path.write_text(json.dumps({'auth_mode':'chatgpt','tokens':{'access_token':'own-session','refresh_token':'own-refresh'}}))
    path.chmod(0o600)
    sys.exit(0)
for line in sys.stdin:
    request = json.loads(line)
    method = request['method']
    if method == 'initialized': continue
    results = {'initialize':{},'account/read':{'account':{'type':'chatgpt'}},
        'account/rateLimits/read':{'rateLimits':{}},'model/list':{'data':[{'model':'fixture-model'}]}}
    print(json.dumps({'id':request['id'],'result':results[method]}), flush=True)
""")
        session.login(self.root, executable=native)
        with patch.dict(os.environ, {"PATH": str(self.base / "no-executables")}):
            self.assertEqual(session.check_access(self.root), ["fixture-model"])

    def test_credential_reference_runs_the_check_for_the_selected_stand(self):
        self.owned_session()
        native = self.native("""
import json,sys
for line in sys.stdin:
    request = json.loads(line)
    print(json.dumps({'id':request['id'],'error':{'code':-32000,'message':'private-provider-canary'}}), flush=True)
""")
        reference = session.credential_reference(self.root)
        check = reference["access_check"]
        result = subprocess.run([check["program"], *check["arguments"]], capture_output=True, text=True,
            timeout=check["timeout_seconds"], env={"PATH": os.defpath, "HOME": str(self.personal)})
        self.assertEqual(result.returncode, 84)
        self.assertNotIn("canary", result.stdout + result.stderr)
        self.assertEqual(json.loads((session.session_directory(self.root) / 'session.json').read_text())["executable"], str(native))

    def test_malformed_native_metadata_has_a_safe_check_error(self):
        self.owned_session()
        for response in ('[]', 'private-malformed-canary'):
            with self.subTest(response=response):
                native = self.native(f"import sys\nfor line in sys.stdin: print({response!r}, flush=True)\n")
                result = subprocess.run([sys.executable, str(Path(session.__file__)), "--check", "--root", str(self.root),
                    "--codex", str(native)], capture_output=True, text=True, timeout=10)
                self.assertEqual(result.returncode, 84)
                self.assertNotIn("Traceback", result.stderr)
                self.assertNotIn("canary", result.stdout + result.stderr)

    def test_unresponsive_native_client_has_a_bounded_access_failure(self):
        self.owned_session()
        native = self.native("import time\ntime.sleep(60)\n")
        with patch.object(session, "ACCESS_TIMEOUT_SECONDS", 0.05):
            with self.assertRaisesRegex(session.ModelSessionError, "timed out"):
                session.check_access(self.root, executable=native)

    def test_closed_native_input_cannot_hang_the_check_cli(self):
        self.owned_session()
        native = self.native("""
import json,os,sys,time
request = json.loads(sys.stdin.readline())
os.close(0)
print(json.dumps({'id':request['id'], 'result':{}}), flush=True)
time.sleep(60)
""")
        process = subprocess.Popen([sys.executable, str(Path(session.__file__)), "--check",
            "--root", str(self.root), "--codex", str(native)], stdout=subprocess.PIPE,
            stderr=subprocess.PIPE, text=True, start_new_session=True)
        try:
            try:
                output, error = process.communicate(timeout=3)
            except subprocess.TimeoutExpired:
                self.fail("a closed Codex input must fail promptly and terminate the native client")
            self.assertEqual(process.returncode, 84)
            self.assertNotIn("Traceback", output + error)
        finally:
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            process.communicate(timeout=3)

    def test_factory_startup_checks_access_before_installing_or_starting_services(self):
        import factory_local_stand as factory
        self.owned_session()
        evidence = self.root / "evidence"
        evidence.mkdir(mode=0o700)
        (evidence / "factory-github-connection.json").write_text("{}")
        error = io.StringIO()
        with patch.object(session, "check_access", side_effect=session.ModelSessionError("access probe refused")), \
            patch.object(factory.launcher, "_prepare_native_installation") as start, \
            redirect_stdout(io.StringIO()), redirect_stderr(error):
            self.assertEqual(factory.main(["--root", str(self.root)]), 1)
        start.assert_not_called()
        self.assertIn("access probe refused", error.getvalue())

    def test_busy_session_does_not_block_the_owned_stand_replacement(self):
        import factory_local_stand as factory
        self.owned_session()
        self.native("raise AssertionError('the running session must not be probed')\n")
        evidence = self.root / "evidence"
        evidence.mkdir(mode=0o700)
        (evidence / "factory-github-connection.json").write_text("{}")
        output, error = io.StringIO(), io.StringIO()
        with session._session_lock(self.root), \
                patch.object(factory.launcher, "_prepare_native_installation",
                    side_effect=ValueError("replacement reached")) as replacement, \
                redirect_stdout(output), redirect_stderr(error):
            self.assertEqual(factory.main(["--root", str(self.root)]), 1)
        replacement.assert_called_once()
        self.assertIn("replacement reached", error.getvalue())
        self.assertIn("session is in use", output.getvalue())

    def test_login_cli_uses_the_same_environment_root_as_the_stand(self):
        with patch.dict(os.environ, {"OCTACITY_LOCAL_STAND_ROOT":str(self.root)}), \
                patch.object(session, "login") as login, \
                patch.object(session, "check_access", return_value=["fixture-model"]) as check, \
                redirect_stdout(io.StringIO()):
            self.assertEqual(session.main([]), 0)
        login.assert_called_once_with(self.root, executable=None)
        check.assert_called_once_with(self.root, executable=None)

    def test_rebuild_refreshes_only_the_stand_credential_check_without_changing_grants(self):
        self.owned_session()
        current = session.credential_reference(self.root)
        original = {"factory_permissions":{"secret_profiles":["chosen-model"]},
            "factory_credential_profiles": {"chosen-model": {k:v for k,v in current.items() if k != "access_check"},
                "separate-reader":"/private/operator/reader.json"}}
        refreshed = session.refresh_access_checks(self.root, original)
        self.assertEqual(refreshed["factory_permissions"], original["factory_permissions"])
        self.assertEqual(refreshed["factory_credential_profiles"]["separate-reader"], "/private/operator/reader.json")
        self.assertEqual(refreshed["factory_credential_profiles"]["chosen-model"]["access_check"], current["access_check"])
        self.assertNotIn("access_check", original["factory_credential_profiles"]["chosen-model"])
        self.assertEqual(session.refresh_access_checks(self.root, refreshed), refreshed)
