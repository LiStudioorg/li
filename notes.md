# notes.md · 施工笔记（M1）

> 记录本轮（M1 收尾）实际完成的工作、发现并修复的缺陷、以及关键设计决策，供后续 M2+ 追溯。

## 1. 本轮完成清单

| 模块 | 内容 |
|---|---|
| `compiler/bootstrap/src/macho_link.rs` | MH_OBJECT 解析（段/节/符号/重定位）、符号解析、段合并、`BRANCH26/PAGE21/PAGEOFF12/UNSIGNED` 重定位、MH_EXECUTE 生成（`__TEXT` 0x1_0000_0000 基址 + 16KB 页对齐 + `LC_UNIXTHREAD` + `LC_BUILD_VERSION`）、`validate_macho_executable` |
| `compiler/bootstrap/src/arm64_emu.rs` | AArch64 用户态解释器（MOVZ/MOVK/ADD/SUB/SUBS/逻辑/乘除/移位/访存/分支/栈帧/SVC 0x80 exit+write），`sp` 由模拟器初始化为栈顶，`__TEXT` 只读 |
| `driver.rs` / `main.rs` | `li emu <exe>` 子命令；原生链接入口 `__li_entry` + 可执行结构自检；`infer_alias` 修复；`walk_li_files` 跳过非 `#[test]` 夹具目录 |
| `targets/` | 新增 `scripts/gen_targets.py` 生成 81 个目标 TOML（M1 2 / M2 9 / M3 41 / M4 29），`li targets` 校验通过 |
| `audit/unsafe_registry.toml` | 公开不安全函数登记表（`[entries]` 为空——库内无 `pub unsafe fn`） |
| `examples/` | 新增 `native_sum.li`、`native_panic.li`、`console_demo.li`、`ai_demo.li`（保留 `hello.li`、`fib.li`） |
| `tests/lang/` | 7 个语言测试文件 / 14 个测试函数（算术、控制流、字符串、数组结构体、所有权正例、unsafe 契约、cfg） |
| `tests/e2e/` | `sys_exit.li`（退出码 7）、`panic_exit.li`（101 + stderr）、`fs_roundtrip.li`、`tcp_echo.li` |
| `tests/negative/` | 12 个必须被拒绝的负例 |
| `scripts/` | `gen_targets.py`、`run_negative_tests.py`（17 项）、`diff_ai.py`（26 项数值差分）、`tcp_echo_server.py`、`run_all_tests.sh`（41 项门禁） |
| `tools/` | `macho_inspect.py` 独立 Mach-O 检查器（支持 MH_OBJECT/MH_EXECUTE、LC_SEGMENT_64/LC_SYMTAB/LC_UNIXTHREAD/LC_BUILD_VERSION/LC_DYSYMTAB） |
| `compiler/bootstrap/tests/integration.rs` | 10 项 Rust 集成测试（见 09 文档） |
| `docs/` | 11 篇企业级中文文档（01 总体架构 … 11 风险与遗留事项） |

## 2. 本轮发现并修复的缺陷

| # | 位置 | 现象 | 根因与修复 |
|---|---|---|---|
| 1 | `bytecode.rs` | `.libc` 加载报头部字段错位 | 镜像头漏写 4 字节保留字段；改为 6 字段共 32 字节（magic/ver+flags/nsec/entry/reserved/total/reserved/head_crc） |
| 2 | `bytecode.rs` | 多函数镜像解析 FUNCS 失败 | FUNCS 分区缺 `nfuncs:u32` 数量前缀；已补写并同步读取端 |
| 3 | `bytecode.rs` | `OP_FIELD_GET` 后续字节码错位/验证失败 | `operand_size` 将 `0x53` 误归 0 操作数；改为 4 字节 |
| 4 | `bytecode.rs` | 测试镜像入口找不到 `__li_test_main` | 合成测试入口后未写回 `sym_index`；已补 `sym_index.insert(main_sym, main_idx)` |
| 5 | `parser.rs` | 空语句 `;` 与 `if {}` 后省略分号被拒 | `parse_block` 支持空语句；新增 `is_block_like_stmt` 对控制流/块类语句豁免结尾分号 |
| 6 | `aarch64.rs` | 立即数减法生成非法指令 `0xD20043FF` | `sub_imm` 基址常量笔误 `0xD200_0000` → `0xD100_0000` |
| 7 | `aarch64.rs` / `vm.rs` | 负数右移结果巨大正数（`-16 >> 2` 得 4611686018427387900） | VM 用逻辑右移、原生用 `lsrv`；统一改为有符号算术右移（VM `wrapping_shr`，原生 `asrv`）——由语言测试 `01_arithmetic` 暴露 |
| 8 | `aarch64.rs` | 原生无法打印 i64 | 新增 `udiv/msub` 逐位十进制运行时 `__li_rt_print_i64`（含负数与 `i64::MIN`）及 `__print_i64/__println_i64` 内建支持 |
| 9 | `arm64_emu.rs` | CSET 条件判断错误（仅取条件码 bit0） | 掩码改为 `(insn & 0xFFFF_0FE0)==0x9A9F_07E0`，真实条件 = `((insn>>12)&15)^1` |
| 10 | `arm64_emu.rs` | 缺指令解码 | 补 `UDIV`、`STRB`、`ASRV`（与原生 `asrv` 配套） |
| 11 | `tomlmini.rs` | 解析嵌套表时可变借用编译失败 | 新增递归 `ensure_table` 辅助函数 |
| 12 | `driver.rs` | 独立测试文件 `use core::base;` 报“别名 base 重复导入” | `infer_alias` 逆序取到了自动加载的库模块；改为仅当末尾（入口）模块 root ≠ `["main"]` 时注入包隐式别名 |
| 13 | `driver.rs` | 默认 `li test` 会把负例/e2e 文件当测试执行 | `walk_li_files` 跳过 `negative/e2e/differential` 目录（它们由独立脚本驱动） |
| 14 | `tools/macho_inspect.py` | 校验对象文件报“意外的 load command 0xB” | 对象含 `LC_DYSYMTAB` 占位命令；检查器增加解析分支 |

## 3. 语言与库层面的经验（写 li 代码必读）

- 二元 `==`/`!=`/`+` 对 `str` 会**消耗（移动）**操作数；需保留请 `.clone()`。`base::assert_eq_str(a, b, msg)` 按值接收两个 `str`，调用后原变量不可再用。
- `base::assert_*` 的 `msg` 也是按值 `str`，字面量实参无影响。
- 函数内合并分支结果推荐 `let x: T = if cond { a } else { b };`，避免分支内 move 后在分支外误报“已被移动”。
- `&expr` 只能借用局部变量/字段/数组元素，不能借用字面量（`&[1,2,3]` 非法，先 `let a: [i64] = [...]`）。
- 数组 `push/pop/set` 仅对直接局部 `let mut` 变量有效；结构体字段数组需 clone→改→回写。
- 空数组用 `let mut a: [i64] = [0]; a.pop();`；无 `*` 解引用、无 `?:`、无 `impl`、无 `for/match`、无 `let mut` 以外的可变性、无二进制/十六进制字面量。
- `li test` 通过 stdout 中 `[测试] 名称 ... 通过` 行计数：库/语言测试函数里**不要打印**（打印类测试放 `tests/e2e` 或 `examples/`）。
- 库测试里隐式别名等于包名（如 `base`）：`core/base` 测试不能 `use core::base;`；`test/unit` 测试不能 `use test::unit;`；依赖库用 `use core::error;` 等显式引入。
- 独立测试/示例/端到端文件没有隐式别名，需 `use core::base;` 才能用 `base::assert_*`。
- 浮点打印（`__println_f64`）整数值带 `.0`（如 `58.0`），其余为 Rust 显示风格；Python 差分脚本用 `float()` 解析兼容。
- 原生后端可执行子集：仅 i64/bool/str 字面量、算术/比较/逻辑/位运算、if/while/loop/break/continue、函数调用/递归、`__print/__println/__panic/__sys_exit/__print_i64/__println_i64`；AArch64 的 `panic` 消息写 stdout 且退出码 101（M2 后续改 stderr），x86-64 已写 stderr 且退出码 101。
- （M2 更新）语言已支持 `for x in 数组`、`for i in a..b`（左闭右开，支持 break/continue；`a..b` 不得作值）、`*` 解引用（仅标量借用 `&i64/&f64/&bool/&str`）、`0x/0X`/`0b/0B` 整数与 `_` 分隔；仍无枚举/match/`&mut`/结构体方法/`const`/泛型/闭包。
- （M2 更新）`for-in` 迭代数组会**移动**数组（迭代后复用需先 `.clone()`）；借用仍是词法块级，块内借用存活时不能给源变量赋值——测试中把引用放进内层块用完后即释放。
- 原生后端（x86-64）调用约定：参数 `rdi,rsi,rdx,rcx,r8,r9`，返回值 `rax`；vreg 槽 `[rbp-8*(i+1)]`；frame 按 16 字节对齐；栈帧 16 对齐必须保持（见 docs/12 第 3 节）。
- 写 x86-64 后端编码时：所有 64 位指令带 `REX.W`；`mov` 寻址用 `disp32` 避免 `rsp/r12` 需要 SIB 的情况；`idiv` 前必须 `cqo`；无符号 `div` 用于打印 digit；`leak [rip+x]` 用 `R_X86_64_PC32(addend=-4)`；`call` 用 `R_X86_64_PLT32(addend=-4)`；无节头表的 ET_EXEC 要把 `e_shentsize` 也置 0 否则 readelf 报假警告。

## 4. 设计决策记录

| 决策 | 选择 | 理由 |
|---|---|---|
| VM 执行形态 | 每次 `li run/test` 启动独立 `li vm` 子进程 | 满足“编译→链接→新进程运行→退出”的硬约束，退出码/陷阱语义与真实部署一致 |
| 原生后端验证方式 | 自研 `arm64_emu` + 自研 `validate_macho_executable` + 独立 Python `macho_inspect.py` | 构建机为 Linux x86-64 且无 qemu-aarch64；三重独立实现对冲自证风险 |
| Mach-O 可执行布局 | 单 `__TEXT` 段（RX），基址 0x1_0000_0000，16KB 页对齐，`LC_UNIXTHREAD(sp=0)` | macOS ARM64 可执行最小布局；`sp=0` 由内核/模拟器初始化，后续真机复核（风险 R-1） |
| 测试入口合成 | 链接器自动生成 `__li_test_main` 顺序调用所有 `#[test]` | 镜像单一入口，VM 无需理解测试元数据；`is_test` 标志保留 |
| 目标注册表驱动生成 | `scripts/gen_targets.py` 生成 81 个 TOML | 全量清单可审计、可复现；`target.rs` 严格校验必填键/文件名/唯一性 |
| 不安全登记表为空 | 仅允许库内“安全函数封装 unsafe 块”，不对外暴露 `pub unsafe fn` | 最小攻击面；需要时按登记表审批开放 |
| `li test` 计数协议 | stdout `[测试] … 通过` 行数 + 退出码 | 实现简单、跨进程可见；已知约束写入库开发规范（见技术债 3） |
| 原生产物命名 | `li build --target aarch64-apple-darwin -o X` 同时写 `X.o`（与可选 `X.s`） | 便于 `macho_inspect.py` 分别校验对象与可执行文件 |
| 构建产物不入包 | zip 排除 `compiler/bootstrap/target`、`.li-cache`、`build` | 交付源码与文档，测试产物可一键复现 |

## 5. 本轮实测数字快照（2026-12-27）

- `bash scripts/run_all_tests.sh`：**通过 41，失败 0**；`li test`：**21/21 文件、49/49 测试函数**，耗时约 3.5 s。
- `cargo test --release`：**10 passed**。
- 负例与安全门禁：**17/17**；AI 数值差分：**26 项，最大相对误差 1.07e-14**。
- 原生构建：hello 880B / fib 1280B / native_sum 2800B；`native_sum.o` 4254B、42 符号、73 重定位。
- 目标：81（M1=2 M2=9 M3=41 M4=29）；官方库：14 个、li 代码 1895 行、8 处 unsafe 块（2+2+4）。

## 6. 未完成 / 移交 M2

见 `todo.md` 与 `docs/11-风险与遗留事项.md`。要点：x86-64 Linux ELF 后端、语言增量（枚举/match/for/Deref/`&mut`/十六进制字面量）、LIR 优化器、Windows/RISC-V/Wasm/移动目标、macOS 真机验证、VM 沙箱与 fuzz、清空 Rust 告警、自举准备。

---

## 7. M2 阶段一施工记录（2026-12-27）

### 7.1 完成内容

1. **语言增量（前端 + 语义 + LIR）**
   - `lexer.rs`：`0x/0X`、`0b/0B` 字面量与 `_` 分隔（空数字/非法给出简体中文诊断；二进制错误前缀统一为 `0b`）。
   - `ast.rs/parser.rs`：`Stmt::For { var, iterable, body }`、`ExprKind::Range(a,b)`、`ExprKind::Deref(e)`；`parse_block` 识别 `for`；`parse_unary` 识别 `*`。
   - `sema.rs`：`for` 循环（区间左闭右开，步进位于 continue 标签处；数组迭代用 `ArrLen` + 下标读取，迭代移动数组）；`*` 解引用仅接受 `&i64/&f64/&bool/&str` 标量借用，数组/结构体借用报错；`Range` 作值报错。
   - 新增 `tests/lang/08_m2_lang.li`（4 个测试函数），并新增 `examples/native_ctrl.li` 验证原生路径。

2. **x86-64 原生后端（`x86_64.rs`）**
   - 自研指令编码器 `Assembler`：完整实现 M2 原生子集所需指令（见 docs/12 第 3.3 节）；每条指令写汇编清单日志（偏移 + 助记符）。
   - 栈槽式虚拟寄存器分配、System V 参数寄存器装载（≤6 参数）、16 字节对齐栈帧。
   - 运行时辅助 `__li_rt_print_i64`：无符号 `div` 逐位转换，处理负数与 `i64::MIN`。
   - 字符串池与 `.rodata` 描述符 `{len,ptr}`，`R_X86_64_64` 重定位回填指针；`__panic` 写 stderr(fd=2) 后 `exit(101)`。
   - ELF64 ET_REL 对象写出：8 个节（NULL/.text/.rodata/.symtab/.strtab/.shstrtab/.rela.text/.rela.rodata），局部符号在前、全局函数在后、`sh_info` 正确。

3. **自研 ELF64 链接器（`elf_link.rs`）**
   - 解析 ET_REL（64 位小端、EM_X86_64、节头/符号表/RELA 严格校验）；多对象 `.text`/`.rodata` 16 字节对齐合并；全局/弱符号重复定义检测；UNDEF 符号查全局表，缺失报“未定义符号”。
   - 支持 `R_X86_64_64`(1)、`PC32`(2)、`PLT32`(4)、`32`(10)、`32S`(11) 并做范围检查。
   - ET_EXEC 布局：基址 0x400000、`.text` 文件偏移 0x100、`.rodata` 页对齐独立 `PT_LOAD(R)`、`PT_GNU_STACK(RW)`、`e_shentsize=0`（无可选节头表）。
   - `validate_elf_executable` / `inspect_executable`：段越界、页同余、入口落在 RX 段、栈不可执行等强制校验。

4. **驱动、注册表、检查器**
   - `driver.rs` 增加 `x86_64-unknown-linux-gnu` 构建分支，写 `.o`/可选 `.s`/可执行文件并 `chmod 0755`；`target_os=linux, target_arch=x86_64`。
   - `scripts/gen_targets.py`：x86 目标 `implemented=true` 并更新描述；重新生成 81 个 targets。
   - `tools/elf_inspect.py`：独立校验 ET_EXEC 与 `--object` ET_REL（`--json`）。
   - `scripts/run_all_tests.sh`：升级 10 步 58 项，新增第 8 步覆盖 4 个示例的构建/ELF 校验/对象校验/直接执行/VM 对照以及 panic（stderr + rc101）。
   - `compiler/bootstrap/tests/integration.rs`：更新版本与已实现目标断言，新增 5 项测试（共 15 项）。
   - 告警治理：清零 M1 遗留与新增告警（未使用导入/变量/字段/方法 → 清理或用 `#[allow(dead_code)]` 标注保留理由），`lib.rs` 顶部启用 `#![deny(warnings)]`，`cargo build --release` 零告警。

### 7.2 踩坑与修复

| 问题 | 原因 | 修复 |
|---|---|---|
| `readelf` 报 “Section 1 has an out of range sh_link …” | ET_EXEC `e_shnum=0` 但保留了 `e_shentsize=64`，readelf 把偏移 0 处的数据误当成扩展节头数 | 无节头表时同时置 `e_shentsize=0` |
| `elf_link.rs` 编译失败：`shstr.5 + shstr.7` 类型不匹配 | 元组索引取错（把 `info(u32)` 当成 `size`） | 改为 `shstr.4 + shstr.5`（offset+size） |
| `if value as i64 < i32::MIN as i64` 解析错误 | Rust 对 `as` 与比较相邻的歧义 | 加括号 `(value as i64) < (i32::MIN as i64)` |
| `raw_secs[shstrndx]` 借用后无法 move | 先借再迭代移走 Vec | 先复制 shstrtab 的 offset/size 标量再 move |
| 集成测试截断文件长度写死 0x1080 越界 | hello.x86 实际仅 4160 字节（0x1040） | 改为 `&good[..good.len()-16]` |
| `native_sum.o` 名称在两个平台分支复用 | 命名规则统一 `with_extension("o")` | 门禁第 7 步先校验 Mach-O 对象，第 8 步再覆盖为 ELF 对象并各自校验 |

### 7.3 数字快照（M2 阶段一）

- `bash scripts/run_all_tests.sh`：**通过 58，失败 0**；`li test`：**22/22 文件、53/53 函数**；`cargo test --release`：**15 passed**。
- x86-64 可执行：hello 4160B / fib 4120B / native_sum 4208B / native_ctrl 4160B；对象：1344B / 2080B / 4704B / 2976B。
- `native_sum.o`（x86-64）：15 个符号（1 空 + 8 局部 + 6 全局），`.rela.text` 37 条、`.rela.rodata` 4 条。
- 版本标识：`0.2.0-M2-seed`；已实现目标 3 个（VM、aarch64-apple-darwin、x86_64-unknown-linux-gnu）。

### 7.4 未完成（移交 M2 后续小节）

枚举/match、`&mut`、分支敏感移动、结构体方法、`const`、LIR 优化器 v1、统一对象格式抽象、Rust 模块内单元测试、f64/数组/结构体原生支持、AArch64 panic 改 stderr、Windows/RISC-V/Wasm/移动端等其他目标。清单见 `todo.md` 与 `docs/13-M2阶段验收报告.md` 第 4 节。

---

## 8. M2 阶段二施工记录（2026-12-27）

### 8.1 完成内容

1. **`const` 常量项**
   - `lexer.rs`：`Tok::Const` + `"const" => Tok::Const`。
   - `ast.rs`：`Item::Const(ConstDecl { name, ty, expr, is_pub, line })`。
   - `parser.rs`：`parse_const`（`const 名称 [: 类型] = 表达式;`，分号可省略；不允许属性/unsafe）。
   - `sema.rs`：`Tables.consts` 常量表 + `resolve_const`（同模块 → 包根 → `别名::路径`）；`check()` 中固定点迭代求值（允许常量相互引用、与定义顺序无关，收敛后报“未定义或循环依赖”）；`eval_const_expr` / `eval_const_bin` 支持 i64/f64/bool/str 字面量、一元/二元运算、字符串拼接与比较、`as` 转换；类型标注不一致/除零/非法移位给出中文诊断。
   - `FnChecker`：`emit_const_val` 在表达式、`expr_borrowed`（内置原语借用实参如 `__println(TAG)`）、`method_call` 接收者（如 `GREET.clone()`）处解析并内联常量（每次使用独立装载，str 常量可重复使用）。
   - 负例：`const_cycle.li`、`const_type_mismatch.li`、`const_div_zero.li` 纳入 `scripts/run_negative_tests.py`（17 → 20 项）。
   - 测试：`tests/lang/09_const.li`（3 个测试函数）。

2. **解析器修复**：`parse_for` 解析迭代对象时临时 `allow_struct_lit = false`，避免 `for i in 0..LIMIT { … }` 中 `LIMIT {` 被误判为结构体字面量。

3. **LIR 优化器 v1（`optimizer.rs`）**
   - 通道：常量折叠+基本块常量传播 → 代数化简 → 跳转简化（`Label→Jump` 串接、删除跳转到紧随标签的 Jump）→ 不可达删除（标签可达性）→ DCE（CFG 反向活跃变量不动点；Div/Rem 因可能陷阱不删）→ 收缩 `vreg_count`；循环至多 8 轮。
   - 接入：`BuildCtx.opt_level`（默认 1）；`compile_front` 在 sema 之后、缓存键计算之前运行优化器（`-v` 输出 `[优化] -O1：…`）；`cmd_build` 支持 `-O0/-O1`；`li run/test` 同样经过优化（使用 make_ctx 默认值）。
   - 测试：`examples/const_opt.li`；集成测试 `optimizer_v1_folds_reduces_and_preserves_semantics`（-O1 镜像小于 -O0、两者 VM 输出一致、优化后 x86-64 原生输出一致）。
   - 实测：`const_opt.li` -O1 764B vs -O0 1004B（折叠 8、化简 2、跳转 1、DCE 16，共 27 处）；`native_sum.li` x86-64 对象 4704B → 4312B。

4. **AArch64 原生 panic 统一 stderr**
   - `aarch64.rs`：`__panic` 写 fd=2 并补换行（与 VM、x86-64 一致）；`arm64_emu` 原本已按 fd 分流 stdout/stderr。
   - 更新集成测试 `native_panic_exit_code_is_101` 与门禁第 7 步断言：stdout 不含 panic 信息、stderr 含 `native panic`、退出码 101。

5. **版本**：`0.2.0-M2-seed` → `0.2.1-M2-seed`（缓存键随之失效重建）。

### 8.2 踩坑与修复

| 问题 | 原因 | 修复 |
|---|---|---|
| `for i in 0..LIMIT {` 报 `期望 }` | `allow_struct_lit=true` 把 `LIMIT {` 当作结构体字面量 | `parse_for` 内迭代对象解析期间关闭结构体字面量 |
| `GREET.clone()` 报未定义变量 | `method_call` 的 Ident 分支只查局部变量 | 未命中局部时查常量并作为只读临时接收者 |
| `__println(TAG)` 报未定义变量 | 内置原语 str 实参走 `expr_borrowed`，其 Ident 分支只查局部 | `expr_borrowed` 未命中局部时查常量 |
| 优化器未生效（无 `[优化]` 输出） | 向 `compile_front` 插入优化调用的替换文本与实际源码不匹配（`Vec<String>` vs `Vec<_>`），静默未替换 | 按实际源码重新打补丁并实测验证统计输出 |
| `simplify_jumps` 借用冲突 | 在 `iter_mut()` 中调用 `resolve(..., &f.insts)` | 改为先只读收集新目标列表再统一回写 |
| 优化器 match 类型不一致 / 借用冲突 | 合并模式的 `dst` 分别为 `Option<VReg>` 与 `VReg`；在持有字段借用时 `*inst = new_inst` | 拆分 match 分支；拷贝 `dst/a/b/op` 为局部值后再改写 |

### 8.3 数字快照（M2 阶段二）

- `bash scripts/run_all_tests.sh`：**通过 58，失败 0**；`li test`：**23/23 文件、56/56 函数**；`cargo test --release`：**16 passed**；负例与安全门禁：**20/20**。
- 版本标识：`0.2.1-M2-seed`。
- 仍未完成（见 `todo.md` 与 `docs/14` 第 4 节）：枚举/`match`、`&mut`、分支敏感移动、结构体方法 `impl`、统一对象格式抽象、原生 f64/数组/结构体支持、Windows/RISC-V/Wasm/移动端等其他目标、库扩展与 VM 沙箱、以及 M3（li 重写前端/首次自举）与 M4（全目标矩阵/完全自举）。


## 9. 交接（2026-12-27）

- 新增根目录 `HANDOFF.md`（318 行）：现状/上手命令/仓库地图/架构不变量/li 语法坑/测试门禁/下一步落点（M2 剩余 8 项、M3 自举路径、M4 目标矩阵）/已知问题 K-01..K-15/会话操作备忘/交接检查清单。
- `li version` 第二行补全两个原生后端描述（此前只写了 AArch64）；`README.md`、`todo.md` 增加 HANDOFF 入口。
- 交接包 `li-handoff.zip` 已在干净目录解压并复跑门禁 58/58。


## 10. M2 阶段三施工记录：语言增量收口（2026-12-27）

### 10.1 完成内容

1. **枚举 + `match`（tag 化最小路径）**：`lexer.rs` 新增 `enum`/`match`/`impl` 关键字与 `=>`（`Tok::FatArrow`，此前词法器没有两字符 `=>` 记号——首次实现 match 时暴露）；`ast.rs` 新增 `EnumDecl/EnumVariant/MatchArm/Pattern/PatLit`；`parser.rs` 新增 `parse_enum/parse_match/parse_pattern/parse_impl`；`lir.rs` 新增 `Ty::Enum(String)`（`is_copy=true`）；`bytecode.rs` LOF1 类型标记 9=Enum、10=RefMut；`sema.rs` 新增 `Tables.enums`、`resolve_enum`、`lookup_variant`、`pattern_cond`、`match_expr`（模板：scrutinee 经 `expr_borrowed` 单次求值 → 逐分支 `EqI/EqBool/EqStr` 比较链 `JumpIfTrue` → 兜底分支/覆盖剩余全部变体的分支可无条件进入 → 汇合类型统一）。穷尽性：枚举全覆盖或含 `_`/绑定；bool 的 true+false 同时覆盖即穷尽（实现时首版漏掉，被 `tests/lang/10_enum_match.li` 的 `flag_name` 测出）；i64/str 必须通配。重复变体/字面量报“match 重复分支”，未知变体报“未知变体 `V`”，通配后分支只警告不可达；带负载变体在收集/构造/模式三处如实拒绝。
2. **`&mut T` 独占借用**：`TypeExpr::RefMut`/`ExprKind::RefMut`/`Ty::RefMut`；`LocalVar.ref_source: Option<usize>` + `Loan.mutable`；`let r = &mut x;` 记录独占 Loan；`*r = v`/`*r += v` 在 `assign` 的 `Deref` 分支静态解析到源局部 vreg 写回；`*r` 读源局部当前 vreg。互斥检查：可变借用要求 `let mut`、未移动、当前 0 个活跃借用；共享借用期间禁止 `&mut`；`&mut` 期间禁止共享借用、禁止直接读（`check_not_mut_borrowed` 接入 expr/expr_borrowed/method_call 接收者）；`&mut` 形参只读视图（写回报“暂不支持通过函数形参 `&mut` 写回”）；`&mut self` 方法在收集阶段如实拒绝。
3. **分支敏感移动分析（方案 A）**：`snapshot_moved/restore_moved/merge_moved_union`；`if_expr` 两分支从入口快照独立出发、then 移动不泄漏到 else；终止分支不参与合并（修复 `if c { consume(s); return …; } use(s)` 误报）；非终止分支取并集；`match` 各可执行分支同理；`while`/`loop`/`for`(区间与数组) 体前后取并集。未做交集放行（保持健全性）。
4. **`impl` 方法与关联函数**：`FnDecl.self_kind: Option<SelfKind>`（params 不含 self，sema 收集时把 `self`/`&self` 作为第 0 个形参 `Ty::Struct(canon)|Ty::Enum(canon)` / `Ty::Ref(...)`）；`Tables.methods`（类型规范名 → 方法名 → 符号 `类型规范名::方法名`）；`call()` 在用户函数解析失败后回退 `resolve_assoc_fn`（`Point::new(...)`，若命中实例方法报“是实例方法（需要 self）…”）；`method_call` 对 `Ty::Struct|Ty::Enum` 接收者走 `user_method_call`（内置方法保持优先；`self` 按值对非 Copy 接收者移动并做借用检查、`&self` 直接传接收者 vreg；按值方法通过 `&T` 接收者调用报错）；抽取 `lower_call_args` 供函数/方法共用实参降级（`&x`/`&mut x`/值/已有 &mut 绑定转交）。
5. **测试/门禁**：新增 `tests/lang/10_enum_match.li`、`11_mut_ref.li`、`12_branch_move.li`、`13_impl_methods.li`（各 3 测试）；新增 `examples/native_enum.li`；新增负例 17 个（枚举/match 5、`&mut` 6、分支移动 2、impl 4），`run_negative_tests.py` 的 `NEG_CASES` 15 → 32（脚本总项 20 → 37）；`run_all_tests.sh` 第 7/8 步示例列表追加 `native_enum`（门禁 58 → 65 项）。

### 10.2 踩坑与修复

| 问题 | 原因 | 修复 |
|---|---|---|
| 首次实现 match 报 `期望 =>，实际遇到 Eq` | 词法器没有 `=>` 双字符记号，被切成 `=` + `>` | 新增 `Tok::FatArrow` 与 `('=', Some('>'))` 规则 |
| `match b { true => .., false => .. }` 报非穷尽 | 穷尽性检查只处理枚举与通配 | bool 特判：`lit_covered` 同时含 `b:true` 与 `b:false` 视为穷尽 |
| `match` 分支 Unit 与 i64 混用未报错 | 首版统一类型时跳过 Unit | 非终止分支的 `bv.ty`（含 Unit）全部参与统一，仅永不返回 `!` 跳过 |
| `*r = *r + 5` 报“借用期间不能通过可变引用写入” | `assign` 的 Deref 分支误用了 `check_not_borrowed`，把 r 自己的可变 Loan 也算作冲突 | 改为检查 `source == src_idx && borrower != ridx` 的其它借用 |
| 枚举变量 `c.code()` 报“已被移动” | `self` 按值方法一律把局部接收者标记 moved | 仅当接收者类型 `!is_copy()` 才标记移动（枚举为 Copy） |
| `LocalVar {` 批量替换误伤结构体定义 | Python 全局字符串替换把 `struct LocalVar {` 也改掉 | 只替换构造点 `self.locals.push(LocalVar {`，脚本中止后重做 |

### 10.3 数字快照（M2 阶段三）

- `bash scripts/run_all_tests.sh`：**通过 65，失败 0**；`li test`：**27/27 文件、68/68 函数**；`cargo test --release`：**16 passed**；负例与安全门禁：**37/37**（负例文件 32 个）。
- 三后端一致示例：`native_enum.li`（VM == AArch64 模拟器 == x86-64 宿主机，输出 7 行逐字节一致）。
- 仍未完成见 `todo.md` 与 `docs/15` 第 4 节：带负载枚举、`&mut self`/形参写回、对象抽象层+能力表、原生 f64/数组/结构体、aarch64-linux 等新目标、库与安全收尾、M3、M4。


## 11. M3 阶段一施工记录：自举前端（词法器 / 语法分析器 / 字节码发射器最小子集）（2026-12-27）

### 11.1 M3.1 li 词法器（`compiler/li-front/src/lexer.li`）

- 已完成按字符下标扫描的词法器（`pub Tok{kind,text,val,iv,line,col}`、`LexOut{ok,toks,err_line,err_col,err_msg}`、`tokenize(src)->LexOut`），补充 `val`（ident/str 原值）与 `iv`（int 值）字段，`text` 仍为转义显示文本，`li tokens` 输出不变。
- 关键根因：li 的 `len()`/`__str_slice` 按 **Unicode 标量字符**计，而 `__str_byte` 按**字节**计，混用导致中文/多字节错位；另 `str` 实参是 Move 语义、`&str` 形参不能再 `&s`，统一改为按值 `str` + `.clone()` 传参。ASCII 判定用 `__str_byte(c,0) < 128`（非 `len()==1`）；`\xNN` 转义用 `utf8_from_cp(cp)`（ASCII_TABLE / CP_TABLE）。
- 校验：`scripts/diff_front.py` 差分种子 `li tokens` 与 li 词法器 `LI_FRONT_CMD=tokens`，语料 `compiler/li-front/corpus/` 14 个文件（含 6 个词法错误负例）+ tests/lang + examples 共 36 文件逐字节一致；`lexer.li`/`main.li` 自身源码自词法一致。
- 踩坑：语料不能放 `tests/` 下（会被 `li test` 收集为测试并报语法错误），移到 `compiler/li-front/corpus/`；早期 `\xNN` 用 C3 80 拼接表是错的，改为码点表。

### 11.2 M3.2 li 语法分析器（`compiler/li-front/src/parser.li` + 种子 `li ast`）

- 种子侧新增 `compiler/bootstrap/src/astdump.rs`（`Node{tag,attrs,kids}`、`dump_program()`）与 `li ast <file>`（`driver::cmd_ast`）：每节点一行 `缩进 + tag + k=v...`；词法错 stderr `词法错误 行:列: 信息`、语法错 stderr `语法错误 行:列: 信息`、退出码 1；成功 stdout 输出规范转储。`astdump` 覆盖 Program/Fn/Struct/Enum/Impl/Use/Mod/Const/Block/各类 Stmt/Expr/Pat/Arm/类型文本（`Named`、`[T]`、`&T`、`&mut T`、`()`；Float 不带数值）。
- li 侧 `parser.li`（约 1990 行）采用单值状态打包：`res = body + "\x01" + state`；成功 `state = "ok"+hex8(pos)+allow(1位)`，失败 `state = "er"+hex8(line)+hex8(col)`；`parse_program(&[lexer::Tok], start_state()) -> str`、`result_failed/result_to_text`。错误文本与种子逐字节一致（`Tok` Debug 用近似转义）。
- 踩坑：
  1. `parser.li` 内写 `use lexer;` 报“use 路径非法（需要 use 分类::库名;）”，直接删除（`main.li` 声明 `mod lexer; mod parser;` 后跨模块用 `lexer::Tok` 即可）。
  2. 绑定力顺序写反：`bin_bp` 字符串字段须按 `(l_bp, r_bp)` 存放（如 `plus` 为 `15,16`），写成 `16,15` 导致 `1+2-3+4*5` 右结合；修正后与种子一致。
- 校验：新增 `scripts/diff_ast.py`（种子 `li ast` vs `LI_FRONT_CMD=ast`；成功逐字节比 stdout，失败比错误文本与退出码），corpus + tests/lang + examples 共 36 文件一致 36/36（其中 01–03 语料为非法顶层片断，触发语法错误分支；09–14 触发词法错误分支）。
- 性能提示：对 1990 行的 `parser.li` 自身做 `LI_FRONT_CMD=ast` 超过 180 s 超时（li 解释执行大字符串拼接的复杂度所致），故门禁不对自身做 AST 差分，仅对语料/测试/示例做（约 11 s）。

### 11.3 M3.3 li 字节码发射器最小核心子集（`compiler/li-front/src/emit.li`）

- 输入为规范 AST 转储文本，输出与种子 `li build -O0 --target bytecode` + `li vm --disasm` **逐字节一致**的反汇编清单（函数表头：参数/局部槽/最大栈；每条指令带 4 位十六进制字节偏移）。
- 设计取舍（可逆、改动小）：先以 `-O0` 为差分口径，跳过优化器（常量折叠/死代码/寄存器收缩）的复刻；发射器直接按种子未优化 LIR 降级规则生成指令记录（`大小\x03种类\x03参数\x03文本\x04`），再两遍扫描回填标签/调用序号/全局字符串池号；仅保留从 `main::main` 可达的函数（按调用闭包，源码顺序）。
- 已支持：单文件顶层 `fn`（多函数、参数/返回类型 i64/bool/str/unit、死函数消除）；`let`（含类型标注）、赋值（`=` 与 `+= -= *= /= %=`）、表达式语句、`return`、块尾表达式；常量 i64/bool/str（含转义解码与字符串池去重）；局部变量（词法作用域入栈/退出截断）；一元 `-`/`!`；二元算术/比较/位运算/字符串 `+ == !=`/bool `== !=`；短路 `&&`/`||`；用户函数调用；内建 `__print/__println/__print_i64/__println_i64/__str_from_i64`；`if/else`（seed 的 dst 临时槽规则与终止标记）、`while`、`loop`、`break`、`continue`。
- 状态打包：`st = vreg | label | locals(name|slot|ty;) | strings(数量\x05s0\x05s1...) | loops(断点:继续点:已用;) | maxst`；表达式返回 `pk4(body, st, vreg, ty)`，块返回 `pk5(body, st, vreg, ty, term)`，函数返回 `pk5(sym, meta, strings, body, err)`。
- 踩坑：
  1. `emit.li` 不应再写 `mod lexer;`，删除；
  2. 字段提取 `fld2..fld5` 在分隔符不足时算出 `[i+1, i)` 触发字符串切片越界陷阱（退出码 70），加边界保护后正常；
  3. 单位类型调用 `dst=None` 时返回 vreg 用 0（不是 -1）。
- 校验：新增 `scripts/diff_emit.py`（种子 `build -O0` + `vm --disasm` vs `LI_FRONT_CMD=emit`），语料 `compiler/li-front/emit_corpus/` 5 个文件（算术/复合赋值、if/while/loop/break/continue、短路逻辑/一元、字符串/函数/死函数消除、位运算）+ `examples/hello.li` 共 6 文件一致 6/6；反汇编手算核对 hello（8 行）与示例 add（57 行）字节偏移、槽号（含调用参数临时槽、if dst 槽、循环临时槽）逐项一致。`emit_corpus/02_if_while.li` 等种子 VM 运行输出亦已人工核对。
- 未完成（如实）：发射器尚未覆盖 f64、f32、数组、结构体、枚举/match、方法调用/字段访问、引用/借用、循环 `for`、`unsafe`/审计元信息等；尚未输出真实 `.libc` 二进制（当前产物为反汇编清单，尚不能被 VM 直接执行）；因此 M3.3 仅“最小核心子集”完成，完整发射器与自举闭环（M3.4/M3.5）待续。

### 11.4 数字快照（M3 阶段一）

- `bash scripts/run_all_tests.sh`：**通过 73，失败 0**（11 步；第 10 步新增 1 项发射器差分）；`li test`：**27/27 文件、68/68 函数**；`cargo test --release`：**18 passed**（前阶段累计）；负例与安全门禁：**37/37**。
- 前端差分：词法 36/36、语法 36/36、发射器（-O0 反汇编口径）6/6。
- 版本标识仍 `0.2.1-M2-seed`；种子 `#![deny(warnings)]` 零告警（本轮新增 astdump.rs 无告警）。
- 下一阶段：扩面发射器并输出 `.libc` 二进制 → 用 li 编译器编译自身源码（stage1）→ 自比（stage2 哈希一致）；之后 M2 剩余（带负载枚举、`&mut self`/形参写回、原生 f64/数组/结构体、aarch64-linux 等新目标、库与安全收尾）与 M4。


### 11.5 M3.3b 过渡桥：`li asm` 汇编链接 + 发射器可执行闭环（2026-12-27 续）

- 背景：li 语言字符串是 UTF-8 文本，无法直接拼接任意二进制字节（>=0x80 会被编码为多字节），故 li 侧直接产出 `.libc` 二进制暂不可行；采用可逆的过渡设计：li 发射器新增 `LI_FRONT_CMD=lasm` 输出 `LASM1` 文本清单（全局字符串池 `S <数量>` + `S <转义串>` 行 + 原反汇编清单），种子新增 `li asm <清单> [-o 输出.libc]`（`driver::cmd_asm` + `assemble_lasm`）解析清单、按助记符映射全部 70+ 操作码编码为字节码、构造 `FunctionObj`（各函数共享同一字符串池保证重映射恒等、`call #N` 直接编码为函数下标）并调用现有 `bytecode::link` 生成 `.libc`。
- 实测：`LI_FRONT_CMD=lasm li-front → build/m33/x.lasm → li asm → x.libc → li vm x.libc` 新进程执行，对 `emit_corpus/01..05` 与 `examples/hello.li` 共 6 文件，stdout 与退出码均与种子 `li run` 一致；新增 `scripts/diff_emit_run.py` 接入门禁第 10 步。
- 踩坑：`lasm_unescape` 对 `\xNN` 需用 `char::from_u32(v)` 与 li 侧转义规则一致；函数表头解析只取数字串（参数/局部槽/最大栈）；`link` 时 `strip_unreachable: false` 保持发射器已过滤好的函数顺序与 `call #N` 下标稳定。
- 全量门禁：**通过 74，失败 0**（11 步）；仍无头文件/包裁剪等 M2 遗留与完整自举 M3.4/M3.5、M4 未完成。


## 12. M3 阶段二施工记录：发射器扩面 / 完整词法器差分 / 样例级自举闭环 / 基准矩阵（2026-12-27 续）

### 12.1 发射器扩面（M3.3c，`compiler/li-front/src/emit.li`）

- 扩面内容：`norm_ty`（去 `&`/`&mut `、去路径前缀 `lexer::Tok`→`Tok`）、`collect_ctx` 顶层 `struct`/`const`（ctx 以 `\x08` 分隔并拼到 `fns` 签名串后，避免每表达式重建状态时反复扫描长 ctx）；`Field`→`field.get`、`Index`→`arr.get`、`ArrayLit`→`arr.lit N`、`StructLit`（按声明字段顺序重排表达式求值后装载）→`struct.new N`、`MethodCall`（str `clone/len/is_empty/byte_at/slice`、数组 `clone/len/push/pop/get/set`）、`Ref` 借用接收者直接取局部槽位、`Unsafe` 透明降级、`const` 内联（数值/布尔/字符串）。
- 内建编号补齐：`__print 0/__println 1/__print_i64 2/__println_i64 3/__println_f64 4/__panic 5/__target 6/__stage 7/__env 8/__str_from_i64 9/__str_from_f64 10/__sys_exit 11/__sys_read_file 12/__sys_write_file 13/__sys_time_ms 14/__str_byte 21/__str_slice 22`；`builtin_ret` 同步（6/7/14/21→i64，8/9/10/22→str）。
- 新语料：`emit_corpus/06_struct_array.li`（Pair{str,i64}、数组 [i64]/[Pair]、pop/push/len/下标/字段/clone、常量 TAG 拼接，输出 `2/5/7/xtag`）、`emit_corpus/07_sys_unsafe.li`（`byte_at(0)`=104、`slice(0,5)`=`hello`、unsafe 块内 `__sys_time_ms()` 非负，输出 `hello/sys-ok`）；`diff_emit.py` **8/8**、`diff_emit_run.py` **8/8**。
- 踩坑记录：
  1. **VM 步数上限**：完整 `lexer.li` 发射在 `tokenize` 内部累计超 500M 步（不是死循环，插桩见 `compile_fn enter tokenize` 后始终推进）。新增 `li run` 读取 `LI_MAX_STEPS` 传入 `li vm --max-steps`（默认仍 500M）。实测解析 `lexer.li` 90s、发射 65–80s（3B 步内完成）。
  2. **控制字符污染字符串池**：`ASCII_TABLE` 含 `\x00..\x1F`，原样入池会撞 `\x01`（strs_intern 返回分隔）、`\x02`（state 字段）、`\x03/\x04`（指令记录）、`\x05`（池项分隔），导致全局池去重/重映射错位。修复：池内统一保存 `esc_lasm` 转义形式，`emit_program_asm` 的 `S ` 行直接输出（由种子 `lasm_unescape` 还原一次）；同时 `emit_program_impl` 中 `fld1/fld2` 拆 `strs_intern` 返回值不再被串内 `\x01` 截断。
  3. **Bool 属性是 0/1**：规范 AST 转储 `Bool v=0/1`，发射器改为 `v=="true" || v=="1"`。
  4. **大源码调试入口**：新增 `LI_FRONT_CMD=emitast` 直接吃 AST 转储文本，跳过 li 词法/语法（解析器处理 610 行 lexer.li 已需 90s），使发射迭代从 2.5min 降至 ~80s。
- 完整词法器源码差分：把 `lexer.li` 追加 `fn main() -> i64 { let out: LexOut = tokenize("let x: i64 = 1; // 注释\n"); if out.ok { return 0; } return 1; }`，种子 `li ast` 导出 2825 行 AST，种子 `-O0` 反汇编 4411 行/15 函数，li 发射器输出 4411 行，`diff` 为空（逐字节一致）。

### 12.2 样例级自举闭环（M3.4a，`scripts/selfhost_check.py`）

- 种子编译器（Rust）构建 li 前端入口 `compiler/li-front/src/main.li` → `build/selfhost/stage1.libc`（192 函数保留 / 字符串池 500 / 203005 字节）；stage1 镜像以 `li vm` 执行，读 `LI_FRONT_INPUT/CMD=lasm` 编译 8 个样例（emit_corpus 7 + hello）→ `li asm` 链接为 stage2 `.libc` → 新进程 `li vm` 执行，stdout 与退出码和种子 `li run` **8/8 一致**。接入门禁第 11 步。
- 如实边界：完整自举（stage1 编译 li 前端自身、stage2==stage3 哈希一致）尚未达成，原因是发射器未支持 f64/枚举 match/for/模块与包/use 跨模块符号等，且 li 解析器处理大源码存在 O(n²) 字符串切片成本；不得把样例级闭环写成完整自举。

### 12.3 基准与跨后端差分（M3.5）

- 新增 `benchmarks/{fib,sort,strings,ai}.li` 与 `scripts/bench.py`（构建/运行耗时、镜像体积、输出校验，写 `build/bench.json`）；实测 4/4：fib 46368（~44ms）、sort 9（~7ms）、strings 400（~7ms）、ai 24000（~8ms），镜像 572–1204B。
- 新增 `scripts/diff_backends.py`：对 hello/fib/native_sum/native_ctrl/native_enum，bytecode VM、x86-64 原生真机、AArch64 `arm64_emu` 三目标 stdout+退出码 **5/5 一致**。

### 12.4 数字快照（M3 阶段二）

- `bash scripts/run_all_tests.sh`：**通过 77 项，失败 0 项**（12 步；第 10 步新增跨后端差分+基准 2 项，第 11 步自举样例级 1 项，第 12 步汇总）；`li test`：27/27 文件、68/68 函数；`cargo test --release`：18 集成 + 5 单测全过；负例与安全门禁：37/37。
- 发射器：8/8 反汇编一致、8/8 可执行闭环一致、完整 lexer 4411 行一致；自举 stage1→stage2 8/8；跨后端 5/5；基准 4/4。
- 仍未完成（不勾选）：M3.3d 完整语言子集与直接 `.libc`、M3.4b 完整自举、M3 高特性/包管理/fmt/lint、M2 遗留项、M4 全部（见 `docs/17` 第 4 节与 `todo.md`）。


## 13. M3 阶段二续作：多模块包模式 / 发射器补齐 / Workspace 与公开仓库（2026-12-27 续）

### 13.1 VM 性能与语义修复
- 字符边界缓存 `Vm::str_bounds`：长串（>48 字符）首次构建 Unicode 字符边界表并按 Rc 身份复用，短串直算；`OP_STR_CLONE` 改为共享不可变 `Rc<String>`。前端解析从分钟级降至：lexer.li 4s、parser.li 10s、emit.li ~10s（seed VM）。
- 新增内建 `__str_ord(s, idx)`（Builtin #23，O(1) 返回 Unicode 标量码点，越界陷阱），发射器 `code_at` 改用之。
- 修复发射器 `builtin_ret`：`__sys_read_file`→str、`__sys_write_file`→i64；`__panic`→never（不分配结果槽，`if` 分支终结）。修复前 stage1 的 `sys::fs::read_text` 会把路径参数当文件内容返回。

### 13.2 发射器（M3.3d 续）
- `Float` AST 转储带 `v=<原文>`（种子 Token/AST 保留原文，词法 token 差分口径不变）；发射器 `float_norm` 按 Rust f64 Display 规范化，支持 f64 字面量/加减乘除/比较/负号/复合赋值/`as` 转换/常量内联；f64 反汇编样例与种子一致（除 panic 后隐式 epilogue 微小差异，运行结果一致）。
- 数组元素赋值 `arr[i] = v`→`arr.set`（base、idx、value 顺序求值）；结构体字段类型在 ctx 中 `norm_ty`。
- 多模块支持：`Modules` AST 束（`Module name=... prefix=...` 标记 + 顶层条目保持原缩进），函数符号 `prefix::name`；`resolve_callee` 处理无限定名→当前模块、`Use`/`Mod` 别名（`fs→sys::fs`、`base→core::base`、`lexer→main::lexer`）、全限定 `sys/core/io/main` 透传；`collect_fns` 参数/返回/字段类型规范化。
- 入口 `compiler/li-front/src/main.li` 包模式：`LI_FRONT_PKG=<包目录>`、`LI_ROOT=<根>`；解析 `li.toml` 两种依赖写法（`core = ["base"]` 与 `"core/base" = {}`）、扫描 `Mod` 子模块、依赖闭包 BFS，读取 `src/main.li`、`src/<mod>.li`、`libs/<cat>/<lib>/src/mod.li`，拼 AST 束；支持 `lasm`/`emit` 与调试 `LI_FRONT_DUMP[_ONLY]`。
- 发射器错误诊断修复：`compile_fn` 遇到 ERR 时提取最后一条“发射器错误：…”作为错误消息，不再把指令串当错误。

### 13.3 自举验证
- 修复后由 li 发射器经种子 VM 生成 `stage1_front.lasm` 787936 字节 / 46193 行 / 209 函数 → `li asm` 得 224558 字节 `.libc`（耗时 11m59s）。
- 该 stage1 镜像：`examples/hello.li` 编译→asm→vm 输出一致；`emit_corpus` 7 + hello 样例级闭环 **8/8**；包模式解析自身源码成功（输出 1,276,613 字节 AST 束，24.7s）。
- 如实边界：完整包模式 stage1 编译自身 → stage2 → stage3 哈希一致尚未实跑（单次包发射约 12 分钟，脚本 `python3 scripts/selfhost_check.py --full` 已就绪）；M4 未开始。

### 13.4 Workspace 与公开仓库
- Cargo Workspace：根 `Cargo.toml` + `crates/li-ast`、`li-lexer`、`li-parser`、`li-astdump`、`li-tomlkit`；`compiler/bootstrap` 保留 `li-seed` 主 crate 并通过 `pub use` 保持 `crate::ast/...` 路径兼容；`.cargo/config.toml` 固定 target-dir 为 `compiler/bootstrap/target`，现有脚本路径不变。
- 公开仓库骨架：`README.md`、`LICENSE`（MIT OR Apache-2.0，含 LICENSE-MIT/LICENSE-APACHE）、`BOOTSTRAP.md`、`CONTRIBUTING.md`、`CODE_OF_CONDUCT.md`、`SECURITY.md`、`CHANGELOG.md`、`ROADMAP.md`、`build.sh`、`Makefile`、`toolchain.lock`、`VERSION`、`.github/`（CI/Issue/PR 模板/CODEOWNERS）、`runtime/` 说明、`stdlib/`（原 libs 迁移，`libs -> stdlib` 兼容符号链接）、`bootstrap/` 索引。
- 全量门禁：拆分与目录调整后 `bash scripts/run_all_tests.sh` **77/77 通过**。
