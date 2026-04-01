# Bloom Hearing Setup

Use this guide for first-run setup, config wiring, and validation.

## Quick Start

Run directly from git with `uvx`:

```bash
uvx --from "git+https://github.com/Midori-AI-OSS/agent-hearing" bloom-hearing init --format json
```

## Non-negotiables

- Config path is fixed: `~/.midoriai/bloom-hearing/config.toml`.
- If config is missing, bootstrap `~/.midoriai/bloom-hearing/` and `config.toml`, then continue.
- Do not use env vars for app behavior and do not invent a `--config` flag.
- LRM backend is fixed internally to `opencode` and is not user-configurable.
- Before model-dependent stages, run `opencode models --verbose`.
- Set `lrm.review_model` and `lrm.qa_model` only to IDs present in that output.

## Setup Checklist

Confirm these before editing config or running model-dependent stages:

1. Validation input file absolute path.
2. Review model ID from `opencode models --verbose`.
3. QA model ID from `opencode models --verbose`.
4. Whether review and QA should use the same model.
5. Validation resolution tier (`mini|low|mid|high`) and whether to pass explicit `--resolution`.
6. Validation QA source (`auto|review|artifacts`).
7. Full-length run or short-window run (for example `--max-seconds 300`).
8. Voice strategy: local-only or repo-backed.
9. If repo-backed: remote URL, branch, commit identity fields, and whether clone/push should happen now.

## Config Fields To Set During Setup

Edit `~/.midoriai/bloom-hearing/config.toml` as needed:

- `schema_version`
- `[runtime] default_output_format`
- `[lrm] review_model`
- `[lrm] qa_model`
- `[lrm] review_reasoning_target`
- `[lrm] qa_reasoning_target`
- `[lrm] review_timeout_sec`
- `[lrm] qa_timeout_sec`
- `[lrm] opencode_retry_count` (`6` means 6 automatic retries after the first attempt, for 7 total attempts)
- `[transcribe_defaults] resolution_tier`
- `[transcribe_defaults] max_seconds`
- `[transcribe_defaults] chunk_target_sec`
- `[transcribe_defaults] chunk_min_sec`
- `[transcribe_defaults] chunk_max_sec`
- `[transcribe_defaults] chunk_overlap_sec`
- `[transcribe_defaults] silence_threshold_db`
- `[transcribe_defaults] min_silence_sec`
- `[transcribe_defaults] gpu`
- `[transcribe_defaults] skip_diarization`
- `[transcribe_defaults] refresh_cache`
- `[paths] root_dir`
- `[paths] cache_dir`
- `[paths] artifacts_dir`
- `[paths] logs_dir`
- `[paths] voices_dir`
- `[voices] profiles_dir`
- `[voices] default_sample_rate_hz`
- `[voices] default_capture_seconds`
- `[voice_repo] remote_url`
- `[voice_repo] repo_path`
- `[voice_repo] branch`
- `[voice_repo] commit_name`
- `[voice_repo] commit_email`
- `[voice_repo] commit_prefix`

## First Validation Flow

1. `opencode models --verbose`
2. `bloom-hearing init --format json`
3. `bloom-hearing transcribe --input <abs-path> --resolution <tier> --format json`
4. `bloom-hearing review --input <abs-path> --resolution <tier> --format json`
5. `bloom-hearing qa --input <abs-path> --question "..." --source auto --resolution <tier> --format json`

## Setup Error Handling

- For `LRM_EXECUTION_FAILED`, surface the root opencode/parsing error, then re-check model IDs with `opencode models --verbose`.
- For `qa response missing string field \`confidence\``, treat it as QA output-contract/model mismatch and switch QA model.
- If `qa --source review` is missing data but extraction exists, run `review` for the same tier before retrying `qa`.
- If `init` fails dependencies, report the exact missing tool/path (`ffmpeg`, `ffprobe`, `opencode`, `git`, permissions).
- If repo-backed sync fails, report which step failed (`clone`, `pull`, `auth`, `branch`, `commit`, `push`).
