# 运行时（Runtime）

li 的一等运行时是自研字节码虚拟机（`.libc` 镜像），实现位于种子编译器 crate 中：

- 字节码格式、链接器、验证器：`compiler/bootstrap/src/bytecode.rs`
- 栈式 VM 与内建原语：`compiler/bootstrap/src/vm.rs`
- 内建原语清单：`__print/__println/__print_i64/__println_i64/__println_f64`、`__panic`、`__target/__stage/__env`、`__str_from_i64/__str_from_f64`、`__str_byte/__str_slice/__str_ord`、`__sys_exit/__sys_read_file/__sys_write_file/__sys_time_ms`、`__tcp_*`、`__test_begin/__test_end`。

设计目标：镜像自带函数表/字符串池/审计分区与 CRC32，加载前强制验证器数据流检查。详见 `docs/04-LIR与字节码格式.md`、`docs/05-验证器与虚拟机.md`。

`unsafe` 系统调用（文件/网络/退出/时间）必须在显式 `unsafe(id, reason, invariant)` 块中调用，并受 `--policy forbid|warn|allow` 三档门禁约束。
