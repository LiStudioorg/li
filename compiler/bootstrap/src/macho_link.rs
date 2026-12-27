//! 自研 Mach-O 链接器（ARM64）：解析 MH_OBJECT、符号解析、重定位、 | EN: In-house Mach-O linker (ARM64): parse MH_OBJECT, resolve symbols, apply relocations,
//! 合并段并输出静态 MH_EXECUTE（LC_UNIXTHREAD 入口），附带结构校验。 | EN: Merge segments and emit static MH_EXECUTE (LC_UNIXTHREAD entry) with structural validation.

use std::collections::HashMap;

pub const MACHO_IMAGE_BASE: u64 = 0x1_0000_0000;
const PAGE: u64 = 0x4000;

#[allow(dead_code)] // 对象模型字段完整保留用于结构校验 | EN: Object model fields retained for structural validation
#[derive(Clone, Debug)]
struct ObjSection {
    segname: String,
    sectname: String,
    addr: u64,
    size: u64,
    offset: u32,
    align: u32,
    reloff: u32,
    nreloc: u32,
    flags: u32,
}

#[allow(dead_code)] // 对象模型字段完整保留用于结构校验 | EN: Object model fields retained for structural validation
#[derive(Clone, Debug)]
struct ObjSym {
    name: String,
    n_type: u8,
    n_sect: u8,
    n_desc: u16,
    n_value: u64,
}

#[allow(dead_code)] // 对象模型字段完整保留用于结构校验 | EN: Object model fields retained for structural validation
#[derive(Clone, Debug)]
struct ObjReloc {
    offset: u32,
    symbol_idx: usize,
    pcrel: bool,
    length: u8,
    extern_: bool,
    r_type: u8,
}

struct ObjectFile {
    sections: Vec<ObjSection>,
    symbols: Vec<ObjSym>,
    text: Vec<u8>,
    const_data: Vec<u8>,
    text_relocs: Vec<ObjReloc>,
    const_relocs: Vec<ObjReloc>,
    text_index: usize,
    const_index: usize,
}

fn rd_u32(b: &[u8], p: usize) -> Result<u32, String> {
    if p + 4 > b.len() {
        return Err("Mach-O 解析越界（u32）".into());
    }
    Ok(u32::from_le_bytes([b[p], b[p + 1], b[p + 2], b[p + 3]]))
}
fn rd_u64(b: &[u8], p: usize) -> Result<u64, String> {
    if p + 8 > b.len() {
        return Err("Mach-O 解析越界（u64）".into());
    }
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[p..p + 8]);
    Ok(u64::from_le_bytes(a))
}
fn rd_u16(b: &[u8], p: usize) -> Result<u16, String> {
    if p + 2 > b.len() {
        return Err("Mach-O 解析越界（u16）".into());
    }
    Ok(u16::from_le_bytes([b[p], b[p + 1]]))
}
fn cstr16(b: &[u8], p: usize) -> String {
    let slice = &b[p..p + 16];
    let end = slice.iter().position(|&c| c == 0).unwrap_or(16);
    String::from_utf8_lossy(&slice[..end]).to_string()
}

/// 解析 MH_OBJECT 对象文件 | EN: Parse an MH_OBJECT object file
fn parse_object(bytes: &[u8]) -> Result<ObjectFile, String> {
    if bytes.len() < 32 {
        return Err("对象文件过短".into());
    }
    let magic = rd_u32(bytes, 0)?;
    if magic != 0xFEED_FACF {
        return Err(format!("对象文件魔数错误：0x{:08X}（期望 MH_MAGIC_64）", magic));
    }
    let cputype = rd_u32(bytes, 4)?;
    if cputype != 0x0100_000C {
        return Err(format!("对象文件 CPU 类型错误：0x{:08X}（期望 ARM64）", cputype));
    }
    let filetype = rd_u32(bytes, 12)?;
    if filetype != 1 {
        return Err(format!("对象文件类型错误：{}（期望 MH_OBJECT=1）", filetype));
    }
    let ncmds = rd_u32(bytes, 16)? as usize;
    let sizeofcmds = rd_u32(bytes, 20)? as usize;
    if 32 + sizeofcmds > bytes.len() {
        return Err("load commands 超出文件范围".into());
    }
    let mut p = 32usize;
    let mut sections: Vec<ObjSection> = Vec::new();
    let mut symbols: Vec<ObjSym> = Vec::new();
    let mut ran = 0usize;
    while ran < ncmds {
        if p + 8 > bytes.len() {
            return Err("load command 截断".into());
        }
        let cmd = rd_u32(bytes, p)?;
        let cmdsize = rd_u32(bytes, p + 4)? as usize;
        if cmdsize < 8 || p + cmdsize > bytes.len() {
            return Err("load command 大小非法".into());
        }
        match cmd {
            0x19 => {
                // LC_SEGMENT_64
                let nsects = rd_u32(bytes, p + 64)? as usize;
                let mut sp = p + 72;
                for _ in 0..nsects {
                    if sp + 80 > p + cmdsize {
                        return Err("section 头越界".into());
                    }
                    sections.push(ObjSection {
                        sectname: cstr16(bytes, sp),
                        segname: cstr16(bytes, sp + 16),
                        addr: rd_u64(bytes, sp + 32)?,
                        size: rd_u64(bytes, sp + 40)?,
                        offset: rd_u32(bytes, sp + 48)?,
                        align: rd_u32(bytes, sp + 52)?,
                        reloff: rd_u32(bytes, sp + 56)?,
                        nreloc: rd_u32(bytes, sp + 60)?,
                        flags: rd_u32(bytes, sp + 64)?,
                    });
                    sp += 80;
                }
            }
            0x2 => {
                // LC_SYMTAB
                let symoff = rd_u32(bytes, p + 8)? as usize;
                let nsyms = rd_u32(bytes, p + 12)? as usize;
                let stroff = rd_u32(bytes, p + 16)? as usize;
                let strsize = rd_u32(bytes, p + 20)? as usize;
                if stroff + strsize > bytes.len() || symoff + nsyms * 16 > bytes.len() {
                    return Err("符号表越界".into());
                }
                for i in 0..nsyms {
                    let e = symoff + i * 16;
                    let strx = rd_u32(bytes, e)? as usize;
                    let n_type = bytes[e + 4];
                    let n_sect = bytes[e + 5];
                    let n_desc = rd_u16(bytes, e + 6)?;
                    let n_value = rd_u64(bytes, e + 8)?;
                    let mut name = String::new();
                    if stroff + strx < bytes.len() {
                        let mut q = stroff + strx;
                        while q < bytes.len() && bytes[q] != 0 {
                            name.push(bytes[q] as char);
                            q += 1;
                        }
                    }
                    symbols.push(ObjSym { name, n_type, n_sect, n_desc, n_value });
                }
            }
            _ => {}
        }
        p += cmdsize;
        ran += 1;
    }
    let text_index = sections
        .iter()
        .position(|s| s.sectname == "__text")
        .ok_or("对象文件缺少 __text 段")?;
    let const_index = sections
        .iter()
        .position(|s| s.sectname == "__const")
        .ok_or("对象文件缺少 __const 段")?;
    let ts = &sections[text_index];
    if ts.offset as usize + ts.size as usize > bytes.len() {
        return Err("__text 数据越界".into());
    }
    let text = bytes[ts.offset as usize..ts.offset as usize + ts.size as usize].to_vec();
    let cs = &sections[const_index];
    let const_data = if cs.size > 0 {
        if cs.offset as usize + cs.size as usize > bytes.len() {
            return Err("__const 数据越界".into());
        }
        bytes[cs.offset as usize..cs.offset as usize + cs.size as usize].to_vec()
    } else {
        Vec::new()
    };

    let parse_relocs = |sec: &ObjSection| -> Result<Vec<ObjReloc>, String> {
        let mut out = Vec::new();
        for i in 0..sec.nreloc as usize {
            let e = sec.reloff as usize + i * 8;
            if e + 8 > bytes.len() {
                return Err("重定位表越界".into());
            }
            let offset = rd_u32(bytes, e)?;
            let info = rd_u32(bytes, e + 4)?;
            let symbol_idx = (info & 0x00FF_FFFF) as usize;
            let pcrel = (info >> 24) & 1 != 0;
            let length = ((info >> 25) & 3) as u8;
            let extern_ = (info >> 27) & 1 != 0;
            let r_type = ((info >> 28) & 0xF) as u8;
            out.push(ObjReloc { offset, symbol_idx, pcrel, length, extern_, r_type });
        }
        Ok(out)
    };
    let text_relocs = parse_relocs(&sections[text_index])?;
    let const_relocs = parse_relocs(&sections[const_index])?;
    Ok(ObjectFile {
        sections,
        symbols,
        text,
        const_data,
        text_relocs,
        const_relocs,
        text_index,
        const_index,
    })
}

fn align_up(v: u64, a: u64) -> u64 {
    (v + a - 1) / a * a
}

fn w32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn w64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}
#[allow(dead_code)] // 供后续 16 位字段写出复用 | EN: reused by subsequent 16-bit field emission
fn w16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn wstr16(out: &mut Vec<u8>, s: &str) {
    let mut b = [0u8; 16];
    let sb = s.as_bytes();
    let n = sb.len().min(16);
    b[..n].copy_from_slice(&sb[..n]);
    out.extend_from_slice(&b);
}

/// 链接多个 MH_OBJECT 为静态 MH_EXECUTE，入口为 `entry_sym` 符号地址（LC_UNIXTHREAD.pc） | EN: Link multiple MH_OBJECTs into a static MH_EXECUTE, entry is the address of `entry_sym` (LC_UNIXTHREAD.pc)
pub fn link_executable(objs: &[Vec<u8>], entry_sym: &str) -> Result<Vec<u8>, String> {
    if objs.is_empty() {
        return Err("链接错误：没有输入对象文件".into());
    }
    let mut parsed: Vec<ObjectFile> = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        parsed.push(parse_object(o).map_err(|e| format!("对象 #{} 解析失败：{}", i, e))?);
    }
    // 合并代码与常量 | EN: Merge code and constants
    let mut text_all: Vec<u8> = Vec::new();
    let mut const_all: Vec<u8> = Vec::new();
    let mut text_base: Vec<u32> = Vec::new();
    let mut const_base: Vec<u32> = Vec::new();
    for o in &parsed {
        while text_all.len() % 8 != 0 {
            text_all.push(0);
        }
        text_base.push(text_all.len() as u32);
        text_all.extend_from_slice(&o.text);
        while const_all.len() % 8 != 0 {
            const_all.push(0);
        }
        const_base.push(const_all.len() as u32);
        const_all.extend_from_slice(&o.const_data);
    }
    let text_size = text_all.len() as u64;
    let const_size = const_all.len() as u64;

    // 可执行文件布局 | EN: Executable layout
    // load commands: LC_SEGMENT_64 (72+2*80=232) + LC_UNIXTHREAD (16+68*4=288) + LC_BUILD_VERSION (24) = 544
    let cmds_size: usize = 232 + 288 + 24;
    let text_off = align_up((32 + cmds_size) as u64, 16);
    let const_off = align_up(text_off + text_size, 8);
    let filesize = align_up(const_off + const_size, 8);
    let vmsize = align_up(filesize, PAGE);

    // 符号解析：名称 → 最终虚拟地址 | EN: Symbol resolution: name -> final virtual address
    let mut global_syms: HashMap<String, u64> = HashMap::new();
    for (oi, o) in parsed.iter().enumerate() {
        for s in &o.symbols {
            let is_sect = (s.n_type & 0x0E) == 0x0E;
            if !is_sect || s.n_sect == 0 {
                continue;
            }
            let sec_idx = (s.n_sect - 1) as usize;
            if sec_idx >= o.sections.len() {
                return Err(format!("符号 `{}` 的 n_sect={} 越界", s.name, s.n_sect));
            }
            let sec = &o.sections[sec_idx];
            let sec_off = s
                .n_value
                .checked_sub(sec.addr)
                .ok_or_else(|| format!("符号 `{}` 的地址小于段基址", s.name))?;
            if sec_off > sec.size {
                return Err(format!("符号 `{}` 偏移越过段大小", s.name));
            }
            let final_addr = if sec_idx == o.text_index {
                MACHO_IMAGE_BASE + text_off + text_base[oi] as u64 + sec_off
            } else if sec_idx == o.const_index {
                MACHO_IMAGE_BASE + const_off + const_base[oi] as u64 + sec_off
            } else {
                return Err(format!("符号 `{}` 位于不支持的段 {}", s.name, sec.sectname));
            };
            if let Some(prev) = global_syms.insert(s.name.clone(), final_addr) {
                if prev != final_addr {
                    return Err(format!("链接错误：符号 `{}` 重复定义", s.name));
                }
            }
        }
    }
    let entry_addr = *global_syms
        .get(entry_sym)
        .ok_or_else(|| format!("链接错误：找不到入口符号 `{}`", entry_sym))?;

    // 构造最终文件骨架 | EN: Build the final file skeleton
    let mut out: Vec<u8> = Vec::with_capacity(filesize as usize);
    // ---- mach_header_64 ----
    w32(&mut out, 0xFEED_FACF);
    w32(&mut out, 0x0100_000C);
    w32(&mut out, 0);
    w32(&mut out, 2); // MH_EXECUTE
    w32(&mut out, 3); // ncmds
    w32(&mut out, cmds_size as u32);
    w32(&mut out, 0); // flags
    w32(&mut out, 0);

    // ---- LC_SEGMENT_64 __TEXT ----
    w32(&mut out, 0x19);
    w32(&mut out, 232);
    wstr16(&mut out, "__TEXT");
    w64(&mut out, MACHO_IMAGE_BASE);
    w64(&mut out, vmsize);
    w64(&mut out, 0);
    w64(&mut out, filesize);
    w32(&mut out, 7); // maxprot rwx
    w32(&mut out, 5); // initprot r-x
    w32(&mut out, 2);
    w32(&mut out, 0);
    // __text
    wstr16(&mut out, "__text");
    wstr16(&mut out, "__TEXT");
    w64(&mut out, MACHO_IMAGE_BASE + text_off);
    w64(&mut out, text_size);
    w32(&mut out, text_off as u32);
    w32(&mut out, 2);
    w32(&mut out, 0);
    w32(&mut out, 0);
    w32(&mut out, 0x8000_0400);
    w32(&mut out, 0);
    w32(&mut out, 0);
    w32(&mut out, 0);
    // __const
    wstr16(&mut out, "__const");
    wstr16(&mut out, "__TEXT");
    w64(&mut out, MACHO_IMAGE_BASE + const_off);
    w64(&mut out, const_size);
    w32(&mut out, const_off as u32);
    w32(&mut out, 3);
    w32(&mut out, 0);
    w32(&mut out, 0);
    w32(&mut out, 0);
    w32(&mut out, 0);
    w32(&mut out, 0);
    w32(&mut out, 0);

    // ---- LC_UNIXTHREAD (ARM_THREAD_STATE64, flavor 6, count 68) ----
    w32(&mut out, 0x5);
    w32(&mut out, 288);
    w32(&mut out, 6); // ARM_THREAD_STATE64
    w32(&mut out, 68);
    // x[0..28] + fp + lr + sp + pc + cpsr + pad = 68 个 u32 | EN: x[0..28] + fp + lr + sp + pc + cpsr + pad = 68 u32 words
    let mut state = [0u32; 68];
    // pc 位于第 64 个字（64 位寄存器索引 32 → 字索引 64） | EN: pc is at word 64 (64-bit register index 32 -> word index 64)
    let pc_lo = (entry_addr & 0xFFFF_FFFF) as u32;
    let pc_hi = (entry_addr >> 32) as u32;
    state[64] = pc_lo;
    state[65] = pc_hi;
    // sp 置 0：由内核在装载静态可执行文件时设置用户栈（按 ARM64 ABI） | EN: sp set to 0: the kernel sets up the user stack when loading a static executable (per ARM64 ABI)
    for w in &state {
        w32(&mut out, *w);
    }

    // ---- LC_BUILD_VERSION ----
    w32(&mut out, 0x32);
    w32(&mut out, 24);
    w32(&mut out, 1);
    w32(&mut out, 0x000B_0000);
    w32(&mut out, 0x000B_0000);
    w32(&mut out, 0);

    while out.len() < text_off as usize {
        out.push(0);
    }
    out.extend_from_slice(&text_all);
    while out.len() < const_off as usize {
        out.push(0);
    }
    out.extend_from_slice(&const_all);

    // 应用重定位（__TEXT fileoff == 0，所以文件偏移 = 虚拟地址 - MACHO_IMAGE_BASE） | EN: Apply relocations (__TEXT fileoff == 0, so file offset = virtual address - MACHO_IMAGE_BASE)
    let mut patch_count = 0usize;
    for (oi, o) in parsed.iter().enumerate() {
        let secs = [(o.text_index, true), (o.const_index, false)];
        for (sec_idx, is_text) in secs {
            let relocs: &Vec<ObjReloc> = if is_text { &o.text_relocs } else { &o.const_relocs };
            let sec = &o.sections[sec_idx];
            let sec_final_addr = if is_text {
                MACHO_IMAGE_BASE + text_off + text_base[oi] as u64
            } else {
                MACHO_IMAGE_BASE + const_off + const_base[oi] as u64
            };
            for r in relocs {
                if r.offset as u64 + 4 > sec.size {
                    return Err(format!("重定位偏移 {} 越过段大小 {}", r.offset, sec.size));
                }
                if (r.offset as u64) % 4 != 0 {
                    return Err(format!("重定位偏移 {} 未按 4 字节对齐", r.offset));
                }
                let target: u64 = if r.extern_ {
                    let sym = o
                        .symbols
                        .get(r.symbol_idx)
                        .ok_or_else(|| format!("重定位符号索引 {} 越界", r.symbol_idx))?;
                    *global_syms
                        .get(&sym.name)
                        .ok_or_else(|| format!("链接错误：未定义符号 `{}`", sym.name))?
                } else {
                    // 段内局部重定位：r_symbolnum 为段序号（1 基） | EN: Local relocation in a segment: r_symbolnum is the 1-based section ordinal
                    let sidx = if r.symbol_idx >= 1 { r.symbol_idx - 1 } else { sec_idx };
                    let _ = sidx;
                    sec_final_addr
                };
                let place_addr = sec_final_addr + r.offset as u64;
                let file_off = (place_addr - MACHO_IMAGE_BASE) as usize;
                if file_off + 8 > out.len() {
                    return Err("重定位写入位置越界".into());
                }
                match r.r_type {
                    2 => {
                        // ARM64_RELOC_BRANCH26
                        let insn = rd_u32(&out, file_off)?;
                        let delta = target as i64 - place_addr as i64;
                        if delta % 4 != 0 {
                            return Err(format!("BRANCH26 目标未对齐：{}", delta));
                        }
                        let imm26 = delta >> 2;
                        if imm26 < -(1 << 25) || imm26 >= (1 << 25) {
                            return Err(format!("BRANCH26 重定位超出 ±128MiB（{} 字节）", delta));
                        }
                        let patched = (insn & 0xFC00_0000) | ((imm26 as u32) & 0x03FF_FFFF);
                        out[file_off..file_off + 4].copy_from_slice(&patched.to_le_bytes());
                    }
                    3 => {
                        // ARM64_RELOC_PAGE21
                        let insn = rd_u32(&out, file_off)?;
                        let pages = ((target & !0xFFF) as i64 - (place_addr & !0xFFF) as i64) >> 12;
                        if pages < -(1 << 20) || pages >= (1 << 20) {
                            return Err("PAGE21 重定位超出 ±4GiB 范围".into());
                        }
                        let p = (pages as u32) & 0x1F_FFFF;
                        let immlo = p & 3;
                        let immhi = (p >> 2) & 0x7FFFF;
                        let patched = (insn & 0x9F00_001F) | (immlo << 29) | (immhi << 5);
                        out[file_off..file_off + 4].copy_from_slice(&patched.to_le_bytes());
                    }
                    4 => {
                        // ARM64_RELOC_PAGEOFF12
                        let insn = rd_u32(&out, file_off)?;
                        let lo12 = (target & 0xFFF) as u32;
                        let patched = if (insn & 0x7F00_0000) == 0x1100_0000 || (insn & 0x7F00_0000) == 0x5100_0000 {
                            // ADD/SUB 立即数：imm12 在 [21:10] | EN: ADD/SUB immediate: imm12 is in [21:10]
                            (insn & !(0xFFF << 10)) | (lo12 << 10)
                        } else if (insn & 0x3B00_0000) == 0x3900_0000 {
                            // LDR/STR 无符号偏移：按访问宽度缩放 | EN: LDR/STR unsigned offset: scaled by access width
                            let size_shift = match (insn >> 30) & 3 {
                                0 => 0,
                                1 => 1,
                                2 => 2,
                                _ => 3,
                            };
                            if lo12 & ((1 << size_shift) - 1) != 0 {
                                return Err(format!("PAGEOFF12 加载/存储偏移 0x{:X} 未按访问宽度对齐", lo12));
                            }
                            let imm12 = lo12 >> size_shift;
                            (insn & !(0xFFF << 10)) | (imm12 << 10)
                        } else {
                            return Err(format!("PAGEOFF12 重定位遇到不支持的指令 0x{:08X}", insn));
                        };
                        out[file_off..file_off + 4].copy_from_slice(&patched.to_le_bytes());
                    }
                    0 => {
                        // ARM64_RELOC_UNSIGNED：绝对 64 位指针，保留既有加数 | EN: ARM64_RELOC_UNSIGNED: absolute 64-bit pointer, preserving the existing addend
                        let addend = rd_u64(&out, file_off)?;
                        let val = target.wrapping_add(addend);
                        out[file_off..file_off + 8].copy_from_slice(&val.to_le_bytes());
                    }
                    other => {
                        return Err(format!("不支持的 ARM64 重定位类型 {}", other));
                    }
                }
                patch_count += 1;
            }
        }
    }
    while out.len() < filesize as usize {
        out.push(0);
    }
    let _ = patch_count;
    Ok(out)
}

// ============================ 可执行文件校验 ============================ | EN: executable validation

#[derive(Clone, Debug)]
pub struct ExeInfo {
    pub entry_pc: u64,
    pub text_addr: u64,
    pub text_size: u64,
    pub text_offset: u64,
    pub const_addr: u64,
    pub const_size: u64,
    pub const_offset: u64,
    pub file_size: u64,
    pub vm_base: u64,
}

/// 解析并校验生成的 MH_EXECUTE；返回入口与段信息（供模拟执行器使用） | EN: Parse and validate generated MH_EXECUTE; return entry and segment info (for the emulator)
pub fn inspect_executable(exe: &[u8]) -> Result<ExeInfo, String> {
    if exe.len() < 32 {
        return Err("可执行文件过短".into());
    }
    if rd_u32(exe, 0)? != 0xFEED_FACF {
        return Err("魔数不是 MH_MAGIC_64".into());
    }
    if rd_u32(exe, 4)? != 0x0100_000C {
        return Err("CPU 类型不是 ARM64".into());
    }
    if rd_u32(exe, 12)? != 2 {
        return Err("文件类型不是 MH_EXECUTE".into());
    }
    let ncmds = rd_u32(exe, 16)? as usize;
    let sizeofcmds = rd_u32(exe, 20)? as usize;
    if 32 + sizeofcmds > exe.len() {
        return Err("load commands 越界".into());
    }
    let mut p = 32usize;
    let mut info = ExeInfo {
        entry_pc: 0,
        text_addr: 0,
        text_size: 0,
        text_offset: 0,
        const_addr: 0,
        const_size: 0,
        const_offset: 0,
        file_size: exe.len() as u64,
        vm_base: 0,
    };
    let mut got_seg = false;
    let mut got_thread = false;
    let mut got_build = false;
    for _ in 0..ncmds {
        let cmd = rd_u32(exe, p)?;
        let cmdsize = rd_u32(exe, p + 4)? as usize;
        if cmdsize < 8 || p + cmdsize > exe.len() {
            return Err("load command 越界".into());
        }
        match cmd {
            0x19 => {
                let segname = cstr16(exe, p + 8);
                if segname != "__TEXT" {
                    return Err(format!("意外的段名 `{}`", segname));
                }
                let vmaddr = rd_u64(exe, p + 24)?;
                let vmsize = rd_u64(exe, p + 32)?;
                let fileoff = rd_u64(exe, p + 40)?;
                let filesize = rd_u64(exe, p + 48)?;
                if fileoff != 0 || filesize > exe.len() as u64 || vmsize < filesize {
                    return Err("__TEXT 段范围非法".into());
                }
                if vmsize % PAGE != 0 {
                    return Err("__TEXT vmsize 未按页对齐".into());
                }
                info.vm_base = vmaddr;
                let nsects = rd_u32(exe, p + 64)? as usize;
                let mut sp = p + 72;
                for _ in 0..nsects {
                    let sectname = cstr16(exe, sp);
                    let addr = rd_u64(exe, sp + 32)?;
                    let size = rd_u64(exe, sp + 40)?;
                    let offset = rd_u32(exe, sp + 48)? as u64;
                    if offset + size > exe.len() as u64 {
                        return Err(format!("段 {} 数据越界", sectname));
                    }
                    if sectname == "__text" {
                        if size % 4 != 0 {
                            return Err("__text 大小不是 4 的倍数".into());
                        }
                        info.text_addr = addr;
                        info.text_size = size;
                        info.text_offset = offset;
                    } else if sectname == "__const" {
                        info.const_addr = addr;
                        info.const_size = size;
                        info.const_offset = offset;
                    }
                    sp += 80;
                }
                got_seg = true;
            }
            0x5 => {
                let flavor = rd_u32(exe, p + 8)?;
                let count = rd_u32(exe, p + 12)? as usize;
                if flavor != 6 || count != 68 || cmdsize < 16 + 68 * 4 {
                    return Err("LC_UNIXTHREAD 不是 ARM_THREAD_STATE64 格式".into());
                }
                let pc = rd_u64(exe, p + 16 + 64 * 4)?;
                info.entry_pc = pc;
                got_thread = true;
            }
            0x32 => {
                if rd_u32(exe, p + 8)? != 1 {
                    return Err("LC_BUILD_VERSION 平台不是 macOS".into());
                }
                got_build = true;
            }
            other => {
                return Err(format!("意外的 load command 0x{:X}", other));
            }
        }
        p += cmdsize;
    }
    if !got_seg || !got_thread || !got_build {
        return Err("缺少必要的 load command（__TEXT / LC_UNIXTHREAD / LC_BUILD_VERSION）".into());
    }
    if info.text_size == 0 || info.entry_pc < info.text_addr || info.entry_pc >= info.text_addr + info.text_size {
        return Err("入口 PC 不在 __text 范围内".into());
    }
    Ok(info)
}

/// 校验可执行文件结构（字段完整、PC 对齐、各区段不越界） | EN: Validate executable structure (fields complete, PC aligned, all sections in range)
pub fn validate_macho_executable(exe: &[u8]) -> Result<ExeInfo, String> {
    let info = inspect_executable(exe)?;
    if (info.entry_pc - info.text_addr) % 4 != 0 {
        return Err("入口 PC 未按 4 字节对齐".into());
    }
    if info.const_size > 0 && info.const_addr < info.text_addr + info.text_size {
        return Err("__const 与 __text 地址重叠".into());
    }
    Ok(info)
}