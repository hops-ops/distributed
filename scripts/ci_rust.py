"""Resolve a Cargo update to the workspace crates and optional features using it."""

import json
import subprocess
import tomllib
from collections import defaultdict

# Heavy integrations that depend on optional features of the root package.
FEATURES = {
    "otel": {"observability"},
    "metrics": {"observability"},
    "graphql": {"graphql", "gateway", "e2e-ui"},
    "gateway": {"gateway"},
    "gateway-native": {"gateway"},
    "gateway-worker": {"gateway"},
    "gateway-graphql-native": {"gateway", "graphql"},
    "cloudflare-workers": {"celld", "gateway", "game-demos"},
}


def affected_dependencies(before, after):
    """Trace changed lock entries back through both graphs, including removed edges."""
    reverse = defaultdict(set)

    def packages(lock):
        entries = defaultdict(list)
        for package in lock["package"]:
            name = package["name"]
            entries[name].append(package)
            for dependency in package.get("dependencies", []):
                reverse[dependency.split()[0]].add(name)
        return entries

    old, new = packages(before), packages(after)
    changed = {name for name in old.keys() | new.keys() if old[name] != new[name]}
    # Walk external crates only. Workspace edges are handled using cargo
    # metadata, so a change to an optional root dependency stays scoped.
    external = {p["name"] for lock in (before, after) for p in lock["package"] if "source" in p}
    affected = changed & external
    pending = list(affected)
    while pending:
        for parent in reverse[pending.pop()] & external - affected:
            affected.add(parent)
            pending.append(parent)
    return affected


def manifest_changes(old, new):
    names = set()
    for section in ("dependencies", "dev-dependencies", "build-dependencies"):
        before, after = old.pop(section, {}), new.pop(section, {})
        for key in before.keys() | after.keys():
            if before.get(key) == after.get(key):
                continue
            for dep in (before.get(key), after.get(key)):
                if dep is not None:
                    names.add(dep.get("package", key) if isinstance(dep, dict) else key)
    # Feature definitions, workspace membership, targets and packaging
    # changes can alter the build graph beyond a single dependency.
    return names if old == new else None


def cargo_impact(base):
    def read(revision, path):
        return tomllib.loads(
            subprocess.check_output(["git", "show", f"{revision}:{path}"], text=True)
        )

    changed = manifest_changes(read(base, "Cargo.toml"), read("HEAD", "Cargo.toml"))
    if changed is None:
        return None
    changed |= affected_dependencies(read(base, "Cargo.lock"), read("HEAD", "Cargo.lock"))
    metadata = json.loads(
        subprocess.check_output(
            ["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked"], timeout=30
        )
    )
    paths = set()
    suites = set()
    for package in metadata["packages"]:
        for dep in package["dependencies"]:
            if dep["name"] not in changed:
                continue
            if package["name"] != "distributed":
                paths.add(package["manifest_path"].removeprefix(metadata["workspace_root"] + "/"))
                continue
            if dep["kind"] == "dev":
                # Dev dependencies are exercised by the workspace job.
                if dep["name"].startswith(("opentelemetry", "tracing")):
                    suites.add("observability")
                continue
            key = dep["rename"] or dep["name"]
            features = {
                feature
                for feature, deps in package["features"].items()
                if f"dep:{key}" in deps or key in deps
            }
            if not dep["optional"] or not features or not features <= FEATURES.keys():
                return None
            for feature in features:
                suites.update(FEATURES[feature])
    if not paths and not suites:
        return None
    return paths, suites
