"""Protocol v1: schema loading, validation and message construction.

Every message that enters or leaves the brain is validated against
protocol/skyfall-protocol.v1.json. Nothing is hand-rolled: the schema is
the single source of truth for both sides of the wire.

Envelope shape (see the schema for the full contract):

    {"v": 1, "type": ..., "id": <uuid4>, "ts": <rfc3339-utc>,
     "reply_to": <uuid>?, "payload": {...}}
"""

from __future__ import annotations

import json
import secrets
import uuid
from dataclasses import dataclass, field
from datetime import UTC, datetime
from functools import lru_cache
from importlib import resources
from pathlib import Path
from typing import Any

import jsonschema

PROTOCOL_VERSION = 1
MAX_MESSAGE_BYTES = 16 * 1024 * 1024  # 16 MiB, as specified in the schema description

_SCHEMA_FILENAME = "skyfall-protocol.v1.json"

#: Where the checked-in schema lives, relative to the repo root.
#: Resolved lazily so tests can run from any cwd.
_SCHEMA_PATH = Path(__file__).resolve().parents[3] / "protocol" / _SCHEMA_FILENAME

_TOKEN_ALPHABET = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
_TOKEN_LENGTH = 43  # ~256 bits of entropy, fits any base64-ish charset


class ProtocolError(Exception):
    """A message failed schema validation (maps to error code schema_violation)."""

    def __init__(self, message: str, *, detail: str | None = None) -> None:
        super().__init__(message)
        self.detail = detail


@lru_cache(maxsize=1)
def load_schema() -> dict[str, Any]:
    """Load and cache the protocol schema JSON."""
    schema_file = _SCHEMA_PATH
    if not schema_file.is_file():
        # Fall back to the packaged resource (installed wheel) if the repo
        # layout is not present (e.g. installed package).
        candidate = resources.files("skyfall").joinpath(_SCHEMA_FILENAME)
        if candidate.is_file():
            schema_file = Path(str(candidate))  # type: ignore[arg-type]
        else:
            msg = f"protocol schema not found at {_SCHEMA_PATH}"
            raise FileNotFoundError(msg)
    with schema_file.open(encoding="utf-8") as fh:
        return json.load(fh)


def _validator() -> jsonschema.protocols.Validator:
    """Build a Draft 2020-12 validator with format checking enabled."""
    schema = load_schema()
    validator_cls = jsonschema.validators.validator_for(schema)
    validator_cls.check_schema(schema)  # raises if the schema itself is broken
    return validator_cls(schema, format_checker=jsonschema.FormatChecker())


@lru_cache(maxsize=1)
def _cached_validator() -> jsonschema.protocols.Validator:
    return _validator()


def now_ts() -> str:
    """RFC 3339 UTC timestamp with millisecond precision."""
    return datetime.now(UTC).isoformat(timespec="milliseconds").replace("+00:00", "Z")


def new_id() -> str:
    """Fresh lowercase uuid4 string."""
    return str(uuid.uuid4())


def new_token() -> str:
    """Random session token; never written to disk, passed via stdout only."""
    return "".join(secrets.choice(_TOKEN_ALPHABET) for _ in range(_TOKEN_LENGTH))


def validate(message: Any) -> dict[str, Any]:
    """Validate one decoded message against the schema.

    Raises ProtocolError with a human-readable reason on failure.
    Returns the message unchanged on success.
    """
    if not isinstance(message, dict):
        raise ProtocolError("message must be a JSON object")
    try:
        _cached_validator().validate(message)
    except jsonschema.ValidationError as exc:
        # Build a compact path like "payload.action.kind" for debugging.
        path = ".".join(str(p) for p in exc.absolute_path) or "<root>"
        raise ProtocolError(
            f"schema violation at {path}: {exc.message}",
            detail=json.dumps(message, ensure_ascii=False)[:500],
        ) from exc
    return message


def build(
    type_: str,
    payload: dict[str, Any],
    *,
    reply_to: str | None = None,
) -> dict[str, Any]:
    """Build a message envelope, validate it, and return it.

    Building and validating in one place means the brain can never emit a
    malformed message, and tests exercise the schema on every send.
    """
    msg: dict[str, Any] = {
        "v": PROTOCOL_VERSION,
        "type": type_,
        "id": new_id(),
        "ts": now_ts(),
        "payload": payload,
    }
    if reply_to is not None:
        msg["reply_to"] = reply_to
    return validate(msg)


@dataclass(slots=True)
class ReadyLine:
    """The single stdout JSON line the brain prints on startup.

    {"skyfall": "ready", "proto": 1, "port": <int>, "token": "<43 chars>"}

    The client parses this to discover where to connect; the token never
    touches disk.
    """

    port: int
    token: str
    proto: int = PROTOCOL_VERSION

    def to_json(self) -> str:
        return json.dumps({"skyfall": "ready", "proto": self.proto, "port": self.port, "token": self.token})

    @classmethod
    def parse(cls, line: str) -> ReadyLine:
        """Strictly parse one ready line; raises ProtocolError on anything else."""
        try:
            obj = json.loads(line)
        except json.JSONDecodeError as exc:
            raise ProtocolError(f"ready line is not JSON: {line[:100]!r}") from exc
        if (
            not isinstance(obj, dict)
            or obj.get("skyfall") != "ready"
            or obj.get("proto") != PROTOCOL_VERSION
            or not isinstance(obj.get("port"), int)
            or not (0 < obj["port"] < 65536)
            or not isinstance(obj.get("token"), str)
            or len(obj["token"]) < 32
        ):
            raise ProtocolError(f"malformed ready line: {line[:100]!r}")
        return cls(port=obj["port"], token=obj["token"], proto=obj["proto"])


@dataclass(slots=True)
class Limits:
    """Per-session safety limits, as announced in hello(role=brain)."""

    max_steps: int = 50
    step_timeout_ms: int = 30_000
    task_timeout_ms: int = 600_000
    unchanged_frames_limit: int = 3

    def to_payload(self) -> dict[str, Any]:
        return {
            "max_steps": self.max_steps,
            "step_timeout_ms": self.step_timeout_ms,
            "task_timeout_ms": self.task_timeout_ms,
            "unchanged_frames_limit": self.unchanged_frames_limit,
        }


@dataclass(slots=True)
class Session:
    """Server-side state for one accepted client connection."""

    session_id: str = field(default_factory=new_id)
    mode: str = "act"  # updated by status(set) messages
    hello_ok: bool = False
    latest_frame_id: str | None = None
    steps: int = 0


def hello_client_payload(
    token: str,
    *,
    mode: str = "act",
    displays: list[dict[str, Any]] | None = None,
    capabilities: list[str] | None = None,
    client_name: str = "skyfall-fake-client",
    client_version: str = "0.1.0",
) -> dict[str, Any]:
    """Build a hello payload for role=client (used by the fake client and tests)."""
    return {
        "role": "client",
        "token": token,
        "client": {"name": client_name, "version": client_version},
        "mode": mode,
        "displays": displays
        or [
            {
                "id": "primary",
                "origin": {"x": 0, "y": 0},
                "size_px": {"w": 1920, "h": 1080},
                "scale": 1.0,
            }
        ],
        "capabilities": capabilities or ["multi_monitor"],
    }


def hello_brain_payload(
    session_id: str,
    *,
    provider_name: str = "fake",
    provider_model: str = "scripted",
    vision: bool = True,
    limits: Limits | None = None,
) -> dict[str, Any]:
    """Build a hello payload for role=brain."""
    return {
        "role": "brain",
        "brain": {"name": "skyfall-brain", "version": "0.1.0"},
        "session_id": session_id,
        "limits": (limits or Limits()).to_payload(),
        "provider": {"name": provider_name, "model": provider_model, "vision": vision},
    }
