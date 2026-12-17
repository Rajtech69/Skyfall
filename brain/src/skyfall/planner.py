"""The live brain: speaks protocol v1 over the WebSocket server.

`BrainSession` is a `BrainHandler` (see server.py): the server hands it every
authenticated message, and it returns the envelopes to send back. It owns one
`TaskRunner` per task and translates between wire messages and runner events.

Message flow (brain side):

    transcript        -> start a task (the ONLY way a task is created)
    frame             -> decide the next action
    action_result     -> account for the executed action
    confirm_response  -> approve / deny / abort a risky action
    stop              -> kill switch / user stop
    status(set=...)   -> tray settings changes (mode, provider, mute)
"""

from __future__ import annotations

import logging
from collections.abc import Callable
from typing import Any

from .config import Settings
from .protocol import Session, build
from .providers.base import Provider
from .providers.factory import create_provider
from .safety import SafetyGate
from .tasks import PlannerConfig, TaskRunner

log = logging.getLogger("skyfall.planner")


def provider_from_settings(settings: Settings) -> Provider:
    """Build the configured provider. Raises for unknown names."""
    return create_provider(settings.provider, settings.model)


class BrainSession:
    """One brain per connection: the live planner loop."""

    def __init__(
        self,
        provider: Provider,
        gate: SafetyGate | None = None,
        config: PlannerConfig | None = None,
        provider_factory: Callable[[str, str | None], Provider] | None = None,
    ) -> None:
        self.provider = provider
        self.gate = gate or SafetyGate()
        self.config = config or PlannerConfig()
        self.provider_factory = provider_factory
        self.provider_name: str = getattr(provider, "name", "unknown")
        self.model: str = getattr(provider, "model", "unknown")
        self.runner: TaskRunner | None = None
        self.mode: str = "act"
        self.latest_frame: dict[str, Any] | None = None
        self.muted = False
        self._seen_session: str | None = None

    # ---------- handler entry ----------

    async def handle(self, session: Session, msg: dict[str, Any]) -> list[dict[str, Any]]:
        reply_to = msg["id"]
        payload = msg.get("payload", {})
        mtype = msg["type"]

        # First message of a connection: adopt the mode the client announced.
        if self._seen_session != session.session_id:
            self._seen_session = session.session_id
            self.mode = session.mode

        outs: list[tuple[str, dict[str, Any]]] = []
        match mtype:
            case "hello":
                # Auth already happened in the server; a second hello is just noise.
                return []
            case "transcript":
                if payload.get("is_final"):
                    outs = self._start_task(payload["text"])
            case "frame":
                self.latest_frame = payload
                if self.runner is not None:
                    outs = await self.runner.on_frame(payload)
            case "action_result":
                if self.runner is not None:
                    outs = self.runner.on_action_result(payload)
            case "confirm_response":
                if self.runner is not None:
                    outs = await self.runner.on_confirm_response(payload["confirm_id"], payload["decision"])
            case "stop":
                outs = self._on_stop(payload.get("reason", "user_stop"), payload.get("detail"))
            case "status":
                outs = self._on_settings(payload)
            case "audio_chunk":
                # Voice lands later; acknowledge so the client can pace itself.
                outs = [("status", {"state": "listening", "detail": "voice input is not enabled yet"})]
            case other:
                outs = [("error", {"code": "unsupported", "message": f"no handler for {other}", "retryable": False})]

        return [build(t, p, reply_to=reply_to) for t, p in outs]

    # ---------- task lifecycle ----------

    def _start_task(self, task_text: str) -> list[tuple[str, dict[str, Any]]]:
        text = task_text.strip()
        if not text:
            return [("status", {"state": "idle", "detail": "no speech detected"})]
        outs: list[tuple[str, dict[str, Any]]] = []
        if self.runner is not None and self.runner.active:
            # A new spoken task supersedes the running one.
            outs = self.runner.stop("user_stop", "superseded by a new task")
        self.runner = TaskRunner(
            self.provider,
            self.gate,
            self.config,
            mode=self.mode,
        )
        return outs + self.runner.start(text)

    def _on_stop(self, reason: str, detail: str | None) -> list[tuple[str, dict[str, Any]]]:
        if self.runner is None or not self.runner.active:
            return [("status", {"state": "stopped", "detail": f"nothing to stop ({reason})"})]
        if reason in {"kill_switch", "user_stop"}:
            return self.runner.stop(reason, detail or "stopped by the user")
        return self.runner.stop(reason, detail)

    def _on_settings(self, payload: dict[str, Any]) -> list[tuple[str, dict[str, Any]]]:
        settings = payload.get("set")
        if not isinstance(settings, dict):
            return [("status", {"state": "idle"})]
        notes: list[str] = []
        if "mode" in settings:
            self.mode = settings["mode"]
            if self.runner is not None:
                self.runner.mode = self.mode
            notes.append(f"mode {self.mode}")
        if "mute_voice" in settings:
            self.muted = bool(settings["mute_voice"])
            notes.append("voice muted" if self.muted else "voice on")
        if "provider" in settings or "model" in settings:
            name = settings.get("provider") or self.provider_name
            requested_model = settings.get("model")
            model = requested_model.strip() or None if isinstance(requested_model, str) else None
            if "model" not in settings and name == self.provider_name:
                model = self.model
            if self.provider_factory is None:
                notes.append("provider change ignored (no factory)")
            else:
                try:
                    self.provider = self.provider_factory(name, model)
                except ValueError as exc:
                    return [("error", {"code": "unsupported", "message": str(exc), "retryable": False})]
                self.provider_name = name
                self.model = model or getattr(self.provider, "model", None) or self.model
                if self.runner is not None:
                    self.runner.provider = self.provider
                notes.append(f"provider {name}/{self.model}")
        summary = "settings updated: " + ", ".join(notes) if notes else "settings updated"
        return [("status", {"state": "idle", "detail": summary[:200]})]


async def serve(settings: Settings | None = None) -> None:
    """Run the brain as a standalone process (entry point for skyfall-brain)."""
    from .server import amain

    s = settings or Settings.from_env()
    provider = provider_from_settings(s)
    brain = BrainSession(
        provider,
        config=s.planner_config(),
        provider_factory=lambda name, model: create_provider(name, model),
    )
    from .protocol import Limits

    cfg = s.planner_config()
    await amain(
        brain.handle,
        provider_info={"name": s.provider, "model": s.model, "vision": True},
        limits=Limits(
            max_steps=cfg.max_steps,
            step_timeout_ms=cfg.step_timeout_ms,
            task_timeout_ms=cfg.task_timeout_ms,
            unchanged_frames_limit=cfg.unchanged_frames_limit,
        ),
    )


def main() -> None:
    import asyncio
    import logging
    import sys

    logging.basicConfig(level=logging.INFO, stream=sys.stderr, format="%(levelname)s %(name)s: %(message)s")
    asyncio.run(serve())


if __name__ == "__main__":
    main()
