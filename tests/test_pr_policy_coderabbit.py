from datetime import timedelta
import unittest

from tests.pr_policy_fixture import (
    CODERABBIT, HEAD, NOW, OLD, READY_LABEL, REPORT, Fixture, check, ready_event,
    review, score, thread,
)


class CodeRabbitPolicyTests(unittest.TestCase):
    def fixture(self, draft=False):
        fixture = Fixture(draft=draft)
        fixture.reviews = [review(user=CODERABBIT)]
        if not draft:
            fixture.timeline = [ready_event()]
        return fixture

    def assert_stamped(self, fixture):
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(fixture.pr["labels"], [{"name": READY_LABEL}])
        self.assertEqual(fixture.pr["state"], "open")

    def assert_closed(self, fixture, reason, now=NOW):
        self.assertEqual(fixture.run(now=now), 0)
        self.assertEqual(fixture.pr["state"], "closed")
        notice = next(data["body"] for method, path, data in fixture.writes
                      if method == "POST" and path.endswith("/comments"))
        self.assertIn(reason, notice)
        self.assertFalse(fixture.pr["labels"])

    def test_current_head_approval_passes(self):
        self.assert_stamped(self.fixture())

    def test_later_activity_preserves_ready_admission(self):
        fixture = self.fixture()
        self.assert_stamped(fixture)
        fixture.writes.clear()
        fixture.pr["head"]["sha"] = OLD
        fixture.reviews = [review("CHANGES_REQUESTED", user=CODERABBIT, commit_id=OLD)]
        fixture.threads = [thread(False, NOW)]
        self.assert_stamped(fixture)
        self.assertEqual(fixture.writes, [])

    def test_only_latest_decisive_review_on_exact_head_controls(self):
        for state in ("COMMENTED", "DISMISSED", "PENDING", "CHANGES_REQUESTED"):
            with self.subTest(ignored_state=state):
                fixture = self.fixture()
                other_head = HEAD[:-1] + "b" if state == "CHANGES_REQUESTED" else HEAD
                fixture.reviews.insert(0, dict(
                    review(state, at=NOW, commit_id=other_head, user=CODERABBIT), id=2,
                ))
                if state == "PENDING":
                    fixture.reviews[0]["submitted_at"] = None
                self.assert_stamped(fixture)

    def test_stale_dismissed_or_superseded_approval_fails(self):
        approved = review(user=CODERABBIT)
        old_head = HEAD[:-1] + "b"
        cases = (
            [review(commit_id=old_head, user=CODERABBIT)],
            [review("DISMISSED", user=CODERABBIT)],
            [dict(review("CHANGES_REQUESTED", at=NOW, user=CODERABBIT), id=2), approved],
            [dict(review("CHANGES_REQUESTED", user=CODERABBIT), id=2), approved],
            [review("COMMENTED", "Approved", user=CODERABBIT)],
        )
        for reviews in cases:
            with self.subTest(reviews=reviews):
                fixture = self.fixture()
                fixture.reviews = reviews
                self.assert_closed(fixture, "Outstanding: CodeRabbit approval.")

    def test_reapproval_after_requested_changes_passes(self):
        fixture = self.fixture()
        fixture.reviews.append(dict(review("CHANGES_REQUESTED", user=CODERABBIT), id=2))
        fixture.reviews.insert(0, dict(review(at=NOW, user=CODERABBIT), id=3))
        self.assert_stamped(fixture)

    def test_unselected_provider_cannot_veto_approval(self):
        fixture = self.fixture()
        fixture.reviews.append(dict(review("CHANGES_REQUESTED", at=NOW), id=2))
        self.assert_stamped(fixture)

    def test_progress_checks_and_comment_text_cannot_pass(self):
        for conclusion in ("success", "skipped", "neutral"):
            with self.subTest(conclusion=conclusion):
                fixture = self.fixture()
                fixture.checks[HEAD].append(check("CodeRabbit", "coderabbitai", conclusion=conclusion))
                fixture.reviews = []
                fixture.comments = [score(f"APPROVED {HEAD}", user=CODERABBIT)]
                fixture.inline = fixture.comments.copy()
                self.assert_closed(fixture, "Outstanding: CodeRabbit approval.")

    def test_lookalike_and_unselected_reviews_cannot_pass(self):
        for reviews in (
            [review(user={**CODERABBIT, "type": "User"})],
            [review(user={**CODERABBIT, "login": "coderabbitai"})],
            [review()],
            [review(), dict(review("CHANGES_REQUESTED", user=CODERABBIT), id=2)],
        ):
            with self.subTest(reviews=reviews):
                fixture = self.fixture()
                fixture.reviews = reviews
                self.assert_closed(fixture, "Outstanding: CodeRabbit approval.")

    def test_unresolved_thread_blocks_approval_on_first_sweep(self):
        for at in (REPORT, NOW):
            with self.subTest(at=at):
                fixture = self.fixture()
                fixture.threads = [thread(False, at)]
                self.assert_closed(fixture, "Outstanding: unresolved review threads.")

    def test_review_policy_edits_block_admission_and_revoke_stamp(self):
        names = (".coderabbit.yaml", ".greptile/config.json",
                 "tools/flea-pr-policy.py", "tools/flea_pr_policy_github.py")
        for name in names:
            for field, admitted in (("filename", False), ("previous_filename", True)):
                with self.subTest(name=name, field=field):
                    fixture = self.fixture()
                    if admitted:
                        self.assert_stamped(fixture)
                        fixture.writes.clear()
                    fixture.files[0][field] = name
                    self.assert_closed(fixture, "review policy changes cannot self-verify approval")

    def test_draft_window_starts_at_later_real_report(self):
        later = REPORT + timedelta(minutes=30)
        deadline = later + timedelta(hours=24)
        for source in ("submitted review", "inline finding", "walkthrough"):
            with self.subTest(source=source):
                fixture = self.fixture(draft=True)
                fixture.reviews = []
                if source == "submitted review":
                    fixture.reviews = [review("COMMENTED", at=later, user=CODERABBIT)]
                elif source == "inline finding":
                    fixture.inline = [score("This loses the selected row.", at=later, user=CODERABBIT)]
                else:
                    body = "<!-- walkthrough_start -->\nA review summary.\n<!-- walkthrough_end -->"
                    fixture.comments = [dict(score(body, user=CODERABBIT), updated_at=later.isoformat())]
                self.assertEqual(fixture.run(now=deadline - timedelta(seconds=1)), 0)
                self.assertEqual(fixture.writes, [])
                self.assert_closed(fixture, "24-hour draft window expired. Outstanding: CodeRabbit approval.",
                                   now=deadline + timedelta(seconds=1))

    def test_draft_clock_ignores_progress_and_other_provider(self):
        fixture = self.fixture(draft=True)
        fixture.reviews = [review(), dict(review("PENDING", user=CODERABBIT), submitted_at=None)]
        fixture.comments = [
            score("Review in progress", user=CODERABBIT),
            score("Rate-limited", user=CODERABBIT),
            score("<!-- walkthrough_start --> <!-- walkthrough_end -->", user=CODERABBIT),
        ]
        fixture.inline = [score("", user=CODERABBIT)]
        fixture.checks[HEAD] = [check("CodeRabbit", "coderabbitai"), check("Greptile Review", "greptile-apps")]
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(fixture.writes, [])
        fixture.reviews.append(review("COMMENTED", user=CODERABBIT))
        workflows = fixture.workflows
        fixture.workflows = []
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(fixture.writes, [])
        fixture.checks[HEAD].append(check())
        fixture.workflows = workflows
        self.assert_closed(fixture, "24-hour draft window expired. Outstanding: CodeRabbit approval.")
