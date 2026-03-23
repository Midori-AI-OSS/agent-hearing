# Midori AI Bloom Hearing

Source-first hearing pipeline runner built from the repository contract in `.agents/plans/hearing-tools-spec.md`.

## Source-First Usage

Run from git with `uvx`:

```bash
uvx --from "git+https://github.com/<org>/agent-hearing" bloom-hearing init --format json
```

Local development uses `uv` + `maturin` + `PyO3` + `cargo`:

```bash
uv sync
uv run maturin develop
uv run bloom-hearing --version
```

## Command Set

- `init`
- `transcribe`
- `review`
- `qa`
- `voice-map`
- `manage-voice`

## Configuration Contract

- Config path: `~/.midoriai/bloom-hearing/config.toml`
- Missing config bootstraps defaults and continues.
- LRM-backed review and QA use `opencode` only.
- Mutating `manage-voice` actions auto-sync as `pull -> edit -> commit -> push` when `voice_repo` is configured.
