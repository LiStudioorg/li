> English | [中文](README.zh.md)

# Stage0 Seed Index / 种子索引

- Stage0 source: `compiler/bootstrap/` (Rust crate `li-seed`, binary `li`, standard library + local leaf crates only)
- Leaf crates: `crates/li-ast`, `crates/li-lexer`, `crates/li-parser`, `crates/li-astdump`, `crates/li-tomlkit`
- Toolchain lock: `toolchain.lock`
- Self-hosted front end: `compiler/li-front/` (written in li)
- Full bootstrap/recovery steps: [BOOTSTRAP.md](../BOOTSTRAP.md)

Releases and backups must keep: stage0 source, stage0 binaries (multi-platform preferred), current self-hosting source, build scripts, tests, BOOTSTRAP.md, SHA256SUMS, and git.bundle.
