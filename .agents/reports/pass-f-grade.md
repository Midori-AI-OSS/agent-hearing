# Pass F Grade

- Date: 2026-03-24
- Evaluator tasks attempted:
  - `ses_2e2314430ffeLJsgZUY1KrTBEI`
  - `ses_2e2258a26ffeJFeoiKrKOizP93`
- Final grading basis: manual evidence audit after the evaluator tasks returned no usable output
- Planning-file conformance: 955/1000
- `plan.md` conformance: 945/1000
- Weighted score: 952/1000
- Verdict: functionally complete on Linux; macOS evidence still blocked

## Evidence

- `src/bloom_hearing/asr_runner.py`
- `commands/bloom-hearing-transcribe/src/asr.rs`
- `commands/bloom-hearing-transcribe/src/lib.rs`
  - placeholder transcript generation replaced with real `faster-whisper` execution through the active Python runtime
- `crates/bloom-hearing-voice/src/profiles.rs`
- `commands/bloom-hearing-manage-voice/src/lib.rs`
  - `capture` now records through ffmpeg-backed platform capture plans for Linux (`pulse` / `alsa`) and macOS (`avfoundation`)
- `commands/bloom-hearing-manage-voice/src/tests.rs`
  - coverage for device/seconds/sample-rate propagation and post-edit push failure preserving local state
- `commands/bloom-hearing-qa/src/lib.rs`
- `commands/bloom-hearing-qa/src/selection.rs`
  - qa selection logic split out; main lib is back under the readability target

## Gate Evidence

- `cargo fmt --all` ✅
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` ✅
- `cargo test --workspace --all-targets` ✅
- `uv sync` ✅
- `uv run maturin develop` ✅
- `uv run python -c "import bloom_hearing._native as native; print(native.commands())"` ✅
- `uv run bloom-hearing --version` ✅
- `HOME="/tmp/agent-hearing-home-init" uv run bloom-hearing init --format json` ✅
- `HOME="/tmp/agent-hearing-home-transcribe" uv run bloom-hearing transcribe --input "/tmp/agent-hearing-asr-demo/jfk.flac" --resolution mini --format json` ✅
  - produced a real transcript beginning with `And so my fellow Americans...`
- `HOME="/tmp/agent-hearing-home-capture" uv run bloom-hearing manage-voice capture --speaker demo --seconds 1 --device "pulse:alsa_input.usb-Generic_Razer_Seiren_V3_Chroma_UC2417L07500174-00.analog-stereo" --sample-rate 22050 --format json` ✅
  - `ffprobe` confirmed `pcm_s16le`, mono, `22050` Hz, `1.006259` seconds
  - `volumedetect` reported `mean_volume: -36.5 dB`, `max_volume: -25.0 dB`

## Remaining Gap

- There is still no actual macOS execution evidence in this repository state.
- `gh api repos/Midori-AI-OSS/agent-hearing/actions/workflows` returned zero workflows, and `gh api repos/Midori-AI-OSS/agent-hearing/actions/runs?per_page=20` returned zero runs, so CI runner evidence is not currently available.
