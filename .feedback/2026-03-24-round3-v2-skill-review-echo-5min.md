# Round 3 Feedback: V2 Skill + Echo 5-Min Smoke (2026-03-24)

## Scope

- Review target: updated `SKILL.md` in this repo.
- Runtime scope: first 5 minutes only.
- Input used:
  `/home/lunamidori/nfs/Midori-AI-Github/dnd-notes/campaigns/yet-to-be-named/`
  `chars/echo/notetaker/notes/2026-03-13/yet to be named.m4a`
- Config path: `~/.midoriai/bloom-hearing/config.toml`
- Config backend: `lrm.provider = "opencode"`
- Source-code edits: none.

## Commands and exits

- `opencode models --verbose` -> `0`
- `uv run bloom-hearing init --format json` -> `0`
- `uv run bloom-hearing transcribe --resolution high --max-seconds 300` -> `0`
- `uv run bloom-hearing review --resolution high --format json` -> `0`
- `uv run bloom-hearing qa --source review --resolution high` -> `1`
- `uv run bloom-hearing qa --source artifacts --resolution high` -> `1`
- `opencode models github-copilot --verbose` -> `0`
- `opencode run --model github-copilot/gpt-5.4-mini --variant xhigh` -> `0`

## Findings

- High: stage-3 QA still fails on schema contract.
- Evidence: both QA sources returned `LRM_EXECUTION_FAILED` with
  `qa response missing string field \`confidence\``.
- Impact: blocker is QA output-contract compatibility, not stage-1/2.

- Medium: QA emits run IDs but no run artifact directories are created.
- Error payload run IDs:
  `aea20d1ca0ee52a1`
  `b75ed012d7b76984`
- Neither exists under `~/.midoriai/bloom-hearing/artifacts/runs/`.
- Impact: reduced post-failure forensics and traceability.

- Medium: `SKILL.md` now correctly explains provider semantics and ordering,
  but it does not explicitly require QA schema compatibility checks.
- Result: operators can pick an advertised model ID and still repeatedly hit
  the same `confidence` hard-fail.

- Low: the 29-item check-in is heavy for repeated smoke runs.
- A compact smoke-run checklist would reduce operator overhead.

## Smoke outcome

- Transcribe passed and respected cap: `duration_sec = 300.0`.
- Review passed with explicit high-tier selection.
- QA remains blocked on required `confidence` field.
- Direct `opencode` xhigh probe succeeded, so backend/model access is not
  the failing point.

## Recommended fixes

- Add a QA contract preflight that verifies both `answer` and `confidence`
  string fields for the selected QA model.
- On QA failure, always persist
  `artifacts/runs/<qa_run_id>/pipeline.json` with raw response and parse
  diagnostics.
- Decide QA parser policy:
  strict + retry for malformed schema, or fallback `confidence` with warning.
- Add a short smoke profile in `SKILL.md` for repeat validation runs.

## Evidence bundle

- Folder:
  `.feedback/evidence/2026-03-24-round3-copilot-gpt-5.4-mini-5min-clean/`
- Zip:
  `.feedback/evidence/2026-03-24-round3-copilot-gpt-5.4-mini-5min-clean.zip`

Key files:

- `.feedback/evidence/2026-03-24-round3-copilot-gpt-5.4-mini-5min-clean/`
  `stage_exits.txt`
- `.feedback/evidence/2026-03-24-round3-copilot-gpt-5.4-mini-5min-clean/`
  `init.stdout`
- `.feedback/evidence/2026-03-24-round3-copilot-gpt-5.4-mini-5min-clean/`
  `transcribe.stdout`
- `.feedback/evidence/2026-03-24-round3-copilot-gpt-5.4-mini-5min-clean/`
  `review.stdout`
- `.feedback/evidence/2026-03-24-round3-copilot-gpt-5.4-mini-5min-clean/`
  `qa-review.stdout`
- `.feedback/evidence/2026-03-24-round3-copilot-gpt-5.4-mini-5min-clean/`
  `qa-artifacts.stdout`
- `.feedback/evidence/2026-03-24-round3-copilot-gpt-5.4-mini-5min-clean/`
  `opencode-models-github-copilot.txt`
- `.feedback/evidence/2026-03-24-round3-copilot-gpt-5.4-mini-5min-clean/`
  `opencode-xhigh-probe.jsonl`
- `.feedback/evidence/2026-03-24-round3-copilot-gpt-5.4-mini-5min-clean/`
  `qa-run-artifact-check.txt`
