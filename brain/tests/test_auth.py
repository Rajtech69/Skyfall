"""Auth gate: no-hello-first, wrong token, correct token."""

from __future__ import annotations

import re

import pytest

from skyfall.protocol import ProtocolError, build, hello_client_payload

VALID_TOKEN = "x" * 40


def test_correct_token_hello_validates() -> None:
    msg = build("hello", hello_client_payload(VALID_TOKEN))
    assert msg["payload"]["token"] == VALID_TOKEN
    assert msg["payload"]["role"] == "client"


def test_hello_role_brain_rejected_for_client_hello() -> None:
    payload = hello_client_payload(VALID_TOKEN)
    payload["role"] = "brain"
    with pytest.raises(ProtocolError):
        build("hello", payload)


def test_short_token_rejected() -> None:
    payload = hello_client_payload("short")
    with pytest.raises(ProtocolError):
        build("hello", payload)


def test_uuid_matches_pattern() -> None:
    msg = build("status", {"state": "idle"})
    assert re.fullmatch(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}", msg["id"])
