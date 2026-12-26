//! 类型检查错误定义。

use std::fmt;

use li_lexer::Span;

/// 双语类型检查错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeError {
    /// 中文错误消息。
    pub message_zh: String,
    /// 英文错误消息。
    pub message_en: String,
    /// 出错源码区间。
    pub span: Span,
}

impl TypeError {
    /// 创建类型错误。
    pub fn new(message_zh: impl Into<String>, message_en: impl Into<String>, span: Span) -> Self {
        Self {
            message_zh: message_zh.into(),
            message_en: message_en.into(),
            span,
        }
    }
}

impl fmt::Display for TypeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}: {} ({})",
            self.span.start_line, self.span.start_col, self.message_zh, self.message_en
        )
    }
}

impl std::error::Error for TypeError {}
