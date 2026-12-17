"""The safety gate: every action is classified before it can execute.

Three outcomes (mirrored by the protocol's `safety.class`):

  safe               routine UI interaction
  needs_confirmation risky: the user must approve it first
  blocked            never executed (password fields, UAC, ...)

The gate is deterministic and rule-based; every verdict lists the rule ids
that fired so the local audit log can explain it. Rules operate on the
*action* plus a snapshot of context (what the client reported about the
screen), never on free text the model produced -- so prompt injection from
on-screen text cannot talk the gate out of a rule.
"""

from __future__ import annotations

from dataclasses import dataclass
from enum import Enum
from typing import Any

# Risk categories (kept in sync with protocol/skyfall-protocol.v1.json).
CAT_NONE = "none"
CAT_SEND_MESSAGE = "send_message"
CAT_PAYMENT = "payment"
CAT_DELETE_DATA = "delete_data"
CAT_INSTALL_SOFTWARE = "install_software"
CAT_SYSTEM_SETTINGS = "system_settings"
CAT_SECURITY_SETTINGS = "security_settings"
CAT_PASSWORD = "password"
CAT_TERMINAL = "terminal"
CAT_FILE_WRITE = "file_write"
CAT_BROWSER_NAVIGATION = "browser_navigation"
CAT_UAC = "uac"
CAT_OTHER = "other"


class SafetyClass(str, Enum):
    SAFE = "safe"
    NEEDS_CONFIRMATION = "needs_confirmation"
    CONFIRMED = "confirmed"
    BLOCKED = "blocked"


@dataclass(frozen=True, slots=True)
class Verdict:
    cls: SafetyClass
    category: str
    rule_ids: tuple[str, ...] = ()

    def to_protocol(self) -> dict[str, Any]:
        """The wire shape for `action_request.safety` / `confirm_request`."""
        return {"class": self.cls.value, "category": self.category, "rule_ids": list(self.rule_ids)}


@dataclass(slots=True)
class GateContext:
    """What the client reported about the screen when the action was decided.

    All flags are derived from UIA/visibility checks on the client side, not
    from model output. Defaults describe an ordinary desktop.
    """

    #: The focused element is a password field (UIA IsPassword or role).
    password_field_focused: bool = False
    #: A UAC / secure-desktop prompt is visible.
    uac_visible: bool = False
    #: The focused window belongs to an elevated process.
    elevated_window: bool = False
    #: A terminal / console / shell is focused.
    terminal_focused: bool = False
    #: A messaging or mail compose UI is focused.
    messaging_ui: bool = False
    #: A checkout / payment page is visible.
    checkout_page: bool = False
    #: A file manager with a selection is focused.
    file_selection: bool = False
    #: An installer or download of an executable is visible.
    installer_visible: bool = False
    #: Windows Settings (or a settings panel) is focused.
    settings_app: bool = False
    #: A security product / security settings page is focused.
    security_settings: bool = False
    #: A browser is focused.
    browser_focused: bool = False


#: Action kinds that inject input into the focused element.
_INPUT_KINDS = {"click", "key", "type_text", "drag", "scroll", "uia"}

#: Key combos that open high-risk surfaces by themselves.
_DANGEROUS_COMBOS = frozenset(("win+r", "ctrl+shift+esc", "ctrl+alt+delete", "win+x"))


class SafetyGate:
    """Stateless, deterministic classifier. One instance can serve all tasks."""

    def classify(self, action: dict[str, Any], ctx: GateContext) -> Verdict:
        kind = action.get("kind", "")
        rule_ids: list[str] = []

        # ---- 1. Hard blocks: never executed, whatever else is true. ----
        if ctx.uac_visible and kind in _INPUT_KINDS:
            return Verdict(SafetyClass.BLOCKED, CAT_UAC, ("never_click_uac",))
        if ctx.password_field_focused and kind in {"type_text", "key", "uia"}:
            return Verdict(SafetyClass.BLOCKED, CAT_PASSWORD, ("no_password_fields",))

        # ---- 2. Confirmation rules, highest risk first. ----
        confirm: list[tuple[str, str]] = []  # (category, rule_id)

        if kind in _INPUT_KINDS and ctx.checkout_page:
            confirm.append((CAT_PAYMENT, "confirm_payment"))
        if kind in {"type_text", "key"} and ctx.messaging_ui:
            confirm.append((CAT_SEND_MESSAGE, "confirm_send_message"))
        if kind == "key" and action.get("combo", "").strip().lower() in _DANGEROUS_COMBOS:
            confirm.append((CAT_SYSTEM_SETTINGS, "confirm_system_combo"))
        if kind in {"type_text", "key"} and ctx.terminal_focused:
            confirm.append((CAT_TERMINAL, "confirm_terminal_input"))
        if kind in _INPUT_KINDS and ctx.security_settings:
            confirm.append((CAT_SECURITY_SETTINGS, "confirm_security_settings"))
        if kind in _INPUT_KINDS and ctx.settings_app:
            confirm.append((CAT_SYSTEM_SETTINGS, "confirm_system_settings"))
        if kind in _INPUT_KINDS and ctx.installer_visible:
            confirm.append((CAT_INSTALL_SOFTWARE, "confirm_install_software"))
        if kind == "key" and action.get("combo", "").lower() in {"delete", "shift+delete"} and ctx.file_selection:
            confirm.append((CAT_DELETE_DATA, "confirm_delete_data"))
        if kind == "type_text" and _looks_like_delete_command(action.get("text", "")) and ctx.terminal_focused:
            confirm.append((CAT_DELETE_DATA, "confirm_delete_command"))
        if kind in _INPUT_KINDS and ctx.browser_focused and _navigates(action):
            confirm.append((CAT_BROWSER_NAVIGATION, "confirm_browser_navigation"))

        if confirm:
            category, first = confirm[0]
            rule_ids = [rule for _, rule in confirm]
            return Verdict(SafetyClass.NEEDS_CONFIRMATION, category, tuple(rule_ids))

        # ---- 3. Elevated windows: input is allowed but will likely fail; ----
        # the client surfaces a notice. Typing into an admin app is confirmed.
        if ctx.elevated_window and kind in {"type_text", "key", "uia"}:
            return Verdict(SafetyClass.NEEDS_CONFIRMATION, CAT_OTHER, ("confirm_elevated_input",))

        return Verdict(SafetyClass.SAFE, CAT_NONE)


def _looks_like_delete_command(text: str) -> bool:
    t = text.lower()
    return any(tok in t for tok in ("rm -", "rmdir", "del ", "rd /s", "remove-item", "format "))


def _navigates(action: dict[str, Any]) -> bool:
    if action.get("kind") == "key":
        combo = action.get("combo", "").lower()
        return any(c in combo for c in ("alt+left", "alt+right", "ctrl+l"))
    if action.get("kind") == "type_text":
        text = action.get("text", "").strip()
        return text.startswith(("http://", "https://", "www.")) or text.endswith(".com")
    return False
