//! 源码位置与区间定义。
//!
//! 源码位置与区间定义：字节偏移加上从 1 开始的行列位置。

/// 源码中的一个半开区间 `[start, end)`，附带行列信息。
///
/// `start` / `end` 是字节偏移（`end` 不含），`start_line` / `start_col` /
/// `end_line` / `end_col` 从 1 开始计数；列按 Unicode 标量（字符）计数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Span {
    /// 文件标识；M1 中单文件使用 0。
    pub file_id: u32,
    /// 起始字节偏移（包含）。
    pub start: u32,
    /// 结束字节偏移（不包含）。
    pub end: u32,
    /// 起始行号（1-based）。
    pub start_line: u32,
    /// 起始列号（1-based，按 Unicode 标量计数）。
    pub start_col: u32,
    /// 结束行号（1-based）。
    pub end_line: u32,
    /// 结束列号（1-based，按 Unicode 标量计数）。
    pub end_col: u32,
}

impl Span {
    /// 构造一个 Span。
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        file_id: u32,
        start: u32,
        end: u32,
        start_line: u32,
        start_col: u32,
        end_line: u32,
        end_col: u32,
    ) -> Self {
        Self {
            file_id,
            start,
            end,
            start_line,
            start_col,
            end_line,
            end_col,
        }
    }

    /// 区间的字节长度。
    pub const fn len(&self) -> u32 {
        self.end.saturating_sub(self.start)
    }

    /// 区间是否为空（例如文件末尾的 `Eof` Token）。
    pub const fn is_empty(&self) -> bool {
        self.start == self.end
    }
}
