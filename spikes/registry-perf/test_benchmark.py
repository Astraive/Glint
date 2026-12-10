import hashlib
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

import benchmark as b


class FixtureTests(unittest.TestCase):
    def test_versioned_artifact_and_index_agree(self):
        one = b.fixture(7, 1)
        two = b.fixture(7, 2)
        self.assertGreater(len(one["preview.png"]), 100_000)
        self.assertNotEqual(one["preview.png"], b.fixture(8, 1)["preview.png"])
        self.assertEqual(one["preview.png"], two["preview.png"])
        package = b.package(one)
        self.assertEqual(package, b.package(b.fixture(7, 1)))
        self.assertNotEqual(package, b.package(two))
        self.assertEqual(b.entry(7, 1, package)["integrity"], "sha256:" + hashlib.sha256(package).hexdigest())

    @unittest.skipUnless(os.environ.get("GLINT_FIXTURE_VERIFIER"), "run through cargo test for the reader")
    def test_valid_archive_with_wrong_advertised_digest_is_rejected(self):
        data = b.package(b.fixture(0, 1))
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            staging = root / "staging"
            staging.mkdir(mode=0o700)
            artifact = root / "theme.glint"
            artifact.write_bytes(data)
            base = [os.environ["GLINT_FIXTURE_VERIFIER"], "--verify-fixture", artifact, staging]
            for digest, success in ((hashlib.sha256(data).hexdigest(), True), ("0" * 64, False)):
                run = subprocess.run([*base, digest, b.ident(0), "1.0.0"], capture_output=True)
                self.assertEqual(run.returncode == 0, success, run.stderr)
            self.assertEqual(list(staging.iterdir()), [])

    def test_missing_and_wrong_release_are_rejected(self):
        row = b.entry(0, 1, b.package(b.fixture(0, 1)))
        for rows in ([], [dict(row, version="2.0.0")], [row, row]):
            with self.subTest(rows=rows), self.assertRaises(ValueError):
                b.lookup(b.catalog(rows), 1, 0, 1)


if __name__ == "__main__":
    unittest.main()
