> [English](README.md) | 中文

# Stage0 种子索引

- stage0 源码：`compiler/bootstrap/`（Rust crate `li-seed`，bin `li`，仅标准库 + 本仓库叶子 crate）
- 叶子 crate：`crates/li-ast`、`crates/li-lexer`、`crates/li-parser`、`crates/li-astdump`、`crates/li-tomlkit`
- 工具链锁：`toolchain.lock`
- 自举前端：`compiler/li-front/`（li 语言编写）
- 完整自举/恢复步骤：[BOOTSTRAP.md](../BOOTSTRAP.zh.md)

发布与备份时应保留：stage0 源码、stage0 二进制（多平台优先）、当前自举源码、构建脚本、测试、BOOTSTRAP.md、SHA256SUMS、git.bundle。
