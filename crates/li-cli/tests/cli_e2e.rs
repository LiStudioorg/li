//! li-cli 端到端集成测试：命令行、诊断、ELF 构建与 qemu 执行验收。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("li-cli-e2e-{}-{}-{id}", std::process::id(), tag));
        fs::create_dir_all(&path).expect("创建临时目录失败");
        Self { path }
    }

    fn write(&self, name: &str, contents: &str) -> PathBuf {
        let path = self.path.join(name);
        fs::write(&path, contents).expect("写入测试源文件失败");
        path
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn li_bin() -> &'static str {
    env!("CARGO_BIN_EXE_li")
}

fn run_li(cwd: &Path, args: &[&str]) -> Output {
    Command::new(li_bin())
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("启动 li 失败")
}

fn stdout_text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr_text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// 在构建主机上运行生成的 x86-64 ELF（非 x86-64 主机通过 qemu-x86_64 执行）。
fn run_generated(binary: &Path) -> Output {
    let mut command = if std::env::consts::ARCH == "x86_64" {
        Command::new(binary)
    } else {
        let mut qemu = Command::new("qemu-x86_64");
        qemu.arg(binary);
        qemu
    };
    command
        .stdin(Stdio::null())
        .output()
        .expect("启动生成的 x86-64 程序失败（请确认 qemu-x86_64 可用）")
}

fn build_and_run(temp: &TempDir, name: &str, source: &str) -> (PathBuf, Output) {
    let source_path = temp.write(&format!("{name}.li"), source);
    let output_path = temp.path().join(format!("{name}.out"));
    let result = run_li(
        temp.path(),
        &[
            "build",
            source_path.to_str().unwrap(),
            "-o",
            output_path.to_str().unwrap(),
        ],
    );
    assert!(
        result.status.success(),
        "构建 {name}.li 失败: stdout={} stderr={}",
        stdout_text(&result),
        stderr_text(&result)
    );
    let run = run_generated(&output_path);
    (output_path, run)
}

#[test]
fn version_help_and_unknown_command() {
    let temp = TempDir::new("version");
    let version = run_li(temp.path(), &["version"]);
    assert!(version.status.success());
    assert_eq!(stdout_text(&version), "li 0.1.0\n");

    for args in [&[][..], &["--help"][..], &["help"][..]] {
        let help = run_li(temp.path(), args);
        assert!(help.status.success());
        let text = stdout_text(&help);
        assert!(text.contains("用法 / Usage:"), "帮助应包含用法: {text}");
        assert!(text.contains("li check") && text.contains("li build"));
    }

    let unknown = run_li(temp.path(), &["frobnicate"]);
    assert_eq!(unknown.status.code(), Some(1));
    let err = stderr_text(&unknown);
    assert!(err.contains("未知命令或参数") && err.contains("unknown command"));
}

#[test]
fn check_accepts_valid_source_and_reports_undefined_variable() {
    let temp = TempDir::new("check");
    let ok = temp.write(
        "ok.li",
        "函数 辅助(a: 整数, b: 整数) -> 整数 { a + b }\n函数 主() -> 整数 { 辅助(1, 2) }\n",
    );
    let result = run_li(temp.path(), &["check", ok.to_str().unwrap()]);
    assert!(result.status.success(), "stderr={}", stderr_text(&result));

    let bad = temp.write(
        "bad.li",
        "函数 主() -> 整数 {\n    定义 x = 1;\n    x + 未定义变量\n}\n",
    );
    let result = run_li(temp.path(), &["check", bad.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(1));
    let err = stderr_text(&result);
    let file = bad.to_str().unwrap();
    assert!(
        err.contains(&format!("{file}:3:5:")),
        "诊断应包含文件行列: {err}"
    );
    assert!(
        err.contains("未定义变量 '未定义变量'"),
        "缺少中文消息: {err}"
    );
    assert!(
        err.contains("undefined variable '未定义变量'"),
        "缺少英文消息: {err}"
    );

    // 检查通过时不应输出诊断信息。
    assert!(stderr_text(&result).contains("未定义变量"));
}

#[test]
fn check_and_build_both_report_errors_without_creating_output() {
    let temp = TempDir::new("errors");
    // M2 允许给 `定义` 变量赋值，但 `常量` 不可变。
    let bad = temp.write(
        "assign.li",
        "函数 主() -> 整数 {\n    常量 i: 整数 = 0;\n    i = i + 1;\n    i\n}\n",
    );
    let output_path = temp.path().join("assign.out");

    let checked = run_li(temp.path(), &["check", bad.to_str().unwrap()]);
    assert_eq!(checked.status.code(), Some(1));
    let check_err = stderr_text(&checked);
    assert!(check_err.contains(".li:3:"), "诊断应带行列: {check_err}");
    assert!(
        check_err.contains("不能给不可变变量"),
        "应报告不可变赋值: {check_err}"
    );
    assert!(
        check_err.contains("cannot assign to immutable variable"),
        "英文消息缺失: {check_err}"
    );

    let built = run_li(
        temp.path(),
        &[
            "build",
            bad.to_str().unwrap(),
            "-o",
            output_path.to_str().unwrap(),
        ],
    );
    assert_eq!(built.status.code(), Some(1));
    let build_err = stderr_text(&built);
    assert!(
        build_err.contains("不能给不可变变量")
            && build_err.contains("cannot assign to immutable variable")
    );
    assert!(!output_path.exists(), "构建失败时不应生成输出文件");

    // 类型错误同样应被 check/build 拒绝。
    let type_bad = temp.write("type.li", "函数 主() -> 整数 { 如果 1 { 返回 1; }; 0 }\n");
    for command in ["check", "build"] {
        let result = run_li(temp.path(), &[command, type_bad.to_str().unwrap()]);
        assert_eq!(result.status.code(), Some(1), "{command} 应失败");
        let err = stderr_text(&result);
        assert!(err.contains("如果条件必须是布尔类型"), "{err}");
        assert!(err.contains("if condition must be bool"), "{err}");
    }
}

#[test]
fn build_default_output_chmod_emit_lir_and_emit_elf() {
    let temp = TempDir::new("emit");
    temp.write(
        "hello.li",
        "函数 方(x: 整数) -> 整数 { x * x }\n函数 主() -> 整数 {\n    打印!(\"你好，李 {}！\\n\", 方(7));\n    0\n}\n",
    );

    let result = run_li(
        temp.path(),
        &["build", "hello.li", "--emit-lir", "--emit-elf"],
    );
    assert!(
        result.status.success(),
        "构建失败: stdout={} stderr={}",
        stdout_text(&result),
        stderr_text(&result)
    );
    let out = stdout_text(&result);
    assert!(out.starts_with("; li LIR v0.1"), "应打印 LIR 文本: {out}");
    assert!(out.contains("fn 主() {"));
    assert!(out.contains("fn 方("));
    assert!(out.contains("call __li_print_i64"));
    assert!(out.contains("ELF: a.out"), "应输出 ELF 路径: {out}");

    let binary = temp.path().join("a.out");
    let bytes = fs::read(&binary).expect("应生成默认 a.out");
    assert_eq!(&bytes[..4], b"\x7fELF", "应为 ELF 魔数");
    assert_eq!(bytes[4], 2, "应为 ELF64");
    assert_eq!(bytes[5], 1, "应为小端");
    assert_eq!(u16::from_le_bytes([bytes[16], bytes[17]]), 2, "ET_EXEC");
    assert_eq!(u16::from_le_bytes([bytes[18], bytes[19]]), 62, "EM_X86_64");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&binary).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755, "输出文件权限应为 0755");
    }

    let run = run_generated(&binary);
    assert_eq!(run.status.code(), Some(0));
    assert_eq!(stdout_text(&run), "你好，李 49！\n");
    assert_eq!(stderr_text(&run), "");
}

#[test]
fn acceptance_recursion_six_args_and_default_main_exit_zero() {
    let temp = TempDir::new("acc-recursion");
    let source = r#"函数 斐波那契(n: 整数) -> 整数 {
    如果 n <= 1 { 返回 n; };
    斐波那契(n - 1) + 斐波那契(n - 2)
}
函数 六参数(a: 整数, b: 整数, c: 整数, d: 整数, e: 整数, f: 整数) -> 整数 {
    a + b * 2 + c * 3 + d * 4 + e * 5 + f * 6
}
函数 主() -> 整数 {
    打印!("fib7={} sum6={}\n", 斐波那契(7), 六参数(1, 2, 3, 4, 5, 6));
    0
}
"#;
    let (_, run) = build_and_run(&temp, "rec", source);
    assert_eq!(run.status.code(), Some(0), "stderr={}", stderr_text(&run));
    assert_eq!(stdout_text(&run), "fib7=13 sum6=91\n");

    // 省略返回类型的 主 默认退出码为 0。
    let source = "函数 主() {\n    打印!(\"void-ok\\n\");\n}\n";
    let (_, run) = build_and_run(&temp, "voidmain", source);
    assert_eq!(run.status.code(), Some(0));
    assert_eq!(stdout_text(&run), "void-ok\n");
}

#[test]
fn acceptance_for_while_short_circuit_logic_and_negative_arithmetic() {
    let temp = TempDir::new("acc-control");
    let source = r#"函数 转整数(b: 布尔) -> 整数 { 如果 b { 1 } 否则 { 0 } }
函数 循环() -> 整数 {
    定义 可变 计数 = 0;
    对于 x 在 范围(1, 10) {
        如果 x % 3 == 0 { 继续; };
        如果 x > 6 { 跳出; };
        打印!("{}", x);
        计数 = 计数 + 1;
    };
    当 假 { 打印!("never"); };
    计数
}
函数 主() -> 整数 {
    定义 n = 循环();
    打印!("|n={} ", n);
    定义 除 = 7 / 2;
    定义 负除 = -7 / 2;
    定义 负余 = -7 % 2;
    定义 正余 = 7 % -2;
    打印!("arith={} {} {} {} ", 除, 负除, 负余, 正余);
    定义 假与 = 假 并且 (1 / 0 == 0);
    定义 真或 = 真 或者 (1 / 0 == 0);
    定义 逻辑非 = 非 假与;
    打印!("logic={}{}{} ", 转整数(假与), 转整数(真或), 转整数(逻辑非));
    定义 选择值 = 如果 除 == 3 { 100 } 否则 { 200 };
    打印!("pick={} ", 选择值);
    断言!(选择值 == 100, "pick 应为 100\n");
    断言!(真);
    定义 退出 = (n + 除 + 选择值) % 256;
    打印!("exit={}\n", 退出);
    退出
}
"#;
    let (_, run) = build_and_run(&temp, "control", source);
    let out = stdout_text(&run);
    assert_eq!(
        out,
        "1245|n=4 arith=3 -3 -1 1 logic=011 pick=100 exit=107\n",
        "stderr={}",
        stderr_text(&run)
    );
    assert_eq!(run.status.code(), Some(107));
}

#[test]
fn acceptance_spill_pressure_and_negative_integer_printing() {
    let temp = TempDir::new("acc-spill");
    let too_many = r#"函数 七参数(a: 整数, b: 整数, c: 整数, d: 整数, e: 整数, f: 整数, g: 整数) -> 整数 {
    a + b + c + d + e + f + g
}
函数 主() -> 整数 { 0 }
"#;
    let bad_path = temp.write("too-many.li", too_many);
    let bad = run_li(temp.path(), &["check", bad_path.to_str().unwrap()]);
    assert_eq!(bad.status.code(), Some(1));
    assert!(
        stderr_text(&bad).contains("最多支持 6 个"),
        "{}",
        stderr_text(&bad)
    );

    let source = r#"函数 六参数(a: 整数, b: 整数, c: 整数, d: 整数, e: 整数, f: 整数) -> 整数 {
    a + b + c + d + e + f
}
函数 主() -> 整数 {
    定义 v1 = 11; 定义 v2 = 22; 定义 v3 = 33; 定义 v4 = 44;
    定义 v5 = 55; 定义 v6 = 66; 定义 v7 = 77; 定义 v8 = 88;
    打印!("vars={} {} {} {} {} {} {} {}\n", v1, v2, v3, v4, v5, v6, v7, v8);
    打印!("neg={} min={} max={} wrap={}\n", -12345, -9223372036854775807 - 1, 9223372036854775807, 9223372036854775807 +% 1);
    打印!("bits={} {} {} {} {}\n", 6 & 3, 6 | 1, 6 ^ 3, 1 << 10, 1024 >> 3);
    定义 和 = 六参数(v1, v2, v3, v4, v5, v6);
    打印!("sum={}\n", 和);
    v8
}
"#;
    let (_, run) = build_and_run(&temp, "spill", source);
    let out = stdout_text(&run);
    assert_eq!(
        out,
        "vars=11 22 33 44 55 66 77 88\nneg=-12345 min=-9223372036854775808 max=9223372036854775807 wrap=-9223372036854775808\nbits=2 7 5 1024 128\nsum=231\n"
    );
    assert_eq!(run.status.code(), Some(88));
}

#[test]
fn assert_failure_prints_message_to_stderr_and_exits_nonzero() {
    let temp = TempDir::new("assert");
    let source = "函数 主() -> 整数 {\n    打印!(\"before\\n\");\n    断言!(1 == 2, \"断言消息：一不等于二\\n\");\n    打印!(\"after\\n\");\n    0\n}\n";
    let (_, run) = build_and_run(&temp, "assertfail", source);
    assert_eq!(run.status.code(), Some(1));
    assert_eq!(stdout_text(&run), "before\n");
    assert_eq!(stderr_text(&run), "断言消息：一不等于二\n");

    // 不带消息时使用默认失败消息。
    let source = "函数 主() -> 整数 {\n    断言!(假);\n    0\n}\n";
    let (_, run) = build_and_run(&temp, "assertdefault", source);
    assert_eq!(run.status.code(), Some(1));
    assert!(stderr_text(&run).contains("断言失败"));
}

#[test]
fn invalid_usage_and_missing_source_are_reported() {
    let temp = TempDir::new("usage");
    let cases: &[(&[&str], &str)] = &[
        (&["check"], "缺少源文件"),
        (&["build"], "缺少源文件"),
        (&["build", "a.li", "-o"], "缺少输出路径"),
        (&["build", "a.li", "--bogus"], "不支持的选项"),
        (&["check", "definitely-missing.li"], "无法读取源文件"),
    ];
    for (args, expected) in cases {
        let result = run_li(temp.path(), args);
        assert_eq!(result.status.code(), Some(1), "参数 {args:?} 应失败");
        let err = stderr_text(&result);
        assert!(
            err.contains(expected),
            "参数 {args:?} 错误应包含 {expected:?}: {err}"
        );
    }
}
