# Midori AI Bloom Hearing

Bloom Hearing is a source-first CLI pipeline for speech-to-artifact processing and QA.

## Source-First Usage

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

- Keep `[lrm].provider = "opencode"` and set `review_model` and `qa_model` to IDs returned by `opencode models --verbose`.

## Local Development

This repo uses `uv` + `maturin` + `PyO3` + `cargo`.

```bash
uv run maturin develop
uv run bloom-hearing --version
```
