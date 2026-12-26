//! 词法分析器实现。
//!
//! 手写词法分析器：最长匹配分词与错误恢复。

use crate::error::LexError;
use crate::span::Span;
use crate::token::{Token, TokenKind};

/// 词法分析器。
///
/// 扫描过程中记录字节偏移与 1-based 行列，为每个 Token 生成 [`Span`]。
/// 出错时记录 [`LexError`] 后恢复到安全点继续扫描，尽量一次报告多个错误。
#[derive(Debug, Clone)]
pub struct Lexer<'a> {
    /// 完整源码（生命周期内借用，不复制）。
    source: &'a str,
    /// 写入每个 Token 的 `Span` 的文件标识。
    file_id: u32,
    /// 当前字节偏移（始终位于字符边界）。
    pos: usize,
    /// 当前行号（1-based）。
    line: u32,
    /// 当前列号（1-based，按 Unicode 标量计数）。
    col: u32,
    /// 上一个 Token 是否结束了某个表达式（用于区分 `x.0` 与非法 `.5`）。
    prev_ends_expr: bool,
}

/// 扫描过程中的位置快照。
#[derive(Debug, Clone, Copy)]
struct Mark {
    /// 字节偏移。
    offset: usize,
    /// 行号（1-based）。
    line: u32,
    /// 列号（1-based，按 Unicode 标量计数）。
    col: u32,
}

/// 转义序列扫描结果。
#[derive(Debug)]
enum EscapeOutcome {
    /// 反斜杠后遇到换行或 EOF：字面量未闭合。
    Unterminated,
    /// 非法转义（中文消息，英文消息）。
    Invalid(String, String),
}

impl<'a> Lexer<'a> {
    /// 从源码字符串创建词法器。`file_id` 写入每个 Token 的 [`Span`]。
    pub fn new(source: &'a str, file_id: u32) -> Self {
        Self {
            source,
            file_id,
            pos: 0,
            line: 1,
            col: 1,
            prev_ends_expr: false,
        }
    }

    /// 扫描全部 Token，返回 Token 列表（以 `Eof` 结尾）与错误列表。
    ///
    /// 词法器采用错误恢复策略：遇到错误记录后继续扫描，尽量收集多个错误。
    pub fn tokenize(&mut self) -> (Vec<Token>, Vec<LexError>) {
        let mut tokens = Vec::new();
        let mut errors = Vec::new();

        loop {
            self.skip_whitespace();
            let start = self.mark();

            let Some(c) = self.peek() else {
                tokens.push(Token::new(TokenKind::Eof, self.span_from(start)));
                break;
            };

            if let Some(kind) = self.scan_token(c, start, &mut errors) {
                self.prev_ends_expr = matches!(
                    kind,
                    TokenKind::Ident(_)
                        | TokenKind::IntLit(_)
                        | TokenKind::FloatLit(_)
                        | TokenKind::StringLit(_)
                        | TokenKind::CharLit(_)
                        | TokenKind::Null
                        | TokenKind::SelfKw
                        | TokenKind::RParen
                        | TokenKind::RBracket
                        | TokenKind::RBrace
                );
                tokens.push(Token::new(kind, self.span_from(start)));
            }
        }

        (tokens, errors)
    }

    // ------------------------------------------------------------------
    // 基础读取与位置维护
    // ------------------------------------------------------------------

    fn rest(&self) -> &'a str {
        let source = self.source;
        &source[self.pos..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn peek_second(&self) -> Option<char> {
        let mut chars = self.rest().chars();
        chars.next()?;
        chars.next()
    }

    fn starts_with(&self, text: &str) -> bool {
        self.rest().starts_with(text)
    }

    /// 消费一个字符并更新行列。
    ///
    /// `\r\n` 视为一次换行（消费两个字节）；单独的 `\r` 或 `\n` 也各算一次换行。
    /// 其他字符使列号加 1（按 Unicode 标量计数，不受 UTF-8 字节长度影响）。
    fn advance(&mut self) -> Option<char> {
        let c = self.peek()?;
        match c {
            '\r' => {
                self.pos += 1;
                if self.source.as_bytes().get(self.pos) == Some(&b'\n') {
                    self.pos += 1;
                }
                self.line += 1;
                self.col = 1;
            }
            '\n' => {
                self.pos += 1;
                self.line += 1;
                self.col = 1;
            }
            _ => {
                self.pos += c.len_utf8();
                self.col += 1;
            }
        }
        Some(c)
    }

    /// 消费 `n` 个 ASCII 字节（用于多字符符号）。
    fn consume_ascii(&mut self, n: usize) {
        for _ in 0..n {
            self.advance();
        }
    }

    fn mark(&self) -> Mark {
        Mark {
            offset: self.pos,
            line: self.line,
            col: self.col,
        }
    }

    fn span_from(&self, start: Mark) -> Span {
        Span::new(
            self.file_id,
            start.offset as u32,
            self.pos as u32,
            start.line,
            start.col,
            self.line,
            self.col,
        )
    }

    fn text_from(&self, byte_start: usize) -> &'a str {
        let source = self.source;
        &source[byte_start..self.pos]
    }

    // ------------------------------------------------------------------
    // 空白与注释
    // ------------------------------------------------------------------

    fn skip_whitespace(&mut self) {
        while let Some(c) = self.peek() {
            match c {
                ' ' | '\t' | '\n' | '\r' => {
                    self.advance();
                }
                _ => break,
            }
        }
    }

    /// `//` 到行尾（含 `///` 与 `//!`，M1 作为普通单行注释跳过）。
    fn skip_line_comment(&mut self) {
        while let Some(c) = self.peek() {
            if c == '\n' || c == '\r' {
                break;
            }
            self.advance();
        }
    }

    /// `/* ... */`，M1 不支持嵌套，遇到第一个 `*/` 结束。
    fn skip_block_comment(&mut self, start: Mark, errors: &mut Vec<LexError>) {
        self.consume_ascii(2); // "/*"
        loop {
            if self.peek().is_none() {
                errors.push(LexError::new(
                    "块注释未闭合，期望 '*/'".to_string(),
                    "unterminated block comment, expected '*/'".to_string(),
                    self.span_from(start),
                ));
                return;
            }
            if self.starts_with("*/") {
                self.consume_ascii(2);
                return;
            }
            self.advance();
        }
    }

    // ------------------------------------------------------------------
    // Token 分发
    // ------------------------------------------------------------------

    fn scan_token(
        &mut self,
        c: char,
        start: Mark,
        errors: &mut Vec<LexError>,
    ) -> Option<TokenKind> {
        if is_fullwidth_char(c) {
            self.scan_fullwidth(start, errors);
            return None;
        }

        if c == '_' || c.is_alphabetic() {
            return Some(self.scan_ident_or_keyword());
        }

        if c.is_ascii_digit() {
            return self.scan_number(start, errors);
        }

        match c {
            '"' => self.scan_string(start, errors),
            '\'' => self.scan_char(start, errors),
            '/' if self.starts_with("//") => {
                self.skip_line_comment();
                None
            }
            '/' if self.starts_with("/*") => {
                self.skip_block_comment(start, errors);
                None
            }
            _ => self.scan_symbol(start, errors),
        }
    }

    // ------------------------------------------------------------------
    // 全角字符报错
    // ------------------------------------------------------------------

    /// 把一段连续的全角字符作为一个错误报告，并消费整段以便恢复。
    fn scan_fullwidth(&mut self, start: Mark, errors: &mut Vec<LexError>) {
        let first = self.peek().unwrap_or('\0');
        while let Some(c) = self.peek() {
            if is_fullwidth_char(c) {
                self.advance();
            } else {
                break;
            }
        }
        errors.push(LexError::new(
            format!("请使用英文半角字符：发现全角 '{}'，请切换到半角字符", first),
            format!(
                "please use ASCII half-width characters: found full-width '{}'; switch to half-width characters",
                first
            ),
            self.span_from(start),
        ));
    }

    // ------------------------------------------------------------------
    // 标识符与关键字
    // ------------------------------------------------------------------

    /// 扫出最长的标识符候选串，整串查关键字表；未命中则为标识符。
    fn scan_ident_or_keyword(&mut self) -> TokenKind {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if is_ident_continue(c) {
                self.advance();
            } else {
                break;
            }
        }
        let text = self.text_from(start);
        match keyword_kind(text) {
            Some(kind) => kind,
            None => TokenKind::Ident(text.to_string()),
        }
    }

    // ------------------------------------------------------------------
    // 数字字面量
    // ------------------------------------------------------------------

    fn scan_number(&mut self, start: Mark, errors: &mut Vec<LexError>) -> Option<TokenKind> {
        if self.peek() == Some('0') {
            match self.peek_second() {
                Some('x') | Some('X') => {
                    return self.scan_prefixed_int(start, 16, "十六进制", "hexadecimal", errors);
                }
                Some('b') | Some('B') => {
                    return self.scan_prefixed_int(start, 2, "二进制", "binary", errors);
                }
                Some('o') | Some('O') => {
                    return self.scan_prefixed_int(start, 8, "八进制", "octal", errors);
                }
                _ => {}
            }
        }
        self.scan_decimal_number(start, errors)
    }

    fn scan_prefixed_int(
        &mut self,
        start: Mark,
        base: u32,
        name_zh: &str,
        name_en: &str,
        errors: &mut Vec<LexError>,
    ) -> Option<TokenKind> {
        self.consume_ascii(2); // "0x" / "0b" / "0o"
        let valid_digit = |c: char| -> bool {
            match base {
                16 => c.is_ascii_hexdigit(),
                8 => matches!(c, '0'..='7'),
                2 => matches!(c, '0' | '1'),
                _ => false,
            }
        };

        // 前缀后必须紧跟至少一位有效数字（下划线不能紧跟在前缀后）。
        if !self.peek().is_some_and(valid_digit) {
            if let Some(c) = self.peek() {
                if is_ident_continue(c) {
                    self.consume_number_tail();
                }
            }
            errors.push(LexError::new(
                format!("{}字面量前缀后至少需要一位{}数字", name_zh, name_zh),
                format!(
                    "{} literal prefix must be followed by at least one {} digit",
                    name_en, name_en
                ),
                self.span_from(start),
            ));
            return None;
        }

        let mut last_was_underscore = false;
        while let Some(c) = self.peek() {
            if valid_digit(c) {
                last_was_underscore = false;
                self.advance();
            } else if c == '_' {
                last_was_underscore = true;
                self.advance();
            } else {
                break;
            }
        }

        // 基数字符集之外的字母数字（如 0b2、0xG）作为无效数字报错。
        if let Some(c) = self.peek() {
            if is_ident_continue(c) {
                self.consume_number_tail();
                errors.push(LexError::new(
                    format!("无效的{}数字 '{}'", name_zh, c),
                    format!("invalid {} digit '{}'", name_en, c),
                    self.span_from(start),
                ));
                return None;
            }
        }

        if last_was_underscore {
            errors.push(LexError::new(
                format!("{}字面量不能以下划线结尾", name_zh),
                format!("{} literal cannot end with '_'", name_en),
                self.span_from(start),
            ));
            return None;
        }

        let raw = self.text_from(start.offset);
        // 去掉 "0x"/"0b"/"0o" 前缀与下划线。
        let digits: String = raw.chars().skip(2).filter(|&c| c != '_').collect();
        match i64::from_str_radix(&digits, base) {
            Ok(value) => Some(TokenKind::IntLit(value)),
            Err(_) => {
                errors.push(LexError::new(
                    format!("{}字面量超出 64 位有符号整数范围", name_zh),
                    format!(
                        "{} literal is out of range for a signed 64-bit integer",
                        name_en
                    ),
                    self.span_from(start),
                ));
                None
            }
        }
    }

    fn scan_decimal_number(
        &mut self,
        start: Mark,
        errors: &mut Vec<LexError>,
    ) -> Option<TokenKind> {
        let int_start = self.pos;
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() || c == '_' {
                self.advance();
            } else {
                break;
            }
        }
        let mut bad_underscore = self.text_from(int_start).ends_with('_');
        let mut is_float = false;

        // 小数部分：小数点两边都必须有数字。
        if self.peek() == Some('.') {
            if self.peek_second().is_some_and(|c| c.is_ascii_digit()) {
                is_float = true;
                self.advance(); // '.'
                let frac_start = self.pos;
                while let Some(c) = self.peek() {
                    if c.is_ascii_digit() || c == '_' {
                        self.advance();
                    } else {
                        break;
                    }
                }
                if self.text_from(frac_start).ends_with('_') {
                    bad_underscore = true;
                }
            } else {
                self.advance(); // '.'
                errors.push(LexError::new(
                    "浮点字面量缺少小数部分，期望 '3.0' 而非 '3.'".to_string(),
                    "float literal is missing its fractional part; expected '3.0' instead of '3.'"
                        .to_string(),
                    self.span_from(start),
                ));
                return None;
            }
        }

        // 指数部分：1e10、1.5e-3、2E+5。
        if matches!(self.peek(), Some('e') | Some('E')) {
            is_float = true;
            self.advance(); // e / E
            if matches!(self.peek(), Some('+') | Some('-')) {
                self.advance();
            }
            if !self.peek().is_some_and(|c| c.is_ascii_digit()) {
                if let Some(c) = self.peek() {
                    if is_ident_continue(c) {
                        self.consume_number_tail();
                    }
                }
                errors.push(LexError::new(
                    "浮点字面量科学计数法缺少指数数字，期望如 '1e10' 或 '1.5e-3'".to_string(),
                    "float literal exponent is missing digits; expected e.g. '1e10' or '1.5e-3'"
                        .to_string(),
                    self.span_from(start),
                ));
                return None;
            }
            let exp_start = self.pos;
            while let Some(c) = self.peek() {
                if c.is_ascii_digit() || c == '_' {
                    self.advance();
                } else {
                    break;
                }
            }
            if self.text_from(exp_start).ends_with('_') {
                bad_underscore = true;
            }
        }

        // 数字后紧跟标识符字符：非法后缀（例如 123abc、1.5x）。
        if let Some(c) = self.peek() {
            if is_ident_continue(c) {
                self.consume_number_tail();
                let (zh, en) = if is_float {
                    (
                        "浮点字面量存在无效后缀",
                        "float literal has an invalid suffix",
                    )
                } else {
                    (
                        "整数字面量存在无效后缀",
                        "integer literal has an invalid suffix",
                    )
                };
                errors.push(LexError::new(
                    format!("{}（起始字符 '{}'）", zh, c),
                    format!("{} (starting with '{}')", en, c),
                    self.span_from(start),
                ));
                return None;
            }
        }

        if bad_underscore {
            errors.push(LexError::new(
                "数字字面量不能以下划线结尾".to_string(),
                "numeric literal cannot end with '_'".to_string(),
                self.span_from(start),
            ));
            return None;
        }

        let raw = self.text_from(start.offset);
        let cleaned: String = raw.chars().filter(|&c| c != '_').collect();

        if is_float {
            match cleaned.parse::<f64>() {
                Ok(value) if value.is_finite() => Some(TokenKind::FloatLit(value)),
                _ => {
                    errors.push(LexError::new(
                        "浮点字面量超出可表示范围".to_string(),
                        "float literal is out of range for f64".to_string(),
                        self.span_from(start),
                    ));
                    None
                }
            }
        } else {
            match cleaned.parse::<i64>() {
                Ok(value) => Some(TokenKind::IntLit(value)),
                Err(_) => {
                    errors.push(LexError::new(
                        "整数字面量超出 64 位有符号整数范围".to_string(),
                        "integer literal is out of range for a signed 64-bit integer".to_string(),
                        self.span_from(start),
                    ));
                    None
                }
            }
        }
    }

    /// 消费当前数字字面量后紧跟的标识符候选字符（用于错误恢复）。
    fn consume_number_tail(&mut self) {
        while let Some(c) = self.peek() {
            if is_ident_continue(c) {
                self.advance();
            } else {
                break;
            }
        }
    }

    // ------------------------------------------------------------------
    // 字符串与字符字面量
    // ------------------------------------------------------------------

    fn unterminated_string_error(&self, start: Mark) -> LexError {
        LexError::new(
            "字符串字面量未闭合，期望 '\"'".to_string(),
            "unterminated string literal, expected '\"'".to_string(),
            self.span_from(start),
        )
    }

    fn unterminated_char_error(&self, start: Mark) -> LexError {
        LexError::new(
            "字符字面量未闭合，期望结束单引号 (')".to_string(),
            "unterminated character literal, expected closing single quote (')".to_string(),
            self.span_from(start),
        )
    }

    fn scan_string(&mut self, start: Mark, errors: &mut Vec<LexError>) -> Option<TokenKind> {
        self.advance(); // 开头的 '"'
        let mut value = String::new();
        let mut had_error = false;

        loop {
            let Some(c) = self.peek() else {
                errors.push(self.unterminated_string_error(start));
                return None;
            };
            if c == '\n' || c == '\r' {
                errors.push(self.unterminated_string_error(start));
                return None;
            }
            if c == '"' {
                self.advance();
                break;
            }
            if c == '\\' {
                let esc_start = self.mark();
                match self.scan_escape() {
                    Ok(ch) => value.push(ch),
                    Err(EscapeOutcome::Unterminated) => {
                        errors.push(self.unterminated_string_error(start));
                        return None;
                    }
                    Err(EscapeOutcome::Invalid(zh, en)) => {
                        errors.push(LexError::new(zh, en, self.span_from(esc_start)));
                        had_error = true;
                    }
                }
            } else {
                // 字符串内容允许全角标点与中文等任意字符（换行除外）。
                self.advance();
                value.push(c);
            }
        }

        if had_error {
            None
        } else {
            Some(TokenKind::StringLit(value))
        }
    }

    fn scan_char(&mut self, start: Mark, errors: &mut Vec<LexError>) -> Option<TokenKind> {
        self.advance(); // 开头的 '\''

        let Some(first) = self.peek() else {
            errors.push(self.unterminated_char_error(start));
            return None;
        };
        if first == '\n' || first == '\r' {
            errors.push(self.unterminated_char_error(start));
            return None;
        }

        // 空字符字面量 ''。
        if first == '\'' {
            self.advance();
            errors.push(LexError::new(
                "空字符字面量不合法，期望单个字符".to_string(),
                "empty character literal; expected a single character".to_string(),
                self.span_from(start),
            ));
            return None;
        }

        // 转义字符。
        if first == '\\' {
            let esc_start = self.mark();
            match self.scan_escape() {
                Ok(ch) => match self.peek() {
                    Some('\'') => {
                        self.advance();
                        return Some(TokenKind::CharLit(ch));
                    }
                    None | Some('\n') | Some('\r') => {
                        errors.push(self.unterminated_char_error(start));
                        return None;
                    }
                    Some(_) => {
                        let closed = self.recover_char_literal_tail();
                        if closed {
                            errors.push(LexError::new(
                                "字符字面量只能包含单个字符".to_string(),
                                "character literal may contain only a single character".to_string(),
                                self.span_from(start),
                            ));
                        } else {
                            errors.push(self.unterminated_char_error(start));
                        }
                        return None;
                    }
                },
                Err(EscapeOutcome::Unterminated) => {
                    errors.push(self.unterminated_char_error(start));
                    return None;
                }
                Err(EscapeOutcome::Invalid(zh, en)) => {
                    errors.push(LexError::new(zh, en, self.span_from(esc_start)));
                    self.recover_char_literal_tail();
                    return None;
                }
            }
        }

        // 普通单字符（任意 Unicode 标量，含汉字）。
        self.advance();
        let ch = first;
        match self.peek() {
            Some('\'') => {
                self.advance();
                Some(TokenKind::CharLit(ch))
            }
            None | Some('\n') | Some('\r') => {
                errors.push(self.unterminated_char_error(start));
                None
            }
            Some(_) => {
                let closed = self.recover_char_literal_tail();
                if closed {
                    errors.push(LexError::new(
                        "字符字面量只能包含单个字符".to_string(),
                        "character literal may contain only a single character".to_string(),
                        self.span_from(start),
                    ));
                } else {
                    errors.push(self.unterminated_char_error(start));
                }
                None
            }
        }
    }

    /// 从当前位置消费到同一行的结束单引号（包含）；返回是否找到结束引号。
    /// 识别转义对，避免 `\'` 被误判为结束引号。不消费换行。
    fn recover_char_literal_tail(&mut self) -> bool {
        loop {
            match self.peek() {
                None | Some('\n') | Some('\r') => return false,
                Some('\'') => {
                    self.advance();
                    return true;
                }
                Some('\\') => {
                    self.advance();
                    if matches!(self.peek(), Some(c) if c != '\n' && c != '\r') {
                        self.advance();
                    }
                }
                Some(_) => {
                    self.advance();
                }
            }
        }
    }

    /// 扫描一个转义序列（当前位置在反斜杠上）。
    fn scan_escape(&mut self) -> Result<char, EscapeOutcome> {
        self.advance(); // '\\'
        let Some(c) = self.peek() else {
            return Err(EscapeOutcome::Unterminated);
        };
        if c == '\n' || c == '\r' {
            return Err(EscapeOutcome::Unterminated);
        }
        self.advance();
        match c {
            'n' => Ok('\n'),
            't' => Ok('\t'),
            'r' => Ok('\r'),
            '\\' => Ok('\\'),
            '"' => Ok('"'),
            '\'' => Ok('\''),
            '0' => Ok('\0'),
            'u' => self.scan_unicode_escape(),
            other => Err(EscapeOutcome::Invalid(
                format!("无效的转义序列 '\\{}'", other),
                format!("invalid escape sequence '\\{}'", other),
            )),
        }
    }

    /// 扫描 `\u{XXXX}` 的大括号与 1–6 位十六进制数字（当前位置在 `u` 之后）。
    fn scan_unicode_escape(&mut self) -> Result<char, EscapeOutcome> {
        if self.peek() != Some('{') {
            return Err(EscapeOutcome::Invalid(
                "无效的 Unicode 转义序列：期望 '\\u{XXXX}'，缺少 '{'".to_string(),
                "invalid Unicode escape: expected '\\u{XXXX}' with an opening '{'".to_string(),
            ));
        }
        self.advance(); // '{'

        let mut digits = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_hexdigit() {
                digits.push(c);
                self.advance();
            } else {
                break;
            }
        }

        if self.peek() == Some('}') {
            self.advance();
        } else {
            return Err(EscapeOutcome::Invalid(
                "无效的 Unicode 转义序列：缺少 '}'".to_string(),
                "invalid Unicode escape: missing '}'".to_string(),
            ));
        }

        if digits.is_empty() || digits.len() > 6 {
            return Err(EscapeOutcome::Invalid(
                "无效的 Unicode 转义序列：'{}' 内需要 1 到 6 位十六进制数字".to_string(),
                "invalid Unicode escape: expected 1 to 6 hexadecimal digits inside '{}'"
                    .to_string(),
            ));
        }

        let code = match u32::from_str_radix(&digits, 16) {
            Ok(code) => code,
            Err(_) => {
                return Err(EscapeOutcome::Invalid(
                    "无效的 Unicode 转义序列：无法解析十六进制数字".to_string(),
                    "invalid Unicode escape: cannot parse hexadecimal digits".to_string(),
                ));
            }
        };

        match char::from_u32(code) {
            Some(ch) => Ok(ch),
            None => Err(EscapeOutcome::Invalid(
                format!("无效的 Unicode 标量值 U+{:X}", code),
                format!("invalid Unicode scalar value U+{:X}", code),
            )),
        }
    }

    // ------------------------------------------------------------------
    // 符号与运算符（最长匹配）
    // ------------------------------------------------------------------

    fn scan_symbol(&mut self, start: Mark, errors: &mut Vec<LexError>) -> Option<TokenKind> {
        // 三字符运算符优先：<<% 优先于 <<。
        if self.starts_with("<<%") {
            self.consume_ascii(3);
            return Some(TokenKind::ShlPercent);
        }

        // 两字符运算符按最长匹配优先于所有单字符。
        const TWO_CHAR: &[(&str, TokenKind)] = &[
            ("+=", TokenKind::PlusEq),
            ("-=", TokenKind::MinusEq),
            ("*=", TokenKind::StarEq),
            ("/=", TokenKind::SlashEq),
            ("%=", TokenKind::PercentEq),
            ("::", TokenKind::ColonColon),
            ("->", TokenKind::Arrow),
            ("=>", TokenKind::FatArrow),
            ("==", TokenKind::EqEq),
            ("!=", TokenKind::Ne),
            ("<=", TokenKind::Le),
            (">=", TokenKind::Ge),
            ("<<", TokenKind::Shl),
            (">>", TokenKind::Shr),
            ("+%", TokenKind::PlusPercent),
            ("+|", TokenKind::PlusPipe),
            ("-%", TokenKind::MinusPercent),
            ("-|", TokenKind::MinusPipe),
            ("*%", TokenKind::StarPercent),
            ("*|", TokenKind::StarPipe),
            ("&&", TokenKind::AmpAmp),
            ("||", TokenKind::PipePipe),
        ];
        for (text, kind) in TWO_CHAR {
            if self.starts_with(text) {
                self.consume_ascii(text.len());
                return Some(kind.clone());
            }
        }

        // `.5`：小数点前缺少整数部分，报错而不是生成 Dot + Int。
        if self.peek() == Some('.') && self.peek_second().is_some_and(|c| c.is_ascii_digit()) {
            // `x.0` 形式：`.` 前有表达式时作为字段访问的点号 Token。
            if self.prev_ends_expr {
                self.advance(); // '.'
                return Some(TokenKind::Dot);
            }
            self.advance(); // '.'
            self.consume_number_tail();
            errors.push(LexError::new(
                "浮点字面量缺少整数部分，期望 '0.5' 而非 '.5'".to_string(),
                "float literal is missing its integer part; expected '0.5' instead of '.5'"
                    .to_string(),
                self.span_from(start),
            ));
            return None;
        }

        let kind = match self.peek() {
            Some('(') => TokenKind::LParen,
            Some(')') => TokenKind::RParen,
            Some('{') => TokenKind::LBrace,
            Some('}') => TokenKind::RBrace,
            Some('[') => TokenKind::LBracket,
            Some(']') => TokenKind::RBracket,
            Some(',') => TokenKind::Comma,
            Some(';') => TokenKind::Semi,
            Some(':') => TokenKind::Colon,
            Some('.') => TokenKind::Dot,
            Some('#') => TokenKind::Hash,
            Some('?') => TokenKind::Question,
            Some('!') => TokenKind::Bang,
            Some('+') => TokenKind::Plus,
            Some('-') => TokenKind::Minus,
            Some('*') => TokenKind::Star,
            Some('/') => TokenKind::Slash,
            Some('%') => TokenKind::Percent,
            Some('&') => TokenKind::Amp,
            Some('|') => TokenKind::Pipe,
            Some('^') => TokenKind::Caret,
            Some('=') => TokenKind::Eq,
            Some('<') => TokenKind::Lt,
            Some('>') => TokenKind::Gt,
            other => {
                let c = other.unwrap_or('\0');
                self.advance();
                errors.push(LexError::new(
                    format!("无法识别的字符 '{}'", c),
                    format!("unrecognized character '{}'", c),
                    self.span_from(start),
                ));
                return None;
            }
        };
        self.consume_ascii(1);
        Some(kind)
    }
}

// ----------------------------------------------------------------------
// 字符分类
// ----------------------------------------------------------------------

/// 判断是否为需要提示“切换到半角”的全角字符。
fn is_fullwidth_char(c: char) -> bool {
    matches!(
        c,
        '\u{3000}'..='\u{303F}'   // 表意空格 U+3000 与中日韩标点（，。、【】等）
            | '\u{FF01}'..='\u{FF5E}' // 全角 ASCII 变体（全角字母、数字、符号）
            | '\u{FFE0}'..='\u{FFE6}' // 全角货币符号等
            | '\u{2013}'..='\u{2014}' // – —
            | '\u{2018}'..='\u{201F}' // ‘ ’ “ ” 等弯引号
            | '\u{2026}'              // …
            | '\u{00B7}'              // ·
    )
}

/// 标识符后续字符：Unicode 字母、Unicode 数字或 `_`（不含全角字符）。
fn is_ident_continue(c: char) -> bool {
    (c == '_' || c.is_alphabetic() || c.is_numeric()) && !is_fullwidth_char(c)
}

/// 整串关键字查表：中文与英文映射到同一 Token 变体。
fn keyword_kind(text: &str) -> Option<TokenKind> {
    Some(match text {
        "模块" | "mod" => TokenKind::Mod,
        "函数" | "func" => TokenKind::Func,
        "定义" | "let" => TokenKind::Let,
        "常量" | "const" => TokenKind::Const,
        "静态" | "static" => TokenKind::Static,
        "线程局部" | "thread_local" => TokenKind::ThreadLocal,
        "如果" | "if" => TokenKind::If,
        "否则" | "else" => TokenKind::Else,
        "当" | "while" => TokenKind::While,
        "对于" | "for" => TokenKind::For,
        "在" | "in" => TokenKind::In,
        "返回" | "return" => TokenKind::Return,
        "跳出" | "break" => TokenKind::Break,
        "继续" | "continue" => TokenKind::Continue,
        "结构体" | "struct" => TokenKind::Struct,
        "枚举" | "enum" => TokenKind::Enum,
        "实现" | "impl" => TokenKind::Impl,
        "接口" | "trait" => TokenKind::Trait,
        "匹配" | "match" => TokenKind::Match,
        "不安全" | "unsafe" => TokenKind::Unsafe,
        "移动" | "move" => TokenKind::Move,
        "公开" | "pub" => TokenKind::Pub,
        "使用" | "use" => TokenKind::Use,
        "真" | "true" => TokenKind::True,
        "假" | "false" => TokenKind::False,
        "空" | "null" => TokenKind::Null,
        "并且" | "and" => TokenKind::And,
        "或者" | "or" => TokenKind::Or,
        "非" | "not" => TokenKind::Not,
        "宏" | "macro" => TokenKind::Macro,
        "恐慌处理器" | "panic_handler" => TokenKind::PanicHandler,
        "类型" | "type" => TokenKind::Type,
        "自我" | "self" => TokenKind::SelfKw,
        "外部" | "extern" => TokenKind::Extern,
        "引用" | "ref" => TokenKind::Ref,
        "可变" | "mut" => TokenKind::Mut,
        _ => return None,
    })
}
