> [English](README.md) | 中文

# 运行时

运行时由自研原生后端生成的机器码与静态链接进每个可执行文件的原生辅助函数组成：

- x86-64 原生代码生成、运行时辅助与 ELF64 输出：`compiler/bootstrap/src/x86_64.rs`、`elf_link.rs`
- AArch64 原生代码生成、交叉验证模拟器与 Mach-O 输出：`aarch64.rs`、`arm64_emu.rs`、`macho_link.rs`
- 驱动（`build` / `run` / `test`）直接编译为原生 ELF64/Mach-O 并在独立原生进程运行。
- 内建原语：`__print/__println/__print_i64/__println_i64/__println_f64`、`__panic`、`__target/__stage/__env`、`__str_from_i64/__str_from_f64`、`__str_byte/__str_slice/__str_ord`、`__sys_exit/__sys_read_file/__sys_write_file/__sys_time_ms`、`__tcp_*`、`__test_begin/__test_end`。

每个产物都是静态无 libc 可执行文件；x86-64 直接使用 Linux 系统调用。详见 `docs/05-原生编译链与运行时.md`、`docs/12-M2-x86-64原生后端与语言增量.md`。

`unsafe` 系统调用（文件/网络/退出/时间）必须在显式 `unsafe(id, reason, invariant)` 块中调用，并受 `--policy forbid|warn|allow` 三档门禁约束。
