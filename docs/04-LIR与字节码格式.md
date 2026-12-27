# 04 · LIR 与字节码格式

## 1. LIR（低层中间表示，`lir.rs`）

- 形态：**类型化三地址码 + 虚拟寄存器（VReg）+ 标签/跳转**；每个 `LirFunc` 对应一个规范符号 `模块路径::函数名`（如 `main::fib`、`ai::nn::softmax`）。
- 入口约定：vreg `0..params.len()` 固定对应形参；返回用 `Return(Option<VReg>)`。
- 类型 `Ty`：`Unit | Bool | I64 | F64 | Str | Array(Box<Ty>) | Struct(String) | Ref(Box<Ty>)`。

### 1.1 指令集

| 类别 | 指令 |
|---|---|
| 数据 | `Const`、`Copy`、`Bin{LBinOp}`、`Un{LUnOp}`、`Cast{i64↔f64}` |
| 调用 | `Call{func,args}`、`Builtin{id,name,args}` |
| 数组 | `ArrNew`、`ArrLit`、`ArrGet`、`ArrSet`、`ArrLen`、`ArrPush`、`ArrPop`、`ArrClone` |
| 字符串 | `StrClone`、`StrLen`（按 Unicode 字符）、`StrByte`、`StrSlice`（按字符下标） |
| 结构体 | `StructNew{sty,fields}`、`FieldGet{sty,idx}`、`FieldSet{sty,idx}` |
| 控制流 | `Label`、`Jump`、`JumpIfFalse`、`JumpIfTrue`、`Return`、`Nop` |

`LBinOp`：`AddI/SubI/MulI/DivI/RemI/AddF/SubF/MulF/DivF/AddS/EqI/NeI/LtI/LeI/GtI/GeI/EqF/NeF/LtF/LeF/GtF/GeF/EqS/NeS/And/Or/BitAnd/BitOr/BitXor/Shl/Shr/EqB/NeB`；`LUnOp`：`NegI/NegF/Not`。

## 2. 字节码 ISA（`bytecode.rs`）

- 形态：**栈式虚拟机**指令，操作数全部小端编码；`OP_CALL` 带 4 字节 `u32` 函数索引，由链接器重定位填入；`OP_PUSH_STR` 带 4 字节字符串池索引。
- 指令字长：`operand_size(op)`（1 字节操作码 + 固定操作数长度），验证器与反汇编器（`li vm <img> --disasm`）共用同一张表。`bytecode.rs` 共定义 70 个 `OP_*` 常量（下表为主要分组，含少量保留/扩展位）。

| 区段 | 操作码 |
|---|---|
| 常量/栈 | `NOP=0` `PUSH_I64=1` `PUSH_F64=2` `PUSH_STR=3` `PUSH_TRUE=4` `PUSH_FALSE=5` `PUSH_UNIT=6` `POP=7` `DUP=8` |
| 局部变量 | `LOAD=9`（u32 槽号） `STORE=10`（u32 槽号） |
| 整数算术 | `ADD_I=16` `SUB_I=17` `MUL_I=18` `DIV_I=19` `REM_I=20` `NEG_I=21` |
| 浮点算术 | `ADD_F=22` `SUB_F=23` `MUL_F=24` `DIV_F=25` `NEG_F=26` |
| 字符串 | `ADD_S=27` `EQ_S=40` `NE_S=41` `STR_CLONE=78` `STR_LEN=79` `STR_BYTE=80` `STR_SLICE=81` |
| 比较/逻辑 | `EQ_I=28` `NE_I=29` `LT_I=30` `LE_I=31` `GT_I=32` `GE_I=33` `EQ_F=34..GE_F=39` `NOT=42` `AND=43` `OR=44` `EQ_B=45` `NE_B=46` |
| 转换/位运算 | `CAST_I2F=47` `CAST_F2I=48` `BIT_AND=49` `BIT_OR=50` `BIT_XOR=51` `SHL=52` `SHR=53`（i64 算术右移） |
| 控制流 | `JMP=60`（i32 相对偏移） `JZ=61` `JNZ=62` `CALL=63`（u32 函数索引） `CALL_BUILTIN=64`（u32 内建 id） `RET=65` |
| 数组 | `ARR_NEW=70` `ARR_LIT=71`（u32 元素个数） `ARR_GET=72` `ARR_SET=73` `ARR_LEN=74` `ARR_PUSH=75` `ARR_POP=76` `ARR_CLONE=77` |
| 结构体 | `STRUCT_NEW=82`（u32 结构体 id / 字段数紧随） `FIELD_GET=83`（u32 字段索引） `FIELD_SET=84`（u32 字段索引） |

## 3. `.libc` 字节码镜像二进制布局（版本 1）

### 3.1 头部（32 字节，`LIBC_HEADER_SIZE = 32`）

| 偏移 | 大小 | 字段 | 说明 |
|---|---|---|---|
| 0 | 4 | magic | ASCII `"LIBC"` |
| 4 | 2 | version | `u16 = 1` |
| 6 | 2 | flags | 保留，0 |
| 8 | 4 | nsec | 分区数（固定 5） |
| 12 | 4 | entry | 入口函数索引（测试镜像指向合成的 `__li_test_main`） |
| 16 | 4 | reserved0 | 0 |
| 20 | 4 | total | 镜像总字节数（必须等于文件长度） |
| 24 | 4 | reserved1 | 0 |
| 28 | 4 | header_crc | 整个镜像在 [28..32] 置零后的 CRC32（IEEE 多项式，初值/异或 0xFFFFFFFF） |

### 3.2 分区表（每项 16 字节，`LIBC_SECT_ENTRY = 16`）

`kind:u32 | offset:u32 | size:u32 | crc32:u32`，分区数据按 8 字节对齐；每个分区的 CRC32 独立校验。

| kind | 名称 | 内容 |
|---|---|---|
| 1 | FUNCS | `nfuncs:u32`，随后每函数：`name_len:u32 name_bytes n_params:u32 n_locals:u32 max_stack:u32 entry_offset:u32 code_len:u32 is_test:u8` |
| 2 | CODE | 所有函数字节码顺序拼接；`entry_offset/code_len` 定位函数体 |
| 3 | STRS | `nstr:u32`，随后 `len:u32 utf8_bytes` |
| 4 | META | UTF-8 文本：编译器版本、目标、源文件、策略、测试名等 |
| 5 | AUDIT | 编译期不安全使用报告（JSON/文本，由 `li audit` 与 `--unsafe-report` 复用） |

### 3.3 链接期处理（`bytecode::link`）

1. 输入 `FunctionObj[]`（前端 + LIR 编码结果，含 `CallReloc{offset,sym}` 与函数私有字符串）。
2. 不可达函数消除（`strip_unreachable`）：从入口（或全部 `is_test` 函数）做调用图可达性分析，消除未引用函数与相关字符串。
3. 全局字符串池去重合并（`BTreeMap` 保序稳定输出）；逐函数重写字符串索引并回填 `OP_CALL` 的函数索引。
4. 测试构建：自动合成 `__li_test_main`（依次调用每个 `#[test]` 函数，经 `OP_TEST_BEGIN/END` 计数），并作为入口。
5. 组装分区 → 计算分区 CRC → 计算头部 CRC → `LinkedImage::from_bytes` + `verify_image` 自检后才返回。

### 3.4 函数对象缓存格式 LOF1（`.li-cache/fn/<hash前2>/<hash>.lof`）

`"LOF1" | sym | params[] | ret | local_count | max_stack | code | relocs[]{offset,sym} | strings[] | is_test:u8`。缓存键由源文件内容、依赖库版本哈希、目标与策略共同决定；解码失败自动回退重新编译。

## 4. 版本与兼容策略

- 镜像版本号只增不改语义；新增区段通过 `kind` 扩展，旧加载器忽略未知 `kind`；破坏性变更提升 `version` 并拒绝旧镜像。
- 版本号 `COMPILER_VERSION = "0.1.0-M1-seed"`（仅种子编译器标识，语言版本按施工段 M1–M4 管理；M2 阶段一更新为 `0.2.0-M2-seed`，字节码格式未变）。
