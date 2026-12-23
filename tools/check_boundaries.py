"""Check all declared Cargo edges, including optional, target, build, and dev edges."""

import json
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DOMAIN = {"tr-assets", "tr-format", "tr-protocol", "tr-sim", "tr-render", "tr-ui"}
ALLOWED = {
    "tr-core": set(),
    **{name: {"tr-core"} for name in DOMAIN},
    "tr-app": DOMAIN | {"tr-core"},
    "tr-prepare": {"tr-core", "tr-assets"},
    "tr-harness": {"tr-core", "tr-format", "tr-protocol", "tr-sim"},
}


def violations(packages):
    members = {pkg["name"]: Path(pkg["manifest_path"]).parent for pkg in packages}
    for name in sorted(members.keys() ^ ALLOWED.keys()):
        yield f"Workspace and dependency policy disagree on member {name}"

    for pkg in packages:
        source = pkg["name"]
        for dep in pkg["dependencies"]:
            # Cargo keeps the package name here even for renamed dependencies.
            target = dep["name"]
            if target in members:
                if target not in ALLOWED.get(source, set()):
                    yield f"Forbidden workspace edge {source} -> {target}"
                if dep.get("path") != str(members[target]):
                    yield f"{source} must use the workspace copy of {target}"
            elif source in {"tr-core", "tr-sim"}:
                yield f"External dependency in headless code {source} -> {target}"


if __name__ == "__main__":
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked"],
        cwd=ROOT,
    ))
    errors = list(violations(metadata["packages"]))
    if errors:
        raise SystemExit("\n".join(errors))
    print(f"Dependency boundaries verified for {len(ALLOWED)} crates.")
