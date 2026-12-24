"""Check all declared Cargo edges, including optional, target, build, and dev edges."""

import json
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DOMAIN = {"tr-assets", "tr-format", "tr-protocol", "tr-sim", "tr-render", "tr-ui", "tr-mod"}
ALLOWED = {
    "tr-core": set(),
    **{name: {"tr-core"} for name in DOMAIN},
    "tr-app": DOMAIN | {"tr-core"},
    "tr-prepare": {"tr-core", "tr-assets"},
    "tr-harness": {"tr-core", "tr-format", "tr-protocol", "tr-sim"},
}
GPU_DEPS = {
    "tr-render": {"wgpu"},
    "tr-app": {"wgpu", "winit", "pollster", "cpal", "android-activity"},
}


def violations(packages):
    members = {pkg["name"]: Path(pkg["manifest_path"]).parent for pkg in packages}
    for name in sorted(members.keys() ^ ALLOWED.keys()):
        yield f"Workspace and dependency policy disagree on member {name}"

    for pkg in packages:
        source = pkg["name"]
        allowed = GPU_DEPS.get(source, set())
        gpu = set(pkg["features"].get("gpu", []))
        expected = {f"dep:{name}" for name in allowed}
        if source == "tr-app":
            expected.add("tr-render/gpu")
        if gpu != expected:
            yield f"Unexpected gpu feature wiring in {source}: {sorted(gpu ^ expected)}"
        for dep in pkg["dependencies"]:
            # Cargo keeps the package name here even for renamed dependencies.
            target = dep["name"]
            if target in members:
                if target not in ALLOWED.get(source, set()):
                    yield f"Forbidden workspace edge {source} -> {target}"
                if dep.get("path") != str(members[target]):
                    yield f"{source} must use the workspace copy of {target}"
            elif target not in allowed:
                yield f"Forbidden external dependency {source} -> {target}"
            else:
                platform = 'cfg(target_os = "android")' if target == "android-activity" else None
                if not dep["optional"] or dep["kind"] is not None or dep["target"] != platform:
                    yield f"Invalid GPU dependency declaration {source} -> {target}"


if __name__ == "__main__":
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        cwd=ROOT,
    ))
    members = set(metadata["workspace_members"])
    errors = list(violations([pkg for pkg in metadata["packages"] if pkg["id"] in members]))
    for node in metadata["resolve"]["nodes"]:
        if node["id"] not in members or "gpu" in node["features"]:
            errors.append(f"Default builds must stay headless and workspace-only: {node['id']}")
    if errors:
        raise SystemExit("\n".join(errors))
    print(f"Dependency boundaries verified for {len(ALLOWED)} crates.")
