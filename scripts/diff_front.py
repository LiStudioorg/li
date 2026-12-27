#!/usr/bin/env python3
"""M3 前端差分：种子 `li tokens` vs li 语言词法器 compiler/li-front。

用法：python3 scripts/diff_front.py [文件或目录...]
默认对 compiler/li-front/corpus/、tests/lang/、examples/ 下全部 .li 文件做差分：
  - 成功（退出码 0）：逐字节比较 stdout；
  - 词法错误（种子退出码 1，错误写 stderr；前端写 stdout）：比较「词法错误 行:列: 信息」文本；
  - 其它退出码不一致即失败。任何不一致都会打印首个差异并以非零码退出。
"""
import os
import subprocess
import sys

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


def run_seed(path):
    r = subprocess.run([LI, "tokens", path], cwd=ROOT, capture_output=True, text=True, timeout=60)
    return r.returncode, r.stdout, r.stderr


def run_front(path):
    env = dict(os.environ)
    env["LI_FRONT_INPUT"] = path
    r = subprocess.run([LI, "run", FRONT, "--policy", "allow"], cwd=ROOT, env=env,
                       capture_output=True, text=True, timeout=120)
    return r.returncode, r.stdout, r.stderr


def main():
    args = sys.argv[1:]
    if not args:
        args = [os.path.join(ROOT, d) for d in ("compiler/li-front/corpus", "tests/lang", "examples")]
    files = collect(args)
    passed = 0
    failed = []
    for f in files:
        rel = os.path.relpath(f, ROOT)
        try:
            s_rc, s_out, s_err = run_seed(f)
            f_rc, f_out, f_err = run_front(f)
        except Exception as exc:  # noqa: BLE001
            failed.append((rel, f"执行异常：{exc}"))
            continue
        if s_rc == 0 and f_rc == 0:
            if s_out == f_out:
                passed += 1
            else:
                sl, fl = s_out.splitlines(), f_out.splitlines()
                detail = f"stdout 不一致（种子 {len(sl)} 行 / 前端 {len(fl)} 行）"
                for i in range(max(len(sl), len(fl))):
                    a = sl[i] if i < len(sl) else "<缺行>"
                    b = fl[i] if i < len(fl) else "<缺行>"
                    if a != b:
                        detail += f"；第 {i+1} 行：种子={a!r} 前端={b!r}"
                        break
                failed.append((rel, detail))
        elif s_rc == 1 and f_rc == 1:
            stext = s_err.strip()
            ftext = f_out.strip()
            if stext == ftext and stext.startswith("词法错误"):
                passed += 1
            else:
                failed.append((rel, f"词法错误不一致：种子={stext!r} 前端={ftext!r}"))
        else:
            failed.append((rel, f"退出码不一致或行为不符：种子 rc={s_rc} stderr={s_err.strip()[:120]!r}；前端 rc={f_rc} stdout={f_out.strip()[:120]!r} stderr={f_err.strip()[:120]!r}"))

    print(f"前端差分：共 {len(files)} 个文件，一致 {passed}，不一致 {len(failed)}")
    for rel, detail in failed:
        print(f"  [不一致] {rel}: {detail}")
    return 0 if not failed else 1


if __name__ == "__main__":
    sys.exit(main())
