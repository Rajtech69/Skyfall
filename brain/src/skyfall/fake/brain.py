"""Scripted fake brain used for Phase 0 end-to-end tests.

It plays a fixed script against whatever the fake client sends:

  hello -> transcript -> frame -> action_request(click) -> action_result
  -> frame -> type_text -> confirm_request -> approve -> action_request(confirmed)
  -> plan_update -> stop(task_done)

If the client sends an unexpected message type the fake replies with
status(idle) so tests can probe behaviour. Every outbound message is
built+validated through protocol.py so the wire stays honest.
"""

from __future__ import annotations

import asyncio
import sys
from typing import Any

from ..protocol import (
    build,
    new_id,
)

_ACTION_CLICK = {
    "kind": "click",
    "x": 100,
    "y": 200,
    "button": "left",
    "clicks": 1,
}

_ACTION_TYPE = {
    "kind": "type_text",
    "text": "dark mode",
    "pos": {"x": 100, "y": 200},
}


async def _handle(session, msg: dict[str, Any]) -> list[dict[str, Any]]:
    mtype = msg["type"]
    reply_to = msg["id"]
    payload = msg.get("payload", {})

    if mtype == "hello":
        # We already said hello with role=brain; the client just confirmed auth.
        return [build("status", {"state": "idle", "detail": "brain ready"}, reply_to=reply_to)]

    if mtype == "transcript":
        text = payload.get("text", "")
        # If the transcript looks like it contains a credit card / email target,
        # route through confirmation to exercise that path.
        risky = "buy" in text.lower() or "send email" in text.lower() or "pay" in text.lower()
        action = _ACTION_CLICK
        safety = {
            "class": "needs_confirmation" if risky else "safe",
            "category": "payment" if risky else "none",
            "rule_ids": ["risky_transaction_detected"] if risky else [],
        }
        return [
            build(
                "plan_update",
                {
                    "steps": [
                        {"id": "s1", "title": "open settings", "status": "done"},
                        {"id": "s2", "title": "act on screen", "status": "active"},
                    ],
                    "summary": "planned",
                },
                reply_to=reply_to,
            ),
            build(
                "action_request",
                {
                    "frame_id": payload.get("frame_id") or "00000000-0000-0000-0000-000000000000",
                    "action": action,
                    "explanation": f"doing: {text[:80]}",
                    "safety": safety,
                },
                reply_to=reply_to,
            ),
        ]

    if mtype == "frame":
        return [
            build(
                "plan_update",
                {
                    "steps": [
                        {"id": "s1", "title": "open settings", "status": "done"},
                        {"id": "s2", "title": "act on screen", "status": "active"},
                    ],
                    "summary": "captured frame",
                },
                reply_to=reply_to,
            ),
            build(
                "action_request",
                {
                    "frame_id": payload["frame_id"],
                    "action": _ACTION_CLICK,
                    "explanation": "clicking settings toggle",
                    "safety": {"class": "safe", "category": "none", "rule_ids": []},
                },
                reply_to=reply_to,
            ),
        ]

    if mtype == "action_result":
        ok = payload.get("ok", True)
        if not ok:
            return [build("status", {"state": "error", "detail": "client reported failure"}, reply_to=reply_to)]
        # After the second frame the brain types text (requires confirmation first).
        return [
            build(
                "plan_update",
                {"steps": [{"id": "s2", "title": "act on screen", "status": "done"}], "summary": "action done"},
                reply_to=reply_to,
            ),
            build(
                "action_request",
                {
                    "frame_id": payload.get("frame_id") or new_id(),
                    "action": _ACTION_TYPE,
                    "explanation": "typing dark mode",
                    "safety": {
                        "class": "needs_confirmation",
                        "category": "text_input",
                        "rule_ids": ["needs_confirmation_guide_act"],
                    },
                    "say": "typing dark mode",
                },
                reply_to=reply_to,
            ),
        ]

    if mtype == "confirm_response":
        decision = payload.get("decision")
        if decision == "approve":
            return [
                build(
                    "action_request",
                    {
                        "frame_id": new_id(),
                        "action": _ACTION_TYPE,
                        "explanation": "typing dark mode (confirmed)",
                        "safety": {"class": "confirmed", "category": "text_input", "rule_ids": ["user_approved"]},
                        "say": None,
                    },
                    reply_to=reply_to,
                ),
                build(
                    "plan_update",
                    {"steps": [{"id": "s2", "title": "type dark mode", "status": "done"}], "summary": "completed"},
                    reply_to=reply_to,
                ),
                build("status", {"state": "done", "detail": "task complete"}, reply_to=reply_to),
            ]
        if decision == "abort_task":
            return [build("stop", {"reason": "task_timeout", "detail": "user aborted"}, reply_to=reply_to)]
        return [build("status", {"state": "waiting_confirm", "detail": "denied"}, reply_to=reply_to)]

    if mtype == "stop":
        return [build("status", {"state": "stopped", "detail": payload.get("detail", "")}, reply_to=reply_to)]

    if mtype == "status":
        return [build("status", {"state": "idle", "detail": "ack"}, reply_to=reply_to)]

    if mtype == "audio_chunk":
        return [build("status", {"state": "listening", "detail": "got audio"}, reply_to=reply_to)]

    return [build("status", {"state": "idle", "detail": f"unknown {mtype}"}, reply_to=reply_to)]


async def fake_brain_handler(session, msg: dict[str, Any]) -> list[dict[str, Any]]:
    """Pluggable brain handler for server.py."""
    try:
        return await _handle(session, msg)
    except Exception as exc:  # noqa: BLE001 -- never let the handler kill the server
        return [build("error", {"code": "internal", "message": f"brain error: {exc}", "retryable": True})]


def main() -> None:
    """Console entry: spin up the server with the fake brain handler."""
    import logging

    from ..server import amain

    logging.basicConfig(level=logging.INFO, stream=sys.stderr, format="%(levelname)s %(name)s: %(message)s")
    asyncio.run(amain(fake_brain_handler))


if __name__ == "__main__":
    main()
