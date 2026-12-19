"""Choose PR suites and identify equivalent checks from a merged PR."""

import json
import os
import subprocess
import sys
from datetime import UTC, datetime, timedelta

# Number of jobs in a complete PR suite, including matrix legs. A different
# count or any skipped/unsuccessful job forces the whole suite to run on main.
SUITES = {
    "quality": 1,
    "all-features": 1,
    "services": 1,
    "wasm32-domains": 1,
    "gateway": 6,
    "distributed-cli": 1,
    "observability": 1,
    "graphql": 4,
    "e2e-ui": 2,  # offline + browser. The kind deployment runs separately.
    "js-client": 2,
    "game-demos": 1,
    "celld": 3,
}
CORE = {"quality", "all-features", "services", "wasm32-domains"}
GAME = {"game-demos", "wasm32-domains"}
UI = {"e2e-ui", "gateway", "wasm32-domains"}
# First matching rule wins for each path. Shared inputs and new areas use
# the full set by default. Keep README.md in that set for Rust doctests.
RULES = [
    (("docs/", ".kb/", ".agents/", ".codex/", "AGENTS.md", "CHANGELOG.md"), set()),
    (("js/",), {"js-client", "gateway", "e2e-ui", "game-demos"}),
    (("examples/game/sveltekit/", "examples/game/renderer/"), {"game-demos"}),
    (("examples/game/", "game_services/"), GAME),
    (
        ("distributed_game/", "distributed_game_macros/", "distributed_leaderboard/"),
        CORE | GAME | {"celld"},
    ),
    (("tests/gateway-",), {"gateway"}),
    (("tests/e2e-ui/ui/", "tests/e2e-ui/gateway/"), {"e2e-ui", "gateway"}),
    (("tests/e2e-ui/",), UI | {"celld"}),
    (("tests/celld/", "tests/e2e-celld/"), {"celld"}),
    ((".celld-", "scripts/celld.sh"), GAME | {"celld"}),
    (
        ("src/application/", "src/microsvc/"),
        CORE | UI | {"distributed-cli", "celld", "graphql", "observability"},
    ),
    (("distributed_cli/",), CORE | UI | {"distributed-cli", "celld"}),
    (("src/gateway/", "tests/gateway/"), CORE | {"gateway", "e2e-ui"}),
    (("src/graphql/", "tests/graphql/"), CORE | UI | {"graphql", "distributed-cli"}),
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
        CORE | UI | {"distributed-cli", "graphql", "observability"},
    ),
]


def select(paths):
    selected = set()
    for path in paths:
        for prefixes, suites in RULES:
            if path.startswith(prefixes):
                selected.update(suites)
                break
        else:
            return set(SUITES)
    return selected


def pr_suites():
    if os.environ["GITHUB_EVENT_NAME"] != "pull_request":
        return set(SUITES)
    # The shallow checkout includes both parents of GitHub's test merge.
    # Disabling rename detection selects both the old and new areas.
    diff = subprocess.check_output(
        ["git", "diff", "--no-renames", "--name-only", "-z", "HEAD^1", "HEAD"]
    )
    return select(os.fsdecode(diff).split("\0")[:-1])


def api(path):
    result = subprocess.run(
        ["gh", "api", f"repos/{os.environ['GITHUB_REPOSITORY']}/{path}"],
        check=True,
        capture_output=True,
        timeout=12,
    )
    return json.loads(result.stdout)


def passed_suites(jobs):
    passed = set()
    for suite, count in SUITES.items():
        # The external quality provider follows a mutable branch. Recheck
        # it on main. Only local workflows are bound to the tested tree.
        if suite == "quality":
            continue
        group = [
            job
            for job in jobs
            if job["name"].startswith(suite + " / ")
            and job["name"] != "e2e-ui / e2e-ui Playwright (local GitOps kind)"
        ]
        if (
            len(group) == count
            and len({job["name"] for job in group}) == count
            and all(job["conclusion"] == "success" for job in group)
        ):
            passed.add(suite)
    return passed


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
    head = pr["head"]["sha"]
    runs = api(f"actions/workflows/on-pr-quality.yaml/runs?event=pull_request&head_sha={head}")
    if not runs["workflow_runs"]:
        return set()
    run = runs["workflow_runs"][0]
    if (
        run["conclusion"] != "success"
        or run["head_sha"] != head
        or run["head_repository"]["full_name"] != repo
        or run["event"] != "pull_request"
        or run["path"] != ".github/workflows/on-pr-quality.yaml"
    ):
        return set()
    created = datetime.fromisoformat(run["created_at"])
    if datetime.now(UTC) - created > timedelta(hours=24):
        return set()

    # run.head_sha is the branch tip. GitHub resolves local workflow calls
    # against the synthetic merge commit that checkout actually tested.
    refs = {
        (wf["ref"], wf["sha"])
        for wf in run["referenced_workflows"]
        if wf["path"].startswith(repo + "/.github/workflows/")
    }
    if len(refs) != 1:
        return set()
    ref, tested = refs.pop()
    if ref != f"refs/pull/{pr['number']}/merge":
        return set()
    commit = api(f"git/commits/{tested}")
    if (
        commit["tree"]["sha"] != tree
        or len(commit["parents"]) != 2
        or commit["parents"][1]["sha"] != head
    ):
        return set()

    jobs = api(f"actions/runs/{run['id']}/jobs?per_page=100")
    if jobs["total_count"] != len(jobs["jobs"]):
        return set()
    print(f"Verified PR #{pr['number']} run {run['id']} at tree {tree}")
    return passed_suites(jobs["jobs"])


def reusable_suites():
    if os.environ["GITHUB_RUN_ATTEMPT"] != "1":
        return set()
    tree = subprocess.check_output(["git", "rev-parse", "HEAD^{tree}"], text=True).strip()
    try:
        return verified_suites(os.environ["GITHUB_SHA"], tree, os.environ["GITHUB_REPOSITORY"])
    except (subprocess.SubprocessError, OSError, ValueError, KeyError, TypeError) as error:
        print(f"::notice::PR evidence unavailable ({type(error).__name__}). Running all checks.")
        return set()


if __name__ == "__main__":
    mode = sys.argv[1]
    if mode == "select":
        suites = pr_suites()
        label = "Selected checks"
    elif mode == "reuse":
        suites = reusable_suites()
        label = "Verified PR checks reused on main"
    else:
        raise SystemExit("Expected select or reuse")
    with open(os.environ["GITHUB_OUTPUT"], "a") as output:
        print("suites=" + json.dumps(sorted(suites)), file=output)
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as summary:
        print(f"**{label}**", ", ".join(sorted(suites)) or "none", file=summary)
