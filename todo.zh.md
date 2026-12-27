# todo.md · li 语言施工待办

> 范围：纯原生编译器、文档/注释双语、官网、GitHub Pages。最后更新：2026-12-27。

## P0 · 纯原生迁移

- [x] 移除旧非原生执行引擎及相关模块、目标文件、命令、测试、脚本与差分工具。
- [x] 原生 `li run` / `li test` 接管：编译为 x86-64 ELF 并在子进程执行，退出码与 stderr 语义保持。
- [x] `li caps` 只暴露 2 个原生后端（`x86_64-unknown-linux-gnu`、`aarch64-apple-darwin`）；两者均为原生 ELF64/Mach-O 后端。
- [x] x86-64 后端完整：f64、字符串及方法、数组、结构体、`__env`、系统调用驱动的文件/时间/TCP 内建、>6 参数栈传参（上限 64）。
- [x] Rust 集成测试按原生路径重写：15 项集成 + 5 项单元测试通过。
- [x] 脚本改为原生：`bootstrap_chain.sh`、`selfhost_check.py`、`make_fire_package.sh`、`diff_backends.py`、`bench.py`、`run_negative_tests.py`、`gen_targets.py`、`run_all_tests.sh`。
- [x] 原生 stage1 ELF 归档于 `bootstrap/stage1/li-front.stage1.x86_64`，与种子 tokens 差分通过。
- [x] 代码注释双语（中文原文 + `EN:` 英文翻译），覆盖编译器、标准库、li-front、示例、测试。
- [x] 仓库全部文档双语（默认英文 + `.zh.md`）。
- [x] 官网双语（默认英文 `/`、中文 `/zh/`、`/docs/`、`/zh/docs/`）并更新为纯原生内容、构建通过。
- [ ] 给 `compiler/li-front` 增加原生 x86-64 ELF 发射器（目前只输出 LASM）。
- [ ] 原生 stage1 编译 li-front 得到原生 stage2；stage2 自编译得到 stage3；stage2/stage3 哈希一致。
- [ ] 发行包/火种包默认切换到原生 stage2；Rust 种子退出。

## P1 · 官网 / GitHub Pages

- [x] `website/` Next.js App Router + TypeScript，`output: 'export'`。
- [x] 英文 `/`、中文 `/zh/`；页眉语言切换；文档 1–8 节双语。
- [x] `.github/workflows/pages.yml`：PR 构建校验；`main`/手动触发经 `actions/deploy-pages` 部署。
- [ ] 合并后确认 Pages 工作流成功并验证中英文/文档线上页面。

## P2 · 优化与性能指标（尚未达到）

- [ ] 大型项目检查耗时 ≤5 秒（内容哈希缓存）。
- [ ] 原生 stage2 自编译耗时 ≤5 秒。
- [ ] 统一基准在相同硬件/CI 阈值下超过 C -O3 与 Rust 对照组。
- [ ] SSA IR + 优化器 v2（内联、常量传播、DCE、循环优化、边界检查/逃逸/RC 消除）。
- [ ] 原生寄存器分配与代码生成优化（减少栈槽、指令选择、调用约定）。
- [ ] 模块/AST/类型检查结果持久化内容哈希缓存。
- [ ] C -O3 / Rust / li 统一基准接入 CI。

## P3 · 语言与后端（待完成）

- [ ] 带负载枚举变体（构造、模式、负载提取）。
- [ ] `&mut self`、`&mut` 形参写回、字段/数组元素可变借用。
- [ ] AArch64：f64、数组、结构体、字符串方法、`__env`；Apple Silicon 真机验证。
- [ ] 更多原生目标：AArch64 Linux、Windows COFF/PE、RISC-V64、Wasm/WASI、Android/iOS/OpenHarmony、BSD/UEFI/裸机/RTOS。
- [ ] 泛型单态化、trait/静态分发、闭包、生命周期/NLL、智能指针。
- [ ] `targets.toml` 裁剪强制执行；`unsafe.toml` 完整 CI 比对；结构化测试计数通道。
- [ ] std 级官方库：集合、格式化、迭代器、JSON/TOML、哈希。
- [ ] 包管理器、`li fmt`、`li lint`、文档生成器。
- [ ] GPU/NPU/DSP/FPGA 与遗留/小型架构后端及验证夹具。

## 已知问题

- [x] 两个原生后端 panic 均写 stderr、退出码 101。
- [x] Rust 告警清零并启用 `#![deny(warnings)]`。
- [x] 标量解引用 `*`、区间/数组 `for`、进制字面量、枚举/match、`&mut` 局部借用、分支敏感移动、`impl` 方法、`const` 已实现。
- [ ] `for-in` 迭代移动数组，按借用迭代待做。
- [ ] `&mut` 形参写回未支持。
- [ ] `li test` 仍用 stdout 计数协议。
- [ ] AArch64 缺聚合/f64；`arm64_emu` 仅覆盖已发射指令子集。
- [ ] 完整原生自举（stage2/stage3）未闭环。

> 交接入口：[HANDOFF.md](HANDOFF.md)。每个勾选项均有测试或明确验证；未勾选项不得宣称为完成。
