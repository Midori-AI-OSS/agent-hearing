# Bloom Hearing Setup

Use this guide for first-run setup, config wiring, and validation.

## Quick Start

Run directly from git with `uvx`:

```bash
uvx --from "git+https://github.com/Midori-AI-OSS/agent-hearing" bloom-hearing init --format json
```

Run `init` exactly once per install. It bootstraps the config directory and validates dependencies.

## Non-negotiables

- Config path is fixed: `~/.midoriai/bloom-hearing/config.toml`.
- If config is missing, bootstrap `~/.midoriai/bloom-hearing/` and `config.toml`, then continue.
- Do not use env vars for app behavior and do not invent a `--config` flag.
- Use absolute `--input` paths.

## Setup Checklist

Confirm these before editing config or running model-dependent stages:

1. Validation input file absolute path.
2. Validation resolution tier (`mini|low|mid|high`) and whether to pass explicit `--resolution`.
3. Full-length run or short-window run (for example `--max-seconds 300`).
4. Voice strategy: local-only or repo-backed.
5. If repo-backed: remote URL, branch, commit identity fields, and whether clone/push should happen now.

## Config Fields To Set During Setup

Edit `~/.midoriai/bloom-hearing/config.toml` as needed. Key sections:

- `schema_version`
- `[runtime]` — output format defaults
- `[transcribe_defaults]` — resolution tier, chunk/silence/GPU settings, diarization, cache
- `[paths]` — root, cache, artifacts, logs, voices directories
- `[voices]` — profiles dir, default sample rate and capture seconds
- `[voice_repo]` — remote URL, repo path, branch, commit identity

## First Validation Flow

1. `bloom-hearing init --format json`
2. `bloom-hearing transcribe --input <abs-path> --resolution <tier> --format json`
3. Review: spawn a fresh sub-agent (see SKILL.md) to clean the transcript
4. QA: spawn a fresh sub-agent (see SKILL.md) to answer questions about the transcript

## Agent Skill Install Handoff

Let your agent install this skill — send this instruction:

```markdown
Clone down this repo `https://github.com/Midori-AI-OSS/agent-hearing` then review your `skill-creator` skill, install this skill from the repo. Go do what `setup.md` says to do.
```

## Setup Error Handling

- For review failures, retry with a fresh sub-agent using the same prompt and artifact.
- For QA output-contract mismatch, retry with a fresh sub-agent.
- If `qa --source review` is missing data but extraction exists, run review for the same tier before retrying `qa`.
- If `init` fails dependencies, report the exact missing tool/path (`ffmpeg`, `ffprobe`, `git`, permissions).
- If repo-backed sync fails, report which step failed (`clone`, `pull`, `auth`, `branch`, `commit`, `push`).
