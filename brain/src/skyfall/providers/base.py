"""Provider adapters: the model-facing half of the brain.

A provider turns (task, frame, history, plan) into exactly one Decision --
one action at a time, never a batch. The planner owns the loop; providers
own the model conversation.

The decision wire format (what every provider must return) is::

    {
      "explanation": "one sentence shown on the overlay",
      "say": "optional spoken/written reply" | null,
      "done": false,
      "plan": [{"id": "s1", "title": "...", "status": "pending"}],   // optional
      "action": {"kind": "click", "x": 10, "y": 20}                   // null if done
    }

Adapters translate provider-specific responses into this shape.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any, Protocol, runtime_checkable


class ProviderError(Exception):
    """The provider could not produce a decision (network, API, bad output)."""

    def __init__(self, message: str, *, retryable: bool = True) -> None:
        super().__init__(message)
        self.retryable = retryable


@dataclass(slots=True)
class Step:
    id: str
    title: str
    status: str = "pending"  # pending | active | done | failed | skipped

    def to_protocol(self) -> dict[str, str]:
        return {"id": self.id, "title": self.title, "status": self.status}


@dataclass(slots=True)
class HistoryEntry:
    action: dict[str, Any]
    ok: bool
    detail: str = ""
    screen_changed: bool | None = None


@dataclass(slots=True)
class TaskContext:
    """Everything the model gets to see for one decision."""

    task: str
    frame: dict[str, Any]
    history: list[HistoryEntry] = field(default_factory=list)
    plan: list[Step] = field(default_factory=list)
    step: int = 0
    max_steps: int = 50


@dataclass(slots=True)
class Decision:
    explanation: str
    action: dict[str, Any] | None = None
    say: str | None = None
    done: bool = False
    plan: list[Step] | None = None


@runtime_checkable
class Provider(Protocol):
    name: str
    model: str
    vision: bool

    async def decide(self, ctx: TaskContext) -> Decision:  # pragma: no cover - protocol
        ...


def parse_decision(raw: str) -> Decision:
    """Parse the strict JSON decision format shared by all providers.

    Tolerates a markdown code fence or leading prose around the JSON object;
    raises ProviderError on anything else.
    """
    import json

    text = raw.strip()
    if text.startswith("```"):
        # strip the first fence line and trailing fence
        first_nl = text.find("\n")
        text = text[first_nl + 1 :] if first_nl >= 0 else text
        if text.rstrip().endswith("```"):
            text = text.rstrip()[:-3]
    start = text.find("{")
    end = text.rfind("}")
    if start < 0 or end <= start:
        raise ProviderError(f"provider output contains no JSON object: {raw[:200]!r}", retryable=True)
    try:
        obj = json.loads(text[start : end + 1])
    except json.JSONDecodeError as exc:
        raise ProviderError(f"provider output is not valid JSON: {exc}", retryable=True) from exc

    if not isinstance(obj, dict):
        raise ProviderError("provider decision must be a JSON object", retryable=True)
    explanation = obj.get("explanation")
    if not isinstance(explanation, str) or not explanation:
        raise ProviderError("decision is missing a non-empty 'explanation'", retryable=True)
    action = obj.get("action")
    done = bool(obj.get("done", False))
    if action is None and not done:
        raise ProviderError("decision has neither an action nor done=true", retryable=True)
    if action is not None and not isinstance(action, dict):
        raise ProviderError("decision 'action' must be an object", retryable=True)
    say = obj.get("say")
    if say is not None and not isinstance(say, str):
        raise ProviderError("decision 'say' must be a string or null", retryable=True)
    plan_raw = obj.get("plan")
    plan: list[Step] | None = None
    if isinstance(plan_raw, list):
        plan = []
        for item in plan_raw:
            if isinstance(item, dict) and isinstance(item.get("id"), str) and isinstance(item.get("title"), str):
                status = item.get("status", "pending")
                if status not in {"pending", "active", "done", "failed", "skipped"}:
                    status = "pending"
                plan.append(Step(id=item["id"], title=item["title"], status=status))
    return Decision(explanation=explanation, action=action, say=say, done=done, plan=plan)
