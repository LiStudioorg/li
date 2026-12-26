//! # li-parser
//!
//! “李 / li”语言 M1 解析器：递归下降实现，支持顶层函数、块与语句、
//! 控制流表达式、宏调用、函数调用及完整运算符优先级。
//!
//! 所有语法错误和词法错误均以双语的 [`ParseError`] 暴露，解析器在出错后
//! 尽量恢复到同步点继续解析，不会在单个错误处 panic。

pub mod ast;
pub mod error;
pub mod parser;

pub use ast::{
    AssignOp, AttrValue, Attribute, BinaryOp, Block, CondExpr, ConstDecl, EnumDecl, Expr,
    FieldDecl, FieldInit, FuncDecl, GenericParam, ImplDecl, Item, LiteralPattern, MatchArm,
    ModDecl, Param, Pattern, PatternFields, Program, StaticDecl, Stmt, StructDecl, TraitDecl,
    TypeExpr, TypeForm, UnaryOp, UseDecl, VariantDecl,
};
pub use error::ParseError;
pub use parser::Parser;

use li_lexer::Token;

/// 将源码词法分析并解析为 AST。
///
/// 返回 `(语法树, 错误列表)`。错误列表先包含词法阶段转换过来的错误，
/// 再包含语法阶段错误；即使存在错误也尽量返回已解析出的部分 AST。
pub fn parse(source: &str, file_id: u32) -> (Program, Vec<ParseError>) {
    let (tokens, lex_errors) = li_lexer::tokenize(source, file_id);
    parse_with_lex_errors(tokens, lex_errors)
}

/// 直接对已有的 Token 流进行语法解析（用于测试或复用词法结果）。
pub fn parse_tokens(tokens: Vec<Token>) -> (Program, Vec<ParseError>) {
    let mut parser = Parser::new(tokens);
    let program = parser.parse_program();
    (program, parser.into_errors())
}

fn parse_with_lex_errors(
    tokens: Vec<Token>,
    lex_errors: Vec<li_lexer::LexError>,
) -> (Program, Vec<ParseError>) {
    let mut parser = Parser::new(tokens);
    let program = parser.parse_program();

    let mut errors: Vec<ParseError> = lex_errors
        .into_iter()
        .map(|error| {
            ParseError::new(
                format!("词法错误：{}", error.message_zh),
                format!("lexical error: {}", error.message_en),
                error.span,
            )
        })
        .collect();
    errors.extend(parser.into_errors());

    (program, errors)
}
