//! li 种子编译器（bootstrap）— M2 施工段 | EN: li seed compiler (bootstrap) — M2 milestone
//!
//! 说明：本 crate 是 li 语言的 Rust 种子编译器，最终将在 M2–M4 被 li 自举替代并退出发行版。 | EN: Note: this crate is the Rust seed compiler for li, to be replaced by native li self-hosting in M2–M4 and retired from releases.
//! 整个编译器只依赖 Rust 标准库，不引入任何第三方 crate，保证离线可构建、可审计。 | EN: The whole compiler depends only on the Rust standard library, with no third-party crates, for offline builds and auditability.

#![deny(warnings)] // M2：警告清零并升级为编译错误，防止技术债回潮 | EN: M2: warnings are cleared and upgraded to compile errors to prevent technical debt regressions

pub const COMPILER_VERSION: &str = "0.2.1-M2-seed";

// 多 Crate Workspace：基础叶子模块已拆为独立 crate，这里重导出以保持既有 crate::ast / crate::lexer 等路径兼容。 | EN: Multi-crate workspace: base leaf modules are split into separate crates; re-export here to preserve crate::ast / crate::lexer paths.
pub use li_ast as ast;
pub use li_lexer as lexer;
pub use li_parser as parser;
pub use li_astdump as astdump;
pub use li_tomlkit::tomlmini;
pub use li_tomlkit::target;

pub mod sema;       // 名称解析、类型检查、所有权与借用检查、不安全策略 | EN: Name resolution, type checking, ownership/borrow checking, unsafe policy
pub mod lir;        // 低层中间表示（LIR） | EN: low-level intermediate representation (LIR)
pub mod optimizer;  // LIR 优化器 v1：常量折叠/代数化简/跳转简化/不可达删除/DCE（M2） | EN: LIR optimizer v1: constant folding/algebraic simplification/jump simplification/unreachable removal/DCE (M2)
pub mod builtin;    // 语言内建原语元数据（纯元数据） | EN: Language built-in primitive metadata (metadata only)
pub mod aarch64;    // AArch64 汇编器与 Mach-O 对象文件生成器 | EN: AArch64 assembler and Mach-O object file generator
pub mod macho_link; // 自研 Mach-O 链接器与结构校验 | EN: In-house Mach-O linker and structural validator
pub mod x86_64;     // x86-64 机器码编码器与 ELF64 对象写出器（M2） | EN: x86-64 machine-code encoder and ELF64 object writer (M2)
pub mod elf_link;   // 自研 ELF64 链接器与结构校验（M2） | EN: In-house ELF64 linker and structural validator (M2)
pub mod arm64_emu;  // AArch64 模拟执行器（仅用于交叉验证原生后端语义） | EN: AArch64 emulator (used only to cross-check native backend semantics)
pub mod object;     // 统一对象格式抽象层（UOF）与后端能力声明表（M2） | EN: Unified Object Format abstraction (UOF) and backend capability table (M2)
pub mod driver;     // 编译驱动：构建、测试、审计、增量缓存 | EN: Compilation driver: build, test, audit, incremental cache