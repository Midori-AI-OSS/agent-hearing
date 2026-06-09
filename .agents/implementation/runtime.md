# Bloom Hearing Runtime Notes

- Python provides the source-first `bloom-hearing` entrypoint and dispatch layer through a PyO3 extension built by `maturin`.
- Each public command is implemented as its own compiled Rust crate under `commands/` and is callable through the PyO3 bridge.
- Shared behavior lives in reusable Rust crates under `crates/`.
- Review and QA are agent-native: the main agent spawns fresh sub-agents per the SKILL.md instructions. The Rust codebase does not call LLM backends.
- Prompt templates for review and QA live in SKILL.md, not in compiled assets.
- `transcribe` shells through the active Python interpreter into `bloom_hearing.asr_runner`, which runs `faster-whisper` and writes extraction JSON consumed by the Rust command layer.
- `manage-voice capture` records through ffmpeg-backed platform capture plans: Linux prefers PulseAudio by default with ALSA support for explicit device strings, and macOS uses AVFoundation audio capture.
- Host execution is the active validation path today; the PixelArch container track lives under `containers/pixelarch/`.
