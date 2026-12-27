#!/usr/bin/env python3
"""官方库元数据自动校验（M2 库与安全收尾）：
1. 每个库的 audit/unsafe.toml 与源码真实 unsafe 块计数、pub unsafe fn 数量、策略一致性比对；
2. audit/unsafe_registry.toml 与全部官方库中 `pub unsafe fn` 的登记表自动比对（双向一致）；
3. 每个库的 targets.toml 裁剪配置结构校验（profile/keep/prune 规则字段齐全、drop_on 合法、keep 函数在源码中存在）。
仅使用 Python 标准库。
"""
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LIBS = os.path.join(ROOT, "libs")
REGISTRY = os.path.join(ROOT, "audit", "unsafe_registry.toml")

VALID_POLICIES = {"forbid", "warn", "allow"}


def parse_simple_toml(path):
    """极简 TOML 读取（仅用于本脚本所需的键值与表）。"""
    data = {}
    sections = {}
    cur = data
    with open(path, encoding="utf-8") as f:
        for raw in f:
            line = raw.strip()
            if not line or line.startswith("#"):
                continue
            m = re.match(r"^\[([A-Za-z0-9_.-]+)\]$", line)
            if m:
                cur = sections.setdefault(m.group(1), {})
                data.setdefault("__sections__", sections)
                continue
            if "=" in line:
                k, v = line.split("=", 1)
                k = k.strip()
                v = v.strip()
                if v.startswith("[") and v.endswith("]"):
                    inner = v[1:-1].strip()
                    items = []
                    if inner:
                        for p in inner.split(","):
                            p = p.strip().strip('"')
                            if p:
                                items.append(p)
                    val = items
                elif v.startswith('"') and v.endswith('"'):
                    val = v[1:-1]
                elif v in ("true", "false"):
                    val = v == "true"
                else:
                    try:
                        val = int(v)
                    except ValueError:
                        val = v
                cur[k] = val
    return data


def lib_dirs():
    out = []
    for cat in sorted(os.listdir(LIBS)):
        cdir = os.path.join(LIBS, cat)
        if not os.path.isdir(cdir):
            continue
        for name in sorted(os.listdir(cdir)):
            d = os.path.join(cdir, name)
            if os.path.isfile(os.path.join(d, "li.toml")):
                out.append((f"{cat}/{name}", d))
    return out


def strip_comments(text):
    return "\n".join(re.sub(r"//.*$", "", ln) for ln in text.splitlines())


def lib_sources(d):
    src = os.path.join(d, "src")
    files = []
    for base, _, names in os.walk(src):
        for n in sorted(names):
            if n.endswith(".li"):
                files.append(os.path.join(base, n))
    return files


def main():
    errors = []
    libs = lib_dirs()
    if len(libs) != 14:
        errors.append(f"官方库数量应为 14，实际 {len(libs)}")
    declared_pub_unsafe = set()
    total_blocks = 0
    for lid, d in libs:
        audit_path = os.path.join(d, "audit", "unsafe.toml")
        if not os.path.isfile(audit_path):
            errors.append(f"{lid}: 缺少 audit/unsafe.toml")
            continue
        a = parse_simple_toml(audit_path).get("__sections__", {}).get("audit", {})
        policy = a.get("policy")
        if policy not in VALID_POLICIES:
            errors.append(f"{lid}: audit policy 非法：{policy!r}")
        if a.get("package") != lid:
            errors.append(f"{lid}: audit package={a.get('package')!r} 与库 id 不一致")
        real_blocks = 0
        real_pub_unsafe = set()
        for f in lib_sources(d):
            text = strip_comments(open(f, encoding="utf-8").read())
            real_blocks += len(re.findall(r"\bunsafe\s*\(", text))
            for m in re.finditer(r"\bpub\s+unsafe\s+fn\s+([A-Za-z_][A-Za-z0-9_]*)", text):
                real_pub_unsafe.add(f"{lid.replace('/', '::')}::{m.group(1)}")
        declared = a.get("unsafe_blocks", -1)
        if declared != real_blocks:
            errors.append(f"{lid}: audit.unsafe_blocks={declared} 与源码实际 unsafe 块数 {real_blocks} 不一致")
        # public_unsafe_fns 为可选键：未声明时按 0 处理
        declared_pub = a.get("public_unsafe_fns", 0)
        if declared_pub != len(real_pub_unsafe):
            errors.append(f"{lid}: audit.public_unsafe_fns={declared_pub} 与源码实际 pub unsafe fn 数 {len(real_pub_unsafe)} 不一致")
        if policy == "forbid" and real_blocks != 0:
            errors.append(f"{lid}: policy=forbid 但源码包含 {real_blocks} 个 unsafe 块")
        blocks_sec = parse_simple_toml(audit_path).get("__sections__", {}).get("blocks", {})
        if len(blocks_sec) != real_blocks:
            errors.append(f"{lid}: audit[blocks] 条目数 {len(blocks_sec)} 与源码 unsafe 块数 {real_blocks} 不一致")
        declared_pub_unsafe.update(real_pub_unsafe)
        total_blocks += real_blocks
        # ---- targets.toml 裁剪配置结构校验 ----
        tp = os.path.join(d, "targets.toml")
        if not os.path.isfile(tp):
            errors.append(f"{lid}: 缺少 targets.toml")
            continue
        pr = parse_simple_toml(tp).get("__sections__", {}).get("prune", {})
        if not isinstance(pr.get("profile"), str) or not pr.get("profile"):
            errors.append(f"{lid}: targets.toml prune.profile 缺失或非字符串：{pr.get('profile')!r}")
        if "keep_all" not in pr or not isinstance(pr.get("keep_all"), bool):
            errors.append(f"{lid}: targets.toml prune.keep_all 缺失或非布尔")
        for tpl in pr.get("drop_on", []):
            if not isinstance(tpl, str) or not re.match(r"^[a-z0-9][a-z0-9_-]*$", tpl):
                errors.append(f"{lid}: targets.toml drop_on 含非法目标类别 {tpl!r}")
        un = pr.get("unsupported", [])
        if not isinstance(un, list):
            errors.append(f"{lid}: targets.toml prune.unsupported 应为列表")
        keep = pr.get("keep", [])
        if not pr.get("keep_all") and not keep and not pr.get("drop_on"):
            errors.append(f"{lid}: targets.toml keep_all=false 但 keep/drop_on 均未声明裁剪规则")
        all_src = "\n".join(open(f, encoding="utf-8").read() for f in lib_sources(d))
        for fn in keep:
            if not re.search(r"\bfn\s+" + re.escape(fn) + r"\s*\(", all_src):
                errors.append(f"{lid}: targets.toml keep 函数 `{fn}` 在源码中不存在")
    # ---- 登记表双向比对 ----
    reg = parse_simple_toml(REGISTRY).get("__sections__", {}).get("entries", {})
    approved = {k for k, v in reg.items() if v == "approved"}
    unregistered = declared_pub_unsafe - set(reg.keys())
    stale = set(reg.keys()) - declared_pub_unsafe
    not_approved = declared_pub_unsafe & (set(reg.keys()) - approved)
    for s in sorted(unregistered):
        errors.append(f"登记表缺失：源码存在 pub unsafe fn `{s}` 但未在 audit/unsafe_registry.toml 登记")
    for s in sorted(stale):
        errors.append(f"登记表过期：`{s}` 在登记表中但官方库已无对应 pub unsafe fn")
    for s in sorted(not_approved):
        errors.append(f"登记表状态非 approved：`{s}`")
    if errors:
        print("官方库元数据校验失败：")
        for e in errors:
            print("  - " + e)
        return 1
    print(f"官方库元数据校验通过：{len(libs)} 个库；unsafe 块总数 {total_blocks}；登记表 {len(reg)} 项（approved {len(approved)}）；audit/targets.toml 结构全部一致")
    return 0


if __name__ == "__main__":
    sys.exit(main())
