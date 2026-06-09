---
name: bloom-hearing
description: Use Bloom Hearing for day-to-day usage and troubleshooting. 
---

# Bloom Hearing skill

Use this file for ongoing usage and troubleshooting.

## Usage

Run directly from git with `uvx`:

```bash
uvx --from "git+https://github.com/Midori-AI-OSS/agent-hearing" bloom-hearing
```

Config path is fixed to `~/.midoriai/bloom-hearing/config.toml`. Use absolute `--input` paths.

## Usage flow

1. `transcribe` — run ASR with faster-whisper
2. `review` — spawn a fresh sub-agent to clean the transcript. Write the cleaned markdown to the artifact path.
3. `qa` — spawn a fresh sub-agent per question. The sub-agent returns compact JSON with `answer` and `confidence`.

When `qa` depends on review output, keep `review` and `qa` sequential.

## Review

The main agent must delegate review to a fresh sub-agent. Do not process transcripts inline.

1. Read the extraction artifact for the selected input/tier from `~/.midoriai/bloom-hearing/artifacts/runs/`.
2. Spawn a sub-agent with the cleaned-markdown prompt:
   - System: "You clean extracted transcript artifacts deterministically. Preserve meaning, keep speaker labels stable, and do not invent events."
   - Provide the segments JSON from the extraction artifact.
   - Expect cleaned markdown only.
3. Write the sub-agent's output as the review artifact alongside the extraction, using the same pipeline and envelope structure the Rust tooling previously produced. Use `uv run python` (or `python` per the agent's rules) to compose JSON artifacts.

## QA

The main agent must delegate each QA question to a fresh sub-agent. Never answer questions directly.

1. Identify the source artifact (review output or raw extraction).
2. Spawn a sub-agent with the QA prompt:
   - System: "You answer questions using only the provided hearing artifacts. Be concise and deterministic. If evidence is weak, say so directly in answer and lower confidence. Do not reply conversationally."
   - Provide the artifact text and the question.
   - Expect exactly one compact JSON object: `{"answer":"<string>","confidence":"<string>"}`.
3. Collect and present the sub-agent's response. If the sub-agent produces invalid JSON or is missing required keys, retry with a fresh sub-agent (up to 5 repair attempts).

## Source and resolution behavior

- Use explicit `--resolution` when you need deterministic lane selection.
- Use `qa --source review` only after a matching review artifact exists.
- If a run uses a short window such as `--max-seconds 300`, do not mix those expectations with full-length history for the same input.

## Voice operations

- Repo sync is enabled by repo presence, not by a separate toggle.
- Mutating `manage-voice` actions follow `pull -> edit -> commit -> push` when repo-backed.

## Troubleshooting

- For missing dependencies, surface the exact missing tool/path (`ffmpeg`, `ffprobe`, `git`, permissions).
- For `qa` sub-agent output missing `confidence`, retry with a fresh sub-agent.
- If QA source is missing but extraction exists, run review for that tier before retrying QA.
