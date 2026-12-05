//! 李语言编译驱动器

/// 编译入口：读取源码，依次执行词法、语法、代码生成与 ELF 写出
pub fn compile(
    path: &std::path::Path,
    out: &std::path::Path,
) -> Result<(), Vec<li_diagnostic::Diagnostic>> {
    todo!()
}
