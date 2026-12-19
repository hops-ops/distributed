"""Regression checks for PR selection and the release workflow's reuse boundary."""

import os
import subprocess
import unittest
from datetime import UTC, datetime
from unittest.mock import patch

import ci_plan


class Selection(unittest.TestCase):
    def test_paths(self):
        cases = [
            (["docs/guide.md"], set()),
            (["tests/gateway-worker/Cargo.lock"], {"gateway"}),
            (["tests/core/test.rs"], ci_plan.CORE),
            (["src/telemetry.rs"], ci_plan.CORE | {"observability"}),
            (
                ["examples/game/renderer/src/lib.rs", "tests/gateway-native/Cargo.lock"],
                {"game-demos", "gateway"},
            ),
            (["docs/guide.md", "Cargo.lock"], set(ci_plan.SUITES)),
            (["README.md"], set(ci_plan.SUITES)),
            ([".github/workflows/on-pr-quality.yaml"], set(ci_plan.SUITES)),
            (["unknown/file"], set(ci_plan.SUITES)),
        ]
        for paths, expected in cases:
            with self.subTest(paths=paths):
                self.assertEqual(ci_plan.select(paths), expected)

    def test_non_pr_events_select_every_suite(self):
        for event in ("push", "merge_group", "workflow_dispatch"):
            with patch.dict(os.environ, GITHUB_EVENT_NAME=event):
                self.assertEqual(ci_plan.pr_suites(), set(ci_plan.SUITES))

    def test_rename_includes_both_paths_and_preserves_newlines(self):
        paths = b"tests/gateway-worker/a\0docs/line\nbreak\0"
        with (
            patch.dict(os.environ, GITHUB_EVENT_NAME="pull_request"),
            patch("subprocess.check_output", return_value=paths) as diff,
        ):
            self.assertEqual(ci_plan.pr_suites(), {"gateway"})
            self.assertIn("--no-renames", diff.call_args.args[0])


class Reuse(unittest.TestCase):
    def setUp(self):
        self.enterContext(patch("builtins.print"))
        self.repo = "owner/project"
        self.pr = {
            "number": 123,
            "base": {"ref": "main"},
            "merged_at": "today",
            "merge_commit_sha": "merged",
            "head": {"sha": "head", "repo": {"full_name": self.repo}},
        }
        self.workflow = {
            "ref": "refs/pull/123/merge",
            "sha": "tested",
            "path": self.repo + "/.github/workflows/integration-js.yaml@tested",
        }
        self.run = {
            "id": 42,
            "conclusion": "success",
            "event": "pull_request",
            "path": ".github/workflows/on-pr-quality.yaml",
            "head_sha": "head",
            "head_repository": {"full_name": self.repo},
            "created_at": datetime.now(UTC).isoformat(),
            "referenced_workflows": [self.workflow],
        }
        self.commit = {"tree": {"sha": "tree"}, "parents": [{"sha": "base"}, {"sha": "head"}]}
        self.jobs = [
            {"name": f"js-client / Node {node}", "conclusion": "success"} for node in (20, 24)
        ]
        self.responses = {
            "commits/merged/pulls": [self.pr],
            "actions/workflows/on-pr-quality.yaml/runs?event=pull_request&head_sha=head": {
                "workflow_runs": [self.run]
            },
            "git/commits/tested": self.commit,
            "actions/runs/42/jobs?per_page=100": {"total_count": 2, "jobs": self.jobs},
        }

    def verify(self):
        with patch("ci_plan.api", side_effect=self.responses.__getitem__):
            return ci_plan.verified_suites("merged", "tree", self.repo)

    def test_identical_tree_different_commit(self):
        self.assertEqual(self.verify(), {"js-client"})

    def test_untrusted_or_outdated_evidence(self):
        cases = [
            (self.pr, {"merged_at": None}),
            (self.pr, {"merge_commit_sha": "other"}),
            (self.pr["head"]["repo"], {"full_name": "fork/project"}),
            (self.run, {"conclusion": "failure"}),
            (self.run, {"event": "push"}),
            (self.run, {"path": "another.yaml"}),
            (self.run, {"head_sha": "earlier"}),
            (self.run, {"created_at": "2020-01-01T00:00:00Z"}),
            (self.run, {"referenced_workflows": []}),
            (self.workflow, {"ref": "refs/pull/999/merge"}),
            (self.commit, {"tree": {"sha": "other"}}),
            (self.commit["parents"][1], {"sha": "other"}),
            (self.responses["actions/runs/42/jobs?per_page=100"], {"total_count": 101}),
        ]
        for target, replacement in cases:
            with self.subTest(replacement=replacement), patch.dict(target, replacement):
                self.assertEqual(self.verify(), set())

    def test_partial_or_unsuccessful_matrix(self):
        for conclusion in ("skipped", "failure", "cancelled", None):
            self.jobs[1]["conclusion"] = conclusion
            self.assertEqual(self.verify(), set())
        self.assertEqual(ci_plan.passed_suites(self.jobs[:1]), set())
        self.assertEqual(ci_plan.passed_suites([self.jobs[0]] * 2), set())

    def test_api_failure_and_manual_rerun(self):
        with (
            patch.dict(
                os.environ, GITHUB_RUN_ATTEMPT="1", GITHUB_SHA="merged", GITHUB_REPOSITORY=self.repo
            ),
            patch("subprocess.check_output", return_value="tree"),
            patch("ci_plan.api", side_effect=subprocess.TimeoutExpired("gh", 12)) as api,
        ):
            self.assertEqual(ci_plan.reusable_suites(), set())
            os.environ["GITHUB_RUN_ATTEMPT"] = "2"
            self.assertEqual(ci_plan.reusable_suites(), set())
            api.assert_called_once()
