"""Anthropic adapter (Messages API via httpx)."""

from __future__ import annotations

from typing import Any

from ..credentials import get_api_key
from .base import Decision, ProviderError, TaskContext, parse_decision
from .gemini import SYSTEM_RULES, build_prompt
from .transport import post_json

ANTHROPIC_BASE = "https://api.anthropic.com/v1"
ANTHROPIC_VERSION = "2023-06-01"
DEFAULT_MODEL = "claude-sonnet-4-5"


def build_request_body(ctx: TaskContext, *, model: str = DEFAULT_MODEL) -> dict[str, Any]:
    image = ctx.frame.get("image", {})
    mime = "image/png" if image.get("format") == "png" else "image/jpeg"
    return {
        "model": model,
        "max_tokens": 1024,
        "temperature": 0.2,
        "system": SYSTEM_RULES,
        "messages": [
            {
                "role": "user",
                "content": [
                    {
                        "type": "image",
                        "source": {
                            "type": "base64",
                            "media_type": mime,
                            "data": image.get("data_b64", ""),
                        },
                    },
                    {"type": "text", "text": build_prompt(ctx)},
                ],
            }
        ],
    }


def parse_response_body(body: dict[str, Any]) -> str:
    try:
        parts = body["content"]
        text = "".join(p.get("text", "") for p in parts if isinstance(p, dict) and p.get("type") == "text").strip()
    except (KeyError, TypeError) as exc:
        raise ProviderError(f"unexpected Anthropic response: {str(body)[:300]}", retryable=True) from exc
    if not text:
        raise ProviderError("Anthropic returned an empty response", retryable=True)
    return text


def parse_anthropic_decision(body: dict[str, Any]) -> Decision:
    return parse_decision(parse_response_body(body))


class AnthropicProvider:
    name = "anthropic"
    vision = True

    def __init__(self, model: str = DEFAULT_MODEL, api_key: str | None = None) -> None:
        self.model = model
        self._api_key = api_key

    def _key(self) -> str:
        key = self._api_key or get_api_key("anthropic")
        if not key:
            raise ProviderError(
                "no Anthropic API key: set ANTHROPIC_API_KEY or store one in Windows Credential Manager",
                retryable=False,
            )
        return key

    async def decide(self, ctx: TaskContext) -> Decision:
        body = build_request_body(ctx, model=self.model)
        headers = {
            "x-api-key": self._key(),
            "anthropic-version": ANTHROPIC_VERSION,
            "content-type": "application/json",
        }
        resp = await post_json(f"{ANTHROPIC_BASE}/messages", body, headers=headers)
        return parse_anthropic_decision(resp)
