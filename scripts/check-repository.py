"""Repository invariants outside Cargo and the SDK schema tests."""
import os
from pathlib import Path
import re
import subprocess
import sys


def violations(files):
    integration = Path("crates/dukcut-engine/tests/integration")
    modules = set(re.findall(r"^mod (\w+);", (integration / "main.rs").read_text(), re.M))
    for path in sorted(files):
        if any(re.fullmatch(r"[._-]*(plans?|planning|archives?|archived|pr[-_]snapshots?)", part, re.I)
               for part in path.parts[:-1]):
            yield f"{path}: keep plans in issues and archives in git history"
        if path.name != "PLAN-3D.md" or path.parent != Path("."):
            if re.match(r"^(plans?|archive|pr[-_]snapshot)([-_.]|$)", path.name, re.I) and path.suffix.lower() in {".md", ".mdx", ".txt"}:
                yield f"{path}: use issues or git history"
        if path.suffix == ".rs" and path.parent == integration.parent:
            yield f"{path}: use {integration}/main.rs to avoid linking another engine binary"
        if path.parent == integration and path.suffix == ".rs" and path.stem != "main" and path.stem not in modules:
            yield f"{path}: missing mod {path.stem}; in {integration}/main.rs"
        if path.suffix == ".md":
            for ref in re.findall(r"\]\(([^ )#]+\.md)(?:#[^ )]*)?\)", path.read_text()):
                if "://" not in ref and Path(os.path.normpath(path.parent / ref)) not in files:
                    yield f"{path}: missing {ref}"
    index = Path("docs/README.md").read_text()
    for path in sorted(files):
        if path.parent == Path("docs") and path.name != "README.md" and path.suffix == ".md":
            if f"]({path.name})" not in index:
                yield f"{path}: missing from docs/README.md"


if __name__ == "__main__":
    tracked = subprocess.check_output(["git", "ls-files", "-z"]).decode().split("\0")
    errors = list(violations({Path(p) for p in tracked if p and Path(p).is_file()}))
    for error in errors:
        print(error, file=sys.stderr)
    sys.exit(bool(errors))
