//! 解析器错误类型。
//!
//! 双语错误消息加源码区间，风格与 `li-lexer` 的 `LexError` 保持一致。

use std::fmt;

use li_lexer::Span;

/// 解析错误（也用于承载词法阶段转换过来的错误）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// 中文错误消息。
    pub message_zh: String,
    /// 英文错误消息。
    pub message_en: String,
    /// 出错位置。
    pub span: Span,
}

impl ParseError {
    /// 创建解析错误。
    pub fn new(message_zh: impl Into<String>, message_en: impl Into<String>, span: Span) -> Self {
        Self {
            message_zh: message_zh.into(),
            message_en: message_en.into(),
            span,
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}: {} ({})",
            self.span.start_line, self.span.start_col, self.message_zh, self.message_en
        )
    }
}

impl std::error::Error for ParseError {}
