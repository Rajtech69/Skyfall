"""Envelope-level rejection: unknown type, bad uuid, v!=1, missing ts, extra keys."""

from __future__ import annotations

from copy import deepcopy

import pytest

from skyfall.protocol import ProtocolError, build, new_id, validate

FRAME_PAYLOAD = {
    "frame_id": new_id(),
    "origin": {"x": 0, "y": 0},
    "size_px": {"w": 1920, "h": 1080},
    "scale": 1.0,
    "image": {
        "format": "png",
        "width_px": 2,
        "height_px": 2,
        "data_b64": "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAADklEQVR4nGMAAQAABQABDQodd5AAAAAASUVORK5CYII=",
    },
}


def _make(type_: str = "frame", payload: dict | None = None) -> dict:
    return build(type_, payload or FRAME_PAYLOAD)


def test_valid_envelope_passes() -> None:
    validate(_make())


def test_unknown_type_rejected() -> None:
    """A message with an unknown type is rejected by the schema."""
    msg = build(
        "action_request",
        {
            "frame_id": new_id(),
            "action": {"kind": "click", "x": 0, "y": 0},
            "explanation": "c",
            "safety": {"class": "safe", "category": "none", "rule_ids": []},
        },
    )
    # Now validate with a bogus type by manipulating the type field
    msg["type"] = "bogus"  # type: ignore[assignment]
    with pytest.raises(ProtocolError):
        validate(msg)


def test_v_must_be_1() -> None:
    msg = deepcopy(_make())
    msg["v"] = 2
    with pytest.raises(ProtocolError):
        validate(msg)


def test_bad_uuid_rejected() -> None:
    msg = deepcopy(_make())
    msg["id"] = "not-a-uuid"
    with pytest.raises(ProtocolError):
        validate(msg)


def test_uuid_uppercase_rejected() -> None:
    msg = deepcopy(_make())
    msg["id"] = new_id().upper()
    with pytest.raises(ProtocolError):
        validate(msg)


def test_missing_ts_rejected() -> None:
    msg = deepcopy(_make())
    del msg["ts"]
    with pytest.raises(ProtocolError):
        validate(msg)


def test_extra_top_level_key_rejected() -> None:
    msg = deepcopy(_make())
    msg["extra"] = "nope"
    with pytest.raises(ProtocolError):
        validate(msg)


def test_invalid_ts_format_rejected() -> None:
    msg = deepcopy(_make())
    msg["ts"] = "not-a-date"
    with pytest.raises(ProtocolError):
        validate(msg)


def test_validate_raises_on_non_dict() -> None:
    with pytest.raises(ProtocolError):
        validate([1, 2, 3])  # type: ignore[arg-type]
    with pytest.raises(ProtocolError):
        validate("string")  # type: ignore[arg-type]


def test_build_is_validated_and_has_ts_id() -> None:
    msg = build("status", {"state": "idle"})
    assert msg["v"] == 1
    assert msg["type"] == "status"
    assert isinstance(msg["id"], str) and len(msg["id"]) == 36
    assert msg["ts"].endswith("Z")
