#!/usr/bin/env python3
# “李”语言自动化测试运行器：正向输出比对、负向诊断、运行时错误、CLI 与缓存端到端测试。
import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CASES = ROOT / "tests" / "cases"
EXPECTED = ROOT / "tests" / "expected"

expected_failures = []
passed = 0
failed = 0


def run(binary, args, cwd=None, env=None, timeout=30):
    full_env = os.environ.copy()
    if env:
        full_env.update(env)
    proc = subprocess.run(
        [str(binary)] + [str(a) for a in args],
        cwd=str(cwd) if cwd else None,
        env=full_env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        timeout=timeout,
    )
    return proc.returncode, proc.stdout.decode("utf-8", "replace"), proc.stderr.decode("utf-8", "replace")


def check(name, condition, detail=""):
    global passed, failed
    if condition:
        passed += 1
    else:
        failed += 1
        expected_failures.append(name)
        print(f"失败：{name}")
        if detail:
            print("  " + detail.replace("\n", "\n  ")[:2000])


def positive_tests(binary, update_expected):
    files = sorted((CASES / "positive").glob("*.李"))
    check("存在正向测试用例", len(files) >= 10, f"实际数量：{len(files)}")
    with tempfile.TemporaryDirectory() as tmp:
        for case in files:
            base = case.stem
            rc, out, err = run(
                binary,
                ["--缓存=关闭", str(case)],
                cwd=tmp,
                env={"LI_TEST_ENV": "测试环境值"},
            )
            check(f"正向用例 {base} 退出码为 0", rc == 0, f"rc={rc}\nstderr={err}")
            exp_path = EXPECTED / f"{base}.txt"
            if update_expected:
                EXPECTED.mkdir(parents=True, exist_ok=True)
                exp_path.write_text(out, encoding="utf-8")
            elif exp_path.exists():
                expected = exp_path.read_text(encoding="utf-8")
                check(f"正向用例 {base} 输出匹配", out == expected,
                      f"期望：\n{expected}\n实际：\n{out}")
            # 关键用例在 GC 压力模式下输出必须一致
            if base in ("02_arithmetic", "05_structs_enums", "06_collections", "08_closures", "09_errors_options", "13_casts_traits_display", "14_stdlib_traits"):
                rc2, out2, err2 = run(
                    binary,
                    ["--缓存=关闭", "--GC压力", str(case)],
                    cwd=tmp,
                    env={"LI_TEST_ENV": "测试环境值"},
                )
                check(f"GC 压力 {base} 退出码为 0", rc2 == 0, f"rc={rc2}\nstderr={err2}")
                check(f"GC 压力 {base} 输出一致", out2 == out, f"普通：\n{out}\nGC压力：\n{out2}")


def negative_tests(binary):
    files = sorted((CASES / "negative").glob("*.李"))
    check("存在负向测试用例", len(files) >= 20, f"实际数量：{len(files)}")
    with tempfile.TemporaryDirectory() as tmp:
        for case in files:
            base = case.stem
            rc, out, err = run(binary, ["--缓存=关闭", str(case)], cwd=tmp)
            check(f"负向用例 {base} 退出码为 1", rc == 1, f"rc={rc}\nstderr={err}")
            check(f"负向用例 {base} 输出错误码", "错误 [李E" in err, err)
            # 编译错误不得开始执行
            check(f"负向用例 {base} 无标准输出", out == "", out)

    def expect_text(base, needle, desc):
        case = CASES / "negative" / f"{base}.李"
        rc, out, err = run(binary, ["--缓存=关闭", str(case)])
        check(f"负向用例 {base} {desc}", rc == 1 and needle in err, f"rc={rc}\nstderr={err}")

    expect_text("neg_undefined_suggest", "你是否想写", "包含编辑距离建议")
    expect_text("neg_immutable", "设 可变", "包含修复提示")
    expect_text("neg_format_unknown", "精度", "提示允许的格式说明符")
    expect_text("neg_non_exhaustive", "蓝", "列出缺失枚举变体")
    expect_text("neg_chained_assign", "连续赋值", "说明连续赋值错误")
    expect_text("neg_rw_conflict", "同时被读取与赋值", "说明读写冲突")
    expect_text("neg_unknown_method", "是否想写", "方法名拼写建议")
    expect_text("neg_unknown_type", "请检查类型名拼写", "类型拼写提示")
    expect_text("neg_trait_missing_method", "未实现特征", "特征必需方法缺失提示")


def runtime_tests(binary):
    files = sorted((CASES / "runtime").glob("*.李"))
    check("存在运行时测试用例", len(files) >= 12, f"实际数量：{len(files)}")
    special_overflow = {"rt_overflow", "rt_int_min_div"}
    with tempfile.TemporaryDirectory() as tmp:
        for case in files:
            base = case.stem
            if base in special_overflow:
                # 默认关闭溢出检查：回绕执行成功
                rc0, out0, err0 = run(binary, ["--缓存=关闭", str(case)], cwd=tmp)
                check(f"运行时用例 {base} 默认回绕退出码为 0", rc0 == 0, f"rc={rc0}\nstderr={err0}")
                rc, out, err = run(binary, ["--缓存=关闭", "--溢出检查", str(case)], cwd=tmp)
                check(f"运行时用例 {base} 溢出检查退出码为 2", rc == 2, f"rc={rc}\nstderr={err}")
                check(f"运行时用例 {base} 溢出错误码", "运行时错误 [李R1020]" in err, err)
                continue
            rc, out, err = run(binary, ["--缓存=关闭", str(case)], cwd=tmp)
            check(f"运行时用例 {base} 退出码为 2", rc == 2, f"rc={rc}\nstderr={err}")
            check(f"运行时用例 {base} 输出运行时错误码", "运行时错误 [李R" in err, err)
            check(f"运行时用例 {base} 包含修复提示", "提示：" in err, err)
        # 插值表达式运行时错误行号指向字符串所在行（第 4 行）
        rc, out, err = run(binary, ["--缓存=关闭", str(CASES / "runtime" / "rt_interp_line.李")])
        check("插值运行时错误行号正确", rc == 2 and ":4:1:" in err and "[李R1004]" in err,
              f"rc={rc}\nstderr={err}")


def cli_tests(binary):
    rc, out, err = run(binary, ["--帮助"])
    check("--帮助 退出码 0", rc == 0 and "用法" in out and "缓存" in out, out + err)
    rc, out, err = run(binary, ["--版本"])
    check("--版本 输出目标平台", rc == 0 and "李 0.1.0" in out and "目标平台" in out, out + err)
    rc, out, err = run(binary, ["--不存在的选项"])
    check("未知选项退出码 64", rc == 64 and "命令行错误" in err, f"rc={rc}\n{err}")
    rc, out, err = run(binary, ["--检查", str(CASES / "positive" / "01_hello.李")])
    check("--检查 正向用例返回 0", rc == 0 and "检查通过" in out, f"rc={rc}\n{out}{err}")
    rc, out, err = run(binary, ["--检查", str(CASES / "negative" / "neg_immutable.李")])
    check("--检查 负向用例返回 1", rc == 1 and "错误 [李E3002]" in err, f"rc={rc}\n{err}")
    rc, out, err = run(binary, ["--缓存=非法模式", str(CASES / "positive" / "01_hello.李")])
    check("非法缓存模式返回 64", rc == 64, f"rc={rc}\n{err}")

    with tempfile.TemporaryDirectory() as tmp:
        prog = Path(tmp) / "参数.李"
        prog.write_text('打印("参数={参数列表()}")\n', encoding="utf-8")
        rc, out, err = run(binary, ["--缓存=关闭", str(prog), "--", "甲", "乙"])
        check("-- 后程序参数传递", rc == 0 and "参数=[甲, 乙]" in out, out + err)


def format_tests(binary):
    with tempfile.TemporaryDirectory() as tmp:
        prog = Path(tmp) / "格式.李"
        prog.write_text(
            '设 值 = 42\n'
            '设 负 = -7\n'
            '设 浮 = 3.14159\n'
            '打印("[{值: 宽度=6, 零填充}]")\n'
            '打印("[{负: 宽度=6, 零填充}]")\n'
            '打印("[{值: 宽度=6, 对齐=左, 填充=.}]")\n'
            '打印("[{浮: 精度=3}]")\n'
            '打印("[{浮: 宽度=10, 对齐=右, 精度=2}]")\n'
            '打印("[{255: 进制=十六进制}]")\n'
            '打印("[{255: 进制=二进制, 宽度=12, 零填充}]")\n'
            '打印("{{字面}} {值: 符号=加号}")\n'
            '打印("{\\"hi\\": 调试}")\n',
            encoding="utf-8",
        )
        rc, out, err = run(binary, ["--缓存=关闭", str(prog)])
        lines = out.splitlines()
        expected = [
            "[000042]",
            "[-00007]",
            "[42....]",
            "[3.142]",
            "[      3.14]",
            "[ff]",
            "[000011111111]",
            "{字面} +42",
            '"hi"',
        ]
        check("格式说明符输出正确", rc == 0 and lines == expected,
              f"rc={rc}\n实际：{lines}\n期望：{expected}\nstderr={err}")
        # 精度说明符非法取值在编译期报错
        bad = Path(tmp) / "坏格式.李"
        bad.write_text('打印("{3.14: 精度=-1}")\n', encoding="utf-8")
        rc, out, err = run(binary, ["--缓存=关闭", str(bad)])
        check("非法精度取值在编译期报错", rc == 1 and "[李E2005]" in err, f"rc={rc}\n{err}")


def cache_tests(binary):
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        src = tmp / "主程序.李"
        src.write_text('设 可变 和 = 0\n对 i 在 [1, 2, 3, 4] { 和 += i }\n打印("和={和}")\n', encoding="utf-8")
        root = tmp / "缓存根"
        env = {"LI_CACHE_LOG": "1", "LI_CACHE_DIR": str(tmp / "env缓存")}

        rc, out, err = run(binary, ["--缓存=磁盘", f"--缓存目录={root}", str(src)], env=env)
        check("磁盘缓存首次未命中并写入", rc == 0 and "和=10" in out and "磁盘缓存未命中" in err and "已写入缓存" in err,
              f"rc={rc}\n{out}\n{err}")
        rc, out, err = run(binary, ["--缓存=磁盘", f"--缓存目录={root}", str(src)], env=env)
        check("磁盘缓存第二次命中", rc == 0 and "和=10" in out and "命中磁盘缓存" in err, f"{out}\n{err}")
        files = list(root.rglob("*.licache"))
        check("缓存文件位于目标平台分区", len(files) == 1 and files[0].parent.name != "",
              f"files={files}")
        if files:
            data = bytearray(files[0].read_bytes())
            check("缓存魔数与版本", data[:8] == b"LICACHE1", repr(data[:8]))
            data[len(data) // 2] ^= 0xFF
            files[0].write_bytes(bytes(data))
            rc, out, err = run(binary, ["--缓存=磁盘", f"--缓存目录={root}", str(src)], env=env)
            check("缓存损坏自动回退重编译", rc == 0 and "和=10" in out and "损坏" in err and "已写入缓存" in err,
                  f"rc={rc}\n{out}\n{err}")
            # 损坏文件应被重写为有效缓存
            rc, out, err = run(binary, ["--缓存=磁盘", f"--缓存目录={root}", str(src)], env=env)
            check("损坏回退后重新命中", rc == 0 and "命中磁盘缓存" in err, err)
            # 截断文件同样回退
            files = list(root.rglob("*.licache"))
            if files:
                files[0].write_bytes(b"LICACHE1\x01")
                rc, out, err = run(binary, ["--缓存=磁盘", f"--缓存目录={root}", str(src)], env=env)
                check("截断缓存回退重编译", rc == 0 and "损坏" in err, f"rc={rc}\n{err}")

        # 源文件变化导致缓存失效
        src.write_text('打印("已更新")\n', encoding="utf-8")
        rc, out, err = run(binary, ["--缓存=磁盘", f"--缓存目录={root}", str(src)], env=env)
        check("源码变化缓存未命中", rc == 0 and "已更新" in out and "未命中" in err, f"{out}\n{err}")

        # 只读模式不创建目录、不写入
        ro = tmp / "只读缓存"
        rc, out, err = run(binary, ["--缓存=只读", f"--缓存目录={ro}", str(src)], env=env)
        check("只读模式可执行且不创建目录", rc == 0 and "已更新" in out and not ro.exists(), f"rc={rc}\n{err}")
        # 只读模式可读取已有缓存
        rc, out, err = run(binary, ["--缓存=只读", f"--缓存目录={root}", str(src)], env=env)
        check("只读模式命中已有磁盘缓存", rc == 0 and "命中磁盘缓存" in err, f"rc={rc}\n{err}")

        # 内存模式：同一次进程内不会跨进程命中磁盘，应不写磁盘
        mem = tmp / "内存缓存"
        rc, out, err = run(binary, ["--缓存=内存", f"--缓存目录={mem}", str(src)], env=env)
        check("内存模式不写磁盘目录", rc == 0 and "已更新" in out and not mem.exists(), f"rc={rc}\n{err}")
        rc, out, err = run(binary, ["--缓存=内存", f"--缓存目录={mem}", str(src)], env=env)
        check("内存模式跨进程重新未命中", rc == 0 and "未命中" in err, err)

        # 关闭模式无缓存日志
        rc, out, err = run(binary, ["--缓存=关闭", f"--缓存目录={root}", str(src)], env=env)
        check("关闭模式不读写缓存", rc == 0 and "缓存" not in err, f"{out}\n{err}")

        # 空格形式选项与 LI_CACHE_DIR 环境变量
        rc, out, err = run(binary, ["--缓存", "磁盘", "--缓存目录", str(tmp / "空格缓存"), str(src)], env=env)
        check("支持空格形式缓存选项", rc == 0 and "已写入缓存" in err, f"rc={rc}\n{err}")
        rc, out, err = run(binary, ["--缓存=磁盘", str(src)], env=env)
        check("LI_CACHE_DIR 生效", rc == 0 and (tmp / "env缓存").exists(), f"rc={rc}\n{err}")


def module_tests(binary):
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        (tmp / "数学.李").write_text(
            '公开 定义 平方(x: 整数) -> 整数 { 返回 x * x }\n'
            '公开 结构 点 { x: 整数, y: 整数 }\n'
            '公开 枚举 颜色 { 红, 绿 }\n'
            '公开 定义 名称(c: 颜色) -> 文本 {\n'
            '    匹配 c { 颜色.红 => "红", 颜色.绿 => "绿", }\n'
            '}\n',
            encoding="utf-8",
        )
        (tmp / "重导出.李").write_text('公开 导入 数学\n', encoding="utf-8")
        main = tmp / "主.李"
        main.write_text(
            '导入 数学\n'
            '导入 数学.平方 为 方\n'
            '从 数学 导入 { 原点不存在, 点 }\n',
            encoding="utf-8",
        )
        # 缺失公开导出应报模块错误并指向主文件
        rc, out, err = run(binary, ["--缓存=关闭", str(main)], cwd=tmp)
        check("模块缺失公开导出报错", rc == 1 and "[李E2010]" in err and "没有公开导出" in err,
              f"rc={rc}\n{err}")
        main.write_text(
            '导入 数学\n'
            '导入 数学.平方 为 方\n'
            '从 数学 导入 { 点, 名称, 颜色 }\n'
            '设 p: 数学.点 = 数学.点 { x: 3, y: 4 }\n'
            '设 c = 颜色.绿\n'
            '打印("平方={数学.平方(5)} 别名={方(6)} 颜色={名称(c)} 点=({p.x},{p.y})")\n'
            '匹配 p { 数学.点 { x: x, y: y } => 打印("字段={x + y}") }\n',
            encoding="utf-8",
        )
        rc, out, err = run(binary, ["--缓存=关闭", str(main)], cwd=tmp)
        expected = "平方=25 别名=36 颜色=绿 点=(3,4)\n字段=7\n"
        check("文件模块导入与限定访问", rc == 0 and out == expected,
              f"rc={rc}\n实际：{out}\nstderr={err}")

        (tmp / "用重导出.李").write_text(
            '导入 重导出 为 重\n打印("重导出={重.平方(7)}")\n', encoding="utf-8")
        rc, out, err = run(binary, ["--缓存=关闭", str(tmp / "用重导出.李")], cwd=tmp)
        check("模块公开重导出", rc == 0 and "重导出=49" in out, f"rc={rc}\n{out}{err}")

        inline = tmp / "内联.李"
        inline.write_text(
            '模块 工具 {\n'
            '    公开 定义 加倍(x: 整数) -> 整数 { 返回 辅助(x) + 辅助(x) }\n'
            '    定义 辅助(x: 整数) -> 整数 { 返回 x }\n'
            '    公开 结构 盒值 { 值: 整数 }\n'
            '}\n'
            '设 b = 工具.盒值 { 值: 工具.加倍(21) }\n'
            '打印("内联={b.值}")\n',
            encoding="utf-8",
        )
        rc, out, err = run(binary, ["--缓存=关闭", str(inline)], cwd=tmp)
        check("内联模块声明与限定访问", rc == 0 and "内联=42" in out, f"rc={rc}\n{out}{err}")

        pkg = tmp / "包"
        (pkg / "src").mkdir(parents=True)
        (pkg / "李包.toml").write_text('名称 = "演示"\n', encoding="utf-8")
        (pkg / "库.李").write_text(
            '公开 定义 问候(名: 文本) -> 文本 { 返回 "你好，" + 名 }\n', encoding="utf-8")
        pkgmain = pkg / "src" / "主.李"
        pkgmain.write_text(
            '导入 包根.库\n设 名 = "李"\n打印("{库.问候(名)}")\n', encoding="utf-8")
        rc, out, err = run(binary, ["--缓存=关闭", str(pkgmain)], cwd=tmp)
        check("包根模块导入", rc == 0 and "你好，李" in out, f"rc={rc}\n{out}{err}")

        (tmp / "环甲.李").write_text('导入 环乙\n公开 定义 甲() -> 整数 { 返回 1 }\n', encoding="utf-8")
        (tmp / "环乙.李").write_text('导入 环甲\n公开 定义 乙() -> 整数 { 返回 2 }\n', encoding="utf-8")
        (tmp / "环主.李").write_text('导入 环乙\n打印("{环乙.乙()}")\n', encoding="utf-8")
        rc, out, err = run(binary, ["--缓存=关闭", str(tmp / "环主.李")], cwd=tmp)
        check("循环导入报错", rc == 1 and "[李E2010]" in err and "循环导入" in err,
              f"rc={rc}\n{err}")

        # 依赖内容变化必须使缓存失效，且同一依赖再次执行可命中
        dep = tmp / "依赖.李"
        dep.write_text('公开 定义 值() -> 整数 { 返回 1 }\n', encoding="utf-8")
        user = tmp / "用依赖.李"
        user.write_text('导入 依赖\n打印("值={依赖.值()}")\n', encoding="utf-8")
        root = tmp / "模块缓存"
        env = {"LI_CACHE_LOG": "1"}
        rc1, out1, err1 = run(binary, ["--缓存=磁盘", f"--缓存目录={root}", str(user)], cwd=tmp, env=env)
        dep.write_text('公开 定义 值() -> 整数 { 返回 2 }\n', encoding="utf-8")
        rc2, out2, err2 = run(binary, ["--缓存=磁盘", f"--缓存目录={root}", str(user)], cwd=tmp, env=env)
        rc3, out3, err3 = run(binary, ["--缓存=磁盘", f"--缓存目录={root}", str(user)], cwd=tmp, env=env)
        check("依赖变化触发缓存失效",
              rc1 == 0 and "值=1" in out1 and rc2 == 0 and "值=2" in out2 and
              "未命中" in err2 and rc3 == 0 and "命中磁盘缓存" in err3,
              f"rc={rc1}/{rc2}/{rc3}\n{out1}{out2}{out3}\n{err1}{err2}{err3}")


def repo_hygiene_tests():
    if not (ROOT / ".git").exists():
        return
    try:
        tracked = subprocess.run(
            ["git", "ls-files"], cwd=str(ROOT), stdout=subprocess.PIPE, stderr=subprocess.PIPE
        ).stdout.decode("utf-8", "replace").splitlines()
        check("方案.md 未被版本库跟踪", "方案.md" not in tracked, "发现 方案.md 已进入 git 索引")
        ignored = subprocess.run(
            ["git", "check-ignore", "-q", "方案.md"], cwd=str(ROOT)
        ).returncode
        check("方案.md 已被 .gitignore 忽略", ignored == 0)
    except OSError:
        pass


def doc_hygiene_tests():
    forbidden = ["企业" + "级别", "第一" + "版"]
    roots = [ROOT / "README.md", ROOT / "AGENTS.md", ROOT / "todo.md"]
    roots += sorted((ROOT / "docs").glob("*.md"))
    bad = []
    for p in roots:
        if not p.exists():
            bad.append(f"缺少文档：{p.relative_to(ROOT)}")
            continue
        text = p.read_text(encoding="utf-8")
        for word in forbidden:
            if word in text:
                bad.append(f"{p.relative_to(ROOT)} 包含禁用词")
    check("文档齐全且不含禁用词", not bad, "\n".join(bad))
    for p in [ROOT / "src" / f for f in os.listdir(ROOT / "src") if f.endswith((".cpp", ".hpp"))]:
        text = p.read_text(encoding="utf-8")
        for word in forbidden:
            if word in text:
                bad.append(f"{p.relative_to(ROOT)} 包含禁用词")
    check("源码注释不含禁用词", not [b for b in bad if b.startswith("src/")], "\n".join(bad))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", required=True)
    parser.add_argument("--更新期望", action="store_true")
    args = parser.parse_args()
    binary = Path(args.binary).resolve()
    if not binary.exists():
        print(f"找不到编译器二进制：{binary}")
        return 2
    positive_tests(binary, args.更新期望)
    negative_tests(binary)
    runtime_tests(binary)
    cli_tests(binary)
    format_tests(binary)
    cache_tests(binary)
    module_tests(binary)
    repo_hygiene_tests()
    doc_hygiene_tests()
    print(f"测试完成：通过 {passed} 项，失败 {failed} 项")
    if failed:
        for name in expected_failures:
            print(f"  - {name}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
