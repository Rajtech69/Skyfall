# Skyfall Brain

Python 3.12 package: planner loop, safety gate, task runner and LLM provider
adapters for [Skyfall](../README.md).

Run it:

```
uv sync --all-groups        # or: python -m venv .venv && pip install -e . pytest pytest-asyncio ruff mypy
python -m pytest tests/ -q
python -m skyfall.planner   # the live brain (prints one ready line, then serves)
```

Configuration (environment):

| Variable | Meaning |
|---|---|
| `SKYFALL_PROVIDER` | `gemini` (default), `openai`, `anthropic`, `openrouter`, `groq`, `ollama`, `lmstudio` |
| `SKYFALL_MODEL` | model name for the provider |
| `SKYFALL_MAX_STEPS` | steps per task (default 50) |
| `SKYFALL_STEP_TIMEOUT_MS` / `SKYFALL_TASK_TIMEOUT_MS` | timeouts |

API keys are read from Windows Credential Manager (service `skyfall`), then
from the environment (`GEMINI_API_KEY`, `OPENAI_API_KEY`, ...).
