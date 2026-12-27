#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""基准套件：x86-64 原生编译耗时、ELF 体积、原生运行耗时与输出校验（JSON 输出到 build/bench.json）。"""
import glob
import json
import os
import subprocess
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LI = os.path.join(ROOT, "compiler/bootstrap/target/release/li")
EXPECT = {"fib.li": "46368", "sort.li": "9", "strings.li": "400", "ai.li": "24000"}


def main():
    os.makedirs(os.path.join(ROOT, "build"), exist_ok=True)
    rows = []
    ok = True
    for src in sorted(glob.glob(os.path.join(ROOT, "benchmarks/*.li"))):
        name = os.path.basename(src)
        rel = os.path.relpath(src, ROOT)
        img = os.path.join(ROOT, "build", "bench_" + name.replace(".li", ".x86"))
        t0 = time.time()
        r = subprocess.run([LI, "build", rel, "-O0", "--target", "x86_64-unknown-linux-gnu", "-o", img],
                           cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        build_ms = int((time.time() - t0) * 1000)
        if r.returncode != 0:
            print("构建失败", name, r.stdout, r.stderr)
            return 1
        t0 = time.time()
        rr = subprocess.run([img], cwd=ROOT, stdout=subprocess.PIPE,
                            stderr=subprocess.PIPE, text=True)
        run_ms = int((time.time() - t0) * 1000)
        out = rr.stdout.strip()
        good = rr.returncode == 0 and out == EXPECT.get(name)
        ok = ok and good
        rows.append({"name": name, "build_ms": build_ms, "run_ms": run_ms,
                     "binary_bytes": os.path.getsize(img), "output": out, "ok": good})
    data = {"backend": "x86_64-unknown-linux-gnu", "opt": "-O0", "cases": rows}
    open(os.path.join(ROOT, "build/bench.json"), "w", encoding="utf-8").write(
        json.dumps(data, ensure_ascii=False, indent=2))
    for x in rows:
        print(f"  {x['name']}: 构建 {x['build_ms']}ms 运行 {x['run_ms']}ms ELF {x['binary_bytes']}B 输出 {x['output']} {'OK' if x['ok'] else 'FAIL'}")
    if not ok:
        print("基准输出校验失败")
        return 1
    print(f"基准套件通过：{len(rows)}/{len(rows)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
