"""Fetch model names offered by configured providers without exposing API keys."""

from __future__ import annotations

from typing import Any

import httpx

from .credentials import get_api_key

_MODEL_ENDPOINTS = {
    "gemini": ("https://generativelanguage.googleapis.com/v1beta/models", "x-goog-api-key"),
    "openai": ("https://api.openai.com/v1/models", "authorization"),
    "anthropic": ("https://api.anthropic.com/v1/models", "x-api-key"),
    "openrouter": ("https://openrouter.ai/api/v1/models", "authorization"),
    "groq": ("https://api.groq.com/openai/v1/models", "authorization"),
    "ollama": ("http://127.0.0.1:11434/api/tags", ""),
    "lmstudio": ("http://127.0.0.1:1234/api/v0/models", ""),
}


def _extract_models(provider: str, body: dict[str, Any]) -> list[str]:
    entries = body.get("models", []) if provider in {"gemini", "ollama", "lmstudio"} else body.get("data", [])
    if not isinstance(entries, list):
        raise ValueError("provider returned an unexpected model list")
    names: set[str] = set()
    for entry in entries:
        if not isinstance(entry, dict):
            continue
        # OpenAI-compatible catalogs include a human-readable `name` and the
        # exact request token in `id`. The planner must send the latter.
        key_order = ("name", "id") if provider == "gemini" else ("id", "name")
        name = entry.get(key_order[0]) or entry.get(key_order[1])
        if isinstance(name, str) and name:
            names.add(name.removeprefix("models/"))
    return sorted(names, key=str.casefold)


def list_models(provider: str) -> list[str]:
    """Return every model identifier exposed by the selected provider."""
    name = provider.strip().lower()
    try:
        url, auth_header = _MODEL_ENDPOINTS[name]
    except KeyError as exc:
        raise ValueError("unsupported provider") from exc

    headers: dict[str, str] = {}
    if auth_header:
        key = get_api_key(name)
        if not key:
            raise ValueError("save this provider's API key first")
        headers[auth_header] = f"Bearer {key}" if auth_header == "authorization" else key
    if name == "anthropic":
        headers["anthropic-version"] = "2023-06-01"

    try:
        response = httpx.get(url, headers=headers, timeout=20.0)
    except httpx.HTTPError as exc:
        raise ValueError(f"could not reach {name} model service ({type(exc).__name__})") from exc
    if response.is_error:
        if response.status_code in {401, 403}:
            raise ValueError("provider rejected the saved API key")
        raise ValueError(f"{name} model service returned HTTP {response.status_code}")
    try:
        body = response.json()
    except ValueError as exc:
        raise ValueError(f"{name} returned an invalid model list") from exc
    if not isinstance(body, dict):
        raise ValueError(f"{name} returned an unexpected model list")
    models = _extract_models(name, body)
    if not models:
        raise ValueError(f"{name} did not return any models")
    return models
