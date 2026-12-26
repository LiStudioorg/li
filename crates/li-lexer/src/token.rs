//! Token 定义。
//!
//! 包含中英文双关键字、标识符、字面量、标点与运算符。

use crate::span::Span;

/// 词法单元种类。
///
/// 中文与英文关键字严格一对一映射到同一变体。
#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    // ------------------------------------------------------------------
    // 关键字（中英文映射到同一变体）
    // ------------------------------------------------------------------
    /// `模块` / `mod`
    Mod,
    /// `函数` / `func`
    Func,
    /// `定义` / `let`
    Let,
    /// `常量` / `const`
    Const,
    /// `静态` / `static`
    Static,
    /// `线程局部` / `thread_local`
    ThreadLocal,
    /// `如果` / `if`
    If,
    /// `否则` / `else`
    Else,
    /// `当` / `while`
    While,
    /// `对于` / `for`
    For,
    /// `在` / `in`
    In,
    /// `返回` / `return`
    Return,
    /// `跳出` / `break`
    Break,
    /// `继续` / `continue`
    Continue,
    /// `结构体` / `struct`
    Struct,
    /// `枚举` / `enum`
    Enum,
    /// `实现` / `impl`
    Impl,
    /// `接口` / `trait`
    Trait,
    /// `匹配` / `match`
    Match,
    /// `不安全` / `unsafe`
    Unsafe,
    /// `移动` / `move`
    Move,
    /// `公开` / `pub`
    Pub,
    /// `使用` / `use`
    Use,
    /// `真` / `true`
    True,
    /// `假` / `false`
    False,
    /// `空` / `null`
    Null,
    /// `并且` / `and`
    And,
    /// `或者` / `or`
    Or,
    /// `非` / `not`
    Not,
    /// `宏` / `macro`
    Macro,
    /// `恐慌处理器` / `panic_handler`
    PanicHandler,
    /// `类型` / `type`
    Type,
    /// `自我` / `self`
    SelfKw,
    /// `外部` / `extern`
    Extern,
    /// `引用` / `ref`
    Ref,
    /// `可变` / `mut`
    Mut,

    // ------------------------------------------------------------------
    // 标识符与字面量
    // ------------------------------------------------------------------
    /// 标识符（含中英文数字下划线混拼）。
    Ident(String),
    /// 64 位有符号整数字面量。
    IntLit(i64),
    /// 浮点字面量。
    FloatLit(f64),
    /// 字符串字面量（已处理转义）。
    StringLit(String),
    /// 字符字面量（单个 Unicode 标量值，已处理转义）。
    CharLit(char),

    // ------------------------------------------------------------------
    // 标点与分隔符
    // ------------------------------------------------------------------
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Semi,
    Colon,
    ColonColon,
    Dot,
    Hash,
    Arrow,
    FatArrow,
    Question,
    Bang,

    // ------------------------------------------------------------------
    // 运算符
    // ------------------------------------------------------------------
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    PlusPercent,
    PlusPipe,
    MinusPercent,
    MinusPipe,
    StarPercent,
    StarPipe,
    Lt,
    Gt,
    Le,
    Ge,
    EqEq,
    Ne,
    Amp,
    Pipe,
    Caret,
    Shl,
    Shr,
    ShlPercent,
    Eq,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    /// `&&`（暂保留）。
    AmpAmp,
    /// `||`（暂保留）。
    PipePipe,

    // ------------------------------------------------------------------
    // 结束与错误占位
    // ------------------------------------------------------------------
    /// 文件结束；`span` 位于源码末尾且为空区间。
    Eof,
    /// 错误占位（当前实现通过 `LexError` 报告错误，不生成此 Token）。
    Error,
}

/// 带源码位置的 Token。
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    /// Token 种类。
    pub kind: TokenKind,
    /// 该 Token 在源码中的区间（含行列位置）。
    pub span: Span,
}

impl Token {
    /// 构造 Token。
    pub const fn new(kind: TokenKind, span: Span) -> Self {
        Self { kind, span }
    }
}
