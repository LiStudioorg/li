//! 李语言语法分析器

/// 将词法单元序列解析为抽象语法树
pub fn parse(tokens: &[li_lexer::Token]) -> Result<li_ast::Ast, Vec<li_diagnostic::Diagnostic>> {
    todo!()
}
