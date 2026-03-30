---
name: bloom-hearing
description: Use Bloom Hearing for day-to-day usage and troubleshooting. For first-run setup or config work, start with setup.md.
---

# Bloom Hearing skill

Use this file for ongoing usage and troubleshooting.

For first-run setup, config wiring, or initial validation, read `setup.md` first.

## Usage

Run directly from git with `uvx`:

```bash
uvx --from "git+https://github.com/Midori-AI-OSS/agent-hearing" bloom-hearing
```

## Runtime guardrails

- Config path is fixed to `~/.midoriai/bloom-hearing/config.toml`.
- Do not use env vars for project behavior and do not invent a `--config` flag.
- LRM backend is fixed internally to `opencode`.
- Before model-dependent stages, run `opencode models --verbose` and use listed IDs for `lrm.review_model` and `lrm.qa_model`.
- Use absolute `--input` paths.

## Usage flow

1. `init`
2. `transcribe`
3. `review`
4. `qa`

When `qa` depends on review output, keep `review` and `qa` sequential.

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

- For `LRM_EXECUTION_FAILED` or `opencode run returned no text events`, surface the root `opencode` or parser error first, then re-check models with `opencode models --verbose`.
- For `qa response missing string field \`confidence\``, treat it as QA output-contract/model mismatch and switch QA model.
- If `qa --source review` is missing source while extraction exists, fix/rerun `review` for the same tier before rerunning `qa`.
- If `init` fails dependencies, report the exact missing dependency or path issue.
- If repo-backed sync fails, report the failed step (`clone`, `pull`, `auth`, `branch`, `commit`, `push`).
- Keep messages concrete: what failed, where, and the next command/config field to fix.
