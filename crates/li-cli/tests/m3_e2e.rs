//! li-cli M3 端到端验收：分配库、字符串、容器、智能指针、动态格式、借用与开关。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(5000);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("li-m3-e2e-{}-{}-{id}", std::process::id(), tag));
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

fn check_contains_all(output: &Output, needles: &[&str]) {
    let err = stderr_text(output);
    for needle in needles {
        assert!(err.contains(needle), "stderr 缺少 '{needle}': {err}");
    }
}

#[test]
fn m3_strings_utf8_dynamic_format_print_and_dict_keys() {
    let temp = TempDir::new("strings");
    let source = r#"函数 主() -> 整数 {
    定义 s = 字符串::从("你好 abc");
    定义 b = s.克隆();
    打印!("len={} chars={} slice={} byte={} eq={}\n", s.长度(), s.字符长度(), s.切片(0, 6), s.字节(0), s == b);
    打印!("has={} pre={} suf={} find={} cmp={} hash={}\n", s.包含("好 "), s.前缀("你"), s.后缀("abc"), s.查找("abc"), s.比较(&"你好 abc"), s.哈希() != 0);
    定义 可变 it = s.字符迭代();
    定义 可变 n = 0;
    当 真 {
        定义 o = it.下一个();
        匹配 o {
            选项::有(c) => { 打印!("[{}]", c); n = n + 1; },
            选项::无 => { 跳出; },
        };
    };
    打印!("\ncount={} rep={}\n", n, s.重复(2));
    定义 name = "李";
    定义 x = 42;
    定义 f: 浮点 = 3.5;
    打印!("fmt {} {{}} f={} cap={}\n", 格式!("{name}:{x}:{}", f), f, x);
    打印!("no_newline");
    打印!("|end\n");
    定义 可变 m = 字典::<字符串, 整数>::新建();
    定义 key = 字符串::从("键");
    定义 key2 = key.克隆();
    m.插入(key, 7);
    匹配 m.获取(&key2) {
        选项::有(v) => 打印!("dict={} val={}\n", m.包含键(&key2), *v),
        选项::无 => 打印!("none\n"),
    };
    0
}
"#;
    let (_, run) = build_and_run(&temp, "strings", source);
    assert_eq!(run.status.code(), Some(0), "stderr={}", stderr_text(&run));
    assert_eq!(
        stdout_text(&run),
        concat!(
            "len=10 chars=6 slice=你好 byte=228 eq=真\n",
            "has=真 pre=真 suf=真 find=7 cmp=0 hash=真\n",
            "[你][好][ ][a][b][c]\n",
            "count=6 rep=你好 abc你好 abc\n",
            "fmt 李:42:3.5 {} f=3.5 cap=42\n",
            "no_newline|end\n",
            "dict=真 val=7\n",
        )
    );
}

#[test]
fn m3_containers_and_smart_pointers_counts_clones_and_drops() {
    let temp = TempDir::new("containers");
    let source = r#"公开 结构体 哨兵 { 号: 整数 }
实现 析构 对于 哨兵 {
    函数 析构(&可变 self) { 打印!("drop {}\n", self.号); }
}
函数 主() -> 整数 {
    {
        定义 可变 xs = 列表::<哨兵>::新建();
        xs.推入(哨兵 { 号: 10 });
        xs.推入(哨兵 { 号: 11 });
        打印!("list len={} peek={}\n", xs.长度(), xs.获取(0).号);
    };
    {
        定义 bx = 装箱::新建(哨兵 { 号: 20 });
        定义 bx2 = bx.克隆();
        打印!("box {} {}\n", bx.获取().号, bx2.获取().号);
    };
    {
        定义 可变 s = 集合::<整数>::新建();
        打印!("set {} {}\n", s.插入(1), s.插入(2));
        打印!("set dup={} contains={} len={}\n", s.插入(1), s.包含(&2), s.长度());
        打印!("set del={} len={}\n", s.删除(&1), s.长度());
    };
    {
        定义 可变 d = 字典::<整数, 整数>::新建();
        d.插入(1, 100);
        d.插入(2, 200);
        d.插入(1, 111);
        定义 o = d.获取(&1);
        打印!("dict len={} has={}\n", d.长度(), d.包含键(&2));
        匹配 o {
            选项::有(v) => 打印!("v={}\n", *v),
            选项::无 => 打印!("none\n"),
        };
        打印!("dict del={} len={}\n", d.删除(&2), d.长度());
    };
    {
        定义 a = 共享指针::新建(哨兵 { 号: 30 });
        定义 b = a.克隆();
        打印!("rc={} val={}\n", a.强引用计数(), b.获取().号);
        {
            定义 c = b.克隆();
            打印!("rc3={}\n", c.强引用计数());
        };
        打印!("rc_after={}\n", a.强引用计数());
    };
    {
        定义 a = 原子共享指针::新建(哨兵 { 号: 40 });
        定义 b = a.克隆();
        打印!("arc={} val={}\n", a.强引用计数(), b.获取().号);
    };
    {
        定义 c = 单元::新建(5);
        c.设置(8);
        打印!("cell={} swap={}\n", c.获取(), c.替换(9));
        打印!("cell_take={}\n", c.取走());
    };
    {
        定义 rc = 引用单元::新建(10);
        {
            定义 g = rc.借用();
            打印!("ref={} count={}\n", *g.获取(), rc.借用计数());
        };
        打印!("ref_after={}\n", rc.借用计数());
        {
            定义 可变 g = rc.可变借用();
            *g.获取可变() = 21;
            打印!("mut={}\n", *g.获取());
        };
        打印!("rc_val={} borrows={}\n", *rc.借用().获取(), rc.借用计数());
    };
    定义 x = 恒等::<整数>(42);
    打印!("id={}\n", x);
    0
}
"#;
    let (_, run) = build_and_run(&temp, "containers", source);
    assert_eq!(run.status.code(), Some(0), "stderr={}", stderr_text(&run));
    assert_eq!(
        stdout_text(&run),
        concat!(
            "list len=2 peek=10\n",
            "drop 10\n",
            "drop 11\n",
            "box 20 20\n",
            "drop 20\n",
            "drop 20\n",
            "set 真 真\n",
            "set dup=假 contains=真 len=2\n",
            "set del=真 len=1\n",
            "dict len=2 has=真\n",
            "v=111\n",
            "dict del=真 len=1\n",
            "rc=2 val=30\n",
            "rc3=3\n",
            "rc_after=2\n",
            "drop 30\n",
            "arc=2 val=40\n",
            "drop 40\n",
            "cell=8 swap=8\n",
            "cell_take=9\n",
            "ref=10 count=1\n",
            "ref_after=0\n",
            "mut=21\n",
            "rc_val=21 borrows=1\n",
            "id=42\n",
        )
    );
}

#[test]
fn m3_utf8_boundary_and_refcell_conflict_panic() {
    let temp = TempDir::new("panic");
    let utf8 = r#"函数 主() -> 整数 {
    定义 s = 字符串::从("你好");
    打印!("before\n");
    定义 t = s.切片(0, 2);
    打印!("after {}\n", t);
    0
}
"#;
    let (_, run) = build_and_run(&temp, "utf8panic", utf8);
    assert_eq!(run.status.code(), Some(1));
    assert_eq!(stdout_text(&run), "before\n");
    check_contains_all(
        &run,
        &[
            "字符串切片越界或不在 UTF-8 字符边界",
            "out of bounds or not on a UTF-8 char boundary",
        ],
    );

    let conflict = r#"函数 主() -> 整数 {
    定义 rc = 引用单元::新建(1);
    定义 g = rc.可变借用();
    定义 h = rc.借用();
    打印!("{}\n", *h.获取());
    0
}
"#;
    let (_, run) = build_and_run(&temp, "refcellpanic", conflict);
    assert_eq!(run.status.code(), Some(1));
    check_contains_all(
        &run,
        &[
            "引用单元借用冲突",
            "refcell borrow conflict",
            "已有可变借用",
            "existing mutable borrow",
        ],
    );
}

#[test]
fn m3_borrow_errors_moved_slice_dangling_and_mutable_receiver() {
    let temp = TempDir::new("borrow");
    let cases: [(&str, &str, &[&str]); 5] = [
        (
            "moved.li",
            "函数 主() -> 整数 { 定义 s = 字符串::从(\"a\"); 定义 t = s; 打印!(\"{}\", s); 0 }\n",
            &["使用已移动的值 's'", "use of moved value 's'"],
        ),
        (
            "slice.li",
            "函数 主() -> 整数 { 定义 可变 s = 字符串::从(\"abc\"); 定义 r = s.切片(0, 1); s.追加(\"d\"); 打印!(\"{}\", r); 0 }\n",
            &["可变借用 's' 与已有借用冲突", "conflicts with an existing borrow"],
        ),
        (
            "dangle.li",
            "函数 坏() -> 字符串切片 { 定义 s = 字符串::从(\"x\"); s.转为切片() }\n函数 主() -> 整数 { 0 }\n",
            &["不能返回局部变量 's'", "cannot return a reference to local variable 's'"],
        ),
        (
            "dangle_list.li",
            "函数 坏() -> &整数 { 定义 v = 列表::<整数>::新建(); v.获取(0) }\n函数 主() -> 整数 { 0 }\n",
            &["不能返回局部变量 'v'", "cannot return a reference to local variable 'v'"],
        ),
        (
            "recv.li",
            "结构体 计数器 { 值: 整数 }\n实现 计数器 { 函数 增(&可变 self) { self.值 = self.值 + 1; } }\n函数 主() -> 整数 { 定义 c = 计数器 { 值: 0 }; c.增(); 0 }\n",
            &["不能可变借用不可变变量 'c'", "cannot mutably borrow immutable variable 'c'"],
        ),
    ];
    for (name, source, needles) in cases {
        let path = temp.write(name, source);
        let result = run_li(temp.path(), &["check", path.to_str().unwrap()]);
        assert_eq!(result.status.code(), Some(1), "{name} 应当检查失败");
        check_contains_all(&result, needles);
    }
}

#[test]
fn m3_core_only_no_std_alloc_requirement_and_emit_lir() {
    let temp = TempDir::new("flags");
    let core_source = r#"函数 平方(x: 整数) -> 整数 { x * x }
函数 主() -> 整数 {
    定义 s: 字符串切片 = "核心可用";
    打印!("{} {} {}\n", s, 平方(7), 恒等::<整数>(5));
    0
}
"#;
    let core_path = temp.write("core.li", core_source);
    let core_out = temp.path().join("core.out");
    for flag in ["--无分配库", "--仅核心库", "--no-alloc", "--core-only"] {
        let check = run_li(temp.path(), &["check", flag, core_path.to_str().unwrap()]);
        assert!(
            check.status.success(),
            "{flag} 纯核心应通过: {}",
            stderr_text(&check)
        );
    }
    let build = run_li(
        temp.path(),
        &[
            "build",
            "--无分配库",
            core_path.to_str().unwrap(),
            "-o",
            core_out.to_str().unwrap(),
        ],
    );
    assert!(build.status.success(), "stderr={}", stderr_text(&build));
    let run = run_generated(&core_out);
    assert_eq!(run.status.code(), Some(0));
    assert_eq!(stdout_text(&run), "核心可用 49 5\n");

    for (name, source, needles) in [
        (
            "alloc_list.li",
            "函数 主() -> 整数 { 定义 x: 列表<整数> = 列表::<整数>::新建(); 0 }\n",
            &["类型 '列表' 需要分配库", "requires the allocation library"],
        ),
        (
            "alloc_string.li",
            "函数 主() -> 整数 { 定义 x: 字符串 = 字符串::从(\"a\"); 0 }\n",
            &[
                "类型 '字符串' 需要分配库",
                "requires the allocation library",
            ],
        ),
    ] {
        let path = temp.write(name, source);
        let result = run_li(
            temp.path(),
            &["check", "--无分配库", path.to_str().unwrap()],
        );
        assert_eq!(result.status.code(), Some(1), "{name} 应因需分配库失败");
        check_contains_all(&result, needles);
    }

    let alloc_source = r#"函数 主() -> 整数 {
    定义 可变 xs = 列表::<整数>::新建();
    xs.推入(3);
    xs.推入(4);
    打印!("nostd={} {}\n", xs.长度(), *xs.获取(1));
   0
}
"#;
    let alloc_path = temp.write("alloc.li", alloc_source);
    let nostd_out = temp.path().join("nostd.out");
    let build = run_li(
        temp.path(),
        &[
            "build",
            "--无标准库",
            alloc_path.to_str().unwrap(),
            "-o",
            nostd_out.to_str().unwrap(),
        ],
    );
    assert!(build.status.success(), "stderr={}", stderr_text(&build));
    let run = run_generated(&nostd_out);
    assert_eq!(run.status.code(), Some(0));
    assert_eq!(stdout_text(&run), "nostd=2 4\n");

    let lir = run_li(
        temp.path(),
        &[
            "build",
            alloc_path.to_str().unwrap(),
            "-o",
            temp.path().join("lir.out").to_str().unwrap(),
            "--emit-lir",
        ],
    );
    assert!(lir.status.success(), "stderr={}", stderr_text(&lir));
    let lir_text = stdout_text(&lir);
    assert!(lir_text.starts_with("; li LIR v0.1\n"));
    assert!(lir_text.contains("fn 主() {"));
}

#[test]
fn m3_generics_bounds_display_and_mx_errors() {
    let temp = TempDir::new("generic");
    let source = r#"公开 结构体 人 { 名: 整数, 岁: 整数 }
实现 显示 对于 人 {
    函数 显示(&self) -> 字符串 { 格式!("人({},{})", self.名, self.岁) }
}
实现 比较 对于 人 {
    函数 比较(&self, 其他: &人) -> 整数 { self.岁 - 其他.岁 }
}
实现 哈希 对于 人 {
    函数 哈希(&self) -> 整数 { self.名 * 31 + self.岁 }
}
实现 默认 对于 人 {
    函数 默认() -> 人 { 人 { 名: 0, 岁: 0 } }
}
函数 恒等局部<T>(值: T) -> T { 值 }
函数 展示<T: 显示>(值: &T) -> 字符串 { 格式!("[{}]", 值) }
函数 较大<T: 比较>(甲: &T, 乙: &T) -> 整数 {
    定义 c = __内建_相等::<T>(甲, 乙);
    如果 c { 1 } 否则 { 0 }
}
函数 主() -> 整数 {
    定义 p = 人 { 名: 7, 岁: 20 };
    定义 q = 人 { 名: 8, 岁: 20 };
    打印!("p={} show={} cmp_eq={} hash={}\n", p, 展示(&p), p == q, p.哈希());
    定义 z = 人::默认();
    打印!("z={}\n", z);
    定义 n = 恒等局部::<整数>(42);
    定义 cs = 恒等::<字符串>(字符串::从("泛型"));
    打印!("n={} bigger={} id={}\n", n, 较大(&p, &q), cs);
    0
}
"#;
    let (_, run) = build_and_run(&temp, "generic", source);
    assert_eq!(run.status.code(), Some(0), "stderr={}", stderr_text(&run));
    assert_eq!(
        stdout_text(&run),
        concat!(
            "p=人(7,20) show=[人(7,20)] cmp_eq=真 hash=237\n",
            "z=人(0,0)\n",
            "n=42 bigger=1 id=泛型\n",
        )
    );

    let bound_fail = temp.write(
        "bound_fail.li",
        r#"结构体 无显示 { x: 整数 }
函数 只显<T: 显示>(值: T) -> 字符串 { 格式!("{}", 值) }
函数 主() -> 整数 { 定义 s = 只显(无显示 { x: 1 }); 0 }
"#,
    );
    let result = run_li(temp.path(), &["check", bound_fail.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(1));
    check_contains_all(
        &result,
        &[
            "不满足内建接口约束 '显示'",
            "does not satisfy built-in interface bound '显示'",
        ],
    );

    let mx_cases: [(&str, &str); 6] = [
        (
            "mx_trait.li",
            "接口 可打印 { 函数 打(&self); }\n结构体 A { x: 整数 }\n实现 可打印 对于 A { 函数 打(&self) {} }\n函数 主() -> 整数 { 0 }\n",
        ),
        (
            "mx_closure.li",
            "函数 主() -> 整数 { 定义 f = |x: 整数| x + 1; f(1) }\n",
        ),
        (
            "mx_question.li",
            "函数 尝试() -> 整数 { 1 }\n函数 主() -> 整数 { 定义 x = 尝试()?; 0 }\n",
        ),
        (
            "mx_iter.li",
            "函数 主() -> 整数 { 定义 xs = 列表::<整数>::新建(); 对于 x 在 xs { 打印!(\"{}\", x); }; 0 }\n",
        ),
        (
            "mx_asm.li",
            "内联汇编 \"nop\"\n函数 主() -> 整数 { 0 }\n",
        ),
        (
            "mx_macro.li",
            "函数 主() -> 整数 { 自定义!(); 0 }\n",
        ),
    ];
    for (name, source) in mx_cases {
        let path = temp.write(name, source);
        let result = run_li(temp.path(), &["check", path.to_str().unwrap()]);
        assert_eq!(result.status.code(), Some(1), "{name} 应报 Mx");
        check_contains_all(&result, &["Mx 支持", "Mx support"]);
    }

    let unsafe_cell = temp.write(
        "unsafe_cell.li",
        "函数 主() -> 整数 { 定义 c = 不安全单元::<整数>::新建(1); 0 }\n",
    );
    let result = run_li(temp.path(), &["check", unsafe_cell.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(1));
    check_contains_all(&result, &["不安全单元<T>", "UnsafeCell", "M7"]);
}

#[test]
fn m3_global_allocator_attribute_validation_and_dispatch() {
    let temp = TempDir::new("global_alloc");
    let source = r#"#[全局分配器]
函数 我的分配(大小: 整数, 对齐: 整数) -> 整数 { 0 }
函数 主() -> 整数 {
    定义 可变 xs = 列表::<整数>::新建();
    xs.推入(1);
    打印!("unexpected\n");
    0
}
"#;
    let (_, run) = build_and_run(&temp, "global_alloc", source);
    assert_eq!(run.status.code(), Some(1));
    assert_eq!(stdout_text(&run), "");
    check_contains_all(&run, &["列表扩容失败", "list allocation failed"]);

    let bad = temp.write(
        "bad_alloc.li",
        "#[全局分配器]\n函数 坏分配(大小: 整数) -> 整数 { 0 }\n函数 主() -> 整数 { 0 }\n",
    );
    let result = run_li(temp.path(), &["check", bad.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(1));
    check_contains_all(
        &result,
        &["全局分配器 '坏分配'", "global allocator '坏分配'"],
    );
}

#[test]
fn m3_missing_official_index_or_package_manifest_is_bilingual_error() {
    let temp = TempDir::new("manifest");
    fs::create_dir_all(temp.path().join("libs")).unwrap();
    let source = temp.write("ok.li", "函数 主() -> 整数 { 0 }\n");
    let result = run_li(temp.path(), &["check", source.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(1));
    check_contains_all(
        &result,
        &["无法读取官方库总索引", "cannot read official library index"],
    );

    let index = "[分组.核心]\n顺序 = 0\n默认加载 = true\n包 = [\"缺失\"]\n";
    fs::write(temp.path().join("libs").join("官方库.toml"), index).unwrap();
    let result = run_li(temp.path(), &["check", source.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(1));
    check_contains_all(&result, &["找不到库包清单", "cannot find package manifest"]);
}
