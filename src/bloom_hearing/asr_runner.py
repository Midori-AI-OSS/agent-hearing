"""Real ASR worker for bloom-hearing transcribe."""

import argparse
import json
import pathlib
import re
import sys

from faster_whisper import WhisperModel


COMPUTE_TYPE_BY_MODEL = {
    "tiny": "int8",
    "small": "int8",
    "medium": "int8",
    "large-v3": "int8",
}


def _build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="python -m bloom_hearing.asr_runner")
    parser.add_argument("--input", required=True)
    parser.add_argument("--model", required=True)
    parser.add_argument("--models-dir", required=True)
    parser.add_argument("--output", required=True)
    parser.add_argument("--gpu", action="store_true")
    return parser


def _normalize_text(text: str) -> str:
    return re.sub(r"\s+", " ", text).strip()


def _resolve_device(use_gpu: bool) -> str:
    if use_gpu:
        return "cuda"
    return "cpu"


def _transcribe(
    input_path: pathlib.Path, model_name: str, models_dir: pathlib.Path, use_gpu: bool
) -> dict[str, object]:
    compute_type = COMPUTE_TYPE_BY_MODEL.get(model_name, "int8")
    model = WhisperModel(
        model_name,
        device=_resolve_device(use_gpu),
        compute_type=compute_type,
        download_root=str(models_dir),
    )
    segments_iter, info = model.transcribe(
        str(input_path),
        beam_size=1,
        best_of=1,
        temperature=0.0,
        condition_on_previous_text=False,
        vad_filter=False,
    )
    segments: list[dict[str, object]] = []
    for index, segment in enumerate(segments_iter):
        text = _normalize_text(segment.text)
        if not text:
            continue
        segments.append(
            {
                "index": index,
                "start_sec": float(segment.start),
                "end_sec": float(segment.end),
                "text": text,
            }
        )
    return {
        "language": getattr(info, "language", None),
        "segments": segments,
    }


def main() -> int:
    parser = _build_parser()
    args = parser.parse_args()
    input_path = pathlib.Path(args.input).expanduser().resolve()
    output_path = pathlib.Path(args.output).expanduser().resolve()
    models_dir = pathlib.Path(args.models_dir).expanduser().resolve()
    if not input_path.exists():
        raise FileNotFoundError(f"input audio does not exist: {input_path}")
    models_dir.mkdir(parents=True, exist_ok=True)
    output_path.parent.mkdir(parents=True, exist_ok=True)
    payload = _transcribe(input_path, args.model, models_dir, args.gpu)
    output_path.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except Exception as error:  # pragma: no cover - exercised by Rust command wrappers
        print(str(error), file=sys.stderr)
        raise SystemExit(1)
