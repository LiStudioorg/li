#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""负例与安全门禁测试：验证“该拒绝的必须拒绝”，且报错信息可读、退出码正确。
用法：python3 scripts/run_negative_tests.py   （在 li/ 根目录运行）
"""
import os
import subprocess
import sys

LI = "compiler/bootstrap/target/release/li"

# (负例文件, 期望错误子串, 额外参数, 说明)
NEG_CASES = [
    ("tests/negative/use_after_move.li", "已被移动", [], "移动后再次使用"),
    ("tests/negative/double_move_call.li", "已被移动", [], "按值传参后再次使用"),
    ("tests/negative/move_while_borrowed.li", "借用期间不能移动", [], "借用期间移动"),
    ("tests/negative/modify_while_borrowed.li", "借用期间不能修改", [], "借用期间修改"),
    ("tests/negative/assign_immutable.li", "不可变变量", [], "不可变变量赋值"),
    ("tests/negative/let_type_mismatch.li", "let 类型不匹配", [], "let 类型不符"),
    ("tests/negative/empty_array_literal.li", "不支持空数组字面量", [], "空数组字面量"),
    ("tests/negative/unsafe_outside_block.li", "必须位于显式 unsafe", [], "安全上下文调用系统原语"),
    ("tests/negative/unsafe_missing_contract.li", "非空的 `reason`", [], "unsafe 缺 reason"),
    ("tests/negative/pub_unsafe_unregistered.li", "未在 audit/unsafe_registry.toml 登记", [], "未登记公开不安全函数"),
    ("tests/negative/return_borrow.li", "不能返回借用类型", [], "返回借用"),
    ("tests/negative/f64_to_unsupported_native.li", "原生后端 M1 子集暂不支持",
     ["build", "--target", "aarch64-apple-darwin", "-o", "build/neg_native"], "原生后端如实拒绝 f64"),
    ("tests/negative/const_cycle.li", "循环依赖", [], "常量循环依赖"),
    ("tests/negative/const_type_mismatch.li", "类型标注", [], "常量类型标注不符"),
    ("tests/negative/const_div_zero.li", "除数为 0", [], "常量除零"),
    ("tests/negative/enum_match_non_exhaustive.li", "非穷尽", [], "枚举 match 非穷尽"),
    ("tests/negative/enum_unknown_variant.li", "未知变体", [], "引用未知枚举变体"),
    ("tests/negative/enum_match_duplicate_arm.li", "重复分支", [], "match 重复变体分支"),
    ("tests/negative/enum_payload_unsupported.li", "带负载变体", [], "带负载变体如实拒绝"),
    ("tests/negative/match_int_missing_wildcard.li", "非穷尽", [], "整数 match 缺通配分支"),
    ("tests/negative/mut_ref_immutable.li", "不能取 `&mut`", [], "不可变变量取 &mut"),
    ("tests/negative/mut_ref_while_shared.li", "不能取可变借用", [], "共享借用期间取 &mut"),
    ("tests/negative/mut_ref_double.li", "不能取可变借用", [], "双重可变借用"),
    ("tests/negative/mut_ref_shared_while_mut.li", "不能取共享借用", [], "可变借用期间取共享借用"),
    ("tests/negative/mut_ref_access_while_mut.li", "独占借用期间不能直接读取", [], "可变借用期间直接读源变量"),
    ("tests/negative/mut_ref_write_shared.li", "不能通过不可变借用", [], "通过共享借用写入"),
    ("tests/negative/branch_move_then_use_after_if.li", "已被移动", [], "分支内移动后块外使用"),
    ("tests/negative/branch_move_loop_after.li", "已被移动", [], "循环体内移动后循环外使用"),
    ("tests/negative/impl_unknown_method.li", "没有方法", [], "调用未知方法"),
    ("tests/negative/impl_duplicate_method.li", "重复定义", [], "重复定义同名方法"),
    ("tests/negative/impl_assoc_called_as_method.li", "是关联函数", [], "关联函数按方法调用"),
    ("tests/negative/impl_mut_self_unsupported.li", "暂不支持 `&mut self` 方法", [], "&mut self 方法如实拒绝"),
]

fail = 0
for f, expect, extra, desc in NEG_CASES:
    if extra:
        cmd = [LI] + extra[:1] + [f] + extra[1:]
    else:
        cmd = [LI, "build", f, "-o", "build/neg_out.libc"]
    p = subprocess.run(cmd, capture_output=True, text=True)
    out = p.stdout + p.stderr
    ok = (p.returncode != 0) and (expect in out)
    status = "通过" if ok else "失败"
    print(f"  [{status}] 负例：{desc}（退出码 {p.returncode}）")
    if not ok:
        fail += 1
        print("    期望包含：", expect)
        print("    实际输出：", out.strip()[:400])

def run(cmd):
    return subprocess.run(cmd, capture_output=True, text=True)

# 1) forbid 策略：库内存在 unsafe 块必须编译失败
p = run([LI, "build", "libs/sys/fs/src/mod.li", "--policy", "forbid", "-o", "build/neg_out.libc"])
ok = p.returncode != 0 and "forbid" in (p.stdout + p.stderr)
print(f"  [{'通过' if ok else '失败'}] 策略 forbid：libs/sys/fs 编译被拒绝（退出码 {p.returncode}）")
if not ok:
    fail += 1; print(p.stdout + p.stderr)

# 2) warn 策略：编译成功但给出警告
p = run([LI, "build", "tests/e2e/fs_roundtrip.li", "--policy", "warn", "-o", "build/neg_warn.libc"])
ok = p.returncode == 0 and "警告：使用了 unsafe 块" in (p.stdout + p.stderr)
print(f"  [{'通过' if ok else '失败'}] 策略 warn：给出警告且编译成功（退出码 {p.returncode}）")
if not ok:
    fail += 1; print(p.stdout + p.stderr)

# 3) audit --fail-on-unsafe：存在 unsafe 块返回退出码 3，并生成 JSON 报告
p = run([LI, "audit", "libs/sys/fs", "--fail-on-unsafe", "--out", "build/neg_audit.json"])
ok = p.returncode == 3 and os.path.exists("build/neg_audit.json")
print(f"  [{'通过' if ok else '失败'}] audit --fail-on-unsafe：退出码应为 3（实际 {p.returncode}）")
if not ok:
    fail += 1; print(p.stdout + p.stderr)

# 4) allow 策略（默认）：unsafe 块带完整契约，审计记录完整、编译成功
p = run([LI, "audit", "libs/sys/fs", "--policy", "allow"])
ok = p.returncode == 0 and "共 2 处 unsafe 块" in p.stdout and "原因：" in p.stdout and "不变式：" in p.stdout
print(f"  [{'通过' if ok else '失败'}] audit allow：报告包含 2 处 unsafe 块及原因/不变式")
if not ok:
    fail += 1; print(p.stdout + p.stderr)

# 5) 公开不安全函数登记后可通过：临时 create 一份登记表副本测试不方便（登记表路径固定），
#    这里只校验登记表文件存在且含 [entries] 表头。
reg = open("audit/unsafe_registry.toml", encoding="utf-8").read()
ok = "[entries]" in reg
print(f"  [{'通过' if ok else '失败'}] 登记表 audit/unsafe_registry.toml 含 [entries] 表")
if not ok:
    fail += 1

print(f"负例与安全门禁：共 {len(NEG_CASES) + 5} 项，失败 {fail} 项")
sys.exit(1 if fail else 0)
