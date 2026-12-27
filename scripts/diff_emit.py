#!/usr/bin/env python3
"""M3.3 发射器差分：种子 `li build -O0 --target bytecode` + `li vm --disasm`
与 li 语言发射器（LI_FRONT_CMD=emit）输出的反汇编清单逐字节比较。

用法：python3 scripts/diff_emit.py [文件或目录...]
默认比较 compiler/li-front/emit_corpus/ 与 examples/hello.li。
仅用于种子支持的「最小核心子集」程序；比较通过即表示指令序列、局部槽编号、
字节偏移、标签回填、函数顺序与死函数消除均与种子一致。
"""
import os
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LI = os.path.join(ROOT, "compiler", "bootstrap", "target", "release", "li")
FRONT = os.path.join(ROOT, "compiler", "li-front", "src", "main.li")


def collect(arg_paths):
    files = []
    for a in arg_paths:
        p = os.path.abspath(a)
        if os.path.isdir(p):
            for dp, _, fns in os.walk(p):
                for fn in sorted(fns):
                    if fn.endswith(".li"):
                        files.append(os.path.join(dp, fn))
        elif p.endswith(".li") and os.path.isfile(p):
            files.append(p)
    return sorted(set(files))


def seed_disasm(path, tmp):
    img = os.path.join(tmp, "img.libc")
    r = subprocess.run([LI, "build", path, "-O0", "--target", "bytecode", "-o", img],
                       cwd=ROOT, capture_output=True, text=True, timeout=60)
    if r.returncode != 0:
        return None, None, f"种子构建失败：{r.stderr.strip()[:200]}"
    r2 = subprocess.run([LI, "vm", img, "--disasm"], cwd=ROOT, capture_output=True, text=True, timeout=60)
    if r2.returncode != 0:
        return None, None, f"种子反汇编失败：{r2.stderr.strip()[:200]}"
    return r2.returncode, r2.stdout, None


def front_emit(path):
    env = dict(os.environ)
    env["LI_FRONT_INPUT"] = path
    env["LI_FRONT_CMD"] = "emit"
    r = subprocess.run([LI, "run", FRONT, "--policy", "allow"], cwd=ROOT, env=env,
                       capture_output=True, text=True, timeout=180)
    return r.returncode, r.stdout, r.stderr


def main():
    args = sys.argv[1:]
    if not args:
        args = [os.path.join(ROOT, "compiler/li-front/emit_corpus"), os.path.join(ROOT, "examples/hello.li")]
    files = collect(args)
    passed = 0
    failed = []
    with tempfile.TemporaryDirectory() as tmp:
        for f in files:
            rel = os.path.relpath(f, ROOT)
            s_rc, s_out, s_err = seed_disasm(f, tmp)
            if s_err is not None:
                failed.append((rel, s_err))
                continue
            f_rc, f_out, f_err = front_emit(f)
            if f_rc == 0 and f_out == s_out:
                passed += 1
            else:
                sl, fl = s_out.splitlines(), f_out.splitlines()
                detail = f"反汇编不一致（种子 {len(sl)} 行 / 发射器 {len(fl)} 行）"
                for i in range(max(len(sl), len(fl))):
                    a = sl[i] if i < len(sl) else "<缺行>"
                    b = fl[i] if i < len(fl) else "<缺行>"
                    if a != b:
                        detail += f"；第 {i+1} 行：种子={a!r} 发射器={b!r}"
                        break
                if f_rc != 0:
                    detail = f"发射器退出码 {f_rc}；stdout={f_out.strip()[:200]!r} stderr={f_err.strip()[:200]!r}"
                failed.append((rel, detail))
    print(f"字节码发射器差分：共 {len(files)} 个文件，一致 {passed}，不一致 {len(failed)}")
    for rel, detail in failed:
        print(f"  [不一致] {rel}: {detail}")
    return 0 if not failed else 1


if __name__ == "__main__":
    sys.exit(main())
