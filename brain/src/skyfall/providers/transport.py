"""Shared HTTP transport for provider adapters (httpx, lazy import)."""

from __future__ import annotations

from typing import Any

from .base import ProviderError

DEFAULT_TIMEOUT = 60.0


async def post_json(
    url: str,
    body: dict[str, Any],
    *,
    headers: dict[str, str] | None = None,
    params: dict[str, str] | None = None,
    timeout: float = DEFAULT_TIMEOUT,
) -> dict[str, Any]:
    """POST JSON and return the decoded response, mapping HTTP errors.

    Never logs or echoes credentials: callers pass keys via headers/params
    and only the response text is surfaced on failure.
    """
    import httpx

    async with httpx.AsyncClient(timeout=timeout) as client:
        resp = await client.post(url, json=body, headers=headers, params=params)
    if resp.status_code == 429:
        raise ProviderError("provider rate limited", retryable=True)
    if resp.status_code >= 400:
        raise ProviderError(
            f"provider HTTP {resp.status_code}: {resp.text[:300]}",
            retryable=resp.status_code >= 500,
        )
    try:
        return resp.json()
    except ValueError as exc:
        raise ProviderError(f"provider returned non-JSON: {resp.text[:200]!r}", retryable=True) from exc
