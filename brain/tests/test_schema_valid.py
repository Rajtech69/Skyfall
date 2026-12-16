"""The protocol schema must validate against the 2020-12 metaschema itself."""

from __future__ import annotations

import json
from pathlib import Path

import jsonschema

SCHEMA_PATH = Path(__file__).resolve().parents[2] / "protocol" / "skyfall-protocol.v1.json"


def test_schema_passes_metaschema() -> None:
    with SCHEMA_PATH.open(encoding="utf-8") as fh:
        schema = json.load(fh)
    jsonschema.Draft202012Validator.check_schema(schema)


def test_schema_has_required_top_level_keys() -> None:
    with SCHEMA_PATH.open(encoding="utf-8") as fh:
        schema = json.load(fh)
    assert schema["$schema"] == "https://json-schema.org/draft/2020-12/schema"
    assert set(schema["required"]) == {"v", "type", "id", "ts", "payload"}
    assert schema["additionalProperties"] is False
    assert "$defs" in schema
    assert "type" in schema["$defs"]
