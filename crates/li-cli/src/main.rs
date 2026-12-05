//! 命令行入口，解析参数并调用 li_driver::compile
//! 用法：li 构建 <file.li> -o <out>

use std::process::ExitCode;

/// 命令行入口
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    // 期望参数：li 构建 <file.li> -o <out>
    if args.len() != 5 || args[1] != "构建" || args[3] != "-o" {
        eprintln!("用法：li 构建 <file.li> -o <out>");
        return ExitCode::from(2);
    }
    let input = std::path::Path::new(&args[2]);
    let output = std::path::Path::new(&args[4]);
    match li_driver::compile(input, output) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_diagnostics) => {
            // 批次 0 尚未实现诊断渲染，此处仅提示失败
            eprintln!("编译失败");
            ExitCode::from(1)
        }
    }
}
