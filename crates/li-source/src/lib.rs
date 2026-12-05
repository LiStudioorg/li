//! 李语言源码映射与全角归一化
//!
//! 本模块提供：
//! - `normalize_path_nfc`：`.李` 文件路径的 NFC 归一化；
//! - `SourceMap`：源码映射表，负责行列号换算；
//! - `normalize_fullwidth`：代码区全角标点到半角的归一化。

use unicode_normalization::UnicodeNormalization;

/// 源码区间，使用字节偏移（左闭右开）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

/// 源码映射表，保存文件路径、原文与行起始字节偏移
pub struct SourceMap {
    path: String,
    text: String,
    /// 每一行起始处的字节偏移，`line_starts[i]` 即第 `i + 1` 行的起点
    line_starts: Vec<usize>,
}

impl SourceMap {
    /// 创建源码映射表，预处理每一行的起始字节偏移
    pub fn new(path: impl Into<String>, text: String) -> Self {
        let mut line_starts = vec![0usize];
        for (idx, byte) in text.bytes().enumerate() {
            if byte == b'\n' {
                line_starts.push(idx + 1);
            }
        }
        Self {
            path: path.into(),
            text,
            line_starts,
        }
    }

    /// 文件路径
    pub fn path(&self) -> &str {
        &self.path
    }

    /// 源码原文
    pub fn text(&self) -> &str {
        &self.text
    }

    /// 返回第 `line` 行（1 开始计数）的文本（不含行尾换行符）
    pub fn line_text(&self, line: usize) -> Option<&str> {
        if line == 0 || line > self.line_starts.len() {
            return None;
        }
        let start = self.line_starts[line - 1];
        let end = if line < self.line_starts.len() {
            self.line_starts[line]
        } else {
            self.text.len()
        };
        Some(self.text[start..end].trim_end_matches(['\n', '\r']))
    }

    /// 将字节区间转换为从 1 开始的行号与列号（列按 Unicode 字符计数）
    pub fn span_to_line_col(&self, span: Span) -> (usize, usize) {
        let offset = span.start.min(self.text.len());
        // 二分查找 offset 落在哪一行
        let line_idx = match self.line_starts.binary_search(&offset) {
            Ok(i) => i,
            Err(0) => 0,
            Err(i) => i - 1,
        };
        let line_start = self.line_starts[line_idx];
        // 列号按字符数计算（对中文等多字节字符友好），从 1 开始
        let col = self.text[line_start..offset].chars().count() + 1;
        (line_idx + 1, col)
    }
}

/// 将 `.李` 文件路径按 NFC 归一化（macOS 的 NFD 分解形式需要归一化后再比较）
pub fn normalize_path_nfc(path: &str) -> String {
    path.nfc().collect()
}

/// 归一化状态机的状态
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScanState {
    /// 普通代码区
    Normal,
    /// 字符串字面量内部（"..."）
    InString,
    /// 行注释内部（// ... 到行尾）
    InLineComment,
    /// 块注释内部（/* ... */）
    InBlockComment,
}

/// 将全角标点归一化为半角；字符串与注释内部不归一化
///
/// 说明：
/// - 代码区中的 U+3000（全角空格）与 U+00A0（不间断空格）替换为半角普通空格；
/// - 字符串字面量与注释内部的字符（含全角空格）一律保留原样，交由词法分析器处理。
pub fn normalize_fullwidth(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut state = ScanState::Normal;
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match state {
            ScanState::Normal => match ch {
                '/' => match chars.peek() {
                    Some('/') => {
                        out.push('/');
                        out.push(chars.next().unwrap());
                        state = ScanState::InLineComment;
                    }
                    Some('*') => {
                        out.push('/');
                        out.push(chars.next().unwrap());
                        state = ScanState::InBlockComment;
                    }
                    _ => out.push('/'),
                },
                '"' => {
                    out.push('"');
                    state = ScanState::InString;
                }
                _ => out.push(normalize_char_in_code(ch)),
            },
            ScanState::InString => {
                out.push(ch);
                match ch {
                    '\\' => {
                        // 转义字符原样保留下一个字符
                        if let Some(next) = chars.next() {
                            out.push(next);
                        }
                    }
                    '"' => state = ScanState::Normal,
                    _ => {}
                }
            }
            ScanState::InLineComment => {
                out.push(ch);
                if ch == '\n' {
                    state = ScanState::Normal;
                }
            }
            ScanState::InBlockComment => {
                out.push(ch);
                if ch == '*' && chars.peek() == Some(&'/') {
                    out.push(chars.next().unwrap());
                    state = ScanState::Normal;
                }
            }
        }
    }
    out
}

/// 代码区内的单字符归一化（字符串/注释内不调用此函数）
fn normalize_char_in_code(ch: char) -> char {
    match ch {
        // 全角空格与不间断空格：代码区替换为半角空格
        '\u{3000}' | '\u{00A0}' => ' ',
        // 全角逗号/冒号/分号
        '，' => ',',
        '：' => ':',
        '；' => ';',
        // 全角括号
        '（' => '(',
        '）' => ')',
        '｛' => '{',
        '｝' => '}',
        '【' => '[',
        '】' => ']',
        // 全角引号
        '“' | '”' => '"',
        '‘' | '’' => '\'',
        // 全角叹号/问号
        '！' => '!',
        '？' => '?',
        _ => ch,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 路径归一化_nfc() {
        // “理” 的 NFD 分解形式（U+7406 无分解），改用带组合符的拉丁演示：
        // “é” NFD 为 e + U+0301，NFC 后应为单个 U+00E9
        let nfd = "\u{0065}\u{0301}.\u{674E}"; // "e\u{0301}.李"
        let nfc = normalize_path_nfc(nfd);
        assert_eq!(nfc, "\u{00E9}.\u{674E}");
    }

    #[test]
    fn 代码区全角标点归一化为半角() {
        let src = "让 a＝1，b：2；c！？（d）｛e｝【f】“g”‘h’";
        // 注意：全角等号“＝”不在归一化范围，应原样保留
        let out = normalize_fullwidth(src);
        assert_eq!(out, "让 a＝1,b:2;c!?(d){e}[f]\"g\"'h'");
    }

    #[test]
    fn 字符串内全角标点不归一化() {
        let src = "让 x = \"，；：！？（）\"；";
        let out = normalize_fullwidth(src);
        assert_eq!(out, "让 x = \"，；：！？（）\";");
    }

    #[test]
    fn 字符串内转义引号不结束字符串() {
        let src = "让 x = \"a\\\"，b\"；";
        let out = normalize_fullwidth(src);
        assert_eq!(out, "让 x = \"a\\\"，b\";");
    }

    #[test]
    fn 行注释内全角标点不归一化() {
        let src = "让 x = 1； // 注释：全角，保留；\n让 y = 2；";
        let out = normalize_fullwidth(src);
        assert_eq!(out, "让 x = 1; // 注释：全角，保留；\n让 y = 2;");
    }

    #[test]
    fn 块注释内全角标点不归一化() {
        let src = "/* 块注释，：； */ 让 x = 1；";
        let out = normalize_fullwidth(src);
        assert_eq!(out, "/* 块注释，：； */ 让 x = 1;");
        // 块注释跨行
        let src2 = "/* 第一行，\n第二行； */ 让 y = 2；";
        let out2 = normalize_fullwidth(src2);
        assert_eq!(out2, "/* 第一行，\n第二行； */ 让 y = 2;");
    }

    #[test]
    fn 代码区全角空格与不间断空格替换为半角() {
        let src = "让\u{3000}x\u{00A0}= 1；";
        let out = normalize_fullwidth(src);
        assert_eq!(out, "让 x = 1;");
    }

    #[test]
    fn 字符串内全角空格保留() {
        let src = "让 s = \"a\u{3000}b\"；";
        let out = normalize_fullwidth(src);
        assert_eq!(out, "让 s = \"a\u{3000}b\";");
    }

    #[test]
    fn 未闭合字符串与注释不会panic() {
        let _ = normalize_fullwidth("\"未闭合，");
        let _ = normalize_fullwidth("/* 未闭合，");
        let _ = normalize_fullwidth("// 行尾");
    }

    #[test]
    fn source_map_多行字节偏移() {
        let sm = SourceMap::new("测试.李", "abc\ndef\n".to_string());
        assert_eq!(sm.span_to_line_col(Span { start: 0, end: 1 }), (1, 1));
        assert_eq!(sm.span_to_line_col(Span { start: 4, end: 5 }), (2, 1));
        assert_eq!(sm.span_to_line_col(Span { start: 6, end: 7 }), (2, 3));
    }

    #[test]
    fn source_map_中文字符列号按字符计数() {
        // “第一行” 三个中文字符共 9 字节，换行符在第 10 字节（索引 9）
        let text = "第一行\nx中y".to_string();
        // 字节：第0-2 第，3-5 一，6-2 8 行，9 = '\n'，10..x(1) 11..中(3字节) 14..y
        let sm = SourceMap::new("测试.李", text);
        // 第 2 行：'x' 第 1 列，'中' 第 2 列，'y' 第 3 列
        assert_eq!(sm.span_to_line_col(Span { start: 10, end: 11 }), (2, 1));
        assert_eq!(sm.span_to_line_col(Span { start: 11, end: 14 }), (2, 2));
        assert_eq!(sm.span_to_line_col(Span { start: 14, end: 15 }), (2, 3));
        // 第 1 行中“行”字的起始偏移为 6，列号应为 3（按字符）
        assert_eq!(sm.span_to_line_col(Span { start: 6, end: 9 }), (1, 3));
    }

    #[test]
    fn source_map_行文本读取() {
        let sm = SourceMap::new("测试.李", "甲乙\n丙丁\n".to_string());
        assert_eq!(sm.line_text(1), Some("甲乙"));
        assert_eq!(sm.line_text(2), Some("丙丁"));
        assert_eq!(sm.line_text(3), Some("")); // 末行换行符后的空行
        assert_eq!(sm.line_text(4), None);
    }

    #[test]
    fn source_map_偏移越界被截断() {
        let sm = SourceMap::new("测试.李", "abc".to_string());
        assert_eq!(
            sm.span_to_line_col(Span {
                start: 999,
                end: 1000
            }),
            (1, 4)
        );
    }
}
