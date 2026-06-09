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

## Runtime guardrails

- Config path is fixed to `~/.midoriai/bloom-hearing/config.toml`.
- Do not use env vars for project behavior and do not invent a `--config` flag.
- Use absolute `--input` paths.

## Usage flow

1. `init` — bootstrap config and verify dependencies
2. `transcribe` — run ASR with faster-whisper
3. `review` — **agent-native**: spawn a fresh sub-agent to clean and format the transcript. Never perform review in the main agent's own context. Write the cleaned markdown back to the same artifact paths that `bloom-hearing review` used.
4. `qa` — **agent-native**: spawn a fresh sub-agent for each question. Never answer QA directly. The sub-agent reads the review or extraction artifact and returns compact JSON with `answer` and `confidence`.

When `qa` depends on review output, keep `review` and `qa` sequential.

## Review (agent-native)

The main agent must delegate review to a fresh sub-agent. Do not process transcripts inline.

1. Read the extraction artifact for the selected input/tier from `~/.midoriai/bloom-hearing/artifacts/runs/`.
2. Spawn a sub-agent with the cleaned-markdown prompt:
   - System: "You clean extracted transcript artifacts deterministically. Preserve meaning, keep speaker labels stable, and do not invent events."
   - Provide the segments JSON from the extraction artifact.
   - Expect cleaned markdown only.
3. Write the sub-agent's output as the review artifact alongside the extraction, using the same pipeline and envelope structure the Rust tooling previously produced. Use `uv run python` (or `python` per the agent's rules) to compose JSON artifacts.

## QA (agent-native)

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

## Storage cleanup

- Safe cleanup (keeps config and voices): remove cache, logs, and artifacts from past runs.
  ```bash
  rm -rf ~/.midoriai/bloom-hearing/cache ~/.midoriai/bloom-hearing/logs ~/.midoriai/bloom-hearing/artifacts
  ```
- Keep `~/.midoriai/bloom-hearing/config.toml` and `~/.midoriai/bloom-hearing/voices` unless you intentionally want a full setup reset.

## Error remediation style

- For missing dependencies, surface the exact missing tool/path (`ffmpeg`, `ffprobe`, `git`, permissions).
- For `qa` sub-agent output missing `confidence`, treat it as a QA output-contract mismatch and retry with a fresh sub-agent.
- If `qa --source review` is missing source while extraction exists, run `review` for the same tier before retrying `qa`.
- If `init` fails dependencies, report the exact missing dependency or path issue.
- If repo-backed sync fails, report the failed step (`clone`, `pull`, `auth`, `branch`, `commit`, `push`).
- Keep messages concrete: what failed, where, and the next command/config field to fix.
