//! 李语言源码映射与全角归一化

/// 源码映射表，保存文件路径、原文与行列换算所需信息
pub struct SourceMap;

/// 源码区间，使用字节偏移
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl SourceMap {
    /// 创建源码映射表
    pub fn new(path: impl Into<String>, text: String) -> Self {
        todo!()
    }

    /// 将字节区间转换为从 1 开始的行号与列号
    pub fn span_to_line_col(&self, span: Span) -> (usize, usize) {
        todo!()
    }
}

/// 将全角标点归一化为半角，字符串与注释内部不归一化
pub fn normalize_fullwidth(input: &str) -> String {
    todo!()
}
