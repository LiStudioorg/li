//! li-cli M2 端到端验收：核心语言、语义、运行时、条件编译与核心库。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1000);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("li-m2-e2e-{}-{}-{id}", std::process::id(), tag));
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

fn build_and_run_with_args(
    temp: &TempDir,
    name: &str,
    source: &str,
    extra: &[&str],
) -> (PathBuf, Output) {
    let source_path = temp.write(&format!("{name}.li"), source);
    let output_path = temp.path().join(format!("{name}.out"));
    let mut args: Vec<String> = vec![
        "build".to_string(),
        source_path.to_str().unwrap().to_string(),
        "-o".to_string(),
        output_path.to_str().unwrap().to_string(),
    ];
    args.extend(extra.iter().map(|s| s.to_string()));
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = run_li(temp.path(), &arg_refs);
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
fn structs_methods_enums_match_and_mutable_loops() {
    let temp = TempDir::new("structs");
    let source = r#"结构体 点 {
    x: 整数,
    y: 整数,
}

实现 点 {
    函数 新(x: 整数, y: 整数) -> 点 {
        点 { x: x, y: y }
    }
    函数 横(&self) -> 整数 { self.x }
    函数 平移(&可变 self, dx: 整数) {
        self.x = self.x + dx;
    }
}

枚举 颜色 {
    红,
    绿,
    蓝,
    自定义(整数),
}

函数 颜色值(c: 颜色) -> 整数 {
    匹配 c {
        颜色::红 => 1,
        颜色::绿 => 2,
        颜色::蓝 => 3,
        颜色::自定义(n) => n,
    }
}

函数 主() -> 整数 {
    定义 可变 p = 点::新(3, 4);
    p.平移(5);
    打印!("p=({},{}) sum={}\n", p.x, p.y, p.横() + p.y);
    打印!("color={} {}\n", 颜色值(颜色::红), 颜色值(颜色::自定义(42)));
    定义 t = (10, 20, 30);
    打印!("t=({},{},{})\n", t.0, t.1, t.2);
    定义 可变 n = 0;
    对于 i 在 范围(0, 5) {
        n = n + i;
    };
    打印!("n={}\n", n);
    0
}
"#;
    let (_, run) = build_and_run(&temp, "structs", source);
    assert_eq!(run.status.code(), Some(0), "stderr={}", stderr_text(&run));
    assert_eq!(
        stdout_text(&run),
        "p=(8,4) sum=12\ncolor=1 42\nt=(10,20,30)\nn=10\n"
    );
}

#[test]
fn floats_chars_bools_and_comparisons() {
    let temp = TempDir::new("scalars");
    let source = r#"函数 主() -> 整数 {
    定义 a: 浮点 = 1.5;
    定义 b = a + 2.25;
    打印!("{} {} {} {}\n", a, b, 1.0 / 0.0, 0.0 / 0.0);
    定义 c = '中';
    打印!("{} {} {}\n", c, 真, 假);
    定义 nan = 0.0 / 0.0;
    打印!("cmp {} {} {} {} {}\n", nan == nan, nan != nan, nan < 1.0, 1.0 < 2.0, 2.0 >= 2.0);
    定义 可变 x = 10.0;
    x = x * 2.5 - 1.0;
    打印!("x={}\n", x);
    -2.5;
    0
}
"#;
    let (_, run) = build_and_run(&temp, "scalars", source);
    assert_eq!(run.status.code(), Some(0));
    assert_eq!(
        stdout_text(&run),
        "1.5 3.75 inf NaN\n中 真 假\ncmp 假 真 假 真 真\nx=24\n"
    );
}

#[test]
fn wrap_and_saturating_arithmetic() {
    let temp = TempDir::new("wrap-sat");
    let source = r#"函数 主() -> 整数 {
    定义 max = 9223372036854775807;
    定义 min = -9223372036854775807 - 1;
    定义 one = 1;
    打印!("wrap {} {} {} {}\n", max +% one, max *% 2, min -% 2, one <<% 63);
    打印!("sat {} {} {} {} {}\n", max +| one, min -| one, max *| 2, min *| 2, max -| one);
    0
}
"#;
    let (_, run) = build_and_run(&temp, "wrapsat", source);
    assert_eq!(run.status.code(), Some(0), "stderr={}", stderr_text(&run));
    assert_eq!(
        stdout_text(&run),
        "wrap -9223372036854775808 -2 9223372036854775806 -9223372036854775808\nsat 9223372036854775807 -9223372036854775808 9223372036854775807 -9223372036854775808 9223372036854775806\n"
    );
}

#[test]
fn checked_overflow_negation_and_panic_exit_nonzero() {
    let temp = TempDir::new("checked");
    let overflow = r#"函数 主() -> 整数 {
    定义 max = 9223372036854775807;
    定义 x = max + 1;
    打印!("unreachable {}", x);
    0
}
"#;
    let (_, run) = build_and_run(&temp, "overflow", overflow);
    assert_eq!(run.status.code(), Some(1));
    assert_eq!(stdout_text(&run), "");
    let err = stderr_text(&run);
    assert!(err.contains("整数算术溢出") && err.contains("integer arithmetic overflow"));

    let divzero = r#"函数 主() -> 整数 {
    定义 zero = 0;
    1 / zero
}
"#;
    let (_, run) = build_and_run(&temp, "divzero", divzero);
    assert_eq!(run.status.code(), Some(1));
    assert!(stderr_text(&run).contains("除零"));

    let neg = r#"函数 主() -> 整数 {
    定义 min = -9223372036854775807 - 1;
    -min
}
"#;
    let (_, run) = build_and_run(&temp, "neg", neg);
    assert_eq!(run.status.code(), Some(1));
    assert!(
        stderr_text(&run).contains("取负溢出") || stderr_text(&run).contains("negation overflow")
    );

    let panic = r#"函数 主() -> 整数 {
    恐慌!("糟糕");
}
"#;
    let (_, run) = build_and_run(&temp, "panic", panic);
    assert_eq!(run.status.code(), Some(1));
    let err = stderr_text(&run);
    assert!(err.contains("糟糕"), "panic 消息缺失: {err}");
    assert!(err.contains("第 2 行"), "panic 位置缺失: {err}");

    let handler = r#"#[恐慌处理器]
函数 处理(msg: 字符串切片, 行: 整数, 列: 整数) -> 空 {
    打印!("捕获 panic: {} @{}:{}\n", msg, 行, 列);
}

函数 主() -> 整数 {
    定义 x: 整数 = 9223372036854775807;
    定义 y = x + 1;
    打印!("{}", y);
    0
}
"#;
    let (_, run) = build_and_run(&temp, "handler", handler);
    assert_eq!(run.status.code(), Some(1));
    let out = stdout_text(&run);
    assert!(out.starts_with("捕获 panic: "), "处理器输出缺失: {out}");
    assert!(out.contains("@8:12"), "处理器行列缺失: {out}");
}

#[test]
fn copy_clone_drop_move_and_forget() {
    let temp = TempDir::new("raii");
    let source = r#"结构体 资源 { id: 整数 }
实现 克隆 对于 资源 {
    函数 克隆(&self) -> 资源 { 资源 { id: self.id + 100 } }
}
实现 析构 对于 资源 {
    函数 析构(&可变 self) { 打印!("析构 {}\n", self.id); }
}
结构体 可复制点 { x: 整数, y: 整数 }
实现 复制 对于 可复制点 {}

函数 消耗(r: 资源) -> 整数 {
    打印!("消耗 {}\n", r.id);
    r.id
}

函数 主() -> 整数 {
    定义 a = 资源 { id: 1 };
    定义 b = a.克隆();
    打印!("b={}\n", b.id);
    定义 c = 消耗(a);
    忘记!(b);
    定义 p = 可复制点 { x: 2, y: 3 };
    定义 q = p;
    打印!("p={} q={} c={}\n", p.x, q.y, c);
    {
        定义 d = 资源 { id: 9 };
        打印!("块内 {}\n", d.id);
    };
    0
}
"#;
    let (_, run) = build_and_run(&temp, "raii", source);
    assert_eq!(run.status.code(), Some(0), "stderr={}", stderr_text(&run));
    assert_eq!(
        stdout_text(&run),
        "b=101\n消耗 1\n析构 1\np=2 q=3 c=1\n块内 9\n析构 9\n"
    );
}

#[test]
fn borrows_work_and_conflicts_and_dangling_returns_are_reported() {
    let temp = TempDir::new("borrow");
    let ok = r#"结构体 点 { x: 整数, y: 整数 }
函数 主() -> 整数 {
    定义 可变 y = 20;
    定义 m = &可变 y;
    *m = 99;
    定义 out = *m + 1;
    打印!("out={}\n", out);
    定义 p = 点 { x: 1, y: 2 };
    定义 f = &p.x;
    打印!("f={}\n", *f);
    0
}
"#;
    let (_, run) = build_and_run(&temp, "borrow-ok", ok);
    assert_eq!(run.status.code(), Some(0));
    assert_eq!(stdout_text(&run), "out=100\nf=1\n");

    let conflict = r#"函数 主() -> 整数 {
    定义 可变 x = 1;
    定义 a = &x;
    定义 b = &可变 x;
    打印!("{}", *a);
    *b
}
"#;
    let path = temp.write("conflict.li", conflict);
    let result = run_li(temp.path(), &["check", path.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(1));
    let err = stderr_text(&result);
    assert!(err.contains("可变借用 'x' 与已有借用冲突"));
    assert!(err.contains("mutable borrow of 'x' conflicts with an existing borrow"));

    let dangling = r#"函数 坏() -> &整数 {
    定义 x = 1;
    &x
}
函数 主() -> 整数 { 0 }
"#;
    let path = temp.write("dangling.li", dangling);
    let result = run_li(temp.path(), &["check", path.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(1));
    let err = stderr_text(&result);
    assert!(err.contains("不能返回局部变量 'x' 的引用"));
    assert!(err.contains("cannot return a reference to local variable 'x'"));
}

#[test]
fn conditional_compilation_features_and_core_library() {
    let temp = TempDir::new("cfg-core");
    let source = r#"#[条件(特性 = "高级")]
函数 模式() -> 整数 { 2 }
#[条件(非(特性 = "高级"))]
函数 模式() -> 整数 { 1 }

函数 主() -> 整数 {
    打印!("core={} abs={} max={} min={}\n", 核心版本, 绝对值(-7), 最大(3, 8), 最小(3, 8));
    定义 s = 文本恒等("abc");
    打印!("iface={} slice={}\n", 恒等整数(核心接口版本), s);
    打印!("m={}\n", 模式());
    0
}
"#;
    let (_, run) = build_and_run(&temp, "cfg-default", source);
    assert_eq!(run.status.code(), Some(0), "stderr={}", stderr_text(&run));
    assert_eq!(
        stdout_text(&run),
        "core=2 abs=7 max=8 min=3\niface=2 slice=abc\nm=1\n"
    );

    let (_, run) = build_and_run_with_args(&temp, "cfg-feature", source, &["--特性", "高级"]);
    assert_eq!(run.status.code(), Some(0), "stderr={}", stderr_text(&run));
    assert_eq!(
        stdout_text(&run),
        "core=2 abs=7 max=8 min=3\niface=2 slice=abc\nm=2\n"
    );
}

#[test]
fn format_macro_and_emit_lir_show_m2_lowering() {
    let temp = TempDir::new("format-lir");
    let source = r#"结构体 盒 { 值: 整数 }
函数 主() -> 整数 {
    定义 b = 盒 { 值: 5 };
    打印!("fmt={}\n", 格式!("值={{}}"));
    定义 x = b.值 +% 1;
    x
}
"#;
    let source_path = temp.write("lir.li", source);
    let output_path = temp.path().join("lir.out");
    let result = run_li(
        temp.path(),
        &[
            "build",
            source_path.to_str().unwrap(),
            "-o",
            output_path.to_str().unwrap(),
            "--emit-lir",
            "--emit-elf",
        ],
    );
    assert!(result.status.success(), "stderr={}", stderr_text(&result));
    let lir = stdout_text(&result);
    assert!(lir.starts_with("; li LIR v0.1\n"));
    assert!(lir.contains("fn 主() {"));
    assert!(lir.contains("alloca"));
    assert!(lir.contains("store"));
    assert!(lir.contains("load"));
    assert!(lir.contains("add%"));
    assert!(lir.contains("call __li_write_str"));
    assert!(lir.contains("ELF: "));
    let run = run_generated(&output_path);
    assert_eq!(run.status.code(), Some(6));
    assert_eq!(stdout_text(&run), "fmt=值={}\n");
}

#[test]
fn feature_option_requires_value_and_mx_features_report_clear_errors() {
    let temp = TempDir::new("mx");
    let source = temp.write("ok.li", "函数 主() -> 整数 { 0 }\n");
    let missing_value = run_li(temp.path(), &["build", source.to_str().unwrap(), "--特性"]);
    assert_eq!(missing_value.status.code(), Some(1));
    assert!(stderr_text(&missing_value).contains("缺少特性名"));

    let closure = temp.write(
        "closure.li",
        "函数 主() -> 整数 { 定义 f = |x: 整数| x + 1; f(1) }\n",
    );
    let result = run_li(temp.path(), &["check", closure.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(1));
    let err = stderr_text(&result);
    assert!(err.contains("Mx 支持"));
    assert!(err.contains("Mx support"));

    let generic = temp.write(
        "generic.li",
        "函数 f<T>(x: T) -> T { x }\n函数 主() -> 整数 { 0 }\n",
    );
    let result = run_li(temp.path(), &["check", generic.to_str().unwrap()]);
    assert!(
        result.status.success(),
        "M3 泛型已支持，旧 Mx 断言应更新; stderr={}",
        stderr_text(&result)
    );
}
