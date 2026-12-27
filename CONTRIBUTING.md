> English | [中文](CONTRIBUTING.zh.md)

# Contributing

Thanks for contributing to li! Please read [README.md](README.md), [BOOTSTRAP.md](BOOTSTRAP.md), and [docs/](docs/) first.

## Development Workflow

1. Fork and work on a new branch (never push directly to `main`): `git switch -c feat/your-topic`
2. Build the seed compiler: `cargo build --release --locked --manifest-path compiler/bootstrap/Cargo.toml`
3. Verify locally: `bash scripts/run_all_tests.sh` (must pass); also run `python3 scripts/selfhost_check.py` when touching the front end.
4. Use imperative commit messages explaining motivation; sign commits: `git commit -S -m "feat: ..."`
5. Open a Pull Request to `main`, fill the PR template, and merge after at least one maintainer review and green CI.

## Coding Conventions

- Rust uses the standard library only; no third-party dependencies; keep `#![deny(warnings)]` clean.
- li source uses the current language subset only; error messages stay concise and include `file:line`.
- Adding syntax/built-ins/backend capabilities requires tests, `docs/`, `notes.md`, `todo.md`, and gate count updates.
- Never commit `build/`, `target/`, `.li-cache/`, binaries, or any secret/token/personal data.
- Documentation is bilingual (English default + `.zh.md`), and code comments are bilingual Chinese/English.

## Reporting Issues

Use templates in `.github/ISSUE_TEMPLATE/`; report security issues via [SECURITY.md](SECURITY.md), never publicly with exploit details.
