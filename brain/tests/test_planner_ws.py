"""End-to-end planner tests over the REAL WebSocket server and auth.

Only the LLM is scripted (ScriptedProvider); transport, token auth, schema
validation and the whole planner/task-runner loop are the production code.
"""

from __future__ import annotations

import asyncio
import json
from typing import Any

import pytest
import websockets

from skyfall.planner import BrainSession
from skyfall.protocol import build, hello_client_payload, validate
from skyfall.providers import Decision
from skyfall.providers.fake import ScriptedProvider
from skyfall.server import run_server
from skyfall.tasks import PlannerConfig

CLICK = {"kind": "click", "x": 10, "y": 10}
FRAME_ID = "b1b2c3d4-e5f6-4a7b-8c9d-0e1f2a3b4c5d"


def frame(uia: dict | None = None) -> dict[str, Any]:
    return {
        "frame_id": FRAME_ID,
        "origin": {"x": 0, "y": 0},
        "size_px": {"w": 1920, "h": 1080},
        "scale": 1.0,
        "image": {"format": "png", "width_px": 1280, "height_px": 720, "data_b64": "iVBORw0KGgo="},
        "cursor": None,
        "uia": uia,
    }


RISKY_UIA = {"name": "Checkout", "role": "window", "rect": {"x": 0, "y": 0, "w": 100, "h": 100}}
RISKY_FRAME = frame(RISKY_UIA)


class Conn:
    """Small validated client around one websocket."""

    def __init__(self, ws: Any) -> None:
        self.ws = ws

    async def send(self, type_: str, payload: dict[str, Any]) -> dict[str, Any]:
        msg = build(type_, payload)
        await self.ws.send(json.dumps(msg))
        return msg

    async def recv(self) -> dict[str, Any]:
        raw = await asyncio.wait_for(self.ws.recv(), timeout=10)
        return validate(json.loads(raw))

    async def recv_n(self, n: int) -> list[dict[str, Any]]:
        return [await self.recv() for _ in range(n)]

    async def hello(self, mode: str = "act") -> dict[str, Any]:
        await self.send("hello", hello_client_payload(self.token, mode=mode))
        reply = await self.recv()
        assert reply["type"] == "hello"
        assert reply["payload"]["role"] == "brain"
        return reply


@pytest.fixture
async def server_pair(request):
    """Start the real server with a BrainSession; yield (conn factory, planner)."""
    script = getattr(request, "param", [])
    provider = ScriptedProvider(script)
    planner = BrainSession(provider, config=PlannerConfig())
    port, token, server = await run_server(planner.handle)
    async with server, websockets.connect(f"ws://127.0.0.1:{port}") as ws:
        conn = Conn(ws)
        conn.token = token
        yield conn, planner, provider


def types(msgs: list[dict[str, Any]]) -> list[str]:
    return [m["type"] for m in msgs]


# ---------- full task loop ----------


@pytest.mark.parametrize(
    "server_pair",
    [
        [
            Decision(explanation="clicking the toggle", action=CLICK, say="Toggling dark mode."),
            Decision(explanation="all done", action=None, done=True, say="Dark mode is on."),
        ]
    ],
    indirect=True,
)
@pytest.mark.asyncio
async def test_full_task_over_ws(server_pair) -> None:
    conn, _planner, _provider = server_pair
    await conn.hello()

    await conn.send("transcript", {"text": "turn on dark mode", "is_final": True})
    (status,) = await conn.recv_n(1)
    assert status["payload"]["state"] == "thinking"

    await conn.send("frame", frame())
    req, acting = await conn.recv_n(2)
    assert req["type"] == "action_request"
    assert req["payload"]["frame_id"] == FRAME_ID
    assert req["payload"]["action"] == CLICK
    assert req["payload"]["safety"]["class"] == "safe"
    assert req["payload"]["say"] == "Toggling dark mode."
    assert acting["payload"]["state"] == "acting"

    await conn.send("action_result", {"ok": True, "screen_changed": True})
    (thinking,) = await conn.recv_n(1)
    assert thinking["payload"]["state"] == "thinking"

    await conn.send("frame", frame())
    stop, stopped = await conn.recv_n(2)
    assert stop["type"] == "stop"
    assert stop["payload"]["reason"] == "task_done"
    assert stop["payload"]["say"] == "Dark mode is on."
    assert stopped["payload"]["state"] == "done"


# ---------- kill switch ----------


@pytest.mark.parametrize("server_pair", [[Decision(explanation="c", action=CLICK)]], indirect=True)
@pytest.mark.asyncio
async def test_kill_switch_over_ws(server_pair) -> None:
    conn, _planner, provider = server_pair
    await conn.hello()

    await conn.send("transcript", {"text": "do something", "is_final": True})
    await conn.recv_n(1)

    await conn.send("frame", frame())
    await conn.recv_n(2)  # action_request + acting

    await conn.send("stop", {"reason": "kill_switch", "detail": "esc esc"})
    stop, stopped = await conn.recv_n(2)
    assert stop["payload"]["reason"] == "kill_switch"
    assert stopped["payload"]["state"] == "stopped"

    # Nothing runs after the kill switch: a new frame produces no planner
    # output at all -- the next message on the wire is the ack of a settings
    # change we send ourselves.
    await conn.send("frame", frame())
    await conn.send("status", {"set": {"mode": "act"}})
    ack = await conn.recv()
    assert ack["type"] == "status"
    assert ack["payload"]["detail"].startswith("settings updated")
    assert len(provider.calls) == 1


# ---------- confirmation flow ----------


@pytest.mark.parametrize("server_pair", [[Decision(explanation="place the order", action=CLICK)]], indirect=True)
@pytest.mark.asyncio
async def test_confirm_flow_over_ws(server_pair) -> None:
    conn, _planner, _provider = server_pair
    await conn.hello()

    await conn.send("transcript", {"text": "buy the thing", "is_final": True})
    await conn.recv_n(1)

    await conn.send("frame", RISKY_FRAME)
    confirm, waiting = await conn.recv_n(2)
    assert confirm["type"] == "confirm_request"
    assert confirm["payload"]["risk_category"] == "payment"
    assert waiting["payload"]["state"] == "waiting_confirm"
    confirm_id = confirm["payload"]["confirm_id"]

    await conn.send("confirm_response", {"confirm_id": confirm_id, "decision": "approve"})
    req, acting = await conn.recv_n(2)
    assert req["type"] == "action_request"
    assert req["payload"]["safety"]["class"] == "confirmed"
    assert acting["payload"]["state"] == "acting"


@pytest.mark.parametrize(
    "server_pair",
    [
        [
            Decision(explanation="place the order", action=CLICK),
            Decision(explanation="no alternative", action=None, done=True),
        ]
    ],
    indirect=True,
)
@pytest.mark.asyncio
async def test_confirm_deny_over_ws(server_pair) -> None:
    conn, _planner, _provider = server_pair
    await conn.hello()
    await conn.send("transcript", {"text": "buy", "is_final": True})
    await conn.recv_n(1)
    await conn.send("frame", RISKY_FRAME)
    confirm, _ = await conn.recv_n(2)
    await conn.send("confirm_response", {"confirm_id": confirm["payload"]["confirm_id"], "decision": "deny"})
    thinking, stop, done = await conn.recv_n(3)
    assert thinking["payload"]["state"] == "thinking"
    assert stop["type"] == "stop"
    assert stop["payload"]["reason"] == "task_done"
    assert done["payload"]["state"] == "done"


# ---------- guide mode ----------


@pytest.mark.parametrize(
    "server_pair",
    [
        [
            Decision(explanation="try to click", action=CLICK),
            Decision(explanation="point at it", action={"kind": "point_at", "x": 5, "y": 5}),
        ]
    ],
    indirect=True,
)
@pytest.mark.asyncio
async def test_guide_mode_blocks_input_over_ws(server_pair) -> None:
    conn, planner, _provider = server_pair
    await conn.hello(mode="guide")

    await conn.send("transcript", {"text": "where is dark mode", "is_final": True})
    await conn.recv_n(1)
    assert planner.mode == "guide"  # adopted from the session on first message

    # A click decision is refused by the brain in guide mode; the planner
    # re-asks on the same frame and accepts the follow-up point_at decision.
    await conn.send("frame", frame())
    refusal, req, acting = await conn.recv_n(3)
    assert refusal["payload"]["state"] == "thinking"
    assert "Guide mode" in refusal["payload"]["detail"]
    assert req["type"] == "action_request"
    assert req["payload"]["action"]["kind"] == "point_at"
    assert acting["payload"]["state"] == "acting"


# ---------- settings ----------


@pytest.mark.parametrize("server_pair", [[]], indirect=True)
@pytest.mark.asyncio
async def test_mode_switch_applies_to_future_tasks(server_pair) -> None:
    conn, planner, _provider = server_pair
    await conn.hello(mode="act")
    assert planner.mode == "act"

    await conn.send("status", {"set": {"mode": "guide"}})
    (ack,) = await conn.recv_n(1)
    assert ack["payload"]["detail"].startswith("settings updated")
    assert planner.mode == "guide"


# ---------- task supersede ----------


@pytest.mark.parametrize("server_pair", [[Decision(explanation="c", action=CLICK)]], indirect=True)
@pytest.mark.asyncio
async def test_new_task_supersedes_running_one(server_pair) -> None:
    conn, _planner, _provider = server_pair
    await conn.hello()
    await conn.send("transcript", {"text": "task one", "is_final": True})
    await conn.recv_n(1)
    await conn.send("frame", frame())
    await conn.recv_n(2)  # action pending

    await conn.send("transcript", {"text": "task two", "is_final": True})
    stop, stopped, thinking = await conn.recv_n(3)
    assert stop["payload"]["reason"] == "user_stop"
    assert stopped["payload"]["state"] == "stopped"
    assert thinking["payload"]["state"] == "thinking"
    assert thinking["payload"]["detail"] == "task two"


# ---------- misc ----------


@pytest.mark.parametrize("server_pair", [[]], indirect=True)
@pytest.mark.asyncio
async def test_partial_transcript_ignored(server_pair) -> None:
    conn, _planner, _provider = server_pair
    await conn.hello()
    await conn.send("transcript", {"text": "turn on", "is_final": False})
    await conn.send("status", {"set": {"mute_voice": True}})
    ack = await conn.recv()
    assert ack["payload"]["detail"].startswith("settings updated")  # no task output in between


@pytest.mark.parametrize("server_pair", [[]], indirect=True)
@pytest.mark.asyncio
async def test_audio_chunk_acknowledged(server_pair) -> None:
    conn, _planner, _provider = server_pair
    await conn.hello()
    await conn.send("audio_chunk", {"seq": 0, "final": True, "data_b64": "AAECAw=="})
    (ack,) = await conn.recv_n(1)
    assert ack["payload"]["state"] == "listening"


@pytest.mark.parametrize("server_pair", [[]], indirect=True)
@pytest.mark.asyncio
async def test_stop_without_task_is_harmless(server_pair) -> None:
    conn, _planner, _provider = server_pair
    await conn.hello()
    await conn.send("stop", {"reason": "user_stop"})
    (ack,) = await conn.recv_n(1)
    assert ack["payload"]["state"] == "stopped"


@pytest.mark.asyncio
async def test_hello_announces_provider_and_limits() -> None:
    """The brain's hello carries the real provider and the configured limits."""
    from skyfall.protocol import Limits

    planner = BrainSession(ScriptedProvider([]), config=PlannerConfig(max_steps=7))
    port, token, server = await run_server(
        planner.handle,
        provider_info={"name": "gemini", "model": "gemini-3.8-flash", "vision": True},
        limits=Limits(max_steps=7, step_timeout_ms=1000, task_timeout_ms=5000, unchanged_frames_limit=2),
    )
    async with server, websockets.connect(f"ws://127.0.0.1:{port}") as ws:
        conn = Conn(ws)
        conn.token = token
        reply = await conn.hello()
        assert reply["payload"]["provider"] == {
            "name": "gemini",
            "model": "gemini-3.8-flash",
            "vision": True,
        }
        assert reply["payload"]["limits"]["max_steps"] == 7
        assert reply["payload"]["limits"]["unchanged_frames_limit"] == 2


# ---------- provider switching from the UI/tray ----------


@pytest.mark.asyncio
async def test_provider_switch_applies_to_next_task() -> None:
    from skyfall.protocol import Session

    created: list[tuple[str, str | None]] = []

    def factory(name: str, model: str | None):
        created.append((name, model))
        return ScriptedProvider([])

    brain = BrainSession(ScriptedProvider([]), provider_factory=factory)
    session = Session()
    settings = {"provider": "openai", "model": "gpt-4o"}
    replies = await brain.handle(session, build("status", {"set": settings}))
    assert created == [("openai", "gpt-4o")]
    assert brain.provider_name == "openai"
    assert brain.model == "gpt-4o"
    assert replies[0]["payload"]["detail"].startswith("settings updated")
    assert "provider openai/gpt-4o" in replies[0]["payload"]["detail"]


@pytest.mark.asyncio
async def test_provider_switch_failure_is_reported() -> None:
    from skyfall.protocol import Session

    def factory(name: str, model: str | None):
        raise ValueError(f"unknown provider {name!r}")

    brain = BrainSession(ScriptedProvider([]), provider_factory=factory)
    replies = await brain.handle(Session(), build("status", {"set": {"provider": "nope"}}))
    assert replies[0]["type"] == "error"
    assert replies[0]["payload"]["code"] == "unsupported"
    assert brain.provider_name == "scripted"  # unchanged
