"""Fixtures for scripts/check-dependency-policy.py and the Dependabot title rule."""
import importlib.util
from pathlib import Path
import unittest

SCRIPTS = Path(__file__).resolve().parents[1]


def load(name):
    spec = importlib.util.spec_from_file_location(name.replace("-", "_"), SCRIPTS / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


policy = load("check-dependency-policy")
conventions = load("check-conventions")
SHA = "3d3c42e5aac5ba805825da76410c181273ba90b1"


class DependencyPolicy(unittest.TestCase):
    def test_pinned_and_local_actions_pass(self):
        self.assertEqual(policy.check_actions("w", f"""
      - uses: actions/checkout@{SHA} # v7.0.1
      - name: Cache
        uses: actions/cache/restore@{SHA} # v5
      - uses: ./.github/actions/local
"""), [])

    def test_unpinned_actions_fail(self):
        for uses, message in [("actions/checkout@v7", "full commit SHA"),
                              ("actions/checkout@main # v7.0.1", "full commit SHA"),
                              (f"actions/checkout@{SHA[:12]} # v7.0.1", "full commit SHA"),
                              ("docker://alpine:3", "full commit SHA"),
                              (f"actions/checkout@{SHA}", "version")]:
            out = policy.check_actions("w", f"steps:\n  - name: x\n    uses: {uses}\n")
            self.assertEqual(len(out), 1, uses)
            self.assertIn(message, out[0])

    def test_other_yaml_forms_of_uses_fail(self):
        for line in ["- {uses: actions/checkout@v4}", "- {name: x, uses: actions/checkout@v4}",
                     '- "uses": actions/checkout@v4', "- uses : actions/checkout@v4", "- uses:"]:
            self.assertEqual(len(policy.check_actions("w", f"steps:\n  {line}\n")), 1, line)
        self.assertEqual(policy.check_actions("w", "# uses: x\n- run: echo uses:x # uses: y\n"), [])

    def test_every_ecosystem_must_be_watched(self):
        config = (SCRIPTS.parent / ".github" / "dependabot.yml").read_text(encoding="utf-8")
        self.assertEqual(policy.check_dependabot(config), [])
        out = policy.check_dependabot(config.replace("package-ecosystem: npm", "package-ecosystem: bun"))
        self.assertEqual(out, ["dependabot.yml: npm in / is not watched"])

    def test_ui_sdk_versions(self):
        def app(react, core):
            return {"a": {"dependencies": {"@ui-sdk/react": react, "@ui-sdk/core": core, "react": "^19"}}}
        self.assertEqual(policy.check_ui_sdk(app("0.1.0-beta.13", "0.1.0-beta.13")), [])
        self.assertEqual(len(policy.check_ui_sdk(app("0.1.0-beta.13", "0.1.0-beta.18"))), 1)
        self.assertIn("exact version", policy.check_ui_sdk(app("^0.1.0-beta.13", "^0.1.0-beta.13"))[0])

    def test_dependabot_titles_carry_the_dependency_ticket(self):
        bot = "dependabot[bot]"
        self.assertEqual(conventions.validate("build(deps): bump x from 1 to 2 [REL-009]", bot), [])
        for title in ["build(deps): bump x from 1 to 2", "build(deps): bump x from 1 to 2 [REL-010]"]:
            self.assertEqual(len(conventions.validate(title, bot)), 1, title)
        self.assertEqual(conventions.validate("ci(repo): add a gate [REL-010]", "someone"), [])


if __name__ == "__main__":
    unittest.main()
