"""All 12 message types: canonical valid example passes; mutations fail."""

from __future__ import annotations

from copy import deepcopy

import pytest

from skyfall.protocol import ProtocolError, build, new_id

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

CASES = [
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
]


@pytest.mark.parametrize("type_,payload", CASES)
def test_each_type_valid(type_: str, payload: dict) -> None:
    build(type_, payload)  # must not raise


@pytest.mark.parametrize("type_,payload", CASES)
def test_each_type_rejects_extra_payload_key(type_: str, payload: dict) -> None:
    bad = deepcopy(payload)
    bad["__extra__"] = "nope"
    with pytest.raises(ProtocolError):
        build(type_, bad)


def test_click_action_all_variants() -> None:
    for clicks in (1, 2):
        build(
            "action_request",
            {
                "frame_id": new_id(),
                "action": {"kind": "click", "x": 0, "y": 0, "clicks": clicks},
                "explanation": "c",
                "safety": {"class": "safe", "category": "none", "rule_ids": []},
            },
        )


def test_action_request_missing_safety_rejected() -> None:
    with pytest.raises(ProtocolError):
        build("action_request", {"frame_id": new_id(), "action": {"kind": "click", "x": 0, "y": 0}, "explanation": "c"})
