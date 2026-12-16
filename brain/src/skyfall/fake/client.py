"""Scripted fake client used for Phase 0 end-to-end tests.

Spawns the brain subprocess, parses the ready line, connects over WebSocket,
and runs a scripted conversation validating every message against the
protocol schema on both sides. Used by tests/test_fake_e2e.py.
"""

from __future__ import annotations

import asyncio
import contextlib
import json
import subprocess
from typing import Any

import websockets

from ..protocol import MAX_MESSAGE_BYTES, ReadyLine, build, hello_client_payload, new_id, validate

_WAIT_TIMEOUT = 15.0


class FakeClient:
    """Client side of the Phase 0 E2E test harness.

    Every ``send_*`` builds+validates via protocol.py; every ``recv_*``
    validates the inbound message before returning it.
    """

    def __init__(self, ws: Any, proc: subprocess.Popen[str] | None) -> None:
        self._ws = ws
        self._proc = proc

    @classmethod
    async def spawn(cls, brain_cmd: list[str]) -> FakeClient:
        """Spawn the brain process, parse its ready line, connect over WS."""
        proc = subprocess.Popen(
            brain_cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            bufsize=1,
        )
        assert proc.stdout is not None
        ready_line = await asyncio.to_thread(proc.stdout.readline)
        ready = ReadyLine.parse(ready_line.strip())
        uri = f"ws://127.0.0.1:{ready.port}"
        ws = await websockets.connect(uri, max_size=MAX_MESSAGE_BYTES)
        client = cls(ws, proc)
        client._set_token(ready.token)
        return client

    async def __aenter__(self) -> FakeClient:
        return self

    async def __aexit__(self, *exc: object) -> None:
        with contextlib.suppress(Exception):
            await self._ws.close()
        if self._proc is not None and self._proc.poll() is None:
            self._proc.terminate()
            with contextlib.suppress(Exception):
                self._proc.wait(timeout=5)

    async def _recv(self) -> dict[str, Any]:
        raw = await asyncio.wait_for(self._ws.recv(), timeout=_WAIT_TIMEOUT)
        if isinstance(raw, bytes):
            raw = raw.decode("utf-8")
        return validate(json.loads(raw))

    async def _send(self, msg: dict[str, Any]) -> None:
        await self._ws.send(json.dumps(msg, ensure_ascii=False))

    # ---- scripted conversation steps ----

    async def hello(self, mode: str = "act") -> dict[str, Any]:
        """Send hello(role=client); return hello(role=brain)."""
        await self._send(build("hello", hello_client_payload(self._token(), mode=mode)))
        reply = await self._recv()
        assert reply["type"] == "hello", f"expected hello, got {reply['type']}"
        assert reply["payload"]["role"] == "brain"
        return reply

    def _token(self) -> str:
        # The token is discovered via the ready line inside spawn(); keep it
        # as an instance attribute set there.
        return self._token_value  # type: ignore[attr-defined]

    def _set_token(self, token: str) -> None:
        self._token_value = token

    async def send_audio_chunk(self, final: bool = True) -> None:
        await self._send(
            build(
                "audio_chunk",
                {
                    "seq": 0,
                    "final": final,
                    "data_b64": "UklGRiQAAABXQVZFZm10IBAAAAABAAEAQB8AAEAfAAABAAgAZGF0YQAAAA==",
                },
            )
        )

    async def send_transcript(self, text: str = "open settings") -> None:
        await self._send(build("transcript", {"text": text, "is_final": True, "language": "en"}))

    async def send_frame(self, frame_id: str | None = None) -> dict[str, Any]:
        """Send a frame (tiny hardcoded PNG bytes) and return one reply."""

        fid = frame_id or new_id()
        await self._send(
            build(
                "frame",
                {
                    "frame_id": fid,
                    "origin": {"x": 0, "y": 0},
                    "size_px": {"w": 1920, "h": 1080},
                    "scale": 1.0,
                    "image": {
                        "format": "png",
                        "width_px": 2,
                        "height_px": 2,
                        "data_b64": (
                            "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAADklEQVR4nGMAAQAABQABDQodd5AAAAAA"
                            "SUVORK5CYII="
                        ),
                    },
                    "cursor": None,
                    "uia": None,
                },
            )
        )
        return await self._recv()

    async def send_confirm_response(self, confirm_id: str, decision: str) -> dict[str, Any]:
        await self._send(
            build(
                "confirm_response",
                {"confirm_id": confirm_id, "decision": decision},
                reply_to=None,
            )
        )
        return await self._recv()

    async def send_stop(self, reason: str = "task_done") -> dict[str, Any]:
        await self._send(build("stop", {"reason": reason}, reply_to=None))
        return await self._recv()

    async def wait_for_type(self, type_: str) -> dict[str, Any]:
        while True:
            msg = await self._recv()
            if msg["type"] == type_:
                return msg


__all__ = ["FakeClient"]
