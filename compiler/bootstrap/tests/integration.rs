//! li 种子编译器 Rust 集成测试
//!
//! 覆盖：版本与目标注册表、字节码镜像构建/损坏检测/验证器负例、
//! 原生 AArch64 Mach-O 构建与模拟执行、VM 与原生后端输出一致性、
//! 词法/语法冒烟、函数对象编解码往返。

use li_seed::bytecode::{self, LinkedImage};
use li_seed::target;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// li 工程根目录（compiler/bootstrap 往上两级）
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("无法定位 li 工程根目录")
}

fn li_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_li"))
}

fn run_li(args: &[&str]) -> std::process::Output {
    Command::new(li_bin())
        .args(args)
        .current_dir(root())
        .env("LI_ROOT", root())
        .output()
        .expect("启动 li 失败")
}

fn ensure_build() {
    let _ = fs::create_dir_all(root().join("build"));
}

fn stdout_of(o: &std::process::Output) -> String {
    String::from_utf8_lossy(&o.stdout).to_string()
}

fn stderr_of(o: &std::process::Output) -> String {
    String::from_utf8_lossy(&o.stderr).to_string()
}

#[test]
fn version_and_target_registry() {
    let o = run_li(&["version"]);
    assert!(o.status.success());
    assert!(stdout_of(&o).contains("0.2.1-M2-seed"), "版本输出：{}", stdout_of(&o));

    let list = target::load_targets(&root().join("targets")).expect("目标注册表应能加载");
    assert!(list.len() >= 80, "目标数量应 >= 80，实际 {}", list.len());
    let mut ids = std::collections::HashSet::new();
    for t in &list {
        assert!(ids.insert(t.id.clone()), "目标 id 重复：{}", t.id);
        assert!(t.tier == "M1" || t.tier == "M2" || t.tier == "M3" || t.tier == "M4");
        assert!(t.endian == "little" || t.endian == "big");
        if t.implemented {
            assert!(
                t.id == "aarch64-apple-darwin" || t.id == "bytecode" || t.id == "x86_64-unknown-linux-gnu",
                "M2 只应实现三个后端，发现 {}",
                t.id
            );
        }
    }
    let impls: Vec<&str> = list.iter().filter(|t| t.implemented).map(|t| t.id.as_str()).collect();
    assert_eq!(impls.len(), 3);
    assert!(impls.contains(&"aarch64-apple-darwin"));
    assert!(impls.contains(&"bytecode"));
    assert!(impls.contains(&"x86_64-unknown-linux-gnu"));

    let j = run_li(&["targets", "--json"]);
    assert!(j.status.success());
    assert!(stdout_of(&j).contains("\"id\": \"bytecode\""));
    assert!(stdout_of(&j).contains("\"implemented\": true"));
}

#[test]
fn unimplemented_target_is_rejected_truthfully() {
    ensure_build();
    let o = run_li(&["build", "examples/hello.li", "--target", "x86_64-pc-windows-msvc", "-o", "build/rt_unimpl"]);
    assert!(!o.status.success());
    let err = stderr_of(&o) + &stdout_of(&o);
    assert!(err.contains("已登记但 M2 尚未实现后端"), "实际输出：{}", err);
    // 未实现目标不应写出任何可执行文件
    assert!(!root().join("build/rt_unimpl").exists());
}

#[test]
fn vm_and_native_backend_produce_same_output() {
    ensure_build();
    // 字节码后端
    let o = run_li(&["build", "examples/hello.li", "-o", "build/rt_hello.libc"]);
    assert!(o.status.success(), "{}", stderr_of(&o));
    let img = fs::read(root().join("build/rt_hello.libc")).unwrap();
    assert_eq!(&img[0..4], b"LIBC");
    // 镜像可由库 API 解析并通过验证器
    let parsed = LinkedImage::from_bytes(&img).expect("镜像解析失败");
    bytecode::verify_image(&parsed).expect("镜像验证失败");
    // VM 子进程运行
    let v = run_li(&["vm", "build/rt_hello.libc"]);
    assert!(v.status.success(), "{}", stderr_of(&v));
    let vm_out = stdout_of(&v);
    assert_eq!(vm_out, "你好，li 语言！\n");

    // 原生 AArch64 Mach-O 后端
    let n = run_li(&["build", "examples/hello.li", "--target", "aarch64-apple-darwin", "-o", "build/rt_hello.macho"]);
    assert!(n.status.success(), "{}", stderr_of(&n));
    let exe = fs::read(root().join("build/rt_hello.macho")).unwrap();
    assert_eq!(&exe[0..4], &[0xCF, 0xFA, 0xED, 0xFE], "MH_MAGIC_64 小端");
    li_seed::macho_link::validate_macho_executable(&exe).expect("Mach-O 结构校验失败");
    let e = run_li(&["emu", "build/rt_hello.macho"]);
    assert!(e.status.success(), "{}", stderr_of(&e));
    assert_eq!(stdout_of(&e), vm_out, "VM 与原生模拟器输出应完全一致");
}

#[test]
fn native_sum_matches_vm_and_expected() {
    ensure_build();
    let vm = run_li(&["run", "examples/native_sum.li"]);
    assert!(vm.status.success(), "{}", stderr_of(&vm));
    let vm_out = stdout_of(&vm);
    let expected = "5050\n610\n-72\n0\n9223372036854775807\n-9223372036854775808\n原生后端：你好\n3\n2\n85\n-3\n-2\neven+gt\n7\n";
    assert_eq!(vm_out, expected, "VM 输出与期望不符");

    let b = run_li(&["build", "examples/native_sum.li", "--target", "aarch64-apple-darwin", "-o", "build/rt_native_sum"]);
    assert!(b.status.success(), "{}", stderr_of(&b));
    let emu = run_li(&["emu", "build/rt_native_sum"]);
    assert!(emu.status.success(), "{}", stderr_of(&emu));
    assert_eq!(stdout_of(&emu), expected, "原生模拟器输出与期望不符");
}

#[test]
fn native_panic_exit_code_is_101() {
    ensure_build();
    let b = run_li(&["build", "examples/native_panic.li", "--target", "aarch64-apple-darwin", "-o", "build/rt_native_panic"]);
    assert!(b.status.success(), "{}", stderr_of(&b));
    let emu = run_li(&["emu", "build/rt_native_panic"]);
    assert_eq!(emu.status.code(), Some(101), "stderr={}", stderr_of(&emu));
    // M2：AArch64 原生 panic 消息写入 stderr（与 VM、x86-64 一致），stdout 不再混入
    assert!(stderr_of(&emu).contains("native panic"), "stderr={}", stderr_of(&emu));
    assert!(!stdout_of(&emu).contains("native panic"), "stdout 不应包含 panic 信息：{}", stdout_of(&emu));
}

#[test]
fn corrupted_bytecode_images_are_rejected() {
    ensure_build();
    let o = run_li(&["build", "examples/hello.li", "-o", "build/rt_crc_base.libc"]);
    assert!(o.status.success());
    let base = fs::read(root().join("build/rt_crc_base.libc")).unwrap();

    // 1) 翻转一个字节 → CRC 校验失败
    let mut c1 = base.clone();
    let last = c1.len() - 1;
    c1[last] ^= 0xFF;
    let e1 = LinkedImage::from_bytes(&c1).expect_err("CRC 损坏应被拒绝");
    assert!(e1.contains("CRC32"), "实际错误：{}", e1);
    fs::write(root().join("build/rt_bad_crc.libc"), &c1).unwrap();
    let r1 = run_li(&["vm", "build/rt_bad_crc.libc"]);
    assert!(!r1.status.success());

    // 2) 魔数损坏
    let mut c2 = base.clone();
    c2[0] = b'X';
    let e2 = LinkedImage::from_bytes(&c2).expect_err("魔数损坏应被拒绝");
    assert!(e2.contains("魔数"), "实际错误：{}", e2);

    // 3) 截断
    let e3 = LinkedImage::from_bytes(&base[..10]).expect_err("截断镜像应被拒绝");
    assert!(e3.contains("过短"), "实际错误：{}", e3);
}

#[test]
fn validator_rejects_bad_opcode_and_bad_stack() {
    ensure_build();
    let o = run_li(&["build", "examples/hello.li", "-o", "build/rt_val_base.libc"]);
    assert!(o.status.success());
    let img = LinkedImage::from_bytes(&fs::read(root().join("build/rt_val_base.libc")).unwrap()).unwrap();

    // 找到入口函数并把第一个操作码改为未定义操作码 0xFF
    let entry = img.funcs[img.entry as usize].clone();
    let mut bad_op = img.clone();
    bad_op.code[entry.entry_offset as usize] = 0xFF;
    let r = bytecode::verify_image(&bad_op);
    assert!(r.is_err(), "非法操作码应被验证器拒绝");
    let msg = r.unwrap_err();
    assert!(msg.contains("操作码") || msg.contains("非法") || msg.contains("未知"), "实际错误：{}", msg);

    // max_stack 置 0：任何压栈函数都会溢出最大栈
    let mut bad_stack = img.clone();
    bad_stack.funcs[img.entry as usize].max_stack = 0;
    assert!(bytecode::verify_image(&bad_stack).is_err(), "max_stack=0 应被验证器拒绝");

    // entry_offset 越界
    let mut bad_off = img.clone();
    bad_off.funcs[img.entry as usize].entry_offset = 7; // 非对齐入口
    assert!(bytecode::verify_image(&bad_off).is_err(), "非对齐入口应被验证器拒绝");
}

#[test]
fn lexer_parser_smoke_and_errors() {
    use li_seed::lexer;
    use li_seed::parser;
    let ok = "fn main() { let x: i64 = 1 + 2 * 3; __println_i64(x); }";
    let toks = lexer::tokenize(ok).expect("合法源码词法分析失败");
    assert!(toks.len() > 10);
    let prog = parser::parse(toks).expect("合法源码语法分析失败");
    assert_eq!(prog.items.len(), 1);

    assert!(lexer::tokenize("fn main() { let s = \"未闭合 }").is_err(), "未闭合字符串应报词法错误");
    assert!(parser::parse(lexer::tokenize("fn main( { }").unwrap()).is_err(), "括号不匹配应报语法错误");
    // 空语句与控制流省略分号应被接受
    assert!(parser::parse(lexer::tokenize("fn main() { ; let x: i64 = 1; if true { x; } while false { ; } }").unwrap()).is_ok());
}

#[test]
fn function_object_encode_decode_roundtrip() {
    use li_seed::lir::Ty;
    use li_seed::bytecode::FunctionObj;
    let f = FunctionObj {
        sym: "main::demo".into(),
        params: vec![Ty::I64, Ty::Str],
        ret: Ty::I64,
        local_count: 3,
        max_stack: 8,
        code: vec![0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0x31],
        relocs: vec![],
        strings: vec!["你好".into(), "demo".into()],
        is_test: false,
    };
    let bytes = bytecode::encode_func_obj(&f);
    let back = bytecode::decode_func_obj(&bytes).expect("函数对象解码失败");
    assert_eq!(back.sym, f.sym);
    assert_eq!(back.params, f.params);
    assert_eq!(back.ret, f.ret);
    assert_eq!(back.local_count, f.local_count);
    assert_eq!(back.max_stack, f.max_stack);
    assert_eq!(back.code, f.code);
    assert_eq!(back.strings, f.strings);
    assert!(!back.is_test);
    // 截断的函数对象必须被拒绝
    assert!(bytecode::decode_func_obj(&bytes[..bytes.len() - 1]).is_err());
}

#[test]
fn crc32_known_vectors() {
    assert_eq!(bytecode::crc32(b""), 0);
    assert_eq!(bytecode::crc32(b"123456789"), 0xCBF43926);
    assert_eq!(bytecode::crc32(b"LIBC"), bytecode::crc32(b"LIBC"));
}

// ==================== M2：x86-64 ELF 原生后端集成测试 ====================

/// 直接启动本机原生 ELF 可执行文件（x86-64 Linux 宿主）
fn run_native(path: &Path) -> std::process::Output {
    Command::new(path).output().expect("启动原生 ELF 失败")
}

#[test]
fn x86_64_elf_executable_structure_and_native_execution() {
    ensure_build();
    // 1) 构建 native_sum（递归、循环、负数与 i64 极值打印）
    let b = run_li(&["build", "examples/native_sum.li", "--target", "x86_64-unknown-linux-gnu", "-o", "build/rt_x86_sum", "--emit-asm"]);
    assert!(b.status.success(), "{}", stderr_of(&b));
    assert!(stdout_of(&b).contains("构建成功 [x86_64-unknown-linux-gnu]"), "{}", stdout_of(&b));
    let exe_path = root().join("build/rt_x86_sum");
    let exe = fs::read(&exe_path).unwrap();
    // 2) ELF 结构：ELF64 小端、ET_EXEC、x86-64
    assert_eq!(&exe[0..5], &[0x7F, b'E', b'L', b'F', 2]);
    assert_eq!(u16::from_le_bytes([exe[16], exe[17]]), 2); // ET_EXEC
    assert_eq!(u16::from_le_bytes([exe[18], exe[19]]), 62); // EM_X86_64
    let info = li_seed::elf_link::inspect_executable(&exe).expect("ELF 结构校验失败");
    assert!(info.has_nonexec_stack, "必须存在不可执行栈标记 PT_GNU_STACK");
    assert_eq!(info.loads.len(), 2, "应有代码段(RX)与只读数据段(R)两个 PT_LOAD");
    assert_eq!(info.loads[0].4, 5, "代码段权限应为 R|X");
    assert_eq!(info.loads[1].4, 4, "只读数据段权限应为 R");
    assert!(info.entry >= info.loads[0].1 && info.entry < info.loads[0].1 + info.loads[0].2, "入口应落在 RX 段内");
    // 对象文件与汇编清单均已写出
    assert!(root().join("build/rt_x86_sum.o").exists(), "应写出 ELF64 可重定位对象");
    assert!(root().join("build/rt_x86_sum.s").exists(), "应写出 x86-64 汇编清单");
    // 3) 真机直接执行并与 VM 输出逐字节一致
    let vm = run_li(&["run", "examples/native_sum.li"]);
    assert!(vm.status.success(), "{}", stderr_of(&vm));
    let native = run_native(&exe_path);
    assert_eq!(native.status.code(), Some(0), "native stderr={}", stderr_of(&native));
    assert_eq!(stdout_of(&native), stdout_of(&vm), "x86-64 原生输出应与 VM 完全一致");
    // 4) 另一个示例：hello
    let hb = run_li(&["build", "examples/hello.li", "--target", "x86_64-unknown-linux-gnu", "-o", "build/rt_x86_hello"]);
    assert!(hb.status.success(), "{}", stderr_of(&hb));
    let hn = run_native(&root().join("build/rt_x86_hello"));
    assert!(hn.status.success(), "{}", stderr_of(&hn));
    assert_eq!(stdout_of(&hn), "你好，li 语言！\n");
}

#[test]
fn x86_64_m2_language_increments_match_vm_output() {
    ensure_build();
    let vm = run_li(&["run", "examples/native_ctrl.li"]);
    assert!(vm.status.success(), "{}", stderr_of(&vm));
    let expected = "M2 原生子集验证\n16\n10\n65535\n18\n4950\n42\n-9223372036854775808\n";
    assert_eq!(stdout_of(&vm), expected, "VM 输出与期望不符");
    let b = run_li(&["build", "examples/native_ctrl.li", "--target", "x86_64-unknown-linux-gnu", "-o", "build/rt_x86_ctrl"]);
    assert!(b.status.success(), "{}", stderr_of(&b));
    let n = run_native(&root().join("build/rt_x86_ctrl"));
    assert_eq!(n.status.code(), Some(0), "native stderr={}", stderr_of(&n));
    assert_eq!(stdout_of(&n), expected, "x86-64 原生输出应与 VM 完全一致（区间 for、进制字面量、解引用）");
}

#[test]
fn x86_64_native_strings_arrays_and_structs_match_vm() {
    ensure_build();
    for (src, out_name) in [
        ("examples/native_str.li", "build/rt_x86_native_str"),
        ("examples/native_arr_struct.li", "build/rt_x86_native_arr_struct"),
    ] {
        let vm = run_li(&["run", src]);
        assert!(vm.status.success(), "VM {}: {}", src, stderr_of(&vm));
        let b = run_li(&["build", src, "--target", "x86_64-unknown-linux-gnu", "-O1", "-o", out_name]);
        assert!(b.status.success(), "build {}: {}", src, stderr_of(&b));
        let n = run_native(&root().join(out_name));
        assert_eq!(n.status.code(), Some(0), "native {} stderr={}", src, stderr_of(&n));
        assert_eq!(stdout_of(&n), stdout_of(&vm), "{} 原生输出应与 VM 完全一致", src);
    }
}

#[test]
fn x86_64_native_panic_goes_to_stderr_with_exit_101() {
    ensure_build();
    let b = run_li(&["build", "tests/e2e/panic_exit.li", "--target", "x86_64-unknown-linux-gnu", "-o", "build/rt_x86_panic"]);
    assert!(b.status.success(), "{}", stderr_of(&b));
    let n = run_native(&root().join("build/rt_x86_panic"));
    assert_eq!(n.status.code(), Some(101), "native stderr={}", stderr_of(&n));
    assert_eq!(stdout_of(&n), "panic 前输出\n", "panic 前的正常输出应保留在 stdout");
    assert!(stderr_of(&n).contains("e2e 预期陷阱"), "panic 消息必须写入 stderr，实际：{}", stderr_of(&n));
    assert!(!stdout_of(&n).contains("e2e 预期陷阱"), "panic 消息不应混入 stdout");
}

#[test]
fn elf_validator_rejects_corrupted_executables() {
    ensure_build();
    let b = run_li(&["build", "examples/hello.li", "--target", "x86_64-unknown-linux-gnu", "-o", "build/rt_x86_hello2"]);
    assert!(b.status.success(), "{}", stderr_of(&b));
    let good = fs::read(root().join("build/rt_x86_hello2")).unwrap();
    li_seed::elf_link::validate_elf_executable(&good).expect("原始可执行应合法");

    // 1) 入口被改为不在任何可执行段内
    let mut bad_entry = good.clone();
    bad_entry[24..32].copy_from_slice(&0u64.to_le_bytes());
    assert!(li_seed::elf_link::validate_elf_executable(&bad_entry).is_err(), "入口为 0 应被拒绝");

    // 2) 机器类型被篡改（改为 AArch64=183）
    let mut bad_machine = good.clone();
    bad_machine[18..20].copy_from_slice(&183u16.to_le_bytes());
    assert!(li_seed::elf_link::validate_elf_executable(&bad_machine).is_err(), "非 x86-64 应被拒绝");

    // 3) 文件截断（截掉 .rodata）
    let bad_trunc = good[..good.len() - 16].to_vec(); // 截掉 .rodata 尾部
    assert!(li_seed::elf_link::validate_elf_executable(&bad_trunc).is_err(), "截断文件应被拒绝");

    // 4) PT_GNU_STACK 被标记为可执行 → 违反 NX 约束
    let mut bad_stack = good.clone();
    let phoff = u64::from_le_bytes(good[32..40].try_into().unwrap()) as usize;
    let phnum = u16::from_le_bytes(good[56..58].try_into().unwrap()) as usize;
    let mut found = false;
    for i in 0..phnum {
        let p = phoff + i * 56;
        let ptype = u32::from_le_bytes(good[p..p + 4].try_into().unwrap());
        if ptype == 0x6474_E551 {
            bad_stack[p + 4..p + 8].copy_from_slice(&7u32.to_le_bytes()); // R|W|X
            found = true;
        }
    }
    assert!(found, "测试样例应包含 PT_GNU_STACK");
    assert!(li_seed::elf_link::validate_elf_executable(&bad_stack).is_err(), "可执行栈应被拒绝");

    // 5) 非 ELF 魔数 / 空文件
    let mut bad_magic = good.clone();
    bad_magic[0] = 0;
    assert!(li_seed::elf_link::validate_elf_executable(&bad_magic).is_err());
    assert!(li_seed::elf_link::validate_elf_executable(&[]).is_err());
}

#[test]
fn elf_linker_resolves_multiple_objects_and_detects_duplicates() {
    // 直接用后端产物做多对象链接测试：把同一对象拆成两次链接会产生重复全局符号
    ensure_build();
    let b = run_li(&["build", "examples/native_ctrl.li", "--target", "x86_64-unknown-linux-gnu", "-o", "build/rt_x86_dup"]);
    assert!(b.status.success(), "{}", stderr_of(&b));
    let obj = fs::read(root().join("build/rt_x86_dup.o")).unwrap();
    // 单对象链接应成功
    li_seed::elf_link::link_executable(&[obj.clone()], "__li_entry").expect("单对象链接应成功");
    // 重复链接同一对象：全局符号重复定义必须报错
    let err = li_seed::elf_link::link_executable(&[obj.clone(), obj.clone()], "__li_entry").expect_err("重复符号应报错");
    assert!(err.contains("重复定义"), "错误信息应指出重复定义：{}", err);
    // 入口符号不存在必须报错
    let err2 = li_seed::elf_link::link_executable(&[obj], "__no_such_entry").expect_err("缺少入口应报错");
    assert!(err2.contains("找不到入口符号"), "错误信息应指出缺少入口：{}", err2);
}

#[test]
fn optimizer_v1_folds_reduces_and_preserves_semantics() {
    ensure_build();
    // -O1（默认）：输出中应出现优化统计，且字节码镜像明显小于 -O0
    let o1 = run_li(&["build", "examples/const_opt.li", "-v", "-o", "build/rt_opt_o1.libc"]);
    assert!(o1.status.success(), "{}", stderr_of(&o1));
    let e1 = stderr_of(&o1);
    assert!(e1.contains("[优化] -O1"), "默认应启用优化器并打印统计：{}", e1);
    let s1 = fs::read(root().join("build/rt_opt_o1.libc")).unwrap();
    let o0 = run_li(&["build", "examples/const_opt.li", "-O0", "-v", "-o", "build/rt_opt_o0.libc"]);
    assert!(o0.status.success(), "{}", stderr_of(&o0));
    let e0 = stderr_of(&o0);
    assert!(!e0.contains("[优化]"), "-O0 不应输出优化统计：{}", e0);
    let s0 = fs::read(root().join("build/rt_opt_o0.libc")).unwrap();
    assert!(s1.len() < s0.len(), "-O1 镜像应小于 -O0：{} vs {}", s1.len(), s0.len());
    // 两个版本语义必须完全一致
    let r1 = run_li(&["vm", "build/rt_opt_o1.libc"]);
    let r0 = run_li(&["vm", "build/rt_opt_o0.libc"]);
    assert!(r1.status.success(), "{}", stderr_of(&r1));
    assert!(r0.status.success(), "{}", stderr_of(&r0));
    let expected = "const+opt\n7\n12\n6\n";
    assert_eq!(stdout_of(&r1), expected, "-O1 输出不符");
    assert_eq!(stdout_of(&r0), expected, "-O0 输出不符");
    // 优化后的程序同样可通过 x86-64 原生后端生成并直接运行
    let nx = run_li(&["build", "examples/const_opt.li", "--target", "x86_64-unknown-linux-gnu", "-o", "build/rt_opt_o1.x86"]);
    assert!(nx.status.success(), "{}", stderr_of(&nx));
    let run = run_native(&root().join("build/rt_opt_o1.x86"));
    assert!(run.status.success(), "{}", stderr_of(&run));
    assert_eq!(stdout_of(&run), expected, "x86-64 原生（优化后）输出不符");
}


#[test]
fn unified_object_layer_parses_macho_and_elf_objects() {
    ensure_build();
    // Mach-O 对象（aarch64-apple-darwin）
    let b1 = run_li(&["build", "examples/native_enum.li", "--target", "aarch64-apple-darwin", "-o", "build/rt_uof.native"]);
    assert!(b1.status.success(), "{}", stderr_of(&b1));
    let macho = fs::read(root().join("build/rt_uof.o")).expect("应生成 Mach-O 对象");
    let u1 = li_seed::object::parse_object(&macho).expect("统一对象层应能解析 Mach-O 对象");
    assert_eq!(u1.format, li_seed::object::ObjectFormat::MachO64);
    assert_eq!(u1.arch, "aarch64");
    assert!(u1.sections.iter().any(|s| s.name.contains("text")), "应包含代码节：{:?}", u1.sections);
    assert!(u1.symbols.iter().any(|s| s.name == "main::main" && s.defined), "应包含已定义符号 main::main：{:?}", u1.symbols);
    assert!(!u1.relocations.is_empty(), "Mach-O 对象应带重定位项");
    assert!(u1.relocations.iter().all(|r| r.kind.starts_with("ARM64_RELOC_")), "重定位类型应为 ARM64 体系：{:?}", u1.relocations);
    // ELF64 对象（x86_64-unknown-linux-gnu）
    let b2 = run_li(&["build", "examples/native_enum.li", "--target", "x86_64-unknown-linux-gnu", "-o", "build/rt_uof.x86"]);
    assert!(b2.status.success(), "{}", stderr_of(&b2));
    let elf = fs::read(root().join("build/rt_uof.o")).expect("应生成 ELF64 对象");
    let u2 = li_seed::object::parse_object(&elf).expect("统一对象层应能解析 ELF64 对象");
    assert_eq!(u2.format, li_seed::object::ObjectFormat::Elf64);
    assert_eq!(u2.arch, "x86_64");
    assert!(u2.sections.iter().any(|s| s.name == ".text"), "应包含 .text：{:?}", u2.sections);
    assert!(u2.symbols.iter().any(|s| s.name == "main::main" && s.defined), "应包含已定义符号 main::main：{:?}", u2.symbols);
    assert!(!u2.relocations.is_empty(), "ELF 对象应带重定位项");
    assert!(u2.relocations.iter().any(|r| r.kind == "R_X86_64_PLT32" || r.kind == "R_X86_64_PC32"), "应识别 x86-64 重定位类型：{:?}", u2.relocations);
    assert!(u2.relocations.iter().any(|r| r.section == ".text"), "重定位目标节应解析为 .text：{:?}", u2.relocations);
    // 统一摘要包含三类表
    let sum = u2.summary();
    assert!(sum.contains("格式: ELF64") && sum.contains("符号(") && sum.contains("重定位("), "摘要应包含统一三表：{}", sum);
    // 非法输入必须如实报错
    assert!(li_seed::object::parse_object(b"not an object").is_err(), "非法魔数应报错");
}

#[test]
fn backend_caps_table_is_consistent_and_shared_by_native_backends() {
    ensure_build();
    // 能力表：3 个已实现后端，格式/架构/验证方式齐全
    assert_eq!(li_seed::object::all_caps().len(), 3);
    let xc = li_seed::object::caps_for("x86_64-unknown-linux-gnu").expect("x86-64 能力表");
    assert_eq!(xc.format, li_seed::object::ObjectFormat::Elf64);
    let ac = li_seed::object::caps_for("aarch64-apple-darwin").expect("aarch64 能力表");
    assert_eq!(ac.format, li_seed::object::ObjectFormat::MachO64);
    assert!(li_seed::object::caps_for("riscv64-unknown-linux-gnu").is_none(), "未实现目标不应有已实现能力表");
    // li caps CLI 输出与能力表一致
    let out = run_li(&["caps"]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    let text = stdout_of(&out);
    for t in ["bytecode", "x86_64-unknown-linux-gnu", "aarch64-apple-darwin"] {
        assert!(text.contains(t), "li caps 应列出 {}：{}", t, text);
    }
    // 能力表前置检查：x86-64 已支持 f64 标量；aarch64 仍需拒绝并指明能力类别
    let src = root().join("build/rt_caps_f64.li");
    fs::write(&src, "fn main() { let x: f64 = 1.5; if x > 0.0 { __println_i64(1); } }\n").unwrap();
    let rx = run_li(&["build", "build/rt_caps_f64.li", "--target", "x86_64-unknown-linux-gnu", "-o", "build/rt_caps_f64.x86"]);
    assert!(rx.status.success(), "x86-64 原生应支持 f64 标量：{}", stderr_of(&rx));
    assert!(stdout_of(&rx).contains("构建成功"), "{}", stdout_of(&rx));
    let ra = run_li(&["build", "build/rt_caps_f64.li", "--target", "aarch64-apple-darwin", "-o", "build/rt_caps_f64.macho"]);
    assert!(!ra.status.success(), "f64 在 aarch64 上应被拒绝");
    let e = stderr_of(&ra);
    assert!(e.contains("原生后端 M1 子集暂不支持") || e.contains("原生后端 M2 子集暂不支持"), "诊断应指明能力表：{}", e);
    assert!(e.contains("f64浮点"), "诊断应指明 f64 能力类别：{}", e);
    // 同一 f64 程序在字节码（一等后端）上可运行
    let vm = run_li(&["run", "build/rt_caps_f64.li"]);
    assert!(vm.status.success(), "{}", stderr_of(&vm));
    assert_eq!(stdout_of(&vm), "1\n", "VM 应正确执行 f64 比较");
}
