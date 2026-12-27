# 原生 stage1 归档

> [English](README.md) | 中文

- `li-front.stage1.x86_64`：由 Rust 种子编译器从 `compiler/li-front/src/main.li` 直接原生编译得到的 x86-64 ELF 可执行文件。
- 它可原生执行词法/语法分析；发射器目前仍只输出 LASM，因此 stage1→stage2 原生自举尚未完成。
- 校验：`sha256sum -c SHA256SUMS`
