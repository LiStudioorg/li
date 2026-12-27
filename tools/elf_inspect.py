#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""li 自研 ELF64 检查器：独立于 Rust 实现地解析并校验 ELF64 可执行文件（ET_EXEC）与可重定位对象（ET_REL）。

用法：
  python3 tools/elf_inspect.py <file> [--json]
退出码：0 结构合法；1 结构非法或不可读。
校验项（可执行文件）：
  - ELF64 小端、ET_EXEC、EM_X86_64、ELF 头大小 64、程序头表项 56；
  - 每个 PT_LOAD：filesz <= memsz、文件范围不越界、对齐为 2 的幂、vaddr 与 offset 页同余；
  - 入口地址必须落在带 PF_X 的 PT_LOAD 段内；
  - 必须存在 PT_GNU_STACK 且不可执行（NX）。
校验项（可重定位对象）：
  - ET_REL、EM_X86_64；存在 .text/.rodata/.symtab/.strtab/.shstrtab；
  - 符号表首项为空符号；局部符号位于全局符号之前；重定位节表项 24 字节且符号索引不越界。
"""
import json
import struct
import sys

ET_REL = 1
ET_EXEC = 2
EM_X86_64 = 62
PT_LOAD = 1
PT_GNU_STACK = 0x6474E551
SHT_SYMTAB = 2
SHT_STRTAB = 3
SHT_RELA = 4


def cstr(b, base, size, off):
    if off >= size or base + off >= len(b):
        return ""
    end = b.find(b"\0", base + off, base + size)
    if end < 0:
        end = base + size
    return b[base + off:end].decode("utf-8", "replace")


def check_exec(b):
    if len(b) < 64:
        raise ValueError("文件过短，缺少 ELF 头")
    if b[:4] != b"\x7fELF":
        raise ValueError("魔数错误（不是 ELF）")
    if b[4] != 2:
        raise ValueError(f"不是 ELF64（EI_CLASS={b[4]}）")
    if b[5] != 1:
        raise ValueError(f"不是小端（EI_DATA={b[5]}）")
    (e_type, e_machine, e_version, e_entry, e_phoff, e_shoff, e_flags, e_ehsize,
     e_phentsize, e_phnum, e_shentsize, e_shnum, e_shstrndx) = struct.unpack_from("<HHIQQQIHHHHHH", b, 16)
    if e_type != ET_EXEC:
        raise ValueError(f"e_type={e_type}，不是 ET_EXEC 可执行文件")
    if e_machine != EM_X86_64:
        raise ValueError(f"e_machine={e_machine}，不是 x86-64")
    if e_ehsize != 64:
        raise ValueError(f"e_ehsize={e_ehsize}，应为 64")
    if e_phentsize != 56 or not (1 <= e_phnum <= 32):
        raise ValueError(f"程序头表元数据非法（entsize={e_phentsize}, num={e_phnum}）")
    if e_phoff + e_phnum * 56 > len(b):
        raise ValueError("程序头表越界")
    info = {
        "kind": "executable",
        "machine": "x86-64",
        "entry": e_entry,
        "loads": [],
        "gnu_stack": None,
        "has_nonexec_stack": False,
    }
    entry_ok = False
    for i in range(e_phnum):
        p_type, p_flags, p_offset, p_vaddr, p_paddr, p_filesz, p_memsz, p_align = struct.unpack_from(
            "<IIQQQQQQ", b, e_phoff + i * 56)
        if p_type == PT_LOAD:
            if p_filesz > p_memsz:
                raise ValueError(f"段 {i}：filesz(0x{p_filesz:X}) > memsz(0x{p_memsz:X})")
            if p_offset + p_filesz > len(b):
                raise ValueError(f"段 {i}：超出文件范围")
            if p_align == 0 or (p_align & (p_align - 1)) != 0:
                raise ValueError(f"段 {i}：对齐值 0x{p_align:X} 不是 2 的幂")
            if p_vaddr % p_align != p_offset % p_align:
                raise ValueError(f"段 {i}：vaddr(0x{p_vaddr:X}) 与 offset(0x{p_offset:X}) 未按 0x{p_align:X} 同余")
            if p_filesz == 0:
                raise ValueError(f"段 {i}：PT_LOAD 空段")
            flags = "".join(c for c, bit in (("R", 4), ("W", 2), ("X", 1)) if p_flags & bit)
            info["loads"].append({
                "offset": p_offset, "vaddr": p_vaddr, "filesz": p_filesz,
                "memsz": p_memsz, "flags": flags,
            })
            if (p_flags & 1) and p_vaddr <= e_entry < p_vaddr + p_filesz:
                entry_ok = True
        elif p_type == PT_GNU_STACK:
            info["gnu_stack"] = "RW" if p_flags == 6 else f"flags={p_flags}"
            if p_flags & 1:
                raise ValueError("PT_GNU_STACK 被标记为可执行（违反 NX 约束）")
            info["has_nonexec_stack"] = True
    if not info["loads"]:
        raise ValueError("没有任何 PT_LOAD 段")
    if not entry_ok:
        raise ValueError(f"入口 0x{e_entry:X} 未落在可执行 PT_LOAD 段内")
    if not info["has_nonexec_stack"]:
        raise ValueError("缺少 PT_GNU_STACK（不可执行栈标记）")
    return info


def check_object(b):
    if len(b) < 64 or b[:4] != b"\x7fELF":
        raise ValueError("文件过短或缺少 ELF 魔数")
    if b[4] != 2 or b[5] != 1:
        raise ValueError("不是 ELF64 小端对象")
    (e_type, e_machine, _ver, _entry, _phoff, e_shoff, _flags, e_ehsize,
     _phentsize, _phnum, e_shentsize, e_shnum, e_shstrndx) = struct.unpack_from("<HHIQQQIHHHHHH", b, 16)
    if e_type != ET_REL:
        raise ValueError(f"e_type={e_type}，不是 ET_REL 可重定位对象")
    if e_machine != EM_X86_64:
        raise ValueError(f"e_machine={e_machine}，不是 x86-64")
    if e_shentsize != 64 or e_shnum == 0 or e_shstrndx >= e_shnum:
        raise ValueError("节头表元数据非法")
    if e_shoff + e_shnum * 64 > len(b):
        raise ValueError("节头表越界")
    raw = []
    for i in range(e_shnum):
        raw.append(struct.unpack_from("<IIQQQQIIQQ", b, e_shoff + i * 64))
    shstr = raw[e_shstrndx]
    sections = []
    for (sh_name, sh_type, sh_flags, sh_addr, sh_offset, sh_size, sh_link, sh_info, sh_align, sh_entsize) in raw:
        name = cstr(b, shstr[4], shstr[5], sh_name)
        if sh_type not in (0, 8) and sh_offset + sh_size > len(b):
            raise ValueError(f"节 `{name}` 数据越界")
        sections.append({
            "name": name, "type": sh_type, "offset": sh_offset, "size": sh_size,
            "link": sh_link, "info": sh_info, "entsize": sh_entsize,
        })
    by_name = {s["name"]: s for s in sections}
    for need in (".text", ".rodata", ".symtab", ".strtab", ".shstrtab"):
        if need not in by_name:
            raise ValueError(f"缺少必需的节 {need}")
    symtab = by_name[".symtab"]
    strtab = by_name[".strtab"]
    if symtab["entsize"] != 24 or symtab["size"] % 24 != 0:
        raise ValueError(".symtab 表项大小非法")
    if symtab["link"] != sections.index(strtab):
        raise ValueError(".symtab 的 sh_link 未指向 .strtab")
    nsyms = symtab["size"] // 24
    syms = []
    seen_global = False
    for i in range(nsyms):
        off = symtab["offset"] + i * 24
        st_name, st_info, st_other, st_shndx, st_value, st_size = struct.unpack_from("<IBBHQQ", b, off)
        bind = st_info >> 4
        sname = cstr(b, strtab["offset"], strtab["size"], st_name)
        if i == 0:
            if st_name != 0 or st_info != 0 or st_shndx != 0:
                raise ValueError("符号表第 0 项必须全零")
        if bind == 0:
            if seen_global and sname:
                raise ValueError(f"局部符号 `{sname}` 出现在全局符号之后（违反 ELF 规范）")
        else:
            seen_global = True
        syms.append({"name": sname, "bind": bind, "type": st_info & 0xF, "shndx": st_shndx,
                     "value": st_value, "size": st_size})
    first_global = next((i for i, s in enumerate(syms) if i > 0 and s["bind"] != 0), nsyms)
    if symtab["info"] != first_global:
        raise ValueError(f".symtab 的 sh_info={symtab['info']}，应为首个全局符号索引 {first_global}")
    relas = []
    for s in sections:
        if s["type"] != SHT_RELA:
            continue
        if s["entsize"] != 24 or s["size"] % 24 != 0:
            raise ValueError(f"重定位节 `{s['name']}` 表项大小非法")
        if s["link"] != sections.index(symtab):
            raise ValueError(f"重定位节 `{s['name']}` 的 sh_link 未指向 .symtab")
        count = s["size"] // 24
        types = []
        for i in range(count):
            r_offset, r_info, r_addend = struct.unpack_from("<QQq", b, s["offset"] + i * 24)
            sym = r_info >> 32
            rtype = r_info & 0xFFFFFFFF
            if sym >= nsyms:
                raise ValueError(f"重定位节 `{s['name']}` 引用了越界符号索引 {sym}")
            if rtype not in (1, 2, 4, 10, 11):
                raise ValueError(f"重定位节 `{s['name']}` 含不支持的重定位类型 {rtype}")
            if r_offset + (8 if rtype == 1 else 4) > sections[s["info"]]["size"]:
                raise ValueError(f"重定位节 `{s['name']}` 的偏移 0x{r_offset:X} 越界")
            types.append(rtype)
        relas.append({"section": s["name"], "target": sections[s["info"]]["name"],
                      "count": count, "types": types})
    return {
        "kind": "object",
        "machine": "x86-64",
        "sections": [s["name"] for s in sections if s["name"]],
        "text_size": by_name[".text"]["size"],
        "rodata_size": by_name[".rodata"]["size"],
        "symbols": [s for s in syms if s["name"]],
        "relocations": relas,
    }


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    as_json = "--json" in sys.argv[1:]
    force_obj = "--object" in sys.argv[1:]
    if len(args) != 1:
        print("用法：python3 tools/elf_inspect.py <file> [--object] [--json]", file=sys.stderr)
        return 2
    try:
        with open(args[0], "rb") as f:
            b = f.read()
        e_type = struct.unpack_from("<H", b, 16)[0] if len(b) >= 18 else 0
        if force_obj or e_type == ET_REL:
            info = check_object(b)
        else:
            info = check_exec(b)
    except Exception as e:  # noqa: BLE001
        print(f"ELF 检查失败：{e}", file=sys.stderr)
        return 1
    if as_json:
        print(json.dumps(info, ensure_ascii=False, indent=2))
        return 0
    if info["kind"] == "executable":
        print(f"ELF64 可执行文件（x86-64）：入口 0x{info['entry']:X}，文件 {len(b)} 字节")
        for i, l in enumerate(info["loads"]):
            print(f"  PT_LOAD[{i}]: offset=0x{l['offset']:X} vaddr=0x{l['vaddr']:X} filesz=0x{l['filesz']:X} memsz=0x{l['memsz']:X} flags={l['flags']}")
        print(f"  PT_GNU_STACK: {info['gnu_stack']}（不可执行栈）")
        print("结构校验通过")
    else:
        print(f"ELF64 可重定位对象（x86-64）：.text={info['text_size']} 字节，.rodata={info['rodata_size']} 字节，符号 {len(info['symbols'])} 个")
        for r in info["relocations"]:
            print(f"  {r['section']} → {r['target']}：{r['count']} 条（类型 {r['types']}）")
        print("结构校验通过")
    return 0


if __name__ == "__main__":
    sys.exit(main())
