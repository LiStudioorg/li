> [English](06-原生后端AArch64与Mach-O.md) | 中文

# 06 · 原生后端：AArch64 汇编器、Mach-O 对象与模拟器

## 1. 目标与范围

- 目标 `aarch64-apple-darwin`（Apple Silicon macOS，LP64，Mach-O，AArch64）。
- 已实现可执行子集：`i64/bool/str` 常量与运算、比较/逻辑、位运算、分支/循环/递归、函数调用（≤8 参数）、`__print/__println/__panic/__sys_exit/__print_i64/__println_i64`。
- 超出子集（`f64`、数组、结构体、字符串方法、`__env` 等）在编译期给出明确诊断，绝不静默生成错误代码。

## 2. 两级实现

| 模块 | 职责 |
|---|---|
| `aarch64.rs` | LIR → AArch64 机器码编码器（同时生成 `.s` 文本），发射 `__li_entry` 入口桩与 `__li_rt_print_i64`；产出 MH_OBJECT |
| `macho_link.rs` | 解析 MH_OBJECT、符号解析、重定位应用、合并 `__text`/`__const`、生成 MH_EXECUTE 并自检 |
| `arm64_emu.rs` | AArch64 用户态解释器，加载 MH_EXECUTE 返回 `{exit_code, stdout, stderr, steps}` |

构建机为 Linux x86-64，无 macOS 与 qemu-aarch64，因此原生产物语义由自研 `arm64_emu` 交叉验证（`li emu <exe>`）；它只实现本后端发射的指令子集与最小系统调用（`svc #0x80`：`x16=1 exit`、`x16=4 write`）。

## 3. 调用约定与帧布局

- 整数/指针参数 `x0..x7`，返回值 `x0`；统一 prologue/epilogue 以 `stp`/`ldp` 保存 `x29/x30`；`sp` 保持 16 字节对齐。
- 局部变量放栈槽（`ldr/str [sp, #off]`）；暂无寄存器分配器。
- 字符串字面量在 `__const` 使用 `(ptr,len)` 描述符：字节标签 `Lstrb_i` 与描述符 `Lstrd_i`（`u64 len + u64 ptr`），通过 `adrp+add :lo12:` 取址（`PAGE21`/`PAGEOFF12` 重定位），打印走 `write(1, ptr, len)`。
- 布尔用 0/1；比较用 `cmp` + `cset`；`&&/||` 短路；`SHR` 用 `asrv`；除法 `sdiv`、取余 `sdiv + msub`。

## 4. 运行时辅助 `__li_rt_print_i64`

输入 `x0` 为有符号 i64；在 32 字节栈缓冲区用 `udiv/msub` 逐位取十进制余数（含 `i64::MIN` 按无符号幅值处理），负数先写 `'-'`，最后 `write(1, buf, len)`。

## 5. 入口桩 `__li_entry`

初始化 `sp`（模拟器放在栈顶附近；真实 macOS 由内核设置），调用 `bl main::main`；若返回 i64 则作为退出码（`x16=1` + `svc`），否则退出 0。

## 6. Mach-O 对象（MH_OBJECT）

- 头：`magic=0xFEEDFACF`、`cputype=ARM64`、`filetype=MH_OBJECT`；加载命令 `LC_SEGMENT_64`、`LC_SYMTAB`、`LC_DYSYMTAB`。
- 节：`__text`（纯指令）、`__const`（字符串常量）；节头 80 字节。
- 符号：`nlist_64`；局部标签 `n_type=0x0E`，全局函数 `n_type=0x0F`；字符串表以 `\0` 开头。
- 重定位：`ARM64_RELOC_UNSIGNED(0)`、`ARM64_RELOC_BRANCH26(2)`、`ARM64_RELOC_PAGE21(3)`、`ARM64_RELOC_PAGEOFF12(4)`。

## 7. 链接器（`macho_link.rs`）与 MH_EXECUTE

1. 解析对象头、段/节、符号表与重定位表。
2. 对齐合并 `__text`/`__const`；解析全局符号（重复/未定义报错）；按节基址重算重定位偏移。
3. 应用重定位：`BRANCH26`（±128MB、4 字节对齐）、`PAGE21`、`PAGEOFF12`（按访存宽度校验对齐）、`UNSIGNED`（8 字节绝对地址）。
4. 生成 MH_EXECUTE：基址 `vmaddr=0x1_0000_0000`，16KiB 页对齐，单段 `__TEXT` 含 `__text`(RX) 与 `__const`(R)，`initprot=5`；`LC_UNIXTHREAD`（`ARM_THREAD_STATE64`，`pc=__li_entry`，`sp=0`）、`LC_BUILD_VERSION`（macOS 11.0）。写出前 `validate_macho_executable` 复核头、范围、对齐、入口 PC 与加载命令。

## 8. 模拟器（`arm64_emu.rs`）

- 内存：`__TEXT` 只读；64KiB 栈位于 `0x7FFF0000` 附近向下增长；全局数据按 Mach-O `vmaddr/fileoff` 映射。
- 支持指令：`MOVZ/MOVK`、`ADD/SUB` 立即数/寄存器（含 `SUBS` 标志）、`AND/ORR/EOR`、`MUL/MADD/MSUB`、`SDIV/UDIV`、移位、`LDR/STR(uoff)`、`STRB`、`STP/LDP`、`ADRP/ADD :lo12:`、`CSET`、分支/调用/返回、`SVC #0x80`（exit/write）。
- `--max-steps` 防止死循环；除零/非法指令/非法访存给出带 PC 的诊断。

## 9. 交叉验证

`hello`、`fib`、`native_sum`、`native_enum`、`native_panic` 构建到 `aarch64-apple-darwin`，经 `tools/macho_inspect.py` 校验、`li emu` 执行，并与 `li run` 原生 x86-64 输出逐字节一致（panic 退出 101，stderr 含 `panic: ...`）。
