"""OpenAI-compatible adapters: OpenAI, OpenRouter and LM Studio.

All three speak the /chat/completions shape; only the base URL, key source
and default model differ. Request building and response parsing are pure
functions, unit-tested without network access.
"""

from __future__ import annotations

from typing import Any

from ..credentials import get_api_key
from .base import Decision, ProviderError, TaskContext, parse_decision
from .gemini import SYSTEM_RULES
from .transport import post_json

OPENAI_BASE = "https://api.openai.com/v1"
OPENROUTER_BASE = "https://openrouter.ai/api/v1"
GROQ_BASE = "https://api.groq.com/openai/v1"
LMSTUDIO_BASE = "http://127.0.0.1:1234/v1"  # loopback only: local server


def build_request_body(ctx: TaskContext, *, model: str) -> dict[str, Any]:
    """Chat-completions body with the prompt text and the screenshot."""
    image = ctx.frame.get("image", {})
    mime = "image/png" if image.get("format") == "png" else "image/jpeg"
    data_url = f"data:{mime};base64,{image.get('data_b64', '')}"
    from .gemini import build_prompt

    return {
        "model": model,
        "messages": [
            {"role": "system", "content": SYSTEM_RULES},
            {
                "role": "user",
                "content": [
                    {"type": "text", "text": build_prompt(ctx)},
                    {"type": "image_url", "image_url": {"url": data_url}},
                ],
            },
        ],
        "temperature": 0.2,
        "max_tokens": 1024,
        "response_format": {"type": "json_object"},
    }


def parse_response_body(body: dict[str, Any]) -> str:
    """Extract the assistant text from a chat-completions response."""
    try:
        content = body["choices"][0]["message"]["content"]
        if isinstance(content, list):  # some providers return content parts
            content = "".join(p.get("text", "") for p in content if isinstance(p, dict))
        text = str(content).strip()
    except (KeyError, IndexError, TypeError) as exc:
        raise ProviderError(f"unexpected chat-completions response: {str(body)[:300]}", retryable=True) from exc
    if not text:
        raise ProviderError("provider returned an empty response", retryable=True)
    return text


def parse_openai_decision(body: dict[str, Any]) -> Decision:
    return parse_decision(parse_response_body(body))


class OpenAICompatibleProvider:
    """Base for every /chat/completions provider."""

    name = "openai"
    vision = True
    base_url = OPENAI_BASE
    key_name = "openai"
    default_model = "gpt-4o-mini"
    requires_key = True

    def __init__(self, model: str | None = None, api_key: str | None = None) -> None:
        self.model = model or self.default_model
        self._api_key = api_key

    def _key(self) -> str:
        key = self._api_key or get_api_key(self.key_name)
        if not key and self.requires_key:
            raise ProviderError(
                f"no {self.name} API key: set the env var or store one in Windows Credential Manager",
                retryable=False,
            )
        return key or ""

    async def decide(self, ctx: TaskContext) -> Decision:
        body = build_request_body(ctx, model=self.model)
        headers = {"content-type": "application/json"}
        if self.requires_key:
            headers["authorization"] = f"Bearer {self._key()}"
        if self.name == "openrouter":
            headers["x-title"] = "Skyfall"
        resp = await post_json(f"{self.base_url}/chat/completions", body, headers=headers)
        return parse_openai_decision(resp)


class OpenAIProvider(OpenAICompatibleProvider):
    name = "openai"
    base_url = OPENAI_BASE
    key_name = "openai"
    default_model = "gpt-4o-mini"


class OpenRouterProvider(OpenAICompatibleProvider):
    name = "openrouter"
    base_url = OPENROUTER_BASE
    key_name = "openrouter"
    default_model = "deepseek/deepseek-v4.1-flash-1214"


class GroqProvider(OpenAICompatibleProvider):
    name = "groq"
    base_url = GROQ_BASE
    key_name = "groq"
    default_model = "llama-3.3-70b-versatile"


class LmStudioProvider(OpenAICompatibleProvider):
    """LM Studio: local, loopback, no key required."""

    name = "lmstudio"
    base_url = LMSTUDIO_BASE
    key_name = "lmstudio"
    default_model = "local-model"
    requires_key = False
