#!/usr/bin/env python3
"""M3.3b 发射器可执行闭环：li 前端（LI_FRONT_CMD=lasm）→ li asm 汇编链接 → 种子 VM 新进程执行，
与种子直接编译运行（li run）逐字节比较 stdout 与退出码。

使用临时目录，不污染工程；每个文件独立编译、独立子进程执行。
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
            env = dict(os.environ)
            env["LI_FRONT_INPUT"] = f
            env["LI_FRONT_CMD"] = "lasm"
            lasm_path = os.path.join(tmp, "x.lasm")
            lib_path = os.path.join(tmp, "x.libc")
            try:
                r1 = subprocess.run([LI, "run", FRONT, "--policy", "allow"], cwd=ROOT, env=env,
                                    capture_output=True, text=True, timeout=180)
                if r1.returncode != 0:
                    failed.append((rel, f"lasm 生成失败 rc={r1.returncode} stderr={r1.stderr.strip()[:160]} stdout={r1.stdout.strip()[:160]}"))
                    continue
                with open(lasm_path, "w", encoding="utf-8") as fh:
                    fh.write(r1.stdout)
                r2 = subprocess.run([LI, "asm", lasm_path, "-o", lib_path], cwd=ROOT,
                                    capture_output=True, text=True, timeout=60)
                if r2.returncode != 0:
                    failed.append((rel, f"li asm 失败 rc={r2.returncode} stderr={r2.stderr.strip()[:200]}"))
                    continue
                r3 = subprocess.run([LI, "vm", lib_path], cwd=ROOT, capture_output=True, text=True, timeout=60)
                r4 = subprocess.run([LI, "run", f], cwd=ROOT, capture_output=True, text=True, timeout=60)
            except Exception as exc:  # noqa: BLE001
                failed.append((rel, f"执行异常：{exc}"))
                continue
            if r3.returncode == r4.returncode and r3.stdout == r4.stdout:
                passed += 1
            else:
                failed.append((rel, f"运行结果不一致：li发射镜像 rc={r3.returncode} out={r3.stdout[:120]!r} err={r3.stderr[:120]!r}；种子 rc={r4.returncode} out={r4.stdout[:120]!r}"))
    print(f"发射器可执行闭环（li lasm→li asm→li vm）：共 {len(files)} 个文件，一致 {passed}，不一致 {len(failed)}")
    for rel, detail in failed:
        print(f"  [不一致] {rel}: {detail}")
    return 0 if not failed else 1


if __name__ == "__main__":
    sys.exit(main())
