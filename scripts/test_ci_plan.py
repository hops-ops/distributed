"""Regression checks for PR selection and the release workflow's reuse boundary."""

import json
import os
import subprocess
import unittest
from datetime import UTC, datetime
from fnmatch import fnmatchcase
from pathlib import Path
from unittest.mock import patch

import ci_gate
import ci_plan
import ci_pr_workflows
import ci_rust


class Selection(unittest.TestCase):
    def test_paths(self):
        cases = [
            (["docs/guide.md"], set()),
            (["distributed_game_babylon/src/stage.ts"], ci_plan.GAME),
            (["distributed_game_world/src/lib.rs"], ci_plan.CORE | ci_plan.GAME | {"celld"}),
            (["distributed_game_render/src/lib.rs"], ci_plan.CORE | ci_plan.GAME | {"celld"}),
            (["distributed_game_three/src/lib.rs"], ci_plan.CORE | ci_plan.GAME | {"celld"}),
            (["distributed_game_denoiser/src/lib.rs"], ci_plan.CORE | ci_plan.GAME | {"denoiser"}),
            (["examples/denoiser/src/lib.rs"], ci_plan.CORE | {"denoiser"}),
            (["domains/sdk/build.mjs"], {"js-client"}),
            (["domains/support/rust/src/time.rs"], ci_plan.CORE),
            (["scripts/check-framework-release.sh"], {"all-features"}),
            (["tests/gateway-worker/Cargo.lock"], {"gateway-worker"}),
            (["tests/core/test.rs"], ci_plan.CORE),
            (["src/telemetry.rs"], ci_plan.CORE | {"observability"}),
            (
                ["examples/game/renderer/src/lib.rs", "tests/gateway-native/Cargo.lock"],
                {"game-demos", "gateway-fixtures"},
            ),
            (["docs/guide.md", "Cargo.lock"], ci_plan.ALL),
            (["README.md"], {"quality", "services"}),
            ([".github/workflows/rebuild-cli.yaml"], set()),
            ([".github/workflows/coverage.yaml"], {"services"}),
            (
                ["tests/gateway-auth/package.json"],
                {"gateway-auth", "gateway-worker", "gateway-application"},
            ),
            (["tests/gateway-postgres/run.py"], {"gateway-freshness"}),
            ([".github/workflows/on-pr-quality.yaml"], set()),
            (["unknown/file"], ci_plan.ALL),
        ]
        for paths, expected in cases:
            with self.subTest(paths=paths):
                self.assertEqual(ci_plan.select(paths), expected)

    def test_label_policy_is_consistent_across_native_triggers(self):
        workflows = Path(__file__).resolve().parents[1] / ".github" / "workflows"
        names = {*ci_plan.NATIVE, "on-pr-quality.yaml", "on-pr-workflows.yaml"}
        self.assertEqual({p.name for p in workflows.glob("on-pr-*.yaml")}, names)
        for name in names:
            with self.subTest(name=name):
                text = (workflows / name).read_text()
                self.assertIn("types: [opened, synchronize, reopened, labeled, unlabeled]", text)
                self.assertIn(
                    "contains(github.event.pull_request.labels.*.name, 'ok-to-test')", text
                )
                self.assertNotIn("pull_request.draft", text)
                self.assertNotIn("pull_request.user.type", text)
                # Both the job condition and cancellation group ignore unrelated labels.
                self.assertEqual(text.count("github.event.label.name == 'ok-to-test'"), 2)
                self.assertIn("github.event.pull_request.number || github.run_id", text)
                if name == "on-pr-quality.yaml":
                    gate = text.split("  gate:\n", 1)[1]
                    self.assertIn("!cancelled()", gate)
                    self.assertIn("needs.plan.result != 'skipped'", gate)
                    self.assertIn("needs.plan.result != 'cancelled'", gate)
                else:
                    self.assertIn("    paths:", text)

    def test_opt_in_workflows_are_current(self):
        workflows = Path(__file__).resolve().parents[1] / ".github" / "workflows"
        labels = set()
        for name, (job, callee, label, _) in ci_pr_workflows.GROUPS.items():
            with self.subTest(name=name):
                labels.add(label)
                filename = f"on-pr-{name}.yaml"
                self.assertEqual(
                    (workflows / filename).read_text(),
                    ci_pr_workflows.render(name),
                    "Run python3 scripts/ci_pr_workflows.py",
                )
                self.assertEqual(ci_plan.NATIVE[filename], (job, callee))
                for file in [filename, f"{callee}.yaml"]:
                    self.assertEqual(
                        ci_plan.groups(ci_plan.select([f".github/workflows/{file}"])), {job}
                    )
        self.assertEqual(labels, {"coverage", "gateway", "game", "celld", "oidc", "e2e"})

    def test_fast_pr_is_bounded_even_for_unknown_changes(self):
        self.assertEqual(
            ci_plan.FAST_PR,
            {"quality", "all-features", "distributed-cli", "observability", "wasm32-domains", "denoiser"},
        )
        with (
            patch("ci_plan.changed_paths", return_value=["unclassified.rs"]),
            patch.dict(os.environ, GITHUB_EVENT_NAME="pull_request"),
        ):
            self.assertEqual(ci_plan.gate_plan()[0], ci_plan.FAST_PR)

    def test_queue_includes_deferred_checks_without_optional_labels(self):
        examples = [
            ("Makefile", {"services"}),
            ("tests/gateway-worker/Cargo.lock", {"gateway-worker"}),
            ("examples/game/renderer/demo.ts", {"game-demos"}),
            ("tests/celld/example.rs", {"celld"}),
            ("scripts/oidc-zitadel-up.sh", {"graphql", "e2e-ui", "celld"}),
            ("tests/e2e-ui/ui/package.json", {"e2e-ui", "gateway-application"}),
        ]
        for path, expected in examples:
            with (
                self.subTest(path=path),
                patch("ci_plan.changed_paths", return_value=[path]),
                patch.dict(
                    os.environ, GITHUB_EVENT_NAME="pull_request", GITHUB_EVENT_PATH="payload"
                ),
                patch("pathlib.Path.read_text", return_value='{"merge_group":{"base_sha":"base"}}'),
            ):
                self.assertEqual(ci_plan.gate_plan(), (set(), expected, {}))
                os.environ["GITHUB_EVENT_NAME"] = "merge_group"
                self.assertEqual(ci_plan.affected_checks(), expected)

    def test_main_skips_only_docs_and_ci_pushes(self):
        path = (
            Path(__file__).resolve().parents[1]
            / ".github/workflows/on-push-main-version-and-tag.yaml"
        )
        block = path.read_text().split("    paths-ignore:\n", 1)[1].split("\n\n", 1)[0]
        patterns = [line.strip().removeprefix("- ").strip("'") for line in block.splitlines()]

        def runs(paths):
            return any(
                not any(fnmatchcase(path, pattern) for pattern in patterns) for path in paths
            )

        docs = ["README.md", "docs/guides/testing.md", "distributed_game/README.md"]
        ci = [
            ".github/workflows/on-pr-quality.yaml",
            "scripts/ci_plan.py",
            "scripts/test_ci_plan.py",
        ]
        self.assertFalse(runs(docs + ci))
        for release_input in [
            "src/lib.rs",
            "Cargo.lock",
            "build.rs",
            "migrations/inventory.json",
            "js/src/sdk.ts",
            ".gitops/deploy/manifest.yaml",
            "distributed_cli/skills/distributed-usage/SKILL.md",
            "scripts/ci-bootstrap-graphql-oidc.sh",
            "new-package/file",
        ]:
            with self.subTest(path=release_input):
                self.assertTrue(runs(docs + ci + [release_input]))

    def test_queue_rechecks_label_even_after_green_pr(self):
        pr = {"base": {"ref": "main"}, "labels": [{"name": "ok-to-test"}]}
        with (
            patch.dict(os.environ, GITHUB_REF="refs/heads/gh-readonly-queue/main/pr-123-head"),
            patch("ci_plan.api", return_value=pr) as api,
        ):
            self.assertEqual(ci_plan.queued_pr(), pr)
            api.assert_called_once_with("pulls/123")
            pr["labels"] = [{"name": "dependencies"}]
            with self.assertRaisesRegex(SystemExit, "ok-to-test"):
                ci_plan.queued_pr()
            os.environ["GITHUB_REF"] = "refs/heads/main"
            with self.assertRaisesRegex(SystemExit, "Cannot identify"):
                ci_plan.queued_pr()

    def test_label_update_verifies_latest_fast_run_on_same_pr_head(self):
        pr = {
            "number": 7,
            "labels": [{"name": "ok-to-test"}],
            "head": {"sha": "head", "repo": {"full_name": "owner/repo"}},
        }
        fast = {
            "display_title": "PR #7 fast checks",
            "head_sha": "head",
            "event": "pull_request",
            "head_repository": pr["head"]["repo"],
            "id": 100,
            "run_number": 2,
            "status": "completed",
            "conclusion": "success",
        }
        runs = [
            dict(fast, id=99, run_number=1),
            fast,
            dict(fast, display_title="PR #7 label update", run_number=3),
        ]
        jobs = [{"name": job, "conclusion": "success"} for job in ("plan", "gate / CI gate")]
        responses = {
            "actions/workflows/on-pr-quality.yaml/runs?event=pull_request&head_sha=head&per_page=100": {
                "workflow_runs": runs
            },
            "actions/runs/100/jobs?per_page=100": {"jobs": jobs},
            "actions/runs/100": dict(fast),
        }
        with (
            patch.dict(os.environ, GITHUB_EVENT_PATH="payload", GITHUB_RUN_NUMBER="4"),
            patch("pathlib.Path.read_text", return_value=json.dumps({"pull_request": pr})),
            patch("ci_plan.api", side_effect=responses.__getitem__),
            patch("ci_plan.time.sleep") as wait,
            patch("builtins.print"),
        ):
            with patch.dict(fast, status="in_progress"):
                ci_plan.verify_label_event()
                wait.assert_called_once()
            for conclusion in ("skipped", "cancelled", "failure"):
                with patch.dict(fast, conclusion=conclusion), self.assertRaises(SystemExit):
                    ci_plan.verify_label_event()
            with patch.dict(jobs[1], conclusion="skipped"), self.assertRaises(SystemExit):
                ci_plan.verify_label_event()
            runs.pop(0)
            for change in [
                {"display_title": "PR #8 fast checks"},
                {"head_sha": "other"},
                {"run_number": 5},
            ]:
                with patch.dict(fast, change), self.assertRaises(SystemExit):
                    ci_plan.verify_label_event()

    def test_non_pr_events_select_every_suite(self):
        for event in ("push", "workflow_dispatch"):
            with patch.dict(os.environ, GITHUB_EVENT_NAME=event):
                self.assertEqual(ci_plan.affected_checks(), ci_plan.ALL | {"lint"})

    def test_pr_and_queue(self):
        paths = ["tests/gateway-worker/Cargo.toml", "js/package.json", "tests/core/api.rs"]
        with (
            patch("ci_plan.changed_paths", return_value=paths) as diff,
            patch.dict(os.environ, GITHUB_EVENT_NAME="pull_request", GITHUB_EVENT_PATH="payload"),
            patch(
                "pathlib.Path.read_text",
                return_value=json.dumps({"merge_group": {"base_sha": "base"}}),
            ),
        ):
            self.assertEqual(ci_plan.gate_plan()[0], ci_plan.CORE - {"services"})
            os.environ["GITHUB_EVENT_NAME"] = "merge_group"
            self.assertEqual(ci_plan.affected_checks(), ci_plan.select(paths))
            diff.assert_called_with("base")

    def test_graph_routes_optional_feature_and_workspace_consumer(self):
        lock = {
            "package": [
                {"name": "trace-helper", "source": "registry", "version": "1"},
                {"name": "otel", "source": "registry", "dependencies": ["trace-helper 1"]},
            ]
        }
        updated = {
            "package": [
                {"name": "trace-helper", "source": "registry", "version": "2"},
                {"name": "otel", "source": "registry", "dependencies": ["trace-helper 2"]},
            ]
        }
        self.assertEqual(ci_rust.affected_dependencies(lock, updated), {"trace-helper", "otel"})
        metadata = {
            "workspace_root": "/repo",
            "packages": [
                {
                    "name": "distributed",
                    "features": {"otel": ["dep:otel"]},
                    "dependencies": [
                        {"name": "otel", "kind": None, "optional": True, "rename": None}
                    ],
                },
                {
                    "name": "distributed_cli",
                    "manifest_path": "/repo/distributed_cli/Cargo.toml",
                    "dependencies": [{"name": "trace-helper", "kind": None}],
                },
            ],
        }
        with (
            patch("subprocess.check_output", side_effect=["", "", "", "", json.dumps(metadata)]),
            patch("ci_rust.affected_dependencies", return_value={"trace-helper", "otel"}),
        ):
            self.assertEqual(
                ci_rust.cargo_impact("base"), ({"distributed_cli/Cargo.toml"}, {"observability"})
            )
        with patch("ci_plan.cargo_impact", return_value=(set(), {"observability"})):
            self.assertEqual(
                ci_plan.select(["Cargo.lock"], "base"), ci_plan.CORE | {"observability"}
            )
        with patch("ci_plan.cargo_impact", side_effect=ValueError()):
            self.assertEqual(ci_plan.select(["Cargo.lock"], "base"), ci_plan.ALL)

    def test_rename_includes_both_paths_and_preserves_newlines(self):
        paths = b"distributed_cli/tests/a\0docs/line\nbreak\0"
        with (
            patch.dict(os.environ, GITHUB_EVENT_NAME="pull_request"),
            patch("subprocess.check_output", return_value=paths) as diff,
        ):
            self.assertEqual(ci_plan.gate_plan()[0], {"distributed-cli"})
            self.assertIn("--no-renames", diff.call_args.args[0])


class Gate(unittest.TestCase):
    def setUp(self):
        self.enterContext(
            patch.dict(
                os.environ,
                GITHUB_SERVER_URL="https://github.com",
                GITHUB_REPOSITORY="owner/project",
            )
        )
        self.outputs = {
            "suites": '["quality"]',
            "checks": '["quality"]',
            "deferred": '["services"]',
            "reused": "{}",
        }
        self.jobs = {
            "plan": {"result": "success", "outputs": self.outputs},
            "quality": {"result": "success"},
            "services": {"result": "skipped"},
            "gateway": {"result": "skipped"},
        }

    def test_pr_lists_only_actual_passes_and_deferred_groups(self):
        rows, failures = ci_gate.verdict(self.jobs, "pull_request")
        self.assertEqual(failures, [])
        self.assertIn("`quality`", rows["Passed"])
        self.assertNotIn("workspace coverage", rows["Passed"])
        self.assertEqual(rows["Deferred to queue"], "workspace coverage and doctests")
        self.assertEqual(rows["Reused"], "None")
        self.assertIn("report separately", ci_gate.report(rows, failures, "pull_request"))

    def test_queue_reports_only_reused_checks_and_links_the_source(self):
        def reuse(pr, sources):
            sources.update({"services": 42, "gateway-worker": 42, "celld": 43})
            return set(sources)

        with (
            patch.dict(os.environ, GITHUB_EVENT_NAME="merge_group"),
            patch(
                "ci_plan.affected_checks",
                return_value={"gateway-worker", "gateway-auth", "services"},
            ),
            patch("ci_plan.queued_pr", return_value={}),
            patch("ci_plan.reusable_suites", side_effect=reuse),
        ):
            checks, deferred, reused = ci_plan.gate_plan()
        self.assertEqual(checks, {"gateway-auth"})
        self.assertEqual(deferred, set())
        self.assertEqual(reused, {"gateway-worker": 42, "services": 42})
        self.outputs.update(
            suites='["gateway"]',
            checks=json.dumps(sorted(checks)),
            deferred="[]",
            reused=json.dumps(reused),
        )
        self.jobs["gateway"]["result"] = "success"
        self.jobs["quality"]["result"] = "skipped"
        rows, failures = ci_gate.verdict(self.jobs, "merge_group")
        self.assertEqual(failures, [])
        self.assertIn("gateway-auth", rows["Passed"])
        self.assertNotIn("gateway-worker", rows["Passed"])
        self.assertIn("gateway-worker", rows["Reused"])
        self.assertIn("https://github.com/owner/project/actions/runs/42", rows["Reused"])
        self.assertNotIn("celld", rows["Reused"])

    def test_bad_results_are_reported_and_block_the_gate(self):
        for state in ("failure", "skipped", "cancelled", "missing"):
            with self.subTest(state=state):
                self.jobs["quality"]["result"] = state
                rows, failures = ci_gate.verdict(self.jobs, "pull_request")
                self.assertNotIn("quality", rows["Passed"])
                self.assertIn(
                    f"`quality` reported `{state}`", ci_gate.report(rows, failures, "pull_request")
                )
        del self.jobs["quality"]
        self.jobs["services"]["result"] = "success"
        rows, failures = ci_gate.verdict(self.jobs, "pull_request")
        self.assertEqual(len(failures), 2)
        self.assertIn("CI gate failed", ci_gate.report(rows, failures, "pull_request"))
        self.jobs["plan"]["result"] = "failure"
        self.assertTrue(ci_gate.verdict(self.jobs, "pull_request")[1])

    def test_deferred_or_contradictory_queue_plan_is_rejected(self):
        self.assertTrue(ci_gate.verdict(self.jobs, "merge_group")[1])
        self.outputs.update(deferred="[]", reused='{"quality":42}')
        self.assertTrue(ci_gate.verdict(self.jobs, "merge_group")[1])

    def test_label_verification_links_to_original_verdict(self):
        self.jobs["plan"]["result"] = "skipped"
        with patch("ci_gate.verify_label_event", return_value=101):
            rows, failures = ci_gate.verdict(self.jobs, "pull_request")
            self.assertEqual(failures, [])
            self.assertIn("actions/runs/101", rows["Reused"])
            with self.assertRaises(SystemExit):
                ci_gate.verdict(self.jobs, "merge_group")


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
            "actions/workflows/on-pr-quality.yaml/runs?event=merge_group&per_page=30": {
                "workflow_runs": []
            },
            "actions/runs?event=pull_request&head_sha=head&per_page=100": {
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

    def test_optional_results_can_satisfy_queue_and_main_only_for_identical_tree(self):
        for name, (job, _, _, _) in ci_pr_workflows.GROUPS.items():
            with self.subTest(name=name):
                self.run["path"] = f".github/workflows/on-pr-{name}.yaml"
                if job == "gateway":
                    names = ["gateway / " + n for n in ci_plan.GATEWAY.values()]
                elif job == "services":
                    names = [
                        "services / Workspace coverage and doctests (all features, real services)"
                    ]
                else:
                    names = [f"{job} / leg {i}" for i in range(ci_plan.SUITES[job])]
                self.jobs[:] = [{"name": n, "conclusion": "success"} for n in names]
                self.responses["actions/runs/42/jobs?per_page=100"]["total_count"] = len(names)
                expected = set(ci_plan.GATEWAY) if job == "gateway" else {job}
                self.assertEqual(self.verify(), expected)
                with patch("ci_plan.api", side_effect=self.responses.__getitem__):
                    sources = {}
                    self.assertEqual(
                        ci_plan.pr_evidence(self.pr, "tree", self.repo, sources), expected
                    )
                    self.assertEqual(sources, dict.fromkeys(expected, 42))
                    sources.clear()
                    self.assertEqual(
                        ci_plan.pr_evidence(self.pr, "other", self.repo, sources), set()
                    )
                    self.assertEqual(sources, {})
                with patch.dict(self.run, conclusion="cancelled"):
                    self.assertEqual(self.verify(), set())

    def test_merged_queue_evidence_requires_matching_tree_branch_and_run(self):
        self.run.update(
            event="merge_group", head_branch="gh-readonly-queue/main/pr-123-head", head_sha="tested"
        )
        self.responses["actions/workflows/on-pr-quality.yaml/runs?event=merge_group&per_page=30"][
            "workflow_runs"
        ] = [self.run]
        self.assertEqual(self.verify(), {"js-client"})
        for change in [
            {"conclusion": "failure"},
            {"head_branch": "gh-readonly-queue/main/pr-456-head"},
        ]:
            with patch.dict(self.run, change):
                self.assertEqual(self.verify(), set())
        self.commit["tree"]["sha"] = "different"
        self.assertEqual(self.verify(), set())

    def test_only_combined_workspace_run_counts(self):
        job = {
            "name": "services / Workspace Tests (all features, real services)",
            "conclusion": "success",
        }
        self.assertEqual(ci_plan.passed_suites([job]), set())
        job["name"] = "services / Workspace coverage and doctests (all features, real services)"
        self.assertEqual(ci_plan.passed_suites([job]), {"services"})
        job["name"] = "gateway / worker"
        passed = ci_plan.passed_suites([job])
        self.assertEqual(passed, {"gateway-worker"})
        self.assertIn("gateway", ci_plan.groups(ci_plan.ALL - passed))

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

    def test_unrelated_label_runs_do_not_hide_results(self):
        runs = self.responses["actions/runs?event=pull_request&head_sha=head&per_page=100"]
        side = dict(self.run, id=43, referenced_workflows=[])
        runs["workflow_runs"].insert(0, side)
        self.responses["actions/runs/43/jobs?per_page=100"] = {
            "total_count": 1,
            "jobs": [{"name": "js-client", "conclusion": "skipped"}],
        }
        self.assertEqual(self.verify(), {"js-client"})
        side["conclusion"] = "failure"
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
