//! # li-lexer
//!
//! “李 / li”语言的词法器。支持中英文双关键字、Unicode 标识符、整数/浮点/
//! 字符串/字符字面量、英文半角符号与注释，并在出错时恢复继续扫描。

pub mod error;
pub mod lexer;
pub mod span;
pub mod token;

pub use error::LexError;
pub use lexer::Lexer;
pub use span::Span;
pub use token::{Token, TokenKind};

/// 便捷函数：对源码做一次完整词法分析。
///
/// 用给定的 `file_id` 对源码字符串分词，返回 Token 列表与错误列表。
pub fn tokenize(source: &str, file_id: u32) -> (Vec<Token>, Vec<LexError>) {
    Lexer::new(source, file_id).tokenize()
}
