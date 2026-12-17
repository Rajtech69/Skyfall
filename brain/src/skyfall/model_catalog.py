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


def _entries(provider: str, body: dict[str, Any]) -> list[dict[str, Any]]:
    entries = body.get("models", []) if provider in {"gemini", "ollama", "lmstudio"} else body.get("data", [])
    if not isinstance(entries, list):
        raise ValueError("provider returned an unexpected model list")
    return [entry for entry in entries if isinstance(entry, dict)]


def _model_id(provider: str, entry: dict[str, Any]) -> str | None:
    # OpenAI-compatible catalogs include a human-readable `name` and the
    # exact request token in `id`. The planner must send the latter.
    key_order = ("name", "id") if provider == "gemini" else ("id", "name")
    value = entry.get(key_order[0]) or entry.get(key_order[1])
    return value.removeprefix("models/") if isinstance(value, str) and value else None


def _extract_models(provider: str, body: dict[str, Any]) -> list[str]:
    names = {_model_id(provider, entry) for entry in _entries(provider, body)}
    return sorted((name for name in names if name), key=str.casefold)


def _model_options(provider: str, body: dict[str, Any]) -> list[dict[str, Any]]:
    """Keep provider IDs separate from labels and expose reported capabilities."""
    options: dict[str, dict[str, Any]] = {}
    for entry in _entries(provider, body):
        model_id = _model_id(provider, entry)
        if not model_id:
            continue
        display_name = entry.get("displayName") or entry.get("name")
        option: dict[str, Any] = {"id": model_id}
        if isinstance(display_name, str) and display_name and display_name != model_id:
            option["name"] = display_name

        if provider == "openrouter":
            architecture = entry.get("architecture")
            modalities = architecture.get("input_modalities") if isinstance(architecture, dict) else None
            if isinstance(modalities, list) and all(isinstance(item, str) for item in modalities):
                option["vision"] = any(item.lower() in {"image", "image_url"} for item in modalities)
            context = entry.get("context_length")
            if isinstance(context, int) and context > 0:
                option["context_length"] = context
            top_provider = entry.get("top_provider")
            output = top_provider.get("max_completion_tokens") if isinstance(top_provider, dict) else None
            if isinstance(output, int) and output > 0:
                option["max_output_tokens"] = output
        options[model_id] = option
    return sorted(options.values(), key=lambda item: item["id"].casefold())


def _fetch_catalog(provider: str) -> tuple[str, dict[str, Any]]:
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
    return name, body


def list_models(provider: str) -> list[str]:
    """Return every model identifier exposed by the selected provider."""
    name, body = _fetch_catalog(provider)
    models = _extract_models(name, body)
    if not models:
        raise ValueError(f"{name} did not return any models")
    return models


def list_model_options(provider: str) -> list[dict[str, Any]]:
    """Return exact IDs, display labels, and capability metadata when reported."""
    name, body = _fetch_catalog(provider)
    options = _model_options(name, body)
    if not options:
        raise ValueError(f"{name} did not return any models")
    return options


def main(argv: list[str] | None = None) -> int:
    """CLI used by the desktop app when running from a source checkout."""
    import json
    import sys

    args = sys.argv[1:] if argv is None else argv
    if len(args) != 2 or args[0] not in {"--list-models", "--list-model-options"}:
        print("usage: python -m skyfall.model_catalog (--list-models|--list-model-options) PROVIDER", file=sys.stderr)
        return 2
    try:
        result: Any = list_models(args[1]) if args[0] == "--list-models" else list_model_options(args[1])
    except ValueError as exc:
        print(str(exc), file=sys.stderr)
        return 1
    print(json.dumps(result))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
