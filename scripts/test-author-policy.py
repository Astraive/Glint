"""Exercise Glint's author policy through Git hooks and the CI command."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest

ROOT = Path(__file__).resolve().parents[1]
SUBJECT = "test(repo): exercise Git author policy [PRJ-001]"
APPROVED_AUTHOR = "Neeraj Sathish Kumar <neerajcodz@gmail.com>"
UNAPPROVED = "unapproved commit author"


class AuthorPolicy(unittest.TestCase):
    def setUp(self):
        temp = self.enterContext(TemporaryDirectory())
        self.repo = Path(temp)
        self.env = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
        self.env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=str(self.repo / "no-global-config"))
        self.command("git", "init", "-q")
        self.command("git", "config", "user.name", "Neeraj Sathish Kumar")
        self.command("git", "config", "user.email", "neerajcodz@gmail.com")
        shutil.copytree(ROOT / ".githooks", self.repo / ".githooks")
        (self.repo / "scripts").mkdir()
        shutil.copyfile(ROOT / "scripts/check-conventions.py", self.repo / "scripts/check-conventions.py")

    def command(self, *args, fails=False):
        result = subprocess.run(args, cwd=self.repo, env=self.env, capture_output=True, text=True)
        output = result.stdout + result.stderr
        self.assertEqual(result.returncode != 0, fails, output)
        return output

    def install_hooks(self):
        self.command("git", "config", "core.hooksPath", ".githooks")

    def test_prepared_commit_checks_author_even_with_no_verify(self):
        self.install_hooks()
        for author in ("Claude <noreply@anthropic.com>", "Grok <grok@example.org>",
                       "Unknown Tool <tool@example.org>", "Grok <neerajcodz@gmail.com>"):
            with self.subTest(author=author):
                output = self.command("git", "commit", "--allow-empty", "--no-verify",
                                      "--author", author, "-m", SUBJECT, fails=True)
                self.assertIn(UNAPPROVED, output)
        trailer = "Co-authored-by: Grok <grok@example.org>"
        self.command("git", "commit", "--allow-empty", "--no-verify", "--author", APPROVED_AUTHOR,
                     "-m", SUBJECT, "-m", trailer)
        self.assertIn(trailer, self.command("git", "log", "-1", "--format=%B"))

    def test_history_and_push_check_catch_imported_authors(self):
        check = (sys.executable, "scripts/check-conventions.py", "--check-authors", "HEAD")
        dependabot = "dependabot[bot] <49699333+dependabot[bot]@users.noreply.github.com>"
        self.command("git", "commit", "--allow-empty", "--author", dependabot, "-m", SUBJECT)
        self.command(*check)
        self.command("git", "init", "--bare", "remote.git")
        self.install_hooks()
        self.command("git", "push", "./remote.git", "HEAD:refs/heads/main")

        self.command("git", "-c", "core.hooksPath=/dev/null", "commit", "--allow-empty",
                     "--author", "Unknown Tool <tool@example.org>", "-m", SUBJECT)
        self.assertIn(UNAPPROVED, self.command(*check, fails=True))
        self.assertIn(UNAPPROVED, self.command("git", "push", "./remote.git", "HEAD:refs/heads/main",
                                             fails=True))


if __name__ == "__main__":
    unittest.main()
