"""Phase 0 test fixtures: protocol schema + a tiny valid PNG."""

from __future__ import annotations

import json
from pathlib import Path

import pytest

SCHEMA_PATH = Path(__file__).resolve().parents[2] / "protocol" / "skyfall-protocol.v1.json"


@pytest.fixture
def schema() -> dict:
    with SCHEMA_PATH.open(encoding="utf-8") as fh:
        return json.load(fh)


# Tiny 2x2 PNG (valid decode, used as frame.image data in tests).
PNG_2X2_B64 = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAADklEQVR4nGMAAQAABQABDQodd5AAAAAASUVORK5CYII="
