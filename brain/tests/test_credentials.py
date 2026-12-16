"""Credential Manager storage: round-trip with a throwaway provider name."""

from __future__ import annotations

import os

import pytest

from skyfall.credentials import delete_api_key, get_api_key, store_api_key
from skyfall.keys import _mask


def test_credential_manager_roundtrip() -> None:
    provider = f"skyfall-test-{os.getpid()}"
    try:
        if not store_api_key(provider, "dummy-secret-value"):
            pytest.skip("keyring backend unavailable in this environment")
        assert get_api_key(provider) == "dummy-secret-value"
        assert delete_api_key(provider)
        assert get_api_key(provider) is None
    finally:
        delete_api_key(provider)


def test_mask_never_reveals_the_key() -> None:
    masked = _mask("abcdefghijklmnop")
    assert "abcdefghijklmnop" not in masked
    assert masked.startswith("abcd") and "mnop" in masked
    assert "(16 chars)" in masked
    assert _mask("short") == "*****"
