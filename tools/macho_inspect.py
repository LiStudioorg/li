#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""li 自研 Mach-O 检查器：独立于 Rust 实现地解析并校验 MH_OBJECT / MH_EXECUTE。

用法：
  python3 tools/macho_inspect.py <file> [--json]
退出码：0 结构合法；1 结构非法或不可读。
"""
import json
import struct
import sys

MH_MAGIC_64 = 0xFEEDFACF
CPU_TYPE_ARM64 = 0x0100000C
MH_OBJECT = 1
MH_EXECUTE = 2
LC_SEGMENT_64 = 0x19
LC_SYMTAB = 0x2
LC_UNIXTHREAD = 0x5
LC_BUILD_VERSION = 0x32
LC_DYSYMTAB = 0xB


def cstr16(b, p):
    raw = b[p:p + 16]
    return raw.split(b"\0", 1)[0].decode("utf-8", "replace")


def inspect(b):
    if len(b) < 32:
        raise ValueError("文件过短，缺少 mach_header_64")
    magic, cputype, cpusub, filetype, ncmds, sizeofcmds, flags, _res = struct.unpack_from("<IIIIIIII", b, 0)
    if magic != MH_MAGIC_64:
        raise ValueError(f"魔数错误：0x{magic:08X}")
    if cputype != CPU_TYPE_ARM64:
        raise ValueError(f"CPU 类型错误：0x{cputype:08X}")
    if filetype not in (MH_OBJECT, MH_EXECUTE):
        raise ValueError(f"文件类型不受支持：{filetype}")
    info = {
        "magic": "MH_MAGIC_64",
        "cpu": "arm64",
        "filetype": "MH_OBJECT" if filetype == MH_OBJECT else "MH_EXECUTE",
        "ncmds": ncmds,
        "sizeofcmds": sizeofcmds,
        "flags": flags,
        "segments": [],
        "symbols": [],
        "entry_pc": None,
        "build_version": None,
    }
    if 32 + sizeofcmds > len(b):
        raise ValueError("load commands 超出文件大小")
    p = 32
    for _ in range(ncmds):
        if p + 8 > len(b):
            raise ValueError("load command 截断")
        cmd, cmdsize = struct.unpack_from("<II", b, p)
        if cmdsize < 8 or p + cmdsize > len(b):
            raise ValueError("load command 大小非法")
        if cmd == LC_SEGMENT_64:
            segname = cstr16(b, p + 8)
            vmaddr, vmsize, fileoff, filesize = struct.unpack_from("<QQQQ", b, p + 24)
            maxprot, initprot, nsects, sflags = struct.unpack_from("<IIII", b, p + 56)
            seg = {
                "name": segname, "vmaddr": vmaddr, "vmsize": vmsize,
                "fileoff": fileoff, "filesize": filesize,
                "maxprot": maxprot, "initprot": initprot, "sections": [],
            }
            if filesize > len(b) or fileoff + filesize > len(b):
                raise ValueError(f"段 {segname} 文件范围越界")
            if vmsize < filesize:
                raise ValueError(f"段 {segname} vmsize < filesize")
            sp = p + 72
            for _s in range(nsects):
                if sp + 80 > p + cmdsize:
                    raise ValueError("section 头越界")
                sectname = cstr16(b, sp)
                segname2 = cstr16(b, sp + 16)
                addr, size = struct.unpack_from("<QQ", b, sp + 32)
                offset, align, reloff, nreloc, secflags = struct.unpack_from("<IIIII", b, sp + 48)
                if offset + size > len(b):
                    raise ValueError(f"段 {sectname} 数据越界")
                if sectname == "__text" and size % 4 != 0:
                    raise ValueError("__text 大小不是 4 的倍数")
                seg["sections"].append({
                    "name": sectname, "seg": segname2, "addr": hex(addr), "size": size,
                    "offset": offset, "align": align, "flags": hex(secflags),
                    "relocs": nreloc,
                })
                sp += 80
            info["segments"].append(seg)
        elif cmd == LC_SYMTAB:
            symoff, nsyms, stroff, strsize = struct.unpack_from("<IIII", b, p + 8)
            if symoff + nsyms * 16 > len(b) or stroff + strsize > len(b):
                raise ValueError("符号表越界")
            for i in range(nsyms):
                e = symoff + i * 16
                strx, n_type, n_sect, n_desc, n_value = struct.unpack_from("<IBBHQ", b, e)
                name = ""
                if stroff + strx < len(b):
                    q = stroff + strx
                    end = b.find(b"\0", q)
                    name = b[q:end if end >= 0 else len(b)].decode("utf-8", "replace")
                info["symbols"].append({
                    "name": name, "type": hex(n_type), "sect": n_sect, "value": hex(n_value),
                })
        elif cmd == LC_UNIXTHREAD:
            flavor, count = struct.unpack_from("<II", b, p + 8)
            if flavor != 6 or count != 68:
                raise ValueError("LC_UNIXTHREAD 不是 ARM_THREAD_STATE64")
            words = struct.unpack_from("<68I", b, p + 16)
            pc = words[64] | (words[65] << 32)
            sp = words[62] | (words[63] << 32)
            info["entry_pc"] = hex(pc)
            info["entry_sp"] = hex(sp)
        elif cmd == LC_DYSYMTAB:
            # 动态符号表命令：li 对象文件仅携带固定全零字段以满足标准布局，此处只做记录
            if cmdsize < 80:
                raise ValueError("LC_DYSYMTAB 大小非法")
            info["has_dysymtab"] = True
        elif cmd == LC_BUILD_VERSION:
            platform, minos, sdk, ntools = struct.unpack_from("<IIII", b, p + 8)
            info["build_version"] = {"platform": platform, "minos": hex(minos), "sdk": hex(sdk), "ntools": ntools}
        else:
            raise ValueError(f"意外的 load command 0x{cmd:X}")
        p += cmdsize
    # 可执行文件附加校验
    if filetype == MH_EXECUTE:
        text = None
        for seg in info["segments"]:
            for sec in seg["sections"]:
                if sec["name"] == "__text":
                    text = sec
        if text is None:
            raise ValueError("缺少 __text 段")
        if info["entry_pc"] is None:
            raise ValueError("缺少 LC_UNIXTHREAD 入口")
        pc = int(info["entry_pc"], 16)
        addr = int(text["addr"], 16)
        if not (addr <= pc < addr + text["size"]):
            raise ValueError("入口 PC 不在 __text 范围内")
        if (pc - addr) % 4 != 0:
            raise ValueError("入口 PC 未按 4 字节对齐")
        if info["build_version"] is None:
            raise ValueError("缺少 LC_BUILD_VERSION")
    return info


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    as_json = "--json" in sys.argv
    if not args:
        print(__doc__)
        return 1
    try:
        with open(args[0], "rb") as f:
            info = inspect(f.read())
    except Exception as e:  # noqa: BLE001
        print(f"[macho_inspect] 校验失败：{e}", file=sys.stderr)
        return 1
    if as_json:
        print(json.dumps(info, ensure_ascii=False, indent=2))
    else:
        print(f"[macho_inspect] 校验通过：{info['filetype']} / {info['cpu']} / ncmds={info['ncmds']}")
        for seg in info["segments"]:
            print(f"  段 {seg['name']} vmaddr={hex(seg['vmaddr'])} vmsize={hex(seg['vmsize'])} "
                  f"fileoff={seg['fileoff']} filesize={seg['filesize']} prot={seg['initprot']}")
            for sec in seg["sections"]:
                print(f"    节 {sec['name']} addr={sec['addr']} size={sec['size']} "
                      f"offset={sec['offset']} flags={sec['flags']} relocs={sec['relocs']}")
        if info["symbols"]:
            print(f"  符号 {len(info['symbols'])} 个：")
            for s in info["symbols"][:40]:
                print(f"    {s['name']} type={s['type']} sect={s['sect']} value={s['value']}")
        if info["entry_pc"]:
            print(f"  入口 PC={info['entry_pc']} SP={info.get('entry_sp')} build={info['build_version']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
