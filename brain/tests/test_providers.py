"""Provider layer tests: decision parsing, Gemini request/response, credentials."""

from __future__ import annotations

import json

import httpx
import pytest

from skyfall.credentials import get_api_key
from skyfall.providers import (
    Decision,
    HistoryEntry,
    ProviderError,
    Step,
    TaskContext,
    parse_decision,
)
from skyfall.providers.gemini import (
    DEFAULT_MODEL as GEMINI_DEFAULT_MODEL,
)
from skyfall.providers.gemini import (
    SYSTEM_RULES,
    GeminiProvider,
    build_prompt,
    build_request_body,
    parse_gemini_decision,
    parse_response_body,
)

FRAME = {
    "frame_id": "b1b2c3d4-e5f6-4a7b-8c9d-0e1f2a3b4c5d",
    "origin": {"x": 0, "y": 0},
    "size_px": {"w": 1920, "h": 1080},
    "scale": 1.0,
    "image": {
        "format": "png",
        "width_px": 1280,
        "height_px": 720,
        "data_b64": "iVBORw0KGgo=",
    },
    "uia": {
        "name": "Settings",
        "role": "window",
        "rect": {"x": 0, "y": 0, "w": 100, "h": 100},
        "children": [
            {
                "name": "Dark mode",
                "role": "toggle",
                "rect": {"x": 10, "y": 10, "w": 50, "h": 20},
                "value": "off",
                "focused": True,
            }
        ],
    },
}


def ctx(**kw) -> TaskContext:
    base = dict(task="turn on dark mode", frame=FRAME, history=[], plan=[], step=0, max_steps=50)
    base.update(kw)
    return TaskContext(**base)


# ---------- parse_decision ----------


def test_parse_minimal_action() -> None:
    d = parse_decision('{"explanation": "click it", "action": {"kind": "click", "x": 1, "y": 2}}')
    assert d == Decision(
        explanation="click it", action={"kind": "click", "x": 1, "y": 2}, say=None, done=False, plan=None
    )


def test_parse_done_without_action() -> None:
    d = parse_decision('{"explanation": "finished", "done": true, "action": null}')
    assert d.done is True
    assert d.action is None


def test_parse_strips_markdown_fence() -> None:
    raw = '```json\n{"explanation": "e", "action": {"kind": "wait", "ms": 100}}\n```'
    assert parse_decision(raw).action == {"kind": "wait", "ms": 100}


def test_parse_tolerates_leading_prose() -> None:
    raw = 'Sure, here is my decision: {"explanation": "e", "action": {"kind": "wait", "ms": 100}} thanks'
    assert parse_decision(raw).explanation == "e"


def test_parse_plan_steps() -> None:
    raw = json.dumps(
        {
            "explanation": "e",
            "action": {"kind": "wait", "ms": 100},
            "plan": [
                {"id": "s1", "title": "open settings", "status": "done"},
                {"id": "s2", "title": "toggle", "status": "bogus"},
            ],
        }
    )
    plan = parse_decision(raw).plan
    assert plan is not None
    assert plan[0].status == "done"
    assert plan[1].status == "pending"  # invalid status coerced


def test_parse_say() -> None:
    d = parse_decision('{"explanation": "e", "say": "hello", "action": {"kind": "wait", "ms": 1}}')
    assert d.say == "hello"


@pytest.mark.parametrize(
    "raw",
    [
        "no json at all",
        '{"action": {"kind": "wait", "ms": 1}}',  # missing explanation
        '{"explanation": "", "action": {"kind": "wait", "ms": 1}}',  # empty explanation
        '{"explanation": "e"}',  # neither action nor done
        '{"explanation": "e", "action": "click"}',  # action not an object
        '{"explanation": "e", "say": 5, "action": {"kind": "wait", "ms": 1}}',  # bad say
        "[1, 2, 3]",
    ],
)
def test_parse_rejects_bad_decisions(raw: str) -> None:
    with pytest.raises(ProviderError):
        parse_decision(raw)


# ---------- gemini request ----------


def test_request_body_shape() -> None:
    body = build_request_body(ctx())
    assert body["system_instruction"]["parts"][0]["text"] == SYSTEM_RULES
    parts = body["contents"][0]["parts"]
    assert parts[0]["inline_data"]["mime_type"] == "image/png"
    assert parts[0]["inline_data"]["data"] == "iVBORw0KGgo="
    assert "turn on dark mode" in parts[1]["text"]
    assert body["generationConfig"]["responseMimeType"] == "application/json"


def test_request_body_jpeg_mime() -> None:
    frame = json.loads(json.dumps(FRAME))
    frame["image"]["format"] = "jpeg"
    body = build_request_body(ctx(frame=frame))
    assert body["contents"][0]["parts"][0]["inline_data"]["mime_type"] == "image/jpeg"


@pytest.mark.asyncio
async def test_gemini_api_key_uses_header_not_url(monkeypatch: pytest.MonkeyPatch) -> None:
    api_key = "test-secret-key"
    captured: dict[str, object] = {}

    class FakeClient:
        async def __aenter__(self) -> FakeClient:
            return self

        async def __aexit__(self, *args: object) -> None:
            return None

        async def post(self, url: str, *, json: dict, headers: dict) -> httpx.Response:
            captured.update(url=url, headers=headers, body=json)
            return httpx.Response(
                200,
                json=gemini_body('{"explanation":"ready","done":true,"action":null}'),
            )

    monkeypatch.setattr(httpx, "AsyncClient", lambda **kwargs: FakeClient())
    decision = await GeminiProvider(api_key=api_key).decide(ctx())

    assert decision.done is True
    assert api_key not in str(captured["url"])
    assert "?" not in str(captured["url"])
    assert captured["headers"]["x-goog-api-key"] == api_key


def test_gemini_default_model_is_current() -> None:
    assert GEMINI_DEFAULT_MODEL == "gemini-3.8-flash"


def test_prompt_includes_task_plan_history_uia() -> None:
    prompt = build_prompt(
        ctx(
            plan=[Step("s1", "open settings", "done"), Step("s2", "toggle dark mode", "active")],
            history=[HistoryEntry(action={"kind": "click", "x": 1, "y": 2}, ok=True, screen_changed=True)],
            step=2,
        )
    )
    assert "TASK: turn on dark mode" in prompt
    assert "STEP: 3 of 50" in prompt
    assert "[done] open settings" in prompt
    assert '"kind": "click"' in prompt
    assert "Dark mode" in prompt
    assert "0/0 toggle" in prompt


def test_prompt_empty_uia() -> None:
    frame = json.loads(json.dumps(FRAME))
    frame["uia"] = None
    assert "(no accessibility tree)" in build_prompt(ctx(frame=frame))


def test_prompt_truncates_huge_uia() -> None:
    node = {"name": "leaf", "role": "text", "rect": {"x": 0, "y": 0, "w": 1, "h": 1}, "children": []}
    for i in range(200):
        node = {
            "name": f"n{i}",
            "role": "group",
            "rect": {"x": 0, "y": 0, "w": 1, "h": 1},
            "children": [node],
        }
    frame = json.loads(json.dumps(FRAME))
    frame["uia"] = node
    prompt = build_prompt(ctx(frame=frame))
    # the whole prompt stays bounded (uia capped, and only the first 80 entries)
    assert prompt.count("group") <= 81


# ---------- gemini response ----------


def gemini_body(text: str) -> dict:
    return {"candidates": [{"content": {"parts": [{"text": text}]}}]}


def test_parse_response_body() -> None:
    assert parse_response_body(gemini_body(" hi ")) == "hi"


def test_parse_response_body_joins_parts() -> None:
    body = {"candidates": [{"content": {"parts": [{"text": "a"}, {"text": "b"}]}}]}
    assert parse_response_body(body) == "ab"


def test_parse_gemini_decision() -> None:
    d = parse_gemini_decision(gemini_body('{"explanation": "e", "action": {"kind": "wait", "ms": 1}}'))
    assert d.action == {"kind": "wait", "ms": 1}


@pytest.mark.parametrize(
    "body", [{}, {"candidates": []}, {"candidates": [{}]}, {"candidates": [{"content": {"parts": []}}]}]
)
def test_parse_response_body_rejects_bad_shapes(body: dict) -> None:
    with pytest.raises(ProviderError):
        parse_response_body(body)


# ---------- credentials ----------


def test_env_fallback(monkeypatch: pytest.MonkeyPatch) -> None:
    # A made-up provider name: nothing can be stored for it in Credential Manager.
    monkeypatch.delenv("FAKEPROV_API_KEY", raising=False)
    assert get_api_key("fakeprov") is None
    monkeypatch.setenv("FAKEPROV_API_KEY", "test-key")
    assert get_api_key("fakeprov") == "test-key"


def test_google_api_key_alias(monkeypatch: pytest.MonkeyPatch) -> None:
    # No stored key must shadow the env var, even on a machine with one.
    monkeypatch.setattr("keyring.get_password", lambda *a: None)
    monkeypatch.delenv("GEMINI_API_KEY", raising=False)
    monkeypatch.setenv("GOOGLE_API_KEY", "alias-key")
    assert get_api_key("gemini") == "alias-key"


def test_credential_manager_wins_over_env(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr("keyring.get_password", lambda service, provider: "from-vault")
    monkeypatch.setenv("GEMINI_API_KEY", "from-env")
    assert get_api_key("gemini") == "from-vault"
