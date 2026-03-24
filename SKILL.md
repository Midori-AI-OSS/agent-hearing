---
name: bloom-hearing-setup
description: Configure and validate Bloom Hearing by confirming all high-impact setup decisions first, editing only the fixed config file, and surfacing root-cause errors.
---

# Bloom Hearing setup

Use this skill for first-run setup, config repair, and operator-facing troubleshooting.

## Non-negotiables

- The config target is always `~/.midoriai/bloom-hearing/config.toml`.
- If the file is missing, bootstrap `~/.midoriai/bloom-hearing/` and `config.toml` there, then continue.
- Do not use env vars or invent a `--config` flag.
- LRM-backed behavior stays on `opencode`.
- Before any config edit, run:

```bash
opencode models --verbose
```

- Only set `lrm.review_model` and `lrm.qa_model` to IDs that appear in that output.
- Voice repo sync turns on by repo presence, not by a separate toggle. When configured, mutating `manage-voice` actions use `pull -> edit -> commit -> push`.
- Surface root-cause runtime errors. Do not spend time narrating streaming or thinking events.

## Required user check-in before touching config or running the pipeline

Confirm all of these first:

1. Confirm the fixed config path `~/.midoriai/bloom-hearing/config.toml` and that missing config will be bootstrapped there.
2. Confirm the LRM backend stays `opencode`.
3. Review model: exact ID from `opencode models --verbose`.
4. QA model: exact ID from the same list.
5. Whether review and QA should use the same model.
6. Whether `lrm.review_reasoning_target` and `lrm.qa_reasoning_target` stay at `high`, and whether `lrm.allow_xhigh_if_supported` should stay enabled.
7. Review and QA timeout expectations.
8. Preferred default output format: `json`, `text`, `markdown`, or `answer`.
9. Default transcription resolution tier: `mini`, `low`, `mid`, or `high`.
10. Whether the user wants non-default transcribe settings for `max_seconds`, chunk sizing, overlap, silence thresholds, GPU, diarization, or cache refresh.
11. If they want those transcribe defaults persisted in config, warn that current runtime feedback shows `transcribe_defaults` may not all be honored yet; confirm they still want the config edited.
12. Storage path strategy: keep defaults or change `root_dir`, `cache_dir`, `artifacts_dir`, `logs_dir`, `voices_dir`, `repo_path`, or `profiles_dir`.
13. Voice capture defaults: keep or change sample rate and capture seconds.
14. Validation input file: absolute path.
15. Validation resolution tier: use an explicit `--resolution` during setup.
16. Validation QA source: `auto`, `review`, or `artifacts`.
17. Whether the validation run is full-length or a short window such as `--max-seconds 300`.
18. If it is a short window, confirm they understand later artifact selection is not duration-window-aware yet; avoid mixing short-window and full-length expectations for the same input history.
19. Known-speaker strategy: local-only or repo-backed voice management.
20. If repo-backed: existing remote URL or create a new repo.
21. If creating a repo: GitHub owner, repo name, and visibility.
22. If repo-backed: target branch name.
23. If repo-backed: whether `git` is installed and authenticated.
24. If repo creation or push is requested: whether `gh` is installed and authenticated.
25. If repo-backed: whether the agent should create and push now or only wire config.
26. If repo-backed: confirm the user is OK with mutating `manage-voice` actions using `pull -> edit -> commit -> push`.
27. If repo-backed and the local repo is missing: confirm the user is OK with auto-clone into `~/.midoriai/bloom-hearing/voices/`.
28. Voice repo identity fields: `commit_name`, `commit_email`, and `commit_prefix`.
29. Speaker normalization scope: whether they also want `voice-map` human aliases and character variants set up now, not just speaker profiles.

## Config file to confirm or update

Edit `~/.midoriai/bloom-hearing/config.toml`.

Confirm or update these fields when they matter:

- Top level
  - `schema_version`
- `[runtime]`
  - `default_output_format`
  - `strict_init`
- `[lrm]`
  - `provider`
  - `review_model`
  - `qa_model`
  - `review_reasoning_target`
  - `qa_reasoning_target`
  - `allow_xhigh_if_supported`
  - `review_timeout_sec`
  - `qa_timeout_sec`
- `[transcribe_defaults]`
  - `resolution_tier`
  - `max_seconds`
  - `chunk_target_sec`
  - `chunk_min_sec`
  - `chunk_max_sec`
  - `chunk_overlap_sec`
  - `silence_threshold_db`
  - `min_silence_sec`
  - `gpu`
  - `skip_diarization`
  - `refresh_cache`
- `[paths]`
  - `root_dir`
  - `cache_dir`
  - `artifacts_dir`
  - `logs_dir`
  - `voices_dir`
- `[voices]`
  - `profiles_dir`
  - `default_sample_rate_hz`
  - `default_capture_seconds`
- `[voice_repo]`
  - `remote_url`
  - `repo_path`
  - `branch`
  - `commit_name`
  - `commit_email`
  - `commit_prefix`

## Safe setup run flow

- Start with `init`.
- For first validation, use explicit `--resolution`; do not rely on implicit tier selection.
- Recommended validation order:
  1. `init`
  2. `transcribe`
  3. `review`
  4. `qa`
- If speaker management is in scope, use `manage-voice` and `voice-map` only after the repo and normalization strategy is confirmed.

## Error remediation style

- If `review` or `qa` fails with `LRM_EXECUTION_FAILED` or a message like `opencode run returned no text events`, treat that as a wrapper symptom. Surface the actual `opencode` error, especially model-not-found or provider mismatch, then rerun `opencode models --verbose` and fix `[lrm].review_model` or `[lrm].qa_model`.
- If `qa --source review` says source is missing but extraction for the same resolution already exists, do not default to "rerun transcribe". Tell the user the review artifact is missing or review failed; fix LRM config or runtime, then rerun `review` for the same tier.
- If `init` reports missing dependencies, name the exact missing tool or path problem: `ffmpeg`, `ffprobe`, `opencode`, `git` for repo sync, or write access under `~/.midoriai/bloom-hearing/`.
- If repo-backed voice sync fails, say which step failed: clone, pull, auth, branch checkout, commit, or push.
- Keep messages concrete: what failed, where, and the next command or config field to fix.
