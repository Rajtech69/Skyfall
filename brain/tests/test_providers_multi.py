"""Multi-provider tests: OpenAI-compatible family, Anthropic, Ollama, factory."""

from __future__ import annotations

import pytest

from skyfall.providers import PROVIDER_NAMES, ProviderError, create_provider
from skyfall.providers.anthropic import (
    build_request_body as anthropic_body,
)
from skyfall.providers.anthropic import (
    parse_anthropic_decision,
)
from skyfall.providers.anthropic import (
    parse_response_body as anthropic_text,
)
from skyfall.providers.gemini import DEFAULT_MODEL as GEMINI_DEFAULT
from skyfall.providers.ollama import (
    OllamaProvider,
    parse_ollama_decision,
)
from skyfall.providers.ollama import (
    build_request_body as ollama_body,
)
from skyfall.providers.openai import (
    LmStudioProvider,
    OpenAIProvider,
    OpenRouterProvider,
    parse_openai_decision,
)
from skyfall.providers.openai import (
    build_request_body as openai_body,
)
from skyfall.providers.openai import (
    parse_response_body as openai_text,
)
from skyfall.tasks import TaskContext

FRAME = {
    "frame_id": "b1b2c3d4-e5f6-4a7b-8c9d-0e1f2a3b4c5d",
    "origin": {"x": 0, "y": 0},
    "size_px": {"w": 1920, "h": 1080},
    "scale": 1.0,
    "image": {"format": "png", "width_px": 1280, "height_px": 720, "data_b64": "iVBORw0KGgo="},
    "uia": None,
}


def ctx() -> TaskContext:
    return TaskContext(task="turn on dark mode", frame=FRAME, history=[], plan=[], step=0, max_steps=50)


DECISION = '{"explanation": "e", "action": {"kind": "wait", "ms": 100}}'

# ---------- OpenAI-compatible family ----------


def test_openai_body_shape() -> None:
    body = openai_body(ctx(), model="gpt-4o-mini")
    assert body["model"] == "gpt-4o-mini"
    assert body["messages"][0]["role"] == "system"
    user = body["messages"][1]["content"]
    assert user[0]["type"] == "text"
    assert user[1]["type"] == "image_url"
    assert user[1]["image_url"]["url"].startswith("data:image/png;base64,")
    assert body["response_format"] == {"type": "json_object"}


def test_openai_parse() -> None:
    body = {"choices": [{"message": {"content": DECISION}}]}
    assert parse_openai_decision(body).action == {"kind": "wait", "ms": 100}


def test_openai_parse_content_parts() -> None:
    body = {"choices": [{"message": {"content": [{"text": DECISION}]}}]}
    assert openai_text(body) == DECISION


@pytest.mark.parametrize("body", [{}, {"choices": []}, {"choices": [{}]}, {"choices": [{"message": {"content": ""}}]}])
def test_openai_parse_rejects_bad(body: dict) -> None:
    with pytest.raises(ProviderError):
        parse_openai_decision(body)


def test_openrouter_and_lmstudio_share_shape() -> None:
    orp = OpenRouterProvider()
    assert orp.name == "openrouter"
    assert "openrouter.ai" in orp.base_url
    lm = LmStudioProvider()
    assert lm.name == "lmstudio"
    assert not lm.requires_key
    assert "127.0.0.1" in lm.base_url  # loopback only


def test_openai_requires_key(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.delenv("OPENAI_API_KEY", raising=False)
    p = OpenAIProvider(api_key=None)
    with pytest.raises(ProviderError) as exc:
        p._key()
    assert not exc.value.retryable


# ---------- Anthropic ----------


def test_anthropic_body_shape() -> None:
    body = anthropic_body(ctx(), model="claude-sonnet-4-5")
    assert body["model"] == "claude-sonnet-4-5"
    assert "system" in body
    content = body["messages"][0]["content"]
    assert content[0]["type"] == "image"
    assert content[0]["source"]["type"] == "base64"
    assert content[0]["source"]["media_type"] == "image/png"
    assert content[1]["type"] == "text"


def test_anthropic_parse() -> None:
    body = {"content": [{"type": "text", "text": DECISION}]}
    assert parse_anthropic_decision(body).explanation == "e"
    assert anthropic_text(body) == DECISION


@pytest.mark.parametrize("body", [{}, {"content": []}, {"content": [{"type": "text", "text": ""}]}])
def test_anthropic_parse_rejects_bad(body: dict) -> None:
    with pytest.raises(ProviderError):
        parse_anthropic_decision(body)


# ---------- Ollama ----------


def test_ollama_body_shape() -> None:
    body = ollama_body(ctx(), model="llava")
    assert body["model"] == "llava"
    assert body["stream"] is False
    assert body["format"] == "json"
    user = body["messages"][1]
    assert user["images"] == ["iVBORw0KGgo="]
    assert body["messages"][0]["role"] == "system"


def test_ollama_parse() -> None:
    body = {"message": {"content": DECISION}}
    assert parse_ollama_decision(body).action == {"kind": "wait", "ms": 100}


@pytest.mark.parametrize("body", [{}, {"message": {}}, {"message": {"content": ""}}])
def test_ollama_parse_rejects_bad(body: dict) -> None:
    with pytest.raises(ProviderError):
        parse_ollama_decision(body)


def test_ollama_is_loopback() -> None:
    assert OllamaProvider().base_url == "http://127.0.0.1:11434"


# ---------- factory ----------


def test_all_provider_names_resolve() -> None:
    assert set(PROVIDER_NAMES) == {"gemini", "openai", "anthropic", "openrouter", "groq", "ollama", "lmstudio"}
    for name in PROVIDER_NAMES:
        p = create_provider(name, "some-model")
        assert p.name == name
        assert p.model == "some-model"


def test_factory_defaults() -> None:
    assert create_provider("gemini").model == GEMINI_DEFAULT
    assert create_provider("ollama").model == "llava"


def test_factory_rejects_unknown() -> None:
    with pytest.raises(ValueError):
        create_provider("nope")
