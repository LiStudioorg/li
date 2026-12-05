//! 李语言诊断信息与渲染

/// 诊断信息，携带源码区间、错误码与中文消息
pub struct Diagnostic {
    pub span: li_source::Span,
    pub code: &'static str,
    pub message: String,
}

/// 将诊断渲染为带行列号的中文错误信息
pub fn render(diagnostics: &[Diagnostic], source: &li_source::SourceMap) -> String {
    todo!()
}
