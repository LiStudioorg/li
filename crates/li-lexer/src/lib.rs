//! 李语言词法分析器

/// 词法单元种类；中文关键字与 ASCII 别名归一为同一种类
pub enum TokenKind {
    Fn,
    Return,
    Ident,
    Int,
    Arrow,
    LParen,
    RParen,
    LBrace,
    RBrace,
    Eof,
}

/// 词法单元，携带种类与源码区间
pub struct Token {
    pub kind: TokenKind,
    pub span: li_source::Span,
}

/// 对源码执行词法分析
pub fn lex(source: &li_source::SourceMap) -> Vec<Token> {
    todo!()
}
