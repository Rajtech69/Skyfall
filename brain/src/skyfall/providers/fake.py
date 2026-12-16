"""Scripted provider for tests: replays a queue of decisions (or errors)."""

from __future__ import annotations

from typing import Any

from .base import Decision, TaskContext


class ScriptedProvider:
    """Test double: each decide() pops the next scripted item.

    Items are either a Decision or an Exception (raised on that call).
    Every received TaskContext is recorded in `calls`.
    """

    name = "scripted"
    model = "scripted"
    vision = True

    def __init__(self, script: list[Any]) -> None:
        self._script = list(script)
        self.calls: list[TaskContext] = []

    async def decide(self, ctx: TaskContext) -> Decision:
        self.calls.append(ctx)
        if not self._script:
            raise AssertionError("ScriptedProvider ran out of scripted decisions")
        item = self._script.pop(0)
        if isinstance(item, Exception):
            raise item
        assert isinstance(item, Decision), f"scripted item must be Decision or Exception, got {item!r}"
        return item
