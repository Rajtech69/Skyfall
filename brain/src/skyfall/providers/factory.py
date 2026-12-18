"""Provider registry: name -> adapter instance."""

from __future__ import annotations

from .anthropic import DEFAULT_MODEL as ANTHROPIC_DEFAULT
from .anthropic import AnthropicProvider
from .base import Provider
from .fallback import GeminiFallbackProvider
from .gemini import DEFAULT_MODEL as GEMINI_DEFAULT
from .ollama import DEFAULT_MODEL as OLLAMA_DEFAULT
from .ollama import OllamaProvider
from .openai import GroqProvider, LmStudioProvider, OpenAIProvider, OpenRouterProvider

#: Every provider name accepted by `create_provider` and the tray menu.
PROVIDER_NAMES = ("gemini", "openai", "anthropic", "openrouter", "groq", "ollama", "lmstudio")


def create_provider(name: str, model: str | None = None) -> Provider:
    """Instantiate the adapter for `name`. Raises ValueError if unknown."""
    match name:
        case "gemini":
            return GeminiFallbackProvider(model=model or GEMINI_DEFAULT)
        case "openai":
            return OpenAIProvider(model=model)
        case "anthropic":
            return AnthropicProvider(model=model or ANTHROPIC_DEFAULT)
        case "openrouter":
            return OpenRouterProvider(model=model)
        case "groq":
            return GroqProvider(model=model)
        case "ollama":
            return OllamaProvider(model=model or OLLAMA_DEFAULT)
        case "lmstudio":
            return LmStudioProvider(model=model)
        case other:
            raise ValueError(f"unknown provider {other!r}; expected one of {PROVIDER_NAMES}")
