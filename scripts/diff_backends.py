#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""M3.5 跨目标差分：同一 li 源程序在 bytecode VM、x86-64 原生（真机执行）、
AArch64 原生（arm64_emu 模拟）三目标上的 stdout 与退出码必须一致。"""
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LI = os.path.join(ROOT, "compiler/bootstrap/target/release/li")
CASES = ["hello", "fib", "native_sum", "native_ctrl", "native_enum"]


def run(cmd):
    return subprocess.run(cmd, cwd=ROOT, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, text=True)


def main():
    ok = 0
    for name in CASES:
        src = f"examples/{name}.li"
        vm = run([LI, "run", src])
        r = run([LI, "build", src, "--target", "x86_64-unknown-linux-gnu",
                 "-o", f"build/matrix_{name}.x86"])
        if r.returncode != 0:
            print("x86-64 构建失败", name, r.stdout, r.stderr)
            return 1
        x86 = run([os.path.join(ROOT, f"build/matrix_{name}.x86")])
        r = run([LI, "build", src, "--target", "aarch64-apple-darwin",
                 "-o", f"build/matrix_{name}.arm64"])
        if r.returncode != 0:
            print("AArch64 构建失败", name, r.stdout, r.stderr)
            return 1
        arm = run([LI, "emu", f"build/matrix_{name}.arm64"])
        same = (vm.returncode == x86.returncode == arm.returncode
                and vm.stdout == x86.stdout == arm.stdout)
        if not same:
            print(f"跨后端不一致 {name}: vm=({vm.returncode},{vm.stdout!r}) "
                  f"x86=({x86.returncode},{x86.stdout!r}) arm=({arm.returncode},{arm.stdout!r})")
            return 1
        ok += 1
    print(f"跨后端差分通过：{ok}/{len(CASES)} 例（bytecode VM / x86-64 原生 / AArch64 模拟）输出与退出码一致")
    return 0


if __name__ == "__main__":
    sys.exit(main())
