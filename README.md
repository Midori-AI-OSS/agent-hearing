# Midori AI Bloom Hearing

Bloom Hearing is a source-first CLI pipeline for speech-to-artifact processing and QA.

## Setup

For first-run setup and agent onboarding, use `setup.md`.

## Usage

Run directly from git with `uvx`:

```bash
uvx --from "git+https://github.com/Midori-AI-OSS/agent-hearing" bloom-hearing init --format json
```

## Configuration

- Config file: `~/.midoriai/bloom-hearing/config.toml`
- Before model-dependent runs, verify available models:

```bash
opencode models --verbose
```

- Set `review_model` and `qa_model` to IDs returned by `opencode models --verbose`.

## Agent Skill Install Handoff

Let your `agent` / `OpenClaw` / `OpenCode` swarm install this skill for you, send this on over to them

```markdown
Clone down this repo `https://github.com/Midori-AI-OSS/agent-hearing` then review your `skill-creator` skill, install this skill from the repo. Go do what `setup.md` says to do.
```

## Local Development

This repo uses `uv` + `maturin` + `PyO3` + `cargo`.

```bash
uv run maturin develop
uv run bloom-hearing --version
```
