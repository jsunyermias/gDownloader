"""Exercise release handling with a fake GitHub API and local assets."""

from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import release


class ReleaseTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)
        self.notes = self.folder / "notes.md"
        self.notes.write_text("Fixed a bug")
        for name in release.FILES:
            (self.folder / name).write_bytes(name.encode())
        self.tag = "v0.12.1"
        self.empty = dict(tag_name=self.tag, id=1, name="", body=None, assets=[],
                          draft=False, prerelease=False)
        self.files = [dict(name=f, size=len(f), state="uploaded", digest=release.digest(self.folder / f))
                      for f in release.FILES]
        self.full = dict(self.empty, name="gJDownloader", body="Notes", assets=self.files)

    def stage(self):
        release.stage(self.tag, self.folder, self.notes)

    def test_early_publication_reuses_the_empty_release(self):
        with patch("release.find", return_value=self.empty), patch("release.get", return_value=self.full), \
                patch("release.gh") as gh:
            self.stage()
        upload, update = gh.call_args_list
        self.assertEqual(upload.args, ("release", "upload", self.tag, *(str(self.folder / f) for f in release.FILES)))
        self.assertIn(f"{release.RELEASES}/1", update.args)
        self.assertIn(f"body=@{self.notes}", update.args)
        self.assertNotIn("draft=true", update.args)

    def test_new_tag_stays_in_draft(self):
        with patch("release.find", side_effect=[None, dict(self.empty, draft=True)]), \
                patch("release.get", return_value=dict(self.full, draft=True)), patch("release.gh") as gh:
            self.stage()
        self.assertEqual(gh.call_args_list[0].args[:5], ("release", "create", self.tag, "--draft", "--verify-tag"))

    def test_retry_resumes_missing_files_only(self):
        partial = dict(self.full, assets=self.files[:-1])
        with patch("release.find", return_value=partial), patch("release.get", return_value=self.full), \
                patch("release.gh") as gh:
            self.stage()
        gh.assert_called_once_with("release", "upload", self.tag, str(self.folder / release.FILES[-1]))

    def test_complete_release_is_left_alone(self):
        with patch("release.find", return_value=self.full), patch("release.gh") as gh:
            self.stage()
        gh.assert_not_called()

    def test_ambiguous_or_conflicting_uploads_stop(self):
        with patch("release.gh", return_value="v0.12.1\t1\nv0.12.1\t2\n"), self.assertRaises(SystemExit):
            self.stage()
        partial = dict(self.empty, assets=[dict(self.files[0], digest="different")])
        with patch("release.find", return_value=partial), self.assertRaises(SystemExit):
            self.stage()

    def test_publish_waits_for_the_same_release(self):
        with patch("release.get", side_effect=[self.empty, self.full, self.full]), patch("release.time.sleep") as wait:
            self.assertEqual(release.ready(1, attempts=2), self.full)
        wait.assert_called_once()

    def test_incomplete_or_stale_releases_cannot_deploy(self):
        for item in (self.empty, dict(self.full, draft=True), dict(self.full, prerelease=True),
                     dict(self.full, assets=self.files[1:]), dict(self.full, body=" ")):
            with patch("release.get", return_value=item), self.assertRaises(SystemExit):
                release.ready(1, attempts=1)
        with patch("release.get", side_effect=[self.full, dict(self.full, id=2)]), self.assertRaises(SystemExit):
            release.ready(1, attempts=1)
