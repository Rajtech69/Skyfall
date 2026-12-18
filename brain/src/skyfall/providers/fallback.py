"""Reliability wrapper for Gemini: use a fast working model before giving up.

The selected Gemini model can be overloaded (HTTP 503) or spend a minute
"thinking" about a screenshot. A task must not sit silently at "Sending your
task" while that happens, so this wrapper:

  * gives every attempt a bounded budget (fast models 30 s, thinking models
    45 s, but only 25 s for the first thinking attempt),
  * hedges: if the selected model has not answered after a few seconds, it
    starts the fast fallback in parallel and returns whichever answers first,
  * remembers the model that last worked and tries it first next time,
  * raises one clear, non-retryable ProviderError when every model failed.

It is deliberately Gemini-only: the other providers have different catalogs
and model families, and this is where the observed stalls happen.
"""

from __future__ import annotations

import asyncio
import logging
from collections.abc import Callable

from .base import Decision, Provider, ProviderError, TaskContext
from .gemini import GeminiProvider

log = logging.getLogger("skyfall.providers.fallback")

#: Ordered candidates. The fastest verified vision model comes first; the
#: thinking models are last-resort fallbacks because they can be slow.
GEMINI_FALLBACK_MODELS = (
    "gemini-2.5-flash",
    "gemini-3.7-flash",
    "gemini-3.6-flash",
)

FAST_TIMEOUT_S = 30.0
THINKING_TIMEOUT_S = 45.0
FIRST_THINKING_TIMEOUT_S = 25.0
#: How long to wait for the selected model before starting a parallel hedge.
HEDGE_DELAY_S = 4.0


def _is_thinking(model: str) -> bool:
    """Gemini 3.x flash models reason before answering (slow, not broken)."""
    return model.startswith("gemini-3")


def _is_fatal(exc: ProviderError) -> bool:
    """Failures no other Gemini model can fix: missing or rejected API key.

    Falling back through four models on a bad key would only delay the
    obvious, actionable error message.
    """
    text = str(exc)
    return text.startswith("no Gemini API key") or "HTTP 401" in text or "HTTP 403" in text


def attempt_timeout(model: str, index: int) -> float:
    """Seconds to wait for one model. The first thinking attempt is capped
    hard so an overloaded default model cannot stall the whole task."""
    if _is_thinking(model):
        return FIRST_THINKING_TIMEOUT_S if index == 0 else THINKING_TIMEOUT_S
    return FAST_TIMEOUT_S


class GeminiFallbackProvider:
    """Provider facade that hedges and falls back across Gemini models."""

    name = "gemini"
    vision = True

    def __init__(
        self,
        model: str,
        api_key: str | None = None,
        fallback_models: tuple[str, ...] | list[str] | None = None,
        timeout_for: Callable[[str, int], float] | None = None,
    ) -> None:
        self._primary = model
        self._preferred = model
        self._model = model
        self._api_key = api_key
        self._fallbacks = [
            candidate for candidate in (fallback_models or GEMINI_FALLBACK_MODELS) if candidate and candidate != model
        ]
        self._timeout_for = timeout_for or attempt_timeout

    @property
    def model(self) -> str:
        return self._model

    def _order(self) -> list[str]:
        """Last-known-good first, then the user's choice, then the rest."""
        ordered: list[str] = []
        for candidate in (self._preferred, self._primary, *self._fallbacks):
            if candidate not in ordered:
                ordered.append(candidate)
        return ordered

    def _make_provider(self, model: str, timeout: float) -> Provider:
        # Give httpx a little more room than the wrapper budget so the
        # wrapper's asyncio.wait_for fires first and we can fall back.
        return GeminiProvider(model=model, api_key=self._api_key, timeout=timeout + 5.0)

    async def _attempt(self, model: str, index: int, ctx: TaskContext) -> Decision:
        timeout = self._timeout_for(model, index)
        provider = self._make_provider(model, timeout)
        return await asyncio.wait_for(provider.decide(ctx), timeout=timeout)

    async def decide(self, ctx: TaskContext) -> Decision:
        order = self._order()
        failures: list[str] = []
        pending: dict[asyncio.Task[Decision], str] = {}
        launched = 0

        def launch(index: int) -> None:
            nonlocal launched
            model = order[index]
            task = asyncio.create_task(self._attempt(model, index, ctx))
            pending[task] = model
            launched = index + 1

        async def cancel_pending() -> None:
            tasks = list(pending)
            pending.clear()
            for task in tasks:
                task.cancel()
            if tasks:
                await asyncio.gather(*tasks, return_exceptions=True)

        try:
            launch(0)
            while pending:
                # While nothing has failed yet, give the selected model a head
                # start; if it is still silent after HEDGE_DELAY_S, start the
                # next model in parallel and take whichever answers first.
                can_hedge = not failures and len(pending) < 2 and launched < len(order)
                done, _ = await asyncio.wait(
                    pending.keys(),
                    timeout=HEDGE_DELAY_S if can_hedge else None,
                    return_when=asyncio.FIRST_COMPLETED,
                )
                if not done:
                    launch(launched)
                    continue

                for task in done:
                    model = pending.pop(task)
                    try:
                        decision = task.result()
                    except TimeoutError:
                        timeout = self._timeout_for(model, order.index(model))
                        failures.append(f"{model} (timed out after {timeout:.0f}s)")
                        log.warning("gemini fallback: %s timed out after %.0fs", model, timeout)
                        continue
                    except ProviderError as exc:
                        if _is_fatal(exc):
                            await cancel_pending()
                            raise
                        failures.append(f"{model} ({str(exc)[:180]})")
                        log.warning("gemini fallback: %s failed: %s", model, exc)
                        continue
                    except Exception as exc:  # never let one attempt crash the loop
                        failures.append(f"{model} ({type(exc).__name__})")
                        log.warning("gemini fallback: %s crashed: %s", model, exc)
                        continue

                    # First success wins; stop any hedged request immediately.
                    await cancel_pending()
                    self._model = model
                    self._preferred = model
                    if model != self._primary:
                        log.info("gemini fallback: using %s", model)
                    return decision

                # A request failed: fill the free slot(s) right away instead of
                # waiting for another hedge delay.
                while len(pending) < 2 and launched < len(order):
                    launch(launched)
        finally:
            await cancel_pending()

        tried = "; ".join(failures) or "no model available"
        raise ProviderError(
            "Gemini is unavailable right now (" + tried[:420] + "). Pick another model in Provider & preferences.",
            retryable=False,
        )
