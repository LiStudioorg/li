//! 词法分析器：把 li 源码切分为带行列号的记号流。
//! 支持 `//` 行注释、`/* */` 块注释（可嵌套）、UTF-8 字符串、整数字面量、小数字面量。

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    // 标识符与字面量
    Ident(String),
    Int(i64),
    Float(f64, String),
    Str(String),
    // 关键字
    Fn,
    Let,
    Mut,
    If,
    Else,
    While,
    Loop,
    For,
    In,
    Return,
    Break,
    Continue,
    True,
    False,
    Struct,
    Pub,
    Mod,
    Use,
    Const,
    Unsafe,
    As,
    Enum,
    Match,
    Impl,
    // 分隔符与符号
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Semi,
    Colon,
    ColonColon,
    Arrow,
    FatArrow,
    Dot,
    DotDot,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Eq,
    EqEq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    AndAnd,
    OrOr,
    Bang,
    Amp,
    Pipe,
    Caret,
    Shl,
    Shr,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    Hash,
    Eof,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub line: u32,
    pub col: u32,
}

#[derive(Debug, Clone)]
pub struct LexError {
    pub line: u32,
    pub col: u32,
    pub msg: String,
}

impl std::fmt::Display for LexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "词法错误 {}:{}: {}", self.line, self.col, self.msg)
    }
}

/// 词法分析入口：返回记号列表（以 Eof 结尾）。
pub fn tokenize(src: &str) -> Result<Vec<Token>, LexError> {
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0usize;
    let mut line = 1u32;
    let mut col = 1u32;
    let mut out = Vec::new();

    // 读取下一个字符并推进行列
    macro_rules! bump {
        () => {{
            let c = chars[i];
            i += 1;
            if c == '\n' {
                line += 1;
                col = 1;
            } else {
                col += 1;
            }
            c
        }};
    }

    while i < chars.len() {
        let c = chars[i];
        // 空白
        if c == ' ' || c == '\t' || c == '\r' || c == '\n' {
            bump!();
            continue;
        }
        // 行注释
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                bump!();
            }
            continue;
        }
        // 块注释（允许嵌套）
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            let (sl, sc) = (line, col);
            bump!();
            bump!();
            let mut depth = 1;
            while i < chars.len() && depth > 0 {
                if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
                    bump!();
                    bump!();
                    depth += 1;
                } else if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                    bump!();
                    bump!();
                    depth -= 1;
                } else {
                    bump!();
                }
            }
            if depth != 0 {
                return Err(LexError { line: sl, col: sc, msg: "块注释未闭合".into() });
            }
            continue;
        }

        let l = line;
        let ccol = col;

        // 字符串字面量（支持 \n \t \r \\ \" \0 与 \xNN）
        if c == '"' {
            bump!();
            let mut s = String::new();
            let mut closed = false;
            while i < chars.len() {
                let ch = bump!();
                if ch == '"' {
                    closed = true;
                    break;
                }
                if ch == '\\' {
                    if i >= chars.len() {
                        break;
                    }
                    let esc = bump!();
                    match esc {
                        'n' => s.push('\n'),
                        't' => s.push('\t'),
                        'r' => s.push('\r'),
                        '0' => s.push('\0'),
                        '\\' => s.push('\\'),
                        '"' => s.push('"'),
                        'x' => {
                            if i + 1 < chars.len() {
                                let h1 = bump!();
                                let h2 = bump!();
                                let hex: String = [h1, h2].iter().collect();
                                match u8::from_str_radix(&hex, 16) {
                                    Ok(v) => s.push(v as char),
                                    Err(_) => {
                                        return Err(LexError {
                                            line: l,
                                            col: ccol,
                                            msg: format!("非法十六进制转义 \\x{}", hex),
                                        })
                                    }
                                }
                            }
                        }
                        other => {
                            return Err(LexError {
                                line: l,
                                col: ccol,
                                msg: format!("未知转义字符 \\{}", other),
                            })
                        }
                    }
                } else {
                    s.push(ch);
                }
            }
            if !closed {
                return Err(LexError { line: l, col: ccol, msg: "字符串字面量未闭合".into() });
            }
            out.push(Token { tok: Tok::Str(s), line: l, col: ccol });
            continue;
        }

        // 数字字面量（整数或浮点数；支持 0x/0X 十六进制、0b/0B 二进制与下划线分隔）
        if c.is_ascii_digit() {
            if c == '0' && i + 1 < chars.len() && matches!(chars[i + 1], 'x' | 'X' | 'b' | 'B') {
                let radix: u32 = if matches!(chars[i + 1], 'x' | 'X') { 16 } else { 2 };
                bump!(); // 0
                bump!(); // x / b
                let mut digits = String::new();
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    let ch = bump!();
                    if ch != '_' {
                        digits.push(ch);
                    }
                }
                if digits.is_empty() {
                    return Err(LexError { line: l, col: ccol, msg: format!("{} 字面量缺少数字", if radix == 16 { "十六进制" } else { "二进制" }) });
                }
                let v = i64::from_str_radix(&digits, radix).map_err(|_| LexError {
                    line: l, col: ccol,
                    msg: format!("非法{}字面量 {}{}", if radix == 16 { "十六进制" } else { "二进制" }, if radix == 16 { "0x" } else { "0b" }, digits),
                })?;
                out.push(Token { tok: Tok::Int(v), line: l, col: ccol });
                continue;
            }
            let mut raw = String::new();
            let mut is_float = false;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '_') {
                let ch = bump!();
                if ch != '_' {
                    raw.push(ch);
                }
            }
            // 仅当小数点后紧跟数字时视为浮点数，避免与 `1..2` 冲突
            if i + 1 < chars.len() && chars[i] == '.' && chars[i + 1].is_ascii_digit() {
                is_float = true;
                raw.push(bump!());
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '_') {
                    let ch = bump!();
                    if ch != '_' {
                        raw.push(ch);
                    }
                }
            }
            // 允许 1e10 / 1.5e-3 形式的指数
            if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                let save_i = i;
                let save_line = line;
                let save_col = col;
                let e = bump!();
                let mut exp = String::new();
                exp.push(e);
                if i < chars.len() && (chars[i] == '+' || chars[i] == '-') {
                    exp.push(bump!());
                }
                let mut has_digit = false;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    has_digit = true;
                    exp.push(bump!());
                }
                if has_digit {
                    is_float = true;
                    raw.push_str(&exp);
                } else {
                    i = save_i;
                    line = save_line;
                    col = save_col;
                }
            }
            if is_float {
                let v: f64 = raw.parse().map_err(|_| LexError {
                    line: l,
                    col: ccol,
                    msg: format!("非法浮点字面量 {}", raw),
                })?;
                out.push(Token { tok: Tok::Float(v, raw.clone()), line: l, col: ccol });
            } else {
                let v: i64 = raw.parse().map_err(|_| LexError {
                    line: l,
                    col: ccol,
                    msg: format!("非法整数字面量 {}", raw),
                })?;
                out.push(Token { tok: Tok::Int(v), line: l, col: ccol });
            }
            continue;
        }

        // 标识符 / 关键字（允许 Unicode 字母，方便中文命名测试）
        if c.is_alphabetic() || c == '_' {
            let mut ident = String::new();
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                ident.push(bump!());
            }
            let tok = match ident.as_str() {
                "fn" => Tok::Fn,
                "let" => Tok::Let,
                "mut" => Tok::Mut,
                "if" => Tok::If,
                "else" => Tok::Else,
                "while" => Tok::While,
                "loop" => Tok::Loop,
                "for" => Tok::For,
                "in" => Tok::In,
                "return" => Tok::Return,
                "break" => Tok::Break,
                "continue" => Tok::Continue,
                "true" => Tok::True,
                "false" => Tok::False,
                "struct" => Tok::Struct,
                "pub" => Tok::Pub,
                "mod" => Tok::Mod,
                "use" => Tok::Use,
                "const" => Tok::Const,
                "unsafe" => Tok::Unsafe,
                "as" => Tok::As,
                "enum" => Tok::Enum,
                "match" => Tok::Match,
                "impl" => Tok::Impl,
                _ => Tok::Ident(ident),
            };
            out.push(Token { tok, line: l, col: ccol });
            continue;
        }

        // 多字符运算符优先匹配
        let next = if i + 1 < chars.len() { Some(chars[i + 1]) } else { None };
        let next2 = if i + 2 < chars.len() { Some(chars[i + 2]) } else { None };
        let tok = match (c, next, next2) {
            (':', Some(':'), _) => { bump!(); bump!(); Tok::ColonColon }
            ('-', Some('>'), _) => { bump!(); bump!(); Tok::Arrow }
            ('=', Some('>'), _) => { bump!(); bump!(); Tok::FatArrow }
            ('.', Some('.'), _) => { bump!(); bump!(); Tok::DotDot }
            ('=', Some('='), _) => { bump!(); bump!(); Tok::EqEq }
            ('!', Some('='), _) => { bump!(); bump!(); Tok::Ne }
            ('<', Some('='), _) => { bump!(); bump!(); Tok::Le }
            ('>', Some('='), _) => { bump!(); bump!(); Tok::Ge }
            ('<', Some('<'), _) => { bump!(); bump!(); Tok::Shl }
            ('>', Some('>'), _) => { bump!(); bump!(); Tok::Shr }
            ('&', Some('&'), _) => { bump!(); bump!(); Tok::AndAnd }
            ('|', Some('|'), _) => { bump!(); bump!(); Tok::OrOr }
            ('+', Some('='), _) => { bump!(); bump!(); Tok::PlusEq }
            ('-', Some('='), _) => { bump!(); bump!(); Tok::MinusEq }
            ('*', Some('='), _) => { bump!(); bump!(); Tok::StarEq }
            ('/', Some('='), _) => { bump!(); bump!(); Tok::SlashEq }
            ('%', Some('='), _) => { bump!(); bump!(); Tok::PercentEq }
            _ => {
                bump!();
                match c {
                    '(' => Tok::LParen,
                    ')' => Tok::RParen,
                    '{' => Tok::LBrace,
                    '}' => Tok::RBrace,
                    '[' => Tok::LBracket,
                    ']' => Tok::RBracket,
                    ',' => Tok::Comma,
                    ';' => Tok::Semi,
                    ':' => Tok::Colon,
                    '.' => Tok::Dot,
                    '+' => Tok::Plus,
                    '-' => Tok::Minus,
                    '*' => Tok::Star,
                    '/' => Tok::Slash,
                    '%' => Tok::Percent,
                    '=' => Tok::Eq,
                    '<' => Tok::Lt,
                    '>' => Tok::Gt,
                    '!' => Tok::Bang,
                    '&' => Tok::Amp,
                    '|' => Tok::Pipe,
                    '^' => Tok::Caret,
                    '#' => Tok::Hash,
                    other => {
                        return Err(LexError {
                            line: l,
                            col: ccol,
                            msg: format!("无法识别的字符 '{}'", other),
                        })
                    }
                }
            }
        };
        out.push(Token { tok, line: l, col: ccol });
    }
    out.push(Token { tok: Tok::Eof, line, col });
    Ok(out)
}

/// 记号文本转义（供 `li tokens` 规范输出；与 li 前端 `compiler/li-front` 差分格式一致）
fn escape_token_text(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\0' => out.push_str("\\0"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// 规范记号描述：返回 (kind, payload)。浮动字面量的 payload 为空（只校验行列与种类）。
pub fn describe_token(tok: &Tok) -> (&'static str, String) {
    match tok {
        Tok::Ident(s) => ("ident", escape_token_text(s)),
        Tok::Int(v) => ("int", v.to_string()),
        Tok::Float(_, _) => ("float", String::new()),
        Tok::Str(s) => ("str", escape_token_text(s)),
        Tok::Fn => ("fn", String::new()),
        Tok::Let => ("let", String::new()),
        Tok::Mut => ("mut", String::new()),
        Tok::If => ("if", String::new()),
        Tok::Else => ("else", String::new()),
        Tok::While => ("while", String::new()),
        Tok::Loop => ("loop", String::new()),
        Tok::For => ("for", String::new()),
        Tok::In => ("in", String::new()),
        Tok::Return => ("return", String::new()),
        Tok::Break => ("break", String::new()),
        Tok::Continue => ("continue", String::new()),
        Tok::True => ("true", String::new()),
        Tok::False => ("false", String::new()),
        Tok::Struct => ("struct", String::new()),
        Tok::Pub => ("pub", String::new()),
        Tok::Mod => ("mod", String::new()),
        Tok::Use => ("use", String::new()),
        Tok::Const => ("const", String::new()),
        Tok::Unsafe => ("unsafe", String::new()),
        Tok::As => ("as", String::new()),
        Tok::Enum => ("enum", String::new()),
        Tok::Match => ("match", String::new()),
        Tok::Impl => ("impl", String::new()),
        Tok::LParen => ("lparen", String::new()),
        Tok::RParen => ("rparen", String::new()),
        Tok::LBrace => ("lbrace", String::new()),
        Tok::RBrace => ("rbrace", String::new()),
        Tok::LBracket => ("lbracket", String::new()),
        Tok::RBracket => ("rbracket", String::new()),
        Tok::Comma => ("comma", String::new()),
        Tok::Semi => ("semi", String::new()),
        Tok::Colon => ("colon", String::new()),
        Tok::ColonColon => ("coloncolon", String::new()),
        Tok::Arrow => ("arrow", String::new()),
        Tok::FatArrow => ("fatarrow", String::new()),
        Tok::Dot => ("dot", String::new()),
        Tok::DotDot => ("dotdot", String::new()),
        Tok::Plus => ("plus", String::new()),
        Tok::Minus => ("minus", String::new()),
        Tok::Star => ("star", String::new()),
        Tok::Slash => ("slash", String::new()),
        Tok::Percent => ("percent", String::new()),
        Tok::Eq => ("eq", String::new()),
        Tok::EqEq => ("eqeq", String::new()),
        Tok::Ne => ("ne", String::new()),
        Tok::Lt => ("lt", String::new()),
        Tok::Le => ("le", String::new()),
        Tok::Gt => ("gt", String::new()),
        Tok::Ge => ("ge", String::new()),
        Tok::AndAnd => ("andand", String::new()),
        Tok::OrOr => ("oror", String::new()),
        Tok::Bang => ("bang", String::new()),
        Tok::Amp => ("amp", String::new()),
        Tok::Pipe => ("pipe", String::new()),
        Tok::Caret => ("caret", String::new()),
        Tok::Shl => ("shl", String::new()),
        Tok::Shr => ("shr", String::new()),
        Tok::PlusEq => ("pluseq", String::new()),
        Tok::MinusEq => ("minuseq", String::new()),
        Tok::StarEq => ("stareq", String::new()),
        Tok::SlashEq => ("slasheq", String::new()),
        Tok::PercentEq => ("percenteq", String::new()),
        Tok::Hash => ("hash", String::new()),
        Tok::Eof => ("eof", String::new()),
    }
}
