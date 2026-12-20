# Zee development

Zee is one Rust desktop application. Keep Git and filesystem invariants in src/workspace.rs, child lifetime and budgets in src/process.rs, provider protocol adapters in src/harness.rs and GitHub transport in src/github.rs. The UI consumes these modules through the FLTK event loop. Background work must return to the UI thread before touching widgets.

- Use only Codex, Claude Code, Antigravity and OpenCode. Use the private v2 API for OpenCode turns and keep Eco as the default. Never substitute another provider or log tokens.
- Keep prompts out of command lines. Preserve local messages and refuse unsafe cleanup or writes.
- Validate the worktree and branch before each turn. Never fall back to the main checkout.
- Run cargo fmt --check, cargo clippy --locked --all-targets -- -D warnings, cargo test --locked and a release build. See [Desktop tests](CONTRIBUTING.md#desktop-tests) for Linux desktop automation.
- Use fixtures and temporary repositories for tests. Never publish issues, comments or PRs as a test.
