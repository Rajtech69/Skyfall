"""Bundled Skyfall brain entry point, including key and model helper commands."""

from __future__ import annotations

import json
import sys


def main() -> int:
    args = sys.argv[1:]
    if len(args) == 2 and args[0] == "--set-key":
        from skyfall.credentials import store_api_key

        key = sys.stdin.read().strip()
        return 0 if key and store_api_key(args[1], key) else 1
    if len(args) == 2 and args[0] == "--list-models":
        from skyfall.model_catalog import list_models

        try:
            print(json.dumps(list_models(args[1])))
            return 0
        except ValueError as exc:
            print(str(exc), file=sys.stderr)
            return 1
    if len(args) == 2 and args[0] == "--list-model-options":
        from skyfall.model_catalog import list_model_options

        try:
            print(json.dumps(list_model_options(args[1])))
            return 0
        except ValueError as exc:
            print(str(exc), file=sys.stderr)
            return 1

    from skyfall.server import main as brain_main

    brain_main()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
