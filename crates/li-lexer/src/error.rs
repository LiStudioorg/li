//! 词法错误类型。
//!
//! 双语的词法错误类型：同时保存中文消息与英文消息。

use std::fmt;

use crate::span::Span;

/// 词法错误：同时携带中文与英文消息，以及出错源码位置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexError {
    /// 中文错误消息。
    pub message_zh: String,
    /// 英文错误消息。
    pub message_en: String,
    /// 出错位置。
    pub span: Span,
}

impl LexError {
    /// 创建词法错误。
    pub fn new(message_zh: impl Into<String>, message_en: impl Into<String>, span: Span) -> Self {
        Self {
            message_zh: message_zh.into(),
            message_en: message_en.into(),
            span,
        }
    }
}

impl fmt::Display for LexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}: {} ({})",
            self.span.start_line, self.span.start_col, self.message_zh, self.message_en
        )
    }
}

impl std::error::Error for LexError {}
