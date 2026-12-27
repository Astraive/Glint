"""Read only repository-owned FRX-003 fixtures; never select or admit a bundle."""
import hashlib
import json
from pathlib import Path

from jsonschema import Draft202012Validator

FIXTURE = Path(__file__).resolve().parent
SCHEMA = FIXTURE.parents[2] / "schemas/glint-theme-v1.schema.json"


def sha256(raw):
    return hashlib.sha256(raw).hexdigest()


def schema_matches(expected, raw):
    return sha256(raw) == expected


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate JSON key: {key}")
        result[key] = value
    return result


def check_payload(pin, raw, validator):
    checks = dict.fromkeys(("digest", "manifestSchema", "manifestIdentity"), "not-run")
    result = {"pin": pin, "observedSha256": None, "checks": checks, "schemaErrors": []}
    if raw is None:
        return result
    result["observedSha256"] = sha256(raw)
    checks["digest"] = "pass" if result["observedSha256"] == pin["payloadSha256"] else "failed"
    if checks["digest"] == "failed":
        return result
    try:
        manifest = json.loads(raw, object_pairs_hook=unique_object)
    except (ValueError, UnicodeError):
        checks["manifestSchema"] = "failed"
        result["schemaErrors"] = ["invalid JSON"]
        return result
    errors = sorted(validator.iter_errors(manifest), key=lambda e: str(e.json_path))
    checks["manifestSchema"] = "failed" if errors else "pass"
    result["schemaErrors"] = [error.json_path for error in errors]
    if errors:
        return result
    identity = (manifest["id"], manifest["version"], manifest["schemaVersion"])
    expected = (pin["packageId"], pin["packageVersion"], pin["manifestSchemaVersion"])
    checks["manifestIdentity"] = "pass" if identity == expected else "failed"
    return result


def read_tuple(raw):
    value = json.loads(raw, object_pairs_hook=unique_object)
    if value["fixtureVersion"] != 1 or value["scope"] != "synthetic-manifest-only":
        raise ValueError("unknown or non-synthetic fixture")
    return value


def receipt(candidate_requested=True, candidate_metadata=True, candidate_bytes=None, candidate_pin=None):
    """The two optional candidate overrides are for contrasting synthetic tests only."""
    tuple_bytes = (FIXTURE / "tuple-v1.json").read_bytes()
    fixture = read_tuple(tuple_bytes)
    schema_bytes = SCHEMA.read_bytes()
    if not schema_matches(fixture["manifestSchemaSha256"], schema_bytes):
        raise ValueError("fixture references a different manifest schema")
    schema = json.loads(schema_bytes, object_pairs_hook=unique_object)
    Draft202012Validator.check_schema(schema)
    validator = Draft202012Validator(schema)
    baseline_raw = (FIXTURE / "baseline.json").read_bytes()
    baseline_pin = fixture["pins"]["baseline"]
    baseline = check_payload(baseline_pin, baseline_raw, validator)
    if any(status != "pass" for status in baseline["checks"].values()):
        raise ValueError("fixture baseline is not sound")

    candidate = None
    outcome = "not-run"
    if candidate_requested:
        pin = candidate_pin if candidate_pin is not None else fixture["pins"]["candidate"]
        raw = None
        if candidate_metadata:
            raw = candidate_bytes if candidate_bytes is not None else (FIXTURE / "candidate.json").read_bytes()
        candidate = check_payload(pin, raw, validator)
        outcome = "unavailable" if not candidate_metadata else (
            "fixture-checks-pass" if all(status == "pass" for status in candidate["checks"].values()) else "rejected")

    after_bytes = (FIXTURE / "tuple-v1.json").read_bytes()
    after = read_tuple(after_bytes)["pins"]["baseline"]
    if after_bytes != tuple_bytes or (FIXTURE / "baseline.json").read_bytes() != baseline_raw:
        raise ValueError("fixture changed during the read-only observation")
    return {
        "receiptVersion": 1, "scope": fixture["scope"], "contractRevisions": fixture["contractRevisions"],
        "target": fixture["target"], "provenance": fixture["provenance"], "fixtureSha256": sha256(tuple_bytes),
        "manifestSchemaSha256": sha256(schema_bytes), "outcome": outcome, "baseline": baseline,
        "baselineBefore": baseline_pin, "baselineAfter": after, "candidate": candidate,
        "realCompatibility": "not-run", "realAdmission": "not-run", "nativeSupport": "not-run",
        "rustNegotiation": "not-run", "packageFormatValidation": "not-run", "activation": "not-run",
    }


def contrasting_payload(field, value):
    """Change and re-pin synthetic bytes so schema/identity tests reach those checks."""
    fixture = read_tuple((FIXTURE / "tuple-v1.json").read_bytes())
    manifest = json.loads((FIXTURE / "candidate.json").read_bytes(), object_pairs_hook=unique_object)
    manifest[field] = value
    raw = json.dumps(manifest).encode()
    pin = fixture["pins"]["candidate"].copy()
    pin["payloadSha256"] = sha256(raw)
    return receipt(candidate_bytes=raw, candidate_pin=pin)


def records():
    return {
        "matching": receipt(),
        "wrongDigest": receipt(candidate_bytes=(FIXTURE / "candidate.json").read_bytes() + b"\n"),
        "wrongSchema": contrasting_payload("schemaVersion", 2),
        "wrongIdentity": contrasting_payload("version", "0.3.0"),
        "unavailableMetadata": receipt(candidate_metadata=False),
        "baselineOnly": receipt(candidate_requested=False),
    }


if __name__ == "__main__":
    print(json.dumps(records(), indent=2))
