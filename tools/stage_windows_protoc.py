"""Stage the pinned Windows protobuf compiler for GitHub Actions."""

import os
from pathlib import Path
import sys
import tempfile
from zipfile import BadZipFile, ZipFile

from pinned_source_archive import SourceArchiveError, download


PROTOC_ARCHIVE = {
    "tag": "protoc v36.2 for Windows x64",
    "archive_url": "https://github.com/protocolbuffers/protobuf/releases/download/v36.2/protoc-36.2-win64.zip",
    "sha256": "f0c128dc0d8492eceece83bb459a4c0e316764b929ffbf1aa416357fd644edd3",
    "archive_max_bytes": 3_565_086,
}


def main() -> int:
    if os.environ.get("RUNNER_ARCH") != "X64":
        print("Windows protoc setup requires an X64 runner", file=sys.stderr)
        return 1
    runner_temp = Path(os.environ["RUNNER_TEMP"])
    try:
        with tempfile.TemporaryDirectory(dir=runner_temp) as temporary:
            archive = Path(temporary) / "protoc.zip"
            download(PROTOC_ARCHIVE, archive)
            with ZipFile(archive) as bundle:
                bundle.getinfo("bin/protoc.exe")
                bundle.getinfo("include/google/protobuf/descriptor.proto")
                output = Path(tempfile.mkdtemp(prefix="octacity-protoc-", dir=runner_temp))
                bundle.extractall(output)
        compiler = output / "bin" / "protoc.exe"
        with Path(os.environ["GITHUB_ENV"]).open("a", encoding="utf-8") as environment:
            environment.write(f"PROTOC={compiler}\n")
        with Path(os.environ["GITHUB_PATH"]).open("a", encoding="utf-8") as path:
            path.write(f"{compiler.parent}\n")
    except (SourceArchiveError, OSError, BadZipFile, KeyError) as error:
        print(f"Windows protoc setup failed: {error}", file=sys.stderr)
        return 1
    print(compiler)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
