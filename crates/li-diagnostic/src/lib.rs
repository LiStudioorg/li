//! 李语言诊断信息与渲染
//!
//! 诊断信息携带源码区间、错误码与中文消息，`render` 将诊断列表渲染为
//! 带行列号、源码片段与高亮下划线的中文错误提示，多个诊断之间用空行分隔。

/// 诊断信息，携带源码区间、错误码与中文消息
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub span: li_source::Span,
    pub code: &'static str,
    pub message: String,
}

impl Diagnostic {
    /// 构造一条诊断
    pub fn new(span: li_source::Span, code: &'static str, message: String) -> Self {
        Self { span, code, message }
    }
}

/// 将诊断渲染为带行列号的中文错误信息
///
/// 每个诊断的输出格式：
/// ```text
/// 错误 [错误码]: 简明原因
///   --> 文件名:行号:列号
///    |
/// 行号 | 源码该行内容
///    |    ^^^
/// ```
/// 多个诊断之间用 `\n\n` 分隔；单个诊断内部以 `\n` 连接。
pub fn render(diagnostics: &[Diagnostic], source: &li_source::SourceMap) -> String {
    let blocks: Vec<String> = diagnostics
        .iter()
        .map(|diag| render_one(diag, source))
        .collect();
    blocks.join("\n\n")
}

/// 渲染单条诊断
fn render_one(diag: &Diagnostic, source: &li_source::SourceMap) -> String {
    let (line, col) = source.span_to_line_col(diag.span);
    let line_text = source.line_text(line).unwrap_or("").to_string();
    let gutter = line.to_string();
    let width = gutter.len();

    // 计算下划线（^）长度：span 在该行内的字符数，至少 1 个
    let text = source.text();
    let span_char_len = text
        .get(diag.span.start..diag.span.end)
        .map(|s| s.chars().count())
        .unwrap_or(1);
    let line_char_len = line_text.chars().count();
    let caret_len = span_char_len
        .min(line_char_len.saturating_sub(col - 1))
        .max(1);

    let pad = " ".repeat(col.saturating_sub(1));
    let carets = "^".repeat(caret_len);

    let header = format!("错误 [{}]: {}", diag.code, diag.message);
    let arrow = format!(
        "{:width$}--> {}:{}:{}",
        "",
        source.path(),
        line,
        col,
        width = width.saturating_sub(1) + 1
    );
    let bar = format!("{} |", " ".repeat(width));
    let text_line = format!("{} | {}", gutter, line_text);
    let caret_line = format!("{} | {}{}", " ".repeat(width), pad, carets);

    [header, arrow, bar, text_line, caret_line].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use li_source::{SourceMap, Span};

    fn sample_source() -> SourceMap {
        SourceMap::new("示例.李", "让 a = 1；\n让 b = “二”；\n".to_string())
    }

    #[test]
    fn 诊断构造函数() {
        let d = Diagnostic::new(Span { start: 0, end: 1 }, "E0001", "测试错误".to_string());
        assert_eq!(d.code, "E0001");
        assert_eq!(d.message, "测试错误");
        assert_eq!(d.span, Span { start: 0, end: 1 });
    }

    #[test]
    fn 渲染包含文件名行列号与源码行() {
        let source = sample_source();
        // 定位第二行“二”字："让 b = “二”；" 中“二”的字节偏移
        let text = source.text();
        let idx = text.find('二').expect("应包含‘二’");
        let diag = Diagnostic::new(
            Span { start: idx, end: idx + '二'.len_utf8() },
            "E0002",
            "不允许的字符".to_string(),
        );
        let out = render(&[diag], &source);
        assert!(out.contains("错误 [E0002]: 不允许的字符"), "输出应包含错误码与消息:\n{out}");
        assert!(out.contains("--> 示例.李:2:"), "输出应指明文件与行列:\n{out}");
        assert!(out.contains("2 | 让 b = “二”；"), "输出应包含源码行:\n{out}");
        assert!(out.contains('^'), "输出应包含高亮符号:\n{out}");
    }

    #[test]
    fn 渲染的列号按字符计数() {
        let source = SourceMap::new("a.李", "甲乙丙".to_string());
        // “丙”从字节 6 开始，是第 3 个字符
        let diag = Diagnostic::new(
            Span { start: 6, end: 9 },
            "E0003",
            "测试".to_string(),
        );
        let out = render(&[diag], &source);
        assert!(out.contains("a.李:1:3"), "列号应为 3:\n{out}");
        // 下划线行中 ^ 的位置：前导空格数 = 列号 - 1 = 2
        let caret_line = out.lines().last().unwrap();
        let caret_pos = caret_line.find('^').unwrap();
        let bar_end = caret_line.find('|').unwrap() + 1;
        assert_eq!(caret_pos - bar_end - 1, 2, "^ 应位于第 3 列:\n{out}");
    }

    #[test]
    fn 渲染中文行列() {
        let source = SourceMap::new("b.李", "甲乙\n丙丁\n".to_string());
        let text = source.text();
        let idx = text.find('丁').unwrap();
        let diag = Diagnostic::new(
            Span { start: idx, end: idx + '丁'.len_utf8() },
            "E0004",
            "示例".to_string(),
        );
        let out = render(&[diag], &source);
        assert!(out.contains("b.李:2:2"), "应定位到第 2 行第 2 列:\n{out}");
        assert!(out.contains("2 | 丙丁"), "应包含第 2 行内容:\n{out}");
    }

    #[test]
    fn 多个诊断用空行分隔() {
        let source = sample_source();
        let text = source.text();
        let i1 = text.find('a').unwrap();
        let i2 = text.find('b').unwrap();
        let d1 = Diagnostic::new(Span { start: i1, end: i1 + 1 }, "E0001", "甲".to_string());
        let d2 = Diagnostic::new(Span { start: i2, end: i2 + 1 }, "E0002", "乙".to_string());
        let out = render(&[d1, d2], &source);
        assert!(out.contains("\n\n"), "多个诊断之间应以空行分隔:\n{out}");
        assert!(out.contains("[E0001]"), "应包含第一个诊断:\n{out}");
        assert!(out.contains("[E0002]"), "应包含第二个诊断:\n{out}");
    }

    #[test]
    fn 空诊断列表渲染为空字符串() {
        let source = sample_source();
        assert_eq!(render(&[], &source), "");
    }
}
