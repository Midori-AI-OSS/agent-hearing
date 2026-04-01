# Bloom Hearing Runtime Notes

- Python provides the source-first `bloom-hearing` entrypoint and dispatch layer through a PyO3 extension built by `maturin`.
- Each public command is implemented as its own compiled Rust crate under `commands/` and is callable through the PyO3 bridge.
- Shared behavior lives in reusable Rust crates under `crates/`.
- LRM `opencode` runs honor config-backed bounded retries via `lrm.opencode_retry_count` and emit attempt metadata in typed failure diagnostics.
- Prompt assets live in the `bloom-hearing-prompts` crate as JSON files and can be side-loaded from config.
- `transcribe` now shells through the active Python interpreter into `bloom_hearing.asr_runner`, which runs `faster-whisper` and writes extraction JSON consumed by the Rust command layer.
- `manage-voice capture` now records through ffmpeg-backed platform capture plans: Linux prefers PulseAudio by default with ALSA support for explicit device strings, and macOS uses AVFoundation audio capture.
- Host execution is the active validation path today; the PixelArch container track lives under `containers/pixelarch/`.
