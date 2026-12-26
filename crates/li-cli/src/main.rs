//! “李 / li”语言命令行驱动：`check`、`build`、`version` 与帮助。
//!
//! 编译流水线完全在进程内完成：词法/语法 (`li-parser`) → 类型检查 (`li-types`)
//! → 借用检查 (`li-borrow`) → LIR 降级 (`li-lir`) → x86-64 机器码
//! (`li-codegen-x86_64`) → 自研链接 (`li-linker`) + 运行时 (`li-runtime`) →
//! ELF64 写出 (`li-elf`)。不调用任何外部编译器、汇编器或链接器。

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use li_borrow::check_borrow;
use li_codegen_x86_64::compile_program;
use li_hir::HirProgram;
use li_linker::link;
use li_lir::lower_program;
use li_parser::{parse, Program};
use li_types::type_check_with_config;

/// 总索引文件：声明大分组顺序、默认加载策略与全部库包状态。
const INDEX_FILE: &str = "官方库.toml";

const VERSION: &str = "li 0.1.0";

const HELP: &str = "\
li 0.1.0 — “李 / li”语言 M3 编译器（纯 Rust 生成原生 x86-64 Linux ELF）

用法 / Usage:
  li check <文件.li> [选项]                仅做词法/语法/类型/借用检查
                                           Lex, parse, type-check and borrow-check only
  li build <文件.li> [-o <输出>] [选项]    编译为可执行文件（默认 a.out）
                                           Build an executable (default: a.out)
  li version                               打印版本 / Print version
  li --help                                显示帮助 / Show this help

构建与检查选项 / Build and check options:
  -o <输出>              指定输出文件路径 / Set output path (default: a.out)
  --emit-lir             将可读 LIR 打印到标准输出后继续构建
                         Print readable LIR to stdout, then continue building
  --emit-elf             构建后输出 ELF 文件路径 / Report the ELF output path
  --无分配库 / --仅核心库 仅加载核心库（不加载分配库）/ Core library only (no alloc)
  --无标准库 / --no-std  M3 等价默认 core+alloc（标准库开关保留给后续里程碑）
                         In M3 equivalent to default core+alloc (reserved for later)
  --特性 <名字>          启用条件编译特性 / Enable a conditional-compilation feature

说明 / Notes:
  - M3 支持泛型（列表<T>/选项<T>/恒等<T>/用户泛型函数与结构体）、内建接口约束、
    堆字符串/切片、装箱/共享指针/原子共享指针/单元/引用单元、集合/字典，
    动态 格式!/format! 与 打印!/print!，以及借用/移动/析构检查。
  - 用户自定义接口静态分发、闭包、迭代器链、`?`/结果、线程/通道/锁、
    FFI/内联汇编/用户宏与多架构等报 `Mx 支持`。
  - 生成的程序入口为 主，退出码取其返回值低 8 位（未返回时默认 0）。
";

struct Options {
    input: String,
    output: String,
    emit_lir: bool,
    emit_elf: bool,
    features: BTreeSet<String>,
    alloc: bool,
}

struct CheckOptions {
    input: String,
    features: BTreeSet<String>,
    alloc: bool,
}

enum Command {
    Help,
    Version,
    Check(CheckOptions),
    Build(Options),
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(1)
        }
    }
}

fn run() -> Result<ExitCode, String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let command = parse_command(&args)?;
    match command {
        Command::Help => {
            print!("{HELP}");
            Ok(ExitCode::SUCCESS)
        }
        Command::Version => {
            println!("{VERSION}");
            Ok(ExitCode::SUCCESS)
        }
        Command::Check(options) => {
            let source = read_source(&options.input)?;
            if front_end(&options.input, &source, &options.features, options.alloc).is_err() {
                return Ok(ExitCode::from(1));
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Build(options) => build(&options),
    }
}

fn parse_command(args: &[String]) -> Result<Command, String> {
    let Some(first) = args.first() else {
        return Ok(Command::Help);
    };
    match first.as_str() {
        "help" | "--help" | "-h" => Ok(Command::Help),
        "version" | "--version" | "-V" => Ok(Command::Version),
        "check" => parse_check_args(&args[1..]),
        "build" => parse_build_args(&args[1..]),
        other => Err(format!(
            "li: 未知命令或参数 '{other}' (unknown command or argument '{other}')\n运行 `li --help` 查看用法 (run `li --help` for usage)"
        )),
    }
}

fn parse_check_args(args: &[String]) -> Result<Command, String> {
    let mut input: Option<String> = None;
    let mut features = BTreeSet::new();
    let mut alloc = true;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if arg == "--无分配库" || arg == "--仅核心库" || arg == "--no-alloc" || arg == "--core-only"
        {
            alloc = false;
        } else if arg == "--无标准库" || arg == "--no-std" {
            // M3 没有独立 std；默认即 core+alloc，此开关保留给 M6。
        } else if arg == "--特性" || arg == "--feature" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err(format!(
                    "li check: 选项 '{arg}' 缺少特性名 (option '{arg}' requires a feature name)"
                ));
            };
            features.insert(value.clone());
        } else if arg.starts_with('-') {
            return Err(format!(
                "li check: 不支持的选项 '{arg}' (unsupported option '{arg}')"
            ));
        } else if input.is_some() {
            return Err(
                "li check: 只能指定一个源文件 (exactly one source file may be specified)"
                    .to_string(),
            );
        } else {
            input = Some(arg.clone());
        }
        index += 1;
    }
    let Some(input) = input else {
        return Err("li check: 缺少源文件参数 (missing source file argument)".to_string());
    };
    Ok(Command::Check(CheckOptions {
        input,
        features,
        alloc,
    }))
}

fn parse_build_args(args: &[String]) -> Result<Command, String> {
    let mut input: Option<String> = None;
    let mut output: Option<String> = None;
    let mut emit_lir = false;
    let mut emit_elf = false;
    let mut features = BTreeSet::new();
    let mut alloc = true;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--无分配库" | "--仅核心库" | "--no-alloc" | "--core-only" => alloc = false,
            "--无标准库" | "--no-std" => {}
            "-o" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    return Err(
                        "li build: 选项 '-o' 缺少输出路径 (option '-o' requires an output path)"
                            .to_string(),
                    );
                };
                if output.is_some() {
                    return Err(
                        "li build: 选项 '-o' 只能指定一次 (option '-o' may only be specified once)"
                            .to_string(),
                    );
                }
                output = Some(value.clone());
            }
            "--特性" | "--feature" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    return Err(format!(
                        "li build: 选项 '{arg}' 缺少特性名 (option '{arg}' requires a feature name)"
                    ));
                };
                features.insert(value.clone());
            }
            "--emit-lir" => emit_lir = true,
            "--emit-elf" => emit_elf = true,
            other if other.starts_with('-') => {
                return Err(format!(
                    "li build: 不支持的选项 '{other}' (unsupported option '{other}')"
                ));
            }
            _ => {
                if input.is_some() {
                    return Err(
                        "li build: 只能指定一个源文件 (exactly one source file may be specified)"
                            .to_string(),
                    );
                }
                input = Some(arg.clone());
            }
        }
        index += 1;
    }
    let Some(input) = input else {
        return Err("li build: 缺少源文件参数 (missing source file argument)".to_string());
    };
    Ok(Command::Build(Options {
        input,
        output: output.unwrap_or_else(|| "a.out".to_string()),
        emit_lir,
        emit_elf,
        features,
        alloc,
    }))
}

fn read_source(path: &str) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| {
        format!("li: 无法读取源文件 '{path}': {error} (cannot read source file '{path}': {error})")
    })
}

fn print_diagnostic(file: &str, line: u32, col: u32, zh: &str, en: &str) {
    eprintln!("{file}:{line}:{col}: {zh} ({en})");
}

/// 官方库大分组索引项（来自 `libs/官方库.toml`）。
struct IndexGroup {
    name: String,
    order: usize,
    default_load: bool,
    packages: Vec<String>,
}

/// 定位 `libs/官方库.toml` 所在目录（当前目录、工作区相对、可执行文件相对）。
fn official_root() -> Result<PathBuf, String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        let local_libs = cwd.join("libs");
        // 当前目录存在 libs 目录时以其为准，即使缺少总索引也要明确报错。
        if local_libs.is_dir() {
            return Ok(local_libs);
        }
    }
    candidates.push(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("libs"),
    );
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("libs"));
            candidates.push(dir.join("..").join("libs"));
            candidates.push(dir.join("..").join("..").join("..").join("libs"));
        }
    }
    for candidate in &candidates {
        if candidate.join(INDEX_FILE).is_file() {
            return Ok(candidate.clone());
        }
    }
    Err(format!(
        "li: 找不到官方库总索引 libs/{INDEX_FILE} (cannot locate official library index libs/{INDEX_FILE})"
    ))
}

fn quoted_values(line: &str) -> Vec<String> {
    let mut values = Vec::new();
    let mut chars = line.chars();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            let mut value = String::new();
            for next in chars.by_ref() {
                if next == '"' {
                    break;
                }
                value.push(next);
            }
            values.push(value);
        }
    }
    values
}

fn quoted_or_bracket_values(line: &str) -> Vec<String> {
    let mut values = quoted_values(line);
    if values.is_empty() {
        if let Some((_, rest)) = line.split_once('=') {
            let rest = rest.trim();
            if rest.starts_with('[') && rest.ends_with(']') {
                for part in rest[1..rest.len() - 1].split(',') {
                    let value = part.trim();
                    if !value.is_empty() {
                        values.push(value.trim_matches('"').to_string());
                    }
                }
            }
        }
    }
    values
}

/// 解析总索引中的 `[分组.X]` 段。
fn parse_index(source: &str) -> Result<Vec<IndexGroup>, String> {
    let mut groups: Vec<IndexGroup> = Vec::new();
    let mut current: Option<IndexGroup> = None;
    for raw in source.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            if let Some(group) = current.take() {
                groups.push(group);
            }
            let section = &line[1..line.len() - 1];
            if let Some(name) = section.strip_prefix("分组.") {
                current = Some(IndexGroup {
                    name: name.to_string(),
                    order: usize::MAX,
                    default_load: false,
                    packages: Vec::new(),
                });
            }
            continue;
        }
        let Some(group) = current.as_mut() else {
            continue;
        };
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "顺序" => {
                group.order = value.trim().parse::<usize>().map_err(|_| {
                    format!(
                        "li: 官方库总索引中的 分组.{}.顺序 非法 (invalid group order)",
                        group.name
                    )
                })?;
            }
            "默认加载" => group.default_load = value.trim() == "true",
            "包" => group.packages = quoted_or_bracket_values(value),
            _ => {}
        }
    }
    if let Some(group) = current.take() {
        groups.push(group);
    }
    if groups.is_empty() {
        return Err(
            "li: 官方库总索引 libs/官方库.toml 未声明任何 [分组.名字] (no groups declared in official library index)"
                .to_string(),
        );
    }
    groups.sort_by_key(|group| group.order);
    Ok(groups)
}

/// 解析 Li 语言包清单 `li.toml`，校验包名/分组并返回 `[模块] 文件` 顺序。
fn parse_manifest(source: &str, package: &str, group: &str) -> Result<Vec<String>, String> {
    let mut name = None;
    let mut manifest_group = None;
    let mut entry = None;
    let mut files: Vec<String> = Vec::new();
    for raw in source.lines() {
        let line = raw.trim();
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            let vals = quoted_values(value);
            match key {
                "名字" => name = vals.first().cloned(),
                "分组" => manifest_group = vals.first().cloned(),
                "入口" => entry = vals.first().cloned(),
                "文件" => files = vals,
                _ => {}
            }
        }
    }
    if name.as_deref() != Some(package) {
        return Err(format!(
            "li: 库包清单 li.toml 的 名字 应为 '{package}' (package manifest 名字 mismatch)"
        ));
    }
    if manifest_group.as_deref() != Some(group) {
        return Err(format!(
            "li: 库包 '{package}' 的 li.toml 分组 应为 '{group}' (package manifest 分组 mismatch)"
        ));
    }
    if files.is_empty() {
        if let Some(ref entry) = entry {
            files.push(entry.clone());
        } else {
            return Err(format!(
                "li: 库包 '{package}' 的 li.toml 缺少 [模块] 入口/文件 (missing module entry/files)"
            ));
        }
    }
    if let Some(entry) = entry {
        if !files.iter().any(|file| file == &entry) {
            return Err(format!(
                "li: 库包 '{package}' 的入口 '{entry}' 未包含在 [模块] 文件 列表中 (manifest entry is not in 文件 list)"
            ));
        }
    }
    Ok(files)
}

fn load_library(
    group: &str,
    packages: &[String],
    target: &mut Option<Program>,
) -> Result<(), String> {
    let root = official_root()?;
    let group_dir = root.join(group);
    for package in packages {
        let pkg_dir = group_dir.join(package);
        let manifest_path = pkg_dir.join("li.toml");
        if !manifest_path.is_file() {
            return Err(format!(
                "li: 找不到库包清单 '{}' (cannot find package manifest '{}')",
                manifest_path.display(),
                manifest_path.display()
            ));
        }
        let manifest = fs::read_to_string(&manifest_path).map_err(|error| {
            format!(
                "li: 无法读取库包清单 '{}': {error} (cannot read package manifest '{}': {error})",
                manifest_path.display(),
                manifest_path.display()
            )
        })?;
        let files = parse_manifest(&manifest, package, group)
            .map_err(|message| format!("{message}（{}）", manifest_path.display()))?;
        for rel in files {
            if rel.contains("..") || rel.starts_with('/') {
                return Err(format!(
                    "li: 库包 '{package}' 的入口路径非法 '{rel}' (invalid module path in manifest)"
                ));
            }
            let path = pkg_dir.join(&rel);
            if !path.is_file() {
                return Err(format!(
                    "li: 库包 '{package}' 的清单指向不存在的源码 '{}' (manifest points to missing source '{}')",
                    path.display(),
                    path.display()
                ));
            }
            let source = fs::read_to_string(&path).map_err(|error| {
                format!(
                    "li: 无法读取官方{group}库文件 '{}': {error} (cannot read {group} library file '{}': {error})",
                    path.display(),
                    path.display()
                )
            })?;
            let (program, parse_errors) = parse(&source, 0);
            if !parse_errors.is_empty() {
                for error in &parse_errors {
                    print_diagnostic(
                        &path.display().to_string(),
                        error.span.start_line,
                        error.span.start_col,
                        &error.message_zh,
                        &error.message_en,
                    );
                }
                return Err(format!("{group} library parse failed"));
            }
            match target {
                Some(existing) => existing.items.extend(program.items),
                None => *target = Some(program),
            }
        }
    }
    Ok(())
}

fn front_end(
    file: &str,
    source: &str,
    features: &BTreeSet<String>,
    alloc: bool,
) -> Result<HirProgram, ()> {
    let (user_program, parse_errors) = parse(source, 0);
    if !parse_errors.is_empty() {
        for error in &parse_errors {
            print_diagnostic(
                file,
                error.span.start_line,
                error.span.start_col,
                &error.message_zh,
                &error.message_en,
            );
        }
        return Err(());
    }
    let root = match official_root() {
        Ok(root) => root,
        Err(message) => {
            eprintln!("{message}");
            return Err(());
        }
    };
    let index_source = match fs::read_to_string(root.join(INDEX_FILE)) {
        Ok(source) => source,
        Err(error) => {
            eprintln!(
                "li: 无法读取官方库总索引 '{}': {error} (cannot read official library index: {error})",
                root.join(INDEX_FILE).display()
            );
            return Err(());
        }
    };
    let groups = match parse_index(&index_source) {
        Ok(groups) => groups,
        Err(message) => {
            eprintln!("{message}");
            return Err(());
        }
    };
    let mut merged: Option<Program> = None;
    for group in groups {
        if !group.default_load {
            continue;
        }
        if group.name == "分配" && !alloc {
            continue;
        }
        if group.name != "核心" && group.name != "分配" {
            continue;
        }
        if let Err(message) = load_library(&group.name, &group.packages, &mut merged) {
            if !message.ends_with("parse failed") {
                eprintln!("{message}");
            }
            return Err(());
        }
    }
    let mut merged = merged.ok_or_else(|| {
        eprintln!("li: 官方核心库为空 (official core library is empty)");
    })?;
    merged.items.extend(user_program.items);
    merged.span = user_program.span;

    let (hir, type_errors) = type_check_with_config(&merged, features, alloc);
    if !type_errors.is_empty() {
        for error in &type_errors {
            print_diagnostic(
                file,
                error.span.start_line,
                error.span.start_col,
                &error.message_zh,
                &error.message_en,
            );
        }
        return Err(());
    }

    let borrow_errors = check_borrow(&hir);
    if !borrow_errors.is_empty() {
        for error in &borrow_errors {
            print_diagnostic(
                file,
                error.span.start_line,
                error.span.start_col,
                &error.message_zh,
                &error.message_en,
            );
        }
        return Err(());
    }

    Ok(hir)
}

fn build(options: &Options) -> Result<ExitCode, String> {
    let source = read_source(&options.input)?;
    let Ok(hir) = front_end(&options.input, &source, &options.features, options.alloc) else {
        return Ok(ExitCode::from(1));
    };

    let lir = match lower_program(&hir) {
        Ok(lir) => lir,
        Err(error) => {
            print_diagnostic(
                &options.input,
                error.span.start_line,
                error.span.start_col,
                &error.message_zh,
                &error.message_en,
            );
            return Ok(ExitCode::from(1));
        }
    };

    if options.emit_lir {
        print!("{}", lir.to_text());
    }

    let object = match compile_program(&lir) {
        Ok(object) => object,
        Err(error) => {
            eprintln!(
                "li: 代码生成失败: {} ({})",
                error.message_zh, error.message_en
            );
            return Ok(ExitCode::from(1));
        }
    };

    let image = match link(&object) {
        Ok(image) => image,
        Err(error) => {
            eprintln!("li: 链接失败: {} ({})", error.message_zh, error.message_en);
            return Ok(ExitCode::from(1));
        }
    };

    write_executable(&options.output, &image.bytes)?;
    if options.emit_elf {
        println!("ELF: {}", options.output);
    }
    Ok(ExitCode::SUCCESS)
}

fn write_executable(path: &str, bytes: &[u8]) -> Result<(), String> {
    fs::write(path, bytes).map_err(|error| format!("li: 无法写入输出文件 '{path}': {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let permissions = fs::Permissions::from_mode(0o755);
        fs::set_permissions(Path::new(path), permissions)
            .map_err(|error| format!("li: 无法设置可执行权限 '{path}': {error}"))?;
    }
    Ok(())
}
