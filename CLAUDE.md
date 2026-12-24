# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

`unpushed` is a Rust TUI/CLI that shows unpushed commits and dirty state across all git checkouts exactly one level below a directory — or, when that directory lies inside a repository, that repository and every untracked checkout in it at any depth — and can fetch/push/rebase from the list. MSRV is Rust 1.88.

## Commands

All three run in CI and must pass:

```bash
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

- Single test: `cargo test <name_substring>`; only the render tests: `cargo test --test render`; one module's unit tests: `cargo test scan::tests`.
- CI also runs `cargo test --target x86_64-unknown-linux-musl` (the published Linux binaries are static musl builds).
- Run locally: `cargo run -- <dir>` (TUI) or `cargo run -- -T <dir>` (plain table; also used automatically when stdout is not a terminal).

## Architecture

The library crate (`src/lib.rs`) exists only to serve the binary and tests — no stable API. The split keeps the data path separate from the interface:

- **Read path (local only, `git2`)**: `discover` finds direct child dirs containing `.git` (deliberately no general recursion); when the base lies inside a repository at any depth, that repository is listed first, followed by every checkout `git status` reports as ignored — ignored directories (searched one level deep) and, because libgit2 reports them so, checkouts inside untracked directories at any depth; the walk does not enter a checkout — so the list is the same from anywhere inside it → `scan` reads status in parallel into `model` types → `commits` loads unpushed commits/diffs on demand for the opened row.
- **Write path (`git` subprocesses)**: `git.rs` runs fetch, push and rebase via the real `git` binary so SSH agent, credential helpers and user config just work. Prompts are suppressed (`GIT_TERMINAL_PROMPT=0`, `ssh -o BatchMode=yes`) because jobs run in parallel. `git2` is built with default features off and vendored/static libgit2 — do not enable its network features.
- **Interface**: `app.rs` is pure state + key handling with no terminal or process code; key handlers return an `Action` (`Start(Vec<Job>)`, `OpenGitui`, `Quit`). `tui.rs` owns the terminal, the event loop and the worker pool that executes those jobs. Input is polled on the main thread (no reader thread) so gitui can take over stdin. `ui.rs` renders with ratatui; `highlight.rs` + `worddiff.rs` colour the diff view; `table.rs` is the non-interactive output.
- **`src/cli.rs`** is the single source for the parser, help, man page and completions. `build.rs` `include!`s it and generates `man/` and `completions/` (git-ignored artefacts). Keep `cli.rs` free of crate-internal types and use `//` comments, not `//!` (not allowed at an `include!` site). Add options there, not in `main.rs`.

## Invariants that must hold

These are pinned by tests; if a change makes those tests awkward, the change is probably wrong.

- **No upstream ≠ nothing to push.** `UpstreamState` and `RepoStatus::unpushed` keep these apart.
- **Failed scan ≠ clean.** Scans yield `ScanOutcome` with an explicit `ScanError`; failed repos are never counted clean or hidden by the default view, and make the table's exit status non-zero.
- **Unpushed is measured against the upstream** when there is one, not the default branch. `scan::base_ref` is the one function that resolves this; `commits` uses it too so the `↑N` count and the commit tree cannot disagree.
- **Push** fetches first, refuses when behind `origin/<branch>` (never forces), and uses an explicit refspec `refs/heads/B:refs/heads/B`. Being behind the default branch does not block.
- **Rebase** (`b`/`B`) refuses on dirty tree, detached HEAD, or rebase in progress, and aborts on conflict to leave the tree untouched.
- While a repo has a running job, keys that touch it are refused; background refreshes show no spinner and lock nothing.

## Conventions

- Tests build real repositories with `git` in a temp dir, including a local bare remote, so push is exercised without network. Follow that pattern; do not mock git. `tests/render.rs` draws widgets into ratatui's test backend and asserts on text.
- English for code, comments, docs and commit messages.
- Update `CHANGELOG.md` under `## [Unreleased]` (Keep a Changelog format).
- The CI `no-leaks` job fails on ticket-shaped ids (`[A-Z]{2,6}-[0-9]{4,}`) or `/Users/<name>` paths in `src`, `tests`, `README.md`, `CONTRIBUTING.md`, `Cargo.toml`, `build.rs`. Use neutral fixture names.
- `plan.md`, `plan-release.md` and `local/` are git-ignored local notes; `local/` holds signing key material — never commit or copy from it.
