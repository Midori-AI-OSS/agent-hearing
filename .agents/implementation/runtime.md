# Bloom Hearing Runtime Notes

- Python PyO3 entrypoint dispatches to Rust command crates under `commands/`.
- Shared behavior lives in reusable crates under `crates/`.
- Review and QA are handled by spawning fresh sub-agents. No LLM backends in Rust.
- Prompt templates live in SKILL.md.
- `transcribe` runs faster-whisper via Python; `manage-voice capture` records through ffmpeg.
