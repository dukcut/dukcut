"""Repository invariants outside Cargo and the SDK schema tests."""
import os
from pathlib import Path
import re
import subprocess
import sys


ARCHIVE = re.compile(
    r"(?:^|[-_. ])(?:plans?|planning|archives?|archived|pr[-_]snapshots?)(?:$|[-_. ])", re.I
)


def archived(path):
    if path == Path("PLAN-3D.md"):
        return False
    if any(ARCHIVE.search(part) for part in path.parts[:-1]):
        return True
    return path.suffix.lower() in {".md", ".mdx", ".txt", ".markdown"} and bool(
        ARCHIVE.search(path.stem)
    )


def violations(files):
    integration = Path("crates/dukcut-engine/tests/integration")
    modules = set(re.findall(r"^mod (\w+);", (integration / "main.rs").read_text(), re.M))
    if Path("AGENTS.md").stat().st_size > 512:
        yield "AGENTS.md: keep the root router within 512 bytes"
    for path in sorted(files):
        if archived(path):
            yield f"{path}: use issues for plans and git history for archives"
        if path.suffix == ".rs" and path.parent == integration.parent:
            yield f"{path}: use {integration}/main.rs to avoid linking another engine binary"
        if (path.parent == integration and path.suffix == ".rs"
                and path.stem != "main" and path.stem not in modules):
            yield f"{path}: missing mod {path.stem}; in {integration}/main.rs"
        if path.suffix == ".md":
            for ref in re.findall(r"\]\(([^ )#]+)(?:#[^ )]*)?\)", path.read_text()):
                if path != Path("AGENTS.md") and not ref.endswith(".md"):
                    continue
                if "://" not in ref and Path(os.path.normpath(path.parent / ref)) not in files:
                    yield f"{path}: missing {ref}"
    index = Path("docs/README.md").read_text()
    for path in sorted(files):
        if path.parent == Path("docs") and path.name != "README.md" and path.suffix == ".md":
            if f"]({path.name})" not in index:
                yield f"{path}: missing from docs/README.md"


if __name__ == "__main__":
    tracked = subprocess.check_output(["git", "ls-files", "-z"]).decode().split("\0")
    errors = list(violations({Path(p) for p in tracked if p}))
    for error in errors:
        print(error, file=sys.stderr)
    sys.exit(bool(errors))
