"""Ollama adapter: fully local, loopback only (http://127.0.0.1:11434)."""

from __future__ import annotations

from typing import Any

from .base import Decision, ProviderError, TaskContext, parse_decision
from .gemini import SYSTEM_RULES, build_prompt
from .transport import post_json

OLLAMA_BASE = "http://127.0.0.1:11434"  # loopback only: local server
DEFAULT_MODEL = "llava"


def build_request_body(ctx: TaskContext, *, model: str = DEFAULT_MODEL) -> dict[str, Any]:
    image = ctx.frame.get("image", {})
    return {
        "model": model,
        "stream": False,
        "format": "json",
        "messages": [
            {"role": "system", "content": SYSTEM_RULES},
            {
                "role": "user",
                "content": build_prompt(ctx),
                # Ollama takes raw base64 images on the message.
                "images": [image.get("data_b64", "")],
            },
        ],
        "options": {"temperature": 0.2},
    }


def parse_response_body(body: dict[str, Any]) -> str:
    try:
        text = str(body["message"]["content"]).strip()
    except (KeyError, TypeError) as exc:
        raise ProviderError(f"unexpected Ollama response: {str(body)[:300]}", retryable=True) from exc
    if not text:
        raise ProviderError("Ollama returned an empty response", retryable=True)
    return text


def parse_ollama_decision(body: dict[str, Any]) -> Decision:
    return parse_decision(parse_response_body(body))


class OllamaProvider:
    name = "ollama"
    vision = True

    def __init__(self, model: str = DEFAULT_MODEL, base_url: str = OLLAMA_BASE) -> None:
        self.model = model
        self.base_url = base_url.rstrip("/")

    async def decide(self, ctx: TaskContext) -> Decision:
        body = build_request_body(ctx, model=self.model)
        resp = await post_json(f"{self.base_url}/api/chat", body)
        return parse_ollama_decision(resp)
