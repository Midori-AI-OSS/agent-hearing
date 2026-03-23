"""Python entrypoint that dispatches to per-command Rust implementations."""

import importlib
import sys
from types import ModuleType

from bloom_hearing import __version__

try:
    _native: ModuleType | None = importlib.import_module("bloom_hearing._native")
except ImportError as error:  # pragma: no cover - exercised in packaging/runtime only
    _native = None
    _NATIVE_IMPORT_ERROR = error
else:
    _NATIVE_IMPORT_ERROR = None


COMMAND_TO_BINARY = {
    "init": "bloom-hearing-init",
    "transcribe": "bloom-hearing-transcribe",
    "review": "bloom-hearing-review",
    "qa": "bloom-hearing-qa",
    "voice-map": "bloom-hearing-voice-map",
    "manage-voice": "bloom-hearing-manage-voice",
}


def _print_usage() -> None:
    command_names = "|".join(COMMAND_TO_BINARY)
    print(f"usage: bloom-hearing <{command_names}> [flags]", file=sys.stderr)


def main() -> int:
    if len(sys.argv) < 2:
        _print_usage()
        return 2
    if sys.argv[1] in {"-h", "--help"}:
        _print_usage()
        return 0
    if sys.argv[1] in {"-V", "--version"}:
        print(__version__)
        return 0

    command_name = sys.argv[1]
    if command_name not in COMMAND_TO_BINARY:
        _print_usage()
        return 2
    if _native is None:
        print(
            "bloom-hearing native module is unavailable. Install with `uv sync && uv run maturin develop` or use a built wheel.",
            file=sys.stderr,
        )
        if _NATIVE_IMPORT_ERROR is not None:
            print(str(_NATIVE_IMPORT_ERROR), file=sys.stderr)
        return 1
    exit_code, stdout, stderr = _native.run_command(command_name, sys.argv[2:])
    if stdout:
        print(stdout, end="")
    if stderr:
        print(stderr, end="", file=sys.stderr)
    return int(exit_code)


if __name__ == "__main__":
    raise SystemExit(main())
