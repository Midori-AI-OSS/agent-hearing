# Bloom Hearing Runtime Notes

- Python provides the source-first `bloom-hearing` entrypoint and dispatch layer through a PyO3 extension built by `maturin`.
- Each public command is implemented as its own compiled Rust crate under `commands/` and is callable through the PyO3 bridge.
- Shared behavior lives in reusable Rust crates under `crates/`.
- Prompt assets live in the `bloom-hearing-prompts` crate as JSON files and can be side-loaded from config.
- Host execution is the active validation path today; the PixelArch container track lives under `containers/pixelarch/`.
