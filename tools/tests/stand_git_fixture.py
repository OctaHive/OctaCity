"""Temporary Git checkouts for stand Runtime, image and Compose tests."""
from pathlib import Path
import subprocess


REPOSITORY_PINS = (
    "Cargo.toml", "rust-toolchain.toml", "ui/.node-version", ".github/octa-source-revision",
    "deployment/local-stand/inputs.json",
)


def git(repository: Path, *args: str) -> None:
    subprocess.run(["git", "-C", str(repository), *args], check=True, capture_output=True)


def init_git_repository(repository: Path) -> None:
    """Set fixture commit author and signing policy locally for every revision."""
    git(repository, "init", "-q")
    git(repository, "config", "--local", "user.name", "Fixture")
    git(repository, "config", "--local", "user.email", "fixture@example.invalid")
    git(repository, "config", "--local", "commit.gpgsign", "false")


def guest_build_repository(source: Path) -> None:
    """Commit the policy files used by guest-only installer fixtures."""
    relative = Path("deployment/local-stand")
    policy = Path(__file__).resolve().parents[2] / relative
    (source / relative).mkdir(parents=True)
    for name in ("factory-runtime-sandbox.json", "factory-runtime.json",
                 "factory-codex-requirements.toml", "retained-image-layout.json"):
        (source / relative / name).write_bytes((policy / name).read_bytes())
    for pin in REPOSITORY_PINS:
        target = source / pin
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes((policy.parents[1] / pin).read_bytes())
    init_git_repository(source)
    git(source, "add", ".")
    git(source, "commit", "-qm", "guest policy fixture")


def ui_build_repository(source: Path, *, pins: str = "{}") -> None:
    repository = Path(__file__).resolve().parents[2]
    source.mkdir()
    for name, content in {
        ".dockerignore": "**\n!ui/\n!ui/**\n!Cargo.toml\n",
        "Cargo.lock": "", "ui/package.json": '{"packageManager":"pnpm@12.8.1"}',
        "deployment/local-stand/delivery-octa-sources.json": pins,
        "ui/.npmrc": "ignore-scripts=true\n", "docs/guide.md": "first guide",
        **{name: (repository / name).read_text(encoding="utf-8") for name in REPOSITORY_PINS},
    }.items():
        target = source / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(content, encoding="utf-8")
    init_git_repository(source)
    git(source, "add", ".")
    git(source, "commit", "-qm", "fixture")
