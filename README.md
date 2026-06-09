# Midori AI Bloom Hearing

Bloom Hearing is a source-first CLI pipeline for speech-to-artifact processing and QA.

## Setup

For first-run setup and agent onboarding, use `setup.md`.

## Usage

Run directly from git with `uvx`:

```bash
uvx --from "git+https://github.com/Midori-AI-OSS/agent-hearing" bloom-hearing
```

## Local Development

This repo uses `uv` + `maturin` + `PyO3` + `cargo`.

```bash
uv sync
uv run maturin develop
uv run bloom-hearing --version
```
