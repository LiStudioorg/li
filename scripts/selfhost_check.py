#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""M3.4 首次自举样例级闭环：
  种子编译器（Rust）→ 编译 li 语言前端源码得到 stage1 编译器镜像 →
  stage1 把样例源码编译为 LASM 清单 → 种子汇编器 li asm 链接得到 stage2 可执行镜像 →
  新进程执行 stage2，输出与退出码必须与种子 li run 完全一致。
"""
import glob
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LI = os.path.join(ROOT, "compiler/bootstrap/target/release/li")
FRONT_MAIN = "compiler/li-front/src/main.li"
OUT = os.path.join(ROOT, "build/selfhost")


def run(cmd, cwd=ROOT, env=None):
    return subprocess.run(cmd, cwd=cwd, env=env, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, text=True)


def full_package_selfhost():
    """完整包模式自举：stage1 由 li 前端包模式发射 → stage1 编译自身得 stage2 →
    stage2 再编译自身得 stage3，要求 stage2/stage3 LASM 与镜像哈希一致。"""
    import hashlib, time
    os.makedirs(OUT, exist_ok=True)
    stage1_lasm = os.path.join(OUT, "stage1_pkg.lasm")
    stage1 = os.path.join(OUT, "stage1_pkg.libc")
    env = dict(os.environ)
    env.update({
        "LI_FRONT_PKG": "compiler/li-front",
        "LI_ROOT": ROOT,
        "LI_FRONT_CMD": "lasm",
    })
    t0 = time.time()
    print("[1/4] 种子运行 li 前端包模式发射 stage1（预计数分钟）...")
    if not os.path.exists(stage1_lasm) or os.path.getsize(stage1_lasm) == 0:
        with open(stage1_lasm, "w", encoding="utf-8") as f:
            r = subprocess.run([LI, "run", FRONT_MAIN, "--policy", "allow"],
                               cwd=ROOT, env={**env, "LI_MAX_STEPS": "100000000000"},
                               stdout=f, stderr=subprocess.PIPE, text=True)
        if r.returncode != 0:
            print("stage1 发射失败：" + r.stderr[:500]); return 1
    else:
        print("  复用已有 stage1_pkg.lasm")
    r = run([LI, "asm", stage1_lasm, "-o", stage1])
    if r.returncode != 0:
        print("stage1 汇编失败：" + r.stdout + r.stderr); return 1
    print(f"  stage1 ok ({time.time()-t0:.1f}s)")

    outputs = {}
    for stage in (2, 3):
        compiler = stage1 if stage == 2 else os.path.join(OUT, "stage2_pkg.libc")
        lasm = os.path.join(OUT, f"stage{stage}_pkg.lasm")
        t1 = time.time()
        print(f"[{stage-1}/4] stage{stage-1} 编译自身 → stage{stage}（预计数分钟）...")
        with open(lasm, "w", encoding="utf-8") as f:
            r = subprocess.run([LI, "vm", compiler, "--max-steps", "100000000000"],
                               cwd=ROOT, env=env, stdout=f, stderr=subprocess.PIPE, text=True)
        if r.returncode != 0:
            print(f"stage{stage} 编译失败 rc={r.returncode}：" + r.stderr[:500]); return 1
        img = os.path.join(OUT, f"stage{stage}_pkg.libc")
        r = run([LI, "asm", lasm, "-o", img])
        if r.returncode != 0:
            print(f"stage{stage} 汇编失败：" + r.stdout + r.stderr); return 1
        h = hashlib.sha256(open(lasm, "rb").read()).hexdigest()
        hi = hashlib.sha256(open(img, "rb").read()).hexdigest()
        outputs[stage] = (h, hi)
        print(f"  stage{stage} ok ({time.time()-t1:.1f}s) lasm_sha256={h[:16]}... libc_sha256={hi[:16]}...")
    print("[4/4] 比较 stage2 / stage3 ...")
    if outputs[2][0] != outputs[3][0]:
        print("失败：stage2 与 stage3 LASM 哈希不一致"); return 1
    if outputs[2][1] != outputs[3][1]:
        print("失败：stage2 与 stage3 镜像哈希不一致"); return 1
    print(f"完整包模式自举通过：stage2 == stage3（LASM {outputs[2][0]}，镜像 {outputs[2][1]}）")
    return 0


def main():
    if "--full" in sys.argv:
        return full_package_selfhost()
    os.makedirs(OUT, exist_ok=True)
    stage1 = os.path.join(OUT, "stage1.libc")
    r = run([LI, "build", FRONT_MAIN, "-O0", "--target", "bytecode", "-o", stage1])
    if r.returncode != 0:
        print("stage1 构建失败：" + r.stdout + r.stderr)
        return 1
    files = sorted(glob.glob(os.path.join(ROOT, "compiler/li-front/emit_corpus/*.li")))
    files.append(os.path.join(ROOT, "examples/hello.li"))
    ok = 0
    for idx, src in enumerate(files):
        rel = os.path.relpath(src, ROOT)
        env = dict(os.environ)
        env["LI_FRONT_INPUT"] = src
        env["LI_FRONT_CMD"] = "lasm"
        lasm = os.path.join(OUT, f"stage1_{idx}.lasm")
        r = run([LI, "vm", stage1, "--max-steps", "500000000"], env=env)
        if r.returncode != 0 or not r.stdout.startswith("LASM1\n"):
            print(f"stage1 编译失败 {rel}：rc={r.returncode} {r.stderr[:200]}")
            return 1
        open(lasm, "w", encoding="utf-8").write(r.stdout)
        img = os.path.join(OUT, f"stage2_{idx}.libc")
        r = run([LI, "asm", lasm, "-o", img])
        if r.returncode != 0:
            print(f"stage2 链接失败 {rel}：{r.stdout} {r.stderr}")
            return 1
        rr = run([LI, "vm", img])
        seed = run([LI, "run", rel])
        if rr.returncode != seed.returncode or rr.stdout != seed.stdout:
            print(f"stage2 与种子不一致 {rel}：stage2 rc={rr.returncode} out={rr.stdout!r}；"
                  f"种子 rc={seed.returncode} out={seed.stdout!r}")
            return 1
        ok += 1
    print(f"自举 stage1→stage2 样例级闭环通过：{ok}/{len(files)} 例输出与退出码与种子一致")
    return 0


if __name__ == "__main__":
    sys.exit(main())
