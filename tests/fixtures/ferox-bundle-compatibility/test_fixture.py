"""Tests of the read-only witness, not application/package admission."""
import hashlib
import json
import unittest

from check_fixture import FIXTURE, SCHEMA, receipt, records, schema_matches


def snapshot():
    return {p.name: p.read_bytes() for p in FIXTURE.glob("*.json")}


class TupleWitness(unittest.TestCase):
    def setUp(self):
        self.before = snapshot()
        self.tuple = json.loads(self.before["tuple-v1.json"])
        self.baseline = self.tuple["pins"]["baseline"]

    def tearDown(self):
        self.assertEqual(snapshot(), self.before)

    def expected_baseline(self, result):
        self.assertEqual(result["baselineBefore"], self.baseline)
        self.assertEqual(result["baselineAfter"], self.baseline)
        for field in ("realCompatibility", "realAdmission", "nativeSupport", "rustNegotiation",
                      "packageFormatValidation", "activation"):
            self.assertEqual(result[field], "not-run")
        self.assertEqual(result["contractRevisions"], self.tuple["contractRevisions"])
        self.assertEqual(result["target"], self.tuple["target"])
        self.assertEqual(result["manifestSchemaSha256"], self.tuple["manifestSchemaSha256"])
        self.assertEqual(result["manifestSchemaSha256"], hashlib.sha256(SCHEMA.read_bytes()).hexdigest())
        self.assertEqual(result["fixtureSha256"], hashlib.sha256(self.before["tuple-v1.json"]).hexdigest())
        self.assertEqual(result["scope"], "synthetic-manifest-only")

    def test_schema_reference_binds_exact_bytes(self):
        expected = self.tuple["manifestSchemaSha256"]
        self.assertTrue(schema_matches(expected, SCHEMA.read_bytes()))
        self.assertFalse(schema_matches(expected, SCHEMA.read_bytes() + b"\n"))

    def test_matching_payload_and_schema(self):
        result = receipt()
        self.assertEqual(result["outcome"], "fixture-checks-pass")
        self.assertEqual(result["candidate"]["observedSha256"], self.tuple["pins"]["candidate"]["payloadSha256"])
        self.assertEqual(result["candidate"]["checks"], {"digest": "pass", "manifestSchema": "pass", "manifestIdentity": "pass"})
        self.expected_baseline(result)

    def test_wrong_digest_prevents_manifest_checks(self):
        result = receipt(candidate_bytes=self.before["candidate.json"] + b"\n")
        self.assertEqual(result["outcome"], "rejected")
        self.assertEqual(result["candidate"]["checks"], {"digest": "failed", "manifestSchema": "not-run", "manifestIdentity": "not-run"})
        self.expected_baseline(result)

    def test_wrong_schema_rejected_even_with_matching_digest(self):
        changed = json.loads(self.before["candidate.json"])
        changed["schemaVersion"] = 2
        raw = json.dumps(changed).encode()
        # Re-pin the *synthetic test input* to isolate the actual schema check.
        pin = self.tuple["pins"]["candidate"].copy()
        pin["payloadSha256"] = hashlib.sha256(raw).hexdigest()
        result = receipt(candidate_bytes=raw, candidate_pin=pin)
        self.assertEqual(result["outcome"], "rejected")
        self.assertEqual(result["candidate"]["checks"], {"digest": "pass", "manifestSchema": "failed", "manifestIdentity": "not-run"})
        self.assertEqual(result["candidate"]["schemaErrors"], ["$.schemaVersion"])
        self.expected_baseline(result)

    def test_wrong_identity_rejected_even_with_matching_digest(self):
        changed = json.loads(self.before["candidate.json"])
        changed["version"] = "0.3.0"
        raw = json.dumps(changed).encode()
        pin = self.tuple["pins"]["candidate"].copy()
        pin["payloadSha256"] = hashlib.sha256(raw).hexdigest()
        result = receipt(candidate_bytes=raw, candidate_pin=pin)
        self.assertEqual(result["outcome"], "rejected")
        self.assertEqual(result["candidate"]["checks"], {"digest": "pass", "manifestSchema": "pass", "manifestIdentity": "failed"})
        self.expected_baseline(result)

    def test_unavailable_metadata_never_checks_candidate(self):
        result = receipt(candidate_metadata=False, candidate_bytes=b"not examined")
        self.assertEqual(result["outcome"], "unavailable")
        self.assertIsNone(result["candidate"]["observedSha256"])
        self.assertTrue(all(v == "not-run" for v in result["candidate"]["checks"].values()))
        self.expected_baseline(result)

    def test_baseline_only_is_distinct_from_unavailability_and_pass(self):
        result = receipt(candidate_requested=False, candidate_metadata=False, candidate_bytes=b"not examined")
        self.assertEqual(result["outcome"], "not-run")
        self.assertIsNone(result["candidate"])
        self.expected_baseline(result)

    def test_all_machine_readable_contrasts_are_distinct(self):
        result = json.loads(json.dumps(records()))
        self.assertEqual({name: row["outcome"] for name, row in result.items()}, {
            "matching": "fixture-checks-pass", "wrongDigest": "rejected", "wrongSchema": "rejected",
            "wrongIdentity": "rejected", "unavailableMetadata": "unavailable", "baselineOnly": "not-run",
        })
        for row in result.values():
            self.expected_baseline(row)


if __name__ == "__main__":
    unittest.main()
