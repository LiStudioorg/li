#!/usr/bin/env bash
# li 一键构建脚本：构建 Rust 种子编译器（stage0）并运行一个 hello world。
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
bash scripts/preflight.sh
cargo build --release --locked --manifest-path compiler/bootstrap/Cargo.toml
LI=compiler/bootstrap/target/release/li
"$LI" version
"$LI" run examples/hello.li
