# V2 Skill Review + Echo 5-Minute Pipeline Test (2026-03-24)

## Scope

- Target repo: `/home/lunamidori/m2_drive/MessingAround/agent-hearing`
- Audio input: `/home/lunamidori/nfs/Midori-AI-Github/dnd-notes/campaigns/yet-to-be-named/chars/echo/notetaker/notes/2026-03-13/yet to be named.m4a`
- Requested runtime scope: first 5 minutes only (`--max-seconds 300`)
- Resolution: `high`
- Pipeline exercised: `init -> transcribe -> review -> qa`

## Command Outcomes

- `uv run bloom-hearing init --format json` -> exit `0`
- `uv run bloom-hearing transcribe --input ... --resolution high --max-seconds 300 --format json` -> exit `0`
- `uv run bloom-hearing review --input ... --resolution high --format json` -> exit `1`
- `uv run bloom-hearing qa --input ... --resolution high --source review --question "Summarize the first five minutes." --format json` -> exit `1`
- Diagnostic probes:
- `qa --source artifacts` -> exit `1`
- `qa --source auto` -> exit `1`

## What Failed and How

1. `review` failed with `LRM_EXECUTION_FAILED`.
- Error payload: `opencode run returned no text events`.
- Artifact: `/home/lunamidori/.midoriai/bloom-hearing/artifacts/runs/fcfdd7b41f5707ac/error.json`

2. `qa --source review` failed with `RESOLUTION_SOURCE_MISSING`.
- Message instructed rerunning transcribe for `high` tier even though a `high` extraction existed from the same run.
- Artifact: `/home/lunamidori/.midoriai/bloom-hearing/artifacts/runs/670aacf64c32694d/error.json`

3. `qa --source artifacts` and `qa --source auto` both failed with `LRM_EXECUTION_FAILED`.
- Same message: `opencode run returned no text events`.
- This confirms failure is not only review-path selection; it also occurs when QA reads extraction text directly.

4. Direct `opencode` probe surfaced the root runtime mismatch.
- Command: `opencode run --format json --model openai/gpt-oss-20b --variant high 'Reply with exactly: hello'`
- Process exit code was `0`, but stdout contained an error event:
- `{"type":"error", ... "message":"Model not found: openai/gpt-oss-20b."}`
- Stderr included `ProviderModelNotFoundError`.

## Findings (Severity-Ranked)

### High

1. Default LRM model IDs in config are not valid for the configured provider (`openai`) in this environment.
- Config currently sets:
- `[lrm] review_model = "openai/gpt-oss-20b"`
- `[lrm] qa_model = "openai/gpt-oss-120b"`
- File: `/home/lunamidori/.midoriai/bloom-hearing/config.toml`
- `opencode models openai --verbose` output did not include those IDs.
- Impact: `review` and `qa` fail out of the box.

2. `opencode` error events are collapsed into a generic message.
- `run_prompt` checks process success and then only extracts `type == "text"` events.
- File: `crates/bloom-hearing-opencode/src/lib.rs`
- Behavior: when `opencode` returns an error event with exit `0`, user sees only `opencode run returned no text events`.
- Impact: root cause is obscured and remediation is slower.

### Medium

1. `qa --source review` remediation guidance is inaccurate when review is missing but extraction exists.
- Observed message: `No source found for resolution tier 'high'. Rerun transcribe --resolution high`.
- In this test, transcribe had already succeeded for `high`.
- Likely better guidance: rerun `review` or fix LRM config/runtime.

2. Subcommand help exits with status `2` instead of `0`.
- Example: `uv run bloom-hearing review --help` returns help text but exits `2`.
- Parse handling location: `commands/bloom-hearing-transcribe/src/lib.rs` pattern also used in other command crates.
- Impact: breaks scripts/automation that treat help as successful command execution.

3. `transcribe_defaults` are only partially consumed.
- Runtime uses config fallback for `resolution_tier`.
- Other defaults (`max_seconds`, chunk settings, silence, gpu/diarization flags) are hardcoded CLI defaults.
- Impact: config values may appear authoritative but are ignored for most transcribe behavior.

4. Review/QA selection is not duration-window aware.
- Selection is fingerprint + resolution tier + recency (`candidate_cmp` on timestamp/run id).
- It does not include `duration_sec` in candidate ranking/selection.
- Impact: if full-length and 5-minute artifacts share fingerprint/tier history, downstream steps can bind to unintended artifacts.

### Low

1. Root `SKILL.md` is still placeholder-only.
- File: `SKILL.md`
- Impact: workflow expectations are not codified for operators/agents.

## Positive Signals from This Run

- 5-minute cap worked correctly.
- `transcribe` result reported `duration_sec: 300.0`, `chunk_count: 6`, and wrote extraction JSON:
- `/home/lunamidori/.midoriai/bloom-hearing/cache/339c8941e389145a4749964b40e2786e2f240b51b5744e10e241c0157346221f/extraction.json`

## Recommended Next Fix Order

1. Fix LRM model configuration and add `init` validation that provider/model exists.
2. Improve `opencode` response parsing to handle and surface `type:error` payloads.
3. Correct `qa --source review` failure messaging to recommend review/LRM remediation when extraction exists.
4. Normalize `--help` exit behavior to `0`.
5. Either consume all `transcribe_defaults` config keys or remove keys that are intentionally non-functional.
6. Add duration/window-aware artifact selection metadata to prevent stale/full-length mismatches.

## Evidence Files

- Evidence folder (repo-local): `.feedback/evidence/2026-03-24-bh-test/`
- Evidence zip (repo-local): `.feedback/evidence/2026-03-24-bh-test.zip`
- Key files:
- `.feedback/evidence/2026-03-24-bh-test/init.stdout`
- `.feedback/evidence/2026-03-24-bh-test/transcribe.stdout`
- `.feedback/evidence/2026-03-24-bh-test/review.stdout`
- `.feedback/evidence/2026-03-24-bh-test/qa.stdout`
- `.feedback/evidence/2026-03-24-bh-test/qa-artifacts.stdout`
- `.feedback/evidence/2026-03-24-bh-test/qa-auto.stdout`
- `.feedback/evidence/2026-03-24-bh-test/opencode-probe.stdout`
- `.feedback/evidence/2026-03-24-bh-test/opencode-probe.stderr`
- `.feedback/evidence/2026-03-24-bh-test/opencode-models-openai.stdout`
