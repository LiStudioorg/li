#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""原生自举检查：种子编译器编译 li-front 为 x86-64 ELF stage1，
再用该 stage1 原生二进制在若干样例上执行 `tokens` 模式，
与种子 `li tokens` 输出逐字节比对。全部使用原生 ELF 产物。
说明：stage1 目前仍只输出 LASM，尚不能输出 x86-64 ELF，因此 stage1→stage2 尚未闭环。"""
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LI = os.path.join(ROOT, "compiler", "bootstrap", "target", "release", "li")
FRONT = "compiler/li-front/src/main.li"
OUT = os.path.join(ROOT, "build", "selfhost")


def run(cmd, env=None):
    return subprocess.run(cmd, cwd=ROOT, env=env, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, text=True, timeout=120)


def main():
    os.makedirs(OUT, exist_ok=True)
    stage1 = os.path.join(OUT, "stage1_x86_64")
    r = run([LI, "build", FRONT, "-O0", "--target", "x86_64-unknown-linux-gnu", "-o", stage1])
    if r.returncode != 0:
        print("stage1 原生构建失败：" + r.stdout + r.stderr)
        return 1
    samples = ["examples/hello.li", "examples/fib.li", "examples/native_str.li",
               "compiler/li-front/src/lexer.li", "compiler/li-front/corpus/lex_ok.li"]
    samples = [p for p in samples if os.path.exists(os.path.join(ROOT, p))]
    ok = 0
    for rel in samples:
        env = dict(os.environ)
        env["LI_FRONT_INPUT"] = os.path.join(ROOT, rel)
        env.pop("LI_FRONT_CMD", None)
        env.pop("LI_FRONT_PKG", None)
        a = run([stage1], env=env)
        b = run([LI, "tokens", rel])
        if a.returncode != b.returncode or a.stdout != b.stdout:
            print(f"stage1 与种子不一致：{rel} rc=({a.returncode},{b.returncode})")
            return 1
        ok += 1
    print(f"原生 stage1 检查通过：{ok}/{len(samples)} 个样例 tokens 输出与种子逐字节一致")
    print("提示：stage1 仅输出 LASM，stage1→stage2 原生自举仍待实现（见 todo.md）")
    return 0


if __name__ == "__main__":
    sys.exit(main())
