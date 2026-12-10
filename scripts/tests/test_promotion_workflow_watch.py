"""Regression tests for the promotion check watch.

`gh pr checks --watch` sees every check on the pull request, including the
promotion job's own "Create immutable promotion candidate" check. That check
cannot complete while the job is running, so watching all checks deadlocks
until the watch budget expires. The watch must use `--required`, and the
registration wait must look for required checks rather than any check.
"""
from __future__ import annotations

from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[2]
WORKFLOW = ROOT / ".github" / "workflows" / "auto-promotion.yml"
POLICY_TESTS = ROOT / ".github" / "workflows" / "promotion-policy-tests.yml"


class PromotionWorkflowWatchTests(unittest.TestCase):
    def setUp(self):
        self.text = WORKFLOW.read_text(encoding="utf-8")

    def test_watch_only_required_checks(self):
        watches = [
            line.strip()
            for line in self.text.splitlines()
            if "gh pr checks" in line and "--watch" in line
        ]
        self.assertTrue(watches, "promotion workflow must watch checks")
        for line in watches:
            with self.subTest(line=line):
                self.assertIn("--required", line)

    def test_registration_wait_counts_required_checks(self):
        self.assertRegex(
            self.text,
            r"gh pr checks[^\n]*--required[^\n]*--json name",
            "registration wait must count required checks, not all checks",
        )

    def test_registration_wait_does_not_count_the_whole_rollup(self):
        self.assertNotRegex(
            self.text,
            r"statusCheckRollup",
            "counting statusCheckRollup includes the job's own check",
        )

    def test_registration_wait_fails_when_no_required_checks_register(self):
        self.assertIn(
            "No required checks registered on promotion PR",
            self.text,
            "a zero-count registration wait must fail explicitly instead of falling into --watch",
        )
        self.assertRegex(
            self.text,
            r'\[ "\$\{REQUIRED_COUNT:-0\}" -eq 0 \]',
            "the guard must test the required-check count",
        )

    def test_required_regression_check_runs_on_every_pr(self):
        text = POLICY_TESTS.read_text(encoding="utf-8")
        self.assertNotIn(
            "paths:",
            text,
            "a path filter would leave the required regression check missing",
        )
        self.assertIn("pull_request:", text)


if __name__ == "__main__":
    unittest.main()
