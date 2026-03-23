# Coding Standards

## Development Basics

- Use [`uv`](https://github.com/astral-sh/uv) for Python environments and running code. Avoid `python` or `pip` directly.
- Use [`bun`](https://bun.sh/) for Node/React tooling instead of `npm` or `yarn`.
- For Rust services, follow the guidance below so every new component starts from the same baseline.
- Before modifying files, locate applicable policy files with `rg --files -g 'AGENTS.md'`. For each touched directory, follow the closest `AGENTS.md`; fall back to root `AGENTS.md` only when no closer file exists.
- If coding in Python, ensure code is asynchronous-friendly: avoid blocking the event loop, use `async`/`await` for I/O and long-running tasks, and move CPU-bound work off the main loop (e.g., background tasks or executors).
- Split large modules into smaller ones when practical and keep documentation in `*/.agents/implementation` in sync with code.
- Any test running longer than **15 seconds** in local development (using `run-tests.sh`) should be refactored or scoped down. GitHub Actions CI may enforce different limits, but keep local runs fast.
- For Python style:
  - Leave a blank line between the module docstring (or file header comments) and the first import statement.
  - Place each import on its own line.
  - Sort imports within each group (standard library, third-party, project modules) from shortest to longest.
  - Insert a blank line between each import grouping.
  - Avoid inline imports.
  - Place all `from ... import ...` statements after the plain `import ...` group, one per line, sorted shortest to longest, and separated by a blank line from the preceding imports.
  - Keep chained print helpers such as `await bot.print.print("message")` on a single physical line so logging remains easy to grep; refactor helper variables instead of wrapping the await call.
  - When preparing helper values for these logs, keep the entire expression on a single line as well (for example, `log_message = "..."`). Avoid wrapping string construction or dictionary literals across multiple physical lines when the content fits on one line.
  - Keep every function or method signature on a single line. If the parameters do not comfortably fit, refactor the API or consolidate arguments rather than wrapping the definition.
  - Single-line statements (especially logging calls) must remain on one physical line when they fit within the repository's style limits—adjust helper variables or message text instead of breaking across lines.
- For Python code, favour explicit, step-by-step control flow. Straightforward single-line expressions are fine when readable, but break complex logic into intermediate variables with descriptive names.
- Keep commit and pull-request messages in the `[TYPE] Title` format.
- When a build retry occurs, GitHub Actions may emit an automatic commit titled `"Applying previous commit."`; this does not replace the need for clear `[TYPE]` commit messages.

### Configuration and Secrets Policy (Repository-wide)

- Do not introduce project-defined environment variables for application behavior.
- Do not store secrets in environment variables.
- All app settings (including log levels, timeouts, IDs, feature flags, and secrets) must come from repository-managed config files.
- Approved configuration backend allowlist: repository-managed config files only.
- Treat `.env`, Docker `ENV`, Compose `environment`, and `std::env`-driven app config as disallowed patterns for this repository.
- If a value controls this project’s behavior, it belongs in config, not env.
- Environment variables outside our control (for example, OS/runtime-provided values like `PATH` and `HOME`) are acceptable only as platform/runtime context, not as project configuration inputs.
- When migrating old env-based behavior, remove env usage and do not add compatibility fallbacks.

### Rust Development Basics

- Install the stable Rust toolchain with `rustup` and keep it current (`rustup update`). Ensure `rustfmt` and `clippy` components are present (`rustup component add rustfmt clippy`) and rely on `cargo` for builds, tests, and releases.
- Run `cargo fmt --all` before every commit so rust code stays consistently formatted. Keep `format!` arguments on a single line when they fit and collapse simple `if` chains instead of spreading them across multiple lines.
- Lint Rust code with `cargo clippy --all-targets --all-features -- -D warnings` at the same cadence as Python linting—when you start work, before requesting review, and prior to every commit. Prefer method references over closures when wiring handlers to keep clippy signal clean.
- Only run `cargo-machete` when explicitly requested: while inside the active Rust project folder (for example, `bloom-hearing-rs/`), run `command -v cargo-machete >/dev/null 2>&1 || cargo install cargo-machete` and then `cargo machete --with-metadata --skip-target-dir`.
- Crate names must be prefixed with the project's name (for example, like `bloom-hearing-`, `bloom-hearing-core`). Avoid unsigned integers unless a third-party API demands them; signed types interoperate more safely with existing utilities.
- Tests should compare complete structs or enums rather than single fields to catch regressions as data models evolve. Expand helper assertions only when richer diff output is absolutely necessary.
- When Rust APIs are added, update the relevant `.agents/instructions/` and `.agents/implementation/` docs for that service (e.g., `bloom-hearing-rs/.agents/instructions`). Cross-link those documents back to this section so service-specific rules stay synchronized with the repository-wide defaults.

### Async Runtime Safety (Repository-wide)

- Direct blocking calls are forbidden in runtime-sensitive async Rust paths (for example, event handlers, command handlers, request handlers, and runtime background tasks).
- Blocking work (for example, sync filesystem I/O, compression/archive operations, and CPU-heavy transforms) must run in `tokio::task::spawn_blocking`.
- Do not hold `Mutex`/`RwLock` guards across `.await` in runtime-sensitive async paths.
- Do not hold `Mutex`/`RwLock` guards while executing blocking work.
- `tokio::task::block_in_place` is forbidden in runtime-sensitive bot and service paths.
- Runtime-sensitive async paths must be covered by lint and/or tests that fail when forbidden blocking patterns are introduced.
- Pull requests that introduce direct blocking calls into runtime-sensitive async paths are not merge-ready.

### File Size and Readability (Repository-wide)

- Aim for ~600 lines or fewer per file.
- Split monolithic modules into smaller units when they grow beyond this threshold.
- Keep code well commented and organized for readability.
