"""Select checks for PRs and queued merges, and verify prior runs before reuse."""

import json
import os
import re
import subprocess
import sys
import time
from datetime import UTC, datetime, timedelta
from pathlib import Path

from ci_pr_workflows import GROUPS
from ci_rust import cargo_impact

# PRs trigger these directly with native paths. A merge group must check
# the combined changes, including anything a PR path filter missed.
NATIVE = {
    "on-pr-js.yaml": ("js-client", "integration-js"),
    **{f"on-pr-{name}.yaml": (job, callee) for name, (job, callee, _, _) in GROUPS.items()},
}
GATEWAY = {
    "gateway-fixtures": "fixtures (portable contracts, native adapter)",
    "gateway-auth": "auth",
    "gateway-graphql": "graphql",
    "gateway-freshness": "freshness",
    "gateway-worker": "worker",
    "gateway-application": "application",
}
# Expected job counts include every matrix leg. The kind deployment is
# always required on main and is outside the two reusable UI checks.
SUITES = {
    "quality": 1,
    "all-features": 1,
    "services": 1,
    "wasm32-domains": 1,
    "distributed-cli": 1,
    "observability": 1,
    "graphql": 4,
    "e2e-ui": 2,
    "js-client": 2,
    "game-demos": 1,
    "celld": 3,
}
ALL = set(SUITES) | set(GATEWAY)
# The core PR gate never waits on an optional workflow. Merge groups use
# the full selector, including every affected individual gateway check.
FAST_PR = ALL - {job for job, _ in NATIVE.values()} - set(GATEWAY)
CORE = {"quality", "all-features", "services", "wasm32-domains"}
GAME = {"game-demos", "wasm32-domains"}
UI = {"e2e-ui", "gateway-application", "wasm32-domains"}

# First matching rule per path, union across all changes. Unknown paths
# keep broad coverage. The root Cargo files are resolved separately.
RULES = [
    (
        (
            "docs/",
            ".kb/",
            ".agents/",
            ".codex/",
            "AGENTS.md",
            "CHANGELOG.md",
            ".github/workflows/README.md",
            ".github/workflows/on-pr-quality.yaml",
            ".github/workflows/ci-gate.yaml",
            ".github/workflows/on-push-main-version-and-tag.yaml",
            "scripts/ci_plan.py",
            "scripts/ci_gate.py",
            "scripts/ci_pr_workflows.py",
            "scripts/ci_rust.py",
            "scripts/test_ci_plan.py",
            ".github/workflows/rebuild-cli.yaml",
            ".github/workflows/on-v-tag-publish.yaml",
            ".github/workflows/quality.yaml",
        ),
        set(),
    ),
    ((".github/workflows/on-pr-workflows.yaml",), set()),
    (("README.md",), {"quality", "services"}),
    (
        (
            "scripts/coverage/",
            ".config/nextest.toml",
            "compose.yaml",
            "Makefile",
            ".github/workflows/integration-services.yaml",
        ),
        {"services"},
    ),
    ((".github/workflows/test-all-features.yaml",), {"all-features"}),
    (("scripts/check-doc-paths.py",), set()),
    (("js/",), {"js-client", "gateway-freshness", "e2e-ui", "game-demos"}),
    (("examples/game/sveltekit/", "examples/game/renderer/"), {"game-demos"}),
    (("examples/game/", "game_services/", "distributed_game_babylon/"), GAME),
    (
        (
            "distributed_game/",
            "distributed_game_macros/",
            "distributed_game_toolkit/",
            "distributed_game_three/",
            "distributed_leaderboard/",
        ),
        CORE | GAME | {"celld"},
    ),
    (("domains/scripts/", "domains/package", "domains/tsconfig.json"), {"js-client"}),
    (("domains/",), CORE | {"distributed-cli"}),
    (
        (
            "distributed_toolkit/",
            "distributed_mcp/",
        ),
        CORE,
    ),
    (("tests/gateway-worker/",), {"gateway-worker"}),
    (("tests/gateway-native/", "tests/gateway-portable/"), {"gateway-fixtures"}),
    (("tests/gateway-auth/",), {"gateway-auth", "gateway-worker", "gateway-application"}),
    (("tests/gateway-postgres/",), {"gateway-freshness"}),
    (("tests/e2e-ui/ui/", "tests/e2e-ui/gateway/"), {"e2e-ui", "gateway-application"}),
    (("tests/e2e-ui/",), UI | {"celld"}),
    (("tests/celld/", "tests/e2e-celld/"), {"celld"}),
    ((".celld-", "scripts/celld.sh"), GAME | {"celld"}),
    (
        ("src/application/", "src/microsvc/"),
        CORE | UI | {"distributed-cli", "celld", "graphql", "observability"},
    ),
    (("distributed_cli/tests/",), {"distributed-cli", "services"}),
    (("distributed_cli/",), CORE | UI | {"distributed-cli", "celld", "gateway-freshness"}),
    (("src/gateway/worker/",), CORE | {"gateway-worker"}),
    (
        ("src/gateway/", "tests/gateway/"),
        CORE | set(GATEWAY) | {"e2e-ui"},
    ),
    (
        ("src/graphql/", "tests/graphql/"),
        CORE | UI | {"graphql", "distributed-cli", "gateway-graphql", "gateway-worker"},
    ),
    (("scripts/oidc-", "scripts/ci-bootstrap-graphql-oidc"), {"graphql", "celld", "e2e-ui"}),
    (
        (
            "src/metrics/",
            "src/telemetry.rs",
            "src/http_telemetry.rs",
            "src/trace_context.rs",
            "tests/observability/",
        ),
        CORE | {"observability"},
    ),
    (("tests/core/", "tests/services/", "tests/transports/", "tests/read_models/"), CORE),
    (
        ("src/", "migrations/", "tests/repositories/"),
        CORE | UI | {"distributed-cli", "graphql", "observability", "gateway-graphql"},
    ),
]
for workflow, (suite, callee) in NATIVE.items():
    checks = set(GATEWAY) if suite == "gateway" else {suite}
    RULES.append(((f".github/workflows/{workflow}", f".github/workflows/{callee}.yaml"), checks))
for suite in ("distributed-cli", "observability", "wasm32-domains"):
    RULES.append(((f".github/workflows/integration-{suite}.yaml",), {suite}))


def select(paths, base=None):
    paths = set(paths)
    selected = set()
    if paths & {"Cargo.toml", "Cargo.lock"}:
        if not base:
            return ALL.copy()
        try:
            impact = cargo_impact(base)
        except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError):
            impact = None
        if impact is None:
            return ALL.copy()
        manifests, features = impact
        paths.difference_update({"Cargo.toml", "Cargo.lock"})
        paths.update(manifests)
        selected.update(CORE | features)
        if "gateway" in selected:
            selected.remove("gateway")
            selected.update(GATEWAY)
    for path in paths:
        # The domain contract compiles GraphQL against the Rust catalog and
        # ships the same documents in the npm package.
        parts = path.split("/")
        if len(parts) >= 4 and parts[0] == "domains" and parts[1] != "commerce":
            if parts[1] in {
                "assets", "content", "economy", "groups", "matches", "players",
                "progression", "relationships", "safety", "support",
            }:
                selected.update(GAME | {"celld"})
            if parts[1] in {
                "access", "automation", "billing", "community", "discovery", "engagement",
                "identity", "learning", "moderation", "notifications", "nurture", "support",
            }:
                selected.update(UI)
        if len(parts) >= 4 and parts[0] == "domains" and parts[2] in {"js", "graphql"}:
            selected.add("js-client")
            if parts[2] == "js":
                continue
        for prefixes, suites in RULES:
            if path.startswith(prefixes):
                selected.update(suites)
                break
        else:
            return ALL.copy()
    return selected


def groups(checks):
    return (checks - GATEWAY.keys()) | ({"gateway"} if checks & GATEWAY.keys() else set())


def changed_paths(base):
    diff = subprocess.check_output(
        ["git", "diff", "--no-renames", "--name-only", "-z", base, "HEAD"]
    )
    return os.fsdecode(diff).split("\0")[:-1]


def affected_checks():
    event = os.environ["GITHUB_EVENT_NAME"]
    if event == "pull_request":
        return select(changed_paths("HEAD^1"), "HEAD^1")
    if event == "merge_group":
        group = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text())["merge_group"]
        base = group["base_sha"]
        paths = changed_paths(base)
        checks = select(paths, base)
        if any(path.startswith(".github/workflows/") for path in paths):
            checks.add("lint")
        return checks
    return ALL | {"lint"}


def gate_plan():
    """Partition the affected checks without treating unselected jobs as passes."""
    affected = affected_checks()
    event = os.environ["GITHUB_EVENT_NAME"]
    if event == "pull_request":
        # JS has a separate native workflow. Only integration groups are deferred.
        return affected & FAST_PR, affected - FAST_PR - {"js-client"}, {}
    if event == "merge_group":
        sources = {}
        reused = affected & reusable_suites(queued_pr(), sources)
        return affected - reused, set(), {name: sources[name] for name in sorted(reused)}
    return affected, set(), {}


def api(path):
    result = subprocess.run(
        ["gh", "api", f"repos/{os.environ['GITHUB_REPOSITORY']}/{path}"],
        check=True,
        capture_output=True,
        timeout=10,
    )
    return json.loads(result.stdout)


def passed_suites(jobs):
    passed = set()
    for suite, count in SUITES.items():
        # The external provider follows a mutable branch.
        if suite == "quality":
            continue
        group = [
            job
            for job in jobs
            if job["name"].startswith(suite + " / ")
            and job["name"] != "e2e-ui / e2e-ui Playwright (local GitOps kind)"
        ]
        names = {job["name"] for job in group}
        if suite == "services" and names != {
            "services / Workspace coverage and doctests (all features, real services)"
        }:
            continue
        if (
            len(group) == count
            and len(names) == count
            and all(job["conclusion"] == "success" for job in group)
        ):
            passed.add(suite)
    for check, name in GATEWAY.items():
        matches = [job["conclusion"] for job in jobs if job["name"] == "gateway / " + name]
        if matches == ["success"]:
            passed.add(check)
    return passed


def successful(run, repo):
    return (
        run["conclusion"] == "success"
        and run["head_repository"]["full_name"] == repo
        and datetime.now(UTC) - datetime.fromisoformat(run["created_at"]) <= timedelta(hours=24)
    )


def evidence(run):
    data = api(f"actions/runs/{run['id']}/jobs?per_page=100")
    if data["total_count"] != len(data["jobs"]):
        return set()
    if data["jobs"] and all(job["conclusion"] == "skipped" for job in data["jobs"]):
        return None
    checks = passed_suites(data["jobs"])
    print(f"Run {run['id']} passed {sorted(checks)}")
    return checks


def verify_label_event():
    """GitHub only counts the latest workflow run, even on a side label event."""
    pr = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text())["pull_request"]
    number, head = pr["number"], pr["head"]["sha"]
    if not any(label["name"].lower() == "ok-to-test" for label in pr["labels"]):
        raise SystemExit("Missing ok-to-test approval")
    runs = api(
        f"actions/workflows/on-pr-quality.yaml/runs?event=pull_request&head_sha={head}&per_page=100"
    )
    run = max(
        (
            candidate
            for candidate in runs["workflow_runs"]
            if candidate["display_title"] == f"PR #{number} fast checks"
            and candidate["event"] == "pull_request"
            and candidate["head_sha"] == head
            and candidate["head_repository"]["full_name"] == pr["head"]["repo"]["full_name"]
            and candidate["run_number"] < int(os.environ["GITHUB_RUN_NUMBER"])
        ),
        key=lambda r: r["run_number"],
        default=None,
    )
    if not run:
        raise SystemExit("No fast checks for this head. Remove and reapply ok-to-test.")
    run_id = run["id"]
    print(f"Verifying fast checks from run {run_id}", flush=True)
    # A label can be added while validation is running. The job timeout
    # bounds this wait. Never fall back to an older pass after a failure.
    while run["status"] != "completed":
        time.sleep(15)
        run = api(f"actions/runs/{run_id}")
    if run["conclusion"] != "success":
        raise SystemExit(f"Fast checks ended with {run['conclusion']}")
    jobs = api(f"actions/runs/{run_id}/jobs?per_page=100")["jobs"]
    for required in ("plan", "gate / CI gate"):
        if [j["conclusion"] for j in jobs if j["name"] == required] != ["success"]:
            raise SystemExit(f"Missing successful {required} in run {run_id}")

    return run_id


def pr_evidence(pr, tree, repo, sources=None):
    head = pr["head"]["sha"]
    runs = api(f"actions/runs?event=pull_request&head_sha={head}&per_page=100")
    allowed = {".github/workflows/" + name for name in [*NATIVE, "on-pr-quality.yaml"]}
    passed = set()
    commits = {}
    for run in runs["workflow_runs"]:
        if run["path"] not in allowed or run["event"] != "pull_request" or run["head_sha"] != head:
            continue
        # Side label events can create an all-skipped run on the same SHA.
        # Only the latest run that did work can supply evidence.
        if run["conclusion"] == "skipped" or (
            run["path"] == ".github/workflows/on-pr-quality.yaml"
            and run.get("display_title") == f"PR #{pr['number']} label update"
        ):
            continue
        allowed.remove(run["path"])
        if not successful(run, repo):
            continue
        result = evidence(run)
        if result is None:
            allowed.add(run["path"])
            continue
        if not result:
            continue
        refs = {
            (wf["ref"], wf["sha"])
            for wf in (run.get("referenced_workflows") or [])
            if wf["path"].startswith(repo + "/.github/workflows/")
        }
        if len(refs) != 1:
            continue
        ref, tested = refs.pop()
        if ref != f"refs/pull/{pr['number']}/merge":
            continue
        if tested not in commits:
            commits[tested] = api(f"git/commits/{tested}")
        commit = commits[tested]
        if (
            commit["tree"]["sha"] == tree
            and len(commit["parents"]) == 2
            and commit["parents"][1]["sha"] == head
        ):
            passed.update(result)
            if sources is not None:
                sources.update(dict.fromkeys(result, run["id"]))
    return passed


def queue_evidence(number, tree, repo):
    runs = api("actions/workflows/on-pr-quality.yaml/runs?event=merge_group&per_page=30")
    for run in runs["workflow_runs"]:
        if (
            run["event"] != "merge_group"
            or run["path"] != ".github/workflows/on-pr-quality.yaml"
            or not run["head_branch"].startswith(f"gh-readonly-queue/main/pr-{number}-")
        ):
            continue
        if not successful(run, repo):
            break
        tested = run["head_sha"]
        if api(f"git/commits/{tested}")["tree"]["sha"] == tree:
            return evidence(run) or set()
        break
    return set()


def verified_suites(sha, tree, repo):
    pulls = api(f"commits/{sha}/pulls")
    matches = [
        pr
        for pr in pulls
        if pr["merged_at"]
        and pr["merge_commit_sha"] == sha
        and pr["base"]["ref"] == "main"
        and pr["head"]["repo"]["full_name"] == repo
    ]
    if len(matches) != 1:
        return set()
    pr = matches[0]
    return pr_evidence(pr, tree, repo) | queue_evidence(pr["number"], tree, repo)


def queued_pr():
    # A previous green verdict can outlive label removal on the same SHA.
    # Recheck the incoming PR before launching jobs on its merge group.
    match = re.fullmatch(r"refs/heads/gh-readonly-queue/main/pr-(\d+)-.+", os.environ["GITHUB_REF"])
    if not match:
        raise SystemExit("Cannot identify queued PR")
    pr = api(f"pulls/{match[1]}")
    if pr["base"]["ref"] != "main" or not any(
        label["name"].lower() == "ok-to-test" for label in pr["labels"]
    ):
        raise SystemExit(f"PR #{match[1]} needs the ok-to-test label before queue validation")
    return pr


def reusable_suites(queued=None, sources=None):
    if os.environ["GITHUB_RUN_ATTEMPT"] != "1":
        return set()
    tree = subprocess.check_output(["git", "rev-parse", "HEAD^{tree}"], text=True).strip()
    repo = os.environ["GITHUB_REPOSITORY"]
    try:
        if queued is not None:
            if queued["head"]["repo"]["full_name"] != repo:
                return set()
            return pr_evidence(queued, tree, repo, sources)
        return verified_suites(os.environ["GITHUB_SHA"], tree, repo)
    except (
        subprocess.SubprocessError,
        OSError,
        ValueError,
        KeyError,
        TypeError,
        AttributeError,
    ) as error:
        print(f"::notice::Evidence unavailable ({type(error).__name__}). Running fresh checks.")
        return set()


if __name__ == "__main__":
    mode = sys.argv[1]
    if mode == "select":
        checks, deferred, reused = gate_plan()
        suites = groups(checks)
        label = "Selected checks"
    elif mode == "reuse":
        passed = reusable_suites()
        checks = ALL - passed
        suites = groups(ALL) - groups(checks)
        label = "Verified checks reused on main"
    else:
        raise SystemExit("Expected select or reuse")
    with open(os.environ["GITHUB_OUTPUT"], "a") as output:
        print("suites=" + json.dumps(sorted(suites)), file=output)
        print("checks=" + json.dumps(sorted(checks)), file=output)
        if mode == "select":
            print("deferred=" + json.dumps(sorted(deferred)), file=output)
            print("reused=" + json.dumps(reused), file=output)
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as summary:
        print(
            f"**{label}**",
            ", ".join(sorted(passed if mode == "reuse" else checks)) or "none",
            file=summary,
        )
