> [English](PROMPT-新对话.md) | 中文

# 新对话提示词

```text
继续 li 语言编译器项目。先阅读 BOOTSTRAP.md、todo.md 与最新 docs。项目已端到端纯原生化，不得恢复旧非原生执行链路。基线验证：cargo build --release --locked --manifest-path compiler/bootstrap/Cargo.toml；bash scripts/run_all_tests.sh；li test；li caps（两个原生后端）。保持注释与文档中英双语（默认英文 + .zh.md），在特性分支签名提交，禁止提交密钥。剩余重点：li-front 原生 x86-64 发射器以完成 stage2/stage3 自举、AArch64 f64/聚合类型、更多目标、优化器 v2、包管理。汇报必须如实区分已完成、实测数字与未完成项。
```
