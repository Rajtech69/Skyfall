# Embedded Whisper assets

These files are compiled into `skyfall-app.exe` so voice input works offline
with no downloads, no Python and no external binaries.

- `whisper-tiny-en/config.json` and `tokenizer.json` — from
  [`lmz/candle-whisper`](https://huggingface.co/lmz/candle-whisper) (a Candle
  conversion of OpenAI's `whisper-tiny.en`).
- `whisper-tiny-en/model.gguf` — `model-tiny-en-q80.gguf` (Q8_0 quantized
  tiny.en, ~42 MB) from the same repository.
- `whisper-tiny-en/melfilters.bytes` — Whisper mel filter bank from the
  Candle whisper example.

The Whisper model weights and code are MIT licensed by OpenAI; Candle is MIT
or Apache-2.0 licensed.
