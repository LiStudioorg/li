> [English](HANDOFF.md) | 中文

# HANDOFF · li 当前状态与下一步

## 1. 仓库与构建

- 仓库：`LiStudioorg/li`，分支 `feat/native-rewrite`，最近提交基线 `71254ef`；当前工作区包含尚未提交的纯原生迁移改动。
- 工具链：零第三方 Rust 依赖、`#![deny(warnings)]`、Rust 1.101.0。
- 构建测试：

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --locked --manifest-path compiler/bootstrap/Cargo.toml
cargo test --release --locked --manifest-path compiler/bootstrap/Cargo.toml
LI=compiler/bootstrap/target/release/li
$LI caps          # 2 个原生后端：x86_64-unknown-linux-gnu、aarch64-apple-darwin
$LI version
```

## 2. 架构（纯原生）

- Rust 种子编译器模块位于 `compiler/bootstrap/src/`：`lexer`、`parser`、`sema`、`lir`、`optimizer`、`object`、`builtin`、`x86_64`、`elf_link`、`aarch64`、`macho_link`、`arm64_emu`、`driver`、`main`、`astdump`、`tomlmini`、`target`。
- 编译流程：`.li` → 词法/语法 → AST → sema → LIR → 优化器（默认 `-O1`，`-O0` 关闭）→ 原生代码生成 → ELF64/Mach-O 对象 → 自研链接器 → 静态可执行文件。
- `li run`/`li test` 编译 x86-64 原生 ELF 并在子进程执行；`li caps` 只报告两个原生后端。
- x86-64 后端：SysV AMD64、栈槽 `[rbp-8*(i+1)]`、参数 `rdi,rsi,rdx,rcx,r8,r9`、第 7 个起从右到左压栈并保持 16 字节对齐、上限 64 个；具备字符串/数组/结构体/f64/env/文件/时间/TCP 的运行时辅助与系统调用。
- AArch64 后端：Mach-O MH_OBJECT/MH_EXECUTE，i64/bool/str 子集，≤8 参数；由 `arm64_emu` + `tools/macho_inspect.py` 验证；暂无 f64/聚合/字符串方法/`__env`。

## 3. 自举前端（`compiler/li-front`）

- li 源码实现：`lexer.li`、`parser.li`、`emit.li`、`main.li`。
- `scripts/diff_front.py` 通过原生 `li run` 运行 `compiler/li-front/src/main.li` 并与种子比对 tokens；`examples/hello.li` 1/1 通过。
- 原生 stage1 ELF 已归档：`bootstrap/stage1/li-front.stage1.x86_64`（约 345KB）+ `SHA256SUMS`；构建约 0.18s，tokens 与种子一致。
- `compiler/li-front` 仍只输出 LASM，不输出原生 ELF/Mach-O，因此原生 stage1→stage2→stage3 尚未完成。`selfhost_check.py` 如实验证 4 个样例的 stage1 词法输出并提示 stage2 待实现。

## 4. 验证状态

- `cargo build --release --locked`：通过。
- `cargo test --release --locked`：15 项集成 + 5 项单元测试通过。
- `li test`：启动真实 TCP 回显服务后（`python3 scripts/tcp_echo_server.py build/.tcp_port_all` 导出 `LI_TEST_TCP_PORT`）27 文件 / 68 函数通过；未启动时回环 TCP 项按预期失败。
- `run_negative_tests.py` 37/37；`diff_backends.py` 5/5；`bench.py` 4/4；`diff_front.py` hello 1/1；`selfhost_check.py` 4/4；备份 `build/dist/fire-20261227.tar.gz` sha256 校验通过。
- `bash scripts/run_all_tests.sh`：12 步共 75/75 项通过（2026-12-27 实测）。

## 5. 文档、注释、官网

- 仓库全部文档双语：英文主文件 + 同名 `.zh.md`，顶部 `English | 中文` 切换。
- 全部代码注释双语：中文原文后追加 ` | EN: <English>`（编译器、标准库、li-front、示例、测试）。
- 官网：`website/` Next.js App Router 静态导出；默认英文 `/`，中文 `/zh/`；文档 `/docs/` 与 `/zh/docs/` 共 8 节。构建：`cd website && NEXT_PUBLIC_BASE_PATH=/li npm run build`。GitHub Pages 部署见 `.github/workflows/pages.yml`。

## 6. 下一步优先级

1. 在 `compiler/li-front` 实现原生 x86-64 ELF 发射器；闭环 stage1→stage2→stage3 哈希一致自举并归档原生 stage2。
2. AArch64 f64/聚合/字符串方法/`__env`，再做 Apple Silicon 真机验证。
3. 优化器 v2 与寄存器分配；性能基准门槛。
4. 更多原生目标（AArch64 Linux、Windows COFF/PE、RISC-V64、Wasm/WASI、移动端/BSD/裸机）。
5. 带负载枚举、`&mut` 写回、包管理器、std 级官方库。

## 7. 规则

- 无第三方 Rust 依赖；不用 LLVM/MLIR。
- 文档与注释保持双语；禁止在线翻译接口，须人工翻译。
- 不得恢复任何旧非原生执行链路；数字必须实测。
- `feat/native-rewrite` 提交必须 GPG 签名；只走特性分支 + PR；禁止提交凭据。
- 推送需要有效 GitHub 凭据；不得把 token 写入仓库。
