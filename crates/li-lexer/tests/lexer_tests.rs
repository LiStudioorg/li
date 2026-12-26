//! li-lexer 集成测试：覆盖关键字、标识符、字面量、运算符、注释、Span 与错误恢复。
//!
//! 所有测试仅依赖标准库，通过 crate 的公开 API 验证词法分析行为。

use li_lexer::{tokenize, LexError, Lexer, Span, Token, TokenKind};

/// 断言源码无错误地完成分词，并返回 Token 列表。
fn lex_ok(source: &str) -> Vec<Token> {
    let (tokens, errors) = tokenize(source, 0);
    assert!(
        errors.is_empty(),
        "源码 {source:?} 出现意外错误: {errors:?}"
    );
    tokens
}

/// 提取无错误源码的 Token 种类序列（含末尾 Eof）。
fn kinds(source: &str) -> Vec<TokenKind> {
    lex_ok(source).into_iter().map(|token| token.kind).collect()
}

/// 断言源码无错误且 Token 种类序列与期望完全一致。
fn assert_tokens(source: &str, expected: &[TokenKind]) {
    let actual = kinds(source);
    assert_eq!(
        actual.as_slice(),
        expected,
        "源码 {source:?} 的 Token 序列不符"
    );
}

/// 构造标识符 TokenKind，减少测试噪音。
fn ident(name: &str) -> TokenKind {
    TokenKind::Ident(name.to_string())
}

/// 构造字符串字面量 TokenKind。
fn string(value: &str) -> TokenKind {
    TokenKind::StringLit(value.to_string())
}

// ----------------------------------------------------------------------
// 一、双关键字：中英文一对一映射到同一 Token 变体
// ----------------------------------------------------------------------

#[test]
fn all_chinese_and_english_keywords_map_to_same_variant() {
    // 完整关键字表：中文 | 英文 | 期望的同一个 Token 变体
    let cases: &[(&str, &str, TokenKind)] = &[
        ("模块", "mod", TokenKind::Mod),
        ("函数", "func", TokenKind::Func),
        ("定义", "let", TokenKind::Let),
        ("常量", "const", TokenKind::Const),
        ("静态", "static", TokenKind::Static),
        ("线程局部", "thread_local", TokenKind::ThreadLocal),
        ("如果", "if", TokenKind::If),
        ("否则", "else", TokenKind::Else),
        ("当", "while", TokenKind::While),
        ("对于", "for", TokenKind::For),
        ("在", "in", TokenKind::In),
        ("返回", "return", TokenKind::Return),
        ("跳出", "break", TokenKind::Break),
        ("继续", "continue", TokenKind::Continue),
        ("结构体", "struct", TokenKind::Struct),
        ("枚举", "enum", TokenKind::Enum),
        ("实现", "impl", TokenKind::Impl),
        ("接口", "trait", TokenKind::Trait),
        ("匹配", "match", TokenKind::Match),
        ("不安全", "unsafe", TokenKind::Unsafe),
        ("移动", "move", TokenKind::Move),
        ("公开", "pub", TokenKind::Pub),
        ("使用", "use", TokenKind::Use),
        ("真", "true", TokenKind::True),
        ("假", "false", TokenKind::False),
        ("空", "null", TokenKind::Null),
        ("并且", "and", TokenKind::And),
        ("或者", "or", TokenKind::Or),
        ("非", "not", TokenKind::Not),
        ("宏", "macro", TokenKind::Macro),
        ("恐慌处理器", "panic_handler", TokenKind::PanicHandler),
        ("类型", "type", TokenKind::Type),
        ("自我", "self", TokenKind::SelfKw),
        ("外部", "extern", TokenKind::Extern),
        ("引用", "ref", TokenKind::Ref),
    ];

    assert_eq!(cases.len(), 35, "关键字表应覆盖 35 组中英文关键字");

    for (zh, en, expected) in cases {
        for source in [*zh, *en] {
            let tokens = lex_ok(source);
            assert_eq!(tokens.len(), 2, "源码 {source:?} 应只有一个关键字与 Eof");
            assert_eq!(
                &tokens[0].kind, expected,
                "源码 {source:?} 应映射到 {expected:?}"
            );
            assert_eq!(tokens[1].kind, TokenKind::Eof);
        }
    }
}

#[test]
fn chinese_and_english_keywords_can_be_intermixed() {
    // 同一文件里中英文关键字混写，映射到同一变体
    assert_tokens(
        "如果 true 定义 let 真 假 false 空 null",
        &[
            TokenKind::If,
            TokenKind::True,
            TokenKind::Let,
            TokenKind::Let,
            TokenKind::True,
            TokenKind::False,
            TokenKind::False,
            TokenKind::Null,
            TokenKind::Null,
            TokenKind::Eof,
        ],
    );
}

// ----------------------------------------------------------------------
// 二、标识符与关键字最长匹配
// ----------------------------------------------------------------------

#[test]
fn keyword_candidate_uses_longest_whole_string_match() {
    // “如果果”整串不是关键字，必须是标识符，而不是 If + Ident
    assert_tokens("如果果", &[ident("如果果"), TokenKind::Eof]);

    // 有空白分隔时，“如果” 才是关键字
    assert_tokens("如果 x", &[TokenKind::If, ident("x"), TokenKind::Eof]);

    // 其他“关键字 + 额外字符”的候选串同样按整串查表
    for source in [
        "模块化",
        "如果果",
        "非常",
        "当心",
        "如果x",
        "truex",
        "thread_localx",
        "selff",
        "自我x",
        "panic_handler_x",
        "返回0",
    ] {
        assert_tokens(source, &[ident(source), TokenKind::Eof]);
    }
}

#[test]
fn identifiers_support_mixed_chinese_english_digits_and_underscore() {
    assert_tokens(
        "用户_计数 count2 甲乙丙 _ __ _a1 用户count2 名字2_3",
        &[
            ident("用户_计数"),
            ident("count2"),
            ident("甲乙丙"),
            ident("_"),
            ident("__"),
            ident("_a1"),
            ident("用户count2"),
            ident("名字2_3"),
            TokenKind::Eof,
        ],
    );
}

#[test]
fn identifiers_are_case_sensitive() {
    // Count 与 count 均为标识符且互不相同；Not 与 not 也不等价
    assert_tokens(
        "Count count Not not",
        &[
            ident("Count"),
            ident("count"),
            ident("Not"),
            TokenKind::Not,
            TokenKind::Eof,
        ],
    );
}

#[test]
fn self_and_chinese_self_are_keywords_not_identifiers() {
    assert_tokens(
        "self 自我",
        &[TokenKind::SelfKw, TokenKind::SelfKw, TokenKind::Eof],
    );
    assert_tokens(
        "selfish 自我x",
        &[ident("selfish"), ident("自我x"), TokenKind::Eof],
    );
}

// ----------------------------------------------------------------------
// 三、全角字符报错
// ----------------------------------------------------------------------

#[test]
fn fullwidth_latin_digits_space_and_punctuation_are_rejected() {
    // 覆盖：全角拉丁字母、全角数字、全角空格、全角标点与全角符号
    let offenders = [
        "ｕ",
        "ｕｓｅｒ",
        "ＡＢＣ",
        "１",
        "２３",
        "　",
        "，",
        "；",
        "（",
        "）",
        "：",
        "｛",
        "｝",
        "【",
        "】",
        "。",
        "、",
        "“",
        "”",
        "＂",
        "＇",
        "＝",
        "＋",
        "－",
        "＊",
        "／",
        "％",
        "＜",
        "＞",
        "！",
        "？",
        "＠",
        "＃",
        "＆",
        "｜",
        "＾",
        "～",
        "￥",
        "…",
        "—",
    ];

    for source in offenders {
        let (tokens, errors) = tokenize(source, 0);
        assert!(!errors.is_empty(), "全角字符 {source:?} 必须报错");
        // 连续的全角串整体作为一个错误消费掉，只留下 Eof
        assert_eq!(
            tokens.len(),
            1,
            "全角字符 {source:?} 不应产生普通 Token，实际: {tokens:?}"
        );
        assert_eq!(tokens[0].kind, TokenKind::Eof);

        for error in &errors {
            assert!(
                error.message_zh.contains("半角"),
                "中文错误消息应提示半角: {}",
                error.message_zh
            );
            assert!(
                error.message_zh.contains("全角"),
                "中文错误消息应说明全角: {}",
                error.message_zh
            );
            assert!(
                error.message_en.contains("half-width"),
                "英文错误消息应提示 half-width: {}",
                error.message_en
            );
            assert!(
                error.message_en.contains("full-width"),
                "英文错误消息应说明 full-width: {}",
                error.message_en
            );
        }
    }
}

#[test]
fn fullwidth_comma_error_reports_offending_char_and_position() {
    // x 占第 1 列，全角逗号位于第 2 列
    let (tokens, errors) = tokenize("x，y", 0);
    assert_eq!(errors.len(), 1);

    let error = &errors[0];
    assert_eq!(
        error.message_zh,
        "请使用英文半角字符：发现全角 '，'，请切换到半角字符"
    );
    assert_eq!(
        error.message_en,
        "please use ASCII half-width characters: found full-width '，'; switch to half-width characters"
    );
    assert_eq!(error.span.start_line, 1);
    assert_eq!(error.span.start_col, 2);
    assert_eq!(error.span.end_col, 3);

    // 错误恢复后 y 仍是合法标识符
    assert_eq!(
        tokens.iter().map(|t| t.kind.clone()).collect::<Vec<_>>(),
        vec![ident("x"), ident("y"), TokenKind::Eof]
    );
}

#[test]
fn fullwidth_punctuation_is_allowed_inside_string_literal() {
    // 字符串内容可以包含全角标点，不能误报全角错误
    assert_tokens(
        "\"你好，世界！\"",
        &[string("你好，世界！"), TokenKind::Eof],
    );
    // 全角引号不能作为字符串定界符
    let (_, errors) = tokenize("＂你好＂", 0);
    assert_eq!(errors.len(), 2, "两个全角引号各报一次错");
}

// ----------------------------------------------------------------------
// 四、整数字面量
// ----------------------------------------------------------------------

#[test]
fn integer_literals_decimal_hex_binary_octal_with_underscores() {
    assert_tokens(
        "0 123 1_000_000 1__0 007",
        &[
            TokenKind::IntLit(0),
            TokenKind::IntLit(123),
            TokenKind::IntLit(1_000_000),
            TokenKind::IntLit(10),
            TokenKind::IntLit(7),
            TokenKind::Eof,
        ],
    );

    assert_tokens(
        "0x1F 0xFF_FF 0X1f 0b1010 0b10_10 0B11 0o777 0o7_7_7 0O10 0x1_F",
        &[
            TokenKind::IntLit(0x1F),
            TokenKind::IntLit(0xFF_FF),
            TokenKind::IntLit(0x1F),
            TokenKind::IntLit(0b1010),
            TokenKind::IntLit(0b10_10),
            TokenKind::IntLit(0b11),
            TokenKind::IntLit(0o777),
            TokenKind::IntLit(0o7_7_7),
            TokenKind::IntLit(0o10),
            TokenKind::IntLit(0x1F),
            TokenKind::Eof,
        ],
    );

    assert_tokens(
        "9223372036854775807",
        &[TokenKind::IntLit(i64::MAX), TokenKind::Eof],
    );
}

#[test]
fn malformed_integer_literals_are_rejected() {
    let bad = [
        "1_",
        "0x",
        "0x_FF",
        "0b2",
        "0o8",
        "123abc",
        "0b1_",
        "0xG",
        "0o7__",
        "0b102",
        "0x10000000000000000",
        "0xFFFFFFFFFFFFFFFF",
        "9223372036854775808",
        "0x__1",
    ];

    for source in bad {
        let (tokens, errors) = tokenize(source, 0);
        assert!(!errors.is_empty(), "非法整数 {source:?} 必须报错");
        assert!(
            tokens
                .iter()
                .all(|t| !matches!(t.kind, TokenKind::IntLit(_))),
            "非法整数 {source:?} 不应产出 IntLit: {tokens:?}"
        );
    }

    // 错误消息检查
    let (_, errors) = tokenize("1_", 0);
    assert!(
        errors[0].message_zh.contains("下划线"),
        "{}",
        errors[0].message_zh
    );

    let (_, errors) = tokenize("0x", 0);
    assert!(
        errors[0].message_zh.contains("十六进制"),
        "{}",
        errors[0].message_zh
    );
    assert!(
        errors[0].message_zh.contains("至少"),
        "{}",
        errors[0].message_zh
    );

    let (_, errors) = tokenize("123abc", 0);
    assert!(
        errors[0].message_zh.contains("后缀"),
        "{}",
        errors[0].message_zh
    );

    let (_, errors) = tokenize("9223372036854775808", 0);
    assert!(
        errors[0].message_zh.contains("超出"),
        "{}",
        errors[0].message_zh
    );
}

// ----------------------------------------------------------------------
// 五、浮点字面量
// ----------------------------------------------------------------------

#[test]
#[allow(clippy::approx_constant)] // 测试要求覆盖 3.14 这个字面量
fn float_literals_decimal_and_scientific_notation() {
    assert_tokens(
        "3.14 0.5 1.0 1e10 1.5e-3 2E+5 1.5e+3 1_0.2_5 6.02E23 0.0",
        &[
            TokenKind::FloatLit(3.14),
            TokenKind::FloatLit(0.5),
            TokenKind::FloatLit(1.0),
            TokenKind::FloatLit(1e10),
            TokenKind::FloatLit(1.5e-3),
            TokenKind::FloatLit(2e5),
            TokenKind::FloatLit(1.5e3),
            TokenKind::FloatLit(10.25),
            TokenKind::FloatLit(6.02e23),
            TokenKind::FloatLit(0.0),
            TokenKind::Eof,
        ],
    );
}

#[test]
fn malformed_float_literals_are_rejected() {
    let bad = [
        "3.", "3. ", ".5", ".5e3", "1e", "1e+", "1E-x", "1e_5", "1.0_", "1_.0", "1.5x", "3.foo",
        "1.0e5_", "1_.", "1e999", "1._0",
    ];

    for source in bad {
        let (tokens, errors) = tokenize(source, 0);
        assert!(!errors.is_empty(), "非法浮点 {source:?} 必须报错");
        assert!(
            tokens
                .iter()
                .all(|t| !matches!(t.kind, TokenKind::FloatLit(_))),
            "非法浮点 {source:?} 不应产出 FloatLit: {tokens:?}"
        );
    }

    // 3. 的报错消息：缺少小数部分，期望 3.0
    let (_, errors) = tokenize("3.", 0);
    assert!(
        errors[0].message_zh.contains("浮点字面量缺少小数部分"),
        "{}",
        errors[0].message_zh
    );
    assert!(
        errors[0].message_zh.contains("3.0"),
        "{}",
        errors[0].message_zh
    );
    assert!(
        errors[0].message_zh.contains("3."),
        "{}",
        errors[0].message_zh
    );
    assert!(
        errors[0].message_en.contains("fractional part"),
        "{}",
        errors[0].message_en
    );

    // .5 的报错消息：缺少整数部分
    let (_, errors) = tokenize(".5", 0);
    assert!(
        errors[0].message_zh.contains("浮点字面量缺少整数部分"),
        "{}",
        errors[0].message_zh
    );
    assert!(
        errors[0].message_zh.contains("0.5"),
        "{}",
        errors[0].message_zh
    );

    // 指数部分缺少数字
    let (_, errors) = tokenize("1e", 0);
    assert!(
        errors[0].message_zh.contains("指数"),
        "{}",
        errors[0].message_zh
    );

    // 浮点溢出
    let (_, errors) = tokenize("1e999", 0);
    assert!(
        errors[0].message_zh.contains("超出"),
        "{}",
        errors[0].message_zh
    );
}

#[test]
fn dot_still_works_as_member_access_after_fixing_numbers() {
    // 3. 报错，但合法的成员访问仍应为 Dot + Ident
    let (tokens, errors) = tokenize("x.method", 0);
    assert!(errors.is_empty());
    assert_eq!(
        tokens.iter().map(|t| t.kind.clone()).collect::<Vec<_>>(),
        vec![ident("x"), TokenKind::Dot, ident("method"), TokenKind::Eof]
    );
}

// ----------------------------------------------------------------------
// 六、字符串字面量
// ----------------------------------------------------------------------

#[test]
fn string_literals_and_escapes() {
    assert_tokens("\"\"", &[string(""), TokenKind::Eof]);
    assert_tokens("\"hello\"", &[string("hello"), TokenKind::Eof]);
    assert_tokens("\"你好，世界\"", &[string("你好，世界"), TokenKind::Eof]);
    assert_tokens(
        r#""a\nb\t\r\\\"\'\0""#,
        &[string("a\nb\t\r\\\"'\0"), TokenKind::Eof],
    );
    assert_tokens(r#""\u{4F60}\u{1f600}""#, &[string("你😀"), TokenKind::Eof]);
    assert_tokens("\"abc 123 {}\"", &[string("abc 123 {}"), TokenKind::Eof]);
}

#[test]
fn unterminated_string_literal_is_rejected() {
    // 到行尾未闭合：报错后下一行的代码仍可继续扫描
    let (tokens, errors) = tokenize("\"abc\n定义 x", 0);
    assert_eq!(errors.len(), 1);
    assert!(
        errors[0].message_zh.contains("字符串字面量未闭合"),
        "{}",
        errors[0].message_zh
    );
    assert!(
        errors[0].message_zh.contains("期望 '\"'"),
        "{}",
        errors[0].message_zh
    );
    assert!(
        errors[0].message_en.contains("unterminated string literal"),
        "{}",
        errors[0].message_en
    );
    assert_eq!(
        tokens.iter().map(|t| t.kind.clone()).collect::<Vec<_>>(),
        vec![TokenKind::Let, ident("x"), TokenKind::Eof]
    );

    // EOF 未闭合
    let (tokens, errors) = tokenize("\"abc", 0);
    assert_eq!(errors.len(), 1);
    assert!(tokens.iter().all(|t| t.kind == TokenKind::Eof));

    // 只有开引号
    let (_, errors) = tokenize("\"", 0);
    assert_eq!(errors.len(), 1);

    // 反斜杠后直接换行，同样视为未闭合
    let (tokens, errors) = tokenize("\"abc\\\ndef", 0);
    assert_eq!(errors.len(), 1);
    assert!(errors[0].message_zh.contains("未闭合"));
    assert_eq!(
        tokens.iter().map(|t| t.kind.clone()).collect::<Vec<_>>(),
        vec![ident("def"), TokenKind::Eof]
    );
}

#[test]
fn invalid_string_escapes_are_rejected() {
    let bad = [
        r#""\q""#,
        r#""\u{}""#,
        r#""\u{1234567}""#,
        r#""\u{110000}""#,
        r#""\u{D800}""#,
        r#""\u{12""#,
        r#""\u{""#,
        r#""\u1234""#,
        r#""\x""#,
        r#""abc\zdef""#,
    ];

    for source in bad {
        let (tokens, errors) = tokenize(source, 0);
        assert!(!errors.is_empty(), "非法转义 {source:?} 必须报错");
        assert!(
            tokens
                .iter()
                .all(|t| !matches!(t.kind, TokenKind::StringLit(_))),
            "含非法转义的 {source:?} 不应产出 StringLit: {tokens:?}"
        );
    }

    let (_, errors) = tokenize(r#""\q""#, 0);
    assert!(
        errors[0].message_zh.contains("无效的转义序列"),
        "{}",
        errors[0].message_zh
    );
    assert!(
        errors[0].message_zh.contains(r"\q"),
        "{}",
        errors[0].message_zh
    );

    let (_, errors) = tokenize(r#""\u{}""#, 0);
    assert!(
        errors[0].message_zh.contains("Unicode"),
        "{}",
        errors[0].message_zh
    );
}

// ----------------------------------------------------------------------
// 七、字符字面量
// ----------------------------------------------------------------------

#[test]
fn char_literals_single_scalar_and_escapes() {
    assert_tokens("'a'", &[TokenKind::CharLit('a'), TokenKind::Eof]);
    assert_tokens("'你'", &[TokenKind::CharLit('你'), TokenKind::Eof]);
    assert_tokens("'😀'", &[TokenKind::CharLit('😀'), TokenKind::Eof]);
    assert_tokens("'\"'", &[TokenKind::CharLit('"'), TokenKind::Eof]);
    assert_tokens(r"'\n'", &[TokenKind::CharLit('\n'), TokenKind::Eof]);
    assert_tokens(r"'\t'", &[TokenKind::CharLit('\t'), TokenKind::Eof]);
    assert_tokens(r"'\r'", &[TokenKind::CharLit('\r'), TokenKind::Eof]);
    assert_tokens(r"'\0'", &[TokenKind::CharLit('\0'), TokenKind::Eof]);
    assert_tokens(r"'\\'", &[TokenKind::CharLit('\\'), TokenKind::Eof]);
    assert_tokens(r"'\''", &[TokenKind::CharLit('\''), TokenKind::Eof]);
    assert_tokens(r"'\u{4F60}'", &[TokenKind::CharLit('你'), TokenKind::Eof]);
}

#[test]
fn malformed_char_literals_are_rejected() {
    let bad = [
        "''",
        "'ab'",
        "'a",
        "'你",
        r"'\q'",
        r"'\u{}'",
        r"'\u{110000}'",
        "'ab",
        r"'\n",
        r"'\u{12'",
        r"'\'",
        "'a\nb'",
    ];

    for source in bad {
        let (tokens, errors) = tokenize(source, 0);
        assert!(!errors.is_empty(), "非法字符字面量 {source:?} 必须报错");
        assert!(
            tokens
                .iter()
                .all(|t| !matches!(t.kind, TokenKind::CharLit(_))),
            "非法字符字面量 {source:?} 不应产出 CharLit: {tokens:?}"
        );
    }

    let (_, errors) = tokenize("''", 0);
    assert!(
        errors[0].message_zh.contains("空字符字面量"),
        "{}",
        errors[0].message_zh
    );

    let (_, errors) = tokenize("'ab'", 0);
    assert!(
        errors[0].message_zh.contains("单个字符"),
        "{}",
        errors[0].message_zh
    );

    let (_, errors) = tokenize("'a", 0);
    assert!(
        errors[0].message_zh.contains("未闭合"),
        "{}",
        errors[0].message_zh
    );

    let (_, errors) = tokenize(r"'\q'", 0);
    assert!(
        errors[0].message_zh.contains("无效的转义序列"),
        "{}",
        errors[0].message_zh
    );
}

// ----------------------------------------------------------------------
// 八、符号与运算符最长匹配
// ----------------------------------------------------------------------

#[test]
fn all_punctuation_and_operators_tokenize_correctly() {
    let source = "== != <= >= -> => :: <<% << >> +% +| -% -| *% *| \
                  < > = ! & | ^ + - * / % ( ) { } [ ] , ; : . ? && ||";
    assert_tokens(
        source,
        &[
            TokenKind::EqEq,
            TokenKind::Ne,
            TokenKind::Le,
            TokenKind::Ge,
            TokenKind::Arrow,
            TokenKind::FatArrow,
            TokenKind::ColonColon,
            TokenKind::ShlPercent,
            TokenKind::Shl,
            TokenKind::Shr,
            TokenKind::PlusPercent,
            TokenKind::PlusPipe,
            TokenKind::MinusPercent,
            TokenKind::MinusPipe,
            TokenKind::StarPercent,
            TokenKind::StarPipe,
            TokenKind::Lt,
            TokenKind::Gt,
            TokenKind::Eq,
            TokenKind::Bang,
            TokenKind::Amp,
            TokenKind::Pipe,
            TokenKind::Caret,
            TokenKind::Plus,
            TokenKind::Minus,
            TokenKind::Star,
            TokenKind::Slash,
            TokenKind::Percent,
            TokenKind::LParen,
            TokenKind::RParen,
            TokenKind::LBrace,
            TokenKind::RBrace,
            TokenKind::LBracket,
            TokenKind::RBracket,
            TokenKind::Comma,
            TokenKind::Semi,
            TokenKind::Colon,
            TokenKind::Dot,
            TokenKind::Question,
            TokenKind::AmpAmp,
            TokenKind::PipePipe,
            TokenKind::Eof,
        ],
    );
}

#[test]
fn operators_use_longest_match_without_spaces() {
    assert_tokens("====", &[TokenKind::EqEq, TokenKind::EqEq, TokenKind::Eof]);
    assert_tokens("<=>", &[TokenKind::Le, TokenKind::Gt, TokenKind::Eof]);
    assert_tokens(
        "<>==",
        &[TokenKind::Lt, TokenKind::Ge, TokenKind::Eq, TokenKind::Eof],
    );
    assert_tokens(
        "<<%<<",
        &[TokenKind::ShlPercent, TokenKind::Shl, TokenKind::Eof],
    );
    assert_tokens("<<<", &[TokenKind::Shl, TokenKind::Lt, TokenKind::Eof]);
    assert_tokens(">>>", &[TokenKind::Shr, TokenKind::Gt, TokenKind::Eof]);
    assert_tokens(">>=", &[TokenKind::Shr, TokenKind::Eq, TokenKind::Eof]);
    assert_tokens(
        ":::",
        &[TokenKind::ColonColon, TokenKind::Colon, TokenKind::Eof],
    );
    assert_tokens(
        "::: ::",
        &[
            TokenKind::ColonColon,
            TokenKind::Colon,
            TokenKind::ColonColon,
            TokenKind::Eof,
        ],
    );
    assert_tokens(
        "<!--",
        &[
            TokenKind::Lt,
            TokenKind::Bang,
            TokenKind::Minus,
            TokenKind::Minus,
            TokenKind::Eof,
        ],
    );
    assert_tokens("->>=", &[TokenKind::Arrow, TokenKind::Ge, TokenKind::Eof]);
    assert_tokens("=>>", &[TokenKind::FatArrow, TokenKind::Gt, TokenKind::Eof]);
    assert_tokens(
        "++%+|",
        &[
            TokenKind::Plus,
            TokenKind::PlusPercent,
            TokenKind::PlusPipe,
            TokenKind::Eof,
        ],
    );
    assert_tokens(
        "--%-|",
        &[
            TokenKind::Minus,
            TokenKind::MinusPercent,
            TokenKind::MinusPipe,
            TokenKind::Eof,
        ],
    );
    assert_tokens(
        "**%*|",
        &[
            TokenKind::Star,
            TokenKind::StarPercent,
            TokenKind::StarPipe,
            TokenKind::Eof,
        ],
    );
    assert_tokens("!=!", &[TokenKind::Ne, TokenKind::Bang, TokenKind::Eof]);
    assert_tokens("<<%", &[TokenKind::ShlPercent, TokenKind::Eof]);
    assert_tokens(
        "<<%<<%",
        &[TokenKind::ShlPercent, TokenKind::ShlPercent, TokenKind::Eof],
    );
}

#[test]
fn unknown_ascii_and_other_chars_are_rejected_with_recovery() {
    let (tokens, errors) = tokenize("a @ b $ c", 0);
    assert_eq!(errors.len(), 2);
    assert!(
        errors[0].message_zh.contains("无法识别"),
        "{}",
        errors[0].message_zh
    );
    assert_eq!(
        tokens.iter().map(|t| t.kind.clone()).collect::<Vec<_>>(),
        vec![ident("a"), ident("b"), ident("c"), TokenKind::Eof]
    );
}

// ----------------------------------------------------------------------
// 九、注释
// ----------------------------------------------------------------------

#[test]
fn line_and_block_comments_are_skipped() {
    let source = "\
// 单行注释 你好，世界 “全角内容不报错”
let x = 1; /* 块注释
第二行 ，； */ return x; /// 文档注释
//! 内部文档注释
x";
    assert_tokens(
        source,
        &[
            TokenKind::Let,
            ident("x"),
            TokenKind::Eq,
            TokenKind::IntLit(1),
            TokenKind::Semi,
            TokenKind::Return,
            ident("x"),
            TokenKind::Semi,
            ident("x"),
            TokenKind::Eof,
        ],
    );
}

#[test]
fn comments_only_and_doc_comments_are_skipped() {
    assert_tokens("// 只有行注释", &[TokenKind::Eof]);
    assert_tokens("/* 只有块注释 */", &[TokenKind::Eof]);
    assert_tokens("/**/", &[TokenKind::Eof]);
    assert_tokens(
        "/// 文档注释\n//! 内部文档注释\nx",
        &[ident("x"), TokenKind::Eof],
    );
    // 除号仍应正常识别
    assert_tokens(
        "a / b",
        &[ident("a"), TokenKind::Slash, ident("b"), TokenKind::Eof],
    );
}

#[test]
fn block_comments_are_not_nested() {
    // 遇到第一个 */ 即结束，后面的 x 是普通标识符
    assert_tokens("/* /* 内层 */ x", &[ident("x"), TokenKind::Eof]);

    // 第一个 */ 之后的 */ 只是 Star 与 Slash
    assert_tokens(
        "/* /* */ */ x",
        &[
            TokenKind::Star,
            TokenKind::Slash,
            ident("x"),
            TokenKind::Eof,
        ],
    );
}

#[test]
fn unterminated_block_comment_is_rejected() {
    let (tokens, errors) = tokenize("/* 未闭合\n x", 0);
    assert_eq!(errors.len(), 1);
    assert!(
        errors[0].message_zh.contains("块注释未闭合"),
        "{}",
        errors[0].message_zh
    );
    assert_eq!(
        tokens.iter().map(|t| t.kind.clone()).collect::<Vec<_>>(),
        vec![TokenKind::Eof]
    );

    // /*/ 不是闭合的块注释，因为开头的 / 后没有紧跟 *
    let (_, errors) = tokenize("/*/", 0);
    assert_eq!(errors.len(), 1);
}

// ----------------------------------------------------------------------
// 十、Span 与行列
// ----------------------------------------------------------------------

#[test]
fn span_tracks_byte_offsets_lines_and_unicode_columns() {
    // 第 1 行：定义 名字 = "你好";
    // 第 2 行：  返回 名字;
    let source = "定义 名字 = \"你好\";\n  返回 名字;";
    let (tokens, errors) = tokenize(source, 7);
    assert!(errors.is_empty(), "不应有错误: {errors:?}");

    assert_eq!(
        tokens.iter().map(|t| t.kind.clone()).collect::<Vec<_>>(),
        vec![
            TokenKind::Let,
            ident("名字"),
            TokenKind::Eq,
            string("你好"),
            TokenKind::Semi,
            TokenKind::Return,
            ident("名字"),
            TokenKind::Semi,
            TokenKind::Eof,
        ]
    );

    // file_id 应透传到每个 Token
    assert!(tokens.iter().all(|t| t.span.file_id == 7));

    // “定义”：字节 0..6，第 1 行第 1..3 列（两个汉字各占 3 字节但只算 1 列）
    assert_eq!(tokens[0].span, Span::new(7, 0, 6, 1, 1, 1, 3));
    // “名字”：字节 7..13，第 1 行第 4..6 列
    assert_eq!(tokens[1].span, Span::new(7, 7, 13, 1, 4, 1, 6));
    // “=”：字节 14..15，第 1 行第 7..8 列
    assert_eq!(tokens[2].span, Span::new(7, 14, 15, 1, 7, 1, 8));
    // “"你好"”：字节 16..24，第 1 行第 9..13 列
    assert_eq!(tokens[3].span, Span::new(7, 16, 24, 1, 9, 1, 13));
    // “;”：字节 24..25，第 1 行第 13..14 列
    assert_eq!(tokens[4].span, Span::new(7, 24, 25, 1, 13, 1, 14));
    // “返回”：字节 28..34，第 2 行第 3..5 列（行首两个空格）
    assert_eq!(tokens[5].span, Span::new(7, 28, 34, 2, 3, 2, 5));
    // 第二个“名字”：字节 35..41，第 2 行第 6..8 列
    assert_eq!(tokens[6].span, Span::new(7, 35, 41, 2, 6, 2, 8));
    // 第二个“;”：字节 41..42，第 2 行第 8..9 列
    assert_eq!(tokens[7].span, Span::new(7, 41, 42, 2, 8, 2, 9));
    // Eof：空区间，位于字节 42，第 2 行第 9 列
    assert_eq!(tokens[8].span, Span::new(7, 42, 42, 2, 9, 2, 9));
    assert!(tokens[8].span.is_empty());
}

#[test]
fn span_handles_crlf_lf_and_cr_line_endings() {
    // a\r\nb\rc：CRLF 整体算一次换行，单独 CR 也算一次换行
    let (tokens, errors) = tokenize("a\r\nb\rc", 0);
    assert!(errors.is_empty());
    assert_eq!(
        tokens.iter().map(|t| t.kind.clone()).collect::<Vec<_>>(),
        vec![ident("a"), ident("b"), ident("c"), TokenKind::Eof]
    );
    assert_eq!(tokens[0].span, Span::new(0, 0, 1, 1, 1, 1, 2));
    assert_eq!(tokens[1].span, Span::new(0, 3, 4, 2, 1, 2, 2));
    assert_eq!(tokens[2].span, Span::new(0, 5, 6, 3, 1, 3, 2));
    assert_eq!(tokens[3].span, Span::new(0, 6, 6, 3, 2, 3, 2));
}

#[test]
fn span_is_unaffected_by_whitespace_and_comments() {
    // 块注释内的换行应推进行号
    let (tokens, errors) = tokenize("/*\n*/\nx", 0);
    assert!(errors.is_empty());
    assert_eq!(tokens[0].kind, ident("x"));
    // 字节：/ * \n * / \n x => x 位于字节 6，第 3 行第 1 列
    assert_eq!(tokens[0].span, Span::new(0, 6, 7, 3, 1, 3, 2));

    // 空源码的 Eof Span
    let tokens = lex_ok("");
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].kind, TokenKind::Eof);
    assert_eq!(tokens[0].span, Span::new(0, 0, 0, 1, 1, 1, 1));
}

#[test]
fn lexer_struct_can_be_reused_via_public_api() {
    // 直接使用 Lexer::new + tokenize（而非辅助函数）
    let mut lexer = Lexer::new("定义 x = 1;", 0);
    let (tokens, errors) = lexer.tokenize();
    assert!(errors.is_empty());
    assert_eq!(
        tokens.iter().map(|t| t.kind.clone()).collect::<Vec<_>>(),
        vec![
            TokenKind::Let,
            ident("x"),
            TokenKind::Eq,
            TokenKind::IntLit(1),
            TokenKind::Semi,
            TokenKind::Eof
        ]
    );
    // 第二次调用仍能安全返回（游标在 EOF）
    let (tokens, errors) = lexer.tokenize();
    assert!(errors.is_empty());
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].kind, TokenKind::Eof);
}

// ----------------------------------------------------------------------
// 十一、错误恢复与错误类型
// ----------------------------------------------------------------------

#[test]
fn lexer_recovers_after_errors_and_collects_multiple_errors() {
    // 依次包含：非法浮点 3.、全角分号 ；
    let source = "定义 x = 3. + 1; 常量 y =； 2;";
    let (tokens, errors) = tokenize(source, 0);

    assert_eq!(errors.len(), 2, "应收集到两个错误: {errors:?}");
    assert!(
        errors[0].message_zh.contains("缺少小数部分"),
        "{}",
        errors[0].message_zh
    );
    assert!(
        errors[1].message_zh.contains("全角 '；'"),
        "{}",
        errors[1].message_zh
    );

    // 出错后其余 Token 仍应完整扫描出来
    assert_eq!(
        tokens.iter().map(|t| t.kind.clone()).collect::<Vec<_>>(),
        vec![
            TokenKind::Let,
            ident("x"),
            TokenKind::Eq,
            TokenKind::Plus,
            TokenKind::IntLit(1),
            TokenKind::Semi,
            TokenKind::Const,
            ident("y"),
            TokenKind::Eq,
            TokenKind::IntLit(2),
            TokenKind::Semi,
            TokenKind::Eof,
        ]
    );
}

#[test]
fn lexer_recovers_after_multiple_kinds_of_errors() {
    // 1_（数字尾下划线）、@（未知字符）
    let (tokens, errors) = tokenize("1_ + @ 2", 0);
    assert_eq!(errors.len(), 2);
    assert_eq!(
        tokens.iter().map(|t| t.kind.clone()).collect::<Vec<_>>(),
        vec![TokenKind::Plus, TokenKind::IntLit(2), TokenKind::Eof]
    );

    // 全角逗号与分号把标识符隔开，错误后仍能扫描出 a、b
    let (tokens, errors) = tokenize("定义 a，b；", 0);
    assert_eq!(errors.len(), 2);
    assert_eq!(
        tokens.iter().map(|t| t.kind.clone()).collect::<Vec<_>>(),
        vec![TokenKind::Let, ident("a"), ident("b"), TokenKind::Eof]
    );
}

#[test]
fn lex_error_implements_display_and_error_traits() {
    fn assert_error_trait<E: std::error::Error + Send + Sync + 'static>() {}
    assert_error_trait::<LexError>();

    let (_, errors) = tokenize("3.", 0);
    let error = &errors[0];

    // Display 输出应包含位置、中文消息与英文消息
    let shown = error.to_string();
    let expected_prefix = format!("{}:{}", error.span.start_line, error.span.start_col);
    assert!(shown.starts_with(&expected_prefix), "{shown}");
    assert!(shown.contains(&error.message_zh), "{shown}");
    assert!(shown.contains(&error.message_en), "{shown}");

    // LexError::new 可公开构造，字段齐全
    let span = Span::new(1, 2, 3, 1, 3, 1, 4);
    let custom = LexError::new("中文消息", "English message", span);
    assert_eq!(custom.message_zh, "中文消息");
    assert_eq!(custom.message_en, "English message");
    assert_eq!(custom.span, span);
}

// ----------------------------------------------------------------------
// 十二、验收样例：完整源码集成验证
// ----------------------------------------------------------------------

#[test]
fn integration_fixture_produces_expected_token_sequence() {
    // 任务书第 5 节的验收源码（打印! 中“打印”是标识符，! 是独立 Token）
    let source = "\
函数 主() -> 整数 {
    打印!(\"你好，世界\");
    定义 x = 1 + 2 * 3;
    打印!(\"x = {}\", x);
    返回 0;
}
";

    let expected = vec![
        TokenKind::Func,
        ident("主"),
        TokenKind::LParen,
        TokenKind::RParen,
        TokenKind::Arrow,
        ident("整数"),
        TokenKind::LBrace,
        ident("打印"),
        TokenKind::Bang,
        TokenKind::LParen,
        string("你好，世界"),
        TokenKind::RParen,
        TokenKind::Semi,
        TokenKind::Let,
        ident("x"),
        TokenKind::Eq,
        TokenKind::IntLit(1),
        TokenKind::Plus,
        TokenKind::IntLit(2),
        TokenKind::Star,
        TokenKind::IntLit(3),
        TokenKind::Semi,
        ident("打印"),
        TokenKind::Bang,
        TokenKind::LParen,
        string("x = {}"),
        TokenKind::Comma,
        ident("x"),
        TokenKind::RParen,
        TokenKind::Semi,
        TokenKind::Return,
        TokenKind::IntLit(0),
        TokenKind::Semi,
        TokenKind::RBrace,
        TokenKind::Eof,
    ];

    let (tokens, errors) = tokenize(source, 0);
    assert!(errors.is_empty(), "验收源码不应产生错误: {errors:?}");

    let actual: Vec<TokenKind> = tokens.iter().map(|t| t.kind.clone()).collect();

    // 打印实际 Token 序列，便于 `cargo test -- --nocapture` 查看验收输出
    println!("集成验收 Token 序列: {actual:#?}");

    assert_eq!(actual, expected);

    // 附带检查几处关键 Span：行号从 1 开始，中文列按字符计数
    assert_eq!(tokens[0].span, Span::new(0, 0, 6, 1, 1, 1, 3)); // 函数
    assert_eq!(tokens[1].span, Span::new(0, 7, 10, 1, 4, 1, 5)); // 主
    assert_eq!(tokens[5].span, Span::new(0, 16, 22, 1, 11, 1, 13)); // 整数
    assert_eq!(tokens[6].span, Span::new(0, 23, 24, 1, 14, 1, 15)); // {
    assert_eq!(tokens[7].span, Span::new(0, 29, 35, 2, 5, 2, 7)); // 第 2 行的“打印”
    assert_eq!(tokens[10].span, Span::new(0, 37, 54, 2, 9, 2, 16)); // "你好，世界"
    assert_eq!(tokens[33].kind, TokenKind::RBrace);
    assert_eq!(tokens[33].span, Span::new(0, 123, 124, 6, 1, 6, 2)); // 第 6 行的 }
    assert_eq!(tokens[34].kind, TokenKind::Eof);
    assert_eq!(tokens[34].span, Span::new(0, 125, 125, 7, 1, 7, 1)); // 末尾 Eof
}
