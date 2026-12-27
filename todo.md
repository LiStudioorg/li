# todo.md · li 语言施工待办

## P0 · 原生重写（最高优先级，2026-12-27 启动）

> 方向纠正：**彻底废弃 VM 自举路线**。li 的交付链必须是：li 源码 → 自研前端 → 自研 SSA IR/优化器 → 自研原生代码生成 → ELF/Mach-O 原生二进制。VM/字节码执行器只允许在原生接管前暂时存在于旧测试中，**禁止作为自举、发行和验收路径**，原生接管后立即物理删除 `vm.rs`、字节码执行器、`li vm` 与相关测试。

### 硬指标（未达标记为未完成）
- [ ] 检查耗时 ≤ 5 秒（大型项目；内容哈希缓存命中后更快）
- [ ] 编译耗时 ≤ 5 秒（原生自举 stage2 编译自身）
- [ ] 运行基准超过 C -O3 与 Rust 对照组（统一基准、统一机器、CI 卡阈值）
- [ ] 全链路无 VM：无字节码解释器、无 `li vm`、无 VM 运行时

### 阶段 0：原生后端接管（进行中）
- [x] README 双语言：默认英文 `README.md`，可与 `README.zh.md` 顶部互相切换
- [x] 清理未提交的 VM 微优化，停止继续修 VM
- [x] 修复 Backup (Fire Package) 工作流失败：`bootstrap_chain.sh` 不再假定归档 `bootstrap/stage1/li-front.stage1.libc` 已入 Git；仅复制存在的 `.lasm`，`.libc` 缺失时现场 `li asm` 生成
- [x] x86-64 原生后端补齐 f64（常量/算术/比较/转换）
- [x] x86-64 原生后端补齐字符串方法与运行时（UTF-8 字符长度/切片/码点、拼接、比较、整数转串）
- [x] x86-64 原生后端补齐数组（new/lit/get/set/len/push/pop/clone、push 自动扩容）
- [x] x86-64 原生后端补齐结构体（StructNew/FieldGet/FieldSet、嵌套结构体、&self 方法与关联函数）
- [ ] x86-64 原生后端补齐剩余内建原语（__println_bool/__println_f64、文件/时间/TCP/__env 等）
- [ ] 原生执行路径接管 `li run` / `li test`，不再依赖 VM 生成结果
- [ ] 物理删除 `compiler/bootstrap/src/vm.rs`、`pub mod vm`、`li vm` 命令、VM 测试和字节码执行依赖
- [ ] 原生接管后同步清理 README、README.zh.md、官网与全部双语文档中遗留的 VM/字节码表述，只保留原生工具链说明

### 阶段 1：原生自举
- [ ] 原生 stage1 由种子编译器产出 ELF64 可执行文件
- [ ] 原生 stage1 编译 li 前端自身 → 原生 stage2
- [ ] 原生 stage2 编译自身得到 stage3，stage2/stage3 原生产物哈希一致
- [ ] 后续默认统一使用原生 stage2；发行包/火种包同步切换为原生产物

### 阶段 2：优化与性能达标
- [ ] 自研 SSA IR + 优化器（内联、常量传播、DCE、循环优化、边界检查消除、逃逸/RC 消除）
- [ ] 原生寄存器分配与代码生成优化（减少栈槽、指令选择、调用约定优化）
- [ ] 内容哈希检查缓存（模块/AST/类型检查结果持久化）
- [ ] C -O3 / Rust / li 三方统一基准并接入 CI；5 秒门禁和性能门槛全部通过


> 交接入口：[HANDOFF.md](HANDOFF.md)（现状、待办落点、测试与打包流程）。

## P1 · 官网（Next.js + GitHub Pages）

- [x] 在项目根目录新建 `website/`，使用 Next.js 16 App Router + TypeScript 编写，`output: 'export'` 静态导出
- [x] 官网分中英文：默认英文 `/`，中文 `/zh/`；页眉提供中英文切换
- [x] 官网文档分中英文：`/docs/` 英文、`/zh/docs/` 中文；包含概览、快速开始、语言导览、工具链架构、原生后端与目标、自举与恢复、路线图与性能目标、CLI 参考共 8 节
- [x] 首页完成：Hero、统计数据、编译流水线、核心能力、代码示例标签/复制、文档入口、路线图/硬指标、快速开始
- [x] 官网与文档全部响应式，附 `website/README.md` / `website/README.zh.md`
- [x] 本地通过 `npm run build`（含 `NEXT_PUBLIC_BASE_PATH=/li`），保留 `website/out/`，桌面/移动端截图检查 0 控制台错误
- [x] 新增 `.github/workflows/pages.yml`：PR 构建校验；`main` push / `workflow_dispatch` 通过 `actions/deploy-pages` 部署
- [ ] PR #5 合并后确认 GitHub Pages 工作流成功，并验证 https://listudioorg.github.io/li/ 英文/中文/文档页面

> 维护规则：M1 已完成项打 `[x]` 保留作追溯；后续按 M2 → M3 → M4 顺序推进，每完成一项由其验收测试与门禁脚本背书后再勾选。

## M1 · 种子编译器与最小闭环（已完成 ✅）

### 编译器前端
- [x] 词法分析（UTF-8/中文标识符/字符串转义/行号、科学计数浮点、复合赋值、`#[…]` 属性）
- [x] 语法分析（递归下降 + Pratt；fn/struct/use/mod/pub/unsafe/#[test]/#[cfg]；if/while/loop/break/continue/return；空语句与块类语句免分号）
- [x] 名称解析与模块加载（包 `li.toml` 依赖图、`use 大类::小库` 自动加载、隐式别名规则）
- [x] 类型检查（i64/f64/bool/str/()/[T]/struct/&T；`as` 仅 i64↔f64；let 推断与标注校验）
- [x] 所有权与借用检查（移动、再赋值、共享借用、借用期间禁移禁改、禁返回借用、不可变赋值拒绝）
- [x] unsafe 契约（`id/reason/invariant` 必填校验）、三档策略 forbid/warn/allow、审计报告、公开不安全函数登记表门禁
- [x] 控制流与表达式（if 表达式、短路逻辑、`+` 字符串拼接、数组/结构体字面量、空数组拒绝）

### 中端与字节码 VM（一等后端）
- [x] LIR 定义与降级（虚拟寄存器、槽位分配、标签消解、内建原语定型）
- [x] 字节码 ISA（70 个操作码常量，栈式）与编码/反汇编（`li vm --disasm`）
- [x] `.libc` 镜像格式 v1（32B 头 + 16B 分区表 + FUNCS/CODE/STRS/META/AUDIT 五分区 + 双 CRC32）
- [x] 字节码链接器（可达性消除、字符串去重、`OP_CALL`/`OP_PUSH_STR` 重定位、测试入口 `__li_test_main` 合成）
- [x] 验证器（结构校验 + 操作码合法性 + 栈深度数据流 + max_stack + 分支汇合 + 入口校验）；`LI_DEBUG_VERIFY`
- [x] 栈式虚拟机（Rc/RefCell 值模型、栈帧、步数上限、陷阱/退出码、8 个系统调用原语、23 个内建原语）
- [x] `li run` / `li test` 独立子进程执行与退出码透传；`--json` 测试报告
- [x] 函数级内容寻址缓存 LOF1（`.li-cache/fn/`）与失效策略

### 原生后端（aarch64-apple-darwin）
- [x] AArch64 汇编器（整数/比较/逻辑/位运算/内存/分支/调用/栈帧/CSET/ADRP+ADD/SVC）
- [x] 运行时辅助 `__li_rt_print_i64`（含负数与 i64 极值）与 `__print_i64/__println_i64`
- [x] Mach-O 对象生成（MH_OBJECT：`__text`/`__const`/符号表/四类重定位/LC_DYSYMTAB 占位）
- [x] Mach-O 链接器（符号解析、重定位、段合并、MH_EXECUTE：`__TEXT` + `LC_UNIXTHREAD` + `LC_BUILD_VERSION`）
- [x] 可执行结构自检 `validate_macho_executable` + 独立检查器 `tools/macho_inspect.py`
- [x] AArch64 模拟执行器（覆盖本后端指令子集与 exit/write，`li emu`）
- [x] 原生子集外的特性编译期如实报错；VM 与原生模拟器输出逐字节一致（hello/fib/native_sum）；原生 panic 退出码 101
- [x] 修复算术右移（VM `wrapping_shr` + 原生 `asrv`）与减法立即数编码等缺陷（见 notes.md）

### 官方库（14 个，全部 li 源码）
- [x] `core/base`（断言/整数/字符串工具，4 测试）
- [x] `core/error`（Error 结构体与结果辅助，3 测试）
- [x] `core/mem`（数组算法：排序/二分/切片/过滤等，3 测试）
- [x] `ai/tensor`（张量构造/索引/矩阵乘/转置/reshape/argmax，3 测试）
- [x] `ai/nn`（exp/ln/sqrt/激活/softmax/linear/交叉熵，3 测试）
- [x] `ai/grad`（MSE、数值梯度、SGD、线性回归训练收敛，3 测试）
- [x] `sys/process`（env/exit/now_ms，2 测试，2 处 unsafe 块）
- [x] `sys/fs`（文本读写/行统计，3 测试，2 处 unsafe 块）
- [x] `io/console`（打印辅助/banner，1 测试）
- [x] `net/tcp`（HostPort 解析/TCP 客户端/回环测试，2 测试，4 处 unsafe 块）
- [x] `test/unit`（轻量测试框架接口，1 测试）
- [x] `build/link`（构建元信息与镜像常量，3 测试）
- [x] `platform/abi`（LP64 常量与对齐工具，2 测试）
- [x] `platform/target`（目标信息与 `#[cfg]` 分支，2 测试）
- [x] 每个库含 `li.toml` / `src/mod.li` / `tests/` / `targets.toml` / `audit/unsafe.toml`；纯计算库 `forbid` 零 unsafe；系统库 unsafe 块全契约

### 目标注册表
- [x] `scripts/gen_targets.py` 生成 81 个 `targets/*.toml`（M1=2、M2=9、M3=41、M4=29）
- [x] 覆盖 CPU 主流/遗留/小型/RTOS/裸机/内核/UEFI/WASI，GPU（CUDA/AMD GCN·CDNA·RDNA/Intel/Apple/Mali/Adreno/PowerVR），NPU/DSP/FPGA（ANE/Hexagon/TPU/昇腾/寒武纪/瑞芯微/FPGA/C6000/CEVA/Synopsys EV）
- [x] `target.rs` 严格校验（必填键、文件名=id、唯一性、tier/endian/pointer_width 枚举）；`li targets [--json]`
- [x] 仅 `bytecode` 与 `aarch64-apple-darwin` 标记 `implemented=true`；未实现目标构建时如实报错

### 测试、工具与交付
- [x] `tests/lang` 7 文件 14 函数；`tests/e2e` 4 程序；`tests/negative` 12 负例；`scripts/run_negative_tests.py` 17 项
- [x] `examples/` 6 个示例（含原生子集与 AI 端到端）；`scripts/diff_ai.py` 26 项 Python 差分（最大相对误差 1.07e-14）
- [x] `scripts/tcp_echo_server.py`（127.0.0.1:0 + 端口文件原子写 + trap 清理）
- [x] `scripts/run_all_tests.sh` 一键 41 项门禁全部通过
- [x] Rust 集成测试 10 项（目标表、镜像损坏、验证器负例、LOF1 往返、CRC 向量、双后端一致性、panic 退出码等）
- [x] `docs/01…11` 企业级文档 + `README.md` + `notes.md` + `todo.md`
- [x] 全量打包 `li-M1.zip`（排除 target/.li-cache/build）并交付

## M2 · 多目标原生后端与语言增强（阶段一已完成 ✅，其余进行中）

### 基础设施
- [x] 抽象对象格式层（`object.rs`：ObjectFile/Section/Symbol/Reloc 统一视图 + `li objinfo` 解析 Mach-O/ELF64 对象，门禁已断言）
- [x] LIR 优化器 v1：常量折叠、代数化简、死代码消除、不可达块删除、跳转简化、寄存器收缩；开关 `-O0/-O1`（默认 -O1；`optimizer.rs`；集成测试 + `examples/const_opt.li`）
- [x] 统一后端能力声明表（`object::all_caps` + `li caps`：格式/架构/支持能力/最大实参，集成测试与门禁断言）
- [ ] 原生后端补齐 f64（VM 已有，AArch64 需 NEON/FP 标量指令与打印）、数组/结构体、字符串方法、`__env`
- [x] Rust 告警清零并启用 `#![deny(warnings)]`（lib.rs 顶部；`cargo build --release` 零告警）
- [ ] 补充 Rust 模块内单元测试（当前以 15 项集成测试 + 58 项门禁覆盖）
- [ ] 真机验证：Apple Silicon macOS 上执行 hello/fib/native_sum；核对 `LC_UNIXTHREAD.sp` 与 ABI；接入真机/交叉 runner

### 语言增量（M2 冻结清单）
- [x] 枚举与 `match`（穷尽性检查；M2 最小路径：无负载变体 tag 化为 i64 + match 降级为比较链，三后端通用；`tests/lang/10_enum_match.li` + 5 负例；带负载变体仍未支持）
- [x] `for x in a` 迭代数组/区间（区间左闭右开；数组迭代移动数组；支持 break/continue；`tests/lang/08_m2_lang.li`）
- [x] 解引用表达式 `*`（标量借用 `&i64/&f64/&bool/&str` 可读；聚合借用给出明确报错）
- [x] `&mut T` 独占借用与可变借用检查（局部可变借用写回 `*r = v`/`*r += v`、独占/共享互斥检查、`&mut` 形参只读视图；`tests/lang/11_mut_ref.li` + 6 负例；`&mut self` 与形参写回未支持）
- [x] 十六进制 `0x` / 二进制 `0b` 字面量、下划线分隔数字（含空数字/非法诊断；VM 与 x86-64 原生均测试）
- [x] 分支敏感移动/初始化分析（方案 A 快照 + 终结分支不参与合并 + 非终止分支并集；if/match/while/loop/for；`tests/lang/12_branch_move.li` + 2 负例）
- [x] 结构体/枚举方法（`impl` 块最小子集：`self` 按值、`&self` 只读）与关联函数（`类型::名字(...)`）；方法内可访问 `self.字段` 与调用其它方法；`tests/lang/13_impl_methods.li` + 4 负例；`&mut self` 未支持
- [x] 常量 `const`（编译期求值 i64/f64/bool/str、互相引用、类型标注检查、别名路径；`tests/lang/09_const.li` + 3 负例）

### 后端目标（按优先级）
- [x] `x86_64-unknown-linux-gnu`：ELF64 汇编器 + 可重定位 `.o` + 自研 ELF 链接器（静态可执行，`syscall` 直调）+ 宿主机直接执行全量测试（`tools/elf_inspect.py` 独立校验；docs/12）
- [ ] `x86_64-pc-windows-msvc`：COFF 对象 + PE32+ 可执行（导入表/基址重定位）
- [ ] `aarch64-unknown-linux-gnu`：复用 AArch64 汇编器 + ELF 对象/链接器
- [ ] `riscv64gc-unknown-linux-gnu`：RISC-V64 汇编器 + ELF
- [ ] `wasm32-unknown-unknown` / `wasm32-wasi`：Wasm 模块编码器 + WASI 导入
- [ ] Android（四架构）/ iOS / iPadOS / 鸿蒙 OpenHarmony（打包与签名元数据、PIE/动态链接桩）
- [ ] FreeBSD/NetBSD/OpenBSD、UEFI、裸机/RTOS（no_std）最小可执行
- [x] 每个新后端配套模拟器或真机验证 + `macho_inspect` 同级独立检查器（x86-64 已配 `tools/elf_inspect.py` + 宿主机直接执行；AArch64 已配 `macho_inspect.py` + `arm64_emu`）
- [ ] 原生后端补齐 f64/数组/结构体/字符串方法/`__env`（x86-64 与 AArch64 当前均仅 i64/bool/str 子集）
- [x] AArch64 后端 `__panic` 同步改为 stderr（x86-64 已完成；集成测试与门禁已断言）

### 库与安全
- [ ] 官方库扩展到 std 级：集合（Map/Set）、格式化、迭代器函数、JSON/TOML 解析、加密哈希基础
- [ ] 将 `targets.toml` 裁剪规则接入构建驱动并跨目标自动校验
- [x] `audit/unsafe.toml` 与 `unsafe_registry.toml` 纳入 CI 自动比对（`scripts/check_libs_meta.py`，门禁第 5 步）
- [ ] VM 沙箱化（seccomp/namespace 或纯能力模式）；字节码 fuzz 语料与验证器模糊测试
- [ ] 测试计数改为结构化私有通道，解除“测试内不得打印”的约束

## M3 · 高级语言特性、自举与生态（规划）

- [ ] 泛型函数/结构体 + 单态化；trait 与静态分发；闭包（捕获分析）
- [ ] 生命周期标注与返回借用；NLL 风格借用检查；智能指针/所有权容器
- [ ] 标准库完整化（io/net/fs/process/time/sync/async 基础）与文档生成
- [x] M3.1 li 重写词法器（`compiler/li-front/src/lexer.li`）：与种子 `li tokens` 在 corpus 14 + tests/lang + examples 共 36 文件逐字节差分一致
- [x] M3.2 li 重写语法分析器（`parser.li`）+ 种子 `li ast` 规范转储：36/36 差分一致（含语法/词法错误分支）
- [x] M3.3 li 字节码发射器最小核心子集（`emit.li`，AST→指令记录→反汇编清单）：6/6 与种子 `-O0` 反汇编逐字节一致（i64/bool/str、let/赋值/if/while/loop/break/continue/return/函数调用/内建打印与 str_from_i64/短路逻辑/位运算）
- [x] M3.3b（过渡桥）种子新增 `li asm` 将 li 清单汇编链接为可执行 `.libc`，`diff_emit_run.py` 验证 li lasm→li asm→li vm 6/6 实际运行输出/退出码与种子一致
- [x] M3.3c 发射器扩面（已完成子集）：结构体/数组/方法/常量/借用/unsafe 透明降级/`byte_at`/`slice`/系统内建；`diff_emit.py` 8/8、可执行闭环 8/8；完整 `lexer.li`（15 函数 4411 行反汇编）逐字节一致
- [ ] M3.3d 发射器补齐完整语言子集（f64/枚举 match/for/模块与包/use 跨模块路径）并最终由 li 侧直接产出 `.libc` 二进制
- [x] M3.4a 首次自举样例级闭环：种子编译 li 前端→stage1 镜像→stage1 编译 8 样例为 stage2 可执行→与种子输出/退出码一致（`scripts/selfhost_check.py`）
- [ ] M3.4b 完整自举闭环：stage1 编译 li 前端全部模块与自身→stage2→stage3 哈希一致
- [x] M3.5a 基准套件（`benchmarks/fib|sort|strings|ai` + `scripts/bench.py`）与跨后端差分矩阵（`scripts/diff_backends.py` 5/5）
- [ ] M3.5b 泛型/trait/闭包/NLL 等后续语言高特性
- [ ] 包管理器（li.toml 依赖解析、锁文件、本地/远端仓库）与 `li fmt` / `li lint`
- [ ] 跨目标测试矩阵与 CI 扩展（多架构模拟器/真机 runner）

## M4 · 全目标矩阵与发布形态（规划）

- [ ] 自举完成：li 编译器由 li 自身编译（stage2==stage3 哈希一致），Rust 种子退出（当前仅完成文档 17 所述样例级闭环，M3.3d/M3.4b 未完成）
- [ ] 嵌入式/裸机/内核/RTOS 目标后端（LiteOS-M/A、FreeRTOS、Zephyr、UEFI、bare-metal）
- [ ] GPU 后端：NVPTX/CUDA、AMD GCN/CDNA/RDNA、Intel Xe/Arc SPIR-V、Apple Metal、Mali、Adreno、PowerVR（内核方言 + 运行时发射接口 + 模拟/仿真验证）
- [ ] NPU/DSP/FPGA 目标：Apple ANE、Hexagon、TPU、昇腾、寒武纪、瑞芯微、FPGA、TI C6000、CEVA、Synopsys EV
- [ ] 遗留与小型架构：MIPS/PPC32/SPARC/PA-RISC/IA-64/Alpha/m68k/SH-4/ARC/Nios II/OpenRISC/Xtensa/AVR/8051/PIC
- [ ] 优化器 v2（内联、循环优化、逃逸分析、向量化）与差分基准套件
- [ ] 版本号、发布渠道、LTS 策略、安全公告流程

## 已知问题（跟踪中）

- [x] 原生 panic 写 stdout → 统一 stderr（M2：x86-64 与 AArch64 均已写 stderr + 换行，退出码 101）
- [x] Rust 编译器未使用项告警（M2：已清零并启用 `#![deny(warnings)]`）
- [ ] `targets.toml` 裁剪未强制生效（M2）
- [ ] `li test` 计数受 stdout 污染风险（M2 改结构通道）
- [x] `&i64` 形参不可解引用（M2 加 `*`）
- [ ] 分支敏感移动分析缺失（M2）
- [ ] 原生后端（x86-64/AArch64）对 f64、数组、结构体、字符串克隆/切片等 LIR 指令仍报“暂不支持”（M2 后续）
- [ ] 枚举带负载变体（构造/模式/负载提取）未支持（M2 后续）
- [ ] `&mut self` 方法、`&mut` 形参写回、字段/数组元素可变借用未支持（排入 M3 指针/地址借用）
- [ ] x86-64 原生后端尚未支持 >6 参数（System V 栈传参）（M2 后续）
- [ ] `for-in` 迭代会移动数组，缺少按借用迭代（M2 后续）

## M3 · 本轮新增完成项（2026-12-27）
- [x] 发射器：f64（字面量/算术/比较/复合赋值/转换/常量）、数组下标赋值、`__str_ord`、`__panic` never、`__sys_read_file/write_file` 返回类型
- [x] 发射器：多模块 AST 束、模块前缀符号、Use/Mod 别名解析、字段/参数/返回类型规范化
- [x] li-front 包模式（li.toml 依赖闭包、子模块、`src/main.li` 自动成束；`lasm`/`emit`）
- [x] 发射器产出的 stage1 编译 hello 与 emit_corpus 样例 8/8 输出/退出码一致；包模式解析自身源码成功
- [ ] 完整包模式 stage1→stage2→stage3 哈希一致（脚本 `scripts/selfhost_check.py --full` 已就绪，尚未实跑完整）
- [x] Cargo 多 crate Workspace（li-ast/li-lexer/li-parser/li-astdump/li-tomlkit + li-seed）
- [x] 公开仓库治理文档与骨架、双许可证 MIT OR Apache-2.0、CI/模板、火种包脚本

