# 李（li）

李（li）是一门编译型中文编程语言，目标是全平台、全架构，并由自研后端直接生成二进制。本仓库是编译器实现，实现语言为 Rust（stable，edition 2021）。

## 项目状态

当前为 M1 批次 0：仅搭建工作区骨架与接口签名，不包含任何编译器功能实现。

M1 最终目标：`函数 主() -> 整数 { 返回 42 }` 编译为 Linux x86-64 纯静态 ELF，执行后退出码为 42。

## 布局

- `crates/li-source`：源码映射与全角归一化
- `crates/li-lexer`：词法分析器
- `crates/li-ast`：抽象语法树（arena + 索引）
- `crates/li-parser`：语法分析器
- `crates/li-diagnostic`：诊断信息与渲染
- `crates/li-target`：目标平台描述
- `crates/li-elf`：ELF 可执行文件生成
- `crates/li-codegen`：代码生成器
- `crates/li-driver`：编译驱动器
- `crates/li-cli`：命令行入口（命令名 `li`）
- `tests/e2e`：端到端测试骨架
- `examples/m1_minimal.li`：M1 最小示例

## 构建与测试

```sh
cargo build
cargo test
```

## 语言与文本规范

- 所有注释、文档、诊断文案使用简体中文
- 代码标识符使用英文
- 文件扩展名：`.li`（主），`.李`（等价别名），打开文件前先做 NFC 归一化再比较扩展名
- 中文关键字与 ASCII 别名归一为同一词法种类，例如 `函数`/`fn`、`返回`/`return`

## 开源协议

本项目采用 MIT 或 Apache-2.0 双协议，使用者可任选其一。
- Apache License, Version 2.0（LICENSE-APACHE）
- MIT License（LICENSE-MIT）
