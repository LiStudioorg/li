# 06 · 原生后端：AArch64 汇编器、Mach-O 对象与模拟器

## 1. 目标与范围

- 目标 `aarch64-apple-darwin`（Apple Silicon macOS，LP64，Mach-O，AArch64 指令集）。
- M1 原生后端覆盖**可执行子集**：`i64/bool/str` 常量与运算、比较/逻辑、位运算、分支/循环/递归、函数调用（≤8 参数）、`__print/__println/__panic/__sys_exit/__print_i64/__println_i64`。
- 超出子集（`f64`、数组、结构体、字符串方法、`__env` 等）在编译期给出明确诊断：“原生后端 M1 子集暂不支持 …（函数 …）”，**绝不静默生成错误代码**。

## 2. 两级实现

| 模块 | 职责 |
|---|---|
| `aarch64.rs` | LIR → AArch64 机器码编码器（`Asm` 缓冲，同时生成人类可读汇编 `.s` 文本），发射 `__li_entry` 入口桩与运行时辅助 `__li_rt_print_i64`；产出 MH_OBJECT 字节 |
| `macho_link.rs` | 解析 MH_OBJECT、符号解析、重定位应用、合并 `__text`/`__const`、生成 MH_EXECUTE 并自检 |
| `arm64_emu.rs` | AArch64 用户态指令解释器，加载 MH_EXECUTE 执行并返回 `{exit_code, stdout, stderr, steps}` |

> 构建机为 Linux x86-64，无 macOS 运行环境与 qemu-aarch64，因此原生产物的**语义验证**由自研 `arm64_emu` 完成（`li emu <exe>`）。模拟器只实现本后端会发射的指令子集与最小系统调用集（`svc #0x80`：`x16=1 exit`、`x16=4 write`），不是通用模拟器。

## 3. 调用约定与帧布局

- 整数/指针参数：`x0..x7`；返回值：`x0`；调用者保存寄存器由调用点按需使用，被调用者只使用 `x9..x15` 临时寄存器与 `x29/x30` 以外的少量寄存器（叶子/非叶子统一 prologue/epilogue：`stp x29,x30,[sp,#-16]!` 保存帧指针与返回地址）。
- 栈指针 `sp` 16 字节对齐（ABI 要求）；函数内局部槽（每个 LIR vreg 一个 8 字节槽）通过 `sub sp, sp, #frame` 分配，`ldr/str [sp, #off]` 访问；调用前参数装入 `x0..x7`。
- 字符串字面量：以 `(ptr,len)` 二元组存放在 `__const` 节，编译期生成标签 `Lstrb_i`（字节数据）与 `Lstrd_i`（`u64 长度 + u64 指针`），代码中用 `adrp+add :lo12:` 取地址（生成 `PAGE21`/`PAGEOFF12` 重定位），打印时经 `write(1, ptr, len)` 输出。
- 布尔以 0/1 整数表示；比较用 `cmp` + `cset`；`&&/||` 短路求值；`SHR` 使用 `asrv`（算术右移）。
- 整数除法 `sdiv`；取余 `sdiv + msub`（`a - (a/b)*b`，符号随被除数，与 Rust/VM 一致）；`i64::MIN / -1` 在 ARM 上 `sdiv` 返回 `i64::MIN`（定义行为）。

## 4. 运行时辅助 `__li_rt_print_i64`

- 输入 `x0` 为有符号 i64；在栈上开辟 32 字节缓冲区，用 `udiv/msub` 逐位取十进制余数（含 `i64::MIN`：按无符号绝对值处理），负数先写 `'-'`，最后 `write(1, buf, len)`。
- 每次原生构建在入口桩之后无条件发射该辅助（未使用不报错，仅体积增加约 100 字节）。

## 5. 入口桩 `__li_entry`

- 设置 `sp`（模拟器约定：`sp` 指向栈顶 0x7FFF0000，入口处由模拟器初始化；真实 macOS 由内核初始化 `sp`），必要时清零帧，`bl main::main`；若入口返回 `i64` 则以该值作为退出码（`x0 → x16=1 svc`），否则退出码 0；随后进入 `__li_rt_print_i64` 等辅助段。
- Mach-O `LC_UNIXTHREAD` 中 `pc = __li_entry` 地址，`sp = 0`（模拟器载入时以栈区顶端初始化 `sp`；真实 macOS 内核会覆盖 `sp`，此字段仅作占位）。

## 6. Mach-O 对象文件（MH_OBJECT）

- 头：`magic=0xFEEDFACF`、`cputype=ARM64(0x0100000C)`、`cpusubtype=0`、`filetype=MH_OBJECT(1)`、`ncmds`、`sizeofcmds`、`flags=0`、保留 0。
- 段命令 `LC_SEGMENT_64`：段名空、`vmaddr=0`、`vmsize=段内节总大小`、`fileoff=0`、`filesize=文件大小`、`maxprot/initprot=7`；节：
  - `__text`（`flags=0x80000400` 纯指令+可执行）、`__const`（`flags=0`）；节头 80 字节：`sectname/segname/addr/size/offset/align/reloff/nreloc/flags/reserved1/2/3`。
- `LC_SYMTAB`：符号表 `nlist_64`（`strx:u32 n_type:u8 n_sect:u8 n_desc:u16 n_value:u64`）；局部标签（`Lstrb_*`、`Lstrd_*`、`.L*`）`n_type=0x0E`（N_SECT|N_EXT? 实际为 N_SECT 私有），全局函数 `n_type=0x0F`（N_SECT|N_EXT）；字符串表以 `\0` 开头。
- `LC_DYSYMTAB`：80 字节全零占位以满足标准布局解析器。
- 重定位：每节独立重定位表，`relocation_info`：`r_address:i32 | (r_symbolnum:24 | r_pcrel:1 | r_length:2 | r_extern:1 | r_type:4)<<32`；类型：`ARM64_RELOC_BRANCH26(2)`、`ARM64_RELOC_PAGE21(3)`、`ARM64_RELOC_PAGEOFF12(4)`、`ARM64_RELOC_UNSIGNED(0)`。

## 7. 链接器（`macho_link.rs`）与可执行文件（MH_EXECUTE）

1. 解析对象：头、段/节、符号表、各节重定位表。
2. 合并：`__text` 对齐拼接，`__const` 对齐拼接；建立全局符号表（全局符号解析，未定义全局符号报链接错误）；重定位偏移按节基址重算。
3. 重定位应用：
   - `BRANCH26`：`imm26 = (target - place) >> 2`（校验范围 ±128MB、4 字节对齐）；
   - `PAGE21`：`immhi/immlo = ((target_page - place_page) >> 12)`；
   - `PAGEOFF12`：`imm12 = target & 0xFFF`（按访存宽度校验对齐）；
   - `UNSIGNED`：写入绝对地址（8 字节）。
4. 生成 MH_EXECUTE：
   - 基址 `vmaddr = 0x1_0000_0000`，16KB 页对齐（`__TEXT` `vmsize = align_up(filesize, 0x4000)`），单段 `__TEXT` 含 `__text`（可执行）与 `__const`（只读），`initprot=5`（RX）；
   - `LC_UNIXTHREAD`：`flavor=6 (ARM_THREAD_STATE64)`、`count=68`，`x0..x28,fp,lr,sp,pc,cpsr` 68 个 32 位字，`pc = __li_entry`，`sp = 0`；
   - `LC_BUILD_VERSION`：`platform=1 (macOS)`、`minos=0xB0000 (11.0)`、`sdk=0xB0000`、`ntools=0`；
   - 落盘前调用 `validate_macho_executable`：复核头、段范围、`__text` 大小 4 字节对齐、入口 PC 落在 `__text` 且 4 字节对齐、存在 `LC_BUILD_VERSION`。

## 8. 模拟器（`arm64_emu.rs`）

- 内存映射：`__TEXT` 只读（写 → 错误“拒绝写入 __TEXT 地址”）；栈区 64KB（基址 `0x7FFF0000` 向下增长），`sp` 初始化为栈顶；全局数据按 Mach-O 段 `vmaddr/fileoff` 映射。
- 支持指令：`MOVZ/MOVK`、`ADD/SUB(立即数，含 SUBS 标志位)`、`ADD/SUB/AND/ORR/EOR(寄存器)`、`MUL/MADD/MSUB`、`SDIV/UDIV`、`LSLV/LSRV/ASRV`、`LDR/STR(uoff)`、`STRB`、`STP/LDP(pre/post 索引)`、`ADRP/ADD :lo12:`、`CSET`（含条件取反解码）、`B/BL/B.cond/RET/NOP`、`SVC #0x80`（`x16=1` exit、`x16=4` write(fd=1→stdout, fd=2→stderr)）。
- 超步数（`--max-steps`，默认 5_000_000 左右）→ 错误“模拟器步数超限”；除零/非法指令/非法访存给出带 PC 的中文诊断。
- 已知边界：不模拟动态链接、堆分配（`brk/mmap`）、原子/浮点/SIMD 指令；`sp` 初值由模拟器接管。

## 9. 交叉验证结果（真实运行）

| 示例 | VM 输出 | 原生+模拟器输出 | 一致 |
|---|---|---|---|
| `examples/hello.li` | `你好，li 语言！` | 同左（880 字节 MH_EXECUTE） | ✅ |
| `examples/fib.li` | `55` / `832040` | 同左（1280 字节） | ✅ |
| `examples/native_sum.li`（14 行：求和/斐波那契/负数/i64 极值/中文/除法余数/逻辑/loop） | 见 `tests` | 完全一致（2800 字节） | ✅ |
| `examples/native_panic.li` | 退出码 101、stderr `panic: …` | 退出码 101、输出 `native panic` | ✅（M1 原生 panic 输出到 stdout，M2 统一） |

独立工具 `python3 tools/macho_inspect.py build/native_sum.native` 对可执行文件与 `build/native_sum.o` 对象均校验通过（无任何第三方依赖）。
