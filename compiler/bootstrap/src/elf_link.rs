//! 自研 ELF64 链接器与结构校验器（目标 `x86_64-unknown-linux-gnu`）—— M2 施工段 | EN: In-house ELF64 linker and structural validator (target `x86_64-unknown-linux-gnu`) — M2 milestone
//!
//! 职责： | EN: Responsibilities:
//!   1. 解析 x86-64 ELF64 可重定位对象（ET_REL）：.text / .rodata / .symtab / .strtab / .rela.*； | EN: 1. Parse x86-64 ELF64 relocatable objects (ET_REL): .text / .rodata / .symtab / .strtab / .rela.*;
//!   2. 合并多个对象的同名节、解析全局符号（重复定义/未定义符号给出明确中文错误）； | EN: 2. Merge same-named sections from multiple objects and resolve global symbols (clear Chinese errors for duplicate/undefined symbols);
//!   3. 应用 x86-64 重定位：R_X86_64_64、R_X86_64_PC32、R_X86_64_PLT32、R_X86_64_32、R_X86_64_32S； | EN: 3. Apply x86-64 relocations: R_X86_64_64, R_X86_64_PC32, R_X86_64_PLT32, R_X86_64_32, R_X86_64_32S;
//!   4. 生成静态 ELF64 可执行文件（ET_EXEC，无动态链接、无解释器）： | EN: 4. Emit a static ELF64 executable (ET_EXEC, no dynamic linking, no interpreter):
//!        - 第一段 PT_LOAD（R|X）覆盖 ELF 头 + 程序头 + .text（基址 0x400000，.text 起始虚拟地址 0x400100） | EN: - First PT_LOAD (R|X) covers ELF header + program headers + .text (base 0x400000, .text starts at 0x400100)
//!        - 第二段 PT_LOAD（R）映射 .rodata（按页对齐，不与代码段共享写权限） | EN: - Second PT_LOAD (R) maps .rodata (page-aligned, does not share write permission with code)
//!        - PT_GNU_STACK（RW，明确标记不可执行栈，满足 NX） | EN: - PT_GNU_STACK (RW, explicitly marks non-executable stack for NX)
//!   5. `validate_elf_executable`：独立结构校验（程序入口必须落在可执行段内、段偏移与虚拟地址页同余等）。 | EN: 5. `validate_elf_executable`: independent structural validation (entry point inside an executable segment, section offsets congruent to virtual addresses modulo page size, etc.).

use crate::x86_64::{R_X86_64_32, R_X86_64_32S, R_X86_64_64, R_X86_64_PC32, R_X86_64_PLT32};

const PAGE: u64 = 0x1000;
const VADDR_BASE: u64 = 0x40_0000;
const TEXT_FILE_OFF: u64 = 0x100;
const TEXT_VADDR: u64 = VADDR_BASE + TEXT_FILE_OFF;

fn rd_u16(b: &[u8], off: usize) -> Result<u16, String> {
    if off + 2 > b.len() {
        return Err("ELF 解析错误：越界读取 u16".into());
    }
    Ok(u16::from_le_bytes([b[off], b[off + 1]]))
}

fn rd_u32(b: &[u8], off: usize) -> Result<u32, String> {
    if off + 4 > b.len() {
        return Err("ELF 解析错误：越界读取 u32".into());
    }
    Ok(u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]]))
}

fn rd_u64(b: &[u8], off: usize) -> Result<u64, String> {
    if off + 8 > b.len() {
        return Err("ELF 解析错误：越界读取 u64".into());
    }
    Ok(u64::from_le_bytes([
        b[off], b[off + 1], b[off + 2], b[off + 3], b[off + 4], b[off + 5], b[off + 6], b[off + 7],
    ]))
}

fn rd_i64(b: &[u8], off: usize) -> Result<i64, String> {
    Ok(rd_u64(b, off)? as i64)
}

fn put_u16(out: &mut Vec<u8>, v: u16) { out.extend_from_slice(&v.to_le_bytes()); }
fn put_u32(out: &mut Vec<u8>, v: u32) { out.extend_from_slice(&v.to_le_bytes()); }
fn put_u64(out: &mut Vec<u8>, v: u64) { out.extend_from_slice(&v.to_le_bytes()); }

fn cstr_at(bytes: &[u8], base: usize, table_len: usize, off: usize) -> String {
    if base + off >= bytes.len() || off >= table_len {
        return String::new();
    }
    let mut end = base + off;
    let limit = (base + table_len).min(bytes.len());
    while end < limit && bytes[end] != 0 {
        end += 1;
    }
    String::from_utf8_lossy(&bytes[base + off..end]).to_string()
}

#[allow(dead_code)] // 字段完整保留用于结构校验与诊断 | EN: Keep full field information for structural validation and diagnostics
#[derive(Debug, Clone)]
struct Sec {
    name: String,
    sh_type: u32,
    flags: u64,
    offset: usize,
    size: usize,
    link: u32,
    info: u32,
    entsize: u64,
    addr: u64,
}

#[allow(dead_code)] // 字段完整保留用于符号诊断 | EN: Keep full field information for symbol diagnostics
#[derive(Debug, Clone)]
struct Sym {
    name: String,
    bind: u8,
    sym_type: u8,
    shndx: u16,
    value: u64,
    size: u64,
}

#[derive(Debug, Clone)]
struct Rela {
    offset: u64,
    sym: u32,
    rtype: u32,
    addend: i64,
}

#[allow(dead_code)] // 保留完整解析结果供链接器与诊断使用 | EN: keep the full parse result for the linker and diagnostics
#[derive(Debug, Clone)]
struct ParsedObj {
    sections: Vec<Sec>,
    symbols: Vec<Sym>,
    text: Vec<u8>,
    rodata: Vec<u8>,
    text_idx: usize,
    ro_idx: usize,
    /// 针对 .text 的重定位 | EN: Relocations targeting .text
    rel_text: Vec<Rela>,
    /// 针对 .rodata 的重定位 | EN: Relocations targeting .rodata
    rel_ro: Vec<Rela>,
}

fn parse_object(bytes: &[u8]) -> Result<ParsedObj, String> {
    let e = "ELF 对象解析错误";
    if bytes.len() < 64 || &bytes[0..4] != b"\x7FELF" {
        return Err(format!("{}：缺少 ELF 魔数或文件过短", e));
    }
    if bytes[4] != 2 || bytes[5] != 1 {
        return Err(format!("{}：仅支持 ELF64 小端对象", e));
    }
    let e_type = rd_u16(bytes, 16)?;
    let e_machine = rd_u16(bytes, 18)?;
    if e_type != 1 {
        return Err(format!("{}：输入必须是可重定位对象（ET_REL），实际 e_type={}", e, e_type));
    }
    if e_machine != 62 {
        return Err(format!("{}：输入机器类型必须为 x86-64（62），实际 {}", e, e_machine));
    }
    let shoff = rd_u64(bytes, 40)? as usize;
    let shentsize = rd_u16(bytes, 58)? as usize;
    let shnum = rd_u16(bytes, 60)? as usize;
    let shstrndx = rd_u16(bytes, 62)? as usize;
    if shentsize != 64 || shnum == 0 || shstrndx >= shnum {
        return Err(format!("{}：节头表元数据非法", e));
    }
    if shoff.checked_add(shnum * 64).map_or(true, |end| end > bytes.len()) {
        return Err(format!("{}：节头表越界", e));
    }
    // 先读取节头（名字需借助 .shstrtab，稍后回填） | EN: read section headers first (names need .shstrtab; backfill later)
    let mut raw_secs: Vec<(u32, u32, u64, u64, usize, usize, u32, u32, u64, u64)> = Vec::new();
    for i in 0..shnum {
        let b = shoff + i * 64;
        raw_secs.push((
            rd_u32(bytes, b)?,
            rd_u32(bytes, b + 4)?,
            rd_u64(bytes, b + 8)?,
            rd_u64(bytes, b + 16)?,
            rd_u64(bytes, b + 24)? as usize,
            rd_u64(bytes, b + 32)? as usize,
            rd_u32(bytes, b + 40)?,
            rd_u32(bytes, b + 44)?,
            rd_u64(bytes, b + 48)?,
            rd_u64(bytes, b + 56)?,
        ));
    }
    let (_, _, _, _, shstr_off, shstr_size, _, _, _, _) = raw_secs[shstrndx];
    if shstr_off + shstr_size > bytes.len() {
        return Err(format!("{}：.shstrtab 越界", e));
    }
    let mut sections = Vec::new();
    for (name_off, sh_type, flags, _addr, offset, size, link, info, align, entsize) in raw_secs {
        let name = cstr_at(bytes, shstr_off, shstr_size, name_off as usize);
        if sh_type != 0 && sh_type != 8 {
            if offset.checked_add(size).map_or(true, |end| end > bytes.len()) {
                return Err(format!("{}：节 `{}` 数据越界", e, name));
            }
        }
        sections.push(Sec { name, sh_type, flags, offset, size, link, info, entsize, addr: align });
    }
    let text_idx = sections
        .iter()
        .position(|s| s.name == ".text")
        .ok_or_else(|| format!("{}：缺少 .text 节", e))?;
    let ro_idx = sections
        .iter()
        .position(|s| s.name == ".rodata")
        .ok_or_else(|| format!("{}：缺少 .rodata 节", e))?;
    let text = bytes[sections[text_idx].offset..sections[text_idx].offset + sections[text_idx].size].to_vec();
    let rodata = bytes[sections[ro_idx].offset..sections[ro_idx].offset + sections[ro_idx].size].to_vec();
    // 符号表 | EN: Symbol table
    let symtab_idx = sections
        .iter()
        .position(|s| s.sh_type == 2)
        .ok_or_else(|| format!("{}：缺少 .symtab 节", e))?;
    let symsec = &sections[symtab_idx];
    if symsec.entsize != 24 {
        return Err(format!("{}：.symtab 表项大小应为 24，实际 {}", e, symsec.entsize));
    }
    let str_idx = symsec.link as usize;
    if str_idx >= sections.len() || sections[str_idx].sh_type != 3 {
        return Err(format!("{}：.symtab 的链接目标不是字符串表", e));
    }
    let strsec = sections[str_idx].clone();
    let nsyms = symsec.size / 24;
    let mut symbols = Vec::new();
    for i in 0..nsyms {
        let b = symsec.offset + i * 24;
        let name_off = rd_u32(bytes, b)? as usize;
        let info = *bytes.get(b + 4).ok_or_else(|| format!("{}：符号表越界", e))?;
        let shndx = rd_u16(bytes, b + 6)?;
        let value = rd_u64(bytes, b + 8)?;
        let size = rd_u64(bytes, b + 16)?;
        symbols.push(Sym {
            name: cstr_at(bytes, strsec.offset, strsec.size, name_off),
            bind: info >> 4,
            sym_type: info & 0xF,
            shndx,
            value,
            size,
        });
    }
    // 重定位节（SHT_RELA = 4），sh_info 指向目标节 | EN: Relocation section (SHT_RELA = 4), sh_info points to target section
    let mut rel_text = Vec::new();
    let mut rel_ro = Vec::new();
    for s in &sections {
        if s.sh_type != 4 {
            continue;
        }
        if s.link as usize != symtab_idx {
            return Err(format!("{}：重定位节 `{}` 链接目标不是 .symtab", e, s.name));
        }
        if s.entsize != 24 {
            return Err(format!("{}：重定位节 `{}` 表项大小应为 24，实际 {}", e, s.name, s.entsize));
        }
        let count = s.size / 24;
        let mut list = Vec::new();
        for i in 0..count {
            let b = s.offset + i * 24;
            let offset = rd_u64(bytes, b)?;
            let info = rd_u64(bytes, b + 8)?;
            let addend = rd_i64(bytes, b + 16)?;
            let sym = (info >> 32) as u32;
            let rtype = (info & 0xFFFF_FFFF) as u32;
            if sym as usize >= symbols.len() {
                return Err(format!("{}：重定位引用了越界的符号索引 {}", e, sym));
            }
            list.push(Rela { offset, sym, rtype, addend });
        }
        if s.info as usize == text_idx {
            rel_text.extend(list);
        } else if s.info as usize == ro_idx {
            rel_ro.extend(list);
        } else {
            return Err(format!("{}：重定位节 `{}` 指向不支持的目标节索引 {}", e, s.name, s.info));
        }
    }
    Ok(ParsedObj { sections, symbols, text, rodata, text_idx, ro_idx, rel_text, rel_ro })
}

/// 把单个或多个 ELF64 可重定位对象链接为静态可执行文件。 | EN: Link one or more ELF64 relocatable objects into a static executable.
/// `entry_sym`：入口符号名（本项目为 `__li_entry`）。 | EN: `entry_sym`: entry symbol name (this project uses `__li_entry`).
pub fn link_executable(objs: &[Vec<u8>], entry_sym: &str) -> Result<Vec<u8>, String> {
    let le = "ELF 链接错误";
    if objs.is_empty() {
        return Err(format!("{}：没有输入对象", le));
    }
    let mut parsed = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        parsed.push(parse_object(o).map_err(|e| format!("{}（第 {} 个对象）：{}", le, i + 1, e))?);
    }
    // 合并节：对象之间按 16 字节对齐 | EN: Merge sections: 16-byte alignment between objects
    let align16 = |x: usize| (x + 15) & !15usize;
    let mut text_offs = Vec::new();
    let mut ro_offs = Vec::new();
    let mut text_total = 0usize;
    let mut ro_total = 0usize;
    for p in &parsed {
        text_total = align16(text_total);
        text_offs.push(text_total);
        text_total += p.text.len();
        ro_total = align16(ro_total);
        ro_offs.push(ro_total);
        ro_total += p.rodata.len();
    }
    let text_total = align16(text_total);
    let mut text = vec![0u8; text_total];
    let mut rodata = vec![0u8; ro_total];
    for (i, p) in parsed.iter().enumerate() {
        text[text_offs[i]..text_offs[i] + p.text.len()].copy_from_slice(&p.text);
        rodata[ro_offs[i]..ro_offs[i] + p.rodata.len()].copy_from_slice(&p.rodata);
    }
    // 文件布局（先计算 .rodata 文件偏移，以得到其虚拟地址） | EN: File layout (compute .rodata file offset first to derive its virtual address)
    let ro_file = ((TEXT_FILE_OFF + text_total as u64 + PAGE - 1) / PAGE * PAGE).max(PAGE);
    let ro_vaddr = VADDR_BASE + ro_file;
    // 收集全局符号定义：名字 → (对象, 节, 节内偏移) | EN: Collect global symbol definitions: name -> (object, section, offset in section)
    let mut globals: std::collections::HashMap<String, (usize, usize, u64)> = std::collections::HashMap::new();
    for (oi, p) in parsed.iter().enumerate() {
        for s in &p.symbols {
            if s.name.is_empty() || s.shndx == 0 {
                continue;
            }
            if s.bind != 1 && s.bind != 2 {
                continue; // 仅全局/弱绑定参与链接解析 | EN: Only global/weak bindings participate in link resolution
            }
            if let Some(prev) = globals.get(&s.name) {
                if prev.0 == oi && prev.2 == s.value && prev.1 == s.shndx as usize {
                    continue;
                }
                return Err(format!(
                    "{}：符号 `{}` 重复定义（对象 {} 与对象 {}）",
                    le,
                    s.name,
                    prev.0 + 1,
                    oi + 1
                ));
            }
            if s.shndx != p.text_idx as u16 && s.shndx != p.ro_idx as u16 {
                return Err(format!("{}：符号 `{}` 位于不支持的节索引 {}", le, s.name, s.shndx));
            }
            globals.insert(s.name.clone(), (oi, s.shndx as usize, s.value));
        }
    }
    // 符号最终虚拟地址 | EN: Final virtual address of a symbol
    let sym_addr = |oi: usize, si: usize| -> Result<u64, String> {
        let p = &parsed[oi];
        let s = p
            .symbols
            .get(si)
            .ok_or_else(|| format!("{}：符号索引 {} 越界", le, si))?;
        if s.shndx == 0 {
            let (goi, gsec, gval) = globals
                .get(&s.name)
                .ok_or_else(|| format!("{}：未定义符号 `{}`（对象 {}）", le, s.name, oi + 1))?;
            return Ok(section_vaddr(*goi, *gsec, *gval, &parsed, &text_offs, &ro_offs, ro_vaddr));
        }
        if s.shndx != p.text_idx as u16 && s.shndx != p.ro_idx as u16 {
            return Err(format!("{}：重定位引用了不支持节中的符号 `{}`", le, s.name));
        }
        Ok(section_vaddr(oi, s.shndx as usize, s.value, &parsed, &text_offs, &ro_offs, ro_vaddr))
    };
    // 应用重定位 | EN: Apply relocations
    let apply = |section_is_text: bool, oi: usize, list: &[Rela], text: &mut Vec<u8>, rodata: &mut Vec<u8>| -> Result<(), String> {
        let p = &parsed[oi];
        let base_off = if section_is_text { text_offs[oi] } else { ro_offs[oi] };
        let sec_size = if section_is_text { p.text.len() } else { p.rodata.len() };
        let sec_vaddr = if section_is_text {
            TEXT_VADDR + text_offs[oi] as u64
        } else {
            ro_vaddr + ro_offs[oi] as u64
        };
        for r in list {
            let off = r.offset as usize;
            let size = match r.rtype {
                R_X86_64_64 => 8,
                R_X86_64_PC32 | R_X86_64_32 | R_X86_64_32S | R_X86_64_PLT32 => 4,
                other => {
                    return Err(format!(
                        "{}：不支持的重定位类型 {}（符号 `{}`，文件 {}）",
                        le,
                        other,
                        p.symbols.get(r.sym as usize).map(|s| s.name.as_str()).unwrap_or("?"),
                        if section_is_text { ".text" } else { ".rodata" }
                    ))
                }
            };
            if off.checked_add(size).map_or(true, |end| end > sec_size) {
                return Err(format!("{}：重定位偏移越界（节内偏移 0x{:X}）", le, off));
            }
            let s_addr = sym_addr(oi, r.sym as usize)?;
            let p_addr = sec_vaddr + off as u64;
            let value = s_addr.wrapping_add(r.addend as u64);
            let target: &mut Vec<u8> = if section_is_text { text } else { rodata };
            let dst = base_off + off;
            match r.rtype {
                R_X86_64_64 => {
                    target[dst..dst + 8].copy_from_slice(&value.to_le_bytes());
                }
                R_X86_64_PC32 | R_X86_64_PLT32 => {
                    let rel = value as i64 - p_addr as i64;
                    if rel < i32::MIN as i64 || rel > i32::MAX as i64 {
                        return Err(format!("{}：PC 相对重定位溢出（差值 {}）", le, rel));
                    }
                    target[dst..dst + 4].copy_from_slice(&(rel as i32).to_le_bytes());
                }
                R_X86_64_32 => {
                    if value > u32::MAX as u64 {
                        return Err(format!("{}：R_X86_64_32 重定位溢出（值 0x{:X}）", le, value));
                    }
                    target[dst..dst + 4].copy_from_slice(&(value as u32).to_le_bytes());
                }
                R_X86_64_32S => {
                    if (value as i64) < (i32::MIN as i64) || (value as i64) > (i32::MAX as i64) {
                        return Err(format!("{}：R_X86_64_32S 重定位溢出（值 0x{:X}）", le, value));
                    }
                    target[dst..dst + 4].copy_from_slice(&(value as i32).to_le_bytes());
                }
                _ => unreachable!(),
            }
        }
        Ok(())
    };
    for oi in 0..parsed.len() {
        let rel_text = parsed[oi].rel_text.clone();
        apply(true, oi, &rel_text, &mut text, &mut rodata)?;
        let rel_ro = parsed[oi].rel_ro.clone();
        apply(false, oi, &rel_ro, &mut text, &mut rodata)?;
    }
    // 入口 | EN: entry point
    let (e_oi, e_sec, e_val) = globals
        .get(entry_sym)
        .ok_or_else(|| format!("{}：找不到入口符号 `{}`", le, entry_sym))?;
    if *e_sec != parsed[*e_oi].text_idx {
        return Err(format!("{}：入口符号 `{}` 不在 .text 节", le, entry_sym));
    }
    let entry_addr = TEXT_VADDR + text_offs[*e_oi] as u64 + *e_val;
    // ---- 写出 ELF64 可执行文件 ---- | EN: emit ELF64 executable
    let text_seg_file_size = TEXT_FILE_OFF + text_total as u64;
    let file_len = ro_file + rodata.len() as u64;
    let use_ro_seg = !rodata.is_empty();
    let phnum: u16 = if use_ro_seg { 3 } else { 2 };
    let mut out: Vec<u8> = Vec::with_capacity(file_len as usize);
    // ELF 头 | EN: ELF header
    out.extend_from_slice(&[0x7F, b'E', b'L', b'F', 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    put_u16(&mut out, 2); // ET_EXEC
    put_u16(&mut out, 62); // EM_X86_64
    put_u32(&mut out, 1); // EV_CURRENT
    put_u64(&mut out, entry_addr);
    put_u64(&mut out, 64); // e_phoff
    put_u64(&mut out, 0); // e_shoff
    put_u32(&mut out, 0); // e_flags
    put_u16(&mut out, 64); // e_ehsize
    put_u16(&mut out, 56); // e_phentsize
    put_u16(&mut out, phnum);
    put_u16(&mut out, 0); // e_shentsize（无可选节头表） | EN: e_shentsize (no optional section header table)
    put_u16(&mut out, 0); // e_shnum
    put_u16(&mut out, 0); // e_shstrndx
    // 程序头 1：代码段 PT_LOAD R|X（覆盖 ELF 头 + 程序头 + .text） | EN: Program header 1: code PT_LOAD R|X (covers ELF header + program headers + .text)
    put_u32(&mut out, 1); // PT_LOAD
    put_u32(&mut out, 5); // PF_R | PF_X
    put_u64(&mut out, 0); // p_offset
    put_u64(&mut out, VADDR_BASE);
    put_u64(&mut out, VADDR_BASE);
    put_u64(&mut out, text_seg_file_size);
    put_u64(&mut out, text_seg_file_size);
    put_u64(&mut out, PAGE);
    if use_ro_seg {
        // 程序头 2：只读数据段 PT_LOAD R | EN: Program header 2: read-only data PT_LOAD R
        put_u32(&mut out, 1);
        put_u32(&mut out, 4); // PF_R
        put_u64(&mut out, ro_file);
        put_u64(&mut out, ro_vaddr);
        put_u64(&mut out, ro_vaddr);
        put_u64(&mut out, rodata.len() as u64);
        put_u64(&mut out, rodata.len() as u64);
        put_u64(&mut out, PAGE);
    }
    // 程序头 3：PT_GNU_STACK（RW，不可执行） | EN: Program header 3: PT_GNU_STACK (RW, non-executable)
    put_u32(&mut out, 0x6474_E551);
    put_u32(&mut out, 6); // PF_R | PF_W
    put_u64(&mut out, 0);
    put_u64(&mut out, 0);
    put_u64(&mut out, 0);
    put_u64(&mut out, 0);
    put_u64(&mut out, 0);
    put_u64(&mut out, 16);
    // 填充到 .text 起点 | EN: Padding to the start of .text
    while out.len() < TEXT_FILE_OFF as usize {
        out.push(0);
    }
    out.extend_from_slice(&text);
    while out.len() < ro_file as usize {
        out.push(0);
    }
    out.extend_from_slice(&rodata);
    assert_eq!(out.len(), file_len as usize);
    Ok(out)
}

fn section_vaddr(
    oi: usize,
    sec_idx: usize,
    value: u64,
    parsed: &[ParsedObj],
    text_offs: &[usize],
    ro_offs: &[usize],
    ro_vaddr: u64,
) -> u64 {
    if sec_idx == parsed[oi].text_idx {
        TEXT_VADDR + text_offs[oi] as u64 + value
    } else {
        ro_vaddr + ro_offs[oi] as u64 + value
    }
}

/// 校验静态 ELF64 可执行文件结构完整性；失败返回中文原因。 | EN: Validate static ELF64 executable structural integrity; return Chinese reason on failure.
pub fn validate_elf_executable(bytes: &[u8]) -> Result<(), String> {
    let e = "ELF 结构校验失败";
    if bytes.len() < 64 || &bytes[0..4] != b"\x7FELF" {
        return Err(format!("{}：缺少 ELF 魔数或文件过短", e));
    }
    if bytes[4] != 2 || bytes[5] != 1 {
        return Err(format!("{}：不是 ELF64 小端文件", e));
    }
    let e_type = rd_u16(bytes, 16)?;
    let e_machine = rd_u16(bytes, 18)?;
    if e_type != 2 {
        return Err(format!("{}：不是可执行文件类型（e_type={}）", e, e_type));
    }
    if e_machine != 62 {
        return Err(format!("{}：机器类型不是 x86-64（e_machine={}）", e, e_machine));
    }
    let e_entry = rd_u64(bytes, 24)?;
    let e_phoff = rd_u64(bytes, 32)? as usize;
    let e_phentsize = rd_u16(bytes, 54)? as usize;
    let e_phnum = rd_u16(bytes, 56)? as usize;
    if rd_u16(bytes, 52)? as usize != 64 {
        return Err(format!("{}：ELF 头大小不是 64", e));
    }
    if e_phentsize != 56 || e_phnum == 0 || e_phnum > 32 {
        return Err(format!("{}：程序头表元数据非法（entsize={} num={}）", e, e_phentsize, e_phnum));
    }
    if e_phoff.checked_add(e_phnum * 56).map_or(true, |end| end > bytes.len()) {
        return Err(format!("{}：程序头表越界", e));
    }
    let mut entry_ok = false;
    let mut has_load = false;
    let mut has_stack = false;
    for i in 0..e_phnum {
        let b = e_phoff + i * 56;
        let p_type = rd_u32(bytes, b)?;
        let p_flags = rd_u32(bytes, b + 4)?;
        let p_offset = rd_u64(bytes, b + 8)?;
        let p_vaddr = rd_u64(bytes, b + 16)?;
        let p_filesz = rd_u64(bytes, b + 32)?;
        let p_memsz = rd_u64(bytes, b + 40)?;
        let p_align = rd_u64(bytes, b + 48)?;
        if p_type == 1 {
            has_load = true;
            if p_filesz > p_memsz {
                return Err(format!("{}：段 {} 的 filesz 大于 memsz", e, i));
            }
            if p_offset.checked_add(p_filesz).map_or(true, |end| end > bytes.len() as u64) {
                return Err(format!("{}：段 {} 超出文件范围", e, i));
            }
            if p_align == 0 || !p_align.is_power_of_two() {
                return Err(format!("{}：段 {} 的对齐值非法", e, i));
            }
            if p_vaddr % p_align != p_offset % p_align {
                return Err(format!("{}：段 {} 的虚拟地址与文件偏移未按页同余", e, i));
            }
            if p_flags & 1 != 0 && e_entry >= p_vaddr && e_entry < p_vaddr + p_filesz {
                entry_ok = true;
            }
        } else if p_type == 0x6474_E551 {
            has_stack = true;
            if p_flags & 1 != 0 {
                return Err(format!("{}：PT_GNU_STACK 被标记为可执行", e));
            }
        }
    }
    if !has_load {
        return Err(format!("{}：没有任何 PT_LOAD 段", e));
    }
    if !entry_ok {
        return Err(format!("{}：入口 0x{:X} 未落在可执行 PT_LOAD 段内", e, e_entry));
    }
    if !has_stack {
        return Err(format!("{}：缺少 PT_GNU_STACK（不可执行栈标记）", e));
    }
    Ok(())
}

/// 解析 ELF64 可执行文件头信息（供诊断与集成测试使用） | EN: Parse ELF64 executable header info (for diagnostics and integration tests)
#[derive(Debug, Clone)]
pub struct ElfExeInfo {
    pub entry: u64,
    pub loads: Vec<(u64, u64, u64, u64, u32)>, // (offset, vaddr, filesz, memsz, flags)
    pub has_nonexec_stack: bool,
}

pub fn inspect_executable(bytes: &[u8]) -> Result<ElfExeInfo, String> {
    validate_elf_executable(bytes)?;
    let entry = rd_u64(bytes, 24)?;
    let phoff = rd_u64(bytes, 32)? as usize;
    let phnum = rd_u16(bytes, 56)? as usize;
    let mut loads = Vec::new();
    let mut has_nonexec_stack = false;
    for i in 0..phnum {
        let b = phoff + i * 56;
        let p_type = rd_u32(bytes, b)?;
        let p_flags = rd_u32(bytes, b + 4)?;
        if p_type == 1 {
            loads.push((rd_u64(bytes, b + 8)?, rd_u64(bytes, b + 16)?, rd_u64(bytes, b + 32)?, rd_u64(bytes, b + 40)?, p_flags));
        } else if p_type == 0x6474_E551 && p_flags & 1 == 0 {
            has_nonexec_stack = true;
        }
    }
    Ok(ElfExeInfo { entry, loads, has_nonexec_stack })
}
