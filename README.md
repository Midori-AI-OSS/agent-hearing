# Midori AI Bloom Hearing

Hearing skill runner.

## Source-First Usage

Run from git with `uvx`:

```bash
uvx --from "git+https://github.com/<org>/agent-hearing" bloom-hearing init --format json
```

Local development uses `uv` + `maturin` + `PyO3` + `cargo`:

```bash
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
