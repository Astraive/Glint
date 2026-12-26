#!/usr/bin/env python3
"""Check commit subjects, primary author identities and pull-request titles."""
from __future__ import annotations

import argparse
from pathlib import Path
import re
import subprocess
import sys

TYPE = r"(?:feat|fix|docs|style|refactor|perf|test|build|ci|chore|revert)"
TITLE = re.compile(rf"^{TYPE}\([a-z0-9][a-z0-9-]*\): [^\s].* \[[A-Z][A-Z0-9]*(?:-[A-Z0-9]+)+\]$")


DEPENDENCY_BOT = "dependabot[bot]"
DEPENDENCY_TICKET = "REL-009"
APPROVED_AUTHORS = {
    ("Neeraj Sathish Kumar", "neerajcodz@gmail.com"),
    ("Neeraj Sathish Kumar", "84490110+neerajcodz@users.noreply.github.com"),
    ("NeerajCodz", "neerajcodz@gmail.com"),
    ("NeerajCodz", "84490110+neerajcodz@users.noreply.github.com"),
    # Glint's existing automated dependency updates use this identity.
    (DEPENDENCY_BOT, "49699333+dependabot[bot]@users.noreply.github.com"),
}


def check_author(parser, name: str, email: str, commit: str = "") -> None:
    email = email.strip().lower()
    if (name, email) not in APPROVED_AUTHORS:
        location = f" in {commit}" if commit else ""
        parser.exit(1, f"ERROR: unapproved commit author{location}: {name} <{email}>. "
                    "Use an approved human author and credit AI tools with Co-authored-by trailers.\n")


def validate(message: str, author: str = "") -> list[str]:
    lines = message.splitlines()
    if not lines or not lines[0].strip():
        return ["message is empty; add a Conventional Commit subject"]
    if not TITLE.fullmatch(lines[0]):
        return ["subject must match `type(scope): subject [TICKET-ID]` (type: feat, fix, docs, style, refactor, perf, test, build, ci, chore, revert; scope required; ticket like [PRJ-001])"]
    if author == DEPENDENCY_BOT and not lines[0].endswith(f" [{DEPENDENCY_TICKET}]"):
        return [f"a Dependabot pull request must end with [{DEPENDENCY_TICKET}], the dependency freshness owner"]
    return []


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--message-file", type=Path, help="commit message file; only the first line is the subject")
    source.add_argument("--title", help="pull-request title")
    source.add_argument("--check-author", action="store_true", help="check the author of the pending commit")
    source.add_argument("--check-authors", metavar="REVISION", help="check authors reachable from a revision")
    parser.add_argument("--author", default="", help=f"pull-request author; {DEPENDENCY_BOT} titles must carry [{DEPENDENCY_TICKET}]")
    args = parser.parse_args()
    if args.check_author:
        identity = subprocess.check_output(["git", "var", "GIT_AUTHOR_IDENT"], text=True, errors="replace")
        name, email_and_date = identity.rsplit(" <", 1)
        email, _, _ = email_and_date.partition(">")
        check_author(parser, name, email)
        return 0
    if args.check_authors is not None:
        fields = subprocess.check_output(
            ["git", "log", "-z", "--format=%H%x00%an%x00%ae", "--end-of-options", args.check_authors, "--"],
            text=True, errors="replace",
        ).removesuffix("\0").split("\0")
        for commit, name, email in zip(fields[::3], fields[1::3], fields[2::3], strict=True):
            check_author(parser, name, email, commit)
        return 0
    if args.title is not None:
        message = args.title
    else:
        try:
            message = args.message_file.read_text(encoding="utf-8")
        except (OSError, UnicodeError) as exc:
            print(f"ERROR cannot read commit message file {args.message_file}: {exc}", file=sys.stderr)
            return 2
    errors = validate(message, args.author)
    if errors:
        for error in errors:
            print(f"ERROR {error}", file=sys.stderr)
        print("Expected: type(scope): concise subject [TICKET-ID]", file=sys.stderr)
        return 1
    print("PASS: commit/PR convention is valid.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
