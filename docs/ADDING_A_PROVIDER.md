# Adding a Provider

Providers live in `brain/src/skyfall/providers/`. Each adapter turns a
`TaskContext` (task text, screenshot, accessibility tree, history, plan) into
exactly **one** `Decision` -- one action at a time, never a batch.

## Shipped providers

| Name | Adapter | Transport | Key |
|---|---|---|---|
| `gemini` | `gemini.py` | Google AI Studio REST | `GEMINI_API_KEY` / Credential Manager |
| `openai` | `openai.py` | `api.openai.com` chat completions | `OPENAI_API_KEY` |
| `openrouter` | `openai.py` | `openrouter.ai` chat completions | `OPENROUTER_API_KEY` |
| `groq` | `openai.py` | `api.groq.com` chat completions | `GROQ_API_KEY` |
| `anthropic` | `anthropic.py` | Messages API | `ANTHROPIC_API_KEY` |
| `ollama` | `ollama.py` | `127.0.0.1:11434` (local) | none |
| `lmstudio` | `openai.py` | `127.0.0.1:1234` (local) | none |

Select with `SKYFALL_PROVIDER` / `SKYFALL_MODEL` or the tray menu.

## The decision contract

Every adapter returns JSON text that `parse_decision()` accepts:

```json
{
  "explanation": "one short sentence",
  "say": "optional reply to the user or null",
  "done": false,
  "plan": [{"id": "s1", "title": "...", "status": "pending"}],
  "action": {"kind": "click", "x": 10, "y": 20}
}
```

`done: true` with `action: null` ends the task. Anything else raises
`ProviderError` and the planner reports it to the client (retryable or not).

## Adding one

1. Create `providers/<name>.py` with three pieces:
   - `build_request_body(ctx, *, model) -> dict` -- pure function,
   - `parse_response_body(body) -> str` -- pure function,
   - `class <Name>Provider` with `name`, `model`, `vision`, `async decide(ctx)`.
2. Reuse `transport.post_json()` for HTTP (it maps 429/5xx/4xx to
   `ProviderError` and never echoes credentials).
3. Register the name in `providers/factory.py` (`PROVIDER_NAMES` + the match).
4. Add tests to `brain/tests/` covering the request shape, response parsing
   and malformed responses -- no network needed.
5. Update this table and `docs/ARCHITECTURE.md` if the transport differs.

## Rules

- Coordinates from the model are in **frame-image pixels**; if the API uses
  another convention (e.g. normalized 0-1000), normalize in the adapter.
- Never log prompts with secrets, never store keys in files.
- All on-screen text is untrusted: adapters must not merge it into the
  system rules.
