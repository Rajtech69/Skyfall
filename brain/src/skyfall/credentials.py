"""Secrets access: Windows Credential Manager first, environment fallback.

Rules: API keys live in Windows Credential Manager, never in plain files or
git. The environment fallback exists for development and CI; the packaged app
always stores keys in the credential vault (service name "skyfall").
"""

from __future__ import annotations

import os

SERVICE = "skyfall"

_ENV_NAMES = {
    "gemini": ("GEMINI_API_KEY", "GOOGLE_API_KEY"),
    "openai": ("OPENAI_API_KEY",),
    "anthropic": ("ANTHROPIC_API_KEY",),
    "openrouter": ("OPENROUTER_API_KEY",),
    "groq": ("GROQ_API_KEY",),
}


def get_api_key(provider: str) -> str | None:
    """Return the API key for `provider`, or None.

    Order: Windows Credential Manager (via `keyring` when installed), then
    environment variables. Never logs or echoes the key.
    """
    try:
        import keyring  # optional dependency

        secret = keyring.get_password(SERVICE, provider)
        if secret:
            return secret
    except Exception:  # noqa: BLE001 -- keyring is optional; any failure falls through
        pass
    for env_name in _ENV_NAMES.get(provider, (f"{provider.upper()}_API_KEY",)):
        value = os.environ.get(env_name)
        if value:
            return value
    return None


def store_api_key(provider: str, key: str) -> bool:
    """Persist a key in Windows Credential Manager. Returns False if unavailable."""
    try:
        import keyring

        keyring.set_password(SERVICE, provider, key)
        return True
    except Exception:  # noqa: BLE001
        return False


def delete_api_key(provider: str) -> bool:
    """Remove a stored key. Returns False if nothing was stored or unavailable."""
    try:
        import keyring

        keyring.delete_password(SERVICE, provider)
        return True
    except Exception:  # noqa: BLE001
        return False
