"""Skyfall brain server: loopback-only WebSocket with token auth.

Security model (Phase 0):
  * Binds to 127.0.0.1 only -- never 0.0.0.0.
  * Random port, printed to the parent process as a single stdout ready line.
  * Per-session token, generated with ``secrets`` -- never written to disk.
  * First message MUST be hello(role=client, token=...). Anything else gets
    error(auth_failed) and the connection is closed.
  * Every inbound and outbound message is validated against the protocol
    schema; violations get error(schema_violation).

The message handler is a pluggable "brain" callable so Phase 3's real
planner can replace the scripted fake without touching the transport.
"""

from __future__ import annotations

import asyncio
import contextlib
import logging
from collections.abc import Awaitable, Callable
from typing import Any

import websockets
from websockets.asyncio.server import serve

from .protocol import MAX_MESSAGE_BYTES, ProtocolError, Session, build, new_token, validate

log = logging.getLogger("skyfall.server")

#: A brain handler: receives (session, validated message) and returns replies.
BrainHandler = Callable[[Session, dict[str, Any]], Awaitable[list[dict[str, Any]]]]


async def _recv_json(ws: Any) -> dict[str, Any] | None:
    """Receive one text frame, decode JSON, enforce the size cap."""
    try:
        raw = await ws.recv()
    except websockets.ConnectionClosed:
        return None
    if isinstance(raw, bytes):
        raw = raw.decode("utf-8", errors="strict")
    if len(raw) > MAX_MESSAGE_BYTES:
        raise ProtocolError(f"message exceeds {MAX_MESSAGE_BYTES} bytes")
    import json

    msg = json.loads(raw)
    return validate(msg)  # raises ProtocolError on bad messages


async def _send_json(ws: Any, msg: dict[str, Any]) -> None:
    import json

    await ws.send(json.dumps(msg, ensure_ascii=False))


async def _send_error(ws: Any, code: str, message: str, retryable: bool, reply_to: str | None) -> None:
    payload: dict[str, Any] = {"code": code, "message": message, "retryable": retryable}
    with contextlib.suppress(Exception):
        await _send_json(ws, build("error", payload, reply_to=reply_to))


async def _handle_connection(
    ws: Any,
    token: str,
    handler: BrainHandler,
    on_session: asyncio.Queue[tuple[Session, Any]] | None = None,
    provider_info: dict[str, Any] | None = None,
    limits: Any = None,
) -> None:
    """One client connection: auth gate then dispatch loop."""
    session = Session()
    reply_to: str | None = None

    # ---- Auth: first message must be hello with the correct token. ----
    try:
        first = await _recv_json(ws)
    except ProtocolError as exc:
        await _send_error(ws, "schema_violation", str(exc), retryable=False, reply_to=None)
        await ws.close(code=4003, reason="schema violation")
        return
    if first is None:
        return  # client vanished

    reply_to = first.get("id")
    if first.get("type") != "hello":
        await _send_error(ws, "auth_failed", "first message must be hello", retryable=False, reply_to=reply_to)
        await ws.close(code=4001, reason="expected hello")
        return
    hello = first.get("payload", {})
    if hello.get("role") != "client" or hello.get("token") != token:
        await _send_error(ws, "auth_failed", "invalid token", retryable=False, reply_to=reply_to)
        await ws.close(code=4001, reason="bad token")
        return

    session.hello_ok = True
    session.mode = hello.get("mode", "act")
    log.info("client authenticated (session %s, mode %s)", session.session_id, session.mode)
    if on_session is not None:
        on_session.put_nowait((session, ws))

    # ---- Reply with hello(role=brain). ----
    from .protocol import hello_brain_payload

    info = provider_info or {}
    await _send_json(
        ws,
        build(
            "hello",
            hello_brain_payload(
                session.session_id,
                provider_name=info.get("name", "fake"),
                provider_model=info.get("model", "scripted"),
                vision=bool(info.get("vision", True)),
                limits=limits,
            ),
        ),
    )

    # ---- Dispatch loop. ----
    try:
        while True:
            try:
                msg = await _recv_json(ws)
            except ProtocolError as exc:
                await _send_error(ws, "schema_violation", str(exc), retryable=False, reply_to=None)
                continue  # connection stays open; a bad message is not fatal
            if msg is None:
                break
            reply_to = msg["id"]
            try:
                replies = await handler(session, msg)
            except Exception as exc:  # never let one bad message kill the loop
                log.exception("handler failed for %s", msg.get("type"))
                await _send_error(ws, "internal", f"brain handler failed: {exc}"[:500], True, reply_to)
                continue
            for reply in replies:
                try:
                    await _send_json(ws, reply)
                except Exception as exc:
                    log.exception("could not send reply")
                    await _send_error(ws, "internal", f"could not send reply: {exc}"[:500], False, reply_to)
    finally:
        log.info("session %s disconnected", session.session_id)


async def run_server(
    handler: BrainHandler,
    *,
    host: str = "127.0.0.1",
    max_queue: int = 1,
    provider_info: dict[str, Any] | None = None,
    limits: Any = None,
) -> tuple[int, str, asyncio.Server | websockets.asyncio.server.Server]:
    """Start the server on a random loopback port.

    Returns (port, token, server) -- caller prints the ready line and awaits
    ``server.serve_forever()`` or ``server.wait_closed()``.
    """
    token = new_token()

    def _conn(ws: Any) -> Any:
        return _handle_connection(ws, token, handler, provider_info=provider_info, limits=limits)

    server = await serve(
        _conn,
        host,
        port=0,  # random port, OS-assigned
        max_size=MAX_MESSAGE_BYTES,
        max_queue=max_queue,
    )
    assert server.server is not None
    port = server.server.sockets[0].getsockname()[1]
    return port, token, server


async def amain(
    handler: BrainHandler,
    *,
    provider_info: dict[str, Any] | None = None,
    limits: Any = None,
) -> None:
    """Entry point for standalone brain processes: start, print ready line, serve."""
    port, token, server = await run_server(handler, provider_info=provider_info, limits=limits)
    print(_ready_line(port, token), flush=True)
    async with server:
        await server.wait_closed()


def _ready_line(port: int, token: str) -> str:
    import json

    return json.dumps({"skyfall": "ready", "proto": 1, "port": port, "token": token})


def main() -> None:
    """Console entry (skyfall-brain): the live planner over the WS server."""
    from .planner import main as planner_main

    planner_main()


if __name__ == "__main__":
    main()
