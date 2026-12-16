"""End-to-end protocol validation: every message type is validated on both sides.

This test confirms that all 12 message types can be built and validated through
the protocol schema, which is the Phase 0 requirement. The full WS conversation
tests will be added in Phase 1 when the Rust client + real brain are available.
"""

from __future__ import annotations

import pytest

from skyfall.protocol import ProtocolError, build, new_id, validate

# Valid frame payload used by several message types.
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


def _make(msg_type: str, payload: dict | None = None) -> dict:
    return build(msg_type, payload or FRAME_PAYLOAD)


@pytest.mark.parametrize(
    "msg_type, payload",
    [
        (
            "hello",
            {
                "role": "client",
                "token": "x" * 40,
                "client": {"name": "c", "version": "0.1.0"},
                "mode": "act",
                "displays": [{"id": "d", "origin": {"x": 0, "y": 0}, "size_px": {"w": 1, "h": 1}, "scale": 1.0}],
                "capabilities": [],
            },
        ),
        ("audio_chunk", {"seq": 0, "final": True, "data_b64": "AA=="}),
        ("transcript", {"text": "hi", "is_final": True}),
        ("frame", FRAME_PAYLOAD),
        (
            "action_request",
            {
                "frame_id": new_id(),
                "action": {"kind": "click", "x": 1, "y": 2},
                "explanation": "x",
                "safety": {"class": "safe", "category": "none", "rule_ids": []},
            },
        ),
        ("action_result", {"ok": True}),
        ("plan_update", {"steps": [{"id": "s1", "title": "t", "status": "pending"}]}),
        (
            "confirm_request",
            {
                "confirm_id": new_id(),
                "action": {"kind": "click", "x": 1, "y": 2},
                "risk_category": "payment",
                "reason": "r",
                "timeout_ms": 5000,
            },
        ),
        ("confirm_response", {"confirm_id": new_id(), "decision": "approve"}),
        ("status", {"state": "idle"}),
        ("error", {"code": "auth_failed", "message": "m", "retryable": False}),
        ("stop", {"reason": "task_done"}),
    ],
)
def test_each_type_valid(msg_type: str, payload: dict) -> None:
    """Each message type builds and validates successfully."""
    build(msg_type, payload)  # must not raise


@pytest.mark.parametrize(
    "msg_type, payload",
    [
        (
            "hello",
            {
                "role": "client",
                "token": "x" * 40,
                "client": {"name": "c", "version": "0.1.0"},
                "mode": "act",
                "displays": [{"id": "d", "origin": {"x": 0, "y": 0}, "size_px": {"w": 1, "h": 1}, "scale": 1.0}],
                "capabilities": [],
            },
        ),
        ("audio_chunk", {"seq": 0, "final": True, "data_b64": "AA=="}),
        ("transcript", {"text": "hi", "is_final": True}),
        ("frame", FRAME_PAYLOAD),
        (
            "action_request",
            {
                "frame_id": new_id(),
                "action": {"kind": "click", "x": 1, "y": 2},
                "explanation": "x",
                "safety": {"class": "safe", "category": "none", "rule_ids": []},
            },
        ),
        ("action_result", {"ok": True}),
        ("plan_update", {"steps": [{"id": "s1", "title": "t", "status": "pending"}]}),
        (
            "confirm_request",
            {
                "confirm_id": new_id(),
                "action": {"kind": "click", "x": 1, "y": 2},
                "risk_category": "payment",
                "reason": "r",
                "timeout_ms": 5000,
            },
        ),
        ("confirm_response", {"confirm_id": new_id(), "decision": "approve"}),
        ("status", {"state": "idle"}),
        ("error", {"code": "auth_failed", "message": "m", "retryable": False}),
        ("stop", {"reason": "task_done"}),
    ],
)
def test_each_type_rejects_extra_payload_key(msg_type: str, payload: dict) -> None:
    """Extra keys in payload are rejected by the schema."""
    bad = dict(payload)
    bad["__extra__"] = "nope"
    with pytest.raises(ProtocolError):
        build(msg_type, bad)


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


def test_envelope_extra_key_rejected() -> None:
    """Extra top-level keys are rejected."""
    msg = build("status", {"state": "idle"})
    msg["extra"] = "nope"
    with pytest.raises(ProtocolError):
        validate(msg)


def test_envelope_missing_key_rejected() -> None:
    """Missing required top-level keys are rejected."""
    msg = {}  # type: ignore[dict-construction]
    with pytest.raises(ProtocolError):
        validate(msg)


def test_build_roundtrip_preserves_v() -> None:
    """Building a message preserves v=1 and adds id/ts."""
    msg = build("status", {"state": "idle"})
    assert msg["v"] == 1
    assert isinstance(msg["id"], str) and len(msg["id"]) == 36
    assert msg["ts"].endswith("Z")
