from contextlib import redirect_stderr
from datetime import timedelta
from io import StringIO

from tests.pr_policy_fixture import CODERABBIT, OLD, REPORT, CodeRabbitPolicyCase, review, score


class CodeRabbitEditedCommandTests(CodeRabbitPolicyCase):
    def edited_command(self, lane, posted, updated):
        fixture = self.fixture()
        previous = REPORT - timedelta(minutes=1)
        fixture.reviews.insert(0, dict(
            review("CHANGES_REQUESTED", at=previous, commit_id=OLD, user=CODERABBIT), id=2,
        ))
        user = {"login": "other-contributor", "type": "User"}
        body = "@coderabbitai approve"
        item = (review("COMMENTED", body, posted, user=user) if lane == "reviews"
                else score(body, user=user, at=posted))
        getattr(fixture, lane).append(dict(item, id=3, author_association="NONE", updated_at=updated))
        return fixture

    def test_either_command_timestamp_can_fall_in_approval_window(self):
        before = REPORT - timedelta(minutes=2)
        previous = REPORT - timedelta(minutes=1)
        within = REPORT - timedelta(seconds=30)
        after = REPORT + timedelta(seconds=1)
        for lane in ("comments", "inline", "reviews"):
            for posted, updated, disqualified in (
                (before, within, True), (before, REPORT, True), (within, after, True),
                (before, previous, False), (before, after, False),
                (before, None, False), (within, None, True),
            ):
                with self.subTest(lane=lane, posted=posted, updated=updated):
                    fixture = self.edited_command(lane, posted, updated.isoformat() if updated else None)
                    if disqualified:
                        self.assert_closed(fixture, "CodeRabbit approval disqualified by non-maintainer bot command")
                    else:
                        self.assert_stamped(fixture)

    def test_malformed_command_edit_timestamp_fails_closed(self):
        for lane in ("comments", "inline", "reviews"):
            for malformed in ("invalid date", 0, "2026-12-11T19:00:00"):
                with self.subTest(lane=lane, updated_at=malformed):
                    fixture = self.edited_command(lane, REPORT, malformed)
                    with redirect_stderr(StringIO()) as error:
                        self.assertEqual(fixture.run(), 1)
                    self.assertIn("Could not enforce policy", error.getvalue())
                    self.assertEqual(fixture.writes, [])
