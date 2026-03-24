# Config-Only Retest: Copilot GPT-5.4-mini 5-Min Smoke (2026-03-24)

## What I changed

- Edited only `~/.midoriai/bloom-hearing/config.toml`.
- Kept `lrm.provider = "opencode"` (backend CLI selector, not a model-family restriction).
- Updated:
- `lrm.review_model = "github-copilot/gpt-5.4-mini"`
- `lrm.qa_model = "github-copilot/gpt-5.4-mini"`

## Smoke test run

Input:
- `/home/lunamidori/nfs/Midori-AI-Github/dnd-notes/campaigns/yet-to-be-named/chars/echo/notetaker/notes/2026-03-13/yet to be named.m4a`

Commands and exits:
- `init --format json` -> `0`
- `transcribe --resolution high --max-seconds 300 --format json` -> `0`
- `review --resolution high --format json` -> `0`
- `qa --source review --resolution high --format json` -> `1`
- `qa --source artifacts --resolution high --format json` -> `1`

## Results and issues

1. Stage-1 and stage-2 succeeded.
- Transcribe output confirmed `duration_sec: 300.0`.
- Review output succeeded with explicit `high` selection.

2. Stage-3 QA failed on strict response schema.
- Error: `LRM_EXECUTION_FAILED`
- Message: `qa response missing string field \`confidence\``
- This happened both with `--source review` (rerun after review completion) and `--source artifacts`.

3. The first QA attempt failed with `RESOLUTION_SOURCE_MISSING` because QA was launched in parallel with review.
- After rerunning QA sequentially (after review finished), that error changed to the schema error above.

4. Direct xhigh probe for the requested model succeeded outside the pipeline.
- `opencode run --model github-copilot/gpt-5.4-mini --variant xhigh ...` returned a valid `text` event payload and exit `0`.

5. True-xhigh inside the current pipeline path is still not provable from run artifacts.
- Review/QA outputs do not include variant-used metadata.
- Clarification: `lrm.provider = "opencode"` in this project means the `opencode` CLI backend is used. It does not require models to appear under an `opencode/*` namespace.
- `opencode models github-copilot --verbose` showed `gpt-5.4-mini` and `xhigh`, and direct `opencode run --variant xhigh` succeeded.

## Feedback to implementers

- Good progress: moving model IDs to copilot removed prior model-not-found failures in review.
- Remaining blocker is QA output-contract compatibility for this model path.
- The QA parser currently requires both `answer` and `confidence`; if prompt/model returns only answer-like text, QA hard-fails.
- If “true xhigh” must be auditable, include variant-used in review/qa result payloads and artifact pipeline JSON.

## Evidence locations

- Report-local evidence folder:
- `.feedback/evidence/2026-03-24-copilot-gpt-5.4-mini-5min/`
- Zip bundle:
- `.feedback/evidence/2026-03-24-copilot-gpt-5.4-mini-5min.zip`

Key files:
- `.feedback/evidence/2026-03-24-copilot-gpt-5.4-mini-5min/config.before.toml`
- `.feedback/evidence/2026-03-24-copilot-gpt-5.4-mini-5min/config.after.toml`
- `.feedback/evidence/2026-03-24-copilot-gpt-5.4-mini-5min/init.stdout`
- `.feedback/evidence/2026-03-24-copilot-gpt-5.4-mini-5min/transcribe.stdout`
- `.feedback/evidence/2026-03-24-copilot-gpt-5.4-mini-5min/review.stdout`
- `.feedback/evidence/2026-03-24-copilot-gpt-5.4-mini-5min/qa-rerun.stdout`
- `.feedback/evidence/2026-03-24-copilot-gpt-5.4-mini-5min/qa-artifacts.stdout`
- `.feedback/evidence/2026-03-24-copilot-gpt-5.4-mini-5min/opencode-xhigh-probe.stdout`
- `.feedback/evidence/2026-03-24-copilot-gpt-5.4-mini-5min/opencode-models-opencode.stdout`
- `.feedback/evidence/2026-03-24-copilot-gpt-5.4-mini-5min/opencode-models-github-copilot.stdout`
