> English | [中文](CHANGELOG.zh.md)

# Changelog

This project follows semantic versioning. Every release archives source, stage0 seed, SHA256SUMS, signatures, and the fire package.

## Unreleased (0.3.0-dev automation completion)

- Added `li.release.toml` / `scripts/preflight.sh`: centralized version and toolchain pins (Rust 1.101.0, Python 3.12), strictly verified in CI.
- Added `scripts/bootstrap_chain.sh`, `scripts/backup.sh`, `scripts/oneclick.sh`, `scripts/release.sh`, `install.sh`: one-click build/bootstrap/backup/release, fire-package install with multi-version user-directory layout.
- Added GitHub Actions: `release.yml` publishes fire/source packages and SHA256SUMS to Releases; `backup.yml` publishes weekly fire-package artifacts.
- Fixed invalid CI workflow key; CI pins the toolchain and uses `--locked`.
- Added `install.sh`, `li.release.toml`, `stdlib` and compatibility `libs` link to the fire package; `release.sh`/`backup.sh` build the native stage1 ELF and include it in the fire package.

## [0.3.0-dev] (unreleased, M3 self-hosting milestone)

### Added
- li self-hosted front end `compiler/li-front`: lexer, parser, and LASM emitter, byte-for-byte differential against the Rust seed.
- Front-end package mode: reads the `li.toml` dependency closure and `src/` submodules, builds a multi-module AST bundle, and emits as a whole.
- Emitter coverage: `enum/match`, `&mut`, `impl`, struct literals/fields, arrays/indexing, `f64` literals/arithmetic/comparison/compound assignment, `as` casts, O(1) `__str_ord` codepoint primitive, `__panic` never semantics, array element assignment.
- Multi-crate workspace: split `li-ast`/`li-lexer`/`li-parser`/`li-astdump`/`li-tomlkit`.
- Public repository docs and governance skeleton: dual license, BOOTSTRAP, contributing/security/code of conduct, CI and templates.

### Native-only migration
- Completed the pure-native migration: all legacy non-native compiler modules, targets, commands and scripts were removed.
- `li run` and `li test` now compile to x86-64 native ELF64 and execute in separate processes.
- Added native runtime for all built-in primitives (formatting, env/files/time/TCP, test hooks); x86-64 now supports >6 arguments via System V stack passing.
- Docs are bilingual (English default + `.zh.md`), and source comments are bilingual Chinese/English.

## [0.2.1-M2-seed] (seed compiler)
- x86-64 ELF64 native backend, AArch64 Mach-O backend and emulator, unified object layer, LIR optimizer, 14 official libraries, 80 target registry entries.
