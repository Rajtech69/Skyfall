"""Gemini fallback wrapper: fast recovery from 503s and slow thinking models."""

from __future__ import annotations

import asyncio

import pytest

from skyfall.providers import Decision, ProviderError, TaskContext
from skyfall.providers.factory import create_provider
from skyfall.providers.fallback import GeminiFallbackProvider, attempt_timeout


class FakeProvider:
    def __init__(self, model: str, behavior: object) -> None:
        self.model = model
        self.behavior = behavior
        self.calls = 0

    async def decide(self, ctx: TaskContext) -> Decision:
        self.calls += 1
        if isinstance(self.behavior, BaseException):
            raise self.behavior
        if self.behavior == "sleep":
            await asyncio.sleep(10)
        return Decision(explanation=f"answer from {self.model}", done=True)


class FakeWrapper(GeminiFallbackProvider):
    """Wrapper whose providers are in-memory fakes."""

    def __init__(self, behaviors: dict[str, object], **kw: object) -> None:
        super().__init__(model=next(iter(behaviors)), fallback_models=list(behaviors)[1:], **kw)  # type: ignore[arg-type]
        self.created: dict[str, FakeProvider] = {
            model: FakeProvider(model, behavior) for model, behavior in behaviors.items()
        }

    def _make_provider(self, model: str, timeout: float) -> FakeProvider:  # type: ignore[override]
        return self.created[model]


def ctx() -> TaskContext:
    return TaskContext(task="open chrome", frame={"image": {}}, history=[], plan=[], step=0, max_steps=50)


def fast_timeouts(model: str, index: int) -> float:
    return 0.05


@pytest.mark.asyncio
async def test_falls_back_on_503() -> None:
    wrapper = FakeWrapper(
        {
            "gemini-3.8-flash": ProviderError("Gemini HTTP 503: high demand", retryable=True),
            "gemini-2.5-flash": None,
        },
        timeout_for=lambda model, index: 1.0,
    )
    decision = await wrapper.decide(ctx())

    assert decision.done is True
    assert decision.explanation == "answer from gemini-2.5-flash"
    assert wrapper.model == "gemini-2.5-flash"
    assert wrapper.created["gemini-3.8-flash"].calls == 1
    assert wrapper.created["gemini-2.5-flash"].calls == 1


@pytest.mark.asyncio
async def test_falls_back_on_timeout() -> None:
    wrapper = FakeWrapper(
        {"gemini-3.8-flash": "sleep", "gemini-2.5-flash": None},
        timeout_for=fast_timeouts,
    )
    decision = await wrapper.decide(ctx())

    assert decision.explanation == "answer from gemini-2.5-flash"
    assert wrapper.model == "gemini-2.5-flash"


@pytest.mark.asyncio
async def test_all_models_fail_with_clear_non_retryable_error() -> None:
    wrapper = FakeWrapper(
        {
            "gemini-3.8-flash": ProviderError("Gemini HTTP 503: high demand", retryable=True),
            "gemini-2.5-flash": ProviderError("Gemini HTTP 503: high demand", retryable=True),
        },
        timeout_for=lambda model, index: 1.0,
    )
    with pytest.raises(ProviderError) as info:
        await wrapper.decide(ctx())

    message = str(info.value)
    assert info.value.retryable is False
    assert "Gemini is unavailable" in message
    assert "gemini-3.8-flash" in message
    assert "gemini-2.5-flash" in message
    assert "Pick another model" in message


@pytest.mark.asyncio
async def test_remembers_the_model_that_worked() -> None:
    wrapper = FakeWrapper(
        {
            "gemini-3.8-flash": ProviderError("Gemini HTTP 503: high demand", retryable=True),
            "gemini-2.5-flash": None,
        },
        timeout_for=lambda model, index: 1.0,
    )
    await wrapper.decide(ctx())
    await wrapper.decide(ctx())

    # Second call goes straight to the working model; the overloaded default
    # is not tried again.
    assert wrapper.created["gemini-3.8-flash"].calls == 1
    assert wrapper.created["gemini-2.5-flash"].calls == 2


@pytest.mark.asyncio
async def test_fatal_auth_error_is_reported_immediately() -> None:
    wrapper = FakeWrapper(
        {
            "gemini-3.8-flash": ProviderError("Gemini HTTP 403: API key not valid", retryable=False),
            "gemini-2.5-flash": None,
        },
        timeout_for=lambda model, index: 1.0,
    )
    with pytest.raises(ProviderError) as info:
        await wrapper.decide(ctx())

    assert "403" in str(info.value)
    assert wrapper.created["gemini-3.8-flash"].calls == 1
    assert wrapper.created["gemini-2.5-flash"].calls == 0


@pytest.mark.asyncio
async def test_missing_model_falls_back() -> None:
    wrapper = FakeWrapper(
        {
            "gemini-3.8-flash": ProviderError("Gemini HTTP 404: model not found", retryable=False),
            "gemini-2.5-flash": None,
        },
        timeout_for=lambda model, index: 1.0,
    )
    decision = await wrapper.decide(ctx())

    assert decision.explanation == "answer from gemini-2.5-flash"
    assert wrapper.model == "gemini-2.5-flash"


def test_attempt_timeout_caps_first_thinking_attempt() -> None:
    assert attempt_timeout("gemini-3.8-flash", 0) == 25.0
    assert attempt_timeout("gemini-3.8-flash", 1) == 45.0
    assert attempt_timeout("gemini-2.5-flash", 0) == 30.0


@pytest.mark.asyncio
async def test_slow_primary_is_hedged_with_fast_fallback(monkeypatch: pytest.MonkeyPatch) -> None:
    import skyfall.providers.fallback as fallback_module

    monkeypatch.setattr(fallback_module, "HEDGE_DELAY_S", 0.01)
    wrapper = FakeWrapper(
        {"gemini-3.8-flash": "sleep", "gemini-2.5-flash": None},
        timeout_for=lambda model, index: 5.0,
    )
    loop = asyncio.get_running_loop()
    started = loop.time()
    decision = await wrapper.decide(ctx())

    assert decision.explanation == "answer from gemini-2.5-flash"
    assert loop.time() - started < 1.0
    assert wrapper.model == "gemini-2.5-flash"


def test_request_disables_thinking_for_flash_models() -> None:
    from skyfall.providers.gemini import build_request_body

    body = build_request_body(ctx())
    assert body["generationConfig"]["thinkingConfig"] == {"thinkingBudget": 0}
    body = build_request_body(ctx(), model="gemini-2.5-pro")
    assert "thinkingConfig" not in body["generationConfig"]


def test_factory_wraps_gemini_with_fallback() -> None:
    provider = create_provider("gemini")
    assert isinstance(provider, GeminiFallbackProvider)
    assert provider.model == "gemini-2.5-flash"
