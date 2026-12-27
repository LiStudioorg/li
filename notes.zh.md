> [English](notes.md) | 中文

# notes.md · 施工笔记（当前基线）

## 1. 当前状态

- 编译器纯原生化：源码直接编译为原生 ELF64/Mach-O 可执行文件。
- 两个已实现后端：x86-64 Linux ELF64（项目使用的完整语言特性）与 AArch64 Apple macOS Mach-O（i64/bool/str 子集）。
- `li run`/`li test` 编译为原生 x86-64 ELF 并在独立子进程运行；两个后端 panic 均写 stderr、退出码 101。
- `compiler/li-front` 用 li 编写；原生 stage1 ELF 已归档并通过词法差分，但仍只输出 LASM，因此原生 stage2/stage3 自举待完成。

## 2. 开发中记录的关键修复

- **x86-64 >6 参数**：移除编译期拒绝；prologue 从 `[rbp+16+(i-6)*8]` 读取第 7+ 参数；调用点从右到左压栈，奇数个额外参数先 `sub rsp,8` 保持 16 字节对齐，调用后恢复 `rsp`；能力表 `max_args` 提到 64。
- **`li run`/`li test` 原生运行时**：运行时状态通过 `R14`（envp）与 `R15`（bump heap）传递；系统调用覆盖 write/exit/read/写文件/time/socket；字符串描述符 `{len,ptr}`；字符串操作处理 UTF-8 码点长度/切片/ord/from_i64/from_f64；数组通过 bump heap 重新分配扩容；结构体用栈/堆字段槽。
- **无 macOS 硬件的 AArch64 验证**：自研 `arm64_emu` 执行已发射指令子集（`svc #0x80` exit/write），`--max-steps` 防死循环；独立 `tools/macho_inspect.py` 校验 MH_OBJECT/MH_EXECUTE；ELF 对应 `tools/elf_inspect.py` 校验 ET_REL/ET_EXEC。
- **优化器 v1**：常量折叠/传播、代数化简、跳转简化、不可达块删除、活跃变量 DCE（不删可能陷阱的除/余）、vreg 槽收缩；默认 `-O1`，`-O0` 关闭；两档输出必须一致。
- **语言语义修复**：
  - 修复算术右移（曾有一条路径做逻辑右移），由算术测试暴露。
  - `match` 穷尽性：枚举覆盖全部变体或通配；布尔两字面量；i64/str 需通配；重复/未知变体诊断。
  - 分支敏感移动：各分支从同一 moved 快照出发；终止分支不参与合并；非终止分支取并集；循环前后取并集。
  - `&mut T` 局部借用记录可变 Loan，`*r` 解析到源局部；冲突访问拒绝；`&mut` 形参为只读视图（写回不支持）。
  - 解析器允许空语句 `;`，块类语句可省略结尾分号。
- **字符串切片性能**：运行时加入 O(1) 码点访问 `__str_ord`；字符边界缓存与共享 `Rc` 的 clone 降低前端解析开销。

## 3. 写 li 代码的实用规则

- `str` 的 `==`/`!=`/`+` 会移动操作数，需要复用先 clone。
- `assert_eq_str` 与 `assert_*` 的 message 参数按值接收 `str`。
- 分支结果尽量写成 `let x: T = if cond { a } else { b };`。
- `&expr` 只能借用局部/字段/数组元素，不能借用字面量；先把字面量绑定到局部变量。
- 数组 `push/pop/set` 需要直接局部 `let mut` 变量；结构体字段数组需 clone→修改→回写。
- 空数组模式：`let mut a: [i64] = [0]; a.pop();`。
- `for-in` 迭代数组会移动数组，复用前先 clone。
- 库测试自动获得包隐式别名（如 `base`），库自身测试不要 `use core::base;`；独立测试/示例需显式 `use core::base;`。
- 测试函数不得打印无关 stdout；`li test` 统计 `[测试] … 通过` 行。
- AArch64 子集仍为 i64/bool/str；x86-64 支持 f64/数组/结构体/字符串方法/`__env` 与 >6 参数。

## 4. 设计决策

| 决策 | 选择 | 理由 |
|---|---|---|
| 执行模型 | 编译为静态原生 ELF/Mach-O，子进程运行 | 无解释器；退出码/信号与部署一致 |
| AArch64 验证 | `arm64_emu` + `macho_inspect.py` + Rust 校验 | 构建机为 Linux x86-64，无 Apple Silicon |
| Mach-O 布局 | 单 `__TEXT` RX 段，基址 `0x1_0000_0000`，16KB 页，`LC_UNIXTHREAD`、`LC_BUILD_VERSION` | 最小 macOS ARM64 可执行布局；真机验证待做 |
| 目标注册表 | `scripts/gen_targets.py` 生成 80 个 TOML，驱动校验 | 可审计；2 个已实现、78 个未实现 |
| 测试计数 | stdout `[测试] … 通过` + 退出码 | 跨进程简单协议；结构化通道待做 |
| 产物布局 | `-o X` 写可执行文件 `X` 及 `X.o`、可选 `.s` | 可分别校验对象与可执行文件 |
| 注释/文档 | 文档英文默认 + `.zh.md`；注释中文 + ` | EN:` | 项目要求，手工翻译不用在线接口 |

## 5. 注意事项

- `tomlmini` 仅支持项目使用的 TOML 子集。
- `targets.toml` 是声明式元数据，驱动暂未强制执行裁剪。
- TCP 测试需要真实 `LI_TEST_TCP_PORT`；端口 0 会让回环项失败，不会静默跳过。
- `build/` 与 `compiler/bootstrap/target/` 不入库；清理缓存可完整重跑。
- 不得提交密钥；推送需要有效 GitHub 凭据。

## 6. 当前实测快照

- `cargo test --release --locked`：15 项集成 + 5 项单元测试通过。
- `li test`：启动 TCP 回显服务时 27 文件 / 68 函数。
- `run_negative_tests.py` 37/37；`diff_backends.py` 5/5；`bench.py` 4/4；`diff_front.py` hello 1/1；`selfhost_check.py` tokens 4/4。
- 目标：登记 80、已实现 2、未实现 78。
- 官方库：14 个、35 个库测试函数、8 处 unsafe（fs 2、process 2、tcp 4）。
