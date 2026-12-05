//! 中文与 ASCII 关键字等价性测试骨架：函数/fn、返回/return 归一为同一词法种类

#[test]
#[ignore = "M1 批次 0 仅骨架，词法分析尚未实现"]
fn 函数关键字与_fn_等价() {
    let 中文源 = li_source::SourceMap::new("中文.li", "函数".to_string());
    let ascii源 = li_source::SourceMap::new("ascii.li", "fn".to_string());
    let 中文词元 = li_lexer::lex(&中文源);
    let ascii词元 = li_lexer::lex(&ascii源);
    assert!(
        matches!(中文词元[0].kind, li_lexer::TokenKind::Fn),
        "中文关键字应归一为 Fn"
    );
    assert!(
        matches!(ascii词元[0].kind, li_lexer::TokenKind::Fn),
        "ASCII 关键字应归一为 Fn"
    );
}

#[test]
#[ignore = "M1 批次 0 仅骨架，词法分析尚未实现"]
fn 返回关键字与_return_等价() {
    let 中文源 = li_source::SourceMap::new("中文.li", "返回".to_string());
    let ascii源 = li_source::SourceMap::new("ascii.li", "return".to_string());
    let 中文词元 = li_lexer::lex(&中文源);
    let ascii词元 = li_lexer::lex(&ascii源);
    assert!(
        matches!(中文词元[0].kind, li_lexer::TokenKind::Return),
        "中文关键字应归一为 Return"
    );
    assert!(
        matches!(ascii词元[0].kind, li_lexer::TokenKind::Return),
        "ASCII 关键字应归一为 Return"
    );
}
