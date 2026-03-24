# Bloom Hearing Build Plan

## Goals

- Build from one planning source: `.agents/plans/hearing-tools-spec.md`.
- Use Python + Rust with source-first execution via `uvx --from "git+..."`.
- Keep behavior deterministic, testable, and aligned to the planning file.

## Core Constraints

- Fixed command set: `init`, `transcribe`, `review`, `qa`, `voice-map`, `manage-voice`.
- Config/bootstrap, resolution tiers, lane isolation, and error contracts must match the planning file.
- LRM output from `opencode` must be tested directly, and prompt authoring must be side-load friendly via a `prompts` crate with JSON prompt files.
- Mutating voice operations must clone if missing, then run `pull -> edit -> commit -> push` when repo sync is configured.
- Supported platforms out of the box: Linux and macOS only.

## Architecture Rules

- Each command is its own compiled crate.
- Reusable logic is shared through reusable crates (no copy/paste between command crates).
- Add a dedicated `prompts` crate that stores prompt definitions in JSON and is consumable by command crates.
- Keep Python as orchestration/entrypoint layer and Rust crates as core compiled implementation units.

## Backlog Method

- Do not run a separate manual section-by-section extraction pass.
- Use `.agents/plans/hearing-tools-spec.md` directly as the implementation backlog.
- For each task, reference the exact planning-file requirement(s) before coding.

## Build Passes

### Pass A - Foundation

- Bootstrap mixed Python + Rust layout and crate boundaries.
- Implement config discovery/bootstrap and base JSON envelope/exit-code framework.
- Implement `init` with dependency/path/config validation.

### Pass B - Transcription Core

- Implement `transcribe` resolution lanes (`mini|low|mid|high`).
- Persist deterministic metadata (`input_fingerprint`, `resolution_tier`, `asr_model`) in required paths.
- Enforce resolution validation and lane contract behavior.

### Pass C - Review and QA Contracts

- Implement `review` explicit/implicit lane selection behavior.
- Implement `qa` source policy for `auto|review|artifacts` with deterministic tie-breaks.
- Enforce required error/warning behavior for missing/mismatched lane artifacts.

### Pass D - Voice Management and Sync

- Implement `voice-map` action behavior.
- Implement `manage-voice` lifecycle actions and repo sync flow.
- Enforce clone-if-missing and sync failure guarantees.

### Passes E to Z - Hardening and Expansion

- Continue in incremental passes for test coverage, refactors, performance, ergonomics, and contract hardening.
- Add a PixelArch test container track for reproducible validation; until that is ready, host-based execution is allowed.
- Ensure the program fully adheres to reusability rules, is optimized, and meets all planning-file requirements before each pass is accepted.
- Every pass must include an internal grading step where the worker spawns an evaluator sub-agent (for example `clarity-checker`) and receives a score out of 1000.
- Grading weights:
  - planning file conformance = 2x weight
  - `plan.md` conformance = 1x weight
- Grade reports must be archived per pass before moving forward.

## Verification Gates (Per Pass)

- Replay requirement trace checklist from planning-file acceptance criteria.
- Replay scenario acceptance checks and command contract checks relevant to the pass.
- Verify output envelope, error code stability, and artifact path contracts.
- Verify lane isolation and mismatch behavior where applicable.
- Do not advance until current pass gates are green and graded.

## Documentation Scope (Current)

- README should include source-first `uvx --from "git+..."` usage.
- Do not add release-style usage right now.
- Do not build the full skill workflow now.
- Create a placeholder `SKILL.md` in repo root with requested wishes and future intent notes.

## Worker Orchestration Model

- Use one primary worker that loops over the single planning file in `.agents/plans`.
- That worker can spawn its own sub-agents for focused execution and grading.
- Coordinator role stays in standby/review mode for user-directed updates.

## Risks and Mitigations

- Spec drift -> enforce per-pass acceptance replay and grading archive.
- Environment drift between machines -> prioritize PixelArch containerization track and keep host preflight checks active until container is ready.
- Crate sprawl -> enforce shared reusable crates and clear ownership boundaries.
- Prompt maintenance drift -> centralize prompt JSON in `prompts` crate with tests.
- Linux/macOS parity gaps -> run both platform checks before pass completion.
- Deterministic output regressions -> lock with envelope/error/lane contract tests every pass.
