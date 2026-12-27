//! li 编译器命令行入口。
//! 子命令：build / run / test / vm / audit / targets / version

use li_seed::driver;
use std::path::PathBuf;

fn work_root() -> PathBuf {
    if let Ok(r) = std::env::var("LI_ROOT") {
        let p = PathBuf::from(r);
        if p.join("targets").exists() || p.join("libs").exists() {
            return p;
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = work_root();
    let code = if args.is_empty() {
        print_help();
        0
    } else {
        match args[0].as_str() {
            "build" => driver::cmd_build(&args[1..], &root),
            "run" => driver::cmd_run(&args[1..], &root),
            "vm" => driver::cmd_vm(&args[1..], &root),
            "emu" => driver::cmd_emu(&args[1..], &root),
            "audit" => driver::cmd_audit(&args[1..], &root),
            "targets" => driver::cmd_targets(&args[1..], &root),
            "tokens" => driver::cmd_tokens(&args[1..], &root),
            "ast" => driver::cmd_ast(&args[1..], &root),
            "asm" => driver::cmd_asm(&args[1..], &root),
            "caps" => {
                print!("{}", li_seed::object::caps_table());
                0
            }
            "objinfo" => {
                if args.len() < 2 {
                    eprintln!("用法：li objinfo <对象文件>");
                    2
                } else {
                    match std::fs::read(&args[1]) {
                        Ok(bytes) => match li_seed::object::parse_object(&bytes) {
                            Ok(obj) => {
                                print!("{}", obj.summary());
                                0
                            }
                            Err(e) => {
                                eprintln!("对象解析失败：{}", e);
                                1
                            }
                        },
                        Err(e) => {
                            eprintln!("读取失败：{}", e);
                            1
                        }
                    }
                }
            }
            "version" | "--version" | "-V" => driver::cmd_version(),
            "test" => {
                let mut verbose = false;
                let mut path: Option<String> = None;
                let mut json_out: Option<String> = None;
                let mut i = 1;
                while i < args.len() {
                    match args[i].as_str() {
                        "-v" | "--verbose" => verbose = true,
                        "--json" => {
                            i += 1;
                            if i < args.len() {
                                json_out = Some(args[i].clone());
                            }
                        }
                        s if !s.starts_with('-') && path.is_none() => path = Some(s.to_string()),
                        other => {
                            eprintln!("未知参数：{}", other);
                            std::process::exit(2);
                        }
                    }
                    i += 1;
                }
                driver::cmd_test(path.as_deref(), &root, verbose, json_out.as_deref())
            }
            "help" | "--help" | "-h" => {
                print_help();
                0
            }
            other => {
                eprintln!("未知子命令：{}", other);
                print_help();
                2
            }
        }
    };
    std::process::exit(code);
}

fn print_help() {
    println!("li 种子编译器（M1 施工段）");
    println!("用法：");
    println!("  li build <源文件或包目录> [--target bytecode|aarch64-apple-darwin] [-o 输出] [--policy forbid|warn|allow]");
    println!("                            [--unsafe-report 报告.json] [--emit-asm] [-v]");
    println!("  li run <源文件.li> [--policy X]          编译为字节码并启动独立 VM 进程执行");
    println!("  li test [路径] [-v] [--json 报告.json]   完整编译→链接→启动新进程→运行→退出");
    println!("  li vm <镜像.libc> [--disasm]            直接执行/反汇编字节码镜像");
    println!("  li emu <Mach-O 可执行文件>              用内置 AArch64 模拟器交叉验证原生产物");
    println!("  li audit <源文件或包目录> [--policy X] [--out 报告.json] [--fail-on-unsafe]");
    println!("  li targets [--json]                     列出/校验目标注册表");
    println!("  li tokens <源文件.li>                   输出规范化 token 流（M3 li 前端词法差分参考）");
    println!("  li caps                                 打印后端能力声明表（对象格式/架构/支持能力/最大实参）");
    println!("  li objinfo <对象文件>                   用统一对象抽象层解析 Mach-O/ELF64 对象并打印节/符号/重定位");
    println!("  li version                              版本信息");
    println!("请在 li 工程根目录运行（或设置环境变量 LI_ROOT 指向工程根目录）。");
}