"""Manage provider API keys in Windows Credential Manager.

Usage (never echoes the key back)::

    python -m skyfall.keys set gemini       # prompts, hidden input
    python -m skyfall.keys set-stdin gemini  # reads one key line from stdin
    python -m skyfall.keys get gemini       # prints only a masked hint
    python -m skyfall.keys delete gemini
    python -m skyfall.keys list             # which providers have a key

Keys are stored under service "skyfall", account "<provider>".
"""

from __future__ import annotations

import getpass
import sys

from .credentials import SERVICE, delete_api_key, get_api_key, store_api_key

PROVIDERS = ("gemini", "openai", "anthropic", "openrouter", "groq", "ollama", "lmstudio")


def _mask(key: str) -> str:
    if len(key) <= 8:
        return "*" * len(key)
    return f"{key[:4]}…{key[-4:]} ({len(key)} chars)"


def main(argv: list[str] | None = None) -> int:
    args = sys.argv[1:] if argv is None else argv
    if not args or args[0] not in {"set", "set-stdin", "get", "delete", "list"}:
        print(__doc__)
        return 2
    cmd = args[0]
    provider = args[1] if len(args) > 1 else None
    if cmd != "list" and provider is None:
        print("missing provider name")
        return 2

    if cmd == "list":
        for name in PROVIDERS:
            key = get_api_key(name)
            print(f"{name:10} {'stored: ' + _mask(key) if key else '-'}")
        return 0

    assert provider is not None
    if cmd in {"set", "set-stdin"}:
        key = (
            getpass.getpass(f"{provider} API key (input hidden): ").strip()
            if cmd == "set"
            else sys.stdin.readline().strip()
        )
        if not key:
            print("empty key; nothing stored")
            return 1
        if store_api_key(provider, key):
            print(f"stored {provider} key in Windows Credential Manager ({SERVICE})")
            return 0
        print("could not store the key (keyring unavailable?)")
        return 1

    if cmd == "get":
        key = get_api_key(provider)
        print(_mask(key) if key else f"no key stored for {provider}")
        return 0

    if cmd == "delete":
        deleted = delete_api_key(provider)
        print(f"{'deleted' if deleted else 'no'} key for {provider}")
        return 0
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
