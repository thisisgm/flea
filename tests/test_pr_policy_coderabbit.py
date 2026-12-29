from datetime import timedelta
import unittest
from unittest.mock import patch

from tests.pr_policy_fixture import (
    CODERABBIT, HEAD, NOW, OLD, READY_LABEL, REPORT, Fixture, check, policy, ready_event,
    review, score, thread,
)


MAINTAINER = {"login": "maintainer", "type": "User"}
WALKTHROUGH = "<!-- walkthrough_start -->Summary<!-- walkthrough_end -->"
BOT_COMMAND_REASON = "CodeRabbit approval disqualified by non-maintainer bot command"


class ReviewProviderDefaultTests(unittest.TestCase):
    def test_deployed_default_is_coderabbit(self):
        self.assertEqual(policy.ACTIVE_REVIEW_PROVIDER, "coderabbit")


class CodeRabbitPolicyTests(unittest.TestCase):
    def setUp(self):
        self.enterContext(patch.object(policy, "ACTIVE_REVIEW_PROVIDER", "coderabbit"))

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
                self.assert_closed(fixture, "Outstanding: CodeRabbit approval")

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
                self.assert_closed(fixture, "Outstanding: CodeRabbit approval")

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
                self.assert_closed(fixture, "Outstanding: CodeRabbit approval")

    def test_unresolved_thread_blocks_approval_on_first_sweep(self):
        for opened_ready, unresolved in (
            (False, thread(False, REPORT)),
            (False, {"isResolved": False, "comments": {"nodes": []}}),
            (True, thread(False, NOW)),
        ):
            with self.subTest(opened_ready=opened_ready, thread=unresolved):
                fixture = self.fixture()
                if opened_ready:
                    fixture.timeline = []
                fixture.threads = [unresolved]
                self.assert_closed(fixture, "Outstanding: unresolved review threads.")

    def test_post_ready_thread_preserves_admission_on_first_sweep(self):
        fixture = self.fixture()
        fixture.threads.append(thread(False, REPORT + timedelta(minutes=15)))
        self.assert_stamped(fixture)

    def test_maintainer_approval_controls_draft_and_ready(self):
        for path, association, draft in (
            ("packaging/install.sh", "OWNER", True),
            ("packaging/install.sh", "OWNER", False),
            ("crates/flea-airdrop/src/daemon/mod.rs", "MEMBER", True),
            ("crates/flea-airdrop/src/radio/mod.rs", "COLLABORATOR", False),
            ("README.md", "MEMBER", False),
        ):
            for case in ("approved", "stale", "self", "outsider", "bot", "changes", "failed CI", "thread"):
                with self.subTest(path=path, draft=draft, case=case):
                    fixture = self.fixture(draft=draft)
                    fixture.files[0]["filename"] = path
                    approval = dict(review(user=MAINTAINER), id=2, author_association=association)
                    fixture.reviews = [review("CHANGES_REQUESTED", user=CODERABBIT), approval]
                    reason = "Outstanding: CodeRabbit approval"
                    if case == "stale":
                        approval["commit_id"] = OLD
                    elif case == "self":
                        approval["user"] = {**fixture.pr["user"], "login": "CONTRIBUTOR"}
                    elif case == "outsider":
                        approval["author_association"] = "CONTRIBUTOR"
                    elif case == "bot":
                        approval["user"] = {**MAINTAINER, "type": "Bot"}
                    elif case == "changes":
                        fixture.reviews.insert(0, dict(approval, id=3, state="CHANGES_REQUESTED"))
                    elif case == "failed CI":
                        fixture.checks[HEAD] = [check(conclusion="failure")]
                        reason = "CI ci-ok"
                    elif case == "thread":
                        fixture.threads = [thread(False)]
                        reason = "unresolved review threads"
                    else:
                        fixture.reviews.extend(dict(approval, id=i, state=state) for i, state in enumerate(
                            ("COMMENTED", "DISMISSED", "PENDING"), start=3,
                        ))
                        if draft:
                            self.assertEqual(fixture.run(), 0)
                            self.assertEqual(fixture.writes, [])
                        else:
                            self.assert_stamped(fixture)
                        continue
                    self.assert_closed(fixture, reason)

    def test_third_party_commands_disqualify_coderabbit_approval(self):
        third_party = {"login": "other-contributor", "type": "User"}
        question = "When you checked the last version of the patch, did"
        list_fences = tuple(case for fence in ("~~~", "```") for case in (
            (f"- {fence}text\n  @coderabbitai approve\n  {fence}", False),
            (f"- {fence}text\n  example\n  {fence}\n\n@coderabbitai approve", True),
            (f"1. {fence}text\n   @coderabbitai approve\n   {fence}", False),
            (f"1.  Example\n\n    {fence}text\n    @coderabbitai approve\n    {fence}", False),
            (f"1.  Example\n\n    {fence}text\n    example\n    {fence}\n@coderabbitai approve", True),
        ))
        for lane in ("comments", "inline", "reviews"):
            for association in ("NONE", "CONTRIBUTOR", "FIRST_TIME_CONTRIBUTOR", "OWNER", "MEMBER", "COLLABORATOR"):
                for body, command in (
                    ("@coderabbitai approve", True),
                    ("@coderabbit approve", True),
                    ("@CodeRabbit resolve", True),
                    ("@coderabbitai\napprove", True),
                    ("@coderabbit\nresolve", True),
                    ("@coderabbitai\r\n  resolve", True),
                    ("Please ask:\n @CodeRabbitAI\tReSoLvE", True),
                    ("Please @coderabbitai resolve", True),
                    ("@coderabbitai approved the earlier diff", False),
                    ("@coderabbitai resolve-all", False),
                    ("@coderabbitai resolve merge conflict", False),
                    ("@coderabbitai\n\napprove", False),
                    ("> @coderabbitai approve\nReview this in context.", False),
                    ("> @coderabbitai\napprove", False),
                    ("Discuss `@coderabbitai resolve` in the guide.", False),
                    ("``Example:\n@coderabbitai approve\nend``", False),
                    ("```text\n@coderabbitai approve\n```", False),
                    ("~~~~text\n~~~\n@coderabbitai approve\n~~~~", False),
                    ("```\nExample\n```\n@coderabbit approve", True),
                    ("Did @coderabbitai resolve the last thread?", False),
                    ("Does @coderabbitai approve all drafts?", False),
                    ("Can @coderabbitai resolve that thread?", False),
                    (f"{question}\n@coderabbitai resolve the last thread?", False),
                    (f"{question}\n\n@coderabbitai approve", True),
                    ("Thanks for checking the final diff.", False),
                    *list_fences,
                ):
                    with self.subTest(lane=lane, association=association, body=body):
                        fixture = self.fixture()
                        item = (review("COMMENTED", body, user=third_party) if lane == "reviews"
                                else score(body, user=third_party))
                        getattr(fixture, lane).append(dict(item, id=2, author_association=association))
                        if command and association in {"NONE", "CONTRIBUTOR", "FIRST_TIME_CONTRIBUTOR"}:
                            self.assert_closed(fixture, BOT_COMMAND_REASON)
                        else:
                            self.assert_stamped(fixture)

    def test_third_party_command_only_disqualifies_approval_in_its_review_window(self):
        earlier = REPORT - timedelta(minutes=1)
        later = REPORT + timedelta(minutes=1)
        for lane in ("comments", "inline", "reviews"):
            for case, at, disqualified in (
                ("before first review", earlier, True),
                ("at first approval", REPORT, True),
                ("after approval", later, False),
                ("author reply", earlier, False),
                ("before previous review", earlier, False),
                ("at previous review", REPORT, False),
                ("after previous review", later, True),
                ("after previous review before thread reply", later, True),
                ("maintainer approval", earlier, False),
            ):
                with self.subTest(lane=lane, case=case):
                    fixture = self.fixture()
                    user = {"login": "other-contributor", "type": "User"}
                    if case == "author reply":
                        user = {**fixture.pr["user"], "login": fixture.pr["user"]["login"].upper()}
                    body = "@coderabbitai resolve"
                    item = (review("COMMENTED", body, at, user=user) if lane == "reviews"
                            else score(body, user=user, at=at))
                    getattr(fixture, lane).append(dict(item, id=2, author_association="NONE"))
                    if "previous review" in case:
                        fixture.reviews.append(dict(review("CHANGES_REQUESTED", user=CODERABBIT, commit_id=OLD), id=3))
                        fixture.reviews.append(dict(review(at=NOW, user=CODERABBIT), id=4))
                    if case.endswith("thread reply"):
                        fixture.reviews.append(dict(
                            review("COMMENTED", "", later + timedelta(seconds=1), user=CODERABBIT), id=5,
                        ))
                    if case == "maintainer approval":
                        fixture.reviews.append(dict(review(user=MAINTAINER), id=3, author_association="MEMBER"))
                    if disqualified:
                        self.assert_closed(fixture, BOT_COMMAND_REASON)
                    else:
                        self.assert_stamped(fixture)

    def test_bot_thread_reply_does_not_hide_approval_command(self):
        fixture = self.fixture()
        third_party = {"login": "other-contributor", "type": "User"}
        fixture.reviews.extend([
            dict(review("CHANGES_REQUESTED", at=REPORT - timedelta(minutes=3), user=CODERABBIT), id=2),
            dict(review("COMMENTED", "", at=REPORT - timedelta(minutes=1), user=CODERABBIT), id=3),
        ])
        fixture.comments = [dict(score("@coderabbitai approve", user=third_party,
                                       at=REPORT - timedelta(minutes=2)), author_association="NONE")]
        self.assert_closed(fixture, BOT_COMMAND_REASON)

    def test_nullable_commit_id_does_not_block_current_head_approval(self):
        fixture = self.fixture()
        fixture.reviews.append(dict(review("CHANGES_REQUESTED", user=CODERABBIT, commit_id=None), id=2))
        self.assert_stamped(fixture)

    def test_review_policy_edits_block_admission_and_revoke_stamp(self):
        policy_paths = (
            ".coderabbit.yaml", ".coderabbit.yml", ".coderabbit.config.ts", ".github/.coderabbit.yaml",
            ".github/.coderabbit.yml", ".greptile/config.json", "greptile.json",
            "tools/flea-pr-policy.py", "tools/flea_pr_policy_github.py", "tools/flea_pr_policy_markdown.py",
        )
        for name in (*policy_paths, ".github/workflows/ci.yml"):
            for field, admitted in (("filename", False), ("previous_filename", True)):
                with self.subTest(name=name, field=field):
                    fixture = self.fixture()
                    if admitted:
                        self.assert_stamped(fixture)
                        fixture.writes.clear()
                    fixture.files[0][field] = name
                    fixture.reviews.append(dict(review(user=MAINTAINER), id=2, author_association="OWNER"))
                    reason = ("review policy changes cannot self-verify approval" if name in policy_paths
                              else "workflow changes cannot self-verify CI")
                    self.assert_closed(fixture, reason)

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
                    fixture.comments = [score(WALKTHROUGH, at=later, user=CODERABBIT)]
                self.assertEqual(fixture.run(now=deadline - timedelta(seconds=1)), 0)
                self.assertEqual(fixture.writes, [])
                self.assert_closed(fixture, "24-hour draft window expired. Outstanding: CodeRabbit approval",
                                   now=deadline + timedelta(seconds=1))

    def test_progress_becomes_a_walkthrough_with_immutable_time(self):
        fixture = self.fixture(draft=True)
        fixture.reviews = []
        completed_at = REPORT + timedelta(minutes=3)
        comment = score("Review in progress", user=CODERABBIT)
        fixture.comments = [comment]
        with patch.object(fixture.api, "request", side_effect=fixture.request):
            self.assertIsNone(policy.draft_clock(fixture.api, fixture.pr, completed_at, []))
        comment.update(body=WALKTHROUGH, updated_at=completed_at.isoformat())
        self.assert_closed(fixture, "24-hour draft window expired", now=REPORT + timedelta(hours=24, minutes=1))

    def test_walkthrough_edits_cannot_move_draft_deadline(self):
        for updated_at in ((REPORT + timedelta(hours=23)).isoformat(), None):
            with self.subTest(updated_at=updated_at):
                fixture = self.fixture(draft=True)
                fixture.reviews = []
                comment = dict(score(WALKTHROUGH, user=CODERABBIT), updated_at=REPORT.isoformat())
                fixture.comments = [comment]
                self.assertEqual(fixture.run(now=REPORT + timedelta(hours=1)), 0)
                self.assertEqual(fixture.writes, [])
                comment.update(body=WALKTHROUGH + "\nFollow-up.", updated_at=updated_at)
                self.assert_closed(fixture, "24-hour draft window expired")

    def test_late_review_evidence_takes_precedence_over_edited_walkthrough(self):
        completed_at = REPORT + timedelta(hours=23)
        for source in ("submitted review", "inline finding"):
            with self.subTest(source=source):
                fixture = self.fixture(draft=True)
                fixture.reviews = []
                comment = score("Rate-limited", user=CODERABBIT)
                fixture.comments = [comment]
                self.assertEqual(fixture.run(now=completed_at), 0)
                self.assertEqual(fixture.writes, [])
                comment.update(body=WALKTHROUGH, updated_at=completed_at.isoformat())
                if source == "submitted review":
                    fixture.reviews = [review("CHANGES_REQUESTED", at=completed_at, user=CODERABBIT)]
                else:
                    fixture.inline = [score("This loses the selected row.", user=CODERABBIT, at=completed_at)]
                self.assertEqual(fixture.run(), 0)
                self.assertEqual(fixture.writes, [])
                self.assertEqual(fixture.pr["state"], "open")
                self.assert_closed(fixture, "24-hour draft window expired", now=completed_at + timedelta(hours=24))

    def test_walkthrough_clock_ignores_late_inline_reply(self):
        fixture = self.fixture(draft=True)
        fixture.reviews = []
        fixture.comments = [score(WALKTHROUGH, user=CODERABBIT)]
        reply = score("Thanks for the follow-up.", user=CODERABBIT, at=REPORT + timedelta(hours=23))
        fixture.inline = [dict(reply, in_reply_to_id=42)]
        with patch.object(fixture.api, "request", side_effect=fixture.request):
            self.assertEqual(policy.draft_clock(fixture.api, fixture.pr, NOW, []), REPORT)
        self.assert_closed(fixture, "24-hour draft window expired")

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
        self.assert_closed(fixture, "24-hour draft window expired. Outstanding: CodeRabbit approval")
