"""Enforce the planned GitHub Actions jobs and explain the verdict."""

import json
import os
from pathlib import Path

from ci_plan import GATEWAY, groups, verify_label_event


def run_link(run_id):
    return f"[run {run_id}]({os.environ['GITHUB_SERVER_URL']}/{os.environ['GITHUB_REPOSITORY']}/actions/runs/{run_id})"


def names(checks):
    labels = {
        "all-features": "each-feature build",
        "services": "workspace coverage and doctests",
        "graphql": "GraphQL identity and OIDC",
        "e2e-ui": "offline UI and live browser tests",
        "lint": "workflow lint",
    }
    return ", ".join(labels.get(check, f"`{check}`") for check in sorted(checks)) or "None"


def verdict(jobs, event):
    plan = jobs["plan"]
    if plan["result"] == "skipped":
        if event != "pull_request":
            raise SystemExit("Planning was skipped outside a PR")
        original = verify_label_event()
        return (
            {
                "Passed": "Label approval and verification of prior fast checks",
                "Deferred to queue": f"See the summary in {run_link(original)}",
                "Reused": f"Fast checks from {run_link(original)}",
            },
            [],
        )

    if plan["result"] != "success":
        return ({"Passed": "None", "Deferred": "Unknown", "Reused": "None"}, ["CI planning failed"])

    outputs = plan["outputs"]
    selected = set(json.loads(outputs["suites"]))
    checks = set(json.loads(outputs["checks"]))
    deferred = set(json.loads(outputs["deferred"]))
    reused = json.loads(outputs["reused"])
    failures = []
    passed = []
    if (
        groups(checks) != selected
        or checks & (deferred | reused.keys())
        or deferred & reused.keys()
    ):
        failures.append("Inconsistent check selection")
    if reused and event != "merge_group":
        failures.append("Checks were reused outside the queue")
    if deferred and event != "pull_request":
        failures.append("Checks were deferred outside a PR")
    for name in sorted((jobs.keys() - {"plan"}) | selected):
        expected = "success" if name in selected else "skipped"
        actual = jobs.get(name, {}).get("result", "missing")
        if actual != expected:
            failures.append(f"`{name}` reported `{actual}` (expected `{expected}`)")
        elif actual == "success":
            passed.extend(sorted(checks & GATEWAY.keys()) if name == "gateway" else [name])

    sources = {}
    for check, run_id in reused.items():
        sources.setdefault(run_id, []).append(check)
    rows = {
        "Passed": "Planning, docs and planner tests" + (f", {names(passed)}" if passed else ""),
        "Deferred to queue": names(deferred),
        "Reused": "<br>".join(
            f"{names(items)} from {run_link(run)}" for run, items in sources.items()
        )
        or "None",
    }
    return rows, failures


def report(rows, failures, event):
    lines = [
        f"## CI gate {'failed' if failures else 'passed'}",
        "",
        "| Result | Checks |",
        "| --- | --- |",
    ]
    if failures:
        lines.append("| Problems | " + "<br>".join(failures) + " |")
    lines.extend(f"| {title} | {detail} |" for title, detail in rows.items())
    if event == "pull_request":
        lines += [
            "",
            "JS, workflow lint and optional early runs report separately. The queue verifies affected checks and can reuse matching passes.",
        ]
    elif event == "merge_group":
        lines += [
            "",
            "Release pushes on main still require all outstanding checks, including the kind deployment.",
        ]
    return "\n".join(lines) + "\n"


if __name__ == "__main__":
    event = os.environ["GITHUB_EVENT_NAME"]
    try:
        rows, failures = verdict(json.loads(os.environ["RESULTS"]), event)
    except (Exception, SystemExit):
        Path(os.environ["GITHUB_STEP_SUMMARY"]).write_text(
            "## CI gate failed\n\nCould not verify the plan or the previous run. See the gate log.\n"
        )
        raise
    Path(os.environ["GITHUB_STEP_SUMMARY"]).write_text(report(rows, failures, event))
    if failures:
        raise SystemExit("\n".join(failures))
