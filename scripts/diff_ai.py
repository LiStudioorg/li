#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""AI 官方库差分测试：运行 examples/ai_demo.li，把每一行浮点输出与纯 Python 参考实现逐项对比。
用法：python3 scripts/diff_ai.py   （在 li/ 根目录运行）
"""
import math
import subprocess
import sys

LI = "compiler/bootstrap/target/release/li"
EPS = 1e-6

def matmul(a, b, m, k, n):
    out = []
    for i in range(m):
        for j in range(n):
            s = 0.0
            for p in range(k):
                s += a[i * k + p] * b[p * n + j]
            out.append(s)
    return out

def softmax(xs):
    mx = max(xs)
    ex = [math.exp(x - mx) for x in xs]
    s = sum(ex)
    return [e / s for e in ex]

def mse_grad(pred, target):
    n = len(pred)
    return [2.0 * (p - t) / n for p, t in zip(pred, target)]

def train_linear(xs, ys, lr, steps):
    n = len(xs)
    w = [0.0, 0.0]
    for _ in range(steps):
        g0 = 0.0
        g1 = 0.0
        for x, y in zip(xs, ys):
            err = (w[0] + w[1] * x) - y
            g0 += 2.0 * err
            g1 += 2.0 * err * x
        g0 /= n
        g1 /= n
        w[0] -= lr * g0
        w[1] -= lr * g1
    return w

def linear_predict(w, x):
    s = w[0]
    for i in range(len(x)):
        s += w[i + 1] * x[i]
    return s

def linear_mse_grad(w, x, t):
    err = linear_predict(w, x) - t
    c = 2.0 * err
    return [c] + [c * v for v in x]

def linear_mse_grad_numeric(w, x, t, eps):
    out = []
    for j in range(len(w)):
        wp = list(w); wm = list(w)
        wp[j] += eps; wm[j] -= eps
        lp = (linear_predict(wp, x) - t) ** 2
        lm = (linear_predict(wm, x) - t) ** 2
        out.append((lp - lm) / (2.0 * eps))
    return out

def expected_values():
    exp = []
    # 1) matmul
    a = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]      # [2,3]
    b = [7.0, 8.0, 9.0, 10.0, 11.0, 12.0]    # [3,2]
    exp += matmul(a, b, 2, 3, 2)
    # 2) softmax
    exp += softmax([1.0, 2.0, 3.0])
    # 3) 标量数学
    exp += [
        math.exp(1.5), math.log(7.25), math.sqrt(2.0),
        1.0 / (1.0 + math.exp(-0.8)), math.tanh(-0.6),
        max(0.0, -3.0), max(0.0, 4.5),
    ]
    # 4) 交叉熵
    exp.append(-math.log(0.2))
    # 5) MSE
    pred = [2.0, 4.0, 6.0]; tgt = [1.0, 4.0, 9.0]
    exp.append(sum((p - t) ** 2 for p, t in zip(pred, tgt)) / 3.0)
    exp += mse_grad(pred, tgt)
    # 6) 线性回归
    xs = [0.0, 1.0, 2.0, 3.0, 4.0]
    ys = [1.0, 3.0, 5.0, 7.0, 9.0]
    exp += train_linear(xs, ys, 0.02, 600)
    # 7) 解析 vs 数值梯度差
    ww = [0.5, -1.25, 2.0]; xx = [3.0, -0.5]
    ga = linear_mse_grad(ww, xx, 1.75)
    gn = linear_mse_grad_numeric(ww, xx, 1.75, 0.000001)
    exp.append(max(abs(p - q) for p, q in zip(ga, gn)))
    # 8) 线性层 + ReLU：x[2,2] × w[2,2] + bias
    x2 = [1.0, 2.0, 3.0, 4.0]; w2 = [1.0, -1.0, 0.5, 2.0]; bias = [0.25, -0.5]
    y = matmul(x2, w2, 2, 2, 2)
    yb = [y[0] + bias[0], y[1] + bias[1], y[2] + bias[0], y[3] + bias[1]]
    exp += [max(0.0, v) for v in yb]
    return exp

def main():
    proc = subprocess.run([LI, "run", "examples/ai_demo.li"], capture_output=True, text=True)
    if proc.returncode != 0:
        print("差分测试失败：li run 返回", proc.returncode)
        print(proc.stdout[-500:]); print(proc.stderr[-500:])
        return 1
    got = []
    for line in proc.stdout.strip().splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            got.append(float(line))
        except ValueError:
            print(f"差分测试失败：非数值输出行 `{line}`")
            return 1
    exp = expected_values()
    if len(got) != len(exp):
        print(f"差分测试失败：输出行数 {len(got)} != 期望 {len(exp)}")
        return 1
    worst = 0.0
    worst_i = -1
    fails = 0
    for i, (g, e) in enumerate(zip(got, exp)):
        d = abs(g - e)
        scale = max(1.0, abs(e))
        if d / scale > worst:
            worst = d / scale; worst_i = i
        if d > EPS * scale:
            fails += 1
            print(f"  [不一致] 第 {i + 1} 项：li={g!r}，Python={e!r}，差={d:.3e}")
    print(f"AI 差分测试：{len(exp)} 项，不一致 {fails} 项，最大相对误差 {worst:.3e}（第 {worst_i + 1} 项），容差 {EPS}")
    # 额外断言：梯度校验差、训练收敛
    # 布局：第 7 组 max_abs_diff 在倒数第 5 项（索引 21），训练权重在其前两项
    diff_grad = got[len(exp) - 5]
    w0, w1 = got[len(exp) - 7], got[len(exp) - 6]
    if not (diff_grad < 1e-4):
        print(f"梯度校验失败：max_abs_diff={diff_grad}")
        return 1
    if not (abs(w0 - 1.0) < 0.01 and abs(w1 - 2.0) < 0.01):
        print(f"训练未收敛：w={w0},{w1}")
        return 1
    return 0 if fails == 0 else 1

if __name__ == "__main__":
    sys.exit(main())
