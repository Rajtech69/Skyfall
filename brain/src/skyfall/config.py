"""Brain settings, read from the environment with safe defaults.

Secrets are NOT here: API keys live in Windows Credential Manager (see
credentials.py). These are behaviour settings only.
"""

from __future__ import annotations

import os
from dataclasses import dataclass

from .tasks import PlannerConfig


@dataclass(slots=True)
class Settings:
    provider: str = "gemini"
    model: str = "gemini-2.5-flash"
    max_steps: int = 50
    step_timeout_ms: int = 30_000
    task_timeout_ms: int = 600_000
    unchanged_frames_limit: int = 3
    confirm_timeout_ms: int = 30_000

    def planner_config(self) -> PlannerConfig:
        return PlannerConfig(
            max_steps=self.max_steps,
            step_timeout_ms=self.step_timeout_ms,
            task_timeout_ms=self.task_timeout_ms,
            unchanged_frames_limit=self.unchanged_frames_limit,
            confirm_timeout_ms=self.confirm_timeout_ms,
        )

    @classmethod
    def from_env(cls, env: dict[str, str] | None = None) -> Settings:
        e = os.environ if env is None else env
        s = cls()
        if v := e.get("SKYFALL_PROVIDER"):
            s.provider = v
        if v := e.get("SKYFALL_MODEL"):
            s.model = v
        if v := e.get("SKYFALL_MAX_STEPS"):
            s.max_steps = int(v)
        if v := e.get("SKYFALL_STEP_TIMEOUT_MS"):
            s.step_timeout_ms = int(v)
        if v := e.get("SKYFALL_TASK_TIMEOUT_MS"):
            s.task_timeout_ms = int(v)
        return s
