"""Own the stand's native Codex session without copying a personal login."""
from __future__ import annotations

import json
import argparse
import copy
import os
from pathlib import Path
import shutil
import selectors
import stat
import subprocess
import tempfile
import time
import sys
from contextlib import contextmanager

try:
    import fcntl
except ImportError:
    fcntl = None

import local_stand_state as state

SESSION_OWNER = {"schema_version": 1, "owner": "stand"}
MAX_AUTH_BYTES = 65536
ACCESS_TIMEOUT_SECONDS = 30
MAX_RPC_BYTES = 1024 * 1024


class ModelSessionError(ValueError):
    """Secret-free diagnosis of the stand's model session."""


class ModelAccessError(ModelSessionError):
    """Fixed public exit code; native diagnostics never cross the checker boundary."""
    def __init__(self, message: str, exit_code: int):
        super().__init__(message)
        self.exit_code = exit_code


class ModelSessionBusy(ModelSessionError):
    """Another trusted operation owns the session; retry without signing in."""


def session_directory(root: Path) -> Path:
    return root.expanduser().resolve() / "secrets/factory-model-login"


@contextmanager
def _session_lock(root: Path):
    root = state.resolve_safe_root(root, Path(__file__).resolve().parents[1], Path.home())
    if fcntl is None:
        raise ModelSessionError("Stand model sessions require POSIX locking")
    home = session_directory(root)
    with state.private_umask():
        for path in (root, root / "secrets", home):
            state.ensure_private_directory(path)
    descriptor = os.open(home / "auth.json.octacity.lock", os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW, 0o600)
    try:
        metadata = os.fstat(descriptor)
        if (not stat.S_ISREG(metadata.st_mode) or metadata.st_uid != state.current_uid()
            or metadata.st_nlink != 1 or stat.S_IMODE(metadata.st_mode) != 0o600):
            raise ModelSessionError("Stand model session lock is unsafe")
        try:
            fcntl.flock(descriptor, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise ModelSessionBusy("Stand model session is in use; wait for its current operation to finish") from None
        yield home
    finally:
        os.close(descriptor)


def _environment(home: Path) -> dict[str, str]:
    environment = {"HOME": str(Path.home()), "CODEX_HOME": str(home), "PATH": os.defpath}
    for name in ("LANG", "LC_ALL", "SSL_CERT_FILE", "CODEX_CA_CERTIFICATE", "HTTPS_PROXY", "NO_PROXY"):
        if value := os.environ.get(name):
            environment[name] = value
    return environment


def _executable(selected: Path | None) -> Path:
    executable = str(selected) if selected is not None else shutil.which("codex")
    if not executable:
        raise ModelSessionError("Codex CLI was not found in PATH; run tools/factory-stand-login --codex /path/to/codex")
    source = "selected with --codex" if selected is not None else "found in PATH"
    hint = "; select a working CLI with --codex /path/to/codex"
    try:
        program = Path(executable).resolve(strict=True)
        metadata = program.stat()
    except FileNotFoundError:
        raise ModelSessionError(f"Codex CLI {source} does not exist{hint}") from None
    except PermissionError:
        raise ModelSessionError(f"Codex CLI {source} cannot be accessed: permission denied{hint}") from None
    except (OSError, RuntimeError):
        raise ModelSessionError(f"Codex CLI {source} cannot be resolved to a file{hint}") from None
    if not stat.S_ISREG(metadata.st_mode):
        raise ModelSessionError(f"Codex CLI {source} is not a regular file{hint}")
    if not os.access(program, os.X_OK):
        raise ModelSessionError(f"Codex CLI {source} is not executable; grant execute permission or select a working CLI with --codex /path/to/codex")
    return program


def login(root: Path, *, executable: Path | None = None) -> None:
    """Create a fresh native session, publishing it only after successful login.

    The same file lock is used by Agent credential update leases. The native
    login starts in an empty private home, so it cannot reuse the personal or
    previously copied session. Failure leaves the current installation intact.
    """
    program = _executable(executable)
    with _session_lock(root) as home, tempfile.TemporaryDirectory(prefix=".login-", dir=home) as temporary:
        # Validate both retained targets before publishing either new file.
        for path, description, limit in ((home / "auth.json", "previous stand session", MAX_AUTH_BYTES),
                (home / "session.json", "stand session owner", 4096)):
            if path.exists() or path.is_symlink():
                state.read_regular_file(path, description, max_bytes=limit, modes=frozenset({0o600}))
        fresh = Path(temporary)
        result = subprocess.run([str(program), "-c", 'cli_auth_credentials_store="file"', "login"],
            env=_environment(fresh), check=False, timeout=600)
        if result.returncode != 0:
            raise ModelSessionError("Stand sign-in did not complete; the previous session was preserved")
        read_auth(fresh / "auth.json")
        target = home / "auth.json"
        os.replace(fresh / "auth.json", target)
        owner = json.dumps({**SESSION_OWNER, "executable": str(program)}).encode()
        temporary_owner = fresh / "session.json"
        temporary_owner.write_bytes(owner)
        temporary_owner.chmod(0o600)
        os.replace(temporary_owner, home / "session.json")


def check_access(root: Path, *, executable: Path | None = None) -> list[str]:
    """Refresh and verify access through Codex itself, without starting a turn.

    Account refresh, authenticated rate-limit access and model discovery use the
    official app-server protocol. No tokens or provider diagnostics cross stdout.
    """
    with _session_lock(root) as home:
        credential_reference(root)
        program = _executable(executable or Path(_session_owner(root)["executable"]))
        with subprocess.Popen([str(program), "-c", 'cli_auth_credentials_store="file"',
            "app-server", "--listen", "stdio://"], env=_environment(home),
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL) as process:
            deadline = time.monotonic() + ACCESS_TIMEOUT_SECONDS
            pending = bytearray()
            remaining = MAX_RPC_BYTES
            with selectors.DefaultSelector() as selector:
                selector.register(process.stdout, selectors.EVENT_READ)

                def request(identity, method, params=None):
                    nonlocal remaining
                    message = {"method": method}
                    if identity is not None:
                        message["id"] = identity
                    if params is not None:
                        message["params"] = params
                    process.stdin.write(json.dumps(message).encode() + b"\n")
                    process.stdin.flush()
                    if identity is None:
                        return None
                    while True:
                        while b"\n" not in pending:
                            wait = deadline - time.monotonic()
                            if wait <= 0 or not selector.select(wait):
                                raise ModelAccessError("Stand model access check timed out; retry when the provider is available", 83)
                            data = os.read(process.stdout.fileno(), min(65536, remaining + 1))
                            remaining -= len(data)
                            if not data or remaining < 0:
                                raise ModelAccessError("Codex model access channel closed or exceeded its response limit", 84)
                            pending.extend(data)
                        line, _, rest = pending.partition(b"\n")
                        pending[:] = rest
                        response = json.loads(line)
                        if not isinstance(response, dict):
                            raise ModelAccessError("Codex returned invalid model access metadata", 84)
                        if response.get("id") != identity:
                            continue
                        if "error" in response or "result" not in response:
                            code, diagnosis = {
                                "account/read": (80, "account refresh"),
                                "account/rateLimits/read": (81, "reading account rate limits"),
                                "model/list": (82, "model discovery"),
                            }.get(method, (84, "native client initialization"))
                            raise ModelAccessError(f"Stand model access check failed during {diagnosis}; retry or check provider availability", code)
                        return response["result"]

                try:
                    request(1, "initialize", {"clientInfo": {"name": "octacity-stand", "version": "1"}})
                    request(None, "initialized")
                    account = request(2, "account/read", {"refreshToken": True})
                    if (not isinstance(account, dict) or not isinstance(account.get("account"), dict)
                        or account["account"].get("type") != "chatgpt"):
                        raise ModelAccessError("Stand model sign-in is required; run tools/factory-stand-login", 86)
                    rates = request(3, "account/rateLimits/read", {})
                    page = request(4, "model/list", {"limit": 100, "includeHidden": False})
                    if (not isinstance(rates, dict) or not isinstance(rates.get("rateLimits"), dict)
                        or not isinstance(page, dict) or not isinstance(page.get("data"), list)):
                        raise ModelAccessError("Codex returned invalid model access metadata", 84)
                    models = [item["model"] for item in page["data"]
                        if isinstance(item, dict) and isinstance(item.get("model"), str) and item["model"]]
                    if not models:
                        raise ModelAccessError("No models are available during model discovery for the stand session", 82)
                    read_auth(home / "auth.json")
                    return models
                finally:
                    # A broken input pipe must not bypass termination and turn
                    # Popen.__exit__ into an unbounded wait for the native client.
                    try:
                        process.stdin.close()
                    except OSError:
                        pass
                    process.terminate()
                    try:
                        process.wait(timeout=2)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait(timeout=2)


def read_auth(path: Path) -> bytes:
    """Validate the selected native file; Codex owns its tokens and refresh."""
    try:
        contents = state.read_regular_file(path, "stand model session", max_bytes=MAX_AUTH_BYTES,
            modes=frozenset({0o600}))
        value = json.loads(contents)
        tokens = value.get("tokens")
        if (value.get("auth_mode") != "chatgpt" or value.get("OPENAI_API_KEY") not in (None, "")
            or not isinstance(tokens, dict)
            or any(not isinstance(tokens.get(name), str) or not tokens[name]
                   for name in ("access_token", "refresh_token"))):
            raise ValueError("unsupported authentication")
        return contents
    except (OSError, UnicodeError, ValueError, AttributeError, state.StateError):
        raise ModelAccessError("Stand model session is invalid; run tools/factory-stand-login", 85) from None


def _session_owner(root: Path) -> dict:
    home = session_directory(root)
    try:
        owner = json.loads(state.read_regular_file(home / "session.json", "stand session owner",
            max_bytes=4096, modes=frozenset({0o600})))
        if (not isinstance(owner, dict) or set(owner) != {*SESSION_OWNER, "executable"}
            or any(owner.get(key) != value for key, value in SESSION_OWNER.items())
            or not isinstance(owner.get("executable"), str) or not Path(owner["executable"]).is_absolute()):
            raise ValueError("not a stand session")
        return owner
    except (OSError, ValueError, state.StateError):
        raise ModelAccessError("Sign in to the stand with tools/factory-stand-login; a personal login is not reused", 86) from None


def credential_reference(root: Path) -> dict:
    """Select only a session created by the stand's explicit native login flow."""
    home = session_directory(root)
    _session_owner(root)
    read_auth(home / "auth.json")
    return {"path": str(home / "auth.json"), "destination": "codex/auth.json",
            "sensitive_fields": ["/tokens"], "persist_updates": True,
            "access_check": {"program": sys.executable,
                "arguments": [str(Path(__file__).resolve()), "--check", "--root", str(root.resolve())],
                "timeout_seconds": ACCESS_TIMEOUT_SECONDS + 10}}


def refresh_access_checks(root: Path, profile: dict) -> dict:
    """Refresh only references to this stand's session; retain all operator grants."""
    current = credential_reference(root)
    updated = copy.deepcopy(profile)
    for reference in updated.get("factory_credential_profiles", {}).values():
        if (isinstance(reference, dict) and isinstance(reference.get("path"), str)
            and Path(reference["path"]).resolve() == Path(current["path"])):
            reference["access_check"] = copy.deepcopy(current["access_check"])
    return updated


def main(arguments=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path,
        default=Path(os.environ.get("OCTACITY_LOCAL_STAND_ROOT", state.DEFAULT_ROOT)))
    parser.add_argument("--codex", type=Path, help="installed native Codex CLI used for login and access checks")
    parser.add_argument("--check", action="store_true", help="refresh and check the existing session without interactive login")
    args = parser.parse_args(arguments)
    try:
        if not args.check:
            login(args.root, executable=args.codex)
        check_access(args.root, executable=args.codex)
    except ModelSessionBusy as error:
        print(f"Model access: {error}", file=sys.stderr)
        return 75
    except ModelAccessError as error:
        print(f"Model access: {error}", file=sys.stderr)
        return error.exit_code
    except ModelSessionError as error:
        print(f"Model access: {error}", file=sys.stderr)
        return 2
    except (OSError, ValueError, subprocess.SubprocessError):
        print("Native model access client failed; check its installation and provider availability", file=sys.stderr)
        return 84
    print("Stand model session is ready")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
