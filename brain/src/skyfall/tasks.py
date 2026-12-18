"""The task state machine: one task, one action at a time, hard limits.

`TaskRunner` is pure logic -- no network, no clock of its own (the clock is
injected) -- so every safety behaviour is unit-testable:

  * max steps per task
  * task timeout and per-step timeout
  * "screen did not change" detection
  * the confirmation flow for risky actions
  * the kill switch, which cancels everything immediately
  * prompt-injection immunity: only `start()` can set the task text; frames
    and model output never mutate it.

Outbound messages are returned as ``(type, payload)`` tuples; the planner
wraps them into protocol envelopes.
"""

from __future__ import annotations

import time
import uuid
from collections.abc import Callable
from dataclasses import dataclass
from typing import Any

from .providers.base import Decision, HistoryEntry, Provider, ProviderError, Step, TaskContext
from .safety import GateContext, SafetyClass, SafetyGate, Verdict

#: (message type, payload) pairs, ready for protocol.build().
Out = tuple[str, dict[str, Any]]

#: How many times the planner may re-ask the model on the same frame after a
#: refused/blocked/denied decision before giving up on the task.
MAX_REPLAN_ATTEMPTS = 3


@dataclass(slots=True)
class PlannerConfig:
    max_steps: int = 50
    step_timeout_ms: int = 30_000
    task_timeout_ms: int = 600_000
    unchanged_frames_limit: int = 3
    confirm_timeout_ms: int = 30_000

    def limits_payload(self) -> dict[str, int]:
        return {
            "max_steps": self.max_steps,
            "step_timeout_ms": self.step_timeout_ms,
            "task_timeout_ms": self.task_timeout_ms,
            "unchanged_frames_limit": self.unchanged_frames_limit,
        }


def context_from_frame(frame: dict[str, Any]) -> GateContext:
    """Derive gate context from what the client reported about the screen.

    Heuristic and deliberately one-sided: flags can only ever *raise* the
    caution level. On-screen text is untrusted, so a malicious page that
    fakes "User Account Control" can at worst make Skyfall refuse or ask --
    never make it act more boldly.
    """
    ctx = GateContext()
    uia = frame.get("uia") or {}

    def walk(node: dict[str, Any]) -> None:
        name = str(node.get("name", "")).lower()
        role = str(node.get("role", "")).lower()
        blob = f"{name} {role}"
        focused = bool(node.get("focused"))
        if focused and ("password" in blob or role == "passwordfield"):
            ctx.password_field_focused = True
        if "user account control" in blob or role == "uac":
            ctx.uac_visible = True
        if any(t in blob for t in ("administrator", "elevated", "run as admin")):
            ctx.elevated_window = True
        if any(t in blob for t in ("terminal", "command prompt", "powershell", "cmd.exe", "windows terminal")):
            ctx.terminal_focused = True
        if any(t in blob for t in ("outlook", "mail", "slack", "teams", "discord", "whatsapp", "messenger")):
            ctx.messaging_ui = True
        if any(t in blob for t in ("checkout", "payment", "pay now", "place order")):
            ctx.checkout_page = True
        if any(t in blob for t in ("windows settings", "control panel", "settings")):
            ctx.settings_app = True
        if any(t in blob for t in ("windows security", "defender", "firewall", "virus")):
            ctx.security_settings = True
        if any(t in blob for t in ("setup", "installer", "install ")):
            ctx.installer_visible = True
        if any(t in blob for t in ("chrome", "edge", "firefox", "brave")):
            ctx.browser_focused = True
        if role in ("list", "listitem", "tree") and focused:
            ctx.file_selection = True
        for child in node.get("children") or []:
            walk(child)

    if uia:
        walk(uia)
    return ctx


@dataclass(slots=True)
class _PendingConfirm:
    confirm_id: str
    action: dict[str, Any]
    verdict: Verdict
    explanation: str
    say: str | None
    plan: list[Step] | None


class TaskRunner:
    """One task's lifecycle. Create per task; feed events; collect Out."""

    def __init__(
        self,
        provider: Provider,
        gate: SafetyGate,
        config: PlannerConfig | None = None,
        clock: Callable[[], float] = time.monotonic,
        mode: str = "act",
    ) -> None:
        self.provider = provider
        self.gate = gate
        self.config = config or PlannerConfig()
        self._clock = clock
        #: "act" or "guide"; guide never injects input, only overlay actions.
        self.mode = mode

        self.task: str | None = None
        self.plan: list[Step] = []
        self.history: list[HistoryEntry] = []
        self.step = 0
        self.stopped = False

        self.latest_frame: dict[str, Any] | None = None
        self._started_at: float | None = None
        self._action_sent_at: float | None = None
        self._awaiting_result = False
        self._pending: _PendingConfirm | None = None
        self._unchanged = 0
        self._in_flight_action: dict[str, Any] | None = None

    # ---------- lifecycle ----------

    @property
    def active(self) -> bool:
        return self.task is not None and not self.stopped

    @property
    def awaiting_result(self) -> bool:
        return self._awaiting_result

    def start(self, task: str) -> list[Out]:
        """Begin a new task. The ONLY way the task text ever changes."""
        self.task = task
        self.plan = []
        self.history = []
        self.step = 0
        self.stopped = False
        self._started_at = self._clock()
        self._action_sent_at = None
        self._awaiting_result = False
        self._pending = None
        self._unchanged = 0
        self._in_flight_action = None
        return [("status", {"state": "thinking", "detail": task[:120]})]

    def stop(self, reason: str, detail: str | None = None, say: str | None = None) -> list[Out]:
        """Kill switch / user stop / limit reached: nothing executes after this."""
        self.stopped = True
        self._awaiting_result = False
        self._pending = None
        self._in_flight_action = None
        payload: dict[str, Any] = {"reason": reason}
        if detail:
            payload["detail"] = detail[:300]
        if say and say.strip():
            payload["say"] = say.strip()[:1000]
        state = "done" if reason == "task_done" else "stopped"
        return [("stop", payload), ("status", {"state": state, "detail": reason})]

    # ---------- limits ----------

    def _check_limits(self) -> list[Out]:
        now = self._clock()
        if self._started_at is not None and (now - self._started_at) * 1000 > self.config.task_timeout_ms:
            return self.stop("task_timeout", f"{self.config.task_timeout_ms} ms budget used")
        if (
            self._awaiting_result
            and self._action_sent_at is not None
            and (now - self._action_sent_at) * 1000 > self.config.step_timeout_ms
        ):
            return self.stop("step_timeout", "no action_result within the step budget")
        if self.step >= self.config.max_steps:
            return self.stop("max_steps", f"{self.config.max_steps} steps used")
        return []

    # ---------- events ----------

    async def on_frame(self, frame: dict[str, Any]) -> list[Out]:
        """A fresh screenshot arrived: decide the next step (if idle)."""
        if not self.active:
            return []
        self.latest_frame = frame
        out = self._check_limits()
        if out:
            return out
        if self._awaiting_result:
            # One action at a time: the previous result hasn't arrived yet.
            return []
        if self._pending is not None:
            return []  # waiting for the user's confirmation
        return await self._decide_loop(frame)

    async def _decide_loop(self, frame: dict[str, Any]) -> list[Out]:
        """Ask the model for a decision, re-asking on the same frame if the
        proposed action is refused (blocked, guide-mode, denied) so the task
        never stalls waiting for a frame the client will not send."""
        out: list[Out] = []
        attempts = 0
        while True:
            limits = self._check_limits()
            if limits:
                out.extend(limits)
                return out
            ctx = TaskContext(
                task=self.task or "",
                frame=frame,
                history=self.history,
                plan=self.plan,
                step=self.step,
                max_steps=self.config.max_steps,
            )
            try:
                decision = await self.provider.decide(ctx)
            except ProviderError as exc:
                out.append(
                    ("error", {"code": "provider_error", "message": str(exc)[:500], "retryable": exc.retryable})
                )
                return out
            result, replan = self._apply_decision(decision, frame)
            out.extend(result)
            if not replan:
                return out
            attempts += 1
            if attempts >= MAX_REPLAN_ATTEMPTS:
                out.extend(self.stop("error", "planner could not choose an allowed action"))
                return out

    def _apply_decision(self, decision: Decision, frame: dict[str, Any]) -> tuple[list[Out], bool]:
        out: list[Out] = []
        if decision.plan is not None:
            self.plan = decision.plan
            out.append(
                ("plan_update", {"steps": [s.to_protocol() for s in self.plan], "summary": decision.explanation[:200]})
            )
        if decision.done or decision.action is None:
            final_say = decision.say or decision.explanation
            out.extend(self.stop("task_done", decision.explanation[:200], say=final_say))
            return out, False

        action = decision.action
        verdict = self.gate.classify(action, context_from_frame(frame))
        frame_id = frame.get("frame_id", str(uuid.uuid4()))

        # Guide mode: the brain side also refuses to inject input (the client
        # enforces it independently -- defense in depth).
        if self.mode == "guide" and action.get("kind") not in {"highlight", "point_at", "wait"}:
            self.history.append(
                HistoryEntry(action=action, ok=False, detail="guide mode: input actions are not allowed")
            )
            out.append(("status", {"state": "thinking", "detail": "Guide mode: only pointing and highlights."}))
            return out, True

        if verdict.cls is SafetyClass.BLOCKED:
            self.history.append(
                HistoryEntry(action=action, ok=False, detail=f"blocked by safety gate: {verdict.category}")
            )
            out.append(
                (
                    "status",
                    {
                        "state": "thinking",
                        "detail": f"Blocked: {verdict.category}. Trying another way.",
                    },
                )
            )
            return out, True

        if verdict.cls is SafetyClass.NEEDS_CONFIRMATION:
            confirm_id = str(uuid.uuid4())
            self._pending = _PendingConfirm(
                confirm_id=confirm_id,
                action=action,
                verdict=verdict,
                explanation=decision.explanation,
                say=decision.say,
                plan=decision.plan,
            )
            confirm_payload: dict[str, Any] = {
                "confirm_id": confirm_id,
                "action": action,
                "risk_category": verdict.category,
                "reason": decision.explanation[:280] or f"risky action: {verdict.category}",
                "timeout_ms": self.config.confirm_timeout_ms,
            }
            if decision.say and decision.say.strip():
                confirm_payload["say"] = decision.say.strip()[:1000]
            out.append(("confirm_request", confirm_payload))
            out.append(("status", {"state": "waiting_confirm", "detail": verdict.category}))
            return out, False

        self._in_flight_action = action
        out.append(self._action_request(frame_id, action, verdict, decision.explanation, decision.say))
        self._awaiting_result = True
        self._action_sent_at = self._clock()
        out.append(
            (
                "status",
                {
                    "state": "acting",
                    "detail": decision.explanation[:120],
                    "progress": {"step": self.step + 1, "max_steps": self.config.max_steps},
                },
            )
        )
        return out, False

    def _action_request(
        self,
        frame_id: str,
        action: dict[str, Any],
        verdict: Verdict,
        explanation: str,
        say: str | None,
    ) -> Out:
        payload: dict[str, Any] = {
            "frame_id": frame_id,
            "action": action,
            "explanation": explanation[:400],
            "safety": verdict.to_protocol(),
        }
        if say:
            payload["say"] = say[:1000]
        return ("action_request", payload)

    def on_action_result(self, result: dict[str, Any]) -> list[Out]:
        """The client executed (or refused) the last action."""
        if not self.active or not self._awaiting_result:
            return []
        self._awaiting_result = False
        self._action_sent_at = None
        self.step += 1
        executed_action = self._in_flight_action or {}
        self._in_flight_action = None
        ok = bool(result.get("ok"))
        screen_changed = result.get("screen_changed")
        detail = ""
        if isinstance(result.get("error"), dict):
            detail = str(result["error"].get("message", ""))[:200]
        self.history.append(
            HistoryEntry(
                action=executed_action,
                ok=ok,
                detail=detail,
                screen_changed=screen_changed if isinstance(screen_changed, bool) else None,
            )
        )
        if ok and screen_changed is False:
            self._unchanged += 1
            if self._unchanged >= self.config.unchanged_frames_limit:
                return self.stop("no_change", "the screen did not change after several actions")
        elif screen_changed is True or not ok:
            self._unchanged = 0
        out = self._check_limits()
        if out:
            return out
        if not ok:
            message = f"action failed: {detail or 'unknown'}"[:200]
            return [("status", {"state": "thinking", "detail": message})]
        return [("status", {"state": "thinking", "detail": "observing the result"})]

    async def on_confirm_response(self, confirm_id: str, decision: str) -> list[Out]:
        """The user approved, denied, or aborted a pending confirmation."""
        if not self.active or self._pending is None:
            return [("error", {"code": "unsupported", "message": "no confirmation is pending", "retryable": False})]
        pending = self._pending
        if pending.confirm_id != confirm_id:
            return [("error", {"code": "unsupported", "message": "unknown confirm_id", "retryable": False})]
        self._pending = None

        if decision == "abort_task":
            return self.stop("user_stop", "user aborted the task")
        if decision == "deny":
            self.history.append(HistoryEntry(action=pending.action, ok=False, detail="user denied the action"))
            out: list[Out] = [("status", {"state": "thinking", "detail": "Denied. Finding another way."})]
            if self.latest_frame is not None:
                out.extend(await self._decide_loop(self.latest_frame))
            return out
        # approve
        confirmed = Verdict(SafetyClass.CONFIRMED, pending.verdict.category, pending.verdict.rule_ids)
        frame_id = (self.latest_frame or {}).get("frame_id", str(uuid.uuid4()))
        self._in_flight_action = pending.action
        out = [self._action_request(frame_id, pending.action, confirmed, pending.explanation, pending.say)]
        self._awaiting_result = True
        self._action_sent_at = self._clock()
        out.append(("status", {"state": "acting", "detail": "approved: " + pending.explanation[:100]}))
        return out
