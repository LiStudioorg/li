> [English](04-LIR与优化器.md) | 中文

# 04 · LIR 与优化器

## 1. LIR（`lir.rs`）

LIR 是类型化三地址码，含虚拟寄存器（VReg）、标签与跳转。每个 `LirFunc` 对应规范符号 `模块::函数名`（如 `main::fib`、`ai::nn::softmax`）。vreg `0..params.len()` 固定对应形参。`Ty` = `Unit | Bool | I64 | F64 | Str | Array(Box<Ty>) | Struct(String) | Ref(Box<Ty>)`。

### 1.1 指令集

| 类别 | 指令 |
|---|---|
| 数据 | `Const`、`Copy`、`Bin{LBinOp}`、`Un{LUnOp}`、`Cast{i64↔f64}` |
| 调用 | `Call{func,args}`、`Builtin{id,name,args}` |
| 数组 | `ArrNew`、`ArrLit`、`ArrGet`、`ArrSet`、`ArrLen`、`ArrPush`、`ArrPop`、`ArrClone` |
| 字符串 | `StrClone`、`StrLen`、`StrByte`、`StrSlice` |
| 结构体 | `StructNew{sty,fields}`、`FieldGet{sty,idx}`、`FieldSet{sty,idx}` |
| 控制流 | `Label`、`Jump`、`JumpIfFalse`、`JumpIfTrue`、`Return`、`Nop` |

`LBinOp` 覆盖整数/浮点/字符串运算与比较、逻辑/位运算与移位；`LUnOp`：`NegI/NegF/Not`。

## 2. 原生后端

LIR 由两个原生后端直接消费：

- x86-64：`x86_64::compile_program` 生成机器码 + ELF64 对象与运行时辅助；`elf_link` 生成静态可执行文件。
- AArch64：`aarch64::compile_program` 生成汇编 + Mach-O 对象；`macho_link` 生成 MH_EXECUTE，由 `arm64_emu` 交叉验证。

函数级对象缓存同样走原生路径，存储原生对象。

## 3. 优化器 v1（`optimizer.rs`）

默认开启（`-O1`），`-O0` 关闭。各通道对单函数循环执行至不动点（最多 8 轮），不改变语言语义：

1. **常量折叠与基本块内常量传播**：i64/bool/f64 运算、字符串拼接、比较、逻辑；除零/取余与非法移位常量不折叠。
2. **代数化简**：`x+0`、`x-0`、`0+x`、`x*1`、`x|0`、`x^0`、`x&-1`、移 0 位、`x&&true`、`x||false`。
3. **跳转简化**：删除跳到紧随标签的 Jump，串接 `Jump → Label → Jump`，合并连续标签。
4. **标签可达性**：删除不可达指令与死标签。
5. **DCE**：在 CFG 上反向活跃变量分析至不动点；纯且结果未使用的指令删除，可能陷阱的除法/取余保留。

`li build -v` 打印 `[优化] -O1: ...` 统计；测试比对优化与未优化输出一致。

## 4. 版本策略

编译器版本由 `li.release.toml` / `VERSION` 管理，语言里程碑 M1–M4 单独跟踪；原生产物布局版本见文档 06/07/12。
