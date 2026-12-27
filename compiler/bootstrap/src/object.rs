//! 统一对象格式抽象层（UOF, Unified Object Format）与后端能力声明表（M2 §8.1.5）。 | EN: Unified Object Format abstraction (UOF) and backend capability table (M2 §8.1.5).
//!
//! 设计目标： | EN: Design goals:
//!   1. 把 Mach-O（AArch64 / `aarch64-apple-darwin`）与 ELF64（x86-64 / `x86_64-unknown-linux-gnu`） | EN: 1. Parse Mach-O (AArch64 / `aarch64-apple-darwin`) and ELF64 (x86-64 / `x86_64-unknown-linux-gnu`)
//!      两类可重定位对象统一解析为同一份 `UnifiedObject`（节 / 符号 / 重定位三张表）， | EN: Two relocatable object kinds parse into the same `UnifiedObject` (section / symbol / relocation tables),
//!      供独立检查器、集成测试与后续 COFF/PE、Wasm、RISC-V 等目标复用同一抽象； | EN: Reuse the same abstraction for standalone checkers, integration tests, and future COFF/PE, Wasm, RISC-V targets;
//!   2. 声明每个已实现后端的能力表（`BackendCaps`）：对象格式、架构、可执行方式、支持的 LIR 能力类别、 | EN: 2. Declare capability tables (`BackendCaps`) for each implemented backend: object format, architecture, execution mode, supported LIR capability categories,
//!      最大实参个数等；`unsupported_for` 按能力表扫描 LIR 程序并给出统一的中文“不支持”诊断。 | EN: Maximum argument count, etc.; `unsupported_for` scans the LIR program against the capability table and emits a unified Chinese unsupported diagnostic.
//!
//! 注意：本模块只做“解析 + 声明”，不改变任何后端的产物字节；能力表是后端的唯一事实来源， | EN: Note: this module only parses and declares information and does not change backend output bytes; capability tables are the single source of truth,
//! 新增/补齐某类 LIR 能力时须同步修改对应 `BackendCaps::ops` 与验收测试。 | EN: When adding/completing an LIR capability, update the corresponding `BackendCaps::ops` and acceptance tests.

use crate::lir::{CheckedProgram, LInst, Ty};

/// 对象/可执行文件格式标识 | EN: Object/executable format identifier
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectFormat {
    MachO64,
    Elf64,
    /// 预留：Windows COFF/PE（未实现） | EN: Reserved: Windows COFF/PE (not implemented)
    Coff,
    /// 预留：WebAssembly（未实现） | EN: Reserved: WebAssembly (not implemented)
    Wasm,
}

impl ObjectFormat {
    pub fn name(&self) -> &'static str {
        match self {
            ObjectFormat::MachO64 => "Mach-O 64",
            ObjectFormat::Elf64 => "ELF64",
            ObjectFormat::Coff => "COFF",
            ObjectFormat::Wasm => "Wasm",
        }
    }
}

/// 统一节表项 | EN: Unified section table entry
#[derive(Clone, Debug, PartialEq)]
pub struct UnifiedSection {
    pub name: String,
    pub size: u64,
    pub align_pow2: u32,
    pub flags: String,
}

/// 统一符号表项 | EN: Unified symbol table entry
#[derive(Clone, Debug, PartialEq)]
pub struct UnifiedSymbol {
    pub name: String,
    pub defined: bool,
    pub section: Option<String>,
}

/// 统一重定位表项 | EN: Unified relocation table entry
#[derive(Clone, Debug, PartialEq)]
pub struct UnifiedReloc {
    pub section: String,
    pub offset: u64,
    pub symbol: String,
    pub kind: String,
}

/// 统一对象视图：所有已支持对象格式解析后的共同表示 | EN: Unified object view: common representation after parsing all supported object formats
#[derive(Clone, Debug, PartialEq)]
pub struct UnifiedObject {
    pub format: ObjectFormat,
    pub arch: String,
    pub sections: Vec<UnifiedSection>,
    pub symbols: Vec<UnifiedSymbol>,
    pub relocations: Vec<UnifiedReloc>,
}

impl UnifiedObject {
    /// 生成稳定的文本摘要（供 `li objinfo` 与集成测试比对） | EN: Generate a stable text summary (for `li objinfo` and integration tests)
    pub fn summary(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("格式: {} | 架构: {}\n", self.format.name(), self.arch));
        out.push_str(&format!("节({}):", self.sections.len()));
        for s in &self.sections {
            out.push_str(&format!(" {}(size={},align={})", s.name, s.size, s.align_pow2));
        }
        out.push('\n');
        out.push_str(&format!("符号({}):", self.symbols.len()));
        for s in &self.symbols {
            out.push_str(&format!(" {}{}", s.name, if s.defined { "" } else { "?" }));
        }
        out.push('\n');
        out.push_str(&format!("重定位({}):", self.relocations.len()));
        for r in &self.relocations {
            out.push_str(&format!(" {}@{}+{}({})", r.section, r.offset, r.symbol, r.kind));
        }
        out.push('\n');
        out
    }
}

fn rd16(b: &[u8], p: usize) -> u32 {
    u16::from_le_bytes([b[p], b[p + 1]]) as u32
}
fn rd32(b: &[u8], p: usize) -> u32 {
    u32::from_le_bytes([b[p], b[p + 1], b[p + 2], b[p + 3]])
}
fn rd64(b: &[u8], p: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[p..p + 8]);
    u64::from_le_bytes(a)
}
fn cstr(b: &[u8], p: usize, limit: usize) -> String {
    let end = (p..limit).find(|&i| b[i] == 0).unwrap_or(limit);
    String::from_utf8_lossy(&b[p..end]).to_string()
}

/// 按魔数自动识别并解析对象文件为统一视图 | EN: Identify object format by magic and parse into a unified view
pub fn parse_object(bytes: &[u8]) -> Result<UnifiedObject, String> {
    if bytes.len() >= 4 && rd32(bytes, 0) == 0xFEED_FACF {
        parse_macho64_object(bytes)
    } else if bytes.len() >= 4 && &bytes[0..4] == b"\x7FELF" {
        parse_elf64_object(bytes)
    } else {
        Err("统一对象层：无法识别的对象魔数（支持 Mach-O 64 与 ELF64）".into())
    }
}

fn macho_reloc_name(t: u8) -> String {
    match t {
        0 => "ARM64_RELOC_UNSIGNED".into(),
        1 => "ARM64_RELOC_SUBTRACTOR".into(),
        2 => "ARM64_RELOC_BRANCH26".into(),
        3 => "ARM64_RELOC_PAGE21".into(),
        4 => "ARM64_RELOC_PAGEOFF12".into(),
        5 => "ARM64_RELOC_GOT_LOAD_PAGE21".into(),
        6 => "ARM64_RELOC_GOT_LOAD_PAGEOFF12".into(),
        other => format!("ARM64_RELOC_{}", other),
    }
}

/// 解析 Mach-O 64 可重定位对象（MH_OBJECT，ARM64）。独立解析，不依赖链接器内部结构。 | EN: Parse a Mach-O 64-bit relocatable object (MH_OBJECT, ARM64), independently of linker internals.
pub fn parse_macho64_object(bytes: &[u8]) -> Result<UnifiedObject, String> {
    if bytes.len() < 32 {
        return Err("Mach-O 对象过短".into());
    }
    if rd32(bytes, 0) != 0xFEED_FACF {
        return Err("Mach-O 对象魔数错误（期望 MH_MAGIC_64）".into());
    }
    let cpu = rd32(bytes, 4);
    if cpu != 0x0100_000C {
        return Err(format!("Mach-O 对象 CPU 类型不是 ARM64：0x{:08X}", cpu));
    }
    if rd32(bytes, 12) != 1 {
        return Err("Mach-O 对象类型不是 MH_OBJECT".into());
    }
    let ncmds = rd32(bytes, 16) as usize;
    let sizeofcmds = rd32(bytes, 20) as usize;
    if 32 + sizeofcmds > bytes.len() {
        return Err("Mach-O load commands 越界".into());
    }
    // 节表（含重定位区）：name, addr, size, offset, align, nreloc... | EN: Section table (with relocation region): name, addr, size, offset, align, nreloc...
    let mut raw_secs: Vec<(String, u64, u64, u32, u32)> = Vec::new(); // (name, size, off, reloff, nreloc)
    let mut syment: Vec<(String, u8, u8, u64)> = Vec::new(); // (name, n_type, n_sect, n_value)
    let mut p = 32usize;
    for _ in 0..ncmds {
        let cmd = rd32(bytes, p);
        let cmdsize = rd32(bytes, p + 4) as usize;
        if cmdsize < 8 || p + cmdsize > bytes.len() {
            return Err("Mach-O load command 截断".into());
        }
        match cmd {
            0x19 => {
                let nsects = rd32(bytes, p + 64) as usize;
                let mut sp = p + 72;
                for _ in 0..nsects {
                    if sp + 80 > p + cmdsize {
                        return Err("Mach-O 节头越界".into());
                    }
                    let sectname = cstr(bytes, sp, sp + 16);
                    let size = rd64(bytes, sp + 40);
                    let offset = rd32(bytes, sp + 48);
                    let reloff = rd32(bytes, sp + 56);
                    let nreloc = rd32(bytes, sp + 60);
                    raw_secs.push((sectname, size, offset as u64, reloff, nreloc));
                    sp += 80;
                }
            }
            0x2 => {
                let symoff = rd32(bytes, p + 8) as usize;
                let nsyms = rd32(bytes, p + 12) as usize;
                let stroff = rd32(bytes, p + 16) as usize;
                let strsize = rd32(bytes, p + 20) as usize;
                if stroff + strsize > bytes.len() || symoff + nsyms * 16 > bytes.len() {
                    return Err("Mach-O 符号表越界".into());
                }
                for i in 0..nsyms {
                    let e = symoff + i * 16;
                    let strx = rd32(bytes, e) as usize;
                    let n_type = bytes[e + 4];
                    let n_sect = bytes[e + 5];
                    let n_value = rd64(bytes, e + 8);
                    let name = cstr(bytes, stroff + strx, stroff + strsize);
                    syment.push((name, n_type, n_sect, n_value));
                }
            }
            _ => {}
        }
        p += cmdsize;
    }
    let sections: Vec<UnifiedSection> = raw_secs
        .iter()
        .map(|(n, sz, _, _, nr)| UnifiedSection {
            name: n.clone(),
            size: *sz,
            align_pow2: 3,
            flags: format!("nreloc={}", nr),
        })
        .collect();
    let symbols: Vec<UnifiedSymbol> = syment
        .iter()
        .filter(|(n, _, _, _)| !n.is_empty())
        .map(|(n, t, sect, _)| UnifiedSymbol {
            name: n.clone(),
            defined: (*sect != 0) && (*t & 0x0e != 0),
            section: if *sect != 0 { raw_secs.get((*sect as usize).saturating_sub(1)).map(|s| s.0.clone()) } else { None },
        })
        .collect();
    let mut relocations: Vec<UnifiedReloc> = Vec::new();
    for (sname, _, _, reloff, nreloc) in &raw_secs {
        for i in 0..*nreloc as usize {
            let e = *reloff as usize + i * 8;
            if e + 8 > bytes.len() {
                return Err("Mach-O 重定位表越界".into());
            }
            let w0 = rd32(bytes, e);
            let w1 = rd32(bytes, e + 4);
            let r_type = (w1 & 0xF) as u8;
            let is_extern = (w1 >> 27) & 1 == 1;
            let symnum = (w1 >> 28) as usize;
            let sym_name = if is_extern {
                syment.get(symnum).map(|s| s.0.clone()).unwrap_or_else(|| format!("<sym#{}>", symnum))
            } else {
                // 非外部重定位：符号编号对应本节的节序号 | EN: Non-external relocation: symbol number is the section ordinal within this section
                raw_secs.get(symnum.saturating_sub(1)).map(|s| s.0.clone()).unwrap_or_default()
            };
            relocations.push(UnifiedReloc {
                section: sname.clone(),
                offset: w0 as u64,
                symbol: sym_name,
                kind: macho_reloc_name(r_type),
            });
        }
    }
    Ok(UnifiedObject {
        format: ObjectFormat::MachO64,
        arch: "aarch64".to_string(),
        sections,
        symbols,
        relocations,
    })
}

fn elf_reloc_name(t: u32) -> String {
    match t {
        0 => "R_X86_64_NONE".into(),
        1 => "R_X86_64_64".into(),
        2 => "R_X86_64_PC32".into(),
        4 => "R_X86_64_PLT32".into(),
        10 => "R_X86_64_32".into(),
        11 => "R_X86_64_32S".into(),
        257 => "R_AARCH64_ABS64".into(),
        282 => "R_AARCH64_CALL26".into(),
        283 => "R_AARCH64_JUMP26".into(),
        275 => "R_AARCH64_ADR_PREL_PG_HI21".into(),
        277 => "R_AARCH64_ADD_ABS_LO12_NC".into(),
        258 => "R_AARCH64_ABS32".into(),
        other => format!("ELF_RELOC_{}", other),
    }
}

/// 解析 ELF64 可重定位对象（ET_REL）。独立解析，不依赖链接器内部结构。 | EN: Parse an ELF64 relocatable object (ET_REL), independently of linker internals.
pub fn parse_elf64_object(bytes: &[u8]) -> Result<UnifiedObject, String> {
    if bytes.len() < 64 || &bytes[0..4] != b"\x7FELF" {
        return Err("ELF 对象过短或魔数错误".into());
    }
    if bytes[4] != 2 || bytes[5] != 1 {
        return Err("仅支持 ELF64 小端对象".into());
    }
    if rd16(bytes, 16) != 1 {
        return Err("ELF 输入不是可重定位对象（ET_REL）".into());
    }
    let machine = rd16(bytes, 18) as u16;
    let arch = match machine {
        62 => "x86_64",
        183 => "aarch64",
        other => return Err(format!("未支持的 ELF 机器类型 {}", other)),
    };
    let shoff = rd64(bytes, 40) as usize;
    let shentsize = rd16(bytes, 58) as usize;
    let shnum = rd16(bytes, 60) as usize;
    let shstrndx = rd16(bytes, 62) as usize;
    if shentsize != 64 || shnum == 0 || shstrndx >= shnum || shoff + shnum * 64 > bytes.len() {
        return Err("ELF 节头表非法".into());
    }
    struct Sh {
        name_off: u32,
        sh_type: u32,
        offset: usize,
        size: usize,
        link: u32,
        info: u32,
        entsize: usize,
        name: String,
    }
    let mut shs: Vec<Sh> = Vec::new();
    for i in 0..shnum {
        let b = shoff + i * 64;
        shs.push(Sh {
            name_off: rd32(bytes, b),
            sh_type: rd32(bytes, b + 4),
            offset: rd64(bytes, b + 24) as usize,
            size: rd64(bytes, b + 32) as usize,
            link: rd32(bytes, b + 40),
            info: rd32(bytes, b + 44),
            entsize: rd64(bytes, b + 56) as usize,
            name: String::new(),
        });
    }
    let (shstr_off, shstr_size) = (shs[shstrndx].offset, shs[shstrndx].size);
    for i in 0..shs.len() {
        let noff = shs[i].name_off as usize;
        shs[i].name = cstr(bytes, shstr_off + noff, shstr_off + shstr_size);
    }
    let sections: Vec<UnifiedSection> = shs
        .iter()
        .skip(1)
        .map(|s| UnifiedSection {
            name: s.name.clone(),
            size: s.size as u64,
            align_pow2: 0,
            flags: format!("type={}", s.sh_type),
        })
        .collect();
    // 符号表（SHT_SYMTAB=2） | EN: Symbol table (SHT_SYMTAB=2)
    let mut symbols: Vec<UnifiedSymbol> = Vec::new();
    let mut sym_names: Vec<String> = Vec::new();
    for s in &shs {
        if s.sh_type == 2 {
            let str = &shs[s.link as usize];
            let n = if s.entsize == 0 { s.size / 24 } else { s.size / s.entsize };
            for i in 0..n {
                let e = s.offset + i * 24;
                let st_name = rd32(bytes, e) as usize;
                let st_info = bytes[e + 4];
                let st_shndx = rd16(bytes, e + 6) as usize;
                let name = cstr(bytes, str.offset + st_name, str.offset + str.size);
                sym_names.push(name.clone());
                if st_info & 0x0f == 0 && st_name == 0 {
                    continue; // 省略全零符号项 | EN: Omit all-zero symbol entry
                }
                let sect = if st_shndx == 0 {
                    None
                } else if st_shndx < 0xff00 {
                    shs.get(st_shndx).map(|x| x.name.clone())
                } else {
                    Some("ABS".to_string())
                };
                symbols.push(UnifiedSymbol {
                    name,
                    defined: st_shndx != 0,
                    section: sect,
                });
            }
        }
    }
    // 重定位（SHT_RELA=4） | EN: Relocations (SHT_RELA=4)
    let mut relocations: Vec<UnifiedReloc> = Vec::new();
    for s in &shs {
        if s.sh_type == 4 {
            let target_sec = shs.get(s.info as usize).map(|x| x.name.clone()).unwrap_or_default();
            let n = if s.entsize == 0 { s.size / 24 } else { s.size / s.entsize };
            for i in 0..n {
                let e = s.offset + i * 24;
                let r_offset = rd64(bytes, e);
                let r_info = rd64(bytes, e + 8);
                let sym_idx = (r_info >> 32) as usize;
                let r_type = (r_info & 0xffff_ffff) as u32;
                relocations.push(UnifiedReloc {
                    section: target_sec.clone(),
                    offset: r_offset,
                    symbol: sym_names.get(sym_idx).cloned().unwrap_or_default(),
                    kind: elf_reloc_name(r_type),
                });
            }
        }
    }
    Ok(UnifiedObject {
        format: ObjectFormat::Elf64,
        arch: arch.to_string(),
        sections,
        symbols,
        relocations,
    })
}

// ======================================================================================
// 后端能力声明表 | EN: Backend capability table
// ======================================================================================

/// 后端能力声明：OPS 取值为能力类别标识（见 `CAP_*` 常量） | EN: Backend capability declaration: OPS values are capability category IDs (see `CAP_*` constants)
pub struct BackendCaps {
    pub target: &'static str,
    pub format: ObjectFormat,
    pub arch: &'static str,
    pub word_bits: u8,
    /// 产物能否直接在宿主机执行（否则需模拟器或独立检查器验证） | EN: Whether the artifact can run directly on the host (otherwise verified via emulator or standalone checker)
    pub runs_on_host: bool,
    /// 跨平台验证手段（如自研 AArch64 模拟器） | EN: Cross-platform verification method (e.g. built-in AArch64 emulator)
    pub validator: &'static str,
    /// 支持的 LIR 能力类别 | EN: Supported LIR capability categories
    pub ops: &'static [&'static str],
    /// 最大实参个数 | EN: Maximum argument count
    pub max_args: usize,
    /// 备注（如实列出不支持项） | EN: Notes (list unsupported items truthfully)
    pub notes: &'static str,
}

/// 能力类别：整数/布尔/字符串值、控制流与函数调用 | EN: Capability category: integer/bool/string values, control flow, and function calls
pub const CAP_INT_BOOL_STR: &str = "基础标量(i64/bool/str与字符串拼接比较)";
/// 能力类别：f64 浮点运算与类型转换 | EN: Capability category: f64 floating-point operations and casts
pub const CAP_F64: &str = "f64浮点";
/// 能力类别：数组与下标/方法 | EN: Capability category: arrays, indexing, and methods
pub const CAP_ARRAYS: &str = "数组";
/// 能力类别：结构体与字段访问 | EN: Capability category: structs and field access
pub const CAP_STRUCTS: &str = "结构体";
/// 能力类别：字符串方法（len/byte/slice/clone） | EN: Capability category: string methods (len/byte/slice/clone)
pub const CAP_STR_METHODS: &str = "字符串方法";
/// 能力类别：编译期内建原语（含输出） | EN: Capability category: compile-time built-in primitives (including output)
pub const CAP_BUILTINS: &str = "内建原语";

pub const CAPS_X86_64_LINUX: BackendCaps = BackendCaps {
    target: "x86_64-unknown-linux-gnu",
    format: ObjectFormat::Elf64,
    arch: "x86_64",
    word_bits: 64,
    runs_on_host: true,
    validator: "宿主机直接执行 + tools/elf_inspect.py",
    ops: &[CAP_INT_BOOL_STR, CAP_F64, CAP_ARRAYS, CAP_STRUCTS, CAP_STR_METHODS, CAP_BUILTINS],
    max_args: 64,
    notes: "完整支持当前语言特性与全部内建原语（含超过 6 个参数的 System V 栈传参）",
};

pub const CAPS_AARCH64_DARWIN: BackendCaps = BackendCaps {
    target: "aarch64-apple-darwin",
    format: ObjectFormat::MachO64,
    arch: "aarch64",
    word_bits: 64,
    runs_on_host: false,
    validator: "自研 AArch64 模拟器（li emu）+ tools/macho_inspect.py",
    ops: &[CAP_INT_BOOL_STR, CAP_BUILTINS],
    max_args: 8,
    notes: "暂不支持 f64/数组/结构体/字符串方法与 __env（与 x86-64 同一子集）",
};

pub fn all_caps() -> &'static [&'static BackendCaps] {
    &[&CAPS_X86_64_LINUX, &CAPS_AARCH64_DARWIN]
}

pub fn caps_for(target: &str) -> Option<&'static BackendCaps> {
    all_caps().iter().copied().find(|c| c.target == target)
}

/// 打印能力表（`li caps`） | EN: Print capability table (`li caps`)
pub fn caps_table() -> String {
    let mut out = String::new();
    out.push_str("已实现后端能力声明表（唯一事实来源：compiler/bootstrap/src/object.rs）\n");
    for c in all_caps() {
        out.push_str(&format!(
            "- {}：格式={} 架构={} {}-bit | 宿主直跑={} | 验证={}\n    支持：{} | 最大实参 {} | {}\n",
            c.target,
            c.format.name(),
            c.arch,
            c.word_bits,
            if c.runs_on_host { "是" } else { "否" },
            c.validator,
            c.ops.join("、"),
            c.max_args,
            c.notes
        ));
    }
    out
}

/// 按后端能力表扫描 LIR 程序，返回所有触发的“不支持”项（中文类别名，去重保序） | EN: Scan the LIR program against backend capability tables and return every triggered unsupported item (Chinese category names, deduplicated preserving order)
pub fn unsupported_for(prog: &CheckedProgram, target: &str) -> Vec<String> {
    let Some(caps) = caps_for(target) else {
        return vec![format!("未登记的目标 `{}`", target)];
    };
    let mut found: Vec<String> = Vec::new();
    for f in &prog.funcs {
        for t in f.params.iter().chain(std::iter::once(&f.ret)) {
            note_unsupported_ty(t, &f.sym, caps, &mut found);
        }
        for t in scan_insts(&f.insts) {
            if t == Ty::Str {
                note_cat(CAP_STR_METHODS, &f.sym, caps, &mut found);
            } else {
                note_unsupported_ty(&t, &f.sym, caps, &mut found);
            }
        }
    }
    found
}

fn note_unsupported_ty(t: &Ty, func: &str, caps: &BackendCaps, found: &mut Vec<String>) {
    let cat: &'static str = match t {
        Ty::F64 => CAP_F64,
        Ty::Array(_) => CAP_ARRAYS,
        Ty::Struct(_) => CAP_STRUCTS,
        // 无负载枚举值等价于 i64 tag，原生后端天然支持，不触发结构体能力要求 | EN: Payload-free enum values are equivalent to an i64 tag, natively supported by the backend without struct capability requirements
        Ty::Enum(_) => return,
        _ => return,
    };
    note_cat(cat, func, caps, found);
}

fn note_cat(cat: &'static str, func: &str, caps: &BackendCaps, found: &mut Vec<String>) {
    if caps.ops.contains(&cat) {
        return;
    }
    if !found.iter().any(|m| m.starts_with(cat)) {
        found.push(format!("{}（示例函数 {}）", cat, func));
    }
}

/// 扫描函数指令涉及的“非基础”类型/能力点（返回触发的 Ty 能力类别，去重保序） | EN: Scan function instructions for non-basic type/capability points (return triggered Ty capability categories, deduplicated preserving order)
fn scan_insts(insts: &[LInst]) -> Vec<Ty> {
    let mut out: Vec<Ty> = Vec::new();
    let mut add = |t: Ty| {
        if !out.contains(&t) {
            out.push(t);
        }
    };
    for ins in insts {
        match ins {
            LInst::Const { val, .. } => {
                if matches!(val, crate::lir::ConstVal::F64(_)) {
                    add(Ty::F64);
                }
            }
            LInst::Bin { op, .. } => {
                use crate::lir::LBinOp::*;
                if matches!(op, AddF | SubF | MulF | DivF | EqF | NeF | LtF | LeF | GtF | GeF) {
                    add(Ty::F64);
                }
            }
            LInst::Un { op, .. } => {
                if matches!(op, crate::lir::LUnOp::NegF) {
                    add(Ty::F64);
                }
            }
            LInst::Cast { .. } => {
                add(Ty::F64);
            }
            LInst::ArrNew { .. }
            | LInst::ArrLit { .. }
            | LInst::ArrGet { .. }
            | LInst::ArrSet { .. }
            | LInst::ArrLen { .. }
            | LInst::ArrPush { .. }
            | LInst::ArrPop { .. }
            | LInst::ArrClone { .. } => {
                add(Ty::Array(Box::new(Ty::I64)));
            }
            LInst::StructNew { .. } | LInst::FieldGet { .. } | LInst::FieldSet { .. } => {
                add(Ty::Struct(String::new()));
            }
            LInst::StrClone { .. } | LInst::StrLen { .. } | LInst::StrByte { .. } | LInst::StrSlice { .. } => {
                add(Ty::Str);
            }
            _ => {}
        }
    }
    out
}

/// 供 `LirFunc` 级别快速判断：某能力在能力表中是否声明 | EN: Quick check at `LirFunc` level: whether a capability is declared in the capability table
pub fn supports(caps: &BackendCaps, cat: &str) -> bool {
    caps.ops.contains(&cat)
}

/// 汇总函数涉及的特殊能力（用于诊断输出） | EN: Summarize special capabilities used by a function (for diagnostics)
pub fn func_uses(insts: &[LInst]) -> Vec<&'static str> {
    let mut cats: Vec<&'static str> = Vec::new();
    for ty in scan_insts(insts) {
        match ty {
            Ty::F64 => cats.push(CAP_F64),
            Ty::Array(_) => cats.push(CAP_ARRAYS),
            Ty::Struct(_) => cats.push(CAP_STRUCTS),
            Ty::Str => cats.push(CAP_STR_METHODS),
            _ => {}
        }
    }
    cats
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::lir::{CheckedProgram, ConstVal, LirFunc};

    fn demo_prog(insts: Vec<LInst>, params: Vec<Ty>) -> CheckedProgram {
        CheckedProgram {
            funcs: vec![LirFunc {
                sym: "m::f".into(),
                params,
                ret: Ty::I64,
                vreg_count: 4,
                insts,
                is_test: false,
                file: "demo.li".into(),
                line: 1,
            }],
            structs: vec![],
            tests: vec![],
            audits: vec![],
            warnings: vec![],
            entry: Some("m::f".into()),
            test_build: false,
        }
    }

    #[test]
    fn 能力表_覆盖两个原生后端且互不重复() {
        let caps = all_caps();
        assert_eq!(caps.len(), 2);
        let mut names: Vec<&str> = caps.iter().map(|c| c.target).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 2, "能力表目标名必须唯一");
        assert_eq!(caps_for("x86_64-unknown-linux-gnu").unwrap().format, ObjectFormat::Elf64);
        assert_eq!(caps_for("aarch64-apple-darwin").unwrap().format, ObjectFormat::MachO64);
        assert_eq!(names, vec!["aarch64-apple-darwin", "x86_64-unknown-linux-gnu"]);
        assert!(caps_for("riscv64gc-unknown-linux-gnu").is_none());
        let table = caps_table();
        assert!(table.contains("已实现后端能力声明表"));
        assert!(table.contains("x86_64-unknown-linux-gnu"));
        assert!(table.contains("aarch64-apple-darwin"));
    }

    #[test]
    fn 能力表_按类别给出统一不支持诊断() {
        // f64 常量：x86-64 已支持，AArch64 仍不支持 | EN: f64 constants: supported on x86-64, not yet on AArch64
        let p_f64 = demo_prog(vec![LInst::Const { dst: 0, val: ConstVal::F64(1.5) }], vec![]);
        let ux = unsupported_for(&p_f64, "x86_64-unknown-linux-gnu");
        let ua = unsupported_for(&p_f64, "aarch64-apple-darwin");
        assert!(ux.is_empty(), "{:?}", ux);
        assert!(ua.len() == 1 && ua[0].starts_with(CAP_F64), "{:?}", ua);
        // 数组指令 → x86-64 已支持，AArch64 仍不支持 | EN: Array instructions -> supported on x86-64, not yet on AArch64
        let p_arr = demo_prog(vec![LInst::ArrLen { dst: 0, arr: 1 }], vec![]);
        let ux2 = unsupported_for(&p_arr, "x86_64-unknown-linux-gnu");
        assert!(ux2.is_empty(), "{:?}", ux2);
        let ua2 = unsupported_for(&p_arr, "aarch64-apple-darwin");
        assert!(ua2[0].starts_with(CAP_ARRAYS), "{:?}", ua2);
        // 结构体参数 → x86-64 已支持，AArch64 仍不支持 | EN: Struct parameters -> supported on x86-64, not yet on AArch64
        let p_st = demo_prog(vec![], vec![Ty::Struct("m::P".into())]);
        let ux3 = unsupported_for(&p_st, "x86_64-unknown-linux-gnu");
        assert!(ux3.is_empty(), "{:?}", ux3);
        let ua3 = unsupported_for(&p_st, "aarch64-apple-darwin");
        assert!(ua3[0].starts_with(CAP_STRUCTS), "{:?}", ua3);
        // 枚举参数（tag 化 i64）不触发结构体能力要求 | EN: Enum parameters (i64 tags) do not trigger struct capability requirements
        let p_en = demo_prog(vec![LInst::Bin { op: crate::lir::LBinOp::EqI, dst: 0, a: 1, b: 2 }], vec![Ty::Enum("m::E".into())]);
        assert!(unsupported_for(&p_en, "x86_64-unknown-linux-gnu").is_empty());
        // 未知目标如实报错 | EN: Report unknown targets truthfully
        assert!(unsupported_for(&p_f64, "no-such-target")[0].contains("未登记的目标"));
    }

    #[test]
    fn 重定位名称与对象解析_非法输入如实拒绝() {
        assert_eq!(macho_reloc_name(2), "ARM64_RELOC_BRANCH26");
        assert_eq!(macho_reloc_name(3), "ARM64_RELOC_PAGE21");
        assert_eq!(elf_reloc_name(1), "R_X86_64_64");
        assert_eq!(elf_reloc_name(4), "R_X86_64_PLT32");
        assert_eq!(elf_reloc_name(257), "R_AARCH64_ABS64");
        assert!(parse_object(b"not-an-object").is_err());
        assert!(parse_macho64_object(&[0u8; 8]).is_err(), "截断的 Mach-O 必须报错");
        assert!(parse_elf64_object(&[0u8; 8]).is_err(), "截断的 ELF 必须报错");
        // 构造一个最小 ELF64 头（ET_REL、x86-64、空节表）→ 节头表元数据非法，必须报错而不是 panic | EN: Build a minimal ELF64 header (ET_REL, x86-64, empty section table) -> invalid section header metadata must error instead of panic
        let mut hdr = vec![0u8; 64];
        hdr[0..4].copy_from_slice(b"\x7FELF");
        hdr[4] = 2;
        hdr[5] = 1;
        hdr[16] = 1;
        hdr[18] = 62;
        assert!(parse_elf64_object(&hdr).is_err());
    }
}
