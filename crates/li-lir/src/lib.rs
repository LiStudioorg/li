//! # li-lir
//!
//! “李 / li”语言低层三地址 IR 定义、HIR→LIR 降级与文本打印。
//!
//! LIR 使用无限虚拟寄存器（`%0`、`%1`、…）、显式常量/二元/调用/分支/返回
//! 指令以及字符串表与全局数据表；控制流由标签与条件分支表达。M2 在保留
//! M1 标量指令形状的基础上新增浮点、检查/环绕/饱和算术、栈槽聚合内存、
//! 结构体/枚举/元组/字符串布局、模式匹配、借用与析构调用等指令。

use std::collections::{HashMap, HashSet};
use std::fmt;

use li_hir::{
    format_static_text, split_format, FormatPart, HirBinaryOp, HirBlock, HirExpr, HirExprKind,
    HirPattern, HirProgram, HirStmt, HirUnaryOp, LocalId, Ty,
};
use li_lexer::Span;

/// 虚拟寄存器编号。
pub type VReg = u32;

/// LIR 操作数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operand {
    /// 虚拟寄存器。
    Reg(VReg),
    /// 64 位立即数。
    Imm(i64),
}

/// LIR 一元运算。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LirUnOp {
    /// 算术取负。
    Neg,
    /// 逻辑非（0/1）。
    Not,
}

/// LIR 二元运算（均为 64 位有符号/布尔整数语义）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LirBinOp {
    /// 加法。
    Add,
    /// 减法。
    Sub,
    /// 乘法。
    Mul,
    /// 有符号除法。
    Div,
    /// 有符号取余。
    Rem,
    /// 按位与。
    And,
    /// 按位或。
    Or,
    /// 按位异或。
    Xor,
    /// 左移。
    Shl,
    /// 算术右移。
    Shr,
    /// 相等比较（返回 0/1）。
    Eq,
    /// 不等比较。
    Ne,
    /// 有符号小于。
    Lt,
    /// 有符号大于。
    Gt,
    /// 有符号小于等于。
    Le,
    /// 有符号大于等于。
    Ge,
}

impl LirBinOp {
    /// 文本助记符。
    pub const fn mnemonic(self) -> &'static str {
        match self {
            LirBinOp::Add => "add",
            LirBinOp::Sub => "sub",
            LirBinOp::Mul => "mul",
            LirBinOp::Div => "div",
            LirBinOp::Rem => "rem",
            LirBinOp::And => "and",
            LirBinOp::Or => "or",
            LirBinOp::Xor => "xor",
            LirBinOp::Shl => "shl",
            LirBinOp::Shr => "shr",
            LirBinOp::Eq => "eq",
            LirBinOp::Ne => "ne",
            LirBinOp::Lt => "lt",
            LirBinOp::Gt => "gt",
            LirBinOp::Le => "le",
            LirBinOp::Ge => "ge",
        }
    }
}

/// 浮点二元运算。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FBinOp {
    /// 浮点加法。
    Add,
    /// 浮点减法。
    Sub,
    /// 浮点乘法。
    Mul,
    /// 浮点除法。
    Div,
    /// 浮点相等（有序，NaN 为假）。
    Eq,
    /// 浮点不等（NaN 为真）。
    Ne,
    /// 浮点小于。
    Lt,
    /// 浮点大于。
    Gt,
    /// 浮点小于等于。
    Le,
    /// 浮点大于等于。
    Ge,
}

impl FBinOp {
    /// 文本助记符。
    pub const fn mnemonic(self) -> &'static str {
        match self {
            FBinOp::Add => "fadd",
            FBinOp::Sub => "fsub",
            FBinOp::Mul => "fmul",
            FBinOp::Div => "fdiv",
            FBinOp::Eq => "feq",
            FBinOp::Ne => "fne",
            FBinOp::Lt => "flt",
            FBinOp::Gt => "fgt",
            FBinOp::Le => "fle",
            FBinOp::Ge => "fge",
        }
    }
}

/// 饱和整数运算。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SatOp {
    /// 饱和加法。
    Add,
    /// 饱和减法。
    Sub,
    /// 饱和乘法。
    Mul,
}

impl SatOp {
    /// 文本助记符。
    pub const fn mnemonic(self) -> &'static str {
        match self {
            SatOp::Add => "sadd",
            SatOp::Sub => "ssub",
            SatOp::Mul => "smul",
        }
    }
}

/// 调用实参的 ABI 类别（聚合值按指针放入整数寄存器）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgKind {
    /// 整数寄存器参数（整数/布尔/字符/引用/聚合指针）。
    Int,
    /// 浮点寄存器参数（`xmm0..`）。
    Float,
}

/// 调用返回值的 ABI 类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetKind {
    /// 整数寄存器 `rax`。
    Int,
    /// 浮点寄存器 `xmm0`。
    Float,
    /// 空返回（忽略返回值）。
    Void,
}

/// LIR 指令。
#[derive(Debug, Clone, PartialEq)]
pub enum LirInstr {
    /// `dst = const value`
    Const {
        /// 目标寄存器。
        dst: VReg,
        /// 常量值。
        value: i64,
    },
    /// `dst = src`
    Copy {
        /// 目标寄存器。
        dst: VReg,
        /// 源操作数。
        src: Operand,
    },
    /// `dst = addr @s{id}`
    StrAddr {
        /// 目标寄存器。
        dst: VReg,
        /// 字符串表下标。
        id: u32,
    },
    /// `dst = addr symbol`（全局数据符号地址）。
    SymAddr {
        /// 目标寄存器。
        dst: VReg,
        /// 符号名。
        symbol: String,
    },
    /// 一元运算。
    Un {
        /// 目标寄存器。
        dst: VReg,
        /// 运算符。
        op: LirUnOp,
        /// 源操作数。
        src: Operand,
    },
    /// 二元运算（位运算/比较/无条件安全运算）。
    Bin {
        /// 目标寄存器。
        dst: VReg,
        /// 运算符。
        op: LirBinOp,
        /// 左操作数。
        lhs: Operand,
        /// 右操作数。
        rhs: Operand,
    },
    /// 浮点常量（按 64 位比特存放）。
    FConst {
        /// 目标寄存器。
        dst: VReg,
        /// IEEE-754 比特。
        bits: u64,
    },
    /// 浮点二元运算或比较。
    FBin {
        /// 目标寄存器。
        dst: VReg,
        /// 运算符。
        op: FBinOp,
        /// 左操作数。
        lhs: Operand,
        /// 右操作数。
        rhs: Operand,
    },
    /// 浮点取负。
    FNeg {
        /// 目标寄存器。
        dst: VReg,
        /// 源操作数。
        src: Operand,
    },
    /// 带溢出/除零/越界检查的整数二元运算，失败跳到 `fail` 标签。
    CheckedBin {
        /// 目标寄存器。
        dst: VReg,
        /// 运算符（Add/Sub/Mul/Div/Rem/Shl/Shr）。
        op: LirBinOp,
        /// 左操作数。
        lhs: Operand,
        /// 右操作数。
        rhs: Operand,
        /// 失败跳转标签。
        fail: String,
    },
    /// 带溢出检查的整数取负。
    CheckedNeg {
        /// 目标寄存器。
        dst: VReg,
        /// 源操作数。
        src: Operand,
        /// 失败跳转标签。
        fail: String,
    },
    /// 回绕整数运算（`+% -% *% <<%`）。
    WrapBin {
        /// 目标寄存器。
        dst: VReg,
        /// 运算符。
        op: LirBinOp,
        /// 左操作数。
        lhs: Operand,
        /// 右操作数。
        rhs: Operand,
    },
    /// 饱和整数运算（`+| -| *|`）。
    SatBin {
        /// 目标寄存器。
        dst: VReg,
        /// 运算符。
        op: SatOp,
        /// 左操作数。
        lhs: Operand,
        /// 右操作数。
        rhs: Operand,
    },
    /// 直接函数调用（M1 整数 ABI：参数最多 6 个整数寄存器，返回值 `rax`）。
    Call {
        /// 返回值目标寄存器（返回值在 rax，随后写入该虚拟寄存器）。
        dst: VReg,
        /// 被调用符号名。
        func: String,
        /// 实参操作数（最多 6 个）。
        args: Vec<Operand>,
    },
    /// 带 ABI 类别信息的调用（支持浮点 `xmm` 与聚合隐藏 `r10` sret 指针）。
    CallTyped {
        /// 返回值目标寄存器。
        dst: VReg,
        /// 被调用符号名。
        func: String,
        /// 实参操作数（最多 6 个）。
        args: Vec<Operand>,
        /// 每个实参的 ABI 类别。
        arg_kinds: Vec<ArgKind>,
        /// 返回值类别。
        ret_kind: RetKind,
        /// 聚合返回值的隐藏 sret 目标指针。
        sret: Option<Operand>,
    },
    /// 从 ABI 参数寄存器读取参数到虚拟寄存器。
    ReceiveParam {
        /// 目标寄存器。
        dst: VReg,
        /// 同类寄存器中的序号（整数从 `rdi` 数，浮点从 `xmm0` 数）。
        index: u32,
        /// 类别。
        kind: ArgKind,
    },
    /// 标签定义。
    Label(String),
    /// 无条件跳转。
    Jump(String),
    /// 条件分支：`cond` 为真/假时跳到 `label`。
    Branch {
        /// 条件操作数。
        cond: Operand,
        /// 为 `true` 时条件为非零跳转，否则为零跳转。
        if_true: bool,
        /// 目标标签。
        label: String,
    },
    /// 函数返回（`None` 表示空返回，约定返回 0）。
    Return(Option<Operand>),
    /// 浮点函数返回（值写入 `xmm0`）。
    ReturnFloat(Operand),
    /// 进入聚合返回函数时把隐藏 `r10` sret 指针保存到虚拟寄存器。
    EnterSret {
        /// 保存 sret 指针的目标寄存器。
        dst: VReg,
    },
    /// 聚合返回：把 sret 指针放入 `rax` 并返回。
    ReturnSret(Operand),
    /// 在栈帧中分配 `size` 字节槽，地址写入 `dst`。
    AllocSlot {
        /// 目标寄存器。
        dst: VReg,
        /// 字节数（8 的倍数）。
        size: u64,
    },
    /// `dst = *(base + offset)`
    Load {
        /// 目标寄存器。
        dst: VReg,
        /// 基址指针操作数。
        base: Operand,
        /// 字节偏移。
        offset: u32,
    },
    /// `*(base + offset) = src`
    Store {
        /// 基址指针操作数。
        base: Operand,
        /// 字节偏移。
        offset: u32,
        /// 写入值。
        src: Operand,
    },
    /// 复制 `size` 字节：`*dst = *src`（可重叠按从低到高逐字复制）。
    MemCopy {
        /// 目标指针。
        dst: Operand,
        /// 源指针。
        src: Operand,
        /// 字节数（8 的倍数）。
        size: u64,
    },
    /// 把 `size` 字节清零。
    MemZero {
        /// 目标指针。
        dst: Operand,
        /// 字节数（8 的倍数）。
        size: u64,
    },
    /// `dst = base + offset`（指针偏移）。
    PtrAdd {
        /// 目标寄存器。
        dst: VReg,
        /// 基址指针操作数。
        base: Operand,
        /// 字节偏移。
        offset: i64,
    },
}

/// 全局数据区中引用字符串符号的重定位。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LirGlobalReloc {
    /// 相对全局数据起点的字节偏移。
    pub offset: usize,
    /// 字符串表下标（链接符号 `__li_str_{id}`）。
    pub string_id: u32,
}

/// 顶层常量/静态项的已求值数据布局。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LirGlobal {
    /// 符号名。
    pub name: String,
    /// 初始化字节。
    pub bytes: Vec<u8>,
    /// 需要写入字符串地址的重定位。
    pub relocs: Vec<LirGlobalReloc>,
}

/// 低层函数。
#[derive(Debug, Clone, PartialEq)]
pub struct LirFunc {
    /// 函数名（同时作为链接符号名）。
    pub name: String,
    /// 参数虚拟寄存器（按 ABI 顺序，最多 6 个）。
    pub params: Vec<VReg>,
    /// 函数内虚拟寄存器总数（编号 `0..num_vregs`）。
    pub num_vregs: u32,
    /// 线性指令序列（含标签与分支）。
    pub instrs: Vec<LirInstr>,
}

/// 低层程序（单模块自包含）。
#[derive(Debug, Clone, PartialEq)]
pub struct LirProgram {
    /// 函数列表。
    pub funcs: Vec<LirFunc>,
    /// 只读字符串表（UTF-8 字节）。
    pub strings: Vec<Vec<u8>>,
    /// 全局数据区（可写，位于映像数据段）。
    pub globals: Vec<LirGlobal>,
}

/// LIR 降级错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LirError {
    /// 中文错误消息。
    pub message_zh: String,
    /// 英文错误消息。
    pub message_en: String,
    /// 出错源码区间。
    pub span: Span,
}

impl LirError {
    /// 创建 LIR 错误。
    pub fn new(message_zh: impl Into<String>, message_en: impl Into<String>, span: Span) -> Self {
        Self {
            message_zh: message_zh.into(),
            message_en: message_en.into(),
            span,
        }
    }
}

impl fmt::Display for LirError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}: {} ({})",
            self.span.start_line, self.span.start_col, self.message_zh, self.message_en
        )
    }
}

impl std::error::Error for LirError {}

fn align8(value: u64) -> u64 {
    (value + 7) & !7
}

fn is_aggregate(ty: &Ty) -> bool {
    ty.is_aggregate_value()
}

fn struct_field_offset(program: &HirProgram, name: &str, index: u32) -> u64 {
    let Some(st) = program.find_struct(name) else {
        return 0;
    };
    st.fields
        .iter()
        .take(index as usize)
        .map(|field| program.ty_size(&field.ty))
        .sum()
}

fn tuple_field_offset(program: &HirProgram, elems: &[Ty], index: u32) -> u64 {
    elems
        .iter()
        .take(index as usize)
        .map(|ty| program.ty_size(ty))
        .sum()
}

fn enum_field_offset(
    program: &HirProgram,
    enum_name: &str,
    variant_index: u32,
    field_index: u32,
) -> u64 {
    let Some(en) = program.find_enum(enum_name) else {
        return 8;
    };
    let Some(variant) = en.variants.get(variant_index as usize) else {
        return 8;
    };
    8 + variant
        .fields
        .iter()
        .take(field_index as usize)
        .map(|field| program.ty_size(&field.ty))
        .sum::<u64>()
}

fn enum_variant_field_ty(
    program: &HirProgram,
    enum_name: &str,
    variant_index: u32,
    field_index: u32,
) -> Ty {
    program
        .find_enum(enum_name)
        .and_then(|en| en.variants.get(variant_index as usize))
        .and_then(|variant| variant.fields.get(field_index as usize))
        .map_or(Ty::I64, |field| field.ty.clone())
}

/// 将类型化 HIR 程序降级为 LIR。
pub fn lower_program(program: &HirProgram) -> Result<LirProgram, LirError> {
    let mut strings = Vec::new();
    let mut globals = Vec::new();
    for global in &program.globals {
        let mut visiting = HashSet::new();
        visiting.insert(global.name.clone());
        let (bytes, relocs) = eval_const_global(
            program,
            &mut strings,
            &global.name,
            &mut visiting,
            global.span,
        )?;
        globals.push(LirGlobal {
            name: global.name.clone(),
            bytes,
            relocs,
        });
    }
    let mut funcs = Vec::new();
    for func in &program.funcs {
        let lowered = lower_function(program, &mut strings, func)?;
        funcs.push(lowered);
    }
    Ok(LirProgram {
        funcs,
        strings,
        globals,
    })
}

/// `lower` 是 `lower_program` 的简写别名。
pub fn lower(program: &HirProgram) -> Result<LirProgram, LirError> {
    lower_program(program)
}

// ----------------------------------------------------------------------
// 全局常量求值
// ----------------------------------------------------------------------

fn const_int(program: &HirProgram, expr: &HirExpr) -> Result<i64, LirError> {
    match &expr.kind {
        HirExprKind::IntLit(value) => Ok(*value),
        HirExprKind::BoolLit(value) => Ok(i64::from(*value)),
        HirExprKind::CharLit(value) => Ok(*value as i64),
        HirExprKind::Null => Ok(0),
        HirExprKind::Unary { op, expr } => {
            let value = const_int(program, expr)?;
            match op {
                HirUnaryOp::Neg => Ok(value.wrapping_neg()),
                HirUnaryOp::Not => Ok(i64::from(value == 0)),
                _ => Err(LirError::new(
                    "全局常量初始化不支持该一元运算",
                    "global constant initializer does not support this unary operation",
                    expr.span,
                )),
            }
        }
        HirExprKind::Binary { op, lhs, rhs } => {
            let left = const_int(program, lhs)?;
            let right = const_int(program, rhs)?;
            eval_int_bin(*op, left, right, expr.span)
        }
        HirExprKind::Global(name) => {
            let mut visiting = HashSet::new();
            visiting.insert(name.clone());
            let Some(global) = program.globals.iter().find(|g| &g.name == name) else {
                return Err(LirError::new(
                    format!("全局常量 '{name}' 不存在"),
                    format!("global constant '{name}' does not exist"),
                    expr.span,
                ));
            };
            let inner = const_int(program, &global.init)?;
            Ok(inner)
        }
        _ => Err(LirError::new(
            "全局常量初始化必须是整数常量表达式",
            "global constant initializer must be an integer constant expression",
            expr.span,
        )),
    }
}

fn const_float(program: &HirProgram, expr: &HirExpr) -> Result<f64, LirError> {
    match &expr.kind {
        HirExprKind::FloatLit(value) => Ok(*value),
        HirExprKind::IntLit(value) => Ok(*value as f64),
        HirExprKind::Unary {
            op: HirUnaryOp::Neg,
            expr,
        } => Ok(-const_float(program, expr)?),
        HirExprKind::Binary { op, lhs, rhs } => {
            let left = const_float(program, lhs)?;
            let right = const_float(program, rhs)?;
            Ok(match op {
                HirBinaryOp::Add => left + right,
                HirBinaryOp::Sub => left - right,
                HirBinaryOp::Mul => left * right,
                HirBinaryOp::Div => left / right,
                _ => {
                    return Err(LirError::new(
                        "全局浮点常量初始化不支持该运算符",
                        "global float constant initializer does not support this operator",
                        expr.span,
                    ))
                }
            })
        }
        HirExprKind::Global(name) => {
            let Some(global) = program.globals.iter().find(|g| &g.name == name) else {
                return Err(LirError::new(
                    format!("全局常量 '{name}' 不存在"),
                    format!("global constant '{name}' does not exist"),
                    expr.span,
                ));
            };
            const_float(program, &global.init)
        }
        _ => Err(LirError::new(
            "全局常量初始化必须是浮点常量表达式",
            "global constant initializer must be a float constant expression",
            expr.span,
        )),
    }
}

fn eval_int_bin(op: HirBinaryOp, left: i64, right: i64, span: Span) -> Result<i64, LirError> {
    let result = match op {
        HirBinaryOp::Add => left.checked_add(right),
        HirBinaryOp::Sub => left.checked_sub(right),
        HirBinaryOp::Mul => left.checked_mul(right),
        HirBinaryOp::Div => left.checked_div(right),
        HirBinaryOp::Rem => left.checked_rem(right),
        HirBinaryOp::AddPercent => Some(left.wrapping_add(right)),
        HirBinaryOp::SubPercent => Some(left.wrapping_sub(right)),
        HirBinaryOp::MulPercent => Some(left.wrapping_mul(right)),
        HirBinaryOp::AddPipe => Some(left.saturating_add(right)),
        HirBinaryOp::SubPipe => Some(left.saturating_sub(right)),
        HirBinaryOp::MulPipe => Some(left.saturating_mul(right)),
        HirBinaryOp::BitAnd => Some(left & right),
        HirBinaryOp::BitOr => Some(left | right),
        HirBinaryOp::BitXor => Some(left ^ right),
        HirBinaryOp::Shl => {
            if (0..64).contains(&right) {
                Some(left << right)
            } else {
                None
            }
        }
        HirBinaryOp::Shr => {
            if (0..64).contains(&right) {
                Some(left >> right)
            } else {
                None
            }
        }
        HirBinaryOp::ShlPercent => Some(left.wrapping_shl((right & 63) as u32)),
        HirBinaryOp::Eq => Some(i64::from(left == right)),
        HirBinaryOp::Ne => Some(i64::from(left != right)),
        HirBinaryOp::Lt => Some(i64::from(left < right)),
        HirBinaryOp::Gt => Some(i64::from(left > right)),
        HirBinaryOp::Le => Some(i64::from(left <= right)),
        HirBinaryOp::Ge => Some(i64::from(left >= right)),
        HirBinaryOp::And => Some(i64::from(left != 0 && right != 0)),
        HirBinaryOp::Or => Some(i64::from(left != 0 || right != 0)),
    };
    result.ok_or_else(|| {
        LirError::new(
            format!("全局常量表达式中的运算 '{}' 失败（溢出或除零）", op.symbol()),
            format!(
                "operation '{}' in global constant initializer failed (overflow or division by zero)",
                op.symbol()
            ),
            span,
        )
    })
}

fn eval_const_expr(
    program: &HirProgram,
    strings: &mut Vec<Vec<u8>>,
    expr: &HirExpr,
) -> Result<(Vec<u8>, Vec<LirGlobalReloc>), LirError> {
    let size = align8(program.ty_size(&expr.ty)) as usize;
    let mut bytes = vec![0u8; size];
    let mut relocs = Vec::new();
    match &expr.kind {
        HirExprKind::IntLit(value) => bytes[..8].copy_from_slice(&value.to_le_bytes()),
        HirExprKind::BoolLit(value) => bytes[..8].copy_from_slice(&i64::from(*value).to_le_bytes()),
        HirExprKind::CharLit(value) => bytes[..8].copy_from_slice(&(*value as i64).to_le_bytes()),
        HirExprKind::Null => bytes[..8].copy_from_slice(&0i64.to_le_bytes()),
        HirExprKind::FloatLit(value) => bytes[..8].copy_from_slice(&value.to_bits().to_le_bytes()),
        HirExprKind::StringLit(text) => {
            let id = intern_string(strings, text.as_bytes());
            relocs.push(LirGlobalReloc {
                offset: 0,
                string_id: id,
            });
            bytes[8..16].copy_from_slice(&(text.len() as i64).to_le_bytes());
        }
        HirExprKind::Global(name) => {
            let mut visiting = HashSet::new();
            visiting.insert(name.clone());
            return eval_const_global(program, strings, name, &mut visiting, expr.span);
        }
        HirExprKind::Unary { op, expr: inner } => match expr.ty {
            Ty::F64 => {
                let value = const_float(program, inner)?;
                let value = if matches!(op, HirUnaryOp::Neg) {
                    -value
                } else {
                    value
                };
                bytes[..8].copy_from_slice(&value.to_bits().to_le_bytes());
            }
            _ => {
                let value = const_int(program, expr)?;
                bytes[..8].copy_from_slice(&value.to_le_bytes());
            }
        },
        HirExprKind::Binary { lhs, rhs, .. } => match expr.ty {
            Ty::F64 | Ty::Bool if expr.ty == Ty::F64 => {
                let value = const_float(program, expr)?;
                bytes[..8].copy_from_slice(&value.to_bits().to_le_bytes());
            }
            Ty::Bool => {
                // 布尔比较/逻辑表达式。
                let value = const_bool(program, expr)?;
                bytes[..8].copy_from_slice(&i64::from(value).to_le_bytes());
            }
            _ => {
                let _ = (lhs, rhs);
                let value = const_int(program, expr)?;
                bytes[..8].copy_from_slice(&value.to_le_bytes());
            }
        },
        HirExprKind::Tuple { elems } => {
            let mut offset = 0usize;
            for elem in elems {
                let (part, part_relocs) = eval_const_expr(program, strings, elem)?;
                copy_const_part(&mut bytes, &mut relocs, offset, &part, &part_relocs);
                offset += part.len();
            }
        }
        HirExprKind::StructLit { name, fields } => {
            for (index, value) in fields {
                let offset = struct_field_offset(program, name, *index) as usize;
                let (part, part_relocs) = eval_const_expr(program, strings, value)?;
                copy_const_part(&mut bytes, &mut relocs, offset, &part, &part_relocs);
            }
        }
        HirExprKind::EnumLit {
            enum_name,
            variant_index,
            fields,
            ..
        } => {
            bytes[..8].copy_from_slice(&(*variant_index as i64).to_le_bytes());
            for (index, value) in fields {
                let offset = enum_field_offset(program, enum_name, *variant_index, *index) as usize;
                let (part, part_relocs) = eval_const_expr(program, strings, value)?;
                copy_const_part(&mut bytes, &mut relocs, offset, &part, &part_relocs);
            }
        }
        HirExprKind::Format { fmt, .. } => {
            let text = format_static_text(fmt).ok_or_else(|| {
                LirError::new(
                    "动态字符串格式化需 M3 分配库支持堆字符串后可用",
                    "dynamic string formatting requires M3 allocator support for heap strings",
                    expr.span,
                )
            })?;
            let id = intern_string(strings, text.as_bytes());
            relocs.push(LirGlobalReloc {
                offset: 0,
                string_id: id,
            });
            bytes[8..16].copy_from_slice(&(text.len() as i64).to_le_bytes());
        }
        _ => {
            return Err(LirError::new(
                "全局常量初始化表达式不受支持",
                "unsupported expression in global constant initializer",
                expr.span,
            ))
        }
    }
    Ok((bytes, relocs))
}

fn const_bool(program: &HirProgram, expr: &HirExpr) -> Result<bool, LirError> {
    match &expr.kind {
        HirExprKind::BoolLit(value) => Ok(*value),
        HirExprKind::Unary {
            op: HirUnaryOp::Not,
            expr,
        } => Ok(!const_bool(program, expr)?),
        HirExprKind::Binary { op, lhs, rhs } => {
            if matches!(op, HirBinaryOp::And | HirBinaryOp::Or) {
                let left = const_bool(program, lhs)?;
                let right = const_bool(program, rhs)?;
                return Ok(match op {
                    HirBinaryOp::And => left && right,
                    _ => left || right,
                });
            }
            let left = const_int(program, lhs)?;
            let right = const_int(program, rhs)?;
            let value = eval_int_bin(*op, left, right, expr.span)?;
            Ok(value != 0)
        }
        _ => Ok(const_int(program, expr)? != 0),
    }
}

fn copy_const_part(
    bytes: &mut [u8],
    relocs: &mut Vec<LirGlobalReloc>,
    offset: usize,
    part: &[u8],
    part_relocs: &[LirGlobalReloc],
) {
    if offset + part.len() <= bytes.len() {
        bytes[offset..offset + part.len()].copy_from_slice(part);
    }
    for reloc in part_relocs {
        relocs.push(LirGlobalReloc {
            offset: offset + reloc.offset,
            string_id: reloc.string_id,
        });
    }
}

fn eval_const_global(
    program: &HirProgram,
    strings: &mut Vec<Vec<u8>>,
    name: &str,
    visiting: &mut HashSet<String>,
    span: Span,
) -> Result<(Vec<u8>, Vec<LirGlobalReloc>), LirError> {
    let Some(global) = program.globals.iter().find(|g| g.name == name) else {
        return Err(LirError::new(
            format!("全局常量 '{name}' 不存在"),
            format!("global constant '{name}' does not exist"),
            span,
        ));
    };
    if visiting.contains(name) && visiting.len() > 1 {
        return Err(LirError::new(
            format!("全局常量 '{name}' 的初始化存在循环依赖"),
            format!("global constant '{name}' has a cyclic initializer"),
            span,
        ));
    }
    eval_const_expr(program, strings, &global.init).map_err(|mut error| {
        if error.span.start == 0 && error.span.end == 0 {
            error.span = global.span;
        }
        error
    })
}

fn intern_string(strings: &mut Vec<Vec<u8>>, bytes: &[u8]) -> u32 {
    if let Some(index) = strings.iter().position(|existing| existing == bytes) {
        return index as u32;
    }
    let id = strings.len() as u32;
    strings.push(bytes.to_vec());
    id
}

// ----------------------------------------------------------------------
// 函数降级
// ----------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LocalRepr {
    /// 标量值直接保存在局部编号对应的虚拟寄存器中。
    Scalar(u32),
    /// 标量值的地址保存在局部编号对应的虚拟寄存器中（被借用）。
    Slot(u32),
    /// 聚合值的地址保存在局部编号对应的虚拟寄存器中。
    Agg(u32),
}

struct FuncLowerer<'a> {
    program: &'a HirProgram,
    strings: &'a mut Vec<Vec<u8>>,
    instrs: Vec<LirInstr>,
    fail_instrs: Vec<LirInstr>,
    next_vreg: u32,
    next_label: u32,
    loops: Vec<LoopTargets>,
    locals: Vec<LocalRepr>,
    local_tys: Vec<Ty>,
    scopes: Vec<Vec<LocalId>>,
    drop_flags: HashMap<LocalId, VReg>,
    ret_ty: Ty,
    sret_vreg: Option<VReg>,
}

struct LoopTargets {
    break_label: String,
    continue_label: String,
    scope_depth: usize,
}

fn collect_borrow_roots(expr: &HirExpr, out: &mut HashSet<LocalId>) {
    match &expr.kind {
        HirExprKind::BorrowExpr { target, .. } => {
            if let Some(root) = place_root(target) {
                out.insert(root);
            }
            collect_borrow_roots(target, out);
        }
        HirExprKind::Borrow { local, .. } | HirExprKind::Move { local } => {
            out.insert(*local);
        }
        HirExprKind::Unary { expr, .. } => collect_borrow_roots(expr, out),
        HirExprKind::Binary { lhs, rhs, .. } => {
            collect_borrow_roots(lhs, out);
            collect_borrow_roots(rhs, out);
        }
        HirExprKind::Call { args, .. } => {
            for arg in args {
                collect_borrow_roots(arg, out);
            }
        }
        HirExprKind::Block(block) => collect_block_borrows(block, out),
        HirExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            collect_borrow_roots(cond, out);
            collect_block_borrows(then_block, out);
            if let Some(branch) = else_branch {
                collect_borrow_roots(branch, out);
            }
        }
        HirExprKind::While { cond, body } => {
            collect_borrow_roots(cond, out);
            collect_block_borrows(body, out);
        }
        HirExprKind::ForRange {
            start, end, body, ..
        } => {
            collect_borrow_roots(start, out);
            collect_borrow_roots(end, out);
            collect_block_borrows(body, out);
        }
        HirExprKind::Return { value: Some(value) } => {
            collect_borrow_roots(value, out);
        }
        HirExprKind::Print { args, .. } | HirExprKind::Format { args, .. } => {
            for arg in args {
                collect_borrow_roots(arg, out);
            }
        }
        HirExprKind::Assert { cond, .. } => collect_borrow_roots(cond, out),
        HirExprKind::Deref { expr } => collect_borrow_roots(expr, out),
        HirExprKind::Field { base, .. } | HirExprKind::TupleField { base, .. } => {
            collect_borrow_roots(base, out)
        }
        HirExprKind::Tuple { elems } => {
            for elem in elems {
                collect_borrow_roots(elem, out);
            }
        }
        HirExprKind::StructLit { fields, .. } | HirExprKind::EnumLit { fields, .. } => {
            for (_, value) in fields {
                collect_borrow_roots(value, out);
            }
        }
        HirExprKind::Match { scrutinee, arms } => {
            collect_borrow_roots(scrutinee, out);
            for arm in arms {
                collect_borrow_roots(&arm.body, out);
            }
        }
        HirExprKind::Clone { expr, .. } | HirExprKind::Forget(expr) => {
            collect_borrow_roots(expr, out)
        }
        _ => {}
    }
}

fn collect_block_borrows(block: &HirBlock, out: &mut HashSet<LocalId>) {
    for stmt in &block.stmts {
        match stmt {
            HirStmt::Let { init, .. } => collect_borrow_roots(init, out),
            HirStmt::Assign { target, value, .. } => {
                collect_borrow_roots(target, out);
                collect_borrow_roots(value, out);
            }
            HirStmt::Expr(expr) => collect_borrow_roots(expr, out),
            HirStmt::Declare { .. } => {}
        }
    }
    if let Some(tail) = &block.tail {
        collect_borrow_roots(tail, out);
    }
}

fn place_root(expr: &HirExpr) -> Option<LocalId> {
    match &expr.kind {
        HirExprKind::Local(id) => Some(*id),
        HirExprKind::Field { base, .. } | HirExprKind::TupleField { base, .. } => place_root(base),
        HirExprKind::Deref { expr } => match &expr.kind {
            HirExprKind::Local(id) => Some(*id),
            HirExprKind::Field { base, .. } | HirExprKind::TupleField { base, .. } => {
                place_root(base)
            }
            _ => None,
        },
        _ => None,
    }
}

fn lower_function(
    program: &HirProgram,
    strings: &mut Vec<Vec<u8>>,
    func: &li_hir::HirFunc,
) -> Result<LirFunc, LirError> {
    let mut borrowed = HashSet::new();
    collect_block_borrows(&func.body, &mut borrowed);
    let local_tys: Vec<Ty> = func.locals.iter().map(|local| local.ty.clone()).collect();
    let mut locals = Vec::with_capacity(func.locals.len());
    for local in &func.locals {
        let id = local.id.0;
        if is_aggregate(&local.ty) {
            locals.push(LocalRepr::Agg(id));
        } else if borrowed.contains(&local.id) {
            locals.push(LocalRepr::Slot(id));
        } else {
            locals.push(LocalRepr::Scalar(id));
        }
    }

    let mut ctx = FuncLowerer {
        program,
        strings,
        instrs: Vec::new(),
        fail_instrs: Vec::new(),
        next_vreg: func.locals.len() as u32,
        next_label: 0,
        loops: Vec::new(),
        locals,
        local_tys,
        scopes: Vec::new(),
        drop_flags: HashMap::new(),
        ret_ty: func.ret.clone(),
        sret_vreg: None,
    };

    // 1. 聚合返回值：进入函数时保存隐藏 r10 sret 指针。
    if is_aggregate(&func.ret) {
        let dst = ctx.temp();
        ctx.sret_vreg = Some(dst);
        ctx.instrs.push(LirInstr::EnterSret { dst });
    }

    // 2. 接收参数。
    let has_float_param = func.params.iter().any(|param| param.ty == Ty::F64);
    let param_local_ids: Vec<LocalId> = func.params.iter().map(|param| param.id).collect();
    let mut param_receive = Vec::with_capacity(func.params.len());
    let mut int_index = 0u32;
    let mut float_index = 0u32;
    let mut old_params = Vec::new();
    for param in &func.params {
        let id = param.id.0;
        let dst = if matches!(ctx.repr(param.id), LocalRepr::Slot(_)) {
            ctx.temp()
        } else {
            id
        };
        if has_float_param {
            let (kind, index) = if param.ty == Ty::F64 {
                let index = float_index;
                float_index += 1;
                (ArgKind::Float, index)
            } else {
                let index = int_index;
                int_index += 1;
                (ArgKind::Int, index)
            };
            ctx.instrs.push(LirInstr::ReceiveParam { dst, index, kind });
        } else {
            old_params.push(dst);
        }
        param_receive.push((param.id, dst));
    }

    // 3. 为聚合局部/被借用标量分配栈槽。
    for local in &func.locals {
        let id = local.id.0;
        match ctx.repr(local.id) {
            LocalRepr::Agg(_) => {
                if param_local_ids.contains(&local.id) {
                    // 聚合参数直接使用调用者传入的指针，不再分配本地槽。
                    continue;
                }
                let size = align8(program.ty_size(&local.ty)).max(8);
                ctx.instrs.push(LirInstr::AllocSlot { dst: id, size });
            }
            LocalRepr::Slot(_) => {
                ctx.instrs.push(LirInstr::AllocSlot { dst: id, size: 8 });
                if let Some((_, src)) = param_receive.iter().find(|(pid, _)| *pid == local.id) {
                    ctx.instrs.push(LirInstr::Store {
                        base: Operand::Reg(id),
                        offset: 0,
                        src: Operand::Reg(*src),
                    });
                }
            }
            LocalRepr::Scalar(_) => {}
        }
    }

    // 4. 析构标记槽：0 表示已移动/已忘记/已析构，1 表示仍拥有值。
    for local in &func.locals {
        if program.drop_method(&local.ty).is_none() {
            continue;
        }
        let flag = ctx.temp();
        ctx.drop_flags.insert(local.id, flag);
        ctx.instrs.push(LirInstr::AllocSlot { dst: flag, size: 8 });
        let initial = i64::from(
            param_local_ids.contains(&local.id) && matches!(ctx.repr(local.id), LocalRepr::Agg(_)),
        );
        let initial_value = ctx.temp();
        ctx.instrs.push(LirInstr::Const {
            dst: initial_value,
            value: initial,
        });
        ctx.instrs.push(LirInstr::Store {
            base: Operand::Reg(flag),
            offset: 0,
            src: Operand::Reg(initial_value),
        });
    }

    // 5. 函数体：函数参数置于最外层作用域，返回前统一析构。
    ctx.scopes.push(param_local_ids.clone());
    let body_value = ctx.lower_block(&func.body, false)?;
    let ret_is_agg = is_aggregate(&func.ret);
    if ret_is_agg {
        let sret = ctx.sret_vreg.expect("聚合返回函数应有 sret");
        let size = align8(program.ty_size(&func.ret)).max(8);
        match body_value {
            Some(value) => ctx.instrs.push(LirInstr::MemCopy {
                dst: Operand::Reg(sret),
                src: Operand::Reg(value),
                size,
            }),
            None => ctx.instrs.push(LirInstr::MemZero {
                dst: Operand::Reg(sret),
                size,
            }),
        }
    }

    // 6. 失败块放在正常流程之外，并用跳转跳过，保持末尾为最终返回。
    if !ctx.fail_instrs.is_empty() {
        let done = ctx.new_label("done");
        ctx.instrs.push(LirInstr::Jump(done.clone()));
        let fails = std::mem::take(&mut ctx.fail_instrs);
        ctx.instrs.extend(fails);
        ctx.instrs.push(LirInstr::Label(done));
    }

    // 7. 析构函数顶层作用域全部局部。
    ctx.emit_all_scope_drops();

    // 8. 最终返回。
    match &func.ret {
        Ty::Void => ctx.instrs.push(LirInstr::Return(None)),
        Ty::F64 => {
            let value = body_value.unwrap_or(ctx.emit_const(0));
            ctx.instrs.push(LirInstr::ReturnFloat(Operand::Reg(value)));
        }
        ty if is_aggregate(ty) => {
            let sret = ctx.sret_vreg.expect("聚合返回函数应有 sret");
            ctx.instrs.push(LirInstr::ReturnSret(Operand::Reg(sret)));
        }
        _ => match body_value {
            Some(value) => ctx.instrs.push(LirInstr::Return(Some(Operand::Reg(value)))),
            None => {
                let zero = ctx.emit_const(0);
                ctx.instrs.push(LirInstr::Return(Some(Operand::Reg(zero))));
            }
        },
    }

    Ok(LirFunc {
        name: func.name.clone(),
        params: if has_float_param {
            Vec::new()
        } else {
            old_params
        },
        num_vregs: ctx.next_vreg,
        instrs: ctx.instrs,
    })
}

impl FuncLowerer<'_> {
    fn temp(&mut self) -> VReg {
        let reg = self.next_vreg;
        self.next_vreg += 1;
        reg
    }

    fn new_label(&mut self, prefix: &str) -> String {
        let id = self.next_label;
        self.next_label += 1;
        format!(".L{prefix}{id}")
    }

    fn emit_const(&mut self, value: i64) -> VReg {
        let dst = self.temp();
        self.instrs.push(LirInstr::Const { dst, value });
        dst
    }

    fn intern(&mut self, bytes: &[u8]) -> u32 {
        intern_string(self.strings, bytes)
    }

    fn repr(&self, id: LocalId) -> LocalRepr {
        self.locals
            .get(id.0 as usize)
            .copied()
            .unwrap_or(LocalRepr::Scalar(id.0))
    }

    fn local_ty(&self, id: LocalId) -> Ty {
        self.local_tys
            .get(id.0 as usize)
            .cloned()
            .unwrap_or(Ty::I64)
    }

    fn alloc_slot(&mut self, size: u64) -> VReg {
        let dst = self.temp();
        self.instrs.push(LirInstr::AllocSlot {
            dst,
            size: align8(size).max(8),
        });
        dst
    }

    fn set_alive(&mut self, id: LocalId, alive: bool) {
        let Some(&flag) = self.drop_flags.get(&id) else {
            return;
        };
        let value = self.emit_const(i64::from(alive));
        self.instrs.push(LirInstr::Store {
            base: Operand::Reg(flag),
            offset: 0,
            src: Operand::Reg(value),
        });
    }

    fn emit_drops_for(&mut self, ids: &[LocalId]) {
        let mut seen = HashSet::new();
        for id in ids.iter().rev() {
            if !seen.insert(*id) {
                continue;
            }
            let Some(&flag) = self.drop_flags.get(id) else {
                continue;
            };
            let ty = self.local_ty(*id);
            let Some(method) = self.program.drop_method(&ty).map(str::to_string) else {
                continue;
            };
            let loaded = self.temp();
            self.instrs.push(LirInstr::Load {
                dst: loaded,
                base: Operand::Reg(flag),
                offset: 0,
            });
            let skip = self.new_label("dropskip");
            self.instrs.push(LirInstr::Branch {
                cond: Operand::Reg(loaded),
                if_true: false,
                label: skip.clone(),
            });
            let zero = self.emit_const(0);
            self.instrs.push(LirInstr::Store {
                base: Operand::Reg(flag),
                offset: 0,
                src: Operand::Reg(zero),
            });
            let dst = self.temp();
            self.instrs.push(LirInstr::Call {
                dst,
                func: method,
                args: vec![Operand::Reg(id.0)],
            });
            self.instrs.push(LirInstr::Label(skip));
        }
    }

    fn emit_all_scope_drops(&mut self) {
        let scopes = std::mem::take(&mut self.scopes);
        for scope in scopes.iter().rev() {
            self.emit_drops_for(scope);
        }
        // 保留作用域框架，后续不可达的块收尾仍可安全访问。
        self.scopes = scopes.into_iter().map(|_| Vec::new()).collect();
    }

    fn drop_scopes_above(&mut self, depth: usize) {
        let count = self.scopes.len();
        for index in (depth..count).rev() {
            let ids = self.scopes[index].clone();
            self.emit_drops_for(&ids);
        }
    }

    fn consume_local(&mut self, id: LocalId) {
        let ty = self.local_ty(id);
        if !self.program.ty_is_copy(&ty) {
            self.set_alive(id, false);
        }
    }

    fn panic_call_instructions(
        &mut self,
        target: &mut Vec<LirInstr>,
        message: &str,
        line: u32,
        col: u32,
    ) {
        if let Some(handler) = self.program.panic_handler.clone() {
            let ptr_id = self.intern(message.as_bytes());
            let ptr = self.temp();
            target.push(LirInstr::StrAddr {
                dst: ptr,
                id: ptr_id,
            });
            let len = message.len() as i64;
            let slot = self.temp();
            target.push(LirInstr::AllocSlot {
                dst: slot,
                size: 16,
            });
            target.push(LirInstr::Store {
                base: Operand::Reg(slot),
                offset: 0,
                src: Operand::Reg(ptr),
            });
            let len_reg = self.temp();
            target.push(LirInstr::Const {
                dst: len_reg,
                value: len,
            });
            target.push(LirInstr::Store {
                base: Operand::Reg(slot),
                offset: 8,
                src: Operand::Reg(len_reg),
            });
            let dst = self.temp();
            target.push(LirInstr::Call {
                dst,
                func: handler,
                args: vec![
                    Operand::Reg(slot),
                    Operand::Imm(i64::from(line)),
                    Operand::Imm(i64::from(col)),
                ],
            });
        } else {
            let text = format!("{message} (第 {line} 行，第 {col} 列)\n");
            let id = self.intern(text.as_bytes());
            let ptr = self.temp();
            target.push(LirInstr::StrAddr { dst: ptr, id });
            let dst = self.temp();
            target.push(LirInstr::Call {
                dst,
                func: "__li_panic".to_string(),
                args: vec![
                    Operand::Reg(ptr),
                    Operand::Imm(text.len() as i64),
                    Operand::Imm(i64::from(line)),
                    Operand::Imm(i64::from(col)),
                ],
            });
        }
        let exit_dst = self.temp();
        target.push(LirInstr::Call {
            dst: exit_dst,
            func: "__li_exit".to_string(),
            args: vec![Operand::Imm(1)],
        });
    }

    fn defer_panic(&mut self, label: String, message: String, line: u32, col: u32) {
        let mut block = vec![LirInstr::Label(label)];
        self.panic_call_instructions(&mut block, &message, line, col);
        self.fail_instrs.extend(block);
    }

    fn emit_panic_inline(&mut self, message: &str, line: u32, col: u32) {
        let mut block = Vec::new();
        self.panic_call_instructions(&mut block, message, line, col);
        self.instrs.extend(block);
    }

    fn make_string_value(&mut self, text: &str) -> VReg {
        let id = self.intern(text.as_bytes());
        let ptr = self.temp();
        self.instrs.push(LirInstr::StrAddr { dst: ptr, id });
        let slot = self.alloc_slot(16);
        self.instrs.push(LirInstr::Store {
            base: Operand::Reg(slot),
            offset: 0,
            src: Operand::Reg(ptr),
        });
        let len = self.temp();
        self.instrs.push(LirInstr::Const {
            dst: len,
            value: text.len() as i64,
        });
        self.instrs.push(LirInstr::Store {
            base: Operand::Reg(slot),
            offset: 8,
            src: Operand::Reg(len),
        });
        slot
    }

    fn lower_block(
        &mut self,
        block: &HirBlock,
        drop_at_end: bool,
    ) -> Result<Option<VReg>, LirError> {
        self.scopes.push(Vec::new());
        for stmt in &block.stmts {
            match stmt {
                HirStmt::Let { local, init, .. } => {
                    let value = self.lower_value(init)?;
                    let ty = self.local_ty(*local);
                    match self.repr(*local) {
                        LocalRepr::Scalar(id) => self.instrs.push(LirInstr::Copy {
                            dst: id,
                            src: Operand::Reg(value),
                        }),
                        LocalRepr::Slot(id) => self.instrs.push(LirInstr::Store {
                            base: Operand::Reg(id),
                            offset: 0,
                            src: Operand::Reg(value),
                        }),
                        LocalRepr::Agg(id) => {
                            let size = align8(self.program.ty_size(&ty)).max(8);
                            self.instrs.push(LirInstr::MemCopy {
                                dst: Operand::Reg(id),
                                src: Operand::Reg(value),
                                size,
                            });
                        }
                    }
                    self.set_alive(*local, true);
                    if let Some(scope) = self.scopes.last_mut() {
                        scope.push(*local);
                    }
                }
                HirStmt::Assign {
                    target,
                    op,
                    value,
                    span,
                } => {
                    self.lower_assign(target, *op, value, *span)?;
                }
                HirStmt::Expr(expr) => {
                    let _ = self.lower_value(expr)?;
                }
                HirStmt::Declare { local, .. } => {
                    if let Some(scope) = self.scopes.last_mut() {
                        scope.push(*local);
                    }
                }
            }
        }
        let mut value = match &block.tail {
            Some(expr) => Some(self.lower_value(expr)?),
            None => None,
        };
        if drop_at_end {
            if is_aggregate(&block.ty) {
                if let Some(ptr) = value {
                    let size = align8(self.program.ty_size(&block.ty)).max(8);
                    let slot = self.alloc_slot(size);
                    self.instrs.push(LirInstr::MemCopy {
                        dst: Operand::Reg(slot),
                        src: Operand::Reg(ptr),
                        size,
                    });
                    value = Some(slot);
                }
            }
            let scope = self.scopes.pop().unwrap_or_default();
            self.emit_drops_for(&scope);
        }
        Ok(value)
    }

    fn lower_assign(
        &mut self,
        target: &HirExpr,
        op: Option<HirBinaryOp>,
        value: &HirExpr,
        span: Span,
    ) -> Result<(), LirError> {
        let target_ty = target.ty.clone();
        if let HirExprKind::Local(id) = &target.kind {
            if matches!(self.repr(*id), LocalRepr::Scalar(_)) {
                let result = if let Some(binop) = op {
                    let old = Operand::Reg(id.0);
                    let rhs_expr = self.lower_value(value)?;
                    let rhs = Operand::Reg(rhs_expr);
                    self.emit_int_binary(binop, old, rhs, &target_ty, span)?
                } else {
                    self.lower_value(value)?
                };
                self.instrs.push(LirInstr::Copy {
                    dst: id.0,
                    src: Operand::Reg(result),
                });
                return Ok(());
            }
        }
        let ptr = self.lower_place(target)?;
        if let Some(binop) = op {
            let old = self.temp();
            self.instrs.push(LirInstr::Load {
                dst: old,
                base: Operand::Reg(ptr),
                offset: 0,
            });
            let rhs_expr = self.lower_value(value)?;
            let result = self.emit_int_binary(
                binop,
                Operand::Reg(old),
                Operand::Reg(rhs_expr),
                &target_ty,
                span,
            )?;
            self.instrs.push(LirInstr::Store {
                base: Operand::Reg(ptr),
                offset: 0,
                src: Operand::Reg(result),
            });
        } else if is_aggregate(&target_ty) {
            let src = self.lower_value(value)?;
            let size = align8(self.program.ty_size(&target_ty)).max(8);
            self.instrs.push(LirInstr::MemCopy {
                dst: Operand::Reg(ptr),
                src: Operand::Reg(src),
                size,
            });
        } else {
            let src = self.lower_value(value)?;
            self.instrs.push(LirInstr::Store {
                base: Operand::Reg(ptr),
                offset: 0,
                src: Operand::Reg(src),
            });
        }
        Ok(())
    }

    /// 求值一个可能产生移动的按值表达式。
    fn lower_value(&mut self, expr: &HirExpr) -> Result<VReg, LirError> {
        match &expr.kind {
            HirExprKind::Local(id) => {
                let ty = self.local_ty(*id);
                match self.repr(*id) {
                    LocalRepr::Scalar(reg) => Ok(reg),
                    LocalRepr::Slot(reg) => {
                        let dst = self.temp();
                        self.instrs.push(LirInstr::Load {
                            dst,
                            base: Operand::Reg(reg),
                            offset: 0,
                        });
                        Ok(dst)
                    }
                    LocalRepr::Agg(reg) => {
                        self.consume_local(*id);
                        let _ = ty;
                        Ok(reg)
                    }
                }
            }
            _ => self.lower_expr(expr),
        }
    }

    /// 求值左值内存地址（不移动）。
    fn lower_place(&mut self, expr: &HirExpr) -> Result<VReg, LirError> {
        match &expr.kind {
            HirExprKind::Local(id) => match self.repr(*id) {
                LocalRepr::Scalar(reg) | LocalRepr::Slot(reg) | LocalRepr::Agg(reg) => Ok(reg),
            },
            HirExprKind::Global(name) => {
                let dst = self.temp();
                self.instrs.push(LirInstr::SymAddr {
                    dst,
                    symbol: name.clone(),
                });
                Ok(dst)
            }
            HirExprKind::Deref { expr: inner } => {
                // 引用值本身就是目标地址。
                self.lower_value(inner)
            }
            HirExprKind::Field { base, index, .. } => {
                let base_ptr = self.place_base_ptr(base)?;
                let mut ty = base.ty.clone();
                while let Ty::Ref(inner, _) = ty {
                    ty = *inner;
                }
                let offset = match ty {
                    Ty::Struct(name) => struct_field_offset(self.program, &name, *index),
                    _ => 0,
                };
                let dst = self.temp();
                self.instrs.push(LirInstr::PtrAdd {
                    dst,
                    base: Operand::Reg(base_ptr),
                    offset: offset as i64,
                });
                Ok(dst)
            }
            HirExprKind::TupleField { base, index } => {
                let base_ptr = self.place_base_ptr(base)?;
                let mut ty = base.ty.clone();
                while let Ty::Ref(inner, _) = ty {
                    ty = *inner;
                }
                let offset = match &ty {
                    Ty::Tuple(elems) => tuple_field_offset(self.program, elems, *index),
                    _ => 0,
                };
                let dst = self.temp();
                self.instrs.push(LirInstr::PtrAdd {
                    dst,
                    base: Operand::Reg(base_ptr),
                    offset: offset as i64,
                });
                Ok(dst)
            }
            _ => Err(LirError::new(
                "不能对非左值表达式取地址",
                "cannot take the address of a non-place expression",
                expr.span,
            )),
        }
    }

    fn place_base_ptr(&mut self, base: &HirExpr) -> Result<VReg, LirError> {
        match &base.ty {
            Ty::Ref(_, _) => self.lower_value(base),
            _ => match &base.kind {
                HirExprKind::Local(_)
                | HirExprKind::Global(_)
                | HirExprKind::Field { .. }
                | HirExprKind::TupleField { .. }
                | HirExprKind::Deref { .. } => self.lower_place(base),
                _ => self.lower_value(base),
            },
        }
    }

    fn lower_expr(&mut self, expr: &HirExpr) -> Result<VReg, LirError> {
        match &expr.kind {
            HirExprKind::IntLit(value) => Ok(self.emit_const(*value)),
            HirExprKind::BoolLit(value) => Ok(self.emit_const(i64::from(*value))),
            HirExprKind::CharLit(value) => Ok(self.emit_const(*value as i64)),
            HirExprKind::Null => Ok(self.emit_const(0)),
            HirExprKind::FloatLit(value) => {
                let dst = self.temp();
                self.instrs.push(LirInstr::FConst {
                    dst,
                    bits: value.to_bits(),
                });
                Ok(dst)
            }
            HirExprKind::StringLit(text) => Ok(self.make_string_value(text)),
            HirExprKind::Global(_) => {
                let ptr = self.lower_place(expr)?;
                if is_aggregate(&expr.ty) {
                    Ok(ptr)
                } else {
                    let dst = self.temp();
                    self.instrs.push(LirInstr::Load {
                        dst,
                        base: Operand::Reg(ptr),
                        offset: 0,
                    });
                    Ok(dst)
                }
            }
            HirExprKind::Local(_)
            | HirExprKind::Deref { .. }
            | HirExprKind::Field { .. }
            | HirExprKind::TupleField { .. } => {
                if matches!(expr.kind, HirExprKind::Local(_)) {
                    return self.lower_value(expr);
                }
                let ptr = self.lower_place(expr)?;
                if is_aggregate(&expr.ty) {
                    Ok(ptr)
                } else {
                    let dst = self.temp();
                    self.instrs.push(LirInstr::Load {
                        dst,
                        base: Operand::Reg(ptr),
                        offset: 0,
                    });
                    Ok(dst)
                }
            }
            HirExprKind::Unary { op, expr: inner } => self.lower_unary(*op, inner, expr.span),
            HirExprKind::Binary { op, lhs, rhs } => self.lower_binary(*op, lhs, rhs, expr.span),
            HirExprKind::Call { func, args } => self.lower_call(func, args, &expr.ty, expr.span),
            HirExprKind::Block(block) => Ok(self
                .lower_block(block, true)?
                .unwrap_or_else(|| self.emit_const(0))),
            HirExprKind::If {
                cond,
                then_block,
                else_branch,
            } => self.lower_if(cond, then_block, else_branch, &expr.ty),
            HirExprKind::While { cond, body } => {
                let start_label = self.new_label("while");
                let end_label = self.new_label("wend");
                self.instrs.push(LirInstr::Label(start_label.clone()));
                let cond_value = self.lower_value(cond)?;
                self.instrs.push(LirInstr::Branch {
                    cond: Operand::Reg(cond_value),
                    if_true: false,
                    label: end_label.clone(),
                });
                let depth = self.scopes.len();
                self.loops.push(LoopTargets {
                    break_label: end_label.clone(),
                    continue_label: start_label.clone(),
                    scope_depth: depth,
                });
                let _ = self.lower_block(body, true)?;
                self.loops.pop();
                self.instrs.push(LirInstr::Jump(start_label));
                self.instrs.push(LirInstr::Label(end_label));
                Ok(self.emit_const(0))
            }
            HirExprKind::ForRange {
                var,
                start,
                end,
                body,
            } => {
                let start_value = self.lower_value(start)?;
                let end_value = self.lower_value(end)?;
                let var_reg = var.0;
                self.instrs.push(LirInstr::Copy {
                    dst: var_reg,
                    src: Operand::Reg(start_value),
                });
                self.set_alive(*var, true);
                let cond_label = self.new_label("forcond");
                let cont_label = self.new_label("forcont");
                let end_label = self.new_label("forend");
                self.instrs.push(LirInstr::Label(cond_label.clone()));
                let cmp = self.temp();
                self.instrs.push(LirInstr::Bin {
                    dst: cmp,
                    op: LirBinOp::Lt,
                    lhs: Operand::Reg(var_reg),
                    rhs: Operand::Reg(end_value),
                });
                self.instrs.push(LirInstr::Branch {
                    cond: Operand::Reg(cmp),
                    if_true: false,
                    label: end_label.clone(),
                });
                let depth = self.scopes.len();
                self.loops.push(LoopTargets {
                    break_label: end_label.clone(),
                    continue_label: cont_label.clone(),
                    scope_depth: depth,
                });
                let _ = self.lower_block(body, true)?;
                self.loops.pop();
                self.instrs.push(LirInstr::Label(cont_label));
                let increment = self.temp();
                self.instrs.push(LirInstr::Bin {
                    dst: increment,
                    op: LirBinOp::Add,
                    lhs: Operand::Reg(var_reg),
                    rhs: Operand::Imm(1),
                });
                self.instrs.push(LirInstr::Copy {
                    dst: var_reg,
                    src: Operand::Reg(increment),
                });
                self.instrs.push(LirInstr::Jump(cond_label));
                self.instrs.push(LirInstr::Label(end_label));
                Ok(self.emit_const(0))
            }
            HirExprKind::Return { value } => {
                self.lower_return(value.as_deref(), expr.span)?;
                Ok(self.emit_const(0))
            }
            HirExprKind::Break => {
                let Some(target) = self.loops.last() else {
                    return Err(LirError::new(
                        "LIR 降级遇到不在循环内的 跳出",
                        "LIR lowering encountered break outside a loop",
                        expr.span,
                    ));
                };
                let label = target.break_label.clone();
                let depth = target.scope_depth;
                self.drop_scopes_above(depth);
                self.instrs.push(LirInstr::Jump(label));
                Ok(self.emit_const(0))
            }
            HirExprKind::Continue => {
                let Some(target) = self.loops.last() else {
                    return Err(LirError::new(
                        "LIR 降级遇到不在循环内的 继续",
                        "LIR lowering encountered continue outside a loop",
                        expr.span,
                    ));
                };
                let label = target.continue_label.clone();
                let depth = target.scope_depth;
                self.drop_scopes_above(depth);
                self.instrs.push(LirInstr::Jump(label));
                Ok(self.emit_const(0))
            }
            HirExprKind::Print { fmt, args } => {
                self.lower_print(fmt, args)?;
                Ok(self.emit_const(0))
            }
            HirExprKind::Assert { cond, message } => {
                let cond_value = self.lower_value(cond)?;
                let ok_label = self.new_label("assertok");
                self.instrs.push(LirInstr::Branch {
                    cond: Operand::Reg(cond_value),
                    if_true: true,
                    label: ok_label.clone(),
                });
                let bytes = message
                    .as_deref()
                    .unwrap_or("断言失败 (assertion failed)\n")
                    .as_bytes()
                    .to_vec();
                let len = bytes.len() as i64;
                let msg_id = self.intern(&bytes);
                let ptr = self.temp();
                self.instrs.push(LirInstr::StrAddr {
                    dst: ptr,
                    id: msg_id,
                });
                let dst = self.temp();
                self.instrs.push(LirInstr::Call {
                    dst,
                    func: "__li_assert_fail".to_string(),
                    args: vec![Operand::Reg(ptr), Operand::Imm(len)],
                });
                self.instrs.push(LirInstr::Label(ok_label));
                Ok(self.emit_const(0))
            }
            HirExprKind::Format { fmt, args } => {
                if let Some(text) = format_static_text(fmt) {
                    for arg in args {
                        let _ = self.lower_value(arg)?;
                    }
                    Ok(self.make_string_value(&text))
                } else {
                    self.lower_format_dynamic(fmt, args, expr.span)
                }
            }
            HirExprKind::Panic { message, line, col } => {
                self.emit_panic_inline(message, *line, *col);
                Ok(self.emit_const(0))
            }
            HirExprKind::BorrowExpr { target, .. } => {
                // 对引用再次取引用即重借用：直接得到其内部地址，而不是引用变量自身槽位的地址。
                if matches!(target.ty, Ty::Ref(..)) {
                    return self.lower_value(target);
                }
                match &target.kind {
                    HirExprKind::Local(_)
                    | HirExprKind::Global(_)
                    | HirExprKind::Field { .. }
                    | HirExprKind::TupleField { .. }
                    | HirExprKind::Deref { .. } => self.lower_place(target),
                    _ => {
                        // 允许借用临时值（如 `guard.获取()` 的接收者）：聚合值已有栈槽，
                        // 标量值则物化到新栈槽后再取地址。
                        let value = self.lower_value(target)?;
                        if is_aggregate(&target.ty) {
                            Ok(value)
                        } else {
                            let slot = self.alloc_slot(8);
                            self.instrs.push(LirInstr::Store {
                                base: Operand::Reg(slot),
                                offset: 0,
                                src: Operand::Reg(value),
                            });
                            Ok(slot)
                        }
                    }
                }
            }
            HirExprKind::Borrow { local, .. } => self.lower_place(&HirExpr {
                kind: HirExprKind::Local(*local),
                ty: self.local_ty(*local),
                span: expr.span,
            }),
            HirExprKind::Move { local } => self.lower_value(&HirExpr {
                kind: HirExprKind::Local(*local),
                ty: self.local_ty(*local),
                span: expr.span,
            }),
            HirExprKind::Tuple { elems } => {
                let size = align8(self.program.ty_size(&expr.ty)).max(8);
                let slot = self.alloc_slot(size);
                let mut offset = 0u64;
                for (index, elem) in elems.iter().enumerate() {
                    let value = self.lower_value(elem)?;
                    let elem_ty = match &expr.ty {
                        Ty::Tuple(tys) => tys.get(index).cloned().unwrap_or(Ty::I64),
                        _ => elem.ty.clone(),
                    };
                    if is_aggregate(&elem_ty) {
                        let elem_size = align8(self.program.ty_size(&elem_ty)).max(8);
                        let dst = self.temp();
                        self.instrs.push(LirInstr::PtrAdd {
                            dst,
                            base: Operand::Reg(slot),
                            offset: offset as i64,
                        });
                        self.instrs.push(LirInstr::MemCopy {
                            dst: Operand::Reg(dst),
                            src: Operand::Reg(value),
                            size: elem_size,
                        });
                    } else {
                        self.instrs.push(LirInstr::Store {
                            base: Operand::Reg(slot),
                            offset: offset as u32,
                            src: Operand::Reg(value),
                        });
                    }
                    offset += align8(self.program.ty_size(&elem_ty)).max(8);
                }
                Ok(slot)
            }
            HirExprKind::StructLit { name, fields } => {
                let size = align8(self.program.ty_size(&expr.ty)).max(8);
                let slot = self.alloc_slot(size);
                for (index, value_expr) in fields {
                    let value = self.lower_value(value_expr)?;
                    let offset = struct_field_offset(self.program, name, *index) as u32;
                    if is_aggregate(&value_expr.ty) {
                        let elem_size = align8(self.program.ty_size(&value_expr.ty)).max(8);
                        let dst = self.temp();
                        self.instrs.push(LirInstr::PtrAdd {
                            dst,
                            base: Operand::Reg(slot),
                            offset: i64::from(offset),
                        });
                        self.instrs.push(LirInstr::MemCopy {
                            dst: Operand::Reg(dst),
                            src: Operand::Reg(value),
                            size: elem_size,
                        });
                    } else {
                        self.instrs.push(LirInstr::Store {
                            base: Operand::Reg(slot),
                            offset,
                            src: Operand::Reg(value),
                        });
                    }
                }
                Ok(slot)
            }
            HirExprKind::EnumLit {
                enum_name,
                variant_index,
                fields,
                ..
            } => {
                let size = align8(self.program.ty_size(&expr.ty)).max(8);
                let slot = self.alloc_slot(size);
                let tag = self.emit_const(i64::from(*variant_index));
                self.instrs.push(LirInstr::Store {
                    base: Operand::Reg(slot),
                    offset: 0,
                    src: Operand::Reg(tag),
                });
                for (index, value_expr) in fields {
                    let value = self.lower_value(value_expr)?;
                    let offset =
                        enum_field_offset(self.program, enum_name, *variant_index, *index) as u32;
                    if is_aggregate(&value_expr.ty) {
                        let elem_size = align8(self.program.ty_size(&value_expr.ty)).max(8);
                        let dst = self.temp();
                        self.instrs.push(LirInstr::PtrAdd {
                            dst,
                            base: Operand::Reg(slot),
                            offset: i64::from(offset),
                        });
                        self.instrs.push(LirInstr::MemCopy {
                            dst: Operand::Reg(dst),
                            src: Operand::Reg(value),
                            size: elem_size,
                        });
                    } else {
                        self.instrs.push(LirInstr::Store {
                            base: Operand::Reg(slot),
                            offset,
                            src: Operand::Reg(value),
                        });
                    }
                }
                Ok(slot)
            }
            HirExprKind::Match { scrutinee, arms } => self.lower_match(expr, scrutinee, arms),
            HirExprKind::Clone { expr: inner, func } => {
                let size = align8(self.program.ty_size(&expr.ty)).max(8);
                if let Some(func) = func {
                    let ptr = self.lower_place(inner)?;
                    let slot = self.alloc_slot(size);
                    let dst = self.temp();
                    self.instrs.push(LirInstr::CallTyped {
                        dst,
                        func: func.clone(),
                        args: vec![Operand::Reg(ptr)],
                        arg_kinds: vec![ArgKind::Int],
                        ret_kind: RetKind::Void,
                        sret: Some(Operand::Reg(slot)),
                    });
                    return Ok(slot);
                }
                let src = match &inner.kind {
                    HirExprKind::Local(_)
                    | HirExprKind::Global(_)
                    | HirExprKind::Field { .. }
                    | HirExprKind::TupleField { .. }
                    | HirExprKind::Deref { .. } => self.lower_place(inner)?,
                    _ => self.lower_expr(inner)?,
                };
                let slot = self.alloc_slot(size);
                self.instrs.push(LirInstr::MemCopy {
                    dst: Operand::Reg(slot),
                    src: Operand::Reg(src),
                    size,
                });
                Ok(slot)
            }
            HirExprKind::Forget(inner) => {
                let _ = self.lower_value(inner)?;
                Ok(self.emit_const(0))
            }
        }
    }

    fn lower_return(&mut self, value: Option<&HirExpr>, _span: Span) -> Result<(), LirError> {
        let ret_ty = self.ret_ty.clone();
        if is_aggregate(&ret_ty) {
            let sret = self.sret_vreg.expect("聚合返回函数应有 sret");
            let size = align8(self.program.ty_size(&ret_ty)).max(8);
            match value {
                Some(value) => {
                    let ptr = self.lower_value(value)?;
                    self.instrs.push(LirInstr::MemCopy {
                        dst: Operand::Reg(sret),
                        src: Operand::Reg(ptr),
                        size,
                    });
                }
                None => self.instrs.push(LirInstr::MemZero {
                    dst: Operand::Reg(sret),
                    size,
                }),
            }
            self.emit_all_scope_drops();
            self.instrs.push(LirInstr::ReturnSret(Operand::Reg(sret)));
        } else if ret_ty == Ty::F64 {
            let value = match value {
                Some(value) => self.lower_value(value)?,
                None => self.emit_const(0),
            };
            self.emit_all_scope_drops();
            self.instrs.push(LirInstr::ReturnFloat(Operand::Reg(value)));
        } else if ret_ty == Ty::Void {
            if let Some(value) = value {
                let _ = self.lower_value(value)?;
            }
            self.emit_all_scope_drops();
            self.instrs.push(LirInstr::Return(None));
        } else {
            let value = match value {
                Some(value) => Some(self.lower_value(value)?),
                None => None,
            };
            self.emit_all_scope_drops();
            self.instrs.push(LirInstr::Return(value.map(Operand::Reg)));
        }
        Ok(())
    }

    fn lower_if(
        &mut self,
        cond: &HirExpr,
        then_block: &HirBlock,
        else_branch: &Option<Box<HirExpr>>,
        ty: &Ty,
    ) -> Result<VReg, LirError> {
        let cond_value = self.lower_value(cond)?;
        let agg = is_aggregate(ty);
        let result = if agg {
            let size = align8(self.program.ty_size(ty)).max(8);
            self.alloc_slot(size)
        } else {
            self.temp()
        };
        if let Some(else_branch) = else_branch {
            let else_label = self.new_label("else");
            let end_label = self.new_label("ifend");
            self.instrs.push(LirInstr::Branch {
                cond: Operand::Reg(cond_value),
                if_true: false,
                label: else_label.clone(),
            });
            let then_value = self
                .lower_block(then_block, true)?
                .unwrap_or_else(|| self.emit_const(0));
            self.store_if_result(result, then_value, ty, agg)?;
            self.instrs.push(LirInstr::Jump(end_label.clone()));
            self.instrs.push(LirInstr::Label(else_label));
            let else_value = self.lower_value(else_branch)?;
            self.store_if_result(result, else_value, ty, agg)?;
            self.instrs.push(LirInstr::Label(end_label));
        } else {
            let end_label = self.new_label("ifend");
            self.instrs.push(LirInstr::Branch {
                cond: Operand::Reg(cond_value),
                if_true: false,
                label: end_label.clone(),
            });
            let _ = self.lower_block(then_block, true)?;
            if agg {
                let size = align8(self.program.ty_size(ty)).max(8);
                self.instrs.push(LirInstr::MemZero {
                    dst: Operand::Reg(result),
                    size,
                });
            } else {
                self.instrs.push(LirInstr::Const {
                    dst: result,
                    value: 0,
                });
            }
            self.instrs.push(LirInstr::Label(end_label));
        }
        Ok(result)
    }

    fn store_if_result(
        &mut self,
        result: VReg,
        value: VReg,
        ty: &Ty,
        agg: bool,
    ) -> Result<(), LirError> {
        if agg {
            let size = align8(self.program.ty_size(ty)).max(8);
            self.instrs.push(LirInstr::MemCopy {
                dst: Operand::Reg(result),
                src: Operand::Reg(value),
                size,
            });
        } else {
            self.instrs.push(LirInstr::Copy {
                dst: result,
                src: Operand::Reg(value),
            });
        }
        Ok(())
    }

    fn lower_unary(
        &mut self,
        op: HirUnaryOp,
        inner: &HirExpr,
        span: Span,
    ) -> Result<VReg, LirError> {
        match op {
            HirUnaryOp::Ref => {
                let borrow = HirExpr {
                    kind: HirExprKind::BorrowExpr {
                        target: Box::new(inner.clone()),
                        mutable: false,
                    },
                    ty: Ty::Ref(Box::new(inner.ty.clone()), false),
                    span,
                };
                self.lower_place(&HirExpr {
                    kind: borrow.kind,
                    ty: borrow.ty,
                    span,
                })
            }
            HirUnaryOp::Deref => {
                let ptr = self.lower_value(inner)?;
                let target_ty = match &inner.ty {
                    Ty::Ref(inner, _) => (**inner).clone(),
                    _ => Ty::I64,
                };
                if is_aggregate(&target_ty) {
                    Ok(ptr)
                } else {
                    let dst = self.temp();
                    self.instrs.push(LirInstr::Load {
                        dst,
                        base: Operand::Reg(ptr),
                        offset: 0,
                    });
                    Ok(dst)
                }
            }
            HirUnaryOp::Neg => {
                if inner.ty == Ty::F64 {
                    let src = self.lower_value(inner)?;
                    let dst = self.temp();
                    self.instrs.push(LirInstr::FNeg {
                        dst,
                        src: Operand::Reg(src),
                    });
                    Ok(dst)
                } else if let HirExprKind::IntLit(value) = &inner.kind {
                    if *value != i64::MIN {
                        let src = self.emit_const(*value);
                        let dst = self.temp();
                        self.instrs.push(LirInstr::Un {
                            dst,
                            op: LirUnOp::Neg,
                            src: Operand::Reg(src),
                        });
                        return Ok(dst);
                    }
                    let src = self.lower_value(inner)?;
                    let dst = self.temp();
                    let fail = self.new_label("panic");
                    self.instrs.push(LirInstr::CheckedNeg {
                        dst,
                        src: Operand::Reg(src),
                        fail: fail.clone(),
                    });
                    self.defer_panic(
                        fail,
                        "整数取负溢出 (integer negation overflow)".to_string(),
                        span.start_line,
                        span.start_col,
                    );
                    Ok(dst)
                } else {
                    let src = self.lower_value(inner)?;
                    let dst = self.temp();
                    let fail = self.new_label("panic");
                    self.instrs.push(LirInstr::CheckedNeg {
                        dst,
                        src: Operand::Reg(src),
                        fail: fail.clone(),
                    });
                    self.defer_panic(
                        fail,
                        "整数取负溢出 (integer negation overflow)".to_string(),
                        span.start_line,
                        span.start_col,
                    );
                    Ok(dst)
                }
            }
            HirUnaryOp::Not => {
                let src = self.lower_value(inner)?;
                let dst = self.temp();
                self.instrs.push(LirInstr::Un {
                    dst,
                    op: LirUnOp::Not,
                    src: Operand::Reg(src),
                });
                Ok(dst)
            }
        }
    }

    fn emit_int_binary(
        &mut self,
        op: HirBinaryOp,
        lhs: Operand,
        rhs: Operand,
        ty: &Ty,
        span: Span,
    ) -> Result<VReg, LirError> {
        let dst = self.temp();
        if ty == &Ty::F64 {
            let fop = match op {
                HirBinaryOp::Add => FBinOp::Add,
                HirBinaryOp::Sub => FBinOp::Sub,
                HirBinaryOp::Mul => FBinOp::Mul,
                HirBinaryOp::Div => FBinOp::Div,
                HirBinaryOp::Eq => FBinOp::Eq,
                HirBinaryOp::Ne => FBinOp::Ne,
                HirBinaryOp::Lt => FBinOp::Lt,
                HirBinaryOp::Gt => FBinOp::Gt,
                HirBinaryOp::Le => FBinOp::Le,
                HirBinaryOp::Ge => FBinOp::Ge,
                _ => FBinOp::Add,
            };
            self.instrs.push(LirInstr::FBin {
                dst,
                op: fop,
                lhs,
                rhs,
            });
            return Ok(dst);
        }
        let simple = match op {
            HirBinaryOp::Eq => Some(LirBinOp::Eq),
            HirBinaryOp::Ne => Some(LirBinOp::Ne),
            HirBinaryOp::Lt => Some(LirBinOp::Lt),
            HirBinaryOp::Gt => Some(LirBinOp::Gt),
            HirBinaryOp::Le => Some(LirBinOp::Le),
            HirBinaryOp::Ge => Some(LirBinOp::Ge),
            HirBinaryOp::BitOr => Some(LirBinOp::Or),
            HirBinaryOp::BitXor => Some(LirBinOp::Xor),
            HirBinaryOp::BitAnd => Some(LirBinOp::And),
            _ => None,
        };
        if let Some(lir_op) = simple {
            self.instrs.push(LirInstr::Bin {
                dst,
                op: lir_op,
                lhs,
                rhs,
            });
            return Ok(dst);
        }
        match op {
            HirBinaryOp::AddPercent => {
                self.instrs.push(LirInstr::WrapBin {
                    dst,
                    op: LirBinOp::Add,
                    lhs,
                    rhs,
                });
                return Ok(dst);
            }
            HirBinaryOp::SubPercent => {
                self.instrs.push(LirInstr::WrapBin {
                    dst,
                    op: LirBinOp::Sub,
                    lhs,
                    rhs,
                });
                return Ok(dst);
            }
            HirBinaryOp::MulPercent => {
                self.instrs.push(LirInstr::WrapBin {
                    dst,
                    op: LirBinOp::Mul,
                    lhs,
                    rhs,
                });
                return Ok(dst);
            }
            HirBinaryOp::ShlPercent => {
                self.instrs.push(LirInstr::WrapBin {
                    dst,
                    op: LirBinOp::Shl,
                    lhs,
                    rhs,
                });
                return Ok(dst);
            }
            HirBinaryOp::AddPipe => {
                self.instrs.push(LirInstr::SatBin {
                    dst,
                    op: SatOp::Add,
                    lhs,
                    rhs,
                });
                return Ok(dst);
            }
            HirBinaryOp::SubPipe => {
                self.instrs.push(LirInstr::SatBin {
                    dst,
                    op: SatOp::Sub,
                    lhs,
                    rhs,
                });
                return Ok(dst);
            }
            HirBinaryOp::MulPipe => {
                self.instrs.push(LirInstr::SatBin {
                    dst,
                    op: SatOp::Mul,
                    lhs,
                    rhs,
                });
                return Ok(dst);
            }
            _ => {}
        }

        // 两个操作数都是字面量且运算安全时保持 M1 的无检查 Bin 形状。
        let literal_fold = match (lhs, rhs) {
            (Operand::Imm(left), Operand::Imm(right)) => match op {
                HirBinaryOp::Add => left.checked_add(right).map(|v| (LirBinOp::Add, v)),
                HirBinaryOp::Sub => left.checked_sub(right).map(|v| (LirBinOp::Sub, v)),
                HirBinaryOp::Mul => left.checked_mul(right).map(|v| (LirBinOp::Mul, v)),
                HirBinaryOp::Div => left.checked_div(right).map(|v| (LirBinOp::Div, v)),
                HirBinaryOp::Rem => left.checked_rem(right).map(|v| (LirBinOp::Rem, v)),
                HirBinaryOp::Shl if (0..64).contains(&right) => {
                    left.checked_shl(right as u32).map(|v| (LirBinOp::Shl, v))
                }
                HirBinaryOp::Shr if (0..64).contains(&right) => {
                    left.checked_shr(right as u32).map(|v| (LirBinOp::Shr, v))
                }
                _ => None,
            },
            _ => None,
        };
        if let Some((lir_op, _)) = literal_fold {
            self.instrs.push(LirInstr::Bin {
                dst,
                op: lir_op,
                lhs,
                rhs,
            });
            return Ok(dst);
        }

        let lir_op = match op {
            HirBinaryOp::Add => LirBinOp::Add,
            HirBinaryOp::Sub => LirBinOp::Sub,
            HirBinaryOp::Mul => LirBinOp::Mul,
            HirBinaryOp::Div => LirBinOp::Div,
            HirBinaryOp::Rem => LirBinOp::Rem,
            HirBinaryOp::Shl => LirBinOp::Shl,
            HirBinaryOp::Shr => LirBinOp::Shr,
            _ => LirBinOp::Add,
        };
        let fail = self.new_label("panic");
        self.instrs.push(LirInstr::CheckedBin {
            dst,
            op: lir_op,
            lhs,
            rhs,
            fail: fail.clone(),
        });
        let msg = match lir_op {
            LirBinOp::Add | LirBinOp::Sub | LirBinOp::Mul => {
                format!("整数算术溢出 (integer arithmetic overflow: {})", op.symbol())
            }
            LirBinOp::Div | LirBinOp::Rem => {
                "整数除法错误：除零或溢出 (integer division error: division by zero or overflow)"
                    .to_string()
            }
            LirBinOp::Shl | LirBinOp::Shr => {
                "移位越界：移位量必须在 0..64 之间 (shift out of range: shift amount must be in 0..64)"
                    .to_string()
            }
            _ => "整数运算失败 (integer operation failed)".to_string(),
        };
        self.defer_panic(fail, msg, span.start_line, span.start_col);
        Ok(dst)
    }

    fn lower_binary(
        &mut self,
        op: HirBinaryOp,
        lhs: &HirExpr,
        rhs: &HirExpr,
        span: Span,
    ) -> Result<VReg, LirError> {
        match op {
            HirBinaryOp::And => {
                let lhs_value = self.lower_value(lhs)?;
                let result = self.temp();
                self.instrs.push(LirInstr::Const {
                    dst: result,
                    value: 0,
                });
                let end_label = self.new_label("andend");
                self.instrs.push(LirInstr::Branch {
                    cond: Operand::Reg(lhs_value),
                    if_true: false,
                    label: end_label.clone(),
                });
                let rhs_value = self.lower_value(rhs)?;
                self.instrs.push(LirInstr::Copy {
                    dst: result,
                    src: Operand::Reg(rhs_value),
                });
                self.instrs.push(LirInstr::Label(end_label));
                return Ok(result);
            }
            HirBinaryOp::Or => {
                let lhs_value = self.lower_value(lhs)?;
                let result = self.temp();
                self.instrs.push(LirInstr::Const {
                    dst: result,
                    value: 1,
                });
                let end_label = self.new_label("orend");
                self.instrs.push(LirInstr::Branch {
                    cond: Operand::Reg(lhs_value),
                    if_true: true,
                    label: end_label.clone(),
                });
                let rhs_value = self.lower_value(rhs)?;
                self.instrs.push(LirInstr::Copy {
                    dst: result,
                    src: Operand::Reg(rhs_value),
                });
                self.instrs.push(LirInstr::Label(end_label));
                return Ok(result);
            }
            _ => {}
        }

        let left = self.lower_value(lhs)?;
        let right = self.lower_value(rhs)?;
        let lhs_op = Operand::Reg(left);
        let rhs_op = Operand::Reg(right);
        self.emit_int_binary(op, lhs_op, rhs_op, &lhs.ty, span)
    }

    fn lower_call(
        &mut self,
        func: &str,
        args: &[HirExpr],
        ret_ty: &Ty,
        span: Span,
    ) -> Result<VReg, LirError> {
        let mut lowered = Vec::with_capacity(args.len());
        for arg in args {
            lowered.push(Operand::Reg(self.lower_value(arg)?));
        }
        if is_aggregate(ret_ty) {
            let size = align8(self.program.ty_size(ret_ty)).max(8);
            let slot = self.alloc_slot(size);
            let arg_kinds: Vec<ArgKind> = args
                .iter()
                .map(|arg| {
                    if arg.ty == Ty::F64 {
                        ArgKind::Float
                    } else {
                        ArgKind::Int
                    }
                })
                .collect();
            let dst = self.temp();
            self.instrs.push(LirInstr::CallTyped {
                dst,
                func: func.to_string(),
                args: lowered,
                arg_kinds,
                ret_kind: RetKind::Void,
                sret: Some(Operand::Reg(slot)),
            });
            return Ok(slot);
        }
        let has_float_arg = args.iter().any(|arg| arg.ty == Ty::F64);
        if has_float_arg || ret_ty == &Ty::F64 {
            let arg_kinds: Vec<ArgKind> = args
                .iter()
                .map(|arg| {
                    if arg.ty == Ty::F64 {
                        ArgKind::Float
                    } else {
                        ArgKind::Int
                    }
                })
                .collect();
            let ret_kind = if ret_ty == &Ty::F64 {
                RetKind::Float
            } else if ret_ty == &Ty::Void || ret_ty == &Ty::Never {
                RetKind::Void
            } else {
                RetKind::Int
            };
            let dst = self.temp();
            self.instrs.push(LirInstr::CallTyped {
                dst,
                func: func.to_string(),
                args: lowered,
                arg_kinds,
                ret_kind,
                sret: None,
            });
            return Ok(dst);
        }
        let dst = self.temp();
        self.instrs.push(LirInstr::Call {
            dst,
            func: func.to_string(),
            args: lowered,
        });
        let _ = span;
        Ok(dst)
    }

    fn lower_match(
        &mut self,
        expr: &HirExpr,
        scrutinee: &HirExpr,
        arms: &[li_hir::HirMatchArm],
    ) -> Result<VReg, LirError> {
        let scrut = self.lower_value(scrutinee)?;
        let agg = is_aggregate(&expr.ty);
        let result = if agg {
            let size = align8(self.program.ty_size(&expr.ty)).max(8);
            self.alloc_slot(size)
        } else {
            self.temp()
        };
        let end_label = self.new_label("matchend");
        for arm in arms {
            let fail_label = self.new_label("armfail");
            let mut binds = Vec::new();
            self.emit_pattern(&arm.pattern, &scrutinee.ty, scrut, &fail_label, &mut binds)?;
            let body = self.lower_value(&arm.body)?;
            if agg {
                let size = align8(self.program.ty_size(&expr.ty)).max(8);
                self.instrs.push(LirInstr::MemCopy {
                    dst: Operand::Reg(result),
                    src: Operand::Reg(body),
                    size,
                });
            } else {
                self.instrs.push(LirInstr::Copy {
                    dst: result,
                    src: Operand::Reg(body),
                });
            }
            self.emit_drops_for(&binds);
            self.instrs.push(LirInstr::Jump(end_label.clone()));
            self.instrs.push(LirInstr::Label(fail_label));
        }
        // 类型检查保证穷尽；未覆盖时恐慌作为运行时兜底。
        self.emit_panic_inline(
            "匹配表达式未覆盖所有情况 (non-exhaustive match)",
            expr.span.start_line,
            expr.span.start_col,
        );
        self.instrs.push(LirInstr::Label(end_label));
        Ok(result)
    }

    fn emit_pattern(
        &mut self,
        pattern: &HirPattern,
        ty: &Ty,
        value: VReg,
        fail: &str,
        binds: &mut Vec<LocalId>,
    ) -> Result<(), LirError> {
        match pattern {
            HirPattern::Wild | HirPattern::Null => Ok(()),
            HirPattern::Bind(id) => {
                binds.push(*id);
                let local_ty = self.local_ty(*id);
                match self.repr(*id) {
                    LocalRepr::Scalar(reg) => self.instrs.push(LirInstr::Copy {
                        dst: reg,
                        src: Operand::Reg(value),
                    }),
                    LocalRepr::Slot(reg) => self.instrs.push(LirInstr::Store {
                        base: Operand::Reg(reg),
                        offset: 0,
                        src: Operand::Reg(value),
                    }),
                    LocalRepr::Agg(reg) => {
                        let size = align8(self.program.ty_size(&local_ty)).max(8);
                        self.instrs.push(LirInstr::MemCopy {
                            dst: Operand::Reg(reg),
                            src: Operand::Reg(value),
                            size,
                        });
                    }
                }
                self.set_alive(*id, true);
                Ok(())
            }
            HirPattern::Int(lit) => self.compare_literal(
                value,
                &lit.to_string(),
                i64::from(0),
                |ctx, dst| {
                    ctx.instrs.push(LirInstr::Const { dst, value: *lit });
                },
                fail,
            ),
            HirPattern::Bool(lit) => self.compare_literal(
                value,
                &lit.to_string(),
                0,
                |ctx, dst| {
                    ctx.instrs.push(LirInstr::Const {
                        dst,
                        value: i64::from(*lit),
                    });
                },
                fail,
            ),
            HirPattern::Char(lit) => self.compare_literal(
                value,
                &lit.to_string(),
                0,
                |ctx, dst| {
                    ctx.instrs.push(LirInstr::Const {
                        dst,
                        value: *lit as i64,
                    });
                },
                fail,
            ),
            HirPattern::Float(lit) => {
                let other = self.temp();
                self.instrs.push(LirInstr::FConst {
                    dst: other,
                    bits: lit.to_bits(),
                });
                let cmp = self.temp();
                self.instrs.push(LirInstr::FBin {
                    dst: cmp,
                    op: FBinOp::Eq,
                    lhs: Operand::Reg(value),
                    rhs: Operand::Reg(other),
                });
                self.instrs.push(LirInstr::Branch {
                    cond: Operand::Reg(cmp),
                    if_true: false,
                    label: fail.to_string(),
                });
                Ok(())
            }
            HirPattern::String(lit) => {
                let bytes = lit.as_bytes().to_vec();
                let id = self.intern(&bytes);
                let p = self.temp();
                self.instrs.push(LirInstr::StrAddr { dst: p, id });
                let scrut_ptr = self.temp();
                self.instrs.push(LirInstr::Load {
                    dst: scrut_ptr,
                    base: Operand::Reg(value),
                    offset: 0,
                });
                let scrut_len = self.temp();
                self.instrs.push(LirInstr::Load {
                    dst: scrut_len,
                    base: Operand::Reg(value),
                    offset: 8,
                });
                let cmp = self.temp();
                self.instrs.push(LirInstr::Call {
                    dst: cmp,
                    func: "__li_str_eq".to_string(),
                    args: vec![
                        Operand::Reg(scrut_ptr),
                        Operand::Reg(scrut_len),
                        Operand::Reg(p),
                        Operand::Imm(bytes.len() as i64),
                    ],
                });
                self.instrs.push(LirInstr::Branch {
                    cond: Operand::Reg(cmp),
                    if_true: false,
                    label: fail.to_string(),
                });
                Ok(())
            }
            HirPattern::Enum {
                enum_name,
                variant_index,
                fields,
            } => {
                let tag = self.temp();
                self.instrs.push(LirInstr::Load {
                    dst: tag,
                    base: Operand::Reg(value),
                    offset: 0,
                });
                let expected = self.temp();
                self.instrs.push(LirInstr::Const {
                    dst: expected,
                    value: i64::from(*variant_index),
                });
                let cmp = self.temp();
                self.instrs.push(LirInstr::Bin {
                    dst: cmp,
                    op: LirBinOp::Eq,
                    lhs: Operand::Reg(tag),
                    rhs: Operand::Reg(expected),
                });
                self.instrs.push(LirInstr::Branch {
                    cond: Operand::Reg(cmp),
                    if_true: false,
                    label: fail.to_string(),
                });
                for (field_index, sub) in fields {
                    let offset =
                        enum_field_offset(self.program, enum_name, *variant_index, *field_index);
                    let field_ty = enum_variant_field_ty(
                        self.program,
                        enum_name,
                        *variant_index,
                        *field_index,
                    );
                    let ptr = self.temp();
                    self.instrs.push(LirInstr::PtrAdd {
                        dst: ptr,
                        base: Operand::Reg(value),
                        offset: offset as i64,
                    });
                    let field_value = self.load_pattern_value(ptr, &field_ty);
                    self.emit_pattern(sub, &field_ty, field_value, fail, binds)?;
                }
                Ok(())
            }
            HirPattern::Struct { name, fields } => {
                for (field_index, sub) in fields {
                    let offset = struct_field_offset(self.program, name, *field_index);
                    let field_ty = self
                        .program
                        .find_struct(name)
                        .and_then(|st| st.fields.get(*field_index as usize))
                        .map_or(Ty::I64, |field| field.ty.clone());
                    let ptr = self.temp();
                    self.instrs.push(LirInstr::PtrAdd {
                        dst: ptr,
                        base: Operand::Reg(value),
                        offset: offset as i64,
                    });
                    let field_value = self.load_pattern_value(ptr, &field_ty);
                    self.emit_pattern(sub, &field_ty, field_value, fail, binds)?;
                }
                Ok(())
            }
            HirPattern::Tuple(elems) => {
                let tys = match ty {
                    Ty::Tuple(tys) => tys.clone(),
                    _ => Vec::new(),
                };
                for (index, sub) in elems.iter().enumerate() {
                    let offset = tuple_field_offset(self.program, &tys, index as u32);
                    let elem_ty = tys.get(index).cloned().unwrap_or(Ty::I64);
                    let ptr = self.temp();
                    self.instrs.push(LirInstr::PtrAdd {
                        dst: ptr,
                        base: Operand::Reg(value),
                        offset: offset as i64,
                    });
                    let elem_value = self.load_pattern_value(ptr, &elem_ty);
                    self.emit_pattern(sub, &elem_ty, elem_value, fail, binds)?;
                }
                Ok(())
            }
            HirPattern::Or(alts) => {
                let ok_label = self.new_label("orok");
                for alt in alts {
                    let alt_fail = self.new_label("orfail");
                    self.emit_pattern(alt, ty, value, &alt_fail, binds)?;
                    self.instrs.push(LirInstr::Jump(ok_label.clone()));
                    self.instrs.push(LirInstr::Label(alt_fail));
                }
                self.instrs.push(LirInstr::Jump(fail.to_string()));
                self.instrs.push(LirInstr::Label(ok_label));
                Ok(())
            }
            HirPattern::Ref { inner, .. } => {
                let inner_ty = match ty {
                    Ty::Ref(inner, _) => (**inner).clone(),
                    other => other.clone(),
                };
                let inner_value = self.load_pattern_value(value, &inner_ty);
                self.emit_pattern(inner, &inner_ty, inner_value, fail, binds)
            }
        }
    }

    fn load_pattern_value(&mut self, ptr: VReg, ty: &Ty) -> VReg {
        if is_aggregate(ty) {
            ptr
        } else {
            let dst = self.temp();
            self.instrs.push(LirInstr::Load {
                dst,
                base: Operand::Reg(ptr),
                offset: 0,
            });
            dst
        }
    }

    fn compare_literal<F>(
        &mut self,
        value: VReg,
        _debug: &str,
        _unused: i64,
        build_expected: F,
        fail: &str,
    ) -> Result<(), LirError>
    where
        F: FnOnce(&mut Self, VReg),
    {
        let expected = self.temp();
        build_expected(self, expected);
        let cmp = self.temp();
        self.instrs.push(LirInstr::Bin {
            dst: cmp,
            op: LirBinOp::Eq,
            lhs: Operand::Reg(value),
            rhs: Operand::Reg(expected),
        });
        self.instrs.push(LirInstr::Branch {
            cond: Operand::Reg(cmp),
            if_true: false,
            label: fail.to_string(),
        });
        Ok(())
    }

    /// 动态 `格式!`：构造堆字符串（OwnedString 16 字节槽 {ptr,len}）。
    fn lower_format_dynamic(
        &mut self,
        fmt: &str,
        args: &[HirExpr],
        span: Span,
    ) -> Result<VReg, LirError> {
        enum DynValue {
            Int(VReg),
            Float(VReg),
            Bool(VReg),
            Char(VReg),
            Agg(VReg),
        }
        let mut values = Vec::with_capacity(args.len());
        for arg in args {
            match &arg.ty {
                Ty::I64 => values.push(DynValue::Int(self.lower_value(arg)?)),
                Ty::F64 => values.push(DynValue::Float(self.lower_value(arg)?)),
                Ty::Bool => values.push(DynValue::Bool(self.lower_value(arg)?)),
                Ty::Char => values.push(DynValue::Char(self.lower_value(arg)?)),
                Ty::String | Ty::OwnedString => values.push(DynValue::Agg(self.lower_value(arg)?)),
                _ => {
                    return Err(LirError::new(
                        "格式! 仅支持整数、浮点、布尔、字符或字符串参数",
                        "format! only supports integer, float, bool, char, or string arguments",
                        arg.span,
                    ));
                }
            }
        }

        let out = self.alloc_slot(16);
        let zero = self.emit_const(0);
        self.instrs.push(LirInstr::Store {
            base: Operand::Reg(out),
            offset: 0,
            src: Operand::Reg(zero),
        });
        self.instrs.push(LirInstr::Store {
            base: Operand::Reg(out),
            offset: 8,
            src: Operand::Reg(zero),
        });

        let mut arg_index = 0usize;
        for part in split_format(fmt) {
            let static_bytes: Option<Vec<u8>> = match part {
                FormatPart::Text(text) => Some(text.as_bytes().to_vec()),
                FormatPart::Literal(ch) => {
                    let mut buf = [0u8; 4];
                    Some(ch.encode_utf8(&mut buf).as_bytes().to_vec())
                }
                FormatPart::Named(_) => {
                    return Err(LirError::new(
                        "格式! 的命名占位符未被类型检查解析",
                        "format! named placeholder was not resolved by type checking",
                        span,
                    ));
                }
                FormatPart::Placeholder => None,
            };
            if let Some(bytes) = static_bytes {
                if bytes.is_empty() {
                    continue;
                }
                let id = self.intern(&bytes);
                let addr = self.temp();
                self.instrs.push(LirInstr::StrAddr { dst: addr, id });
                let slice = self.alloc_slot(16);
                self.instrs.push(LirInstr::Store {
                    base: Operand::Reg(slice),
                    offset: 0,
                    src: Operand::Reg(addr),
                });
                let len = self.emit_const(bytes.len() as i64);
                self.instrs.push(LirInstr::Store {
                    base: Operand::Reg(slice),
                    offset: 8,
                    src: Operand::Reg(len),
                });
                let dst = self.temp();
                self.instrs.push(LirInstr::Call {
                    dst,
                    func: "__li_string_push_str".to_string(),
                    args: vec![Operand::Reg(out), Operand::Reg(slice)],
                });
                continue;
            }
            let Some(value) = values.get(arg_index) else {
                return Err(LirError::new(
                    "格式! 的格式占位符数量多于参数数量",
                    "format! format string has more placeholders than arguments",
                    span,
                ));
            };
            arg_index += 1;
            let (func, arg) = match value {
                DynValue::Int(v) => ("__li_string_push_i64", *v),
                DynValue::Float(v) => ("__li_string_push_f64", *v),
                DynValue::Bool(v) => ("__li_string_push_bool", *v),
                DynValue::Char(v) => ("__li_string_push_char", *v),
                DynValue::Agg(v) => ("__li_string_push_str", *v),
            };
            let dst = self.temp();
            self.instrs.push(LirInstr::Call {
                dst,
                func: func.to_string(),
                args: vec![Operand::Reg(out), Operand::Reg(arg)],
            });
        }
        if arg_index != values.len() {
            return Err(LirError::new(
                "格式! 提供了多余的参数（缺少 '{}' 占位符）",
                "format! has extra arguments without matching '{}' placeholders",
                span,
            ));
        }
        Ok(out)
    }

    fn lower_print(&mut self, fmt: &str, args: &[HirExpr]) -> Result<(), LirError> {
        enum PrintValue {
            Int(VReg),
            Float(VReg),
            Bool(VReg),
            Char(VReg),
            StrStatic { ptr: VReg, len: i64 },
            StrAgg(VReg),
        }

        let mut values = Vec::with_capacity(args.len());
        for arg in args {
            match &arg.ty {
                Ty::I64 => {
                    let value = self.lower_value(arg)?;
                    values.push(PrintValue::Int(value));
                }
                Ty::F64 => {
                    let value = self.lower_value(arg)?;
                    values.push(PrintValue::Float(value));
                }
                Ty::Bool => {
                    let value = self.lower_value(arg)?;
                    values.push(PrintValue::Bool(value));
                }
                Ty::Char => {
                    let value = self.lower_value(arg)?;
                    values.push(PrintValue::Char(value));
                }
                Ty::String | Ty::OwnedString => {
                    if arg.ty == Ty::String {
                        if let HirExprKind::StringLit(text) = &arg.kind {
                            let ptr = self.lower_expr(arg)?;
                            let _ = ptr;
                            // M1 形状：字符串字面量直接使用静态字符串地址。
                            let id = self.intern(text.as_bytes());
                            let addr = self.temp();
                            self.instrs.push(LirInstr::StrAddr { dst: addr, id });
                            values.push(PrintValue::StrStatic {
                                ptr: addr,
                                len: text.len() as i64,
                            });
                            continue;
                        }
                    }
                    let value = self.lower_value(arg)?;
                    values.push(PrintValue::StrAgg(value));
                }
                _ => {
                    return Err(LirError::new(
                        "打印! 仅支持整数、浮点、布尔、字符或字符串参数",
                        "print! only supports integer, float, bool, char, or string arguments",
                        arg.span,
                    ));
                }
            }
        }

        let mut arg_index = 0usize;
        for part in split_format(fmt) {
            match part {
                FormatPart::Text(text) => {
                    if text.is_empty() {
                        continue;
                    }
                    let bytes = text.as_bytes();
                    let id = self.intern(bytes);
                    let len = bytes.len() as i64;
                    let ptr = self.temp();
                    self.instrs.push(LirInstr::StrAddr { dst: ptr, id });
                    let dst = self.temp();
                    self.instrs.push(LirInstr::Call {
                        dst,
                        func: "__li_write_str".to_string(),
                        args: vec![Operand::Reg(ptr), Operand::Imm(len)],
                    });
                }
                FormatPart::Literal(ch) => {
                    let mut buf = [0u8; 4];
                    let text = ch.encode_utf8(&mut buf);
                    let id = self.intern(text.as_bytes());
                    let len = text.len() as i64;
                    let ptr = self.temp();
                    self.instrs.push(LirInstr::StrAddr { dst: ptr, id });
                    let dst = self.temp();
                    self.instrs.push(LirInstr::Call {
                        dst,
                        func: "__li_write_str".to_string(),
                        args: vec![Operand::Reg(ptr), Operand::Imm(len)],
                    });
                }
                FormatPart::Named(name) => {
                    return Err(LirError::new(
                        format!("打印! 的命名占位符 '{{{name}}}' 未被类型检查解析"),
                        format!("print! named placeholder '{{{name}}}' was not resolved by type checking"),
                        Span::new(0, 0, 0, 1, 1, 1, 1),
                    ));
                }
                FormatPart::Placeholder => {
                    let Some(value) = values.get(arg_index) else {
                        return Err(LirError::new(
                            "打印! 的格式占位符数量多于参数数量",
                            "print! format string has more placeholders than arguments",
                            Span::new(0, 0, 0, 1, 1, 1, 1),
                        ));
                    };
                    arg_index += 1;
                    match value {
                        PrintValue::Int(value) => {
                            let dst = self.temp();
                            self.instrs.push(LirInstr::Call {
                                dst,
                                func: "__li_print_i64".to_string(),
                                args: vec![Operand::Reg(*value)],
                            });
                        }
                        PrintValue::Float(value) => {
                            let dst = self.temp();
                            self.instrs.push(LirInstr::Call {
                                dst,
                                func: "__li_print_f64".to_string(),
                                args: vec![Operand::Reg(*value)],
                            });
                        }
                        PrintValue::Bool(value) => {
                            let dst = self.temp();
                            self.instrs.push(LirInstr::Call {
                                dst,
                                func: "__li_print_bool".to_string(),
                                args: vec![Operand::Reg(*value)],
                            });
                        }
                        PrintValue::Char(value) => {
                            let dst = self.temp();
                            self.instrs.push(LirInstr::Call {
                                dst,
                                func: "__li_print_char".to_string(),
                                args: vec![Operand::Reg(*value)],
                            });
                        }
                        PrintValue::StrStatic { ptr, len } => {
                            let dst = self.temp();
                            self.instrs.push(LirInstr::Call {
                                dst,
                                func: "__li_write_str".to_string(),
                                args: vec![Operand::Reg(*ptr), Operand::Imm(*len)],
                            });
                        }
                        PrintValue::StrAgg(value) => {
                            let ptr = self.temp();
                            self.instrs.push(LirInstr::Load {
                                dst: ptr,
                                base: Operand::Reg(*value),
                                offset: 0,
                            });
                            let len = self.temp();
                            self.instrs.push(LirInstr::Load {
                                dst: len,
                                base: Operand::Reg(*value),
                                offset: 8,
                            });
                            let dst = self.temp();
                            self.instrs.push(LirInstr::Call {
                                dst,
                                func: "__li_write_str".to_string(),
                                args: vec![Operand::Reg(ptr), Operand::Reg(len)],
                            });
                        }
                    }
                }
            }
        }

        if arg_index != values.len() {
            return Err(LirError::new(
                "打印! 提供了多余的参数（缺少 '{}' 占位符）",
                "print! has extra arguments without matching '{}' placeholders",
                Span::new(0, 0, 0, 1, 1, 1, 1),
            ));
        }
        Ok(())
    }
}

impl LirProgram {
    /// 打印可读 LIR 文本（`--emit-lir` 使用）。
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        out.push_str("; li LIR v0.1\n");
        if !self.strings.is_empty() {
            out.push_str("strings:\n");
            for (id, bytes) in self.strings.iter().enumerate() {
                out.push_str(&format!(
                    "  @s{id} = \"{}\" ; byte_len={}\n",
                    escape_bytes(bytes),
                    bytes.len()
                ));
            }
        }
        if !self.globals.is_empty() {
            out.push_str("globals:\n");
            for global in &self.globals {
                out.push_str(&format!(
                    "  {} : {} bytes{}\n",
                    global.name,
                    global.bytes.len(),
                    if global.relocs.is_empty() {
                        String::new()
                    } else {
                        format!(" ; relocs={}", global.relocs.len())
                    }
                ));
            }
        }
        for func in &self.funcs {
            let params = func
                .params
                .iter()
                .map(|p| format!("%{p}"))
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!("fn {}({params}) {{\n", func.name));
            out.push_str("entry:\n");
            for instr in &func.instrs {
                match instr {
                    LirInstr::Const { dst, value } => {
                        out.push_str(&format!("  %{dst} = const {value}\n"));
                    }
                    LirInstr::Copy { dst, src } => {
                        out.push_str(&format!("  %{dst} = copy {}\n", fmt_operand(*src)));
                    }
                    LirInstr::StrAddr { dst, id } => {
                        out.push_str(&format!("  %{dst} = addr @s{id}\n"));
                    }
                    LirInstr::SymAddr { dst, symbol } => {
                        out.push_str(&format!("  %{dst} = addr {symbol}\n"));
                    }
                    LirInstr::Un { dst, op, src } => {
                        let name = match op {
                            LirUnOp::Neg => "neg",
                            LirUnOp::Not => "not",
                        };
                        out.push_str(&format!("  %{dst} = {name} {}\n", fmt_operand(*src)));
                    }
                    LirInstr::Bin { dst, op, lhs, rhs } => {
                        out.push_str(&format!(
                            "  %{dst} = {} {}, {}\n",
                            op.mnemonic(),
                            fmt_operand(*lhs),
                            fmt_operand(*rhs)
                        ));
                    }
                    LirInstr::FConst { dst, bits } => {
                        out.push_str(&format!("  %{dst} = fconst {bits:#x}\n"));
                    }
                    LirInstr::FBin { dst, op, lhs, rhs } => {
                        out.push_str(&format!(
                            "  %{dst} = {} {}, {}\n",
                            op.mnemonic(),
                            fmt_operand(*lhs),
                            fmt_operand(*rhs)
                        ));
                    }
                    LirInstr::FNeg { dst, src } => {
                        out.push_str(&format!("  %{dst} = fneg {}\n", fmt_operand(*src)));
                    }
                    LirInstr::CheckedBin {
                        dst,
                        op,
                        lhs,
                        rhs,
                        fail,
                    } => {
                        out.push_str(&format!(
                            "  %{dst} = {} {}, {} ; checked fail={fail}\n",
                            op.mnemonic(),
                            fmt_operand(*lhs),
                            fmt_operand(*rhs)
                        ));
                    }
                    LirInstr::CheckedNeg { dst, src, fail } => {
                        out.push_str(&format!(
                            "  %{dst} = neg {} ; checked fail={fail}\n",
                            fmt_operand(*src)
                        ));
                    }
                    LirInstr::WrapBin { dst, op, lhs, rhs } => {
                        out.push_str(&format!(
                            "  %{dst} = {}% {}, {}\n",
                            op.mnemonic(),
                            fmt_operand(*lhs),
                            fmt_operand(*rhs)
                        ));
                    }
                    LirInstr::SatBin { dst, op, lhs, rhs } => {
                        out.push_str(&format!(
                            "  %{dst} = {} {}, {}\n",
                            op.mnemonic(),
                            fmt_operand(*lhs),
                            fmt_operand(*rhs)
                        ));
                    }
                    LirInstr::Call { dst, func, args } => {
                        let args = args
                            .iter()
                            .map(|arg| fmt_operand(*arg))
                            .collect::<Vec<_>>()
                            .join(", ");
                        out.push_str(&format!("  %{dst} = call {func}({args})\n"));
                    }
                    LirInstr::CallTyped {
                        dst,
                        func,
                        args,
                        arg_kinds,
                        ret_kind,
                        sret,
                    } => {
                        let args = args
                            .iter()
                            .map(|arg| fmt_operand(*arg))
                            .collect::<Vec<_>>()
                            .join(", ");
                        let kinds = arg_kinds
                            .iter()
                            .map(|kind| match kind {
                                ArgKind::Int => "i",
                                ArgKind::Float => "f",
                            })
                            .collect::<Vec<_>>()
                            .join("");
                        let ret = match ret_kind {
                            RetKind::Int => "i",
                            RetKind::Float => "f",
                            RetKind::Void => "v",
                        };
                        let sret = match sret {
                            Some(operand) => format!(", sret={}", fmt_operand(*operand)),
                            None => String::new(),
                        };
                        out.push_str(&format!(
                            "  %{dst} = call.typed {func}({args}) [{kinds}]->{ret}{sret}\n"
                        ));
                    }
                    LirInstr::ReceiveParam { dst, index, kind } => {
                        let kind = match kind {
                            ArgKind::Int => "int",
                            ArgKind::Float => "float",
                        };
                        out.push_str(&format!("  %{dst} = param.{kind} #{index}\n"));
                    }
                    LirInstr::Label(label) => {
                        out.push_str(&format!("{label}:\n"));
                    }
                    LirInstr::Jump(label) => {
                        out.push_str(&format!("  jump {label}\n"));
                    }
                    LirInstr::Branch {
                        cond,
                        if_true,
                        label,
                    } => {
                        let op = if *if_true { "br" } else { "br_not" };
                        out.push_str(&format!("  {op} {}, {label}\n", fmt_operand(*cond)));
                    }
                    LirInstr::Return(value) => match value {
                        Some(value) => {
                            out.push_str(&format!("  return {}\n", fmt_operand(*value)));
                        }
                        None => out.push_str("  return\n"),
                    },
                    LirInstr::ReturnFloat(value) => {
                        out.push_str(&format!("  return.f64 {}\n", fmt_operand(*value)));
                    }
                    LirInstr::EnterSret { dst } => {
                        out.push_str(&format!("  %{dst} = enter.sret\n"));
                    }
                    LirInstr::ReturnSret(value) => {
                        out.push_str(&format!("  return.sret {}\n", fmt_operand(*value)));
                    }
                    LirInstr::AllocSlot { dst, size } => {
                        out.push_str(&format!("  %{dst} = alloca {size}\n"));
                    }
                    LirInstr::Load { dst, base, offset } => {
                        out.push_str(&format!(
                            "  %{dst} = load [{} + {offset}]\n",
                            fmt_operand(*base)
                        ));
                    }
                    LirInstr::Store { base, offset, src } => {
                        out.push_str(&format!(
                            "  store [{} + {offset}], {}\n",
                            fmt_operand(*base),
                            fmt_operand(*src)
                        ));
                    }
                    LirInstr::MemCopy { dst, src, size } => {
                        out.push_str(&format!(
                            "  memcopy {}, {}, {size}\n",
                            fmt_operand(*dst),
                            fmt_operand(*src)
                        ));
                    }
                    LirInstr::MemZero { dst, size } => {
                        out.push_str(&format!("  memzero {}, {size}\n", fmt_operand(*dst)));
                    }
                    LirInstr::PtrAdd { dst, base, offset } => {
                        out.push_str(&format!(
                            "  %{dst} = ptradd {}, {offset}\n",
                            fmt_operand(*base)
                        ));
                    }
                }
            }
            out.push_str("}\n");
        }
        out
    }
}

/// 打印可读 LIR 文本的便捷函数。
pub fn print_lir(program: &LirProgram) -> String {
    program.to_text()
}

fn fmt_operand(operand: Operand) -> String {
    match operand {
        Operand::Reg(reg) => format!("%{reg}"),
        Operand::Imm(value) => value.to_string(),
    }
}

fn escape_bytes(bytes: &[u8]) -> String {
    let mut out = String::new();
    for ch in String::from_utf8_lossy(bytes).chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out
}
