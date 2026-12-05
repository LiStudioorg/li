//! 李语言词法分析器
//!
//! 输入为 [`li_source::SourceMap`]，内部先经过
//! [`li_source::normalize_fullwidth`] 做全角→半角归一化，再执行词法扫描。
//! 词法单元的 [`Span`] 始终指向**原始输入**的字节区间（全角字符多字节宽度通过
//! 偏移映射表还原），因此诊断信息可以直接用来定位原始源文件。
//!
//! 由于全角→半角归一化是“逐字符 1:1”替换，归一化后的字节偏移与原始字节偏移
//! 之间可以建立映射表，Token 出炉后统一把 Span 翻译回原始偏移。

/// 词法单元种类；中文关键字与 ASCII 别名归一为同一种类
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    /// 函数关键字：`函数` / `fn`
    Fn,
    /// 返回关键字：`返回` / `return`
    Return,
    /// 整数类型关键字：`整数` / `int`
    IntType,
    /// 标识符（支持中文、英文字母、下划线开头，后接英文字母/数字/下划线/中文）
    Ident,
    /// 整数常量（M1 仅支持非负整数字面量）
    IntLiteral,
    /// 箭头 `->`
    Arrow,
    /// 左括号 `(`
    LParen,
    /// 右括号 `)`
    RParen,
    /// 左花括号 `{`
    LBrace,
    /// 右花括号 `}`
    RBrace,
    /// 文件结束
    Eof,
    /// 非法字符（继续向后扫描，不 panic）
    Error,
}

/// 词法单元，携带种类与源码区间（原始输入的字节偏移）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: li_source::Span,
}

/// 归一化后字节偏移 → 原始输入字节偏移 的映射表
///
/// 归一化是逐字符 1:1 的，因此可以按字符对齐两份文本建立映射，
/// 长度为 `normalized.len() + 1`，最后一个元素是原始文本总长度。
fn build_offset_map(original: &str, normalized: &str) -> Vec<usize> {
    let orig_chars: Vec<(usize, char)> = original.char_indices().collect();
    let norm_chars: Vec<(usize, char)> = normalized.char_indices().collect();
    let mut map = Vec::with_capacity(normalized.len() + 1);
    if orig_chars.len() != norm_chars.len() {
        // 防御性回退：逐字符一一对应的前提不成立时，退化为按字节钳制映射
        for i in 0..normalized.len() {
            map.push(i.min(original.len()));
        }
        map.push(original.len());
        return map;
    }
    for (i, &(n_off, _)) in norm_chars.iter().enumerate() {
        let n_end = norm_chars.get(i + 1).map(|&(o, _)| o).unwrap_or(normalized.len());
        let orig_off = orig_chars[i].0;
        for _ in n_off..n_end {
            map.push(orig_off);
        }
    }
    map.push(original.len());
    map
}

/// 判断字符是否为标识符起始字符（中文 / 英文字母 / 下划线）
fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_ascii_alphabetic() || is_cjk(c)
}

/// 判断字符是否为标识符继续字符（含数字）
fn is_ident_continue(c: char) -> bool {
    is_ident_start(c) || c.is_ascii_digit()
}

/// 常见中日韩统一表意文字区段
fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x4E00..=0x9FFF   // CJK 统一表意文字
        | 0x3400..=0x4DBF // CJK 扩展 A
        | 0xF900..=0xFAFF // CJK 兼容表意文字
    )
}

/// 关键字表：最长匹配由扫描时的贪婪切分天然保证
fn keyword_kind(text: &str) -> Option<TokenKind> {
    match text {
        "函数" | "fn" => Some(TokenKind::Fn),
        "返回" | "return" => Some(TokenKind::Return),
        "整数" | "int" => Some(TokenKind::IntType),
        _ => None,
    }
}

/// 对源码执行词法分析
pub fn lex(source: &li_source::SourceMap) -> Vec<Token> {
    let original = source.text();
    let normalized = li_source::normalize_fullwidth(original);
    let offset_map = build_offset_map(original, &normalized);
    // 把归一化文本的 [start, end) 字节区间换算回原始区间
    let to_span = |start: usize, end: usize| li_source::Span {
        start: offset_map[start],
        end: offset_map[end],
    };

    let chars: Vec<(usize, char)> = normalized.char_indices().collect();
    let norm_len = normalized.len();
    let mut tokens = Vec::new();
    let mut i = 0usize;

    while i < chars.len() {
        let (start, ch) = chars[i];
        match ch {
            // 空白字符：跳过（空格、换行、回车、制表符）
            ' ' | '\n' | '\r' | '\t' => {
                i += 1;
            }
            // 单行注释：`//` 到行尾，内部不再处理全角
            '/' if chars.get(i + 1).map(|&(_, c)| c) == Some('/') => {
                i += 2;
                while i < chars.len() && chars[i].1 != '\n' {
                    i += 1;
                }
            }
            // 箭头 ->
            '-' if chars.get(i + 1).map(|&(_, c)| c) == Some('>') => {
                let end = chars[i + 1].0 + '>'.len_utf8();
                tokens.push(Token { kind: TokenKind::Arrow, span: to_span(start, end) });
                i += 2;
            }
            // 单字符符号
            '(' => {
                tokens.push(Token { kind: TokenKind::LParen, span: to_span(start, start + 1) });
                i += 1;
            }
            ')' => {
                tokens.push(Token { kind: TokenKind::RParen, span: to_span(start, start + 1) });
                i += 1;
            }
            '{' => {
                tokens.push(Token { kind: TokenKind::LBrace, span: to_span(start, start + 1) });
                i += 1;
            }
            '}' => {
                tokens.push(Token { kind: TokenKind::RBrace, span: to_span(start, start + 1) });
                i += 1;
            }
            // 整数字面量：仅 ASCII 非负整数；前导 0 仅给出警告，照常解析
            c if c.is_ascii_digit() => {
                let mut end = start;
                let mut j = i;
                let mut text = String::new();
                while j < chars.len() && chars[j].1.is_ascii_digit() {
                    text.push(chars[j].1);
                    end = chars[j].0 + 1;
                    j += 1;
                }
                if text.len() > 1 && text.starts_with('0') {
                    // M1 尚无诊断通道，先以标准错误输出警告并继续解析
                    eprintln!("警告: 整数常量 `{text}` 带有前导零");
                }
                tokens.push(Token { kind: TokenKind::IntLiteral, span: to_span(start, end) });
                i = j;
            }
            // 标识符 / 关键字
            c if is_ident_start(c) => {
                let mut j = i;
                let mut text = String::new();
                let mut end = start;
                while j < chars.len() && is_ident_continue(chars[j].1) {
                    text.push(chars[j].1);
                    end = chars[j].0 + chars[j].1.len_utf8();
                    j += 1;
                }
                let kind = keyword_kind(&text).unwrap_or(TokenKind::Ident);
                tokens.push(Token { kind, span: to_span(start, end) });
                i = j;
            }
            // 无法识别的字符：生成 Error 词元并继续扫描
            _ => {
                let end = start + ch.len_utf8();
                tokens.push(Token { kind: TokenKind::Error, span: to_span(start, end) });
                i += 1;
            }
        }
    }

    // 文件结束标记
    tokens.push(Token {
        kind: TokenKind::Eof,
        span: to_span(norm_len, norm_len),
    });
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;
    use li_source::SourceMap;

    fn lex_kinds(src: &str) -> Vec<TokenKind> {
        lex(&SourceMap::new("测试.李", src.to_string()))
            .into_iter()
            .map(|t| t.kind)
            .collect()
    }

    #[test]
    fn 中文关键字与ASCII别名一致() {
        assert_eq!(
            lex_kinds("函数 fn 返回 return 整数 int"),
            vec![
                TokenKind::Fn,
                TokenKind::Fn,
                TokenKind::Return,
                TokenKind::Return,
                TokenKind::IntType,
                TokenKind::IntType,
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn 全角标点正确切分() {
        let kinds = lex_kinds("函数 主（）-> 整数 ｛ 返回 42 ｝");
        assert_eq!(
            kinds,
            vec![
                TokenKind::Fn,
                TokenKind::Ident,   // 主
                TokenKind::LParen,
                TokenKind::RParen,
                TokenKind::Arrow,
                TokenKind::IntType,
                TokenKind::LBrace,
                TokenKind::Return,
                TokenKind::IntLiteral, // 42
                TokenKind::RBrace,
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn 标识符支持中文() {
        let kinds = lex_kinds("设 变量 = 1");
        assert_eq!(
            kinds,
            vec![
                TokenKind::Ident, // 设
                TokenKind::Ident, // 变量
                TokenKind::Error, // = 暂未支持，按非法字符处理
                TokenKind::IntLiteral,
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn span指向原始输入且列号按字符计数() {
        let src = "甲 乙";
        let tokens = lex(&SourceMap::new("测试.李", src.to_string()));
        // 甲：字节 0..3；乙：字节 4..7
        assert_eq!(tokens[0].span, li_source::Span { start: 0, end: 3 });
        assert_eq!(tokens[1].span, li_source::Span { start: 4, end: 7 });
        let sm = SourceMap::new("测试.李", src.to_string());
        assert_eq!(sm.span_to_line_col(tokens[1].span), (1, 3));
    }

    #[test]
    fn 全角归一化后span仍对应原始字节() {
        // “（”原文占 3 字节，归一化后为 1 字节
        let src = "函数 主（）";
        let tokens = lex(&SourceMap::new("测试.李", src.to_string()));
        // 字节布局：函 0..3、数 3..6、空格 6、主 7..10、（ 10..13、） 13..16
        assert_eq!(tokens[1].span, li_source::Span { start: 7, end: 10 });
        assert_eq!(tokens[2].span, li_source::Span { start: 10, end: 13 });
        assert_eq!(tokens[3].span, li_source::Span { start: 13, end: 16 });
    }

    #[test]
    fn 整数字面量与前导零() {
        let kinds = lex_kinds("0 42 007");
        assert_eq!(
            kinds,
            vec![
                TokenKind::IntLiteral,
                TokenKind::IntLiteral,
                TokenKind::IntLiteral,
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn 非法字符生成Error并继续扫描() {
        let kinds = lex_kinds("@# $");
        assert_eq!(
            kinds,
            vec![
                TokenKind::Error,
                TokenKind::Error,
                TokenKind::Error,
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn 单行注释被跳过且注释内全角不影响词法() {
        let kinds = lex_kinds("1 // 注释，全角：保留\n2");
        assert_eq!(
            kinds,
            vec![TokenKind::IntLiteral, TokenKind::IntLiteral, TokenKind::Eof]
        );
    }

    #[test]
    fn 全角括号混合ASCII() {
        let tokens = lex(&SourceMap::new("t.李", "fn 主() -> 整数 { 返回 42 }".to_string()));
        let kinds: Vec<TokenKind> = tokens.iter().map(|t| t.kind).collect();
        assert_eq!(
            kinds,
            vec![
                TokenKind::Fn,
                TokenKind::Ident,
                TokenKind::LParen,
                TokenKind::RParen,
                TokenKind::Arrow,
                TokenKind::IntType,
                TokenKind::LBrace,
                TokenKind::Return,
                TokenKind::IntLiteral,
                TokenKind::RBrace,
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn 箭头必须是双字符() {
        let kinds = lex_kinds("-> -");
        assert_eq!(kinds, vec![TokenKind::Arrow, TokenKind::Error, TokenKind::Eof]);
    }
}
