#!/usr/bin/env python3
"""Check a CycloneDX 1.6 SBOM against the official schema (REL-007).

Needs the package cyclonedx-python-lib[json-validation]; CI installs it.
"""
from pathlib import Path
import json
import sys

from cyclonedx.schema import SchemaVersion
from cyclonedx.validation.json import JsonStrictValidator

text = Path(sys.argv[1]).read_text(encoding="utf-8")
if error := JsonStrictValidator(SchemaVersion.V1_6).validate_str(text):
    raise SystemExit(f"{sys.argv[1]} is no valid SBOM: {error}")
print(f"{sys.argv[1]}: valid CycloneDX 1.6, {len(json.loads(text)['components'])} components")
