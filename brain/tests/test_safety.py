"""Unit tests for the safety gate: every rule, precedence, and defaults."""

from __future__ import annotations

import pytest

from skyfall.safety import (
    CAT_BROWSER_NAVIGATION,
    CAT_DELETE_DATA,
    CAT_INSTALL_SOFTWARE,
    CAT_NONE,
    CAT_OTHER,
    CAT_PASSWORD,
    CAT_PAYMENT,
    CAT_SECURITY_SETTINGS,
    CAT_SEND_MESSAGE,
    CAT_SYSTEM_SETTINGS,
    CAT_TERMINAL,
    CAT_UAC,
    GateContext,
    SafetyClass,
    SafetyGate,
)


@pytest.fixture
def gate() -> SafetyGate:
    return SafetyGate()


def click() -> dict:
    return {"kind": "click", "x": 10, "y": 10}


def type_text(text: str = "hello") -> dict:
    return {"kind": "type_text", "text": text}


def key(combo: str) -> dict:
    return {"kind": "key", "combo": combo}


# ---------- defaults ----------


def test_ordinary_click_is_safe(gate: SafetyGate) -> None:
    v = gate.classify(click(), GateContext())
    assert v.cls is SafetyClass.SAFE
    assert v.category == CAT_NONE
    assert v.rule_ids == ()


def test_ordinary_typing_is_safe(gate: SafetyGate) -> None:
    assert gate.classify(type_text("dark mode"), GateContext()).cls is SafetyClass.SAFE


def test_wait_is_always_safe(gate: SafetyGate) -> None:
    # A wait injects nothing; it stays safe even on a UAC screen.
    v = gate.classify({"kind": "wait", "ms": 500}, GateContext(uac_visible=True))
    assert v.cls is SafetyClass.SAFE


# ---------- hard blocks ----------


def test_uac_blocks_all_input(gate: SafetyGate) -> None:
    for action in (click(), type_text(), key("enter"), {"kind": "scroll", "x": 1, "y": 1, "delta": 1}):
        v = gate.classify(action, GateContext(uac_visible=True))
        assert v.cls is SafetyClass.BLOCKED, action
        assert v.category == CAT_UAC
        assert v.rule_ids == ("never_click_uac",)


def test_password_field_blocks_typing(gate: SafetyGate) -> None:
    for action in (
        type_text("hunter2"),
        key("enter"),
        {"kind": "uia", "ref": "0/1", "method": "set_value", "value": "x"},
    ):
        v = gate.classify(action, GateContext(password_field_focused=True))
        assert v.cls is SafetyClass.BLOCKED, action
        assert v.category == CAT_PASSWORD
        assert v.rule_ids == ("no_password_fields",)


def test_password_field_allows_mouse_move(gate: SafetyGate) -> None:
    # Moving the pointer is not entering anything.
    v = gate.classify({"kind": "mouse_move", "x": 5, "y": 5}, GateContext(password_field_focused=True))
    assert v.cls is SafetyClass.SAFE


def test_block_wins_over_confirm(gate: SafetyGate) -> None:
    ctx = GateContext(uac_visible=True, checkout_page=True, terminal_focused=True)
    v = gate.classify(click(), ctx)
    assert v.cls is SafetyClass.BLOCKED
    assert v.category == CAT_UAC


# ---------- confirmation rules ----------


def test_payment_needs_confirmation(gate: SafetyGate) -> None:
    v = gate.classify(click(), GateContext(checkout_page=True))
    assert v.cls is SafetyClass.NEEDS_CONFIRMATION
    assert v.category == CAT_PAYMENT
    assert "confirm_payment" in v.rule_ids


def test_sending_message_needs_confirmation(gate: SafetyGate) -> None:
    v = gate.classify(type_text("hi, see you tomorrow"), GateContext(messaging_ui=True))
    assert v.cls is SafetyClass.NEEDS_CONFIRMATION
    assert v.category == CAT_SEND_MESSAGE


def test_terminal_typing_needs_confirmation(gate: SafetyGate) -> None:
    v = gate.classify(type_text("git status"), GateContext(terminal_focused=True))
    assert v.cls is SafetyClass.NEEDS_CONFIRMATION
    assert v.category == CAT_TERMINAL


def test_terminal_enter_needs_confirmation(gate: SafetyGate) -> None:
    v = gate.classify(key("enter"), GateContext(terminal_focused=True))
    assert v.cls is SafetyClass.NEEDS_CONFIRMATION


def test_dangerous_combo_needs_confirmation(gate: SafetyGate) -> None:
    v = gate.classify(key("win+r"), GateContext())
    assert v.cls is SafetyClass.NEEDS_CONFIRMATION
    assert v.category == CAT_SYSTEM_SETTINGS


def test_security_settings_needs_confirmation(gate: SafetyGate) -> None:
    v = gate.classify(click(), GateContext(security_settings=True))
    assert v.cls is SafetyClass.NEEDS_CONFIRMATION
    assert v.category == CAT_SECURITY_SETTINGS


def test_settings_app_needs_confirmation(gate: SafetyGate) -> None:
    v = gate.classify(click(), GateContext(settings_app=True))
    assert v.cls is SafetyClass.NEEDS_CONFIRMATION
    assert v.category == CAT_SYSTEM_SETTINGS


def test_installer_needs_confirmation(gate: SafetyGate) -> None:
    v = gate.classify(click(), GateContext(installer_visible=True))
    assert v.cls is SafetyClass.NEEDS_CONFIRMATION
    assert v.category == CAT_INSTALL_SOFTWARE


def test_file_delete_needs_confirmation(gate: SafetyGate) -> None:
    v = gate.classify(key("delete"), GateContext(file_selection=True))
    assert v.cls is SafetyClass.NEEDS_CONFIRMATION
    assert v.category == CAT_DELETE_DATA


def test_rm_command_needs_confirmation(gate: SafetyGate) -> None:
    v = gate.classify(type_text("rm -rf build"), GateContext(terminal_focused=True))
    assert v.cls is SafetyClass.NEEDS_CONFIRMATION
    assert "confirm_delete_command" in v.rule_ids


def test_browser_navigation_needs_confirmation(gate: SafetyGate) -> None:
    v = gate.classify(key("ctrl+l"), GateContext(browser_focused=True))
    assert v.cls is SafetyClass.NEEDS_CONFIRMATION
    assert v.category == CAT_BROWSER_NAVIGATION
    v2 = gate.classify(type_text("https://example.com"), GateContext(browser_focused=True))
    assert v2.category == CAT_BROWSER_NAVIGATION


def test_elevated_window_input_needs_confirmation(gate: SafetyGate) -> None:
    v = gate.classify(type_text("x"), GateContext(elevated_window=True))
    assert v.cls is SafetyClass.NEEDS_CONFIRMATION
    assert v.category == CAT_OTHER
    assert v.rule_ids == ("confirm_elevated_input",)


def test_multiple_confirm_rules_all_recorded(gate: SafetyGate) -> None:
    v = gate.classify(key("enter"), GateContext(terminal_focused=True, messaging_ui=True))
    assert v.cls is SafetyClass.NEEDS_CONFIRMATION
    assert "confirm_terminal_input" in v.rule_ids
    assert "confirm_send_message" in v.rule_ids


# ---------- wire shape ----------


def test_verdict_to_protocol_shape(gate: SafetyGate) -> None:
    v = gate.classify(click(), GateContext(checkout_page=True))
    payload = v.to_protocol()
    assert payload["class"] == "needs_confirmation"
    assert payload["category"] == "payment"
    assert payload["rule_ids"] == ["confirm_payment"]


def test_verdicts_are_valid_against_protocol_schema() -> None:
    """Every possible verdict shape must satisfy the protocol's safety def."""
    import json
    from pathlib import Path

    import jsonschema

    schema = json.loads((Path(__file__).resolve().parents[2] / "protocol" / "skyfall-protocol.v1.json").read_text())
    safety_schema = schema["$defs"]["safety"]
    validator = jsonschema.Draft202012Validator({**safety_schema, "$defs": schema["$defs"]})
    gate = SafetyGate()
    verdicts = [
        gate.classify(click(), GateContext()),
        gate.classify(click(), GateContext(checkout_page=True)),
        gate.classify(click(), GateContext(uac_visible=True)),
    ]
    for v in verdicts:
        validator.validate(v.to_protocol())
